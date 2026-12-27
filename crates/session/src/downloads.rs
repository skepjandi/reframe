//! Getting the on-device models the user agreed to. Nothing here can reach the network by itself:
//! the app brings a [`Transport`], and a download needs a [`Consent`] that repeats what the user
//! was shown.
//!
//! The bytes are collected in a file beside the models, so a download that stopped goes on where
//! it was, also after a restart. What does not match the pinned size and hash is deleted.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reframe_core::import::{ImportError, ensure_space};
use reframe_media::CancelToken;
use reframe_neural::error::NeuralError;
use reframe_neural::models::{Manifest, ModelEntry, ModelSet, ModelStatus, ModelStore};
use serde::Serialize;

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::models::{CUTOUT_MODEL, TRANSCRIBE_MODEL, VAD_MODEL};
use crate::pick::{CHOICE_MODELS, READ_MODELS};
use crate::state::EditorState;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const MAX_REDIRECTS: usize = 5;
/// Connections that broke, one after the other without any new bytes, before it gives up.
const MAX_BREAKS: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);
/// Room that has to stay free on the disk.
const SPARE: u64 = 64 << 20;
/// Where the pinned addresses may lead. [`docs/wiki/security.md`] lists them.
const HOSTS: [&str; 5] = [
    "huggingface.co",
    ".hf.co",
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

/// What a server answered.
pub enum Answer {
    /// The file, from byte `from` on. A server may ignore where it was asked to begin.
    Body {
        from: u64,
        reader: Box<dyn Read + Send>,
    },
    /// Look at this address instead.
    Moved(String),
}

/// Asks a server. It follows no redirects and sends nothing but the address and the range.
pub trait Transport: Send + Sync {
    /// Asks for `url` from byte `from` on. The text of an error is shown to the user.
    fn get(
        &self,
        url: &str,
        from: u64,
        cancel: &CancelToken,
    ) -> std::result::Result<Answer, String>;
}

/// What the user saw and agreed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consent {
    pub models: Vec<String>,
    /// Of all of them together.
    pub bytes: u64,
    pub hosts: Vec<String>,
}

/// The models that are missing for something, as the user is asked about them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub models: Vec<String>,
    pub names: Vec<String>,
    pub bytes: u64,
    pub hosts: Vec<String>,
}

impl Offer {
    /// The user said yes to exactly this.
    pub fn agreed(&self) -> Consent {
        Consent {
            models: self.models.clone(),
            bytes: self.bytes,
            hosts: self.hosts.clone(),
        }
    }
}

/// The server a pinned address names.
pub fn host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'.';
    (!host.is_empty() && host.bytes().all(plain)).then_some(host)
}

fn is_allowed(url: &str) -> bool {
    host(url).is_some_and(|host| {
        let host = host.to_ascii_lowercase();
        HOSTS.iter().any(|known| match known.strip_prefix('.') {
            Some(_) => host.ends_with(known),
            None => host == *known,
        })
    })
}

fn failed(error: NeuralError) -> AppError {
    match error {
        NeuralError::HashMismatch { .. } | NeuralError::SizeMismatch { .. } => AppError::Failed(
            "what arrived is not the file it should be, so it was deleted".to_owned(),
        ),
        other => AppError::Failed(other.to_string()),
    }
}

/// Downloads one model into the store, going on where an earlier try stopped.
pub struct Download<'a> {
    pub store: &'a ModelStore,
    pub entry: &'a ModelEntry,
    pub transport: &'a dyn Transport,
    pub cancel: &'a CancelToken,
    /// Waited after a broken connection, longer each time.
    pub pause: Duration,
}

enum Ended {
    Complete,
    /// The connection ended early, after some new bytes or none.
    Broke {
        reason: String,
        moved: bool,
    },
}

impl Download<'_> {
    /// # Errors
    /// [`AppError::is_cancelled`] when it was stopped; what arrived is kept then, and when the
    /// connection broke.
    pub fn run(&self, progress: &mut dyn FnMut(u64)) -> Result<()> {
        let part = self.store.part_path(&self.entry.id).map_err(failed)?;
        let mut breaks = 0;
        while self.collected(&part)? < self.entry.size {
            let left = self.entry.size - self.collected(&part)?;
            ensure_space(self.store.dir(), left + SPARE).map_err(|error| match error {
                ImportError::NoSpace { needed, free } => no_space(Some((needed, free))),
                other => AppError::Failed(other.to_string()),
            })?;
            match self.collect(&part, progress)? {
                Ended::Complete => break,
                Ended::Broke { reason, moved } => {
                    breaks = if moved { 1 } else { breaks + 1 };
                    if breaks >= MAX_BREAKS {
                        return Err(AppError::Failed(reason));
                    }
                    self.rest(self.pause * breaks)?;
                }
            }
        }
        self.go_on()?;
        self.store.install_part(&self.entry.id).map_err(failed)?;
        Ok(())
    }

    fn go_on(&self) -> Result<()> {
        match self.cancel.is_cancelled() {
            true => Err(reframe_media::MediaError::Cancelled.into()),
            false => Ok(()),
        }
    }

    fn rest(&self, time: Duration) -> Result<()> {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.go_on()?;
            std::thread::sleep(Duration::from_millis(20).min(time));
        }
        Ok(())
    }

    /// How much is there of an earlier try. Something that is no such file is removed.
    fn collected(&self, part: &PathBuf) -> Result<u64> {
        match fs::symlink_metadata(part) {
            Ok(meta) if meta.is_file() && meta.len() <= self.entry.size => Ok(meta.len()),
            Ok(_) => {
                fs::remove_file(part).map_err(|e| AppError::io("the old download", e))?;
                Ok(0)
            }
            Err(_) => Ok(0),
        }
    }

    fn open(&self, from: u64) -> std::result::Result<Answer, String> {
        let mut url = self.entry.source_url.clone();
        for _ in 0..=MAX_REDIRECTS {
            if !is_allowed(&url) {
                return Err("the server points to an address that is not on the list".to_owned());
            }
            match self.transport.get(&url, from, self.cancel)? {
                Answer::Moved(next) => url = next,
                body => return Ok(body),
            }
        }
        Err("the server points from one address to the next".to_owned())
    }

    fn collect(&self, part: &PathBuf, progress: &mut dyn FnMut(u64)) -> Result<Ended> {
        self.go_on()?;
        let had = self.collected(part)?;
        let (from, mut reader) = match self.open(had) {
            Ok(Answer::Body { from, reader }) if from == had || from == 0 => (from, reader),
            Ok(_) => {
                let reason = "the server sent another part of the file".to_owned();
                return Ok(Ended::Broke {
                    reason,
                    moved: false,
                });
            }
            Err(reason) => {
                self.go_on()?;
                return Ok(Ended::Broke {
                    reason,
                    moved: false,
                });
            }
        };
        let writing = |error: std::io::Error| match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => no_space(None),
            _ => AppError::io("the download could not be written", error),
        };
        let mut options = OpenOptions::new();
        options.create(true);
        // The server began at the start again.
        match from == had {
            true => options.append(true),
            false => options.write(true).truncate(true),
        };
        let mut file = options.open(part).map_err(writing)?;
        let mut total = from;
        let mut chunk = vec![0; 1 << 16];
        loop {
            self.go_on()?;
            let read = match reader.read(&mut chunk) {
                Ok(0) if total == self.entry.size => return Ok(Ended::Complete),
                Ok(0) => {
                    return Ok(Ended::Broke {
                        reason: "the connection ended too early".to_owned(),
                        moved: total > had,
                    });
                }
                Ok(read) => read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.go_on()?;
                    return Ok(Ended::Broke {
                        reason: "the connection broke".to_owned(),
                        moved: total > had,
                    });
                }
            };
            total += read as u64;
            if total > self.entry.size {
                drop(file);
                let _ = fs::remove_file(part);
                return Err(failed(NeuralError::SizeMismatch {
                    expected: self.entry.size,
                    actual: total,
                }));
            }
            file.write_all(&chunk[..read]).map_err(writing)?;
            progress(total);
        }
    }
}

fn no_space(sizes: Option<(u64, u64)>) -> AppError {
    let mb = |bytes: u64| bytes.div_ceil(1_000_000);
    AppError::Failed(match sizes {
        Some((needed, free)) => format!(
            "there is not enough space: it needs {} MB and {} MB are free",
            mb(needed),
            mb(free)
        ),
        None => "the disk is full".to_owned(),
    })
}

struct Running {
    model: String,
    number: u64,
    cancel: CancelToken,
    done: u64,
}

/// The downloads of this session: one at a time.
#[derive(Default)]
pub(crate) struct Downloads {
    transport: Option<Arc<dyn Transport>>,
    waiting: VecDeque<String>,
    running: Option<Running>,
    /// Why the last try of a model ended.
    failures: Vec<(String, String)>,
}

impl Drop for Downloads {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.cancel.cancel();
        }
    }
}

/// What the settings show about one model, or about a set of files that work together.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelJson {
    pub id: String,
    pub name: String,
    /// `transcribe`, `voice-activity`, `matte`, `faces`, `speak`, `paint`, `choose` or `read`.
    pub feature: String,
    /// Of all its files.
    pub bytes: u64,
    /// What a device needs to work with it, when that is a lot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<u64>,
    /// Whether this device has that.
    pub fits: bool,
    /// What is still to be downloaded, to agree to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<Offer>,
    pub host: String,
    pub source: String,
    pub license: String,
    pub license_url: String,
    /// `missing`, `damaged`, `waiting`, `running`, `installed` or `failed`.
    pub state: &'static str,
    pub done: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl EditorState {
    /// How the app reaches the network. Without one, models are placed by hand.
    pub fn set_transport(&mut self, transport: Arc<dyn Transport>) {
        self.downloads.transport = Some(transport);
        self.changed.models = true;
    }

    /// Every model with its state: `{can_download, models}`.
    pub fn models_json(&self) -> String {
        let models = self.model_store().map(|store| self.shown_models(&store));
        let models = models.unwrap_or_default();
        let can_download = self.downloads.transport.is_some();
        serde_json::json!({ "can_download": can_download, "models": models }).to_string()
    }

    /// In the order of the manifest; a set stands where its first file does.
    fn shown_models(&self, store: &ModelStore) -> Vec<ModelJson> {
        let manifest = store.manifest();
        let shown = manifest.models.iter().filter_map(|entry| {
            let set = manifest.set_of(&entry.id);
            let first = set.is_none_or(|set| manifest.first_of(set) == Some(&entry.id));
            first.then(|| self.model_json(store, entry, set))
        });
        shown.collect()
    }

    fn model_json(
        &self,
        store: &ModelStore,
        entry: &ModelEntry,
        set: Option<&ModelSet>,
    ) -> ModelJson {
        let own = [entry.id.clone()];
        let ids = set.map_or(&own[..], |set| &set.models[..]);
        let entries: Vec<_> = ids
            .iter()
            .filter_map(|id| store.manifest().get(id))
            .collect();
        let status = |entry: &&ModelEntry| store.status(&entry.id).unwrap_or(ModelStatus::Missing);
        let downloads = &self.downloads;
        let running = downloads.running.as_ref();
        let running = running.filter(|running| ids.contains(&running.model));
        let failure = downloads.failures.iter().find(|(id, _)| ids.contains(id));
        let state = if running.is_some() {
            "running"
        } else if ids.iter().any(|id| downloads.waiting.contains(id)) {
            "waiting"
        } else if entries
            .iter()
            .all(|entry| status(entry) == ModelStatus::Installed)
        {
            "installed"
        } else if failure.is_some() {
            "failed"
        } else if entries
            .iter()
            .any(|entry| status(entry) == ModelStatus::Corrupt)
        {
            "damaged"
        } else {
            "missing"
        };
        let there = entries
            .iter()
            .filter(|entry| status(entry) == ModelStatus::Installed);
        let there: u64 = there.map(|entry| entry.size).sum();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        ModelJson {
            state,
            done: there + running.map_or(0, |running| running.done),
            error: failure.map(|(_, error)| error.clone()),
            bytes: entries.iter().map(|entry| entry.size).sum(),
            memory: set.map(|set| set.memory),
            fits: set.is_none_or(ModelSet::fits),
            offer: self.model_offer(&ids).ok().flatten(),
            host: host(&entry.source_url).unwrap_or_default().to_owned(),
            source: entry.source_url.clone(),
            license: entry.license.clone(),
            license_url: entry.license_url.clone(),
            feature: entry.feature.clone(),
            name: set.map_or(&entry.name, |set| &set.name).clone(),
            id: set.map_or(&entry.id, |set| &set.id).clone(),
        }
    }

    /// What has to be downloaded for `models`, to ask the user about. `None` when nothing is
    /// missing.
    pub fn model_offer(&self, models: &[&str]) -> Result<Option<Offer>> {
        let store = self.model_store()?;
        let mut offer = Offer {
            models: Vec::new(),
            names: Vec::new(),
            bytes: 0,
            hosts: Vec::new(),
        };
        for id in models {
            let entry = store.manifest().get(id);
            let entry = entry.ok_or_else(|| AppError::missing(format!("no model {id:?}")))?;
            if self.model_installed(id)? {
                continue;
            }
            offer.models.push(entry.id.clone());
            offer.names.push(entry.name.clone());
            offer.bytes += entry.size;
            let host = host(&entry.source_url).unwrap_or_default().to_owned();
            if !offer.hosts.contains(&host) {
                offer.hosts.push(host);
            }
        }
        Ok((!offer.models.is_empty()).then_some(offer))
    }

    /// Whether the app brought a way to the network.
    pub fn can_download(&self) -> bool {
        self.downloads.transport.is_some()
    }

    /// What to ask the user for, when an action failed because a model is not installed and this
    /// app can get it.
    pub fn offer_for(&self, error: &AppError) -> Option<Offer> {
        let AppError::ModelMissing { model, .. } = error else {
            return None;
        };
        let offer = self.model_offer(&together(model));
        offer.ok().flatten().filter(|_| self.can_download())
    }

    /// Whether `model` is on its way.
    pub fn is_fetching(&self, model: &str) -> bool {
        let running = self.downloads.running.as_ref();
        running.is_some_and(|running| running.model == model)
            || self.downloads.waiting.iter().any(|id| id == model)
    }

    /// Why the last download of `model` failed.
    pub fn download_failure(&self, model: &str) -> Option<&str> {
        let failures = self.downloads.failures.iter();
        let mut failures = failures.filter(|(id, _)| id == model);
        failures.next().map(|(_, reason)| reason.as_str())
    }

    /// Starts the downloads the user agreed to. Refused when that is not what would happen now.
    pub fn download_models(&mut self, consent: &Consent) -> Result<()> {
        if self.downloads.transport.is_none() {
            return Err(AppError::state("this app cannot download models"));
        }
        let ids: Vec<&str> = consent.models.iter().map(String::as_str).collect();
        let offer = self.model_offer(&ids)?;
        let offer = offer.ok_or_else(|| AppError::state("these models are installed already"))?;
        let agreed = offer.models == consent.models
            && offer.bytes == consent.bytes
            && offer.hosts == consent.hosts;
        if !agreed {
            return Err(AppError::invalid(
                "this is not what was shown; look at the models again",
            ));
        }
        for id in offer.models {
            self.downloads.failures.retain(|(failed, _)| *failed != id);
            let running = self.downloads.running.as_ref();
            let known = running.is_some_and(|running| running.model == id);
            if !known && !self.downloads.waiting.contains(&id) {
                self.downloads.waiting.push_back(id);
            }
        }
        self.changed.models = true;
        self.next_download();
        Ok(())
    }

    /// Stops the download of a model or a set. What arrived is kept for the next time.
    pub fn cancel_download(&mut self, model: &str) -> Result<()> {
        let ids = members(model);
        let waiting = self.downloads.waiting.len();
        self.downloads.waiting.retain(|id| !ids.contains(id));
        let running = self.downloads.running.as_ref();
        if let Some(running) = running.filter(|running| ids.contains(&running.model)) {
            running.cancel.cancel();
        } else if self.downloads.waiting.len() == waiting {
            return Err(AppError::state("this model is not being downloaded"));
        }
        self.changed.models = true;
        Ok(())
    }

    /// Deletes a model or a set, and what is left of a download.
    pub fn delete_model(&mut self, model: &str) -> Result<()> {
        let ids = members(model);
        let running = self.downloads.running.as_ref();
        if running.is_some_and(|running| ids.contains(&running.model)) {
            return Err(AppError::state("stop the download first"));
        }
        let store = self.model_store()?;
        let mut any = false;
        for id in &ids {
            any |= store.remove(id).map_err(failed)?;
            let part = store.part_path(id).map_err(failed)?;
            any |= fs::remove_file(part).is_ok();
        }
        if !any {
            return Err(AppError::state("this model is not installed"));
        }
        self.downloads.failures.retain(|(id, _)| !ids.contains(id));
        self.models_changed();
        Ok(())
    }

    /// Whether models are on their way.
    pub fn is_downloading(&self) -> bool {
        self.downloads.running.is_some() || !self.downloads.waiting.is_empty()
    }

    fn next_download(&mut self) {
        while self.downloads.running.is_none() {
            let Some(model) = self.downloads.waiting.pop_front() else {
                return;
            };
            self.changed.models = true;
            if let Err(error) = self.start_download(&model) {
                self.downloads.failures.push((model, error.to_string()));
            }
        }
    }

    fn start_download(&mut self, model: &str) -> Result<()> {
        let store = self.model_store()?;
        let transport = self.downloads.transport.clone();
        let transport = transport.ok_or_else(|| AppError::state("there is no network"))?;
        self.jobs += 1;
        let (number, sink) = (self.jobs, self.events.sink());
        let cancel = CancelToken::new();
        let (id, stop) = (model.to_owned(), cancel.clone());
        let thread = std::thread::Builder::new().name("reframe-download".into());
        let run = move || {
            let result = fetch(&store, &id, &*transport, &stop, number, &sink);
            let result = result.map_err(|error| match error.is_cancelled() {
                true => String::new(),
                false => error.to_string(),
            });
            sink.send(Event::ModelFinished { id: number, result });
        };
        thread
            .spawn(run)
            .map_err(|e| AppError::io("starting the download", e))?;
        self.downloads.running = Some(Running {
            model: model.to_owned(),
            number,
            cancel,
            done: 0,
        });
        Ok(())
    }

    pub(crate) fn download_progress(&mut self, id: u64, done: u64) {
        let running = self.downloads.running.as_mut();
        if let Some(running) = running.filter(|running| running.number == id) {
            running.done = done;
            self.changed.models = true;
        }
    }

    /// `Err("")` is a download that the user stopped.
    pub(crate) fn finish_download(&mut self, id: u64, result: std::result::Result<(), String>) {
        let running = self
            .downloads
            .running
            .take_if(|running| running.number == id);
        let Some(running) = running else {
            return;
        };
        match result {
            Ok(()) => self.models_changed(),
            Err(error) if error.is_empty() => {}
            Err(error) => self.downloads.failures.push((running.model.clone(), error)),
        }
        self.changed.models = true;
        self.next_download();
    }

    /// Features may work now that did not, or the other way round.
    fn models_changed(&mut self) {
        self.changed.models = true;
        self.use_speech_engine();
        if !self.model_installed(CUTOUT_MODEL).unwrap_or(false) {
            self.cutout = None;
        }
        self.load_cutout_if_used();
        self.request_preview();
    }
}

/// The models that writing down speech needs.
pub const SPEECH_MODELS: [&str; 2] = [TRANSCRIBE_MODEL, VAD_MODEL];

/// The files of a set, or the one model of this name.
fn members(id: &str) -> Vec<String> {
    let manifest = Manifest::builtin().unwrap_or_default();
    let set = manifest.set(id).map(|set| set.models.clone());
    set.unwrap_or_else(|| vec![id.to_owned()])
}

/// `model` and those that do nothing without each other.
pub fn together(model: &str) -> Vec<&str> {
    let sets: [&[&str]; 3] = [&SPEECH_MODELS, &CHOICE_MODELS, &READ_MODELS];
    let set = sets.into_iter().find(|set| set.contains(&model));
    set.map_or_else(|| vec![model], <[&str]>::to_vec)
}

fn fetch(
    store: &ModelStore,
    id: &str,
    transport: &dyn Transport,
    cancel: &CancelToken,
    number: u64,
    sink: &EventSink,
) -> Result<()> {
    let entry = store.manifest().get(id);
    let entry = entry.ok_or_else(|| failed(NeuralError::UnknownModel(id.to_owned())))?;
    let download = Download {
        store,
        entry,
        transport,
        cancel,
        pause: PAUSE,
    };
    let mut last: Option<Instant> = None;
    download.run(&mut |done| {
        if last.is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL) {
            last = Some(Instant::now());
            sink.send(Event::ModelProgress { id: number, done });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_known_hosts_are_asked() {
        for good in [
            "https://huggingface.co/a/b",
            "https://us.aws.cdn.hf.co/x?y=1",
            "https://release-assets.githubusercontent.com/z",
        ] {
            assert!(is_allowed(good), "{good}");
        }
        for bad in [
            "http://huggingface.co/a",
            "https://huggingface.co.evil.example/a",
            "https://evilhf.co/a",
            "https://user@huggingface.co/a",
            "https://huggingface.co:444/a",
            "https://127.0.0.1/a",
            "https:///a",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!is_allowed(bad), "{bad}");
        }
    }
}
