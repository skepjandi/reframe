//! The visible plan of longer work.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::ToolSpec;

pub const PLAN: &str = "plan";
const MAX_STEPS: usize = 20;
const MAX_LETTERS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Todo,
    Doing,
    Done,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanStep {
    pub text: String,
    pub state: StepState,
}

impl PlanStep {
    /// Neither done nor given up.
    pub fn is_open(&self) -> bool {
        matches!(self.state, StepState::Todo | StepState::Doing)
    }
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: PLAN.to_owned(),
        description: "Show the user what you are going to do, for work of three steps or more. Give the whole list every time, and mark what is done as you go.".to_owned(),
        parameters: json!({
            "type": "object",
            "properties": { "steps": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "state": { "type": "string", "enum": ["todo", "doing", "done", "dropped"] }
                    },
                    "required": ["text", "state"],
                    "additionalProperties": false
                }
            } },
            "required": ["steps"],
            "additionalProperties": false
        }),
    }
}

pub fn parse(arguments: &Value) -> Result<Vec<PlanStep>, String> {
    let steps: Vec<PlanStep> =
        Deserialize::deserialize(&arguments["steps"]).map_err(|error| error.to_string())?;
    let short =
        |step: &PlanStep| !step.text.trim().is_empty() && step.text.chars().count() <= MAX_LETTERS;
    if steps.is_empty() || steps.len() > MAX_STEPS || !steps.iter().all(short) {
        return Err(format!(
            "a plan has 1 to {MAX_STEPS} steps of at most {MAX_LETTERS} letters"
        ));
    }
    Ok(steps)
}
