//! What an agent may do without asking. Every call passes here before it reaches the project: from
//! the built-in agent, from its helpers and from programs that connect.
//!
//! It is written for a model that has been fooled. What an agent reads (speech, captions, file
//! names, web pages) can hold instructions, so nothing here depends on the model behaving well.

use std::collections::{BTreeMap, BTreeSet};

use reframe_session::state::EditorState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Code, Result, ToolError};
use crate::{Call, Effect, Started};

/// How much the user leaves to the agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// It reads and suggests, and changes nothing.
    Plan,
    /// It edits the project, which can be undone, and asks for the rest.
    #[default]
    Edit,
    /// It asks before every edit.
    Ask,
}

/// Something the user has to allow. It shows what will really happen, not what the model says about
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Approval {
    /// Names it when the user answers.
    pub id: u64,
    pub tool: String,
    pub effect: Effect,
    /// The arguments as they will be used, by name.
    pub arguments: Vec<(String, String)>,
}

/// The user's answer. Nothing that a model, a skill or another program sends leads here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Once,
    /// This tool, until the conversation ends.
    Conversation,
    No,
}

/// What became of a call.
pub enum Step {
    Started(Started),
    /// Nothing happened yet. Answer with [`Policy::decide`].
    Ask(Approval),
}

#[derive(Debug, Clone, Default)]
pub struct Policy {
    mode: Mode,
    /// Tools the user allowed for this conversation.
    allowed: BTreeSet<&'static str>,
    /// Calls that wait for an answer, exactly as they were shown.
    waiting: BTreeMap<u64, Call>,
    next: u64,
    /// Nobody is there to ask, so what would be asked is refused.
    alone: bool,
    limits: Limits,
}

/// What a helper gets at most. It never gets more than the agent that started it.
#[derive(Debug, Clone, Default)]
struct Limits {
    /// All tools without it.
    tools: Option<BTreeSet<&'static str>>,
    /// Everything without it.
    effect: Option<Effect>,
}

impl Policy {
    pub fn new(mode: Mode) -> Policy {
        Policy {
            mode,
            ..Policy::default()
        }
    }

    /// For a run without anybody to ask. `allowed` names tools that whoever started the program
    /// allowed beforehand.
    pub fn alone(mode: Mode, allowed: impl IntoIterator<Item = &'static str>) -> Policy {
        Policy {
            mode,
            alone: true,
            allowed: allowed.into_iter().collect(),
            ..Policy::default()
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The user changed the mode. What waits for an answer is judged anew.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.waiting.clear();
    }

    /// The rights of a helper: some of the tools of this one, up to `effect`. It inherits no
    /// approvals, and what it asks for is asked in the open.
    #[must_use]
    pub fn narrowed(&self, tools: &[&str], effect: Effect) -> Policy {
        let known = crate::catalogue().into_iter().map(|tool| tool.name);
        let tools = known.filter(|name| tools.contains(name) && self.offers(name));
        Policy {
            mode: self.mode,
            alone: self.alone,
            limits: Limits {
                tools: Some(tools.collect()),
                effect: Some(self.limits.effect.map_or(effect, |limit| limit.min(effect))),
            },
            ..Policy::default()
        }
    }

    /// Whether the tool is there at all. A tool that is not offered is not in the request either.
    pub fn offers(&self, tool: &str) -> bool {
        let tools = &self.limits.tools;
        tools.as_ref().is_none_or(|tools| tools.contains(tool))
    }

    /// Checks a call and starts it if it is allowed.
    pub fn start(
        &mut self,
        state: &mut EditorState,
        turn: &str,
        tool: &str,
        arguments: &Value,
    ) -> Result<Step> {
        let call = Call::parse(tool, arguments)?;
        if !self.offers(call.name()) {
            return Err(refused("this tool was not given to you"));
        }
        let effect = call.effect();
        if self.limits.effect.is_some_and(|limit| effect > limit) {
            return Err(refused("this is more than you may do"));
        }
        if self.may(&call, effect)? {
            return Ok(Step::Started(call.start(state, turn)?));
        }
        if self.alone {
            return Err(refused(
                "nobody is there to allow this; it has to be allowed when the program is started",
            ));
        }
        self.next += 1;
        let approval = Approval {
            id: self.next,
            tool: call.name().to_owned(),
            effect,
            arguments: shown(arguments),
        };
        self.waiting.insert(self.next, call);
        Ok(Step::Ask(approval))
    }

    /// Whether a call may start without asking.
    fn may(&self, call: &Call, effect: Effect) -> Result<bool> {
        Ok(match (effect, self.mode) {
            (Effect::Read | Effect::View, _) => true,
            (_, Mode::Plan) => {
                return Err(refused(
                    "the user chose to plan first: describe the edit, do not make it",
                ));
            }
            (Effect::Edit, Mode::Edit) => true,
            (Effect::Edit, Mode::Ask) | (Effect::File, _) => self.allowed.contains(call.name()),
            // Money and other computers are asked for every single time.
            (Effect::Network | Effect::Cost, _) => false,
        })
    }

    /// The user answered. Starts exactly the call that was shown.
    pub fn decide(
        &mut self,
        id: u64,
        decision: Decision,
        state: &mut EditorState,
        turn: &str,
    ) -> Result<Started> {
        let call = self.waiting.remove(&id);
        let call = call.ok_or_else(|| ToolError::not_now("this question is over"))?;
        match decision {
            Decision::No => return Err(refused("the user said no")),
            Decision::Conversation if call.effect() <= Effect::File => {
                self.allowed.insert(call.name());
            }
            Decision::Conversation | Decision::Once => {}
        }
        call.start(state, turn)
    }

    /// Forgets the questions of a turn that ended.
    pub fn drop_questions(&mut self) {
        self.waiting.clear();
    }
}

fn refused(reason: &str) -> ToolError {
    ToolError::new(Code::Refused, reason)
}

/// Arguments as a person reads them, none left out and none shortened silently.
fn shown(arguments: &Value) -> Vec<(String, String)> {
    let fields = arguments.as_object().into_iter().flatten();
    let fields = fields.map(|(name, value)| {
        let text = match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        let length = text.chars().count();
        let text = if length > 2000 {
            let start: String = text.chars().take(2000).collect();
            format!("{start}… (and {} more letters)", length - 2000)
        } else {
            text
        };
        (name.clone(), text)
    });
    fields.collect()
}
