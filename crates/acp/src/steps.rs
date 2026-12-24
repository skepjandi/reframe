//! Turns what an agent reports into the events of our own agent, so the chat shows both alike.

use std::collections::BTreeMap;

use agent_client_protocol::v1::schema::{
    ContentBlock, PlanEntryStatus, StopReason, ToolCall as TheirCall, ToolCallContent,
    ToolCallStatus, ToolCallUpdate, ToolKind,
};
use reframe_agent::conversation::{LimitKind, Outcome};
use reframe_agent::engine::{Event, Shown};
use reframe_agent::model::{ModelError, ToolCall};
use reframe_agent::plan::{PlanStep, StepState};
use serde_json::{Value, json};

/// The name our MCP server has at the agent.
pub(crate) const SERVER: &str = "reframe";
const MAX_TITLE: usize = 200;
const MAX_RESULT: usize = 16 * 1024;
const MAX_STEPS: usize = 200;
const MAX_ARGUMENTS: usize = 64 * 1024;

pub(crate) fn short(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Which of our tools a call is, by the ways agents write the tool of a server. Only the whole text
/// counts: a call that merely mentions one of ours is not ours.
pub(crate) fn own_tool<'a>(written: &str, tools: &'a [String]) -> Option<&'a str> {
    let ours = |tool: &&String| {
        [
            format!("mcp__{SERVER}__{tool}"),
            format!("mcp.{SERVER}.{tool}"),
            format!("{SERVER}_{tool}"),
            format!("{SERVER}__{tool}"),
            format!("{SERVER}.{tool}"),
            format!("{SERVER}/{tool}"),
            format!("Tool: {SERVER}/{tool}"),
            format!("{tool} ({SERVER} MCP Server)"),
        ]
        .iter()
        .any(|way| way == written)
    };
    tools.iter().find(ours).map(String::as_str)
}

#[derive(Debug, Clone)]
struct Step {
    title: String,
    name: Option<String>,
    kind: ToolKind,
    input: Option<Value>,
    content: Vec<ToolCallContent>,
    output: Option<Value>,
    called: bool,
    done: bool,
}

impl Step {
    fn own<'a>(&self, tools: &'a [String]) -> Option<&'a str> {
        // The title of a command is the command.
        if self.kind == ToolKind::Execute {
            return None;
        }
        let name = self.name.as_deref().and_then(|name| own_tool(name, tools));
        name.or_else(|| own_tool(&self.title, tools))
    }

    fn shown_name(&self, tools: &[String]) -> String {
        let own = self.own(tools).map(str::to_owned);
        own.unwrap_or_else(|| short(&self.title, MAX_TITLE))
    }

    fn arguments(&self) -> Value {
        match &self.input {
            Some(input @ Value::Object(_)) if input.to_string().len() <= MAX_ARGUMENTS => {
                input.clone()
            }
            Some(Value::Object(_)) | None => json!({}),
            Some(other) => json!({ "input": short(&other.to_string(), MAX_RESULT) }),
        }
    }

    fn result(&self, failed: bool) -> Shown {
        let mut text = String::new();
        for part in &self.content {
            let line = match part {
                ToolCallContent::Content(content) => match &content.content {
                    ContentBlock::Text(words) => words.text.clone(),
                    _ => continue,
                },
                ToolCallContent::Diff(diff) => format!("changed {}", diff.path.display()),
                _ => continue,
            };
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&line);
        }
        if let (true, Some(output)) = (text.is_empty(), &self.output) {
            text = match output {
                Value::String(output) => output.clone(),
                other => other.to_string(),
            };
        }
        Shown {
            is_error: failed,
            text: short(&text, MAX_RESULT),
            pictures: Vec::new(),
        }
    }
}

/// The tool calls of a turn.
#[derive(Debug, Default)]
pub(crate) struct Steps(BTreeMap<String, Step>);

impl Steps {
    pub(crate) fn begin(&mut self, call: TheirCall, tools: &[String]) -> Vec<Event> {
        let id = call.tool_call_id.to_string();
        if self.0.len() >= MAX_STEPS && !self.0.contains_key(&id) {
            self.0.retain(|_, step| !step.done);
        }
        let new = !self.0.contains_key(&id);
        let step = Step {
            title: call.title,
            name: call.name,
            kind: call.kind,
            input: call.raw_input,
            content: call.content,
            output: call.raw_output,
            called: false,
            done: false,
        };
        if !new {
            return Vec::new();
        }
        let mut events = vec![Event::ToolStarted {
            id: id.clone(),
            name: step.shown_name(tools),
        }];
        self.0.insert(id.clone(), step);
        events.extend(self.moved(&id, Some(call.status), tools));
        events
    }

    pub(crate) fn change(&mut self, update: ToolCallUpdate, tools: &[String]) -> Vec<Event> {
        let id = update.tool_call_id.to_string();
        let fields = update.fields;
        let mut events = Vec::new();
        if !self.0.contains_key(&id) {
            let title = fields.title.clone().unwrap_or_default();
            events = self.begin(TheirCall::new(update.tool_call_id, title), tools);
        }
        if let Some(step) = self.0.get_mut(&id) {
            step.title = fields.title.unwrap_or(std::mem::take(&mut step.title));
            step.name = fields.name.or(step.name.take());
            step.kind = fields.kind.unwrap_or(step.kind);
            step.input = fields.raw_input.or(step.input.take());
            step.output = fields.raw_output.or(step.output.take());
            if let Some(content) = fields.content {
                step.content = content;
            }
        }
        events.extend(self.moved(&id, fields.status, tools));
        events
    }

    fn moved(&mut self, id: &str, to: Option<ToolCallStatus>, tools: &[String]) -> Vec<Event> {
        let Some(step) = self.0.get_mut(id).filter(|step| !step.done) else {
            return Vec::new();
        };
        let ended = matches!(to, Some(ToolCallStatus::Completed | ToolCallStatus::Failed));
        let mut events = Vec::new();
        let written = matches!(&step.input, Some(Value::Object(input)) if !input.is_empty());
        if !step.called && (written || ended) {
            step.called = true;
            events.push(Event::ToolCalled(ToolCall {
                id: id.to_owned(),
                name: step.shown_name(tools),
                arguments: step.arguments(),
            }));
        }
        if ended {
            step.done = true;
            events.push(Event::ToolDone {
                id: id.to_owned(),
                output: step.result(to == Some(ToolCallStatus::Failed)),
            });
        }
        events
    }

    /// What a permission is asked for, and whether it is one of our own tools.
    pub(crate) fn asked(&self, update: &ToolCallUpdate, tools: &[String]) -> (String, bool) {
        let known = self.0.get(&update.tool_call_id.to_string());
        let mut step = known.cloned().unwrap_or(Step {
            title: String::new(),
            name: None,
            kind: ToolKind::Other,
            input: None,
            content: Vec::new(),
            output: None,
            called: false,
            done: false,
        });
        let fields = &update.fields;
        step.title = fields.title.clone().unwrap_or(step.title);
        step.name = fields.name.clone().or(step.name);
        step.kind = fields.kind.unwrap_or(step.kind);
        (step.shown_name(tools), step.own(tools).is_some())
    }

    /// The turn is over: whatever still ran did not finish.
    pub(crate) fn end(&mut self) -> Vec<Event> {
        let open = std::mem::take(&mut self.0);
        let open = open.into_iter().filter(|(_, step)| !step.done);
        open.map(|(id, step)| Event::ToolDone {
            id,
            output: step.result(true),
        })
        .collect()
    }
}

pub(crate) fn plan(entries: Vec<agent_client_protocol::v1::schema::PlanEntry>) -> Event {
    let steps = entries.into_iter().take(50).map(|entry| PlanStep {
        text: short(&entry.content, MAX_TITLE),
        state: match entry.status {
            PlanEntryStatus::Completed => StepState::Done,
            PlanEntryStatus::InProgress => StepState::Doing,
            _ => StepState::Todo,
        },
    });
    Event::Plan(steps.collect())
}

pub(crate) fn outcome(reason: StopReason) -> Outcome {
    match reason {
        StopReason::Cancelled => Outcome::Stopped,
        StopReason::MaxTokens => Outcome::Limit(LimitKind::Tokens),
        StopReason::MaxTurnRequests => Outcome::Limit(LimitKind::Rounds),
        StopReason::Refusal => Outcome::Failed {
            code: ModelError::Refused.code().to_owned(),
            message: ModelError::Refused.to_string(),
        },
        _ => Outcome::Finished,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_name_makes_a_call_ours() {
        let tools = ["export".to_owned(), "apply_edits".to_owned()];
        for ours in [
            "mcp__reframe__export",
            "reframe_export",
            "export (reframe MCP Server)",
        ] {
            assert_eq!(own_tool(ours, &tools), Some("export"), "{ours}");
        }
        for not in [
            "export",
            "mcp__other__reframe_export",
            "mcp__reframe__export; rm -rf /",
            "run mcp__reframe__export",
            "mcp__reframe__delete_everything",
        ] {
            assert_eq!(own_tool(not, &tools), None, "{not}");
        }
        let mut steps = Steps::default();
        let command = TheirCall::new("1", "mcp__reframe__export").kind(ToolKind::Execute);
        steps.begin(command, &tools);
        let update = ToolCallUpdate::new("1", Default::default());
        assert!(!steps.asked(&update, &tools).1, "a command of that name");
    }

    #[test]
    fn a_call_is_told_once_with_its_arguments_and_ends_once() {
        let tools = ["apply_edits".to_owned()];
        let mut steps = Steps::default();
        let begun = steps.begin(TheirCall::new("1", "mcp__reframe__apply_edits"), &tools);
        assert_eq!(begun.len(), 1, "its arguments are not there yet");
        let update = |value: Value| -> ToolCallUpdate {
            let mut update = value;
            update["toolCallId"] = "1".into();
            serde_json::from_value(update).unwrap_or_else(|error| unreachable!("{error}"))
        };
        let called = steps.change(update(json!({ "rawInput": { "label": "x" } })), &tools);
        assert!(matches!(&called[..], [Event::ToolCalled(call)]
            if call.name == "apply_edits" && call.arguments["label"] == "x"));
        let done = json!({ "status": "completed", "rawOutput": "fine" });
        let ended = steps.change(update(done.clone()), &tools);
        assert!(matches!(&ended[..], [Event::ToolDone { output, .. }]
            if output.text == "fine" && !output.is_error));
        assert!(steps.change(update(done), &tools).is_empty());
        assert!(steps.end().is_empty());
        steps.begin(TheirCall::new("2", "Read"), &tools);
        assert!(matches!(&steps.end()[..], [Event::ToolDone { output, .. }] if output.is_error));
    }
}
