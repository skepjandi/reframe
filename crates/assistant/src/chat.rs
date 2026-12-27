//! The conversation as a list to draw. It is published as changes, so that a word that arrives does
//! not draw five hundred messages anew.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reframe_agent::conversation::{Outcome, Record, Speaker};
use reframe_agent::engine::{Event, Shown};
use reframe_agent::helpers::{DELEGATE, Helper, State};
use reframe_agent::model::{Block as Part, ToolCall};
use reframe_agent::notes::{Proposal, REMEMBER};
use reframe_agent::plan::{self, PLAN, PlanStep};
use reframe_tools::desk::{Ask, Asked};
use reframe_tools::{Call, Effect, policy};
use serde::Serialize;
use serde_json::{Value, json};

use crate::markdown::{self, Block};

const MAX_ARGUMENTS: usize = 20_000;
const MAX_TOLD: usize = 600;
const MAX_ABOUT: usize = 80;

/// What the button for going on says for the user.
pub const GO_ON: &str = "Continue";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// The model writes the call.
    Writing,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemKind {
    User {
        text: String,
        pictures: usize,
    },
    Answer {
        blocks: Vec<Block>,
    },
    /// The model's own summary of its thinking.
    Thought {
        text: String,
    },
    /// One thing the agent did. What it was in detail comes with [`Chat::details`].
    Step {
        tool: String,
        /// What the agent called it.
        label: String,
        state: StepState,
        pictures: usize,
        /// What an export says it wrote.
        exported: Option<String>,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    Helper(HelperRow),
    /// Something about the user's taste that the agent would like to keep.
    Proposal {
        note: String,
        /// For every project, or only for this one.
        everywhere: bool,
        /// The words of the user it comes from.
        quote: String,
        /// `None` while the user has not decided.
        kept: Option<bool>,
    },
    /// Waits for the user, or has been answered.
    Ask {
        ask: u64,
        agent: String,
        question: Question,
        /// `once`, `conversation`, `no`, the words of an answer, or `over`.
        answer: Option<String>,
    },
    /// The end of a turn.
    End {
        /// As the session calls it, for undoing it. Empty after a restart.
        turn: String,
        outcome: Outcome,
        facts: Facts,
    },
    /// `shortened` or `interrupted`.
    Note {
        note: &'static str,
    },
}

/// A helper, in one place from its start on. What it did in detail is a chat of its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HelperRow {
    pub name: String,
    pub agent: String,
    pub task: String,
    pub state: State,
    /// Its budget ran out.
    pub partial: bool,
    pub reason: Option<String>,
    /// What it reported, in short. Its words, so they are only shown.
    pub told: Vec<String>,
    pub tokens: u64,
    pub cost: Option<u64>,
    /// The draft it works in. The status says which ones still wait.
    pub draft: Option<u32>,
}

impl HelperRow {
    fn new(helper: &Helper) -> HelperRow {
        let short = |text: &str| text.trim().chars().take(MAX_TOLD).collect::<String>();
        let fields = helper.result.as_ref().and_then(Value::as_object);
        let mut told = Vec::new();
        for (name, value) in fields.into_iter().flatten() {
            match value {
                Value::String(text) => told.push(short(text)),
                Value::Array(items) if items.iter().any(|item| remark(item).is_some()) => {
                    told.extend(items.iter().filter_map(remark).map(|text| short(&text)));
                }
                Value::Array(items) if !items.is_empty() => {
                    told.push(format!("{} {}", items.len(), name.replace('_', " ")));
                }
                _ => {}
            }
        }
        told.retain(|words| !words.is_empty());
        told.truncate(8);
        HelperRow {
            name: helper.name.clone(),
            agent: helper.agent.clone(),
            // What all of them were told stands before the task.
            task: short(
                helper
                    .task
                    .rsplit("\n\nYour task: ")
                    .next()
                    .unwrap_or_default(),
            ),
            state: helper.state,
            partial: helper.partial,
            reason: helper.reason.clone(),
            told,
            tokens: helper.usage.input + helper.usage.output,
            cost: helper.cost,
            draft: helper.draft,
        }
    }
}

/// A reviewer's note about a place on the timeline, in one line.
fn remark(item: &Value) -> Option<String> {
    let place = &item["timeline"];
    let (from, to) = (place["from"].as_str()?, place["to"].as_str()?);
    let (problem, change) = (item["problem"].as_str()?, item["change"].as_str()?);
    Some(format!("{from}–{to} s: {problem} → {change}"))
}

/// What a turn did, going by what was recorded and not by what the agent says.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Facts {
    pub changes: usize,
    pub after: Looked,
    /// What the last check found, when `after` is [`Looked::Checked`].
    pub errors: usize,
    pub warnings: usize,
    /// Steps of the plan that were neither done nor dropped.
    pub open: Vec<String>,
}

/// What the agent did after its last change to see whether it is good.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Looked {
    #[default]
    Nothing,
    /// It looked, listened or read the captions.
    Seen,
    Checked,
}

impl Facts {
    /// Takes in one step that worked.
    fn add(&mut self, call: &ToolCall, result: &str) {
        let effect = Call::parse(&call.name, &call.arguments).map(|call| call.effect());
        match call.name.as_str() {
            _ if effect == Ok(Effect::Edit) => {
                self.changes = match (call.name.as_str(), &call.arguments["edits"]) {
                    // It took everything back.
                    ("history", _) => 0,
                    (_, Value::Array(edits)) => self.changes + edits.len(),
                    _ => self.changes + 1,
                };
                self.after = Looked::Nothing;
            }
            "check_edit" => {
                // A long report is cut, so it is not read as JSON.
                let count = |severity: &str| result.matches(severity).count();
                self.after = Looked::Checked;
                self.errors = count("\"severity\":\"error\"");
                self.warnings = count("\"severity\":\"warning\"");
            }
            "look" | "listen" | "get_transcript" if self.after == Looked::Nothing => {
                self.after = Looked::Seen;
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "asks", rename_all = "snake_case")]
pub enum Question {
    Approval {
        tool: String,
        effect: Effect,
        arguments: Vec<(String, String)>,
        /// The server of the user that gets them.
        server: Option<String>,
        may_repeat: bool,
        /// What each part would send. Any of them can be left out.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        parts: Vec<policy::Part>,
    },
    Choice {
        question: String,
        options: Vec<String>,
        /// See [`reframe_tools::Question`].
        #[serde(skip_serializing_if = "Vec::is_empty")]
        versions: Vec<u32>,
    },
    /// Whether to download on-device models.
    Models {
        names: Vec<String>,
        bytes: u64,
        hosts: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub index: usize,
    #[serde(flatten)]
    pub what: ItemKind,
}

/// What changed since the last one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatDelta {
    /// Forget everything and begin again.
    pub reset: bool,
    pub count: usize,
    pub items: Vec<Item>,
}

struct Entry {
    what: ItemKind,
    /// Text that grows, before it is made safe.
    raw: String,
    call: Option<(ToolCall, Shown)>,
    changed: bool,
}

#[derive(Default)]
pub struct Chat {
    entries: Vec<Entry>,
    reset: bool,
}

impl Chat {
    /// Everything a saved conversation says. `helpers` are those that worked for it.
    pub fn read(records: &[Record], helpers: &[Helper]) -> Chat {
        let mut chat = Chat {
            reset: true,
            ..Chat::default()
        };
        let mut open = false;
        for record in records {
            match record {
                Record::Begin { .. } => open = true,
                Record::End { outcome, .. } => {
                    open = false;
                    chat.end(String::new(), outcome.clone());
                }
                Record::Plan { steps } => chat.plan(steps.clone()),
                Record::Summary { .. } => chat.note("shortened"),
                Record::Message { by, message } => chat.message(*by, &message.blocks, helpers),
                _ => {}
            }
        }
        if open {
            chat.note("interrupted");
        }
        chat
    }

    fn message(&mut self, by: Speaker, parts: &[Part], helpers: &[Helper]) {
        if by == Speaker::User {
            // What the program added stands after the words.
            let text = parts.iter().find_map(|part| match part {
                Part::Text(text) => Some(text.clone()),
                _ => None,
            });
            let pictures = parts.iter().filter(|part| matches!(part, Part::Image(_)));
            self.user(text.unwrap_or_default(), pictures.count());
            return;
        }
        for part in parts {
            match part {
                Part::Text(text) if by == Speaker::Model => self.text(text),
                Part::ToolCall(call) => self.called(call.clone()),
                Part::ToolResult(result) => {
                    let shown = Shown::new(&result.content, result.is_error);
                    let started = started(&result.name, &shown);
                    self.done(&result.call_id, shown);
                    for helper in helpers.iter().filter(|h| started.contains(&h.name)) {
                        self.helper(helper);
                    }
                }
                _ => {}
            }
        }
    }

    fn push(&mut self, what: ItemKind) -> &mut Entry {
        // Text that was growing is whole now.
        self.entries.push(Entry {
            what,
            raw: String::new(),
            call: None,
            changed: true,
        });
        let last = self.entries.len() - 1;
        &mut self.entries[last]
    }

    pub fn user(&mut self, text: String, pictures: usize) {
        self.push(ItemKind::User { text, pictures });
    }

    fn text(&mut self, more: &str) {
        let last = self.entries.last();
        if !last.is_some_and(|entry| matches!(entry.what, ItemKind::Answer { .. })) {
            // Empty lines between two calls are no answer.
            if more.trim().is_empty() {
                return;
            }
            self.push(ItemKind::Answer { blocks: Vec::new() });
        }
        if let Some(entry) = self.entries.last_mut() {
            entry.raw.push_str(more);
            entry.changed = true;
        }
    }

    fn thought(&mut self, more: &str) {
        if let Some(Entry {
            what: ItemKind::Thought { text },
            changed,
            ..
        }) = self.entries.last_mut()
        {
            text.push_str(more);
            *changed = true;
        } else {
            let text = more.to_owned();
            self.push(ItemKind::Thought { text });
        }
    }

    fn step(&mut self, id: &str) -> Option<&mut Entry> {
        let mut entries = self.entries.iter_mut().rev();
        entries.find(|entry| entry.call.as_ref().is_some_and(|(call, _)| call.id == id))
    }

    fn writing(&mut self, id: String, name: String) {
        if matches!(name.as_str(), PLAN | REMEMBER) {
            return;
        }
        let entry = self.push(ItemKind::Step {
            tool: name.clone(),
            label: String::new(),
            state: StepState::Writing,
            pictures: 0,
            exported: None,
        });
        let call = ToolCall {
            id,
            name,
            arguments: Value::Null,
        };
        entry.call = Some((call, Shown::default()));
    }

    fn called(&mut self, call: ToolCall) {
        if matches!(call.name.as_str(), PLAN | REMEMBER) {
            return;
        }
        // Some servers count their calls anew in every answer: the id of a step that is over is free.
        let known = self.step(&call.id).is_some_and(|entry| {
            let over = [StepState::Done, StepState::Failed];
            matches!(&entry.what, ItemKind::Step { state, .. } if !over.contains(state))
        });
        if !known {
            self.writing(call.id.clone(), call.name.clone());
        }
        if let Some(entry) = self.step(&call.id) {
            if let ItemKind::Step { label, state, .. } = &mut entry.what {
                let given = call.arguments["label"].as_str().unwrap_or_default();
                *label = given.chars().take(120).collect();
                *state = StepState::Running;
            }
            entry.call = Some((call, Shown::default()));
            entry.changed = true;
        }
    }

    fn done(&mut self, id: &str, output: Shown) {
        let Some(entry) = self.step(id) else {
            return;
        };
        if let ItemKind::Step {
            tool,
            state,
            pictures,
            exported,
            ..
        } = &mut entry.what
        {
            if tool == "export" && !output.is_error {
                let result: Value = serde_json::from_str(&output.text).unwrap_or_default();
                *exported = result["exported"].as_str().map(str::to_owned);
            }
            *state = if output.is_error {
                StepState::Failed
            } else {
                StepState::Done
            };
            *pictures = output.pictures.len();
        }
        if let Some((_, shown)) = &mut entry.call {
            *shown = output;
        }
        entry.changed = true;
    }

    /// The plan stays where it began; there is one for a turn.
    fn plan(&mut self, steps: Vec<PlanStep>) {
        let since = |entry: &Entry| matches!(entry.what, ItemKind::End { .. });
        let start = self.entries.iter().rposition(since).unwrap_or(0);
        let mut turn = self.entries[start..].iter_mut();
        match turn.find(|entry| matches!(entry.what, ItemKind::Plan { .. })) {
            Some(entry) => {
                entry.what = ItemKind::Plan { steps };
                entry.changed = true;
            }
            None => {
                self.push(ItemKind::Plan { steps });
            }
        }
    }

    /// Shows what a helper is doing now, where it was shown first.
    pub fn helper(&mut self, helper: &Helper) {
        let row = HelperRow::new(helper);
        let mut entries = self.entries.iter_mut().rev();
        let known = entries
            .find(|entry| matches!(&entry.what, ItemKind::Helper(known) if known.name == row.name));
        match known {
            Some(entry) => {
                entry.what = ItemKind::Helper(row);
                entry.changed = true;
            }
            None => {
                self.push(ItemKind::Helper(row));
            }
        }
    }

    /// What the last request was about, if it did not get to its end: the step of its plan, or the
    /// user's words. Read from what is shown, so it is the same after a restart.
    pub fn unfinished(&self) -> Option<String> {
        let mut cut = false;
        for entry in self.entries.iter().rev() {
            match &entry.what {
                ItemKind::Note {
                    note: "interrupted",
                } => cut = true,
                ItemKind::End { outcome, .. } if !cut => {
                    if *outcome == Outcome::Finished {
                        return None;
                    }
                    cut = true;
                }
                ItemKind::Plan { steps } if cut => {
                    let doing = |step: &&PlanStep| step.state == plan::StepState::Doing;
                    if let Some(step) = steps.iter().find(doing) {
                        return Some(step.text.clone());
                    }
                }
                // Going on may have been cut off too.
                ItemKind::User { text, .. } if text != GO_ON => {
                    return cut.then(|| text.chars().take(MAX_ABOUT).collect());
                }
                ItemKind::User { .. } if !cut => return None,
                _ => {}
            }
        }
        None
    }

    fn note(&mut self, note: &'static str) {
        self.push(ItemKind::Note { note });
    }

    /// Whatever still looked busy is over.
    pub fn end(&mut self, turn: String, outcome: Outcome) {
        for entry in self.entries.iter_mut().rev() {
            match &mut entry.what {
                ItemKind::End { .. } => break,
                ItemKind::Step { state, .. }
                    if matches!(state, StepState::Writing | StepState::Running) =>
                {
                    *state = StepState::Failed;
                    entry.changed = true;
                }
                _ => {}
            }
        }
        let facts = self.facts();
        self.push(ItemKind::End {
            turn,
            outcome,
            facts,
        });
    }

    /// What happened since the last turn ended.
    fn facts(&self) -> Facts {
        let over = |entry: &Entry| matches!(entry.what, ItemKind::End { .. });
        let start = self.entries.iter().rposition(over).map_or(0, |at| at + 1);
        let mut facts = Facts::default();
        for entry in &self.entries[start..] {
            match (&entry.what, &entry.call) {
                (
                    ItemKind::Step {
                        state: StepState::Done,
                        ..
                    },
                    Some((call, shown)),
                ) => facts.add(call, &shown.text),
                (ItemKind::Plan { steps }, _) => {
                    let open = steps.iter().filter(|step| step.is_open());
                    facts.open = open.map(|step| step.text.clone()).collect();
                }
                _ => {}
            }
        }
        facts
    }

    /// Takes in what the agent reports, except the beginning and end of a turn.
    pub fn take(&mut self, event: Event) {
        match event {
            Event::Text(text) => self.text(&text),
            Event::Thought(text) => self.thought(&text),
            Event::ToolStarted { id, name } => self.writing(id, name),
            Event::ToolCalled(call) => self.called(call),
            Event::ToolDone { id, output } => self.done(&id, output),
            Event::Plan(steps) => self.plan(steps),
            Event::Shortened => self.note("shortened"),
            Event::Proposal(proposal) => {
                let Proposal {
                    note,
                    everywhere,
                    quote,
                } = proposal;
                self.push(ItemKind::Proposal {
                    note,
                    everywhere,
                    quote,
                    kept: None,
                });
            }
            Event::TurnStarted { .. }
            | Event::Delivered { .. }
            | Event::Used { .. }
            | Event::TurnEnded { .. } => {}
        }
    }

    /// Shows new questions of the desk, and marks those that are over. Returns whether there were
    /// any of either.
    pub fn ask(&mut self, open: &[Ask]) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if let ItemKind::Ask { ask, answer, .. } = &mut entry.what
                && answer.is_none()
                && !open.iter().any(|open| open.id == *ask)
            {
                *answer = Some("over".to_owned());
                entry.changed = true;
                changed = true;
            }
        }
        for new in open {
            let known =
                |entry: &Entry| matches!(entry.what, ItemKind::Ask { ask, .. } if ask == new.id);
            if self.entries.iter().any(known) {
                continue;
            }
            let question = match &new.what {
                Asked::Approval(approval) => Question::Approval {
                    tool: approval.tool.clone(),
                    effect: approval.effect,
                    arguments: approval.arguments.clone(),
                    server: approval.server.clone(),
                    may_repeat: approval.may_repeat,
                    parts: approval.parts.clone(),
                },
                Asked::Question(question) => Question::Choice {
                    question: question.question.clone(),
                    options: question.options.clone(),
                    versions: question.versions.clone(),
                },
                Asked::Models(offer) => Question::Models {
                    names: offer.names.clone(),
                    bytes: offer.bytes,
                    hosts: offer.hosts.clone(),
                },
            };
            self.push(ItemKind::Ask {
                ask: new.id,
                agent: new.agent.clone(),
                question,
                answer: None,
            });
            changed = true;
        }
        changed
    }

    pub fn answered(&mut self, id: u64, given: &str) {
        for entry in &mut self.entries {
            if let ItemKind::Ask { ask, answer, .. } = &mut entry.what
                && *ask == id
            {
                *answer = Some(given.to_owned());
                entry.changed = true;
            }
        }
    }

    /// The arguments and the result of a step, with the pictures the agent saw.
    pub fn details(&self, index: usize) -> Option<Value> {
        let (call, shown) = self.entries.get(index)?.call.as_ref()?;
        let pretty = serde_json::to_string_pretty(&call.arguments).unwrap_or_default();
        let cut = |text: &str| -> String { text.chars().take(MAX_ARGUMENTS).collect() };
        // The marks are for the model.
        let text = shown.text.trim_start_matches("<from_the_project>\n");
        let text = text.trim_end_matches("\n</from_the_project>");
        let nice = serde_json::from_str::<Value>(text).ok();
        let nice = nice.and_then(|value| serde_json::to_string_pretty(&value).ok());
        let pictures = shown.pictures.iter();
        let pictures: Vec<String> = pictures
            .map(|picture| {
                format!(
                    "data:{};base64,{}",
                    picture.mime,
                    STANDARD.encode(&picture.data)
                )
            })
            .collect();
        Some(json!({
            "arguments": cut(&pretty),
            "result": cut(nice.as_deref().unwrap_or(text)),
            "pictures": pictures,
        }))
    }

    /// The proposal at `index` that waits, and whether it is for every project.
    pub fn proposed(&self, index: usize) -> Option<(&str, bool)> {
        match &self.entries.get(index)?.what {
            ItemKind::Proposal {
                note,
                everywhere,
                kept: None,
                ..
            } => Some((note, *everywhere)),
            _ => None,
        }
    }

    pub fn decided(&mut self, index: usize, keep: bool) {
        if let Some(entry) = self.entries.get_mut(index)
            && let ItemKind::Proposal { kept, .. } = &mut entry.what
        {
            *kept = Some(keep);
            entry.changed = true;
        }
    }

    /// The file the step at `index` says it exported.
    pub fn exported(&self, index: usize) -> Option<&str> {
        match &self.entries.get(index)?.what {
            ItemKind::Step { exported, .. } => exported.as_deref(),
            _ => None,
        }
    }

    pub fn has_changes(&self) -> bool {
        self.reset || self.entries.iter().rev().any(|entry| entry.changed)
    }

    pub fn delta(&mut self) -> ChatDelta {
        let reset = std::mem::take(&mut self.reset);
        let mut items = Vec::new();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if !entry.changed && !reset {
                continue;
            }
            entry.changed = false;
            if let ItemKind::Answer { blocks } = &mut entry.what {
                *blocks = markdown::blocks(&entry.raw);
            }
            items.push(Item {
                index,
                what: entry.what.clone(),
            });
        }
        ChatDelta {
            reset,
            count: self.entries.len(),
            items,
        }
    }

    /// The next [`Chat::delta`] brings everything.
    pub fn start_over(&mut self) {
        self.reset = true;
    }
}

/// The names of the helpers that a call started.
fn started(tool: &str, output: &Shown) -> Vec<String> {
    let result: Value = match tool {
        DELEGATE => serde_json::from_str(&output.text).unwrap_or_default(),
        _ => return Vec::new(),
    };
    let started = result["started"].as_array().into_iter().flatten();
    let names = started.filter_map(|one| one["helper"].as_str());
    names.map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, name: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: json!({ "label": "Cut the intro" }),
        }
    }

    #[test]
    fn what_did_not_get_to_its_end_can_be_named() {
        let ended = |chat: &mut Chat, outcome| chat.end("t".into(), outcome);
        let mut chat = Chat::default();
        assert_eq!(chat.unfinished(), None);
        chat.user("Make it short".into(), 0);
        assert_eq!(chat.unfinished(), None, "it runs");
        ended(&mut chat, Outcome::Stopped);
        assert_eq!(chat.unfinished().unwrap(), "Make it short");
        // Cut off once more while it goes on: it is still about the same.
        chat.user(GO_ON.into(), 0);
        assert_eq!(chat.unfinished(), None, "it runs again");
        chat.note("interrupted");
        assert_eq!(chat.unfinished().unwrap(), "Make it short");
        let step = |text: &str, state| PlanStep {
            text: text.into(),
            state,
        };
        chat.user(GO_ON.into(), 0);
        chat.plan(vec![
            step("Find the pauses", plan::StepState::Done),
            step("Cut the intro", plan::StepState::Doing),
        ]);
        ended(&mut chat, Outcome::Stopped);
        assert_eq!(chat.unfinished().unwrap(), "Cut the intro");
        chat.user(GO_ON.into(), 0);
        ended(&mut chat, Outcome::Finished);
        assert_eq!(chat.unfinished(), None);
    }

    #[test]
    fn a_word_that_arrives_publishes_one_item() {
        let mut chat = Chat::default();
        for n in 0..500 {
            chat.user(format!("message {n}"), 0);
        }
        assert_eq!(chat.delta().items.len(), 500);
        chat.take(Event::Text("Hel".into()));
        chat.take(Event::Text("lo".into()));
        let delta = chat.delta();
        assert_eq!(
            (delta.reset, delta.count, delta.items.len()),
            (false, 501, 1)
        );
        assert!(serde_json::to_string(&delta).unwrap().contains("Hello"));
        assert!(!chat.has_changes());
        chat.start_over();
        assert_eq!(chat.delta().items.len(), 501);
    }

    #[test]
    fn a_step_goes_from_writing_to_done_in_one_place() {
        let mut chat = Chat::default();
        chat.take(Event::ToolStarted {
            id: "a".into(),
            name: "apply_edits".into(),
        });
        chat.take(Event::ToolCalled(call("a", "apply_edits")));
        let output = Shown {
            text: "<from_the_project>\n{\"revision\":3}\n</from_the_project>".into(),
            ..Shown::default()
        };
        chat.take(Event::ToolDone {
            id: "a".into(),
            output,
        });
        let delta = chat.delta();
        assert_eq!(delta.items.len(), 1);
        let ItemKind::Step { label, state, .. } = &delta.items[0].what else {
            panic!("{delta:?}");
        };
        assert_eq!((label.as_str(), *state), ("Cut the intro", StepState::Done));
        let details = chat.details(0).unwrap();
        assert_eq!(details["result"], "{\n  \"revision\": 3\n}");
        assert!(chat.details(9).is_none());
    }

    #[test]
    fn the_end_of_a_turn_tells_what_was_recorded() {
        let mut chat = Chat::default();
        let mut number = 0;
        let mut step =
            |chat: &mut Chat, name: &str, arguments: Value, output: &str, fails: bool| {
                number += 1;
                let id = number.to_string();
                chat.take(Event::ToolCalled(ToolCall {
                    id: id.clone(),
                    name: name.into(),
                    arguments,
                }));
                let output = Shown {
                    text: output.into(),
                    is_error: fails,
                    ..Shown::default()
                };
                chat.take(Event::ToolDone { id, output });
            };
        let facts = |chat: &mut Chat| {
            chat.end("t".into(), Outcome::Finished);
            match chat.delta().items.pop().unwrap().what {
                ItemKind::End { facts, .. } => facts,
                other => panic!("{other:?}"),
            }
        };
        let edits = json!({ "label": "Cut", "base_revision": 1, "edits": [
            { "do": "add_marker", "at": "1" }, { "do": "add_marker", "at": "2" }] });
        let mut dry = edits.clone();
        dry["dry_run"] = true.into();
        let report =
            r#"{"findings":[{"severity":"error"},{"severity":"warning"},{"severity":"note"}]}"#;

        // It looked first and changed something afterwards.
        step(&mut chat, "look", json!({}), "", false);
        step(&mut chat, "apply_edits", edits.clone(), "", false);
        step(&mut chat, "apply_edits", edits.clone(), "refused", true);
        step(&mut chat, "apply_edits", dry, "", false);
        let told = facts(&mut chat);
        assert_eq!((told.changes, told.after), (2, Looked::Nothing));

        step(&mut chat, "apply_edits", edits.clone(), "", false);
        step(&mut chat, "look", json!({}), "", false);
        assert_eq!(facts(&mut chat).after, Looked::Seen);

        step(&mut chat, "apply_edits", edits.clone(), "", false);
        step(&mut chat, "check_edit", json!({}), report, false);
        step(&mut chat, "look", json!({}), "", false);
        let told = facts(&mut chat);
        assert_eq!(
            (told.after, told.errors, told.warnings),
            (Looked::Checked, 1, 1)
        );

        // Nothing of the turns before counts.
        assert_eq!(facts(&mut chat), Facts::default());
    }

    /// The status of the interface goes by this: a question can come when nothing else changes.
    #[test]
    fn a_question_that_comes_or_goes_is_told_once() {
        let ask = Ask {
            id: 7,
            agent: "reframe".into(),
            what: Asked::Question(reframe_tools::Question {
                question: "Which one?".into(),
                options: vec!["A".into()],
                versions: Vec::new(),
            }),
        };
        let mut chat = Chat::default();
        assert!(!chat.ask(&[]));
        assert!(chat.ask(std::slice::from_ref(&ask)));
        assert!(!chat.ask(&[ask]));
        assert!(chat.ask(&[]));
        assert!(!chat.ask(&[]));
    }

    #[test]
    fn an_id_that_comes_back_is_another_step() {
        let mut chat = Chat::default();
        for tool in ["look", "apply_edits"] {
            chat.take(Event::ToolCalled(call("c", tool)));
            chat.done("c", Shown::default());
        }
        let steps: Vec<(&str, StepState)> = chat
            .entries
            .iter()
            .filter_map(|entry| match &entry.what {
                ItemKind::Step { tool, state, .. } => Some((tool.as_str(), *state)),
                _ => None,
            })
            .collect();
        assert_eq!(
            steps,
            [("look", StepState::Done), ("apply_edits", StepState::Done)]
        );
    }

    #[test]
    fn a_turn_that_ends_leaves_nothing_busy() {
        let mut chat = Chat::default();
        chat.take(Event::ToolCalled(call("a", "look")));
        chat.end("t".into(), Outcome::Stopped);
        let delta = chat.delta();
        assert!(matches!(
            delta.items[0].what,
            ItemKind::Step {
                state: StepState::Failed,
                ..
            }
        ));
    }
}
