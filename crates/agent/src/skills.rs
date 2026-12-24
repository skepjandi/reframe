//! Skills in the loop: the model reads one when a task calls for it, or the user starts one with a
//! message. A skill can narrow what the agent may do until the turn ends, and never widen it.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use reframe_skills::hand::{self, Given, USE_SKILL};
use reframe_skills::{Library, Pack};

use crate::conversation::Conversation;
use crate::engine::{Settings, ToolOutput, Tools, TurnTag, retell};
use crate::model::{
    Block, Cancel, ModelError, Provider, Request, ToolCall, ToolSpec, Turn, stream_with_retry,
};
use crate::prompt;

#[derive(Default)]
struct State {
    /// Skills the user started in this conversation, by id.
    started: Vec<String>,
    /// While a skill that names its tools is in use, nothing else changes the project.
    narrowed: Option<BTreeSet<String>>,
}

/// Tools, and skills that say how to use them.
pub struct Skilled<T> {
    tools: T,
    library: Library,
    state: Mutex<State>,
}

impl<T: Tools> Skilled<T> {
    /// `library` stays as it is now. After the user changed something about skills, the agent needs
    /// new tools.
    pub fn new(tools: T, library: Library) -> Skilled<T> {
        Skilled {
            tools,
            library,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Goes by the tools a skill names. One that names none of ours was written for another program,
    /// and tells nothing about what it needs here.
    fn narrow(&self, given: &Given) {
        let ours = self.tools.specs().into_iter().map(|tool| tool.name);
        let named: BTreeSet<String> = ours.filter(|name| given.tools.contains(name)).collect();
        if named.is_empty() {
            return;
        }
        let mut state = self.state();
        state.narrowed = Some(match state.narrowed.take() {
            Some(before) => before.intersection(&named).cloned().collect(),
            None => named,
        });
    }

    fn hand_out(&self, call: &ToolCall) -> ToolOutput {
        let started = self.state().started.clone();
        match hand::answer(&self.library, &call.arguments, &started) {
            Ok(given) => {
                self.narrow(&given);
                ToolOutput::text(given.text)
            }
            Err(reason) => ToolOutput::error(reason),
        }
    }
}

impl<T: Tools> Tools for Skilled<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        let skills = hand::about(&self.library).map(|description| ToolSpec {
            name: USE_SKILL.to_owned(),
            description,
            parameters: hand::parameters(),
        });
        specs.extend(skills);
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name == USE_SKILL || self.tools.only_reads(call)
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        if call.name == USE_SKILL {
            return self.hand_out(call);
        }
        let narrowed = self.state().narrowed.clone();
        if let Some(tools) = narrowed
            && !tools.contains(&call.name)
            && !self.tools.only_reads(call)
        {
            let tools: Vec<_> = tools.into_iter().collect();
            return ToolOutput::error(format!(
                "the skill in use changes things only with these tools: {}",
                tools.join(", ")
            ));
        }
        self.tools.call(turn, call, cancel)
    }

    fn start_skill(&self, name: &str) -> Result<String, String> {
        let skill = self.library.find(name).map_err(|error| error.to_string())?;
        let given = hand::give(&self.library, skill, None)?;
        self.narrow(&given);
        self.state().started.push(given.skill);
        Ok(given.text)
    }

    fn end_turn(&self, turn: &TurnTag) {
        self.state().narrowed = None;
        self.tools.end_turn(turn);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("the model did not write a skill: {0}")]
    NoSkill(String),
}

/// Lets the model write down how a conversation went about its work, as the text of a skill. It is
/// a draft: the user reads and changes it before it is saved.
///
/// # Errors
/// When the model does not answer, or not with a skill.
pub fn draft(
    provider: &dyn Provider,
    settings: &Settings,
    conversation: &Conversation,
    cancel: &Cancel,
) -> Result<String, DraftError> {
    let request = Request {
        model: settings.model.clone(),
        capabilities: settings.capabilities.clone(),
        system: prompt::DRAFT.to_owned(),
        turns: vec![Turn::user(retell(&conversation.context()))],
        tools: Vec::new(),
        effort: settings.effort,
        max_output: settings.output().min(prompt::DRAFT_OUTPUT),
    };
    let answer = stream_with_retry(provider, &request, cancel, &mut |_| {})?;
    let words = answer.turn.blocks.iter().filter_map(|block| match block {
        Block::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let words = words.collect::<String>();
    // Many models put a file into a fence, some with a word before it.
    let start = words.find("---\n").unwrap_or(0);
    let fenced = words[..start].contains("```");
    let mut text = words[start..].trim();
    if fenced {
        text = text.strip_suffix("```").unwrap_or(text).trim_end();
    }
    Pack::from_text(text, None).map_err(|refusal| DraftError::NoSkill(refusal.to_string()))?;
    Ok(format!("{text}\n"))
}
