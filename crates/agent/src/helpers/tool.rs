//! The tools around helpers: what the main agent starts them with, and how a helper reports.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::definition::Definition;
use super::runtime::{Helpers, Workshop};
use super::schema;
use crate::engine::{Note, ToolOutput, Tools, TurnTag};
use crate::model::{Cancel, ToolCall, ToolSpec, Usage};

pub const DELEGATE: &str = "delegate";
pub const HELPER: &str = "helper";
const REPORT: &str = "report";
/// About 3,000 tokens: the main conversation grows by this.
const MAX_RESULT: usize = 12_000;
const MAX_TASKS: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delegate {
    context: Option<String>,
    tasks: Vec<Task>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    agent: String,
    task: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Talk {
    helper: String,
    #[serde(rename = "do")]
    what: What,
    message: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Ask,
    Stop,
}

fn answer(result: Result<Value, String>) -> ToolOutput {
    match result {
        Ok(value) => ToolOutput::text(value.to_string()),
        Err(reason) => ToolOutput::error(reason),
    }
}

/// The main agent's tools, with helpers.
pub struct Delegating<T> {
    tools: T,
    helpers: Helpers,
}

impl<T: Tools> Delegating<T> {
    pub fn new(tools: T, helpers: Helpers) -> Delegating<T> {
        Delegating { tools, helpers }
    }

    fn delegate(&self, turn: &TurnTag, arguments: &Value) -> Result<Value, String> {
        let wanted = Delegate::deserialize(arguments).map_err(|error| error.to_string())?;
        if wanted.tasks.is_empty() || wanted.tasks.len() > MAX_TASKS {
            return Err(format!("give 1 to {MAX_TASKS} tasks"));
        }
        let mut started = Vec::new();
        for Task { agent, task } in wanted.tasks {
            let task = match &wanted.context {
                Some(context) => format!("{context}\n\nYour task: {task}"),
                None => task,
            };
            started.push(match self.helpers.start(&turn.name, &agent, &task) {
                Ok(name) => json!({ "helper": name }),
                Err(reason) => json!({ "agent": agent, "not_started": reason }),
            });
        }
        if started.iter().all(|one| one.get("helper").is_none()) {
            return Err(Value::from(started).to_string());
        }
        Ok(json!({
            "started": started,
            "next": "their results come to you by themselves; go on with other work, or end your answer to wait",
        }))
    }

    fn talk(&self, turn: &TurnTag, arguments: &Value) -> Result<Value, String> {
        let talk = Talk::deserialize(arguments).map_err(|error| error.to_string())?;
        match talk.what {
            What::Stop => {
                let stopped = self.helpers.stop(&talk.helper);
                Ok(json!({ "stopped": stopped }))
            }
            What::Ask => {
                let message = talk.message.ok_or("`message` is missing")?;
                self.helpers
                    .tell(&talk.helper, Some(&turn.name), &message)?;
                Ok(json!({ "asked": talk.helper, "next": "the result comes by itself" }))
            }
        }
    }

    fn own(&self) -> Vec<ToolSpec> {
        let roster = self.helpers.roster().all();
        if roster.is_empty() {
            return Vec::new();
        }
        let mut about = "Give parts of the work to helpers that work beside you and bring back a short result. \
Worth it for reading a lot, or for several things that do not depend on each other; not for what you can do in two or three steps. \
A helper knows nothing of this conversation: its task has to say everything, with the numbers of media and clips. \
Helpers:".to_owned();
        for one in roster {
            about.push_str(&format!("\n- {}: {}", one.name, one.description));
        }
        let text = |about: &str| json!({ "type": "string", "description": about });
        let delegate = ToolSpec {
            name: DELEGATE.to_owned(),
            description: about,
            parameters: json!({
                "type": "object",
                "properties": {
                    "context": text("What all of them need to know"),
                    "tasks": { "type": "array", "items": {
                        "type": "object",
                        "properties": { "agent": { "type": "string" }, "task": { "type": "string" } },
                        "required": ["agent", "task"],
                        "additionalProperties": false
                    } }
                },
                "required": ["tasks"],
                "additionalProperties": false
            }),
        };
        let helper = ToolSpec {
            name: HELPER.to_owned(),
            description: "Ask a helper you started something more, which it answers with all it knows, or stop it.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "helper": text("Its name, such as scout-1"),
                    "do": { "type": "string", "enum": ["ask", "stop"] },
                    "message": text("What to ask")
                },
                "required": ["helper", "do"],
                "additionalProperties": false
            }),
        };
        vec![delegate, helper]
    }
}

impl<T: Tools> Tools for Delegating<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        specs.extend(self.own());
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        !matches!(call.name.as_str(), DELEGATE | HELPER) && self.tools.only_reads(call)
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        match call.name.as_str() {
            DELEGATE => answer(self.delegate(turn, &call.arguments)),
            HELPER => answer(self.talk(turn, &call.arguments)),
            _ => self.tools.call(turn, call, cancel),
        }
    }

    fn start_skill(&self, name: &str) -> Result<String, String> {
        self.tools.start_skill(name)
    }

    fn others_used(&self, turn: &TurnTag) -> (Usage, Option<u64>) {
        self.helpers.used(&turn.name)
    }

    fn news(&self, turn: &TurnTag, wait: Duration) -> Option<Vec<Note>> {
        self.helpers.news(&turn.name, wait)
    }

    fn end_turn(&self, turn: &TurnTag) {
        self.helpers.end_turn(&turn.name);
        self.tools.end_turn(turn);
    }
}

/// A helper's tools, and the one it reports with.
pub(super) struct Reporting {
    tools: Option<Box<dyn Tools>>,
    schema: Value,
    workshop: Arc<dyn Workshop>,
    result: Mutex<Option<Value>>,
}

impl Reporting {
    pub fn new(
        tools: Box<dyn Tools>,
        definition: &Definition,
        workshop: Arc<dyn Workshop>,
    ) -> Reporting {
        Reporting {
            tools: Some(tools),
            schema: definition.result.clone(),
            workshop,
            result: Mutex::default(),
        }
    }

    /// Nothing but the report is left.
    pub fn only_report(self) -> Reporting {
        Reporting {
            tools: None,
            ..self
        }
    }

    pub fn is_last(&self) -> bool {
        self.tools.is_none()
    }

    pub fn take(&self) -> Option<Value> {
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn report(&self, result: &Value) -> ToolOutput {
        if let Err(reason) = schema::check(&self.schema, result) {
            return ToolOutput::error(format!("{reason}. Report again in the right shape"));
        }
        if let Err(reason) = self.workshop.check(result) {
            return ToolOutput::error(format!("{reason}. Look again and report what is there"));
        }
        let length = result.to_string().len();
        if length > MAX_RESULT {
            return ToolOutput::error(format!(
                "{length} letters are too many; report the best in {MAX_RESULT}"
            ));
        }
        *self.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(result.clone());
        ToolOutput::text("thank you")
    }
}

impl Tools for Reporting {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self
            .tools
            .as_ref()
            .map(|tools| tools.specs())
            .unwrap_or_default();
        specs.push(ToolSpec {
            name: REPORT.to_owned(),
            description: "Give your result. This ends your work.".to_owned(),
            parameters: self.schema.clone(),
        });
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name != REPORT
            && self
                .tools
                .as_ref()
                .is_some_and(|tools| tools.only_reads(call))
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        match &self.tools {
            _ if call.name == REPORT => self.report(&call.arguments),
            // Helpers do not start helpers, whatever their file says.
            _ if matches!(call.name.as_str(), DELEGATE | HELPER) => ToolOutput::error(
                "a helper cannot start helpers; do it yourself or report what is missing",
            ),
            Some(tools) => tools.call(turn, call, cancel),
            None => ToolOutput::error("only `report` is left"),
        }
    }

    fn is_over(&self) -> bool {
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn end_turn(&self, turn: &TurnTag) {
        if let Some(tools) = &self.tools {
            tools.end_turn(turn);
        }
    }
}
