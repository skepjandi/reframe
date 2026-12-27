//! Media the agent has generated with the user's own account: whether it may, what it cost, and the
//! tool.
//!
//! Every file is asked for with its price. What was begun is written down before it is sent, so
//! that after a crash it counts as paid and is told, and is never sent a second time by itself.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reframe_agent::engine::{Note, ToolOutput, Tools, TurnTag};
use reframe_agent::generate::{self, Kind, MAX_PROMPT, PROVIDER, TERMS, VOICES, Wish, dollars};
use reframe_agent::model::{ApiKey, Cancel, Endpoint, ToolCall, ToolSpec, Usage};
use reframe_agent::service::Service;
use reframe_core::Made;
use reframe_media::CancelToken;
use reframe_tools::Part;
use reframe_tools::desk::{Caller, Turn};
use reframe_tools::policy::Outside;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::secrets::SecretStore;
use crate::servers::kind;

const FILE: &str = "generated.json";
/// Files wait here until they are in the project; one that was paid for is not lost.
const FOLDER: &str = "generated";
const MAX_BYTES: u64 = 1 << 20;
const MAX_NOTES: usize = 20;
/// Cents for one project, until the user sets something else.
const LIMIT: u64 = 200;

pub(crate) const MAKE: &str = "generate_media";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Spending {
    cents: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u64>,
}

/// A request that is under way.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Begun {
    number: u64,
    project: PathBuf,
    what: String,
    cents: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Record {
    on: bool,
    next: u64,
    projects: BTreeMap<PathBuf, Spending>,
    begun: Vec<Begun>,
    /// What the user should know: something may have been charged, or a file waits.
    notes: Vec<String>,
}

/// What generated media cost, in the app's settings folder.
#[derive(Default)]
pub(crate) struct Purse {
    folder: Option<PathBuf>,
    record: Mutex<Record>,
}

type Outcome<T = ()> = Result<T, String>;

impl Record {
    fn note(&mut self, text: String) {
        self.notes.push(text);
        let more = self.notes.len().saturating_sub(MAX_NOTES);
        self.notes.drain(..more);
    }

    /// Counts a request whose end is not known as paid.
    fn count(&mut self, begun: &Begun) {
        self.projects
            .entry(begun.project.clone())
            .or_default()
            .cents += begun.cents;
    }
}

impl Purse {
    pub fn load(folder: &Path) -> Purse {
        let file = folder.join(FILE);
        let small = fs::metadata(&file).is_ok_and(|meta| meta.len() <= MAX_BYTES);
        let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
        // Damaged means off: nothing is spent before the user switches it on again.
        let record = text.and_then(|text| serde_json::from_str(&text).ok());
        let mut record: Record = record.unwrap_or_default();
        for begun in std::mem::take(&mut record.begun) {
            record.count(&begun);
            record.note(format!(
                "{} was under way when the app ended. It may have cost {} and was not repeated.",
                begun.what,
                money(begun.cents)
            ));
        }
        let purse = Purse {
            folder: Some(folder.to_path_buf()),
            record: Mutex::new(record),
        };
        // If it cannot be written, the same is told again next time.
        let _ = purse.change(|_| Ok(()));
        purse
    }

    /// Changes the record and writes it down. When that fails, nothing has changed.
    fn change<T>(&self, change: impl FnOnce(&mut Record) -> Outcome<T>) -> Outcome<T> {
        let mut record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        let before = serde_json::to_value(&*record).map_err(|error| error.to_string())?;
        let done = change(&mut record).and_then(|done| {
            let written = self.write(&record).map(|()| done);
            written.map_err(|error| format!("this could not be written down: {error}"))
        });
        if done.is_err() {
            *record = serde_json::from_value(before).unwrap_or_default();
        }
        done
    }

    fn write(&self, record: &Record) -> io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        fs::create_dir_all(folder)?;
        let text = serde_json::to_string_pretty(record).map_err(io::Error::other)?;
        let part = folder.join(format!("{FILE}.part"));
        fs::write(&part, text)?;
        fs::rename(part, folder.join(FILE))
    }

    pub fn is_on(&self) -> bool {
        self.record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .on
    }

    pub fn switch(&self, on: bool) -> Outcome {
        self.change(|record| {
            record.on = on;
            Ok(())
        })
    }

    pub fn set_limit(&self, project: &Path, cents: u64) -> Outcome {
        self.change(|record| {
            let spending = record.projects.entry(project.to_path_buf()).or_default();
            spending.limit = Some(cents);
            Ok(())
        })
    }

    pub fn forget_notes(&self) -> Outcome {
        self.change(|record| {
            record.notes.clear();
            Ok(())
        })
    }

    pub fn json(&self, project: Option<&Path>, has_key: bool) -> Value {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        let spending = project.and_then(|project| record.projects.get(project).cloned());
        let spending = spending.unwrap_or_default();
        json!({
            "on": record.on,
            "has_key": has_key,
            "provider": PROVIDER,
            "terms": TERMS,
            "cents": spending.cents,
            "limit": spending.limit.unwrap_or(LIMIT),
            "notes": record.notes,
        })
    }

    /// Whether so much more stays within the limit, with what is under way.
    fn fits(record: &Record, project: &Path, cents: u64) -> Outcome {
        let spending = record.projects.get(project).cloned().unwrap_or_default();
        let here = |begun: &&Begun| begun.project == project;
        let under_way: u64 = record
            .begun
            .iter()
            .filter(here)
            .map(|begun| begun.cents)
            .sum();
        let (used, limit) = (spending.cents + under_way, spending.limit.unwrap_or(LIMIT));
        if used + cents <= limit {
            return Ok(());
        }
        Err(format!(
            "this would cost {}, and {} of the {} the user set for this project are used; only the user can change that, in the settings",
            money(cents),
            money(used),
            money(limit)
        ))
    }

    fn check(&self, project: &Path, cents: u64) -> Outcome {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        Purse::fits(&record, project, cents)
    }

    /// Written down before anything is sent.
    fn begin(&self, project: &Path, what: &str, cents: u64) -> Outcome<u64> {
        self.change(|record| {
            Purse::fits(record, project, cents)?;
            record.next += 1;
            record.begun.push(Begun {
                number: record.next,
                project: project.to_path_buf(),
                what: what.to_owned(),
                cents,
            });
            Ok(record.next)
        })
    }

    fn end(&self, number: u64, paid: bool, note: Option<String>) -> Outcome {
        self.change(|record| {
            let at = record.begun.iter().position(|begun| begun.number == number);
            if let Some(begun) = at.map(|at| record.begun.remove(at))
                && paid
            {
                record.count(&begun);
            }
            if let Some(note) = note {
                record.note(note);
            }
            Ok(())
        })
    }
}

fn money(cents: u64) -> String {
    format!("${:.2}", dollars(cents))
}

/// The tools of the project, and one that makes media.
pub(crate) struct Making<T> {
    pub tools: T,
    /// `None` while it is not set up.
    pub maker: Option<Maker>,
}

pub(crate) struct Maker {
    pub purse: Arc<Purse>,
    pub secrets: Arc<dyn SecretStore>,
    pub project: PathBuf,
    pub caller: Caller,
    pub address: String,
}

impl Maker {
    fn run(
        &self,
        turn: &TurnTag,
        arguments: &Value,
        cancel: &Cancel,
        token: &CancelToken,
    ) -> Outcome<String> {
        let wish = Wish::deserialize(arguments).map_err(|error| error.to_string())?;
        wish.check()?;
        let cents = wish.cents();
        // Before the user is asked for something that cannot be.
        self.purse.check(&self.project, cents)?;
        let turn = Turn {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        let asked = Outside {
            server: "google".to_owned(),
            name: PROVIDER.to_owned(),
            tool: wish.kind.name().to_owned(),
            arguments: wish.told(),
            may_repeat: false,
        };
        let allowed = self.caller.may_call_outside(&turn, asked, token);
        allowed.map_err(|error| error.message)?;
        let key = self.secrets.get(Service::Gemini.id());
        let key = key.ok().flatten().and_then(|key| ApiKey::new(&**key).ok());
        let key = key.ok_or("the key for this is gone; the user has to enter it again")?;
        let endpoint = Endpoint::parse(&self.address).map_err(|error| error.to_string())?;

        let what = wish.kind.model();
        let number = self.purse.begin(&self.project, what, cents)?;
        let made = generate::make(&endpoint, &key, &wish, cancel);
        let bytes = match made {
            Ok(bytes) => bytes,
            Err(error) if generate::was_free(&error) => {
                self.purse.end(number, false, None)?;
                return Err(format!("{error}; nothing was charged"));
            }
            Err(error) => {
                let note = format!("{what}: {error}. It may have cost {}.", money(cents));
                self.purse.end(number, true, Some(note))?;
                return Err(format!(
                    "{error}; it may have been charged, so do not try again without asking the user"
                ));
            }
        };
        let kept = self.keep(&wish, &bytes);
        let brought = kept.and_then(|file| {
            let made = Made {
                by: PROVIDER.to_owned(),
                model: what.to_owned(),
                prompt: wish.prompt.clone(),
                at: now(),
                terms: TERMS.to_owned(),
            };
            let reply = self.caller.bring_in(&turn, file.clone(), Some(made), token);
            let reply = reply
                .map_err(|error| format!("{}; the file is in {}", error.message, file.display()))?;
            // The project has its own copy.
            let _ = fs::remove_file(file);
            Ok(reply)
        });
        let problem = brought.as_ref().err();
        let note =
            problem.map(|error| format!("{what} was paid for but is not in the project: {error}"));
        // It was paid for either way, and the file matters more than the record.
        let _ = self.purse.end(number, true, note);
        match brought?.parts.first() {
            Some(Part::Text(id)) => Ok(format!(
                "made media {id}, marked as generated; it cost about {}. Look at it or listen to it before you use it.",
                money(cents)
            )),
            _ => Err("it was not taken in".to_owned()),
        }
    }

    /// Writes the file, if it is what was asked for by its content.
    fn keep(&self, wish: &Wish, bytes: &[u8]) -> Outcome<PathBuf> {
        let ending = kind(bytes).ok_or("what came back is no picture, sound or video")?;
        let folder = self.purse.folder.clone().unwrap_or_else(std::env::temp_dir);
        let folder = folder.join(FOLDER);
        let name = match wish.kind {
            Kind::VoiceOver => "voice-over",
            Kind::Picture => "picture",
            Kind::Music => "music",
            Kind::Video => "video",
        };
        let file = folder.join(format!("{name}-{}{ending}", now()));
        fs::create_dir_all(&folder)
            .and_then(|()| fs::write(&file, bytes))
            .map_err(|error| error.to_string())?;
        Ok(file)
    }
}

pub(crate) fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

impl<T: Tools> Tools for Making<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        if self.maker.is_some() {
            let voices = VOICES.iter().map(|(name, _)| *name).collect::<Vec<_>>();
            let sound: Vec<_> = VOICES
                .iter()
                .map(|(name, how)| format!("{name} {how}"))
                .collect();
            specs.push(ToolSpec {
                name: MAKE.to_owned(),
                description: format!(
                    "Makes one file with the user's paid account and adds it to the project's media: a voice-over, a picture, music of one to five minutes, or a video of 3 to 10 seconds. Use it only when the user asked for something generated. What they filmed, the included assets and your other tools come first. The user sees the words and the price and has to allow each one, so get the words right before. Never imitate a real person, an artist or an existing song. Voices: {}.",
                    sound.join(", ")
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": ["voice_over", "picture", "music", "video"] },
                        "prompt": { "type": "string", "maxLength": MAX_PROMPT,
                            "description": "voice_over: the words to speak, nothing else. Otherwise a description; for music say `instrumental` if nobody should sing" },
                        "voice": { "type": "string", "enum": voices },
                        "style": { "type": "string", "maxLength": 300, "description": "voice_over: how to speak, such as `calm and slow`" },
                        "shape": { "type": "string", "enum": ["16:9", "9:16", "1:1"], "description": "picture or video" },
                        "seconds": { "type": "integer", "minimum": 3, "maximum": 10, "description": "video" }
                    },
                    "required": ["kind", "prompt"],
                    "additionalProperties": false
                }),
            });
        }
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name != MAKE && self.tools.only_reads(call)
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        let maker = self.maker.as_ref().filter(|_| call.name == MAKE);
        let Some(maker) = maker else {
            return self.tools.call(turn, call, cancel);
        };
        let token = CancelToken::new();
        let theirs = token.clone();
        let _hook = cancel.on_cancel(move || theirs.cancel());
        match maker.run(turn, &call.arguments, cancel, &token) {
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
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    use base64::Engine as _;
    use reframe_tools::desk::{Answer, Asked, Desk};
    use reframe_tools::policy::{Decision, Mode, Policy};

    use super::*;
    use crate::common::Bench;
    use crate::secrets::SessionStore;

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

    #[test]
    fn nothing_is_made_without_a_yes_to_these_words_and_this_price() {
        let blocked = r#"{"error":{"code":"safety","message":"no"}}"#.to_owned();
        let answers = vec![(200, sound()), (400, blocked), (500, "{}".to_owned())];
        let (address, asked) = provider(answers);
        let folder = tempfile::tempdir().unwrap();
        let Bench {
            mut state,
            folder: project,
            ..
        } = Bench::new();
        let mut desk = Desk::new(Arc::new(|| {}));
        let secrets = SessionStore::default();
        secrets.set(Service::Gemini.id(), "secret-key").unwrap();
        let purse = Arc::new(Purse::load(folder.path()));
        purse.set_limit(project.path(), 2).unwrap();
        let maker = Maker {
            purse: Arc::clone(&purse),
            secrets: Arc::new(secrets),
            project: project.path().to_path_buf(),
            caller: desk.seat("Claude", Policy::new(Mode::Edit)),
            address,
        };
        let thread = std::thread::spawn(move || {
            let turn = TurnTag {
                name: "one".to_owned(),
                label: "x".to_owned(),
            };
            let say = |words: &str| {
                let wish = json!({ "kind": "voice_over", "prompt": words });
                maker.run(&turn, &wish, &Cancel::new(), &CancelToken::new())
            };
            [
                say("No."),
                say("Yes."),
                say("Blocked."),
                say("Broken."),
                say("Too much."),
            ]
        });
        let (limit, mut shown) = (Instant::now() + Duration::from_secs(30), Vec::new());
        while !thread.is_finished() {
            desk.wait(&mut state, Duration::from_millis(5));
            state.poll();
            for ask in desk.questions() {
                let Asked::Approval(approval) = ask.what else {
                    panic!("another question");
                };
                assert_eq!(approval.server.as_deref(), Some(PROVIDER));
                assert!(!approval.may_repeat);
                shown.push(approval.arguments);
                let decision = if shown.len() == 1 {
                    Decision::No
                } else {
                    Decision::Once
                };
                desk.answer(ask.id, Answer::Decision(decision), &mut state)
                    .unwrap();
            }
            assert!(Instant::now() < limit, "a call never ends");
        }
        let results = thread.join().unwrap();

        assert!(results[0].is_err());
        assert!(results[1].as_ref().unwrap().contains("marked as generated"));
        assert!(
            results[2]
                .as_ref()
                .unwrap_err()
                .contains("nothing was charged")
        );
        assert!(
            results[3]
                .as_ref()
                .unwrap_err()
                .contains("may have been charged")
        );
        assert!(
            results[4].as_ref().unwrap_err().contains("$0.02"),
            "{results:?}"
        );
        // The user saw the words and the price of all that was sent, and of nothing else.
        let asked = asked.lock().unwrap();
        let sent: Vec<_> = asked
            .iter()
            .map(|body| &body["input"][0]["content"][0]["text"])
            .collect();
        assert_eq!(sent, ["Yes.", "Blocked.", "Broken."]);
        assert_eq!(shown.len(), 4);
        assert!(
            shown
                .iter()
                .flatten()
                .filter(|(name, text)| name == "cost" && text.contains("$0.01"))
                .count()
                == 4
        );
        let told = purse.json(Some(project.path()), true);
        assert_eq!(
            (&told["cents"], told["notes"].as_array().unwrap().len()),
            (&json!(2), 1)
        );

        let made: Vec<_> = state
            .project()
            .assets
            .iter()
            .filter_map(|a| a.made.clone())
            .collect();
        assert_eq!(made.len(), 1);
        assert_eq!(
            (made[0].prompt.as_str(), made[0].by.as_str()),
            ("Yes.", PROVIDER)
        );
        assert!(state.undo().unwrap());
        assert!(state.redo().unwrap());
        assert!(
            state
                .project()
                .assets
                .iter()
                .any(|asset| asset.made.is_some()),
            "undo keeps the mark"
        );
    }

    #[test]
    fn a_request_the_app_did_not_live_to_see_counts_as_paid() {
        let folder = tempfile::tempdir().unwrap();
        let project = Path::new("/films/one");
        let purse = Purse::load(folder.path());
        assert!(!purse.is_on(), "off until the user switches it on");
        purse.switch(true).unwrap();
        purse.begin(project, "lyria-4", 11).unwrap();
        drop(purse);

        for _ in 0..2 {
            let purse = Purse::load(folder.path());
            let told = purse.json(Some(project), true);
            assert_eq!((&told["on"], &told["cents"]), (&json!(true), &json!(11)));
            assert_eq!(
                told["notes"].as_array().unwrap().len(),
                1,
                "told once: {told}"
            );
        }
        let purse = Purse::load(folder.path());
        purse.forget_notes().unwrap();
        assert_eq!(purse.json(Some(project), true)["notes"], json!([]));

        fs::write(folder.path().join(FILE), "{ half").unwrap();
        assert!(!Purse::load(folder.path()).is_on());
    }

    #[test]
    fn the_limit_counts_what_is_under_way_and_holds_for_one_project() {
        let folder = tempfile::tempdir().unwrap();
        let (one, two) = (Path::new("/films/one"), Path::new("/films/two"));
        let purse = Purse::load(folder.path());
        purse.set_limit(one, 20).unwrap();
        let first = purse.begin(one, "lyria-4", 11).unwrap();
        assert!(
            purse
                .begin(one, "lyria-4", 11)
                .unwrap_err()
                .contains("$0.20")
        );
        purse.begin(two, "lyria-4", 11).unwrap();
        // What was refused there cost nothing.
        purse.end(first, false, None).unwrap();
        let second = purse.begin(one, "lyria-4", 11).unwrap();
        purse.end(second, true, None).unwrap();
        assert!(purse.check(one, 10).is_err());
        assert!(purse.check(one, 9).is_ok());
    }
}
