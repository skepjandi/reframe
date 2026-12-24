//! A model that follows a script. It drives every test of the agent, here and in the crates above.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;

use crate::model::{
    Answer, Block, Cancel, ModelError, ModelEvent, ModelInfo, Provider, ProviderKind, Request,
    Result, Role, StopReason, ToolCall, Turn, Usage,
};

type Decide = Box<dyn FnOnce(&Request) -> Step + Send>;

/// One answer of the script.
pub enum Step {
    Say(String),
    /// Text, then calls: name and arguments.
    Call(String, Vec<(String, Value)>),
    /// The answer is cut off after this text.
    CutOff(String),
    Fail(ModelError),
    /// Text arrives, then the connection breaks.
    Break(String),
    /// Never answers; ends when cancelled.
    Hang,
    /// Looks at the request first.
    Decide(Decide),
}

impl Step {
    pub fn call(name: &str, arguments: Value) -> Step {
        Step::Call(String::new(), vec![(name.to_owned(), arguments)])
    }

    pub fn decide(decide: impl FnOnce(&Request) -> Step + Send + 'static) -> Step {
        Step::Decide(Box::new(decide))
    }
}

#[derive(Default)]
struct Script {
    steps: VecDeque<Step>,
    requests: Vec<Request>,
    calls: u64,
}

/// Clones share the script.
#[derive(Clone)]
pub struct Fake {
    script: Arc<Mutex<Script>>,
    kind: ProviderKind,
    usage: Usage,
}

impl Fake {
    pub fn new(steps: impl IntoIterator<Item = Step>) -> Fake {
        let script = Script {
            steps: steps.into_iter().collect(),
            ..Script::default()
        };
        Fake {
            script: Arc::new(Mutex::new(script)),
            kind: ProviderKind::Compatible,
            usage: Usage::default(),
        }
    }

    #[must_use]
    pub fn of_kind(mut self, kind: ProviderKind) -> Fake {
        self.kind = kind;
        self
    }

    /// What every answer reports as used.
    #[must_use]
    pub fn using(mut self, usage: Usage) -> Fake {
        self.usage = usage;
        self
    }

    /// Everything that was asked, oldest first.
    pub fn requests(&self) -> Vec<Request> {
        self.lock().requests.clone()
    }

    /// Steps nobody asked for.
    pub fn left(&self) -> usize {
        self.lock().steps.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answer(
        &self,
        text: String,
        calls: Vec<(String, Value)>,
        stop: StopReason,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Answer {
        let mut blocks = Vec::new();
        if !text.is_empty() {
            on_event(ModelEvent::Text(text.clone()));
            blocks.push(Block::Text(text));
        }
        for (name, arguments) in calls {
            let mut script = self.lock();
            script.calls += 1;
            let id = format!("call{}", script.calls);
            drop(script);
            on_event(ModelEvent::ToolCallStarted {
                id: id.clone(),
                name: name.clone(),
            });
            blocks.push(Block::ToolCall(ToolCall {
                id,
                name,
                arguments,
            }));
        }
        Answer {
            turn: Turn {
                role: Role::Assistant,
                blocks,
            },
            stop,
            usage: self.usage,
        }
    }
}

impl Provider for Fake {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }
        let step = {
            let mut script = self.lock();
            script.requests.push(request.clone());
            script.steps.pop_front()
        };
        let mut step = step.unwrap_or_else(|| Step::Say("The script is over.".to_owned()));
        while let Step::Decide(decide) = step {
            step = decide(request);
        }
        Ok(match step {
            Step::Say(text) => self.answer(text, Vec::new(), StopReason::End, on_event),
            Step::Call(text, calls) => self.answer(text, calls, StopReason::ToolCalls, on_event),
            Step::CutOff(text) => self.answer(text, Vec::new(), StopReason::Length, on_event),
            Step::Fail(error) => return Err(error),
            Step::Break(text) => {
                on_event(ModelEvent::Text(text));
                return Err(ModelError::Interrupted);
            }
            Step::Hang => {
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                return Err(ModelError::Cancelled);
            }
            Step::Decide(_) => return Err(ModelError::Empty),
        })
    }

    fn models(&self, _: &Cancel) -> Result<Vec<ModelInfo>> {
        Ok(Vec::new())
    }
}
