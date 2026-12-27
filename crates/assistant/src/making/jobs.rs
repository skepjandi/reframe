//! What the user started in the panel. Each one works on a thread of its own; the file joins the
//! project on the thread that owns it.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use reframe_agent::generate::Kind;
use reframe_agent::model::Cancel;
use reframe_core::Id;
use reframe_session::remake::Landing;
use reframe_session::state::EditorState;
use reframe_tools::desk::Wake;
use serde_json::{Value, json};

use super::works::{Asked, Fresh, source};
use super::{Maker, Outcome, Works};

/// Finished ones that are still shown.
const KEPT: usize = 12;
/// The words of a job in the list.
const SHOWN: usize = 160;

enum State {
    /// From 0 to 1; `None` when nobody knows.
    Running(Option<f32>),
    /// Whether these pictures may be sent.
    Asking(Vec<PathBuf>),
    Done(Taken),
    Failed(String),
}

/// What became of the files.
#[derive(Debug)]
struct Taken {
    asset: Id,
    /// Those of a design that are new, or have a new picture.
    layers: Vec<Id>,
    note: Option<&'static str>,
}

struct Job {
    id: u64,
    maker: Maker,
    kind: Kind,
    words: String,
    /// The project it is for: [`EditorState::opened`].
    opened: u64,
    cancel: Cancel,
    /// Says to its thread that its pictures may be sent.
    yes: Sender<()>,
    told: Value,
    cents: u64,
    /// The layer whose picture it is for.
    layer: Option<Id>,
    state: State,
}

enum News {
    Progress(u64, f32),
    Asks(u64, Vec<PathBuf>),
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
        let Asked {
            maker,
            wish,
            site,
            cents,
            count,
        } = Asked::read(arguments)?;
        let project = state
            .folder()
            .ok_or("save the project first")?
            .to_path_buf();
        if !works.is_ready(maker) {
            return Err("this is not set up".to_owned());
        }
        let source = source(state, &wish, &site)?;
        let work = works.work(maker, wish, source)?;
        let plan = &work.plan;
        if plan.cents() * u64::from(count) != cents {
            return Err("the price is another one now; look at it again".to_owned());
        }
        works.purse.check(&project, cents)?;
        let layer = work
            .source
            .as_ref()
            .and_then(|source| match source.landing {
                Landing::Swap { node, .. } | Landing::Apart { node, .. } => Some(node),
                _ => None,
            });
        self.next += 1;
        let (id, cancel) = (self.next, Cancel::new());
        let (yes, agreed) = channel();
        let job = Job {
            id,
            maker,
            kind: plan.kind(),
            words: plan.words().chars().take(SHOWN).collect(),
            opened: state.opened(),
            cancel: cancel.clone(),
            yes,
            told: plan.told(),
            cents,
            layer,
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
            let fresh = works.prepare(work).and_then(|ready| {
                if !maker.is_here() && !ready.sent.is_empty() {
                    let _ = news.send(News::Asks(id, ready.sent.clone()));
                    wake();
                    wait_for_yes(&agreed, &cancel)?;
                }
                let mut made: Option<Fresh> = None;
                for at in 0..count {
                    let mut part = |done: f32| progress((at as f32 + done) / count as f32);
                    match (
                        works.make(&ready, &project, &cancel, &mut part),
                        made.take(),
                    ) {
                        (Ok(fresh), None) => made = Some(fresh),
                        (Ok(fresh), Some(before)) => made = Some(before.with(fresh)),
                        // What is there already was paid for.
                        (Err(_), Some(before)) => return Ok(before),
                        (Err(error), None) => return Err(error),
                    }
                }
                made.ok_or_else(|| "nothing was made".to_owned())
            });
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
                News::Asks(id, pictures) => (id, State::Asking(pictures)),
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

    /// The user saw the pictures of a job. Without a yes it is over, and nothing was sent.
    pub fn answer(&mut self, id: u64, yes: bool) {
        let asking = |job: &&mut Job| job.id == id && matches!(job.state, State::Asking(_));
        let Some(job) = self.list.iter_mut().find(asking) else {
            return;
        };
        job.state = State::Running(None);
        if !yes || job.yes.send(()).is_err() {
            job.cancel.cancel();
        }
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

/// Until the user says yes, or stops it.
fn wait_for_yes(agreed: &Receiver<()>, cancel: &Cancel) -> Outcome {
    loop {
        match agreed.recv_timeout(Duration::from_millis(50)) {
            Ok(()) => return Ok(()),
            _ if cancel.is_cancelled() => return Err("nothing was sent".to_owned()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("nothing was sent".to_owned()),
        }
    }
}

/// Into the project it was made for. When another one is open, the file stays where it is.
fn take_in(
    works: &Works,
    state: &mut EditorState,
    fresh: Fresh,
    opened: Option<u64>,
) -> Outcome<Taken> {
    let note = fresh.note;
    let taken = match (&fresh.landing, &fresh.files[..]) {
        _ if opened != Some(state.opened()) => Err("another project is open".to_owned()),
        (Landing::Media, [(file, _)]) => {
            let taken = state.import_made(file, fresh.made.clone());
            taken.map_err(|error| error.to_string()).map(|asset| Taken {
                asset,
                layers: Vec::new(),
                note,
            })
        }
        _ => {
            let landed = state.land(&fresh.files, &fresh.made, &fresh.landing, false);
            let landed = landed.map_err(|error| error.to_string());
            landed.and_then(|landed| {
                let asset = landed.assets.first().copied();
                Ok(Taken {
                    asset: asset.ok_or("no picture came back")?,
                    layers: landed.layers,
                    note: landed.instead.or(note),
                })
            })
        }
    };
    let problem = taken.as_ref().err().cloned();
    works.settle(fresh, problem.as_deref());
    taken
}

impl Job {
    fn is_running(&self) -> bool {
        matches!(self.state, State::Running(_) | State::Asking(_))
    }

    fn json(&self) -> Value {
        let mut json = json!({
            "id": self.id,
            "maker": self.maker.id(),
            "kind": self.kind.id(),
            "words": self.words,
            "layer": self.layer,
        });
        match &self.state {
            State::Running(_) | State::Asking(_) if self.cancel.is_cancelled() => {
                json["state"] = "stopping".into()
            }
            State::Running(done) => {
                json["state"] = "running".into();
                json["done"] = json!(done);
            }
            State::Asking(pictures) => {
                json["state"] = "asking".into();
                json["pictures"] = json!(pictures);
                json["sent"] = self.told.clone();
                json["cents"] = self.cents.into();
            }
            State::Done(taken) => {
                json["state"] = "done".into();
                json["asset"] = taken.asset.to_string().into();
                json["layers"] = json!(taken.layers);
                json["note"] = taken.note.unwrap_or_default().into();
            }
            State::Failed(error) => {
                json["state"] = "failed".into();
                json["error"] = error.as_str().into();
            }
        }
        json
    }
}
