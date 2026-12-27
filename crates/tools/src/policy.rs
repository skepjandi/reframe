//! What an agent may do without asking. Every call passes here before it reaches the project: from
//! the built-in agent, from its helpers and from programs that connect.
//!
//! It is written for a model that has been fooled. What an agent reads (speech, captions, file
//! names, web pages) can hold instructions, so nothing here depends on the model behaving well.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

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

/// The most that is sent to a tool from outside at once.
const MAX_SENT: usize = 8_000;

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
    /// The server of the user that gets them, for a tool from outside.
    pub server: Option<String>,
    /// Whether it can be allowed for the rest of the conversation.
    pub may_repeat: bool,
    /// What is asked for in one question. Each can be left out, with
    /// [`crate::desk::Answer::Without`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

/// One of the things in a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub arguments: Vec<(String, String)>,
    /// The files of all pictures that leave, exactly as they are sent.
    pub pictures: Vec<PathBuf>,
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

/// A call of a tool that is none of ours. The desk only asks; the caller carries it out.
#[derive(Debug, Clone, PartialEq)]
pub struct Outside {
    /// Names the server for good.
    pub server: String,
    /// What the user calls it.
    pub name: String,
    pub tool: String,
    /// Exactly what is sent.
    pub arguments: Value,
    /// The same for several things at once, each with the files of its pictures.
    pub parts: Vec<(Value, Vec<PathBuf>)>,
    pub may_repeat: bool,
    /// Nothing leaves this device and nothing is paid, so it is asked about like an edit.
    pub here: bool,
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
    /// Server and tool from outside, allowed for this conversation.
    outside: BTreeSet<(String, String)>,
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
            server: None,
            may_repeat: effect <= Effect::File,
            parts: Vec::new(),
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

    /// Whether a tool of a server that the user added may be called, and what to ask before.
    /// `may_repeat` is the user's own judgment of the tool, never the server's.
    pub(crate) fn outside(&self, call: &Outside) -> Result<Option<Approval>> {
        if self.limits.tools.is_some() {
            return Err(refused("this tool was not given to you"));
        }
        if self.mode == Mode::Plan {
            return Err(refused(
                "the user chose to plan first: say what you would do with it",
            ));
        }
        if call.here && self.mode == Mode::Edit {
            return Ok(None);
        }
        if self.alone {
            return Err(refused("nobody is there to allow this"));
        }
        // The user sees all of what is sent, so there cannot be more than a person reads.
        let parts = call.parts.iter().map(|(words, _)| words);
        let words = [&call.arguments].into_iter().chain(parts);
        if words.map(|words| words.to_string().len()).sum::<usize>() > MAX_SENT {
            return Err(ToolError::invalid(format!(
                "this is too much for the user to read; send at most {MAX_SENT} letters"
            )));
        }
        if call.may_repeat
            && self
                .outside
                .contains(&(call.server.clone(), call.tool.clone()))
        {
            return Ok(None);
        }
        Ok(Some(Approval {
            id: 0,
            tool: call.tool.clone(),
            effect: if call.here {
                Effect::Edit
            } else {
                Effect::Network
            },
            arguments: shown_up_to(MAX_SENT, &call.arguments),
            server: (!call.here).then(|| call.name.clone()),
            may_repeat: call.may_repeat,
            parts: call
                .parts
                .iter()
                .map(|(words, pictures)| Part {
                    arguments: shown_up_to(MAX_SENT, words),
                    pictures: pictures.clone(),
                })
                .collect(),
        }))
    }

    pub(crate) fn allow_outside(&mut self, call: &Outside) {
        if call.may_repeat {
            self.outside
                .insert((call.server.clone(), call.tool.clone()));
        }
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
    shown_up_to(2000, arguments)
}

fn shown_up_to(most: usize, arguments: &Value) -> Vec<(String, String)> {
    let fields = arguments.as_object().into_iter().flatten();
    let fields = fields.map(|(name, value)| {
        let text = match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        let length = text.chars().count();
        let text = if length > most {
            let start: String = text.chars().take(most).collect();
            format!("{start}… (and {} more letters)", length - most)
        } else {
            text
        };
        (name.clone(), text)
    });
    fields.collect()
}
