//! One turn of the agent: the user asks, the model works with tools until it is done or a limit is
//! reached. The limits are kept here, not in the prompt.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::conversation::{Conversation, ConversationError, LimitKind, Outcome, Record, Speaker};
use crate::model::{
    Answer, Block, Cancel, Capabilities, Effort, Media, ModelError, ModelEvent, Provider, Request,
    Role, StopReason, ToolCall, ToolResult, ToolSpec, Turn, Usage, stream_with_retry,
};
use crate::notes::{self, Notes, Proposal};
use crate::plan::{self, PlanStep};
use crate::prompt;

/// How many reading calls run beside each other.
const PARALLEL: usize = 4;
/// Assumed when a provider does not say how much its model reads.
const USUAL_CONTEXT: u64 = 128_000;
/// From here on the conversation is put into short form.
const FULL: f64 = 0.8;
/// If the short form still fills this much, going on would only repeat it.
const STILL_FULL: f64 = 0.5;
const USUAL_OUTPUT: u32 = 16_000;
const SUMMARY_OUTPUT: u32 = 4_000;
/// How long to wait for helpers before looking at the stop button and the limits again.
const LISTEN: Duration = Duration::from_millis(100);
/// A picture counts about this much, whatever its size in bytes.
const PICTURE_TOKENS: u64 = 1_600;

/// The turn a call belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnTag {
    pub name: String,
    /// What the user asked for.
    pub label: String,
}

/// What came of a tool call.
#[derive(Debug, Clone)]
pub struct ToolOutput {
    /// Text and pictures.
    pub content: Vec<Block>,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> ToolOutput {
        ToolOutput {
            content: vec![Block::Text(text.into())],
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> ToolOutput {
        ToolOutput {
            is_error: true,
            ..ToolOutput::text(text)
        }
    }
}

/// Something a helper found out, for the model that started it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// What finding it out took.
    pub usage: Usage,
    pub cost: Option<u64>,
}

/// What the agent can do. Calls block, and come from several threads.
pub trait Tools: Send + Sync {
    /// The same list every time.
    fn specs(&self) -> Vec<ToolSpec>;

    /// Whether the call only reads, so that others may run beside it.
    fn only_reads(&self, call: &ToolCall) -> bool;

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput;

    /// The user starts a skill with a message. Returns what the model reads.
    ///
    /// # Errors
    /// In words, when there is no such skill.
    fn start_skill(&self, name: &str) -> Result<String, String> {
        Err(format!("there is no skill {name:?}"))
    }

    /// Whether the work is done, so that the model need not be asked again.
    fn is_over(&self) -> bool {
        false
    }

    /// What others used for this turn, in all. It counts toward the limits.
    fn others_used(&self, _: &TurnTag) -> (Usage, Option<u64>) {
        (Usage::default(), None)
    }

    /// What others found out for this turn since the last time, after at most `wait`. `None` when
    /// nobody is at work.
    fn news(&self, _: &TurnTag, _wait: Duration) -> Option<Vec<Note>> {
        None
    }

    /// The turn is over.
    fn end_turn(&self, turn: &TurnTag);
}

/// Dollars for a million tokens, which is millionths of a dollar for one.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub input: f64,
    pub cached_input: f64,
    pub cache_write: f64,
    pub output: f64,
}

impl Price {
    /// In millionths of a dollar, rounded up.
    pub fn of(&self, usage: Usage) -> u64 {
        let fresh = usage
            .input
            .saturating_sub(usage.cached_input + usage.cache_write);
        let cost = fresh as f64 * self.input
            + usage.cached_input as f64 * self.cached_input
            + usage.cache_write as f64 * self.cache_write
            + usage.output as f64 * self.output;
        cost.max(0.0).ceil() as u64
    }
}

/// How much one turn may use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Times the model may ask for tools.
    pub rounds: u32,
    pub time: Duration,
    /// Tokens the provider had to read anew or write; those from its cache count a tenth.
    pub tokens: u64,
    /// In millionths of a dollar. Counts only when the price is known.
    pub cost: Option<u64>,
    /// How often the same call may fail in the same way.
    pub repeats: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            rounds: 60,
            time: Duration::from_secs(30 * 60),
            tokens: 1_500_000,
            cost: None,
            repeats: 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub model: String,
    pub capabilities: Capabilities,
    pub effort: Option<Effort>,
    pub price: Option<Price>,
    pub limits: Limits,
    /// Stays the same for the whole conversation.
    pub system: String,
    /// Whether the model may propose notes about the user's taste. For an interface that shows
    /// [`Event::Proposal`].
    pub proposes: bool,
}

impl Settings {
    pub fn new(model: impl Into<String>, capabilities: Capabilities) -> Settings {
        Settings {
            model: model.into(),
            capabilities,
            effort: None,
            price: None,
            limits: Limits::default(),
            system: prompt::SYSTEM.to_owned(),
            proposes: false,
        }
    }

    /// Adds what the user told about their taste. A note that is accepted later counts from the
    /// next conversation on; in this one the model read it already.
    #[must_use]
    pub fn with_notes(mut self, notes: &Notes) -> Settings {
        self.system.push_str(&notes.told());
        self.proposes = true;
        self
    }

    /// Has first full cuts reviewed without being asked each time.
    #[must_use]
    pub fn with_reviews(mut self) -> Settings {
        self.system.push_str(prompt::REVIEWS);
        self
    }

    fn context(&self) -> u64 {
        self.capabilities.context.map_or(USUAL_CONTEXT, u64::from)
    }

    pub(crate) fn output(&self) -> u32 {
        let most = self.capabilities.output.unwrap_or(USUAL_OUTPUT);
        // An answer never needs more than a quarter of what fits.
        let quarter = u32::try_from(self.context() / 4).unwrap_or(u32::MAX);
        most.min(USUAL_OUTPUT.max(quarter.min(32_000))).max(1)
    }
}

/// What the user sees while the agent works.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    TurnStarted {
        turn: String,
    },
    Text(String),
    Thought(String),
    /// The model began to write a call.
    ToolStarted {
        id: String,
        name: String,
    },
    ToolCalled(ToolCall),
    ToolDone {
        id: String,
        output: Shown,
    },
    Plan(Vec<PlanStep>),
    /// The model proposes a note. Nothing is kept unless the user accepts.
    Proposal(Proposal),
    /// A message that waited reached the model.
    Delivered {
        message: u64,
    },
    /// The conversation was put into short form.
    Shortened,
    /// Everything this turn used, and its cost in millionths of a dollar.
    Used {
        usage: Usage,
        cost: Option<u64>,
    },
    TurnEnded {
        turn: String,
        outcome: Outcome,
    },
}

/// The result of a call, as the user can look at it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub is_error: bool,
    pub text: String,
    pub pictures: Vec<Media>,
}

impl Shown {
    pub fn new(content: &[Block], is_error: bool) -> Shown {
        let mut shown = Shown {
            is_error,
            ..Shown::default()
        };
        for block in content {
            match block {
                Block::Text(text) => shown.text.push_str(text),
                Block::Image(media) => shown.pictures.push(media.clone()),
                _ => {}
            }
        }
        shown
    }
}

fn without_pictures(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Image(_) => *block = Block::Text(prompt::UNSEEN.to_owned()),
            Block::ToolResult(result) => without_pictures(&mut result.content),
            _ => {}
        }
    }
}

/// Messages of the user that arrive while a turn runs.
pub trait Mailbox {
    /// What is to reach the model now, oldest first.
    fn take(&self) -> Vec<Message>;
}

impl Mailbox for () {
    fn take(&self) -> Vec<Message> {
        Vec::new()
    }
}

/// Something the user says.
#[derive(Debug, Clone, Default)]
pub struct Message {
    /// Names it in [`Event::Delivered`].
    pub id: u64,
    pub text: String,
    pub pictures: Vec<crate::model::Media>,
    /// What the program knows at this moment: the selection, the playhead, the user's own edits.
    pub context: Option<String>,
    /// A skill the user started with this message, by name or id.
    pub skill: Option<String>,
}

impl Message {
    pub fn new(text: impl Into<String>) -> Message {
        Message {
            text: text.into(),
            ..Message::default()
        }
    }

    /// The user's words come first; whatever shows the conversation goes by that.
    fn into_turn(self, skill: Option<String>) -> Turn {
        let context = self
            .context
            .map(|context| Block::Text(format!("<context>\n{context}\n</context>")));
        let pictures = self.pictures.into_iter().map(Block::Image);
        let blocks = std::iter::once(Block::Text(self.text)).chain(pictures);
        Turn {
            role: Role::User,
            blocks: blocks
                .chain(context)
                .chain(skill.map(Block::Text))
                .collect(),
        }
    }
}

pub struct Engine<'a> {
    pub provider: &'a dyn Provider,
    pub tools: &'a dyn Tools,
    pub settings: &'a Settings,
    pub mailbox: &'a dyn Mailbox,
    pub cancel: &'a Cancel,
    pub on_event: &'a mut dyn FnMut(Event),
}

/// Why a turn ends.
enum Halt {
    Outcome(Outcome),
    Model(ModelError),
    Conversation(ConversationError),
}

impl From<ConversationError> for Halt {
    fn from(error: ConversationError) -> Halt {
        Halt::Conversation(error)
    }
}

/// What a turn used so far.
struct Tally {
    begun: Instant,
    rounds: u32,
    usage: Usage,
    cost: Option<u64>,
    /// What helpers used for it.
    others: (Usage, Option<u64>),
    /// Tokens the conversation takes, as far as known.
    context: u64,
    /// The same call with the same failure, and how often.
    failures: HashMap<(String, String), u32>,
    /// It proposed a note already. More than one at a time is a nuisance.
    proposed: bool,
}

impl Engine<'_> {
    /// Runs a turn to its end. Whatever happens, the conversation can go on afterwards.
    pub fn run(&mut self, conversation: &mut Conversation, message: Message) -> Outcome {
        let label: String = message.text.chars().take(120).collect();
        let turn = TurnTag {
            name: turn_name(conversation),
            label,
        };
        (self.on_event)(Event::TurnStarted {
            turn: turn.name.clone(),
        });
        let ended = self.begin(conversation, &turn, message).err();
        let outcome = match ended {
            None => Outcome::Finished,
            Some(Halt::Outcome(outcome)) => outcome,
            Some(Halt::Model(ModelError::Cancelled)) => Outcome::Stopped,
            Some(Halt::Model(error)) => Outcome::Failed {
                code: error.code().to_owned(),
                message: error.to_string(),
            },
            Some(Halt::Conversation(error)) => Outcome::Failed {
                code: "conversation".to_owned(),
                message: error.to_string(),
            },
        };
        let outcome = if self.cancel.is_cancelled() {
            Outcome::Stopped
        } else {
            outcome
        };
        self.tools.end_turn(&turn);
        // If this cannot be written, the turn shows as interrupted, which is close to the truth.
        let _ = conversation.add(Record::End {
            turn: turn.name.clone(),
            outcome: outcome.clone(),
        });
        (self.on_event)(Event::TurnEnded {
            turn: turn.name,
            outcome: outcome.clone(),
        });
        outcome
    }

    fn begin(
        &mut self,
        conversation: &mut Conversation,
        turn: &TurnTag,
        message: Message,
    ) -> Result<(), Halt> {
        self.introduce(conversation)?;
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        conversation.add(Record::Begin {
            turn: turn.name.clone(),
            at: at.map_or(0, |since| since.as_secs()),
        })?;
        let mut tally = Tally {
            begun: Instant::now(),
            rounds: 0,
            usage: Usage::default(),
            cost: None,
            others: (Usage::default(), None),
            context: estimate(&conversation.context()),
            failures: HashMap::new(),
            proposed: false,
        };
        self.deliver(conversation, &mut tally, message)?;
        self.work(conversation, turn, &mut tally)
    }

    /// Notes which model answers from here on. After a change the new one starts from a summary the
    /// old one cannot write any more, so it gets the words and results, without the reasoning.
    fn introduce(&self, conversation: &mut Conversation) -> Result<(), Halt> {
        let now = (self.provider.kind(), self.settings.model.as_str());
        if conversation.model() != Some(now) {
            let changed = conversation.model().is_some();
            if changed {
                let told = retell(&conversation.context());
                conversation.add(Record::Summary { text: told })?;
            }
            conversation.add(Record::Model {
                provider: now.0,
                model: now.1.to_owned(),
            })?;
        }
        Ok(())
    }

    fn deliver(
        &mut self,
        conversation: &mut Conversation,
        tally: &mut Tally,
        message: Message,
    ) -> Result<(), Halt> {
        let id = message.id;
        let skill = message.skill.as_deref().map(|name| {
            let text = self.tools.start_skill(name);
            text.unwrap_or_else(|reason| {
                format!("<program>The skill the user started cannot be read: {reason}. Say so.</program>")
            })
        });
        let message = message.into_turn(skill);
        tally.context += estimate(std::slice::from_ref(&message));
        conversation.add(Record::Message {
            by: Speaker::User,
            message,
        })?;
        (self.on_event)(Event::Delivered { message: id });
        Ok(())
    }

    fn work(
        &mut self,
        conversation: &mut Conversation,
        turn: &TurnTag,
        tally: &mut Tally,
    ) -> Result<(), Halt> {
        loop {
            self.check(turn, tally)?;
            if tally.context as f64 > self.settings.context() as f64 * FULL {
                self.shorten(conversation, tally)?;
            }
            let answer = match self.ask(conversation, tally) {
                Err(Halt::Model(ModelError::ContextTooLong)) => {
                    // The estimate was wrong, or the provider's own number was.
                    self.shorten(conversation, tally)?;
                    self.ask(conversation, tally)?
                }
                answer => answer?,
            };
            let calls: Vec<ToolCall> = answer.tool_calls().cloned().collect();
            conversation.add(Record::Message {
                by: Speaker::Model,
                message: answer.turn,
            })?;
            if !calls.is_empty() {
                tally.rounds += 1;
                self.carry_out(conversation, turn, tally, &calls)?;
                if self.tools.is_over() {
                    return Ok(());
                }
            }
            let mut heard = self.listen(conversation, turn, tally, Duration::ZERO)?.0;
            if calls.is_empty() && matches!(answer.stop, StopReason::End | StopReason::ToolCalls) {
                heard |= self.wait_for_others(conversation, turn, tally, heard)?;
            }
            match answer.stop {
                _ if heard || !calls.is_empty() => {}
                StopReason::Paused => tally.rounds += 1,
                StopReason::Length => {
                    tally.rounds += 1;
                    conversation.add(Record::Message {
                        by: Speaker::Program,
                        message: Turn::user(prompt::CUT_OFF),
                    })?;
                }
                StopReason::End | StopReason::ToolCalls => return Ok(()),
            }
        }
    }

    /// Takes in what the user said and what helpers found out. Returns whether there was anything,
    /// and whether somebody is still at work.
    fn listen(
        &mut self,
        conversation: &mut Conversation,
        turn: &TurnTag,
        tally: &mut Tally,
        wait: Duration,
    ) -> Result<(bool, bool), Halt> {
        let mut heard = false;
        for message in self.mailbox.take() {
            self.deliver(conversation, tally, message)?;
            heard = true;
        }
        let Some(notes) = self.tools.news(turn, wait) else {
            return Ok((heard, false));
        };
        for note in notes {
            let message = Turn::user(note.text);
            tally.context += estimate(std::slice::from_ref(&message));
            conversation.add(Record::Message {
                by: Speaker::Program,
                message,
            })?;
            conversation.add(Record::Used {
                usage: note.usage,
                cost: note.cost,
            })?;
            heard = true;
        }
        Ok((heard, true))
    }

    /// The model has nothing to do, but its helpers have. Waits until there is something to hear.
    fn wait_for_others(
        &mut self,
        conversation: &mut Conversation,
        turn: &TurnTag,
        tally: &mut Tally,
        mut heard: bool,
    ) -> Result<bool, Halt> {
        while !heard {
            self.check(turn, tally)?;
            let (something, at_work) = self.listen(conversation, turn, tally, LISTEN)?;
            heard = something;
            if !at_work {
                break;
            }
        }
        Ok(heard)
    }

    fn check(&self, turn: &TurnTag, tally: &mut Tally) -> Result<(), Halt> {
        let limits = &self.settings.limits;
        if self.cancel.is_cancelled() {
            return Err(Halt::Outcome(Outcome::Stopped));
        }
        tally.others = self.tools.others_used(turn);
        let (used, cost) = tally.all();
        let fresh = used.input.saturating_sub(used.cached_input) + used.output;
        let reached = if tally.rounds >= limits.rounds {
            LimitKind::Rounds
        } else if tally.begun.elapsed() >= limits.time {
            LimitKind::Time
        } else if fresh + used.cached_input / 10 >= limits.tokens {
            LimitKind::Tokens
        } else if limits
            .cost
            .zip(cost)
            .is_some_and(|(most, cost)| cost >= most)
        {
            LimitKind::Cost
        } else if tally
            .failures
            .values()
            .any(|count| *count >= limits.repeats)
        {
            LimitKind::Repeats
        } else {
            return Ok(());
        };
        Err(Halt::Outcome(Outcome::Limit(reached)))
    }

    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        specs.push(plan::spec());
        if self.settings.proposes {
            specs.push(notes::spec());
        }
        specs
    }

    /// The conversation as this model can take it. A provider refuses a picture for a model without
    /// eyes, and then every request after it; the user can change to one in the middle.
    fn context(&self, conversation: &Conversation) -> Vec<Turn> {
        let mut turns = conversation.context();
        if !self.settings.capabilities.images {
            for turn in &mut turns {
                without_pictures(&mut turn.blocks);
            }
        }
        turns
    }

    /// Sends the conversation and returns the answer.
    fn ask(&mut self, conversation: &mut Conversation, tally: &mut Tally) -> Result<Answer, Halt> {
        let request = Request {
            model: self.settings.model.clone(),
            capabilities: self.settings.capabilities.clone(),
            system: self.settings.system.clone(),
            turns: self.context(conversation),
            tools: self.specs(),
            effort: self.settings.effort,
            max_output: self.settings.output(),
        };
        self.send(&request, conversation, tally, true)
    }

    fn send(
        &mut self,
        request: &Request,
        conversation: &mut Conversation,
        tally: &mut Tally,
        shown: bool,
    ) -> Result<Answer, Halt> {
        let on_event = &mut self.on_event;
        let answer = stream_with_retry(self.provider, request, self.cancel, &mut |event| {
            if shown {
                on_event(match event {
                    ModelEvent::Text(text) => Event::Text(text),
                    ModelEvent::Thought(text) => Event::Thought(text),
                    ModelEvent::ToolCallStarted { id, name } => Event::ToolStarted { id, name },
                });
            }
        });
        let answer = answer.map_err(Halt::Model)?;
        let usage = answer.usage;
        let cost = self.settings.price.map(|price| price.of(usage));
        conversation.add(Record::Used { usage, cost })?;
        tally.usage = crate::conversation::sum(tally.usage, usage);
        tally.cost = cost
            .map(|cost| tally.cost.unwrap_or(0) + cost)
            .or(tally.cost);
        if usage.input > 0 {
            tally.context = usage.input + usage.output;
        } else {
            // Some local servers do not count.
            tally.context += estimate(std::slice::from_ref(&answer.turn));
        }
        let (usage, cost) = tally.all();
        (self.on_event)(Event::Used { usage, cost });
        Ok(answer)
    }

    // ------------------------------------------------------------ tools

    /// Runs the calls of one answer and writes their results down together, in the order of the
    /// calls. Reading calls next to each other run side by side.
    fn carry_out(
        &mut self,
        conversation: &mut Conversation,
        turn: &TurnTag,
        tally: &mut Tally,
        calls: &[ToolCall],
    ) -> Result<(), Halt> {
        for call in calls {
            (self.on_event)(Event::ToolCalled(call.clone()));
        }
        let mut rest = calls;
        while let Some(first) = rest.first() {
            let own = |call: &ToolCall| matches!(call.name.as_str(), plan::PLAN | notes::REMEMBER);
            let reads = |call: &&ToolCall| !own(call) && self.tools.only_reads(call);
            let many = rest.iter().take(PARALLEL).take_while(reads).count().max(1);
            let (now, later) = rest.split_at(many);
            rest = later;
            let results = if self.cancel.is_cancelled() {
                // Every call needs an answer, or the conversation cannot go on.
                now.iter()
                    .map(|_| ToolOutput::error("stopped by the user"))
                    .collect()
            } else if first.name == plan::PLAN {
                vec![self.plan(conversation, first)?]
            } else if first.name == notes::REMEMBER {
                vec![self.propose(conversation, tally, first)]
            } else {
                self.side_by_side(turn, now)
            };
            for (call, output) in now.iter().zip(&results) {
                (self.on_event)(Event::ToolDone {
                    id: call.id.clone(),
                    output: Shown::new(&output.content, output.is_error),
                });
                tally.note(call, output);
            }
            let blocks = now.iter().zip(results).map(|(call, output)| {
                Block::ToolResult(ToolResult {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    content: output.content,
                    is_error: output.is_error,
                })
            });
            // At once, and not with those of the calls after it: the program can end any time. The
            // model gets them as one message ([`Conversation::context`]).
            let message = Turn {
                role: Role::User,
                blocks: blocks.collect(),
            };
            tally.context += estimate(std::slice::from_ref(&message));
            conversation.add(Record::Message {
                by: Speaker::Program,
                message,
            })?;
        }
        Ok(())
    }

    fn side_by_side(&self, turn: &TurnTag, calls: &[ToolCall]) -> Vec<ToolOutput> {
        let (tools, cancel) = (self.tools, self.cancel);
        if let [call] = calls {
            return vec![tools.call(turn, call, cancel)];
        }
        std::thread::scope(|scope| {
            let running: Vec<_> = calls
                .iter()
                .map(|call| scope.spawn(move || tools.call(turn, call, cancel)))
                .collect();
            let broken = |_| ToolOutput::error("the tool broke");
            let finished = running.into_iter();
            finished
                .map(|run| run.join().unwrap_or_else(broken))
                .collect()
        })
    }

    fn propose(
        &mut self,
        conversation: &Conversation,
        tally: &mut Tally,
        call: &ToolCall,
    ) -> ToolOutput {
        if !self.settings.proposes || tally.proposed {
            return ToolOutput::error("not now; go on with the work");
        }
        match notes::propose(&call.arguments, conversation.records()) {
            Ok(proposal) => {
                tally.proposed = true;
                (self.on_event)(Event::Proposal(proposal));
                ToolOutput::text("the user sees it and decides; do not ask about it")
            }
            Err(reason) => ToolOutput::error(reason),
        }
    }

    fn plan(
        &mut self,
        conversation: &mut Conversation,
        call: &ToolCall,
    ) -> Result<ToolOutput, Halt> {
        match plan::parse(&call.arguments) {
            Ok(steps) => {
                conversation.add(Record::Plan {
                    steps: steps.clone(),
                })?;
                (self.on_event)(Event::Plan(steps));
                Ok(ToolOutput::text("shown"))
            }
            Err(reason) => Ok(ToolOutput::error(reason)),
        }
    }

    // ------------------------------------------------------------ a conversation that is too long

    /// Lets the model write down what matters and goes on from there. The messages before stay in
    /// the file, for the user to read.
    fn shorten(&mut self, conversation: &mut Conversation, tally: &mut Tally) -> Result<(), Halt> {
        let mut turns = self.context(conversation);
        let ask = Block::Text(prompt::SUMMARIZE.to_owned());
        match turns.last_mut() {
            Some(last) if last.role == Role::User => last.blocks.push(ask),
            _ => turns.push(Turn {
                role: Role::User,
                blocks: vec![ask],
            }),
        }
        let mut request = Request {
            model: self.settings.model.clone(),
            capabilities: self.settings.capabilities.clone(),
            system: self.settings.system.clone(),
            turns,
            tools: self.specs(),
            effort: self.settings.effort,
            max_output: self.settings.output().min(SUMMARY_OUTPUT),
        };
        let answer = match self.send(&request, conversation, tally, false) {
            Err(Halt::Model(ModelError::ContextTooLong)) => {
                // Too long even for that: the words without pictures and long results.
                request.turns = vec![Turn::user(format!(
                    "{}\n\n{}",
                    retell(&conversation.context()),
                    prompt::SUMMARIZE
                ))];
                self.send(&request, conversation, tally, false)?
            }
            answer => answer?,
        };
        let words = answer.turn.blocks.iter().filter_map(|block| match block {
            Block::Text(text) => Some(text.as_str()),
            _ => None,
        });
        let words = words.collect::<Vec<_>>().join("\n");
        let last = last_words(conversation);
        let text = format!(
            "{}{words}{}\n\nWhat I said last: {last}",
            prompt::SUMMARY_HEAD,
            prompt::SUMMARY_TAIL
        );
        conversation.add(Record::Summary { text })?;
        tally.context = estimate(&conversation.context()) + estimate_text(&self.settings.system);
        (self.on_event)(Event::Shortened);
        if words.trim().is_empty()
            || tally.context as f64 > self.settings.context() as f64 * STILL_FULL
        {
            return Err(Halt::Outcome(Outcome::Limit(LimitKind::Context)));
        }
        Ok(())
    }
}

impl Tally {
    /// Of the model and its helpers.
    fn all(&self) -> (Usage, Option<u64>) {
        let (usage, cost) = self.others;
        let cost = self.cost.map(|own| own + cost.unwrap_or(0)).or(cost);
        (crate::conversation::sum(self.usage, usage), cost)
    }

    /// Counts a call that fails the same way again; anything that works clears the count.
    fn note(&mut self, call: &ToolCall, output: &ToolOutput) {
        let same = (call.name.clone(), call.arguments.to_string());
        if output.is_error {
            *self.failures.entry(same).or_insert(0) += 1;
        } else if call.name != plan::PLAN {
            self.failures.clear();
        }
    }
}

fn turn_name(conversation: &Conversation) -> String {
    let begun = conversation.records().iter();
    let begun = begun
        .filter(|record| matches!(record, Record::Begin { .. }))
        .count();
    format!("{}-{}", conversation.id(), begun + 1)
}

/// The user's last message, which a summary must not blur.
fn last_words(conversation: &Conversation) -> String {
    let words = conversation
        .records()
        .iter()
        .rev()
        .find_map(|record| match record {
            Record::Message {
                by: Speaker::User,
                message,
            } => message.blocks.iter().find_map(|block| match block {
                Block::Text(text) => Some(text.clone()),
                _ => None,
            }),
            _ => None,
        });
    words.unwrap_or_default().chars().take(8_000).collect()
}

/// The conversation as plain words, for a model that did not take part in it. Long results are cut.
pub fn retell(turns: &[Turn]) -> String {
    const LONGEST: usize = 1_500;
    const WHOLE: usize = 60_000;
    let mut lines = Vec::new();
    for turn in turns {
        for block in &turn.blocks {
            let (who, text) = match (block, turn.role) {
                (Block::Text(text), Role::User) => ("User", text.clone()),
                (Block::Text(text), Role::Assistant) => ("You", text.clone()),
                (Block::ToolCall(call), _) => {
                    ("You called", format!("{} {}", call.name, call.arguments))
                }
                (Block::ToolResult(result), _) => {
                    let texts = result.content.iter().filter_map(|block| match block {
                        Block::Text(text) => Some(text.as_str()),
                        _ => None,
                    });
                    ("Result", texts.collect::<Vec<_>>().join(" "))
                }
                _ => continue,
            };
            let text: String = text.chars().take(LONGEST).collect();
            lines.push(format!("{who}: {text}"));
        }
    }
    // The end matters more than the beginning, except for the first request.
    let mut length = 0;
    let recent = lines.iter().rev().take_while(|line| {
        length += line.len() + 1;
        length <= WHOLE
    });
    let recent = recent.count();
    let mut kept: Vec<&str> = Vec::new();
    if recent < lines.len() {
        kept.extend([lines[0].as_str(), "[…]"]);
    }
    kept.extend(lines[lines.len() - recent..].iter().map(String::as_str));
    format!(
        "{}{}{}",
        "<summary>\nWhat was said so far:\n",
        kept.join("\n"),
        prompt::SUMMARY_TAIL
    )
}

fn estimate_text(text: &str) -> u64 {
    text.len() as u64 / 4 + 1
}

/// About how many tokens messages take. The provider's own count replaces it with each answer.
fn estimate(turns: &[Turn]) -> u64 {
    fn blocks(all: &[Block]) -> u64 {
        let each = all.iter().map(|block| match block {
            Block::Text(text) => estimate_text(text),
            Block::Image(_) => PICTURE_TOKENS,
            // Around a megabyte for 1,000 tokens, over all providers that take video.
            Block::Video(media) => media.data.len() as u64 / 1_000,
            Block::ToolCall(call) => estimate_text(&call.arguments.to_string()),
            Block::ToolResult(result) => blocks(&result.content),
            Block::Provider(item) => estimate_text(item.json.get()),
        });
        each.sum()
    }
    turns.iter().map(|turn| blocks(&turn.blocks)).sum()
}

/// A provider for a whole conversation, shared between threads.
pub type SharedProvider = Arc<dyn Provider>;
