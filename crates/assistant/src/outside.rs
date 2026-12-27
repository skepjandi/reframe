//! An agent the user already has, in the chat (docs/wiki/outside-agents.md).
//!
//! It reports the same events as our own agent and keeps the same kind of conversation, so the chat
//! and the undo of a turn do not know the difference.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use reframe_acp::{
    Command, Ending, Endpoint, News, OutsideAgent, Permission, PermissionKind, Places, Setting,
    SlashCommand, Start, State, find,
};
use reframe_agent::conversation::{Conversation, Outcome, Record, Speaker};
use reframe_agent::engine::{Event, Message, Shown, retell};
use reframe_agent::model::{Block, Role, ToolCall, ToolResult, Turn};
use reframe_mcp::{Live, RunningTurn, Token};
use reframe_tools::Question;
use reframe_tools::desk::{Ask, Asked, Caller, Turn as DeskTurn, Wake};
use serde_json::{Value, json};

use crate::connect::Makers;
use crate::making::MAKE;
use crate::settings::{Choice, OTHER};

/// Its questions share the numbers with those of the desk, which never get this high.
const FIRST_ASK: u64 = 1 << 40;
const MAX_LABEL: usize = 120;

/// What [`Choice`] starts, and what the user calls it. The error is what to show.
pub fn command(choice: &Choice, places: &Places) -> Result<(String, Command), &'static str> {
    if choice.id == OTHER {
        let typed = choice.command.as_deref().and_then(Command::parse);
        let typed = typed.ok_or("no_command")?;
        let found = places.resolve(&typed).ok_or("not_installed")?;
        let name = typed.program.file_stem().unwrap_or_default();
        return Ok((name.to_string_lossy().into_owned(), found));
    }
    let mut known = find(places).into_iter();
    let found = known.find(|found| found.id == choice.id);
    let found = found.ok_or("not_installed")?;
    match found.state {
        State::Ready { command, .. } => Ok((found.name.to_owned(), command)),
        State::NotInstalled => Err("not_installed"),
        State::NeedsNode => Err("needs_node"),
    }
}

/// The agents for the settings.
pub fn list(places: &Places) -> Value {
    let entry = |found: reframe_acp::Found| {
        let (state, command, downloads) = match found.state {
            State::Ready { command, downloads } => ("ready", Some(command.to_string()), downloads),
            State::NotInstalled => ("not_installed", None, false),
            State::NeedsNode => ("needs_node", None, false),
        };
        json!({ "id": found.id, "name": found.name, "help": found.help, "state": state,
            "command": command, "downloads": downloads })
    };
    find(places).into_iter().map(entry).collect()
}

/// What the assistant has to do about something the agent said.
pub enum Heard {
    Event(Event),
    /// Not the end of anything.
    Notice(String),
    /// The program is gone. The end of the turn says why.
    Ended,
}

/// What the end of the program means for the turn that ran. The codes have words in `ChatText.qml`.
fn outcome(ending: &Ending) -> Outcome {
    let (code, message) = match ending {
        Ending::Closed | Ending::Unresponsive => return Outcome::Stopped,
        Ending::SignIn { ways } => ("sign_in", ways.join(", ")),
        Ending::Unfit(why) => ("unfit", why.clone()),
        Ending::Failed(why) => ("agent", why.clone()),
    };
    Outcome::Failed {
        code: code.to_owned(),
        message,
    }
}

struct Waiting {
    id: u64,
    message: Message,
}

/// A running agent.
pub struct Outside {
    pub name: String,
    agent: OutsideAgent,
    news: Receiver<News>,
    /// The way to the project, for this agent alone.
    _live: Live,
    /// What the server lets in.
    running: RunningTurn,
    caller: Caller,
    conversation: Conversation,
    /// The words that arrived since the last thing written down.
    said: String,
    calls: Vec<ToolCall>,
    /// How many calls were written down, for ids every provider accepts.
    written: u64,
    turn: Option<String>,
    waiting: VecDeque<Waiting>,
    next: u64,
    /// After a stop or a failure, what waits does so until the user says something.
    held: bool,
    asks: Vec<Permission>,
    pub settings: Vec<Setting>,
    pub commands: Vec<SlashCommand>,
    /// Tokens in its context, and what it says it cost, in its own currency.
    pub used: Option<(u64, Option<(f64, String)>)>,
    /// What was said before it came, if it has not been told yet.
    before: Option<String>,
}

pub struct Opening {
    pub name: String,
    pub command: Command,
    pub places: Places,
    /// An empty folder of its own.
    pub folder: PathBuf,
    pub caller: Caller,
    pub conversation: Conversation,
    pub wake: Wake,
    pub makers: Makers,
}

impl Outside {
    /// Starts the program. What it needs from its user arrives as the end of a turn. If it cannot
    /// even be started, the conversation comes back.
    pub fn open(opening: Opening) -> Result<Outside, (String, Conversation)> {
        let Opening {
            name,
            command,
            places,
            folder,
            caller,
            conversation,
            wake,
            makers,
        } = opening;
        let running = RunningTurn::default();
        let token = match Token::random() {
            Ok(token) => token,
            Err(error) => return Err((error.to_string(), conversation)),
        };
        let live =
            match Live::for_chat(&caller, &token, &running, Some(&makers.for_others(&caller))) {
                Ok(live) => live,
                Err(error) => return Err((error.to_string(), conversation)),
            };
        let tools = reframe_tools::catalogue().into_iter();
        let tools = tools.map(|tool| tool.name.to_owned());
        let start = Start {
            command,
            places,
            folder,
            endpoint: Endpoint {
                url: live.url(),
                secret: token.reveal().to_owned(),
            },
            tools: tools
                .chain(["wait_for_job", "use_skill", MAKE].map(str::to_owned))
                .collect(),
        };
        let (sender, news) = channel();
        let agent = OutsideAgent::start(start, move |news| {
            // Words are fetched at the pace they are drawn.
            let words = matches!(news, News::Chat(Event::Text(_) | Event::Thought(_)));
            let _ = sender.send(news);
            if !words {
                wake();
            }
        });
        let agent = match agent {
            Ok(agent) => agent,
            Err(error) => return Err((error.to_string(), conversation)),
        };
        let before = conversation.context();
        let before = (!before.is_empty()).then(|| retell(&before));
        Ok(Outside {
            name,
            agent,
            news,
            _live: live,
            running,
            caller,
            conversation,
            said: String::new(),
            calls: Vec::new(),
            written: 0,
            turn: None,
            waiting: VecDeque::new(),
            next: 0,
            held: false,
            asks: Vec::new(),
            settings: Vec::new(),
            commands: Vec::new(),
            used: None,
            before,
        })
    }

    /// Says something, as soon as the turn that runs is over: these agents take one message at a
    /// time. Returns what names the message while it waits.
    pub fn send(&mut self, mut message: Message) -> u64 {
        self.next += 1;
        message.id = self.next;
        self.waiting.push_back(Waiting {
            id: self.next,
            message,
        });
        self.held = false;
        self.next
    }

    /// Begins the next turn if there is something to say. Events come from [`Outside::hear`].
    pub fn go_on(&mut self) -> Vec<Heard> {
        if self.turn.is_some() || self.held {
            return Vec::new();
        }
        let Some(Waiting { id, mut message }) = self.waiting.pop_front() else {
            return Vec::new();
        };
        let begun = self.conversation.records().iter();
        let begun = begun.filter(|record| matches!(record, Record::Begin { .. }));
        let turn = format!("{}-{}", self.conversation.id(), begun.count() + 1);
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        // If the disk is full, the chat still shows the turn; only its history has a gap.
        let _ = self.conversation.add(Record::Begin {
            turn: turn.clone(),
            at: since.map_or(0, |since| since.as_secs()),
        });
        let words = Turn::user(message.text.clone());
        let _ = self.conversation.add(Record::Message {
            by: Speaker::User,
            message: words,
        });
        if let Some(before) = self.before.take() {
            let context = message.context.take().unwrap_or_default();
            message.context = Some(format!(
                "What was said here before you came:\n{before}\n\n{context}"
            ));
        }
        self.running.set(Some(DeskTurn {
            name: turn.clone(),
            label: message.text.chars().take(MAX_LABEL).collect(),
        }));
        self.turn = Some(turn.clone());
        self.agent.say(&turn, message);
        vec![Heard::Event(Event::Delivered { message: id })]
    }

    /// Everything it said since the last time.
    pub fn hear(&mut self) -> Vec<Heard> {
        let mut heard = Vec::new();
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Ready { name } => self.name = name.unwrap_or(std::mem::take(&mut self.name)),
                News::Chat(event) => {
                    self.write_down(&event);
                    heard.push(Heard::Event(event));
                }
                News::Settings(settings) => self.settings = settings,
                News::Commands(commands) => self.commands = commands,
                News::Permission(permission) => self.asks.push(permission),
                News::Notice(text) => heard.push(Heard::Notice(text)),
                News::Used { context, cost } => self.used = Some((context, cost)),
                News::Ended(ending) => {
                    // It can end before it took the message in, and then nobody ended the turn.
                    if let Some(turn) = self.turn.clone() {
                        let outcome = outcome(&ending);
                        let event = Event::TurnEnded { turn, outcome };
                        self.write_down(&event);
                        heard.push(Heard::Event(event));
                    }
                    heard.push(Heard::Ended);
                }
            }
        }
        heard
    }

    fn write_down(&mut self, event: &Event) {
        match event {
            Event::Text(text) => self.said.push_str(text),
            Event::ToolCalled(call) => self.calls.push(call.clone()),
            Event::ToolDone { id, output } => self.write_call(id, output),
            Event::Plan(steps) => {
                let _ = self.conversation.add(Record::Plan {
                    steps: steps.clone(),
                });
            }
            Event::TurnEnded { turn, outcome } => {
                self.write_words(None);
                self.calls.clear();
                self.asks.clear();
                // Before anything else: from here on it may do nothing in the project.
                self.running.set(None);
                self.caller.end_turn(turn);
                self.turn = None;
                self.held = *outcome != Outcome::Finished;
                let _ = self.conversation.add(Record::End {
                    turn: turn.clone(),
                    outcome: outcome.clone(),
                });
            }
            _ => {}
        }
    }

    /// The words so far, with a call after them.
    fn write_words(&mut self, call: Option<ToolCall>) {
        let said = std::mem::take(&mut self.said);
        let words = (!said.trim().is_empty()).then_some(Block::Text(said));
        let blocks: Vec<Block> = words.into_iter().chain(call.map(Block::ToolCall)).collect();
        if !blocks.is_empty() {
            let _ = self.conversation.add(Record::Message {
                by: Speaker::Model,
                message: Turn {
                    role: Role::Assistant,
                    blocks,
                },
            });
        }
    }

    /// Our own agent may go on with this conversation, so it has to be one that every provider
    /// accepts: each call directly before its result, with an id and a name of our own form.
    fn write_call(&mut self, id: &str, output: &Shown) {
        let Some(at) = self.calls.iter().position(|call| call.id == id) else {
            return;
        };
        let mut call = self.calls.remove(at);
        let ours = reframe_tools::catalogue()
            .iter()
            .any(|tool| tool.name == call.name);
        if !ours {
            // Something it did outside of reframe.
            self.said.push_str(&format!("\n[{}]\n", call.name));
            return;
        }
        self.written += 1;
        call.id = format!("outside-{}-{}", self.conversation.id(), self.written);
        let result = ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            content: vec![Block::Text(output.text.clone())],
            is_error: output.is_error,
        };
        self.write_words(Some(call));
        let _ = self.conversation.add(Record::Message {
            by: Speaker::Program,
            message: Turn {
                role: Role::User,
                blocks: vec![Block::ToolResult(result)],
            },
        });
    }

    pub fn stop(&self) {
        // At once, whatever the agent does with the news.
        self.running.set(None);
        self.agent.stop();
    }

    pub fn set(&self, setting: &str, value: &str) {
        self.agent.set(setting, value);
    }

    // ------------------------------------------------------------ messages that wait

    pub fn waiting(&self) -> Vec<Value> {
        let waiting = self.waiting.iter();
        waiting
            .map(|waiting| json!({ "id": waiting.id, "text": waiting.message.text, "after": true }))
            .collect()
    }

    pub fn change(&mut self, id: u64, text: &str) -> bool {
        let mut waiting = self.waiting.iter_mut();
        let found = waiting.find(|waiting| waiting.id == id);
        found.is_some_and(|waiting| {
            text.clone_into(&mut waiting.message.text);
            true
        })
    }

    pub fn take_back(&mut self, id: u64) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|waiting| waiting.id != id);
        self.waiting.len() < before
    }

    // ------------------------------------------------------------ what it asks its user

    /// Its questions about things it does outside of reframe, as the chat shows questions.
    pub fn asks(&self) -> impl Iterator<Item = Ask> + '_ {
        self.asks.iter().map(|asked| Ask {
            id: FIRST_ASK + asked.id,
            agent: self.name.clone(),
            what: Asked::Question(Question {
                question: format!("Outside of reframe: {}", asked.title),
                options: asked.options.iter().map(|o| o.name.clone()).collect(),
                versions: Vec::new(),
            }),
        })
    }

    /// Whether `ask` is one of its questions.
    pub fn asked(ask: u64) -> bool {
        ask >= FIRST_ASK
    }

    /// Answers with the name of an option. Anything else refuses.
    pub fn answer(&mut self, ask: u64, given: &str) -> Result<(), String> {
        let id = ask - FIRST_ASK;
        let at = self.asks.iter().position(|asked| asked.id == id);
        let asked = self
            .asks
            .remove(at.ok_or("this question was answered already")?);
        let chosen = asked.options.iter().find(|option| option.name == given);
        let no = || {
            let refuses = |kind| matches!(kind, PermissionKind::RejectOnce);
            asked.options.iter().find(|option| refuses(option.kind))
        };
        let option = chosen.or_else(no).map(|option| option.id.as_str());
        self.agent.answer(id, option);
        Ok(())
    }

    /// Ends the program without waiting for it, and gives the conversation back.
    pub fn close(mut self) -> Conversation {
        self.running.set(None);
        if let Some(turn) = self.turn.take() {
            self.write_words(None);
            self.caller.end_turn(&turn);
            let _ = self.conversation.add(Record::End {
                turn,
                outcome: Outcome::Stopped,
            });
        }
        self.conversation
    }
}
