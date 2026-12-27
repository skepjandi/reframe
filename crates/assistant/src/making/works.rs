//! Where media can be made, and making it: on this device, or by a service of the user.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use reframe_agent::generate::{self, Kind, Model, Order, Shape, Studio, Wish};
use reframe_agent::model::{ApiKey, Cancel, Endpoint, ModelError};
use reframe_audio::library::wav;
use reframe_core::Made;
use reframe_generate::picture::{self, Files};
use reframe_generate::{GenerateError, Progress, speech};
use reframe_media::encode_png;
use reframe_neural::models::ModelStore;
use reframe_session::models::{PAINT_SET, SPEAK_SET};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::device::Engine;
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

    pub fn can(self) -> Vec<Can> {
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
    /// The price that was shown.
    #[serde(default)]
    cents: u64,
}

pub(crate) struct Asked {
    pub maker: Maker,
    pub wish: Wish,
    pub cents: u64,
}

impl Asked {
    pub fn read(arguments: &Value) -> Outcome<Asked> {
        let asking = Asking::deserialize(arguments).map_err(|error| error.to_string())?;
        Ok(Asked {
            maker: Maker::from_id(&asking.maker).ok_or("nobody has this name")?,
            wish: asking.wish,
            cents: asking.cents,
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
    Speak { voice: String, words: String },
    Paint(picture::Order),
    Order(Order),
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
            Plan::Paint(_) => Kind::Picture,
            Plan::Order(order) => order.kind(),
        }
    }

    pub fn words(&self) -> &str {
        match self {
            Plan::Speak { words, .. } => words,
            Plan::Paint(order) => &order.prompt,
            Plan::Order(order) => &order.wish().prompt,
        }
    }

    /// What is worked with, for a person to read before.
    pub fn told(&self) -> Value {
        match self {
            Plan::Speak { voice, words } => json!({ "voice": voice, "prompt": words }),
            Plan::Paint(order) => {
                let size = format!("{} x {}", order.width, order.height);
                json!({ "size": size, "prompt": order.prompt })
            }
            Plan::Order(order) => order.told(),
        }
    }
}

/// A file that is not in the project yet. Give it to [`Works::settle`].
#[must_use]
pub(crate) struct Fresh {
    pub file: PathBuf,
    pub made: Made,
    pub cents: u64,
    /// In the purse.
    number: Option<u64>,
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
    /// Instead of the address of a service, in tests.
    pub elsewhere: Option<String>,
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
    pub fn price(&self, arguments: &Value) -> Value {
        let asked = Asked::read(arguments);
        match asked.and_then(|asked| self.plan(asked.maker, asked.wish)) {
            Ok(plan) => json!({
                "cents": plan.cents(),
                "sent": plan.told(),
                "takes": self.takes(&plan),
            }),
            Err(problem) => json!({ "problem": problem }),
        }
    }

    /// Seconds, when something like it was made on this device before.
    fn takes(&self, plan: &Plan) -> Option<f64> {
        match (plan, &self.folder) {
            (Plan::Paint(order), Some(folder)) => pace::seconds(folder, order.work()),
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
                "can": maker.can().iter().map(Can::json).collect::<Vec<_>>(),
            })
        });
        json!({
            "on": told.on,
            "cents": told.cents,
            "limit": told.limit,
            "notes": told.notes,
            "studios": studios.collect::<Vec<_>>(),
            "makers": makers.collect::<Vec<_>>(),
        })
    }

    /// # Errors
    /// What to change, in words for whoever asked.
    pub fn plan(&self, maker: Maker, mut wish: Wish) -> Outcome<Plan> {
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
        let Some(can) = maker.can().into_iter().find(|can| can.kind == wish.kind) else {
            return Err("this one makes something else".to_owned());
        };
        let letters = wish.prompt.chars().count();
        if wish.prompt.trim().is_empty() || letters > can.most {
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
                let (width, height) = size(wish.shape.unwrap_or_default());
                let order = picture::Order {
                    prompt: wish.prompt,
                    width,
                    height,
                    seed: now(),
                    ..picture::Order::default()
                };
                order.check().map_err(|error| error.to_string())?;
                Ok(Plan::Paint(order))
            }
        }
    }

    /// Makes it. The caller has the user's yes when it costs something or leaves the device.
    ///
    /// # Errors
    /// What went wrong, and whether it may have been charged.
    pub fn make(
        &self,
        plan: &Plan,
        project: &Path,
        cancel: &Cancel,
        progress: &mut Progress<'_>,
    ) -> Outcome<Fresh> {
        if let Plan::Order(order) = plan {
            return self.order(order, project, cancel);
        }
        let _turn = self.wait_for_turn(cancel)?;
        let mut watched = |done: f32| progress(done) && !cancel.is_cancelled();
        let (bytes, set) = match plan {
            Plan::Speak { voice, words } => {
                let voice = self.file(&format!("kokoro-{}", voice.to_ascii_lowercase()))?;
                let model = self.file("kokoro-82m")?;
                let audio = self.engine.speak(&model, &voice, words, &mut watched);
                (wav(&audio.map_err(said)?), SPEAK_SET)
            }
            Plan::Paint(order) => {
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
        Ok(Fresh {
            file: self.keep(plan.kind(), &bytes)?,
            made: Made {
                by: HERE_NAME.to_owned(),
                model,
                prompt: plan.words().to_owned(),
                at: now(),
                terms: entry.license_url.clone(),
            },
            cents: 0,
            number: None,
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

    fn order(&self, order: &Order, project: &Path, cancel: &Cancel) -> Outcome<Fresh> {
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
        let kept = self.keep(order.kind(), &bytes.bytes);
        let file = kept.inspect_err(|error| {
            // It was paid for either way, and that is told even if it cannot be written down.
            let note = (cents > 0).then(|| format!("{what} was paid for, but {error}"));
            let _ = self.purse.end(number, Some(cents), note);
        })?;
        Ok(Fresh {
            file,
            made: Made {
                by: studio.name().to_owned(),
                model: what.to_owned(),
                prompt: order.wish().prompt.clone(),
                at: now(),
                terms: studio.terms().unwrap_or_default().to_owned(),
            },
            cents,
            number: Some(number),
        })
    }

    /// Writes down what became of a file: it is in the project, or why it is not.
    pub fn settle(&self, fresh: Fresh, problem: Option<&str>) {
        if problem.is_none() {
            // The project has its own copy.
            let _ = fs::remove_file(&fresh.file);
        }
        let Some(number) = fresh.number else {
            return;
        };
        let note = problem.map(|problem| {
            let (model, file) = (&fresh.made.model, fresh.file.display());
            format!("{model} was paid for but is not in the project: {problem}. The file is {file}")
        });
        // The file matters more than the record.
        let _ = self.purse.end(number, Some(fresh.cents), note);
    }

    /// Writes the file, if it is what was asked for by its content.
    fn keep(&self, wanted: Kind, bytes: &[u8]) -> Outcome<PathBuf> {
        let ending = kind_of_file(bytes).ok_or("what came back is no picture, sound or video")?;
        let folder = self.folder.clone().unwrap_or_else(std::env::temp_dir);
        let folder = folder.join(FOLDER);
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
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
/// Who made it, when nobody else did.
const HERE_NAME: &str = "This device";

fn said(error: GenerateError) -> String {
    error.to_string()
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
