//! What the user started in the panel. Each one works on a thread of its own; the file joins the
//! project on the thread that owns it.

use std::sync::mpsc::{Receiver, Sender, channel};

use reframe_agent::generate::Kind;
use reframe_agent::model::Cancel;
use reframe_core::Id;
use reframe_session::state::EditorState;
use reframe_tools::desk::Wake;
use serde_json::{Value, json};

use super::works::{Asked, Fresh};
use super::{Maker, Outcome, Works};

/// Finished ones that are still shown.
const KEPT: usize = 12;
/// The words of a job in the list.
const SHOWN: usize = 160;

enum State {
    /// From 0 to 1; `None` when nobody knows.
    Running(Option<f32>),
    Done(Id),
    Failed(String),
}

struct Job {
    id: u64,
    maker: Maker,
    kind: Kind,
    words: String,
    /// The project it is for: [`EditorState::opened`].
    opened: u64,
    cancel: Cancel,
    state: State,
}

enum News {
    Progress(u64, f32),
    Finished(u64, Box<Outcome<Fresh>>),
}

pub(crate) struct Jobs {
    list: Vec<Job>,
    next: u64,
    news: (Sender<News>, Receiver<News>),
    wake: Wake,
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop_all();
    }
}

impl Jobs {
    pub fn new(wake: Wake) -> Jobs {
        Jobs {
            list: Vec::new(),
            next: 0,
            news: channel(),
            wake,
        }
    }

    /// The user pressed the button, with the maker and the price in sight.
    pub fn begin(&mut self, works: Works, state: &EditorState, arguments: &Value) -> Outcome<u64> {
        let Asked { maker, wish, cents } = Asked::read(arguments)?;
        let project = state
            .folder()
            .ok_or("save the project first")?
            .to_path_buf();
        if !works.is_ready(maker) {
            return Err("this is not set up".to_owned());
        }
        let plan = works.plan(maker, wish)?;
        if plan.cents() != cents {
            return Err("the price is another one now; look at it again".to_owned());
        }
        works.purse.check(&project, cents)?;
        self.next += 1;
        let (id, cancel) = (self.next, Cancel::new());
        let job = Job {
            id,
            maker,
            kind: plan.kind(),
            words: plan.words().chars().take(SHOWN).collect(),
            opened: state.opened(),
            cancel: cancel.clone(),
            state: State::Running(None),
        };
        let (news, wake) = (self.news.0.clone(), self.wake.clone());
        let work = move || {
            let mut told = 0.0;
            let mut progress = |done: f32| {
                // One percent is what can be seen.
                if done >= told + 0.01 {
                    told = done;
                    let _ = news.send(News::Progress(id, done));
                    wake();
                }
                true
            };
            let fresh = works.make(&plan, &project, &cancel, &mut progress);
            let _ = news.send(News::Finished(id, Box::new(fresh)));
            wake();
        };
        let thread = std::thread::Builder::new().name("reframe-making".to_owned());
        thread.spawn(work).map_err(|error| error.to_string())?;
        self.list.push(job);
        Ok(id)
    }

    /// Takes in what the threads did. Returns whether there is something new to show.
    pub fn poll(&mut self, works: &Works, state: &mut EditorState) -> bool {
        let news: Vec<News> = self.news.1.try_iter().collect();
        let any = !news.is_empty();
        for news in news {
            let (id, news) = match news {
                News::Progress(id, done) => (id, State::Running(Some(done))),
                News::Finished(id, result) => {
                    let opened = self.list.iter().find(|job| job.id == id);
                    let opened = opened.map(|job| job.opened);
                    let taken = result.and_then(|fresh| take_in(works, state, fresh, opened));
                    (id, taken.map_or_else(State::Failed, State::Done))
                }
            };
            if let Some(job) = self.list.iter_mut().find(|job| job.id == id) {
                job.state = news;
            }
        }
        if any {
            self.tidy();
        }
        any
    }

    /// Forgets the oldest that are over, and those the user stopped.
    fn tidy(&mut self) {
        self.list
            .retain(|job| job.is_running() || !job.cancel.is_cancelled());
        let over = self.list.iter().filter(|job| !job.is_running()).count();
        let mut extra = over.saturating_sub(KEPT);
        self.list.retain(|job| {
            let goes = extra > 0 && !job.is_running();
            extra -= usize::from(goes);
            !goes
        });
    }

    pub fn is_working(&self) -> bool {
        self.list.iter().any(Job::is_running)
    }

    /// Stops one that runs, or takes one that is over off the list.
    pub fn dismiss(&mut self, id: u64) {
        let Some(at) = self.list.iter().position(|job| job.id == id) else {
            return;
        };
        match self.list[at].is_running() {
            true => self.list[at].cancel.cancel(),
            false => drop(self.list.remove(at)),
        }
    }

    pub fn stop_all(&mut self) {
        for job in &self.list {
            job.cancel.cancel();
        }
    }

    /// The newest first. Those of another project are left out.
    pub fn json(&self, opened: u64) -> Value {
        let ours = self.list.iter().rev().filter(|job| job.opened == opened);
        ours.map(Job::json).collect()
    }
}

/// Into the project it was made for. When another one is open, the file stays where it is.
fn take_in(
    works: &Works,
    state: &mut EditorState,
    fresh: Fresh,
    opened: Option<u64>,
) -> Outcome<Id> {
    let taken = if opened == Some(state.opened()) {
        let taken = state.import_made(&fresh.file, fresh.made.clone());
        taken.map_err(|error| error.to_string())
    } else {
        Err("another project is open".to_owned())
    };
    let problem = taken.as_ref().err().cloned();
    works.settle(fresh, problem.as_deref());
    taken
}

impl Job {
    fn is_running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    fn json(&self) -> Value {
        let mut json = json!({
            "id": self.id,
            "maker": self.maker.id(),
            "kind": self.kind.id(),
            "words": self.words,
        });
        match &self.state {
            State::Running(_) if self.cancel.is_cancelled() => json["state"] = "stopping".into(),
            State::Running(done) => {
                json["state"] = "running".into();
                json["done"] = json!(done);
            }
            State::Done(asset) => {
                json["state"] = "done".into();
                json["asset"] = asset.to_string().into();
            }
            State::Failed(error) => {
                json["state"] = "failed".into();
                json["error"] = error.as_str().into();
            }
        }
        json
    }
}
