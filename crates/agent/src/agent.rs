//! The agent beside the interface: a thread of its own, messages that wait, and a stop button.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use crate::conversation::{Conversation, Outcome};
use crate::engine::{Engine, Event, Mailbox, Message, Settings, SharedProvider, Tools};
use crate::model::Cancel;

/// When a message reaches the model while it works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// After the tools that run now.
    Soon,
    /// When the turn is over.
    After,
}

/// A message the user can still change or take back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: u64,
    pub text: String,
    pub when: When,
}

struct Queued {
    message: Message,
    when: When,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Queued>,
    next: u64,
    /// Stops the turn that runs.
    running: Option<Cancel>,
    settings: Option<Settings>,
    provider: Option<SharedProvider>,
    closing: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Mailbox for Shared {
    fn take(&self) -> Vec<Message> {
        let mut state = self.state();
        let (now, later): (VecDeque<Queued>, VecDeque<Queued>) = std::mem::take(&mut state.queue)
            .into_iter()
            .partition(|queued| queued.when == When::Soon);
        state.queue = later;
        now.into_iter().map(|queued| queued.message).collect()
    }
}

pub struct Agent {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<Conversation>>,
}

impl Agent {
    /// Goes on with `conversation`. `on_event` is called on the agent's thread.
    ///
    /// # Errors
    /// When the system has no thread left.
    pub fn start(
        provider: SharedProvider,
        tools: Arc<dyn Tools>,
        conversation: Conversation,
        settings: Settings,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> std::io::Result<Agent> {
        let shared = Arc::new(Shared::default());
        {
            let mut state = shared.state();
            state.settings = Some(settings);
            state.provider = Some(provider);
        }
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("agent".to_owned());
        let thread = thread.spawn(move || {
            let mut conversation = conversation;
            while let Some(turn) = next(&theirs) {
                // Taken before the end is told: whoever hears of it may say something at once.
                let mut known = 0;
                let mut tell = |event: Event| {
                    if matches!(event, Event::TurnEnded { .. }) {
                        let mut state = theirs.state();
                        state.running = None;
                        known = state.next;
                    }
                    on_event(event);
                };
                let mut engine = Engine {
                    provider: &*turn.provider,
                    tools: &*tools,
                    settings: &turn.settings,
                    mailbox: &*theirs,
                    cancel: &turn.cancel,
                    on_event: &mut tell,
                };
                let outcome = engine.run(&mut conversation, turn.message);
                if outcome != Outcome::Finished {
                    // The user decides whether what waits still makes sense.
                    pause(&theirs, known);
                }
            }
            conversation
        })?;
        Ok(Agent {
            shared,
            thread: Some(thread),
        })
    }

    /// Says something to the agent. If it works, `when` decides how soon it hears it. Returns what
    /// names the message while it waits.
    pub fn send(&self, mut message: Message, when: When) -> u64 {
        let mut state = self.shared.state();
        state.next += 1;
        message.id = state.next;
        let id = message.id;
        state.queue.push_back(Queued { message, when });
        drop(state);
        self.shared.changed.notify_all();
        id
    }

    pub fn waiting(&self) -> Vec<Waiting> {
        let state = self.shared.state();
        let waiting = state.queue.iter().map(|queued| Waiting {
            id: queued.message.id,
            text: queued.message.text.clone(),
            when: queued.when,
        });
        waiting.collect()
    }

    /// Changes a message that still waits. `false`: it is on its way already.
    pub fn change(&self, id: u64, text: &str) -> bool {
        let mut state = self.shared.state();
        let mut queue = state.queue.iter_mut();
        let found = queue.find(|queued| queued.message.id == id);
        found.is_some_and(|queued| {
            text.clone_into(&mut queued.message.text);
            true
        })
    }

    pub fn take_back(&self, id: u64) -> bool {
        let mut state = self.shared.state();
        let before = state.queue.len();
        state.queue.retain(|queued| queued.message.id != id);
        state.queue.len() < before
    }

    /// Another model, or other limits, from the next turn on.
    pub fn change_model(&self, provider: SharedProvider, settings: Settings) {
        let mut state = self.shared.state();
        state.provider = Some(provider);
        state.settings = Some(settings);
    }

    pub fn is_working(&self) -> bool {
        self.shared.state().running.is_some()
    }

    /// Stops the turn at once. Messages that wait stay where they are until the user sends one.
    pub fn stop(&self) {
        let running = self.shared.state().running.clone();
        if let Some(cancel) = running {
            cancel.cancel();
        }
    }

    /// Stops and gives the conversation back.
    pub fn close(mut self) -> Option<Conversation> {
        self.end();
        self.thread.take()?.join().ok()
    }

    fn end(&self) {
        self.shared.state().closing = true;
        self.stop();
        self.shared.changed.notify_all();
    }
}

impl Drop for Agent {
    /// Does not wait: the interface must not hang on a slow network. The thread ends by itself.
    fn drop(&mut self) {
        self.end();
    }
}

struct Next {
    message: Message,
    settings: Settings,
    provider: SharedProvider,
    cancel: Cancel,
}

/// Waits for the next message to begin a turn with. `None` when the agent is closed.
fn next(shared: &Shared) -> Option<Next> {
    let mut state = shared.state();
    loop {
        if state.closing {
            return None;
        }
        if let Some(queued) = state.queue.pop_front() {
            let cancel = Cancel::new();
            state.running = Some(cancel.clone());
            return Some(Next {
                message: queued.message,
                settings: state.settings.clone()?,
                provider: state.provider.clone()?,
                cancel,
            });
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// After a turn that did not finish: waits until the user sends something newer than `known`.
fn pause(shared: &Shared, known: u64) {
    let mut state = shared.state();
    while !state.closing && state.next == known && !state.queue.is_empty() {
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}
