//! Media that is generated: on this device, or with the user's own account at a service.
//!
//! [`Works`] makes a file and [`Jobs`] is what the user started in the panel. Here is the tool of the
//! agent. It is asked about every file that leaves the device or costs something.

mod device;
mod jobs;
mod pace;
mod pictures;
mod purse;
mod works;

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reframe_agent::engine::{Note, ToolOutput, Tools, TurnTag};
use reframe_agent::generate::{Kind, MAX_PROMPT, Task, Wish};
use reframe_agent::model::{Cancel, ToolCall, ToolSpec, Usage};
use reframe_core::Id;
use reframe_media::CancelToken;
use reframe_session::remake::{Landing, Site};
use reframe_tools::Part;
use reframe_tools::desk::{Answers, Caller, Turn};
use reframe_tools::policy::Outside;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub(crate) use device::OnDevice;
pub(crate) use jobs::Jobs;
use pictures::Ready;
pub(crate) use purse::Purse;
use purse::money;
pub(crate) use works::{Can, Maker, Works};
use works::{Fresh, Work, want};

pub(crate) const MAKE: &str = "generate_media";

type Outcome<T = ()> = Result<T, String>;

pub(crate) fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// The tools of the project, and one that makes media.
pub(crate) struct Making<T> {
    pub tools: T,
    /// `None` while nothing is set up.
    pub studio: Option<ForAgent>,
}

/// What the agent makes media with.
pub(crate) struct ForAgent {
    pub works: Works,
    pub project: PathBuf,
    pub caller: Caller,
}

/// The makers the agent may use: those here, and services only while the user lets it.
pub(crate) fn for_agent(works: &Works) -> Vec<Maker> {
    let paid = works.purse.is_on();
    let ready = works.ready().into_iter();
    ready.filter(|maker| paid || maker.is_here()).collect()
}

/// The names in [`Site`], which stand beside those of [`Wish`] for the model.
const SITE: [&str; 9] = [
    "clip",
    "layer",
    "area",
    "again",
    "around",
    "extend",
    "frame",
    "name",
    "references",
];
/// The most that is asked for in one question.
const MOST: usize = 8;

/// One of the things the model asked for.
struct Wanted {
    maker: Option<Maker>,
    wish: Wish,
    site: Site,
}

fn read_one(mut arguments: Map<String, Value>) -> Outcome<Wanted> {
    let maker = match arguments.remove("with") {
        None | Some(Value::Null) => None,
        Some(name) => {
            let known = name.as_str().and_then(Maker::from_id);
            Some(known.ok_or("`with` names nobody who makes media")?)
        }
    };
    let (site, wish): (Map<_, _>, Map<_, _>) = arguments
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .partition(|(name, _)| SITE.contains(&name.as_str()));
    let read = |error: serde_json::Error| error.to_string();
    Ok(Wanted {
        maker,
        wish: Wish::deserialize(Value::Object(wish)).map_err(read)?,
        site: Site::deserialize(Value::Object(site)).map_err(read)?,
    })
}

/// The thing itself, and those in `more`. What `more` does not say is as in the first.
fn read(arguments: &Value) -> Outcome<Vec<Wanted>> {
    let mut first = Map::deserialize(arguments).map_err(|error| error.to_string())?;
    let more = match first.remove("more") {
        None | Some(Value::Null) => Vec::new(),
        Some(more) => Vec::<Map<String, Value>>::deserialize(more)
            .map_err(|error| format!("`more`: {error}"))?,
    };
    if more.len() >= MOST {
        return Err(format!("ask for {MOST} at most at once"));
    }
    let shared = [
        "kind",
        "with",
        "task",
        "clip",
        "size",
        "shape",
        "references",
        "voice",
        "style",
    ];
    let shared: Map<_, _> = first
        .iter()
        .filter(|(name, _)| shared.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let more = more.into_iter().map(|own| {
        let mut whole = shared.clone();
        // One takes the place of the other.
        if own.contains_key("size") || own.contains_key("shape") {
            whole.remove("size");
            whole.remove("shape");
        }
        whole.extend(own);
        whole
    });
    let more: Vec<_> = more.collect();
    [first].into_iter().chain(more).map(read_one).collect()
}

impl ForAgent {
    /// The one that was named, or the first that can do it. Those here are first: they cost nothing.
    fn choose(&self, named: Option<Maker>, wish: &Wish, likes: usize) -> Outcome<Maker> {
        if let Some(named) = named
            && for_agent(&self.works).contains(&named)
        {
            return Ok(named);
        }
        let mut can = for_agent(&self.works).into_iter().filter(|maker| {
            named.is_none()
                && self.works.can(*maker).iter().any(|can| {
                    can.kind == wish.kind
                        && (wish.kind != Kind::Picture
                            || (can.tasks.contains(&wish.task) && can.references >= likes))
                })
        });
        can.next().ok_or_else(|| {
            "nothing the user set up makes this; they can add it under Generate in the app. For a picture that goes along they have to allow there that pictures are sent"
                .to_owned()
        })
    }

    fn work(&self, wanted: Wanted, token: &CancelToken) -> Outcome<(Maker, Work)> {
        let Wanted { maker, wish, site } = wanted;
        let maker = self.choose(maker, &wish, site.references.len())?;
        let source = match wish.kind {
            Kind::Picture => {
                let source = self.caller.source(want(wish.task), site, token);
                Some(source.map_err(|error| error.message)?)
            }
            _ if site == Site::default() => None,
            _ => return Err("only a picture has a place in a design".to_owned()),
        };
        Ok((maker, self.works.work(maker, wish, source)?))
    }

    /// Asks the user once for all that needs it. Returns those that were left out.
    fn may(
        &self,
        turn: &Turn,
        ready: &[(Maker, Ready)],
        token: &CancelToken,
    ) -> Outcome<Vec<usize>> {
        let away: Vec<usize> = (0..ready.len())
            .filter(|at| !ready[*at].0.is_here())
            .collect();
        // What is made here is asked about like an edit, and with the rest when there is one.
        let asked: Vec<usize> = match away.is_empty() {
            true => (0..ready.len()).collect(),
            false => away,
        };
        let first = &ready[asked[0]];
        let mut names: Vec<_> = asked.iter().map(|at| ready[*at].0).collect();
        names.dedup();
        let names: Vec<_> = names.iter().map(|maker| maker.name()).collect();
        let parts = asked.iter().map(|at| {
            let (maker, own) = &ready[*at];
            let mut told = own.plan.told();
            if names.len() > 1 {
                told["with"] = maker.name().into();
            }
            (told, own.sent.clone())
        });
        let cents = asked.iter().map(|at| ready[*at].1.plan.cents()).sum();
        let asks = Outside {
            server: first.0.id().to_owned(),
            name: match first.0.is_here() {
                true => String::new(),
                false => names.join(", "),
            },
            tool: match asked.len() {
                1 => title(first.1.plan.kind(), first.1.plan.task()).to_owned(),
                many => format!("Make {many} files"),
            },
            arguments: match (asked.len(), cents) {
                (1, _) | (_, 0) => json!({}),
                (_, cents) => {
                    json!({ "cost": format!("about {} for all, estimated", money(cents)) })
                }
            },
            parts: parts.collect(),
            may_repeat: false,
            here: first.0.is_here(),
        };
        let left_out = self.caller.may_call_parts(turn, asks, token);
        let left_out = left_out.map_err(|error| error.message)?;
        Ok(left_out
            .iter()
            .filter_map(|at| asked.get(*at).copied())
            .collect())
    }

    pub fn run(
        &self,
        turn: &TurnTag,
        arguments: &Value,
        cancel: &Cancel,
        token: &CancelToken,
    ) -> Outcome<String> {
        let mut works = Vec::new();
        for wanted in read(arguments)? {
            works.push(self.work(wanted, token)?);
        }
        // Before the user is asked for something that cannot be.
        let cents = works.iter().map(|(_, work)| work.plan.cents()).sum();
        self.works.purse.check(&self.project, cents)?;
        let mut ready = Vec::new();
        for (maker, work) in works {
            ready.push((maker, self.works.prepare(work)?));
        }
        let turn = Turn {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        let left_out = self.may(&turn, &ready, token)?;
        let (count, mut told, mut any) = (ready.len(), Vec::new(), false);
        for (at, (_, ready)) in ready.into_iter().enumerate() {
            if left_out.contains(&at) {
                told.push("the user left this one out".to_owned());
                continue;
            }
            let done = self
                .works
                .make(&ready, &self.project, cancel, &mut |_| true)
                .and_then(|fresh| self.take_in(&turn, fresh, token));
            any |= done.is_ok();
            told.push(done.unwrap_or_else(|error| error));
            if cancel.is_cancelled() {
                break;
            }
        }
        if count > 1 {
            for (at, line) in told.iter_mut().enumerate() {
                *line = format!("{}. {line}", at + 1);
            }
        }
        let told = told.join("\n");
        if !any {
            return Err(told);
        }
        Ok(format!(
            "{told}\nLook at what you made, or listen to it, before you go on."
        ))
    }

    fn take_in(&self, turn: &Turn, fresh: Fresh, token: &CancelToken) -> Outcome<String> {
        let taken = match (&fresh.landing, &fresh.files[..]) {
            (Landing::Media, [(file, _)]) => {
                let made = Some(fresh.made.clone());
                let brought = self.caller.bring_in(turn, file.clone(), made, token);
                brought.map(|reply| match reply.parts.first() {
                    Some(Part::Text(id)) => format!("made media {id}"),
                    _ => "made it".to_owned(),
                })
            }
            _ => {
                let answers = Answers {
                    files: fresh.files.clone(),
                    made: fresh.made.clone(),
                    landing: fresh.landing.clone(),
                };
                let landed = self.caller.land(turn, answers, token);
                landed.map(|landed| {
                    let list = |ids: &[Id]| {
                        let ids: Vec<_> = ids.iter().map(Id::to_string).collect();
                        ids.join(", ")
                    };
                    let mut text = format!("made media {}", list(&landed.assets));
                    if let Some(why) = landed.instead {
                        text += &format!(", but {why}, so it is in no design");
                    } else if !landed.layers.is_empty() {
                        text += &format!(" in layer {}", list(&landed.layers));
                    }
                    text
                })
            }
        };
        let problem = taken.as_ref().err().map(|error| error.message.clone());
        let cost = match fresh.cents {
            0 => "it cost nothing".to_owned(),
            cents => format!("it cost about {}", money(cents)),
        };
        let note = fresh
            .note
            .map(|note| format!("; {note}"))
            .unwrap_or_default();
        self.works.settle(fresh, problem.as_deref());
        let taken = taken.map_err(|error| error.message)?;
        Ok(format!("{taken}, marked as generated; {cost}{note}."))
    }
}

/// As the user is asked.
fn title(kind: Kind, task: Task) -> &'static str {
    match kind {
        Kind::VoiceOver => "Make a voice-over",
        Kind::Picture => match task {
            Task::New => "Make a picture",
            Task::Cutout => "Make a thing without background",
            Task::Change => "Change a picture",
            Task::Fill => "Fill a part of a picture",
            Task::Extend => "Extend a picture",
            Task::Split => "Take a picture apart",
            Task::Enlarge => "Enlarge a picture",
        },
        Kind::Music => "Make music",
        Kind::SoundEffect => "Make a sound effect",
        Kind::Video => "Make a video",
    }
}

/// What the agent reads about one maker.
fn describe(works: &Works, maker: Maker) -> String {
    let can = works.can(maker);
    let first = |kind: Kind| can.iter().find(|can| can.kind == kind);
    let kinds = Kind::ALL.into_iter().filter_map(first).map(|can: &Can| {
        let mut words = can.kind.id().to_owned();
        if let Some((least, most)) = can.seconds {
            words += &format!(" of {least} to {most} seconds");
        }
        if !can.voices.is_empty() {
            let voices = can.voices.iter().map(|(name, how)| format!("{name} {how}"));
            words += &format!(" (voices: {})", voices.collect::<Vec<_>>().join(", "));
        }
        if can.kind == Kind::Picture {
            let tasks: Vec<_> = can.tasks.iter().map(|task| task.id()).collect();
            words += &format!(" ({}", tasks.join(", "));
            if can.references > 0 {
                words += &format!("; up to {} references", can.references);
            }
            words += if can.sizes {
                "; any `size`)"
            } else {
                "; only a `shape`)"
            };
        }
        words
    });
    let kinds = kinds.collect::<Vec<_>>().join("; ");
    let place = match maker.is_here() {
        true => "on this device, free, nobody is asked",
        false => "a service, the user is asked each time",
    };
    format!("`{}` ({place}): {kinds}.", maker.id())
}

pub(crate) fn spec(works: &Works) -> ToolSpec {
    let makers = for_agent(works);
    let kinds = Kind::ALL.into_iter().filter(|kind| {
        let mut can = makers.iter().flat_map(|maker| works.can(*maker));
        can.any(|can| can.kind == *kind)
    });
    let kinds: Vec<_> = kinds.map(Kind::id).collect();
    let with: Vec<_> = makers.iter().map(|maker| maker.id()).collect();
    let tasks = Task::ALL.into_iter().filter(|task| {
        let mut can = makers.iter().flat_map(|maker| works.can(*maker));
        can.any(|can| can.tasks.contains(task))
    });
    let tasks: Vec<_> = tasks.map(Task::id).collect();
    let about: Vec<_> = makers.iter().map(|maker| describe(works, *maker)).collect();
    ToolSpec {
        name: MAKE.to_owned(),
        description: format!(
            "Generates a file and adds it to the project's media, or makes or changes a picture layer of a design. Use it only when the user asked for something generated. What they filmed, the included assets and your other tools come first: `pick_thing` lifts a thing out of a photo and fills the gap for free. For a service the user sees the words, the pictures that go along and the price, and has to allow it, so get the words right before, and ask for several things in one call with `more`. On this device a picture can take minutes. Never imitate a real person, an artist or an existing song. Who can make what: {}",
            about.join(" ")
        ),
        parameters: json!({
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": kinds },
                "prompt": { "type": "string", "maxLength": MAX_PROMPT,
                    "description": "voice_over: the words to speak, nothing else. Otherwise a description; for music say `instrumental` if nobody should sing" },
                "with": { "type": "string", "enum": with, "description": "who makes it; the first that can, if left out" },
                "voice": { "type": "string", "description": "voice_over: a voice of the one who makes it" },
                "style": { "type": "string", "maxLength": 300, "description": "voice_over by a service: how to speak, such as `calm and slow`" },
                "shape": { "type": "string", "enum": ["16:9", "9:16", "1:1"], "description": "picture or video" },
                "seconds": { "type": "integer", "minimum": 1, "maximum": 600, "description": "video, music or sound effect" },
                "task": { "type": "string", "enum": tasks, "description": "picture: `new` (the default); `cutout`, one thing with nothing around it; or for a picture layer: `change` what `prompt` says, `fill` an `area` (without `prompt` what is there is removed), `extend` it at its edges, `split` it into layers, `enlarge` it to twice the pixels. The layer keeps its place, size and looks, and one undo brings the old picture back" },
                "clip": { "type": "integer", "description": "picture: the graphic. A new picture becomes a layer in it" },
                "layer": { "type": "integer", "description": "the picture layer to work on, or for `new` and `cutout` an empty one to fill" },
                "again": { "type": "boolean", "description": "the same task as the layer's picture was made with, from the picture before it. Give its `task` too" },
                "around": { "type": "boolean", "description": "new or cutout in a layer: what is around it goes along, so that the light fits" },
                "area": { "type": "array", "maxItems": 1000, "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "description": "fill: the corners of the part, in the units of the graphic, with some margin around the whole thing" },
                "extend": { "type": "array", "items": { "type": "number", "minimum": 0 }, "minItems": 4, "maxItems": 4,
                    "description": "extend: how much to add left, top, right and bottom, in the units of the graphic" },
                "frame": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4,
                    "description": "new or cutout in a graphic: left, top, width and height of the layer" },
                "name": { "type": "string", "maxLength": 80, "description": "what a new layer is called" },
                "size": { "type": "array", "items": { "type": "integer", "minimum": 16, "maximum": 8192 }, "minItems": 2, "maxItems": 2,
                    "description": "new or cutout: width and height in pixels, instead of `shape`" },
                "references": { "type": "array", "items": { "type": "integer" }, "maxItems": 6,
                    "description": "pictures of the media that show what something should look like" },
                "more": { "type": "array", "maxItems": MOST - 1, "items": { "type": "object" },
                    "description": "further things with the same arguments, asked about together. What one leaves out of kind, with, task, clip, size, shape, references, voice and style is as in the first" }
            },
            "required": ["kind"],
            "additionalProperties": false
        }),
    }
}

impl<T: Tools> Tools for Making<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        let works = self.studio.as_ref().map(|studio| &studio.works);
        let works = works.filter(|works| !for_agent(works).is_empty());
        specs.extend(works.map(spec));
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name != MAKE && self.tools.only_reads(call)
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        let studio = self.studio.as_ref().filter(|_| call.name == MAKE);
        let Some(studio) = studio else {
            return self.tools.call(turn, call, cancel);
        };
        let token = CancelToken::new();
        let theirs = token.clone();
        let _hook = cancel.on_cancel(move || theirs.cancel());
        match studio.run(turn, &call.arguments, cancel, &token) {
            Ok(text) => ToolOutput::text(text),
            Err(reason) => ToolOutput::error(reason),
        }
    }

    fn start_skill(&self, name: &str) -> Result<String, String> {
        self.tools.start_skill(name)
    }

    fn is_over(&self) -> bool {
        self.tools.is_over()
    }

    fn others_used(&self, turn: &TurnTag) -> (Usage, Option<u64>) {
        self.tools.others_used(turn)
    }

    fn news(&self, turn: &TurnTag, wait: Duration) -> Option<Vec<Note>> {
        self.tools.news(turn, wait)
    }

    fn end_turn(&self, turn: &TurnTag) {
        self.tools.end_turn(turn);
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use base64::Engine as _;
    use reframe_agent::generate::Studio;
    use reframe_frame::{Audio, Frame};
    use reframe_generate::picture::{self, Files};
    use reframe_generate::{GenerateError, Progress};
    use reframe_neural::models::ModelStore;
    use reframe_session::state::EditorState;
    use reframe_tools::desk::{Answer, Asked, Desk};
    use reframe_tools::policy::{Approval, Decision, Mode, Policy};

    use super::device::Engine;
    use super::*;
    use crate::common::Bench;
    use crate::secrets::{SecretStore, SessionStore};

    mod with_pictures;

    /// A provider that gives these answers and then hangs up. Returns what it was asked for.
    fn provider(answers: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<Value>>>) {
        let mut answers = answers.into_iter();
        provider_that(answers.len(), move |_| answers.next().unwrap())
    }

    /// One that looks at `count` requests before it answers.
    fn provider_that(
        count: usize,
        mut answer: impl FnMut(&Value) -> (u16, String) + Send + 'static,
    ) -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1beta", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let theirs = Arc::clone(&asked);
        std::thread::spawn(move || {
            for _ in 0..count {
                let (mut stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                while lines.read_line(&mut head).unwrap() > 2 {}
                let length = head.to_lowercase();
                let length = length.split("content-length: ").nth(1).unwrap();
                let length = length.lines().next().unwrap().parse().unwrap();
                let mut body = vec![0; length];
                lines.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let (status, answer) = answer(&body);
                theirs.lock().unwrap().push(body);
                let size = answer.len();
                let head = "Content-Type: application/json\r\nConnection: close";
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\n{head}\r\nContent-Length: {size}\r\n\r\n{answer}"
                )
                .unwrap();
            }
        });
        (address, asked)
    }

    /// A tenth of a second of silence, as a WAV file in an answer.
    fn sound() -> String {
        let data = vec![0_u8; 4_800];
        let mut file = b"RIFF".to_vec();
        file.extend(4_836_u32.to_le_bytes());
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        file.extend(24_000_u32.to_le_bytes());
        file.extend(48_000_u32.to_le_bytes());
        file.extend(b"\x02\0\x10\0data");
        file.extend(4_800_u32.to_le_bytes());
        file.extend(data);
        let data = base64::engine::general_purpose::STANDARD.encode(file);
        json!({ "status": "completed", "steps": [{ "type": "model_output",
            "content": [{ "type": "audio", "data": data }] }] })
        .to_string()
    }

    /// Speaks and paints without a model. With `waits` it works until it is stopped.
    struct Pretend {
        waits: bool,
    }

    impl Pretend {
        fn work(&self, progress: &mut Progress<'_>) -> Result<(), GenerateError> {
            if !self.waits {
                return Ok(());
            }
            while progress(0.5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(GenerateError::Stopped)
        }
    }

    impl Engine for Pretend {
        fn speak(
            &self,
            model: &Path,
            voice: &Path,
            text: &str,
            progress: &mut Progress<'_>,
        ) -> Result<Audio, GenerateError> {
            assert!(model.exists() && voice.exists());
            self.work(progress)?;
            Ok(Audio::from_interleaved(24_000, 1, vec![0.25; 4_800 + text.len()]).unwrap())
        }

        fn paint(
            &self,
            _: &Files,
            order: &picture::Order,
            progress: &mut Progress<'_>,
        ) -> Result<Frame, GenerateError> {
            self.work(progress)?;
            let side = |side: usize| u32::try_from(side).unwrap();
            Ok(Frame::filled(side(order.width), side(order.height), [9, 99, 199, 255]).unwrap())
        }
    }

    /// Everything set up, with files of the right size in place of the models.
    fn works(folder: &Path, waits: bool, elsewhere: Option<String>) -> Works {
        let store = ModelStore::open(folder.join("models")).unwrap();
        for entry in &store.manifest().models {
            let file = File::create(store.dir().join(&entry.file)).unwrap();
            // Takes no room on the disk.
            file.set_len(entry.size).unwrap();
        }
        let secrets = SessionStore::default();
        secrets.set(Studio::Gemini.id(), "secret-key").unwrap();
        let purse = Purse::load(folder);
        purse.connect(Studio::Gemini, None).unwrap();
        purse.switch(true).unwrap();
        Works {
            purse: Arc::new(purse),
            secrets: Arc::new(secrets),
            engine: Arc::new(Pretend { waits }),
            store: Some(store),
            folder: Some(folder.to_path_buf()),
            turn: Arc::default(),
            tries: Arc::default(),
            elsewhere,
        }
    }

    const TURN: &str = "one";

    /// Lets the agent ask for these, one after the other, and answers what the user is asked.
    /// Returns the results and what the user was shown.
    fn ask(
        works: &Works,
        project: &Path,
        state: &mut EditorState,
        mode: Mode,
        wishes: Vec<Value>,
        decide: impl Fn(usize) -> Decision,
    ) -> (Vec<Outcome<String>>, Vec<Approval>) {
        let mut shown = Vec::new();
        let results = ask_and(works, project, state, mode, wishes, |approval| {
            shown.push(approval);
            Answer::Decision(decide(shown.len() - 1))
        });
        (results, shown)
    }

    fn ask_and(
        works: &Works,
        project: &Path,
        state: &mut EditorState,
        mode: Mode,
        wishes: Vec<Value>,
        mut decide: impl FnMut(Approval) -> Answer,
    ) -> Vec<Outcome<String>> {
        let mut desk = Desk::new(Arc::new(|| {}));
        let studio = ForAgent {
            works: works.clone(),
            project: project.to_path_buf(),
            caller: desk.seat("Claude", Policy::new(mode)),
        };
        let thread = std::thread::spawn(move || {
            let turn = TurnTag {
                name: TURN.to_owned(),
                label: "x".to_owned(),
            };
            let run = |wish| studio.run(&turn, &wish, &Cancel::new(), &CancelToken::new());
            wishes.into_iter().map(run).collect::<Vec<_>>()
        });
        let limit = Instant::now() + Duration::from_secs(120);
        while !thread.is_finished() {
            desk.wait(state, Duration::from_millis(5));
            state.poll();
            for ask in desk.questions() {
                let Asked::Approval(approval) = ask.what else {
                    panic!("another question");
                };
                desk.answer(ask.id, decide(approval), state).unwrap();
            }
            assert!(Instant::now() < limit, "a call never ends");
        }
        thread.join().unwrap()
    }

    #[test]
    fn nothing_is_paid_without_a_yes_to_these_words_and_this_price() {
        let blocked = r#"{"error":{"code":"safety","message":"no"}}"#.to_owned();
        let answers = vec![(200, sound()), (400, blocked), (500, "{}".to_owned())];
        let (address, asked) = provider(answers);
        let folder = tempfile::tempdir().unwrap();
        let Bench {
            mut state,
            folder: project,
            ..
        } = Bench::new();
        let works = works(folder.path(), false, Some(address));
        works.purse.set_limit(project.path(), 2).unwrap();
        let words = ["No.", "Yes.", "Blocked.", "Broken.", "Too much."];
        let wishes =
            words.map(|words| json!({ "kind": "voice_over", "prompt": words, "with": "gemini" }));
        let decide = |number| match number {
            0 => Decision::No,
            _ => Decision::Once,
        };
        let edit = Mode::Edit;
        let (results, shown) = ask(
            &works,
            project.path(),
            &mut state,
            edit,
            wishes.into(),
            decide,
        );

        assert!(results[0].is_err());
        assert!(results[1].as_ref().unwrap().contains("marked as generated"));
        let error = |at: usize| results[at].as_ref().unwrap_err();
        assert!(error(2).contains("nothing was charged"), "{results:?}");
        assert!(error(3).contains("may have been charged"), "{results:?}");
        assert!(error(4).contains("$0.02"), "{results:?}");
        // The user saw the words and the price of all that was sent, and of nothing else.
        let asked = asked.lock().unwrap();
        let sent: Vec<_> = asked
            .iter()
            .map(|body| &body["input"][0]["content"][0]["text"])
            .collect();
        assert_eq!(sent, ["Yes.", "Blocked.", "Broken."]);
        assert_eq!(shown.len(), 4);
        for approval in &shown {
            assert_eq!(approval.server.as_deref(), Some(Studio::Gemini.name()));
            assert!(!approval.may_repeat);
            let costs = |(name, text): &(String, String)| name == "cost" && text.contains("$0.01");
            assert!(
                approval.parts[0].arguments.iter().any(costs),
                "{approval:?}"
            );
        }
        let told = works.purse.told(Some(project.path()));
        assert_eq!((told.cents, told.notes.len()), (2, 1));

        let made = |state: &EditorState| -> Vec<_> {
            let assets = state.project().assets.iter();
            assets.filter_map(|asset| asset.made.clone()).collect()
        };
        let first = &made(&state)[0];
        assert_eq!(made(&state).len(), 1);
        assert_eq!(
            (first.prompt.as_str(), first.by.as_str()),
            ("Yes.", Studio::Gemini.name())
        );
        assert!(state.undo().unwrap() && state.redo().unwrap());
        assert_eq!(made(&state).len(), 1, "undo keeps the mark");
    }

    #[test]
    fn what_is_made_here_is_free_and_asked_about_like_an_edit() {
        let folder = tempfile::tempdir().unwrap();
        let Bench {
            mut state,
            folder: project,
            ..
        } = Bench::new();
        let works = works(folder.path(), false, None);
        works.purse.set_limit(project.path(), 0).unwrap();
        // No `with`: what is here comes before what costs something.
        let wish = |mode| vec![json!({ "kind": "voice_over", "prompt": format!("{mode:?}") })];
        for (mode, questions, works_out) in [
            (Mode::Edit, 0, true),
            (Mode::Ask, 1, true),
            (Mode::Plan, 0, false),
        ] {
            let once = |_| Decision::Once;
            let (results, shown) = ask(&works, project.path(), &mut state, mode, wish(mode), once);
            assert_eq!(results[0].is_ok(), works_out, "{mode:?} {results:?}");
            assert_eq!(shown.len(), questions, "{mode:?}");
            assert!(shown.iter().all(|asked| asked.server.is_none()));
        }
        let made: Vec<_> = state
            .project()
            .assets
            .iter()
            .filter_map(|a| a.made.clone())
            .collect();
        assert_eq!(made.len(), 2);
        assert_eq!(
            (made[0].by.as_str(), made[0].model.as_str()),
            ("This device", "Kokoro")
        );
        assert_eq!(works.purse.told(Some(project.path())).cents, 0);
        let left = std::fs::read_dir(folder.path().join("generated"))
            .unwrap()
            .count();
        assert_eq!(left, 0, "the project has its own copy");
    }

    #[test]
    fn the_agent_hears_only_of_what_it_may_use() {
        let folder = tempfile::tempdir().unwrap();
        let works = works(folder.path(), false, None);
        let names =
            |works: &Works| -> Vec<_> { for_agent(works).iter().map(|maker| maker.id()).collect() };
        let all = names(&works);
        assert!(all.contains(&"kokoro") && all.contains(&"gemini"));
        assert!(!all.contains(&"fal"), "nobody connected it");
        works.purse.switch(false).unwrap();
        assert!(
            !names(&works).contains(&"gemini") && works.is_ready(Maker::Studio(Studio::Gemini))
        );
        let store = works.store.as_ref().unwrap();
        store.remove("kokoro-puck").unwrap();
        assert!(
            !names(&works).contains(&"kokoro"),
            "a part of it is missing"
        );
        works.purse.switch(true).unwrap();
        let spec = spec(&works);
        assert!(spec.description.contains("asked each time"));
        assert!(
            spec.parameters["properties"]["with"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("gemini"))
        );
    }

    fn wait_for(jobs: &mut Jobs, works: &Works, state: &mut EditorState) -> Value {
        let limit = Instant::now() + Duration::from_secs(30);
        while jobs.is_working() {
            jobs.poll(works, state);
            assert!(Instant::now() < limit, "it never ends");
            std::thread::sleep(Duration::from_millis(5));
        }
        jobs.json(state.opened())
    }

    #[test]
    fn the_panel_makes_what_was_shown_and_nothing_else() {
        let (address, asked) = provider(vec![(200, sound())]);
        let folder = tempfile::tempdir().unwrap();
        let mut bench = Bench::new();
        let works = works(folder.path(), false, Some(address));
        let mut jobs = Jobs::new(Arc::new(|| {}));
        let order = |maker: &str, cents: u64| json!({ "maker": maker, "cents": cents, "wish": { "kind": "voice_over", "prompt": "Hello." } });
        // Another price than the one it has, and a service that is not set up.
        for refused in [order("gemini", 0), order("eleven_labs", 1)] {
            assert!(jobs.begin(works.clone(), &bench.state, &refused).is_err());
        }
        assert!(asked.lock().unwrap().is_empty());

        let price = works.price(&bench.state, &order("gemini", 0));
        assert_eq!(price["sent"]["prompt"], "Hello.");
        let paid = order("gemini", price["cents"].as_u64().unwrap());
        jobs.begin(works.clone(), &bench.state, &paid).unwrap();
        jobs.begin(works.clone(), &bench.state, &order("kokoro", 0))
            .unwrap();
        let shown = wait_for(&mut jobs, &works, &mut bench.state);
        assert_eq!(asked.lock().unwrap().len(), 1);
        for (at, by) in [(0, "This device"), (1, "Google Gemini")] {
            assert_eq!(shown[at]["state"], "done", "{shown}");
            let asset = shown[at]["asset"].as_str().unwrap();
            let assets = &bench.state.project().assets;
            let asset = assets.iter().find(|a| a.id.to_string() == asset).unwrap();
            assert_eq!(asset.made.as_ref().unwrap().by, by);
        }
        let project = bench.state.folder().unwrap().to_path_buf();
        assert_eq!(works.purse.told(Some(&project)).cents, 1);
    }

    #[test]
    fn work_can_be_stopped_and_a_second_picture_waits_for_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let mut bench = Bench::new();
        let works = works(folder.path(), true, None);
        let mut jobs = Jobs::new(Arc::new(|| {}));
        let before = bench.state.project().assets.len();
        let order = json!({ "maker": "kokoro", "wish": { "kind": "voice_over", "prompt": "Hi." } });
        let first = jobs.begin(works.clone(), &bench.state, &order).unwrap();
        let limit = Instant::now() + Duration::from_secs(30);
        while jobs.json(bench.state.opened())[0]["done"].is_null() {
            jobs.poll(&works, &mut bench.state);
            assert!(Instant::now() < limit, "it never begins");
        }
        let second = jobs.begin(works.clone(), &bench.state, &order).unwrap();
        std::thread::sleep(Duration::from_millis(120));
        jobs.poll(&works, &mut bench.state);
        assert!(
            jobs.json(bench.state.opened())[0]["done"].is_null(),
            "both work at once"
        );
        jobs.dismiss(first);
        jobs.dismiss(second);
        assert_eq!(wait_for(&mut jobs, &works, &mut bench.state), json!([]));
        assert_eq!(bench.state.project().assets.len(), before);
    }

    #[test]
    fn a_key_of_the_chat_is_shared_and_stays_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let works = works(folder.path(), false, None);
        let router = json!({ "studio": "open_router" });
        assert!(works.connect(&router).is_err(), "there is no key");
        works.secrets.set("open_router", "sk-or-1").unwrap();
        works.connect(&router).unwrap();
        works.disconnect(&router, Some("open_router")).unwrap();
        assert!(works.secrets.get("open_router").unwrap().is_some());
        works.connect(&router).unwrap();
        works.disconnect(&router, None).unwrap();
        assert!(works.secrets.get("open_router").unwrap().is_none());

        let server = |address: &str| json!({ "studio": "media_server", "address": address, "speech": "kokoro" });
        assert!(works.connect(&server("http://example.com/v1")).is_err());
        works.connect(&server("http://127.0.0.1:8880/v1")).unwrap();
        let told = works.json(None, None);
        assert!(
            !told.to_string().contains("secret-key"),
            "a key cannot be read"
        );
        let state = EditorState::with_audio(reframe_session::audio_engine::silent_factory());
        let plan = json!({ "maker": "media_server", "wish": { "kind": "voice_over", "prompt": "Hi", "voice": "af_sky" } });
        assert_eq!(works.price(&state, &plan)["cents"], 0);
        assert_eq!(works.price(&state, &plan)["sent"]["model"], "kokoro");
    }
}
