//! The agent's hands: the tools of `reframe-tools`, through the desk of the open project.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use reframe_media::CancelToken;
use reframe_skills::Library;
use reframe_tools::desk::{Caller, Turn as DeskTurn};
use reframe_tools::{Call, DRAFT, Effect, Part, Tool, ToolError};
use serde_json::Value;

use crate::engine::{ToolOutput, Tools, TurnTag};
use crate::helpers::{Definition, Helper, Workshop};
use crate::model::{Block, Cancel, Media, ToolCall, ToolSpec};
use crate::skills::Skilled;

pub struct ProjectTools {
    caller: Caller,
    specs: Vec<ToolSpec>,
}

impl ProjectTools {
    /// Offers the tools `offered` lets through, and no others. What a call may do, the desk checks.
    pub fn new(caller: Caller, offered: impl Fn(&Tool) -> bool) -> ProjectTools {
        ProjectTools::with_drafts(caller, |tool| tool.name != DRAFT && offered(tool))
    }

    /// The same for an agent whose helpers make drafts.
    pub fn with_drafts(caller: Caller, offered: impl Fn(&Tool) -> bool) -> ProjectTools {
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
                    Part::Mp4(bytes) => Block::Video(Media {
                        mime: "video/mp4".to_owned(),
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
/// one writer, which is the agent they work for. One that edits does it in a draft.
pub struct ProjectWorkshop {
    caller: Caller,
    skills: Library,
    offered: fn(&Tool) -> bool,
    /// Of the helpers that edit, by their names.
    drafts: Mutex<BTreeMap<String, u32>>,
}

impl ProjectWorkshop {
    /// `offered`: what the main agent is offered. A helper is not offered more.
    pub fn new(caller: Caller, skills: Library, offered: fn(&Tool) -> bool) -> ProjectWorkshop {
        ProjectWorkshop {
            caller,
            skills,
            offered,
            drafts: Mutex::default(),
        }
    }

    fn drafts(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, u32>> {
        self.drafts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What helpers may do in the project itself, and in a draft.
const IN_PROJECT: Effect = Effect::View;
const IN_DRAFT: Effect = Effect::Edit;

impl Workshop for ProjectWorkshop {
    fn tools(
        &self,
        helper: &Helper,
        definition: &Definition,
        sees: bool,
    ) -> Result<Box<dyn Tools>, String> {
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
        let (name, wanted) = (&helper.name, &definition.tools);
        let (caller, most) = if definition.drafts {
            let label = helper.task.lines().last().unwrap_or_default();
            let seat = self.caller.draft_helper(name, label, wanted);
            let (caller, draft) = seat.map_err(|error| error.message)?;
            self.drafts().insert(name.clone(), draft);
            (caller, IN_DRAFT)
        } else {
            (self.caller.helper(name, wanted, IN_PROJECT), IN_PROJECT)
        };
        let offered = |tool: &Tool| {
            definition.tools.iter().any(|wanted| wanted == tool.name)
                && tool.effect <= most
                && (sees || tool.name != "look")
                && (self.offered)(tool)
                // Their model may not take video, and it costs more than the rest together.
                && tool.name != "watch"
        };
        let tools = ProjectTools::new(caller, offered);
        Ok(Box::new(Skilled::new(
            tools,
            self.skills.only(&definition.skills),
        )))
    }

    fn draft(&self, name: &str) -> Option<u32> {
        self.drafts().get(name).copied()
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
