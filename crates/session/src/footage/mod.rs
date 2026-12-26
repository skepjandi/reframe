//! What is known about the media files of a project: their shots, their sound and what is said in
//! them. It is worked out on this device by one worker, stored with the project ([`store`]) and
//! read by the tools of the agent. Nothing depends on it: a project opens without it.
//!
//! What somebody waits for ([`FootageIndex::ask`]) comes first. The rest is made in the background
//! when that is switched on, and only while the editor rests.

mod picture;
mod sound;
mod speech;
mod store;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use reframe_core::analysis::content_id;
use reframe_core::{Id, Ticks};
use reframe_frame::Audio;
use reframe_frame::Frame;
use reframe_media::{CancelToken, MediaError};
use reframe_render::file_stamp;

pub use picture::{Fault, Flaw, Picture, SIDE, Shot};
pub use sound::{CHANNELS, RATE, Sound, SoundMeter};
pub(crate) use speech::InstalledModels;
pub use speech::{Listener, SpeechEngine, Transcript};

use crate::error::{AppError, Result};
use store::Store;

/// Somebody who waits looks this often whether to go on.
const LOOK: Duration = Duration::from_millis(50);
/// Writing speech down takes by far the most power, so a phone does it only when something asks.
const SPEECH_AHEAD: bool = !cfg!(any(target_os = "ios", target_os = "android"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Sound,
    Picture,
    Speech,
}

/// A media file that can be read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Source {
    pub id: Id,
    pub file: PathBuf,
    pub duration: Ticks,
    pub has_picture: bool,
    pub has_sound: bool,
}

impl Source {
    fn has(&self, part: Part) -> bool {
        match part {
            Part::Picture => self.has_picture,
            Part::Sound | Part::Speech => self.has_sound,
        }
    }
}

/// What is known about one file so far.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub sound: Option<Arc<Sound>>,
    pub picture: Option<Arc<Picture>>,
    pub speech: Option<Arc<Transcript>>,
}

impl Known {
    fn has(&self, part: Part, language: Option<&str>) -> bool {
        match part {
            Part::Sound => self.sound.is_some(),
            Part::Picture => self.picture.is_some(),
            Part::Speech => self
                .speech
                .as_ref()
                .is_some_and(|speech| language.is_none() || speech.language.as_deref() == language),
        }
    }

    fn take(&mut self, found: Known) {
        self.sound = found.sound.or(self.sound.take());
        self.picture = found.picture.or(self.picture.take());
        self.speech = found.speech.or(self.speech.take());
    }
}

#[derive(Default)]
struct Entry {
    /// Size and time of the file when it was looked at. Another one makes a new entry.
    stamp: String,
    /// What was stored about it has been read.
    read: bool,
    known: Known,
    failed: HashMap<Part, String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Task {
    /// Reads what is stored.
    Read,
    Make(Part, Option<String>),
}

struct Asked {
    number: u64,
    media: Id,
    part: Part,
    language: Option<String>,
}

struct Running {
    media: Id,
    task: Task,
    /// Nobody waits for it.
    background: bool,
    cancel: CancelToken,
    done: (i64, i64),
}

#[derive(Default)]
struct Inner {
    /// Of the open project.
    folder: Option<PathBuf>,
    sources: Vec<Source>,
    engine: Option<Arc<dyn SpeechEngine>>,
    entries: HashMap<Id, Entry>,
    asked: Vec<Asked>,
    numbers: u64,
    running: Option<Running>,
    background: bool,
    resting: bool,
    closed: bool,
}

impl Inner {
    fn source(&self, media: Id) -> Option<&Source> {
        self.sources.iter().find(|source| source.id == media)
    }

    /// Forgets a file that is not the one it was.
    fn check(&mut self, media: Id) {
        let Some(source) = self.sources.iter().find(|source| source.id == media) else {
            self.entries.remove(&media);
            return;
        };
        let stamp = file_stamp(&source.file);
        if self
            .entries
            .get(&media)
            .is_none_or(|entry| entry.stamp != stamp)
        {
            let entry = Entry {
                stamp,
                // Nothing is stored for a project that has no index yet.
                read: !self.folder.as_deref().is_some_and(store::exists),
                ..Entry::default()
            };
            self.entries.insert(media, entry);
        }
    }

    fn next(&self) -> Option<(Source, Task, bool)> {
        let unread = |source: &&Source| {
            let entry = self.entries.get(&source.id);
            entry.is_some_and(|entry| !entry.read)
        };
        if let Some(source) = self.sources.iter().find(unread) {
            return Some((source.clone(), Task::Read, false));
        }
        let open = |media: Id, part: Part, language: Option<&str>| {
            self.entries.get(&media).is_some_and(|entry| {
                !entry.known.has(part, language) && !entry.failed.contains_key(&part)
            })
        };
        for asked in &self.asked {
            if open(asked.media, asked.part, asked.language.as_deref())
                && let Some(source) = self.source(asked.media)
            {
                let task = Task::Make(asked.part, asked.language.clone());
                return Some((source.clone(), task, false));
            }
        }
        if !self.background || self.resting {
            return None;
        }
        let speaks = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.missing().is_none());
        let parts = [Part::Sound, Part::Picture, Part::Speech].into_iter();
        for part in parts.filter(|part| *part != Part::Speech || (speaks && SPEECH_AHEAD)) {
            let wanted = |source: &&Source| source.has(part) && open(source.id, part, None);
            if let Some(source) = self.sources.iter().find(wanted) {
                return Some((source.clone(), Task::Make(part, None), true));
            }
        }
        None
    }

    /// Stops what runs when nobody needs it now. What it found so far is stored.
    fn stop_unneeded(&self) {
        let Some(running) = &self.running else {
            return;
        };
        let Task::Make(part, language) = &running.task else {
            return;
        };
        let waited_for = self.asked.iter().any(|asked| {
            asked.media == running.media && asked.part == *part && asked.language == *language
        });
        let may_run = running.background && self.background && !self.resting;
        if self.source(running.media).is_none() || !(waited_for || may_run) {
            running.cancel.cancel();
        }
    }
}

#[derive(Default)]
struct Shared {
    inner: Mutex<Inner>,
    /// Something to do, or something done.
    turn: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, inner: MutexGuard<'a, Inner>, limit: Duration) -> MutexGuard<'a, Inner> {
        let waited = self.turn.wait_timeout(inner, limit);
        waited.unwrap_or_else(|e| e.into_inner()).0
    }
}

/// The index of the open project. A copy can be handed to other threads.
#[derive(Clone)]
pub struct FootageIndex {
    shared: Arc<Shared>,
}

/// The session's end of the index: when it goes, the worker stops.
pub(crate) struct Footage {
    index: FootageIndex,
    started: bool,
    /// It belongs to another session, which looks after the worker.
    lent: bool,
}

/// A place in the queue. Dropping it takes the wish back.
pub struct Ask {
    shared: Arc<Shared>,
    number: u64,
    media: Id,
    part: Part,
    language: Option<String>,
}

fn cancelled() -> AppError {
    MediaError::Cancelled.into()
}

fn closed() -> AppError {
    AppError::state("the file is no longer in the open project")
}

/// Writes down a recording that belongs to no file. Nothing of it is kept.
pub(crate) fn hear(index: &FootageIndex, sound: &Audio, cancel: &CancelToken) -> Result<String> {
    speech::hear(index.engine()?.as_ref(), sound, cancel)
}

impl FootageIndex {
    /// What is known about a file at this moment.
    pub fn known(&self, media: Id) -> Known {
        let mut inner = self.shared.lock();
        inner.check(media);
        let entry = inner.entries.get(&media);
        entry.map(|entry| entry.known.clone()).unwrap_or_default()
    }

    /// Whether everything that is stored about the project's files has been read.
    pub fn is_read(&self) -> bool {
        self.shared.lock().entries.values().all(|entry| entry.read)
    }

    /// Waits until everything that is stored about the project's files has been read.
    pub fn read_all(&self, cancel: &CancelToken) -> Result<()> {
        let mut inner = self.shared.lock();
        let ids: Vec<Id> = inner.sources.iter().map(|source| source.id).collect();
        for id in ids {
            inner.check(id);
        }
        self.shared.turn.notify_all();
        while inner.entries.values().any(|entry| !entry.read) {
            if cancel.is_cancelled() || inner.closed {
                return Err(cancelled());
            }
            inner = self.shared.wait(inner, LOOK);
        }
        Ok(())
    }

    /// Why nothing can be written down at the moment, such as a model that is not installed.
    pub fn speech_missing(&self) -> Option<AppError> {
        match self.engine() {
            Ok(engine) => engine.missing(),
            Err(closed) => Some(closed),
        }
    }

    fn engine(&self) -> Result<Arc<dyn SpeechEngine>> {
        self.shared.lock().engine.clone().ok_or_else(closed)
    }

    /// Asks for a part of what can be known about a file. `language` is for speech; without it, it
    /// is found out.
    pub fn ask(&self, media: Id, part: Part, language: Option<String>) -> Result<Ask> {
        let mut inner = self.shared.lock();
        let source = inner.source(media).ok_or_else(closed)?;
        if !source.has(part) {
            return Err(AppError::invalid(match part {
                Part::Picture => "this file is no video",
                Part::Sound | Part::Speech => "this file has no sound",
            }));
        }
        inner.check(media);
        // What did not work before may work now.
        if let Some(entry) = inner.entries.get_mut(&media) {
            entry.failed.remove(&part);
        }
        inner.numbers += 1;
        let number = inner.numbers;
        inner.asked.push(Asked {
            number,
            media,
            part,
            language: language.clone(),
        });
        // Waiting comes before anything in the background.
        if let Some(running) = inner.running.as_ref().filter(|running| running.background)
            && (running.media, &running.task) != (media, &Task::Make(part, language.clone()))
        {
            running.cancel.cancel();
        }
        drop(inner);
        self.shared.turn.notify_all();
        Ok(Ask {
            shared: Arc::clone(&self.shared),
            number,
            media,
            part,
            language,
        })
    }

    /// The stored picture of a shot, [`SIDE`] pixels on its longer side.
    pub fn shot_picture(&self, media: Id, shot: usize) -> Option<Frame> {
        let (folder, file) = {
            let inner = self.shared.lock();
            (inner.folder.clone()?, inner.source(media)?.file.clone())
        };
        Store::new(&folder, content_id(&file).ok()?).load_shot(shot)
    }

    /// The share that is done of what runs, if anything does.
    pub fn progress(&self) -> Option<(Id, f64)> {
        let inner = self.shared.lock();
        let running = inner.running.as_ref()?;
        let (done, total) = running.done;
        Some((
            running.media,
            (done as f64 / total.max(1) as f64).clamp(0.0, 1.0),
        ))
    }
}

impl Ask {
    /// Waits for the answer. `progress` hears how much of the file is done, as time.
    pub fn wait(&self, cancel: &CancelToken, mut progress: impl FnMut(i64, i64)) -> Result<Known> {
        let mut inner = self.shared.lock();
        let mut told = None;
        loop {
            let entry = inner.entries.get(&self.media).ok_or_else(closed)?;
            if entry.read && entry.known.has(self.part, self.language.as_deref()) {
                return Ok(entry.known.clone());
            }
            if let Some(message) = entry.failed.get(&self.part) {
                let message = message.clone();
                let engine = inner.engine.clone().filter(|_| self.part == Part::Speech);
                drop(inner);
                let missing = engine.and_then(|engine| engine.missing());
                return Err(missing.unwrap_or(AppError::Failed(message)));
            }
            if cancel.is_cancelled() || inner.closed {
                return Err(cancelled());
            }
            let mine = inner.running.as_ref().filter(|running| {
                running.media == self.media
                    && matches!(&running.task, Task::Make(part, _) if *part == self.part)
            });
            let done = mine.map(|running| running.done);
            if done != told
                && let Some((done, total)) = done
            {
                drop(inner);
                progress(done, total);
                inner = self.shared.lock();
                told = Some((done, total));
                continue;
            }
            inner = self.shared.wait(inner, LOOK);
        }
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        let mut inner = self.shared.lock();
        inner.asked.retain(|asked| asked.number != self.number);
        inner.stop_unneeded();
    }
}

impl Footage {
    pub fn new() -> Footage {
        Footage {
            index: FootageIndex {
                shared: Arc::default(),
            },
            started: false,
            lent: false,
        }
    }

    /// The same index, for a session that works in a draft of the same project.
    pub fn lend(&self) -> Footage {
        Footage {
            index: self.index(),
            started: true,
            lent: true,
        }
    }

    pub fn index(&self) -> FootageIndex {
        self.index.clone()
    }

    /// Takes over the files of the open project; called whenever they may have changed.
    pub fn follow(&mut self, folder: Option<&Path>, sources: Vec<Source>) {
        let shared = &self.index.shared;
        let mut inner = shared.lock();
        let moved = inner.folder.as_deref() != folder;
        if !moved && inner.sources == sources {
            return;
        }
        if moved {
            inner.folder = folder.map(Path::to_path_buf);
            inner.entries.clear();
            if let Some(running) = &inner.running {
                running.cancel.cancel();
            }
        }
        let known: Vec<Id> = sources.iter().map(|source| source.id).collect();
        inner.sources = sources;
        inner.entries.retain(|id, _| known.contains(id));
        for id in known {
            if !inner.entries.contains_key(&id) {
                inner.check(id);
            }
        }
        inner.stop_unneeded();
        let work = !inner.sources.is_empty();
        drop(inner);
        shared.turn.notify_all();
        if work && !self.started {
            let shared = Arc::clone(shared);
            let thread = std::thread::Builder::new().name("reframe-footage".into());
            self.started = thread.spawn(move || work_on(&shared)).is_ok();
        }
    }

    pub fn set_engine(&self, engine: Arc<dyn SpeechEngine>) {
        let mut inner = self.index.shared.lock();
        let model = inner.engine.as_ref().map(|engine| engine.model());
        if model.is_some_and(|model| model != engine.model()) {
            for entry in inner.entries.values_mut() {
                entry.known.speech = None;
                entry.read = false;
            }
        }
        inner.engine = Some(engine);
        for entry in inner.entries.values_mut() {
            entry.failed.remove(&Part::Speech);
        }
        drop(inner);
        self.index.shared.turn.notify_all();
    }

    /// Whether everything is worked out ahead, and whether that has to wait at the moment.
    pub fn pace(&self, background: bool, resting: bool) {
        let mut inner = self.index.shared.lock();
        if (inner.background, inner.resting) == (background, resting) {
            return;
        }
        (inner.background, inner.resting) = (background, resting);
        inner.stop_unneeded();
        drop(inner);
        self.index.shared.turn.notify_all();
    }
}

impl Drop for Footage {
    fn drop(&mut self) {
        if self.lent {
            return;
        }
        let mut inner = self.index.shared.lock();
        inner.closed = true;
        // It ends at the next picture or sentence, and nobody waits for that.
        if let Some(running) = &inner.running {
            running.cancel.cancel();
        }
        drop(inner);
        self.index.shared.turn.notify_all();
    }
}

fn work_on(shared: &Shared) {
    let mut inner = shared.lock();
    while !inner.closed {
        let Some((source, task, background)) = inner.next() else {
            inner = shared.turn.wait(inner).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let cancel = CancelToken::new();
        inner.running = Some(Running {
            media: source.id,
            task: task.clone(),
            background,
            cancel: cancel.clone(),
            done: (0, source.duration.0),
        });
        let stamp = inner
            .entries
            .get(&source.id)
            .map(|entry| entry.stamp.clone());
        let (folder, engine) = (inner.folder.clone(), inner.engine.clone());
        drop(inner);
        let result = match (&folder, engine) {
            (Some(folder), Some(engine)) => {
                carry_out(shared, folder, engine.as_ref(), &source, &task, &cancel)
            }
            _ => Err(closed()),
        };
        inner = shared.lock();
        inner.running = None;
        let same_project = inner.folder == folder;
        let entry = inner.entries.get_mut(&source.id);
        // The project or the file may be another one by now.
        if let Some(entry) =
            entry.filter(|entry| same_project && Some(&entry.stamp) == stamp.as_ref())
        {
            entry.read = true;
            match (result, task) {
                (Ok(found), _) => entry.known.take(found),
                (Err(error), Task::Make(part, _)) if !error.is_cancelled() => {
                    entry.failed.insert(part, error.to_string());
                }
                _ => {}
            }
        }
        shared.turn.notify_all();
    }
}

fn carry_out(
    shared: &Shared,
    folder: &Path,
    engine: &dyn SpeechEngine,
    source: &Source,
    task: &Task,
    cancel: &CancelToken,
) -> Result<Known> {
    let content = content_id(&source.file)
        .map_err(|error| AppError::io("the media file could not be read", error))?;
    let store = Store::new(folder, content);
    let mut found = Known::default();
    let progress = |done: i64, total: i64| {
        if let Some(running) = &mut shared.lock().running {
            running.done = (done, total);
        }
    };
    let (file, duration) = (source.file.as_path(), source.duration);
    match task {
        Task::Read => {
            found.sound = store.load("").map(Arc::new);
            let picture = store.load::<Picture>("").filter(|picture| picture.complete);
            found.picture = picture.map(Arc::new);
            found.speech = speech::load(&store, engine).map(Arc::new);
        }
        Task::Make(Part::Sound, _) => {
            let sound = sound::measure(file, duration, cancel, &progress)?;
            store.save("", &sound);
            found.sound = Some(Arc::new(sound));
        }
        Task::Make(Part::Picture, _) => {
            let picture = picture::measure(file, duration, &store, cancel, &progress)?;
            found.picture = Some(Arc::new(picture));
        }
        Task::Make(Part::Speech, language) => {
            if let Some(missing) = engine.missing() {
                return Err(missing);
            }
            let writing = speech::Writing {
                file,
                duration,
                engine,
                language: language.as_deref(),
                store: &store,
                block: speech::BLOCK,
            };
            let said = speech::write_down(&writing, cancel, &progress)?;
            found.speech = Some(Arc::new(said));
        }
    }
    Ok(found)
}
