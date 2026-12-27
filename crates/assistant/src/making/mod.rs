//! Media that is generated: on this device, or with the user's own account at a service.
//!
//! [`Works`] makes a file and [`Jobs`] is what the user started in the panel. Here is the tool of the
//! agent. It is asked about every file that leaves the device or costs something.

mod device;
mod jobs;
mod pace;
mod purse;
mod works;

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reframe_agent::engine::{Note, ToolOutput, Tools, TurnTag};
use reframe_agent::generate::{Kind, MAX_PROMPT, Wish};
use reframe_agent::model::{Cancel, ToolCall, ToolSpec, Usage};
use reframe_media::CancelToken;
use reframe_tools::Part;
use reframe_tools::desk::{Caller, Turn};
use reframe_tools::policy::Outside;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub(crate) use device::OnDevice;
pub(crate) use jobs::Jobs;
pub(crate) use purse::Purse;
use purse::money;
pub(crate) use works::{Can, Maker, Works};

pub(crate) const MAKE: &str = "generate_media";

type Outcome<T = ()> = Result<T, String>;

fn now() -> u64 {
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

/// Takes `with` out of what the model asked for.
fn read(arguments: &Value) -> Outcome<(Option<Maker>, Wish)> {
    let mut arguments = Map::deserialize(arguments).map_err(|error| error.to_string())?;
    let maker = match arguments.remove("with") {
        None | Some(Value::Null) => None,
        Some(name) => {
            let known = name.as_str().and_then(Maker::from_id);
            Some(known.ok_or("`with` names nobody who makes media")?)
        }
    };
    let wish = Wish::deserialize(Value::Object(arguments)).map_err(|error| error.to_string())?;
    Ok((maker, wish))
}

impl ForAgent {
    /// The one that was named, or the first that can do it. Those here are first: they cost nothing.
    fn choose(&self, named: Option<Maker>, kind: Kind) -> Outcome<Maker> {
        let mut can = for_agent(&self.works).into_iter().filter(|maker| {
            named.is_none_or(|named| named == *maker)
                && maker.can().iter().any(|can| can.kind == kind)
        });
        can.next().ok_or_else(|| {
            "nothing the user set up makes this; they can add it under Generate in the app"
                .to_owned()
        })
    }

    fn run(
        &self,
        turn: &TurnTag,
        arguments: &Value,
        cancel: &Cancel,
        token: &CancelToken,
    ) -> Outcome<String> {
        let (named, wish) = read(arguments)?;
        let maker = self.choose(named, wish.kind)?;
        let plan = self.works.plan(maker, wish)?;
        // Before the user is asked for something that cannot be.
        self.works.purse.check(&self.project, plan.cents())?;
        let turn = Turn {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        let asked = Outside {
            server: maker.id().to_owned(),
            name: match maker {
                Maker::Studio(studio) => studio.name().to_owned(),
                _ => String::new(),
            },
            tool: title(plan.kind()).to_owned(),
            arguments: plan.told(),
            may_repeat: false,
            here: maker.is_here(),
        };
        let allowed = self.caller.may_call_outside(&turn, asked, token);
        allowed.map_err(|error| error.message)?;

        let fresh = self
            .works
            .make(&plan, &self.project, cancel, &mut |_| true)?;
        let (file, made, cents) = (fresh.file.clone(), fresh.made.clone(), fresh.cents);
        let brought = self.caller.bring_in(&turn, file, Some(made), token);
        let problem = brought.as_ref().err().map(|error| error.message.clone());
        self.works.settle(fresh, problem.as_deref());
        let reply = brought.map_err(|error| error.message)?;
        let Some(Part::Text(id)) = reply.parts.first() else {
            return Err("it was not taken in".to_owned());
        };
        let cost = match cents {
            0 => "it cost nothing".to_owned(),
            cents => format!("it cost about {}", money(cents)),
        };
        Ok(format!(
            "made media {id}, marked as generated; {cost}. Look at it or listen to it before you use it."
        ))
    }
}

/// As the user is asked.
fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::VoiceOver => "Make a voice-over",
        Kind::Picture => "Make a picture",
        Kind::Music => "Make music",
        Kind::SoundEffect => "Make a sound effect",
        Kind::Video => "Make a video",
    }
}

/// What the agent reads about one maker.
fn describe(maker: Maker) -> String {
    let can = maker.can();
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
        words
    });
    let kinds = kinds.collect::<Vec<_>>().join("; ");
    let place = match maker.is_here() {
        true => "on this device, free, nobody is asked",
        false => "a service, the user is asked each time",
    };
    format!("`{}` ({place}): {kinds}.", maker.id())
}

fn spec(makers: &[Maker]) -> ToolSpec {
    let kinds = Kind::ALL.into_iter().filter(|kind| {
        let mut can = makers.iter().flat_map(|maker| maker.can());
        can.any(|can| can.kind == *kind)
    });
    let kinds: Vec<_> = kinds.map(Kind::id).collect();
    let with: Vec<_> = makers.iter().map(|maker| maker.id()).collect();
    let about: Vec<_> = makers.iter().copied().map(describe).collect();
    ToolSpec {
        name: MAKE.to_owned(),
        description: format!(
            "Generates one file and adds it to the project's media. Use it only when the user asked for something generated. What they filmed, the included assets and your other tools come first. For a service the user sees the words and the price and has to allow each one, so get the words right before. On this device a picture can take minutes. Never imitate a real person, an artist or an existing song. Who can make what: {}",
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
                "seconds": { "type": "integer", "minimum": 1, "maximum": 600, "description": "video, music or sound effect" }
            },
            "required": ["kind", "prompt"],
            "additionalProperties": false
        }),
    }
}

impl<T: Tools> Tools for Making<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        let makers = self.studio.as_ref().map(|studio| for_agent(&studio.works));
        specs.extend(
            makers
                .filter(|makers| !makers.is_empty())
                .map(|makers| spec(&makers)),
        );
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

    /// A provider that gives these answers and then hangs up. Returns what it was asked for.
    fn provider(answers: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1beta", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let theirs = Arc::clone(&asked);
        std::thread::spawn(move || {
            for (status, answer) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                while lines.read_line(&mut head).unwrap() > 2 {}
                let length = head.to_lowercase();
                let length = length.split("content-length: ").nth(1).unwrap();
                let length = length.lines().next().unwrap().parse().unwrap();
                let mut body = vec![0; length];
                lines.read_exact(&mut body).unwrap();
                theirs
                    .lock()
                    .unwrap()
                    .push(serde_json::from_slice(&body).unwrap());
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
        let (limit, mut shown) = (Instant::now() + Duration::from_secs(30), Vec::new());
        while !thread.is_finished() {
            desk.wait(state, Duration::from_millis(5));
            state.poll();
            for ask in desk.questions() {
                let Asked::Approval(approval) = ask.what else {
                    panic!("another question");
                };
                let decision = decide(shown.len());
                shown.push(approval);
                desk.answer(ask.id, Answer::Decision(decision), state)
                    .unwrap();
            }
            assert!(Instant::now() < limit, "a call never ends");
        }
        (thread.join().unwrap(), shown)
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
            assert!(approval.arguments.iter().any(costs), "{approval:?}");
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
        let spec = spec(&for_agent(&{
            works.purse.switch(true).unwrap();
            works
        }));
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

        let price = works.price(&order("gemini", 0));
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
        let plan = json!({ "maker": "media_server", "wish": { "kind": "voice_over", "prompt": "Hi", "voice": "af_sky" } });
        assert_eq!(works.price(&plan)["cents"], 0);
        assert_eq!(works.price(&plan)["sent"]["model"], "kokoro");
    }
}
