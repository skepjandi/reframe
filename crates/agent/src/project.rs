//! The agent's hands: the tools of `reframe-tools`, through the desk of the open project.

use std::sync::Arc;

use reframe_media::CancelToken;
use reframe_skills::Library;
use reframe_tools::desk::{Caller, Turn as DeskTurn};
use reframe_tools::{Call, Effect, Part, Tool, ToolError};
use serde_json::Value;

use crate::engine::{ToolOutput, Tools, TurnTag};
use crate::helpers::{Definition, Workshop};
use crate::model::{Block, Cancel, Media, ToolCall, ToolSpec};
use crate::skills::Skilled;

pub struct ProjectTools {
    caller: Caller,
    specs: Vec<ToolSpec>,
}

impl ProjectTools {
    /// Offers the tools `offered` lets through, and no others. What a call may do, the desk checks.
    pub fn new(caller: Caller, offered: impl Fn(&Tool) -> bool) -> ProjectTools {
        let tools = reframe_tools::catalogue().into_iter();
        let specs = tools.filter(offered).map(|tool| ToolSpec {
            name: tool.name.to_owned(),
            description: tool.description.to_owned(),
            parameters: tool.parameters,
        });
        ProjectTools {
            caller,
            specs: specs.collect(),
        }
    }
}

impl Tools for ProjectTools {
    fn specs(&self) -> Vec<ToolSpec> {
        self.specs.clone()
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        let parsed = Call::parse(&call.name, &call.arguments);
        parsed.is_ok_and(|call| call.effect() == Effect::Read)
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        // A question to a user who is not there would wait for ever.
        if !self.specs.iter().any(|spec| spec.name == call.name) {
            return ToolOutput::error(format!("the tool {:?} was not given to you", call.name));
        }
        let token = CancelToken::new();
        let theirs = token.clone();
        let _hook = cancel.on_cancel(move || theirs.cancel());
        let turn = DeskTurn {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        match self
            .caller
            .call(&turn, &call.name, call.arguments.clone(), &token)
        {
            Ok(reply) => {
                let content = reply.parts.into_iter().map(|part| match part {
                    Part::Text(text) => Block::Text(text),
                    Part::Jpeg(bytes) => Block::Image(Media {
                        mime: "image/jpeg".to_owned(),
                        data: Arc::from(bytes),
                    }),
                });
                ToolOutput {
                    content: content.collect(),
                    is_error: false,
                }
            }
            Err(error) => ToolOutput::error(told(&error)),
        }
    }

    fn end_turn(&self, turn: &TurnTag) {
        self.caller.end_turn(&turn.name);
    }
}

fn told(error: &ToolError) -> String {
    serde_json::to_string(error).unwrap_or_else(|_| error.message.clone())
}

/// Gives helpers a seat at the desk of the open project. They look, listen and ask; one timeline has
/// one writer, which is the agent they work for.
pub struct ProjectWorkshop {
    pub caller: Caller,
    pub skills: Library,
    /// What the main agent is offered. A helper is not offered more.
    pub offered: fn(&Tool) -> bool,
}

const MOST: Effect = Effect::View;

impl Workshop for ProjectWorkshop {
    fn tools(&self, name: &str, definition: &Definition) -> Result<Box<dyn Tools>, String> {
        let known = reframe_tools::catalogue();
        let unknown = definition
            .tools
            .iter()
            .find(|tool| known.iter().all(|known| known.name != **tool));
        if let Some(tool) = unknown {
            return Err(format!(
                "the helper {} wants a tool that does not exist: {tool}",
                definition.name
            ));
        }
        let caller = self.caller.helper(name, &definition.tools, MOST);
        let offered = |tool: &Tool| {
            definition.tools.iter().any(|wanted| wanted == tool.name)
                && tool.effect <= MOST
                && (self.offered)(tool)
        };
        let tools = ProjectTools::new(caller, offered);
        Ok(Box::new(Skilled::new(
            tools,
            self.skills.only(&definition.skills),
        )))
    }

    fn is_worth_it(&self, definition: &Definition) -> Result<(), String> {
        let least = f64::from(definition.least_footage) * 60.0;
        let footage = self.caller.footage().ok_or(GONE)?;
        if footage.seconds() < least {
            return Err(format!(
                "all footage together is shorter than {} minutes; read it yourself, which costs less",
                definition.least_footage
            ));
        }
        Ok(())
    }

    fn check(&self, result: &Value) -> Result<(), String> {
        self.caller.footage().ok_or(GONE)?.check(result)
    }
}

const GONE: &str = "the project is not open any more";
