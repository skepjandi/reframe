//! Where media can be made, and making it: on this device, or by a service of the user.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use reframe_agent::generate::{self, Kind, Model, Order, Shape, Studio, Task, Wish};
use reframe_agent::model::{ApiKey, Cancel, Endpoint, ModelError};
use reframe_audio::library::wav;
use reframe_core::Made;
use reframe_generate::picture::{self, Files};
use reframe_generate::{GenerateError, Progress, speech};
use reframe_media::encode_png;
use reframe_neural::models::ModelStore;
use reframe_session::models::{CUTOUT_MODEL, PAINT_SET, SPEAK_SET};
use reframe_session::remake::{Landing, Site, Source, Want};
use reframe_session::state::EditorState;
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::device::Engine;
use super::pictures::{Finish, Ready};
use super::purse::{OwnServer, Purse, money};
use super::{Outcome, now, pace};
use crate::secrets::SecretStore;
use crate::servers::kind as kind_of_file;

/// Files wait here until they are in the project; one that was paid for is not lost.
const FOLDER: &str = "generated";

/// Somebody or something that makes media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Maker {
    /// Speaks on this device.
    Speaker,
    /// Makes pictures on this device.
    Painter,
    Studio(Studio),
}

/// The voices of the [`Maker::Speaker`], and how each sounds.
const VOICES: &[(&str, &str)] = &[
    ("Heart", "warm"),
    ("Bella", "lively"),
    ("Nicole", "whispering"),
    ("Sarah", "calm"),
    ("Michael", "firm"),
    ("Fenrir", "energetic"),
    ("Puck", "upbeat"),
];

/// What the makers on this device can do, in the words of the services.
const HERE: [Can; 2] = [
    Can {
        kind: Kind::VoiceOver,
        model: "",
        name: "Kokoro",
        voices: VOICES,
        shapes: &[],
        seconds: None,
        style: false,
        most: generate::MAX_PROMPT,
        tasks: &[],
        references: 0,
        sizes: false,
        see_through: false,
    },
    Can {
        kind: Kind::Picture,
        model: "",
        name: "FLUX.2 klein",
        voices: &[],
        shapes: &[Shape::Wide, Shape::Tall, Shape::Square],
        seconds: None,
        style: false,
        most: 1_500,
        tasks: &[
            Task::New,
            Task::Cutout,
            Task::Change,
            Task::Fill,
            Task::Extend,
        ],
        // The picture that is changed is one of them.
        references: picture::MOST_REFERENCES - 1,
        sizes: true,
        see_through: false,
    },
];

/// One thing a maker can do.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Can {
    pub kind: Kind,
    /// Empty where there is only one.
    pub model: &'static str,
    pub name: &'static str,
    pub voices: &'static [(&'static str, &'static str)],
    pub shapes: &'static [Shape],
    pub seconds: Option<(u32, u32)>,
    pub style: bool,
    pub most: usize,
    /// Of a picture.
    pub tasks: &'static [Task],
    pub references: usize,
    /// Whether it makes any size, and not only its shapes.
    pub sizes: bool,
    pub see_through: bool,
}

impl Can {
    fn of(model: &'static Model) -> Can {
        Can {
            kind: model.kind,
            model: model.id,
            name: model.name,
            voices: model.voices,
            shapes: model.shapes,
            seconds: model.seconds,
            style: model.style,
            most: model.max_prompt,
            tasks: model.tasks(),
            references: model.painting.map_or(0, |own| own.references),
            sizes: model.painting.is_some(),
            see_through: model.painting.is_some_and(|own| own.see_through),
        }
    }

    fn json(&self) -> Value {
        let voices = self.voices.iter();
        json!({
            "kind": self.kind.id(),
            "model": self.model,
            "name": self.name,
            "voices": voices.map(|(name, how)| json!({ "name": name, "how": how })).collect::<Vec<_>>(),
            "shapes": self.shapes,
            "seconds": self.seconds,
            "style": self.style,
            "most": self.most,
            "tasks": self.tasks,
            "references": self.references,
            "sizes": self.sizes,
        })
    }
}

impl Maker {
    pub fn all() -> impl Iterator<Item = Maker> {
        let studios = Studio::ALL.into_iter().map(Maker::Studio);
        [Maker::Speaker, Maker::Painter].into_iter().chain(studios)
    }

    pub fn id(self) -> &'static str {
        match self {
            Maker::Speaker => SPEAK_SET,
            Maker::Painter => PAINT_SET,
            Maker::Studio(studio) => studio.id(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Maker::Speaker => HERE[0].name,
            Maker::Painter => HERE[1].name,
            Maker::Studio(studio) => studio.name(),
        }
    }

    pub fn from_id(id: &str) -> Option<Maker> {
        Maker::all().find(|maker| maker.id() == id)
    }

    /// Whether nothing leaves the device.
    pub fn is_here(self) -> bool {
        !matches!(self, Maker::Studio(_))
    }

    /// What it could do. What it may is [`Works::can`].
    fn all_it_can(self) -> Vec<Can> {
        match self {
            Maker::Speaker => vec![HERE[0]],
            Maker::Painter => vec![HERE[1]],
            Maker::Studio(studio) => studio.models().iter().map(Can::of).collect(),
        }
    }
}

/// What the panel asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asking {
    maker: String,
    wish: Wish,
    #[serde(default)]
    site: Site,
    /// The price that was shown.
    #[serde(default)]
    cents: u64,
    /// How many to choose from.
    #[serde(default = "one")]
    count: u32,
}

fn one() -> u32 {
    1
}

/// The most answers to one wish.
const MOST_ANSWERS: u32 = 4;

pub(crate) struct Asked {
    pub maker: Maker,
    pub wish: Wish,
    pub site: Site,
    /// Of all of them.
    pub cents: u64,
    pub count: u32,
}

/// What of a design a task needs.
pub(crate) fn want(task: Task) -> Want {
    match task {
        Task::New | Task::Cutout => Want::New,
        Task::Change => Want::Change,
        Task::Fill => Want::Fill,
        Task::Extend => Want::Extend,
        Task::Split => Want::Split,
        Task::Enlarge => Want::Enlarge,
    }
}

/// What the project has to say to a wish.
pub(crate) fn source(state: &EditorState, wish: &Wish, site: &Site) -> Outcome<Option<Source>> {
    if wish.kind != Kind::Picture {
        return match *site == Site::default() {
            true => Ok(None),
            false => Err("only a picture has a place in a design".to_owned()),
        };
    }
    let source = state.source(want(wish.task), site);
    source.map(Some).map_err(|error| error.to_string())
}

impl Asked {
    pub fn read(arguments: &Value) -> Outcome<Asked> {
        let asking = Asking::deserialize(arguments).map_err(|error| error.to_string())?;
        let count = match (asking.wish.kind, asking.count) {
            (Kind::Picture, count) if (1..=MOST_ANSWERS).contains(&count) => count,
            (_, 1) => 1,
            _ => return Err(format!("1 to {MOST_ANSWERS} pictures can be made at once")),
        };
        Ok(Asked {
            maker: Maker::from_id(&asking.maker).ok_or("nobody has this name")?,
            wish: asking.wish,
            site: asking.site,
            cents: asking.cents,
            count,
        })
    }
}

fn studio(arguments: &Value) -> Outcome<Studio> {
    let studio = arguments["studio"].as_str().and_then(Studio::from_id);
    studio.ok_or_else(|| "there is no such service".to_owned())
}

/// A wish that can be carried out.
#[derive(Debug)]
pub(crate) enum Plan {
    Speak {
        voice: String,
        words: String,
    },
    /// `asked` is what the user wrote.
    Paint {
        order: picture::Order,
        /// As much work as it, without its pictures.
        outline: picture::Order,
        asked: String,
        task: Task,
    },
    Order(Order),
}

/// A wish with all that belongs to it.
pub(crate) struct Work {
    pub plan: Plan,
    /// The exact size a new picture gets.
    pub size: Option<[u32; 2]>,
    /// Of a picture.
    pub source: Option<Source>,
}

impl Plan {
    pub fn cents(&self) -> u64 {
        match self {
            Plan::Order(order) => order.cents(),
            _ => 0,
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Plan::Speak { .. } => Kind::VoiceOver,
            Plan::Paint { .. } => Kind::Picture,
            Plan::Order(order) => order.kind(),
        }
    }

    pub fn words(&self) -> &str {
        match self {
            Plan::Speak { words, .. } => words,
            Plan::Paint { asked, .. } => asked,
            Plan::Order(order) => &order.wish().prompt,
        }
    }

    pub fn task(&self) -> Task {
        match self {
            Plan::Speak { .. } => Task::New,
            Plan::Paint { task, .. } => *task,
            Plan::Order(order) => order.wish().task,
        }
    }

    /// What is worked with, for a person to read before.
    pub fn told(&self) -> Value {
        match self {
            Plan::Speak { voice, words } => json!({ "voice": voice, "prompt": words }),
            Plan::Paint { order, .. } => {
                let size = format!("{} x {}", order.width, order.height);
                json!({ "size": size, "prompt": order.prompt })
            }
            Plan::Order(order) => order.told(),
        }
    }
}

/// Pictures with their sizes, in pixels. A sound or a video has none.
pub(super) type Pictured = Vec<(PathBuf, [u32; 2])>;

/// A file that is not in the project yet. Give it to [`Works::settle`].
#[must_use]
pub(crate) struct Fresh {
    /// With the size of a picture. Several when one was taken apart.
    pub files: Pictured,
    pub landing: Landing,
    /// What is not as it was asked for.
    pub note: Option<&'static str>,
    pub made: Made,
    pub cents: u64,
    /// In the purse.
    numbers: Vec<u64>,
}

/// Everything that is needed to make something. Copies share it.
#[derive(Clone)]
pub(crate) struct Works {
    pub purse: Arc<Purse>,
    pub secrets: Arc<dyn SecretStore>,
    pub engine: Arc<dyn Engine>,
    pub store: Option<ModelStore>,
    /// The app's settings folder.
    pub folder: Option<PathBuf>,
    /// The models here fill the memory, so one works at a time.
    pub turn: Arc<Mutex<()>>,
    /// Counts pictures, so that no two begin alike.
    pub tries: Arc<AtomicU64>,
    /// Instead of the address of a service, in tests.
    pub elsewhere: Option<String>,
}

impl Fresh {
    /// Several answers to one wish become one.
    pub fn with(mut self, other: Fresh) -> Fresh {
        self.files.extend(other.files);
        self.numbers.extend(other.numbers);
        self.cents += other.cents;
        self.note = self.note.or(other.note);
        self
    }
}

impl Works {
    /// Whether the files of a maker on this device are there and it can work with them.
    pub fn is_installed(&self, set: &str) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        let set = store.manifest().set(set);
        set.is_some_and(|set| set.fits() && set.models.iter().all(|id| store.path(id).is_ok()))
    }

    pub fn is_ready(&self, maker: Maker) -> bool {
        match maker {
            Maker::Studio(studio) => self.purse.is_connected(studio),
            here => self.is_installed(here.id()),
        }
    }

    /// Those the user set up, on this device first.
    pub fn ready(&self) -> Vec<Maker> {
        Maker::all().filter(|maker| self.is_ready(*maker)).collect()
    }

    /// What it would cost, or `problem`, for the panel. It asks while the user still writes.
    pub fn price(&self, state: &EditorState, arguments: &Value) -> Value {
        let work = Asked::read(arguments).and_then(|asked| {
            let source = source(state, &asked.wish, &asked.site)?;
            let work = self.work(asked.maker, asked.wish, source)?;
            Ok((work.plan, u64::from(asked.count)))
        });
        match work {
            Ok((plan, count)) => {
                let takes = self.takes(&plan);
                let pictures = match &plan {
                    Plan::Order(order) => order.sent(),
                    _ => 0,
                };
                #[expect(clippy::cast_precision_loss)]
                let takes = takes.map(|takes| takes * count as f64);
                json!({
                    "cents": plan.cents() * count,
                    "sent": plan.told(),
                    "pictures": pictures,
                    "takes": takes,
                })
            }
            Err(problem) => json!({ "problem": problem }),
        }
    }

    /// Seconds, when something like it was made on this device before.
    fn takes(&self, plan: &Plan) -> Option<f64> {
        match (plan, &self.folder) {
            (Plan::Paint { outline, .. }, Some(folder)) => pace::seconds(folder, outline.work()),
            _ => None,
        }
    }

    /// Keeps the key of a service, or the address of the user's own server. Without a key it is the
    /// one that is kept already.
    pub fn connect(&self, arguments: &Value) -> Outcome {
        let studio = studio(arguments)?;
        let text = |name: &str| {
            arguments[name]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let server = match studio.takes_address() {
            true => {
                let address = text("address");
                Endpoint::parse(&address).map_err(|error| error.to_string())?;
                let (picture, speech) = (text("picture"), text("speech"));
                Some(OwnServer {
                    address,
                    picture,
                    speech,
                })
            }
            false => None,
        };
        let key = Zeroizing::new(text("key"));
        if key.is_empty() {
            let known = || self.secrets.get(studio.id()).ok().flatten().is_some();
            if studio.needs_key() && !known() {
                return Err(ModelError::BadKey.code().to_owned());
            }
        } else {
            ApiKey::new(key.as_str()).map_err(|error| error.code())?;
            let kept = self.secrets.set(studio.id(), &key);
            kept.map_err(|error| error.to_string())?;
        }
        self.purse.connect(studio, server)
    }

    /// Forgets a service, with its key unless the chat with `chat` needs it.
    pub fn disconnect(&self, arguments: &Value, chat: Option<&str>) -> Outcome {
        let studio = studio(arguments)?;
        self.purse.disconnect(studio)?;
        if chat != Some(studio.id()) && self.secrets.get(studio.id()).ok().flatten().is_some() {
            let deleted = self.secrets.delete(studio.id());
            deleted.map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// `chat` is the service of the chat, when it has a key.
    pub fn json(&self, project: Option<&Path>, chat: Option<&str>) -> Value {
        let told = self.purse.told(project);
        let server = self.purse.server().unwrap_or_default();
        let studios = Studio::ALL.into_iter().map(|studio| {
            let mut kinds: Vec<_> = studio
                .models()
                .iter()
                .map(|model| model.kind.id())
                .collect();
            kinds.dedup();
            let mut json = json!({
                "id": studio.id(),
                "name": studio.name(),
                "terms": studio.terms(),
                "address": studio.address(),
                "needs_key": studio.needs_key(),
                "takes_address": studio.takes_address(),
                "connected": self.purse.is_connected(studio),
                "same_key": chat == Some(studio.id()),
                "kinds": kinds,
            });
            if studio.takes_address() {
                json["address"] = server.address.as_str().into();
                json["picture"] = server.picture.as_str().into();
                json["speech"] = server.speech.as_str().into();
            }
            json
        });
        let makers = self.ready().into_iter().map(|maker| {
            json!({
                "id": maker.id(),
                "name": maker.name(),
                "here": maker.is_here(),
                "can": self.can(maker).iter().map(Can::json).collect::<Vec<_>>(),
            })
        });
        json!({
            "on": told.on,
            "pictures": told.pictures,
            "cents": told.cents,
            "limit": told.limit,
            "notes": told.notes,
            "studios": studios.collect::<Vec<_>>(),
            "makers": makers.collect::<Vec<_>>(),
        })
    }

    /// What it can do now: a service that gets no pictures does only what needs none, and nothing is cut out
    /// without the model for that.
    pub fn can(&self, maker: Maker) -> Vec<Can> {
        let mut can = maker.all_it_can();
        let closed = !maker.is_here() && !self.purse.sends_pictures();
        for can in &mut can {
            if closed {
                can.references = 0;
            }
            let cuts = can.see_through || self.has_cutout();
            can.tasks = match (can.tasks, closed, cuts) {
                (&[], ..) => &[],
                (_, true, true) => &[Task::New, Task::Cutout],
                (_, true, false) | (&[Task::New, Task::Cutout], _, false) => &[Task::New],
                ([Task::New, Task::Cutout, rest @ ..], _, false) if !rest.is_empty() => NO_CUTOUTS,
                (all, ..) => all,
            };
        }
        can
    }

    pub fn has_cutout(&self) -> bool {
        let store = self.store.as_ref();
        store.is_some_and(|store| store.path(CUTOUT_MODEL).is_ok())
    }

    /// # Errors
    /// What to change, in words for whoever asked.
    pub fn work(&self, maker: Maker, mut wish: Wish, source: Option<Source>) -> Outcome<Work> {
        let base = source.as_ref().and_then(Source::size);
        if wish.kind == Kind::Picture {
            wish.references = source.as_ref().map_or(0, Source::references);
            wish.fits_in = source.as_ref().is_some_and(Source::has_scene);
            if base.is_some() && (wish.size.is_some() || wish.shape.is_some()) {
                return Err("the picture keeps its size; leave out `size` and `shape`".to_owned());
            }
            let sends = base.is_some() || wish.references > 0;
            if sends && !maker.is_here() && !self.purse.sends_pictures() {
                return Err(CLOSED.to_owned());
            }
            let mut can = self.can(maker).into_iter();
            let own = can.find(|can| {
                can.kind == wish.kind && wish.model.as_deref().is_none_or(|own| own == can.model)
            });
            if wish.task == Task::Cutout
                && own.is_some_and(|own| !own.see_through)
                && !self.has_cutout()
            {
                return Err(NO_CUTOUT.to_owned());
            }
            let wanted = source.as_ref().and_then(|source| source.wanted);
            // One that makes only its own shapes fills the box as well as it can.
            let sizes = own.is_some_and(|own| own.sizes);
            if let Some([w, h]) = wanted.filter(|_| !sizes && wish.shape.is_none()) {
                let ratio = f64::from(w) / f64::from(h);
                wish.shape = Some(match ratio {
                    ratio if ratio > 1.3 => Shape::Wide,
                    ratio if ratio < 0.77 => Shape::Tall,
                    _ => Shape::Square,
                });
            }
            let wanted = wanted.filter(|_| sizes && wish.shape.is_none());
            wish.size = base.or(wish.size).or(wanted);
        }
        let size = wish.size.filter(|_| base.is_none());
        Ok(Work {
            size,
            plan: self.plan(maker, wish)?,
            source,
        })
    }

    fn plan(&self, maker: Maker, mut wish: Wish) -> Outcome<Plan> {
        if let Maker::Studio(studio) = maker {
            if studio == Studio::Server && wish.model.as_ref().is_none_or(String::is_empty) {
                let server = self.purse.server().unwrap_or_default();
                let model = match wish.kind {
                    Kind::Picture => server.picture,
                    _ => server.speech,
                };
                wish.model = (!model.is_empty()).then_some(model);
            }
            return Order::new(studio, wish).map(Plan::Order);
        }
        let Some(can) = self
            .can(maker)
            .into_iter()
            .find(|can| can.kind == wish.kind)
        else {
            return Err("this one makes something else".to_owned());
        };
        let letters = wish.prompt.chars().count();
        let silent = wish.kind == Kind::Picture && wish.task.has_mask();
        if (wish.prompt.trim().is_empty() && !silent) || letters > can.most {
            let most = can.most;
            return Err(format!("it needs 1 to {most} letters; there are {letters}"));
        }
        if wish.style.is_some() || wish.seconds.is_some() {
            return Err("`style` and `seconds` do not work on this device".to_owned());
        }
        match maker {
            Maker::Speaker => {
                let voice = wish.voice.unwrap_or_else(|| VOICES[0].0.to_owned());
                if VOICES.iter().all(|(name, _)| *name != voice) {
                    return Err(format!("there is no voice {voice:?}"));
                }
                speech::check(&wish.prompt).map_err(|error| error.to_string())?;
                let words = wish.prompt;
                Ok(Plan::Speak { voice, words })
            }
            _ => {
                if !can.tasks.contains(&wish.task) || wish.references > can.references {
                    return Err("the model on this device cannot do this yet".to_owned());
                }
                let shape = wish.shape.unwrap_or_default();
                let (width, height) = wish.size.map_or_else(|| size(shape), size_like);
                let order = picture::Order {
                    // The model has words of its own around a change or a gap.
                    prompt: match wish.task.has_picture() {
                        true => wish.prompt.trim().to_owned(),
                        false => generate::words(wish.task, &wish.prompt, 0, false),
                    },
                    width,
                    height,
                    seed: now(),
                    ..picture::Order::default()
                };
                if !wish.task.has_picture() {
                    order.check().map_err(|error| error.to_string())?;
                }
                let outline = outline(&order, wish.task, wish.references);
                Ok(Plan::Paint {
                    order,
                    outline,
                    asked: wish.prompt,
                    task: wish.task,
                })
            }
        }
    }

    /// Makes it. The caller has the user's yes when it costs something or leaves the device.
    ///
    /// # Errors
    /// What went wrong, and whether it may have been charged.
    pub fn make(
        &self,
        ready: &Ready,
        project: &Path,
        cancel: &Cancel,
        progress: &mut Progress<'_>,
    ) -> Outcome<Fresh> {
        let (plan, finish) = (&ready.plan, &ready.finish);
        if let Plan::Order(order) = plan {
            return self.order(order, finish, project, cancel);
        }
        let _turn = self.wait_for_turn(cancel)?;
        let mut watched = |done: f32| progress(done) && !cancel.is_cancelled();
        let mut seed = None;
        let (bytes, set) = match plan {
            Plan::Speak { voice, words } => {
                let voice = self.file(&format!("kokoro-{}", voice.to_ascii_lowercase()))?;
                let model = self.file("kokoro-82m")?;
                let audio = self.engine.speak(&model, &voice, words, &mut watched);
                (wav(&audio.map_err(said)?), SPEAK_SET)
            }
            Plan::Paint { order, .. } => {
                // Each answer to a wish is another one.
                let order = &picture::Order {
                    seed: order.seed + self.tries.fetch_add(1, Ordering::Relaxed),
                    ..order.clone()
                };
                seed = Some(order.seed);
                let files = Files {
                    encoder: self.file("qwen3-4b-q4")?,
                    transformer: self.file("flux-2-klein-4b-q4")?,
                    decoder: self.file("flux-2-small-decoder")?,
                };
                let start = Instant::now();
                let frame = self.engine.paint(&files, order, &mut watched);
                let frame = frame.map_err(said)?;
                if let Some(folder) = &self.folder {
                    pace::keep(folder, order.work(), start.elapsed());
                }
                let png = encode_png(&frame);
                (png.map_err(|error| error.to_string())?, PAINT_SET)
            }
            Plan::Order(_) => return Err("this is not made here".to_owned()),
        };
        let manifest = self.store.as_ref().map(ModelStore::manifest);
        let entry = manifest.and_then(|manifest| {
            let set = manifest.set(set)?;
            Some((set.name.clone(), manifest.get(manifest.first_of(set)?)?))
        });
        let (model, entry) = entry.ok_or(GONE)?;
        let raw = self.keep(plan.kind(), &bytes)?;
        let (files, note) = self.finish(finish, &[raw])?;
        Ok(Fresh {
            made: Made {
                how: finish.how(plan.task(), &files, seed),
                by: HERE_NAME.to_owned(),
                model,
                prompt: plan.words().to_owned(),
                at: now(),
                terms: entry.license_url.clone(),
            },
            files,
            landing: finish.landing.clone(),
            note,
            cents: 0,
            numbers: Vec::new(),
        })
    }

    fn file(&self, model: &str) -> Outcome<PathBuf> {
        let store = self.store.as_ref().ok_or(GONE)?;
        store.path(model).map_err(|_| GONE.to_owned())
    }

    fn wait_for_turn(&self, cancel: &Cancel) -> Outcome<MutexGuard<'_, ()>> {
        loop {
            match self.turn.try_lock() {
                _ if cancel.is_cancelled() => return Err(said(GenerateError::Stopped)),
                Ok(turn) => return Ok(turn),
                Err(TryLockError::Poisoned(turn)) => return Ok(turn.into_inner()),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn endpoint(&self, studio: Studio) -> Outcome<Endpoint> {
        let own = self.purse.server().map(|server| server.address);
        let address = self
            .elsewhere
            .clone()
            .or_else(|| studio.address().map(str::to_owned))
            .or(own)
            .ok_or("the address of the server is gone; the user has to enter it again")?;
        Endpoint::parse(&address).map_err(|error| error.to_string())
    }

    fn order(
        &self,
        order: &Order,
        finish: &Finish,
        project: &Path,
        cancel: &Cancel,
    ) -> Outcome<Fresh> {
        let studio = order.studio();
        let key = self.secrets.get(studio.id()).ok().flatten();
        let key = key.and_then(|key| ApiKey::new(&**key).ok());
        if key.is_none() && studio.needs_key() {
            return Err("the key for this is gone; the user has to enter it again".to_owned());
        }
        let endpoint = self.endpoint(studio)?;
        let what = match order.model() {
            "" => studio.name(),
            model => model,
        };
        let cents = order.cents();
        let number = self.purse.begin(project, what, cents)?;
        let bytes = match generate::make(order, &endpoint, key.as_ref(), cancel) {
            Ok(made) => made,
            Err(failure) if failure.free || cents == 0 => {
                self.purse.end(number, None, None)?;
                let charged = if cents == 0 {
                    ""
                } else {
                    "; nothing was charged"
                };
                return Err(format!("{}{charged}", failure.error));
            }
            Err(failure) => {
                let error = failure.error;
                let note = format!("{what}: {error}. It may have cost {}.", money(cents));
                self.purse.end(number, Some(cents), Some(note))?;
                return Err(format!(
                    "{error}; it may have been charged, so do not try again without asking the user"
                ));
            }
        };
        let cents = bytes.cents.unwrap_or(cents);
        let answers = [&bytes.bytes].into_iter().chain(&bytes.more);
        let kept = answers.map(|bytes| self.keep(order.kind(), bytes));
        let kept: Outcome<Vec<_>> = kept.collect();
        let kept = kept.and_then(|raw| self.finish(finish, &raw));
        let (files, note) = kept.inspect_err(|error| {
            // It was paid for either way, and that is told even if it cannot be written down.
            let note = (cents > 0).then(|| format!("{what} was paid for, but {error}"));
            let _ = self.purse.end(number, Some(cents), note);
        })?;
        Ok(Fresh {
            made: Made {
                how: finish.how(order.wish().task, &files, None),
                by: studio.name().to_owned(),
                model: what.to_owned(),
                prompt: order.wish().prompt.clone(),
                at: now(),
                terms: studio.terms().unwrap_or_default().to_owned(),
            },
            files,
            landing: finish.landing.clone(),
            note,
            cents,
            numbers: vec![number],
        })
    }

    /// Writes down what became of a file: it is in the project, or why it is not.
    pub fn settle(&self, fresh: Fresh, problem: Option<&str>) {
        if problem.is_none() {
            // The project has its own copy.
            for (file, _) in &fresh.files {
                let _ = fs::remove_file(file);
            }
        }
        let note = problem.map(|problem| {
            let file = fresh
                .files
                .first()
                .map(|(file, _)| file.display().to_string());
            let (model, file) = (&fresh.made.model, file.unwrap_or_default());
            format!("{model} was paid for but is not in the project: {problem}. The file is {file}")
        });
        for (at, number) in fresh.numbers.iter().enumerate() {
            // The sum is written down with the first. The file matters more than the record.
            let first = at == 0;
            let (cents, note) = (
                if first { fresh.cents } else { 0 },
                note.clone().filter(|_| first),
            );
            let _ = self.purse.end(*number, Some(cents), note);
        }
    }

    /// The folder for files that are not in a project.
    pub(super) fn waiting_room(&self) -> Outcome<PathBuf> {
        let folder = self.folder.clone().unwrap_or_else(std::env::temp_dir);
        let folder = folder.join(FOLDER);
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        Ok(folder)
    }

    /// Writes the file, if it is what was asked for by its content.
    pub(super) fn keep(&self, wanted: Kind, bytes: &[u8]) -> Outcome<PathBuf> {
        let ending = kind_of_file(bytes).ok_or("what came back is no picture, sound or video")?;
        let folder = self.waiting_room()?;
        let name = wanted.id().replace('_', "-");
        // Several can be made in one second.
        let file = tempfile::Builder::new()
            .prefix(&format!("{name}-{}-", now()))
            .suffix(ending)
            .rand_bytes(4)
            .tempfile_in(&folder)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                Ok(file.keep()?.1)
            });
        file.map_err(|error| error.to_string())
    }
}

const GONE: &str = "the model is not on this device any more; the user can download it again";
const CLOSED: &str = "pictures may not be sent to services; the user can allow it under Generate, Models and services, and is then asked each time";
const NO_CUTOUT: &str = "this one leaves the ground behind the thing, and the model that cuts it away is not on this device; the user can download it";
/// Who made it, when nobody else did.
const HERE_NAME: &str = "This device";

fn said(error: GenerateError) -> String {
    error.to_string()
}

/// What the model here can make of these proportions, in as many pixels as it always makes.
fn size_like([w, h]: [u32; 2]) -> (usize, usize) {
    let (wide, high) = size(Shape::Wide);
    let pixels = (wide * high) as f64;
    let ratio = (f64::from(w) / f64::from(h)).clamp(0.25, 4.0);
    let side = |side: f64| ((side / 16.0).round() as usize * 16).max(256);
    (side((pixels * ratio).sqrt()), side((pixels / ratio).sqrt()))
}

/// The tasks of the model here without the one that cuts things out.
const NO_CUTOUTS: &[Task] = &[Task::New, Task::Change, Task::Fill, Task::Extend];

/// The same order with the sizes of its pictures and nothing in them, to work out how long it takes.
fn outline(order: &picture::Order, task: Task, references: usize) -> picture::Order {
    let empty = |width, height| picture::Picture {
        width,
        height,
        rgb: Vec::new(),
    };
    let own = || empty(order.width, order.height);
    let mut like = vec![empty(1_024, 1_024); references];
    if task == Task::Change {
        like.insert(0, own());
    }
    picture::Order {
        references: like,
        gap: task.has_mask().then(|| picture::Gap {
            picture: own(),
            mask: Vec::new(),
        }),
        ..order.clone()
    }
}

/// In pixels. A processor alone takes many minutes for the larger ones.
fn size(shape: Shape) -> (usize, usize) {
    match (shape, reframe_generate::has_graphics()) {
        (Shape::Wide, true) => (1280, 720),
        (Shape::Tall, true) => (720, 1280),
        (Shape::Square, true) => (960, 960),
        (Shape::Wide, false) => (832, 464),
        (Shape::Tall, false) => (464, 832),
        (Shape::Square, false) => (624, 624),
    }
}
