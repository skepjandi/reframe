//! The agent's hands: the tools of `reframe-tools`, through the desk of the open project.

use std::sync::Arc;

use reframe_media::CancelToken;
use reframe_tools::desk::{Caller, Turn as DeskTurn};
use reframe_tools::{Call, Effect, Part, Tool, ToolError};

use crate::engine::{ToolOutput, Tools, TurnTag};
use crate::model::{Block, Cancel, Media, ToolCall, ToolSpec};

pub struct ProjectTools {
    caller: Caller,
    specs: Vec<ToolSpec>,
}

impl ProjectTools {
    /// Offers the tools `offered` lets through; the desk checks each call again.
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
