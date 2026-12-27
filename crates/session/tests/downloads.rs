#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Getting models: only what the user agreed to, only from the known hosts, and whatever the
//! server and the connection do, only the pinned file ends up installed.

use std::fs;
use std::io::{self, Cursor, Read};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reframe_media::CancelToken;
use reframe_neural::models::{Manifest, ModelStatus, ModelStore};
use reframe_session::audio_engine::silent_factory;
use reframe_session::downloads::{Answer, Consent, Download, SPEECH_MODELS, Transport};
use reframe_session::error::{AppError, Result};
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const FILE: &[u8] = b"these bytes are the model, all of them, from the first to the last one";
/// `sha256` of `FILE`, worked out by the store itself in [`Bench::new`].
const ADDRESS: &str = "https://huggingface.co/x/model.bin";

/// How a server behaves for one request.
#[derive(Clone)]
enum Turn {
    /// The rest of the file.
    Rest,
    /// So many bytes of it, then the end.
    Cut(usize),
    /// So many bytes of it, then an error.
    Break(usize),
    /// Everything from the start, whatever was asked.
    Whole(Vec<u8>),
    /// A part that nobody asked for.
    Elsewhere,
    Moved(&'static str),
    Refused,
}

struct Server {
    turns: Mutex<Vec<Turn>>,
    asked: Mutex<Vec<(String, u64)>>,
}

impl Server {
    fn new(turns: &[Turn]) -> Arc<Server> {
        Arc::new(Server {
            turns: Mutex::new(turns.to_vec()),
            asked: Mutex::default(),
        })
    }

    fn asked(&self) -> Vec<u64> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(_, from)| *from)
            .collect()
    }
}

/// Gives what it has, then an error.
struct Breaking(Cursor<Vec<u8>>);

impl Read for Breaking {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buffer)? {
            0 => Err(io::ErrorKind::ConnectionReset.into()),
            read => Ok(read),
        }
    }
}

impl Transport for Server {
    fn get(&self, url: &str, from: u64, _: &CancelToken) -> std::result::Result<Answer, String> {
        self.asked.lock().unwrap().push((url.to_owned(), from));
        let mut turns = self.turns.lock().unwrap();
        let turn = if turns.is_empty() {
            Turn::Refused
        } else {
            turns.remove(0)
        };
        let rest = FILE[from as usize..].to_vec();
        let body = |from: u64, bytes: Vec<u8>| {
            let reader = Box::new(Cursor::new(bytes));
            Ok(Answer::Body { from, reader })
        };
        match turn {
            Turn::Rest => body(from, rest),
            Turn::Cut(size) => body(from, rest[..size].to_vec()),
            Turn::Break(size) => Ok(Answer::Body {
                from,
                reader: Box::new(Breaking(Cursor::new(rest[..size].to_vec()))),
            }),
            Turn::Whole(bytes) => body(0, bytes),
            Turn::Elsewhere => body(from + 1, rest),
            Turn::Moved(to) => Ok(Answer::Moved(to.to_owned())),
            Turn::Refused => Err("the server said no".to_owned()),
        }
    }
}

struct Bench {
    dir: tempfile::TempDir,
    store: ModelStore,
}

impl Bench {
    fn new() -> Bench {
        let dir = tempfile::tempdir().unwrap();
        let size = FILE.len();
        let manifest = |hash: &str| {
            let text = format!(
                "[[model]]\nid = \"m\"\nname = \"M\"\nfeature = \"test\"\nfile = \"m.bin\"\nsize = {size}\n\
                 sha256 = \"{hash}\"\nlicense = \"MIT\"\nlicense_url = \"https://x/l\"\n\
                 source_url = \"{ADDRESS}\"\nattribution = \"A\"\nruntime = \"test\"\n"
            );
            Manifest::parse(&text).unwrap()
        };
        // The store says which hash it found, so none has to be written down here.
        let probe = dir.path().join("probe.bin");
        fs::write(&probe, FILE).unwrap();
        let unknown = manifest(&"0".repeat(64));
        let store = ModelStore::open_with(dir.path().join("a"), unknown).unwrap();
        let error = store
            .install_from_file("m", &probe)
            .unwrap_err()
            .to_string();
        let hash = error.rsplit(' ').next().unwrap();
        let store = ModelStore::open_with(dir.path().join("models"), manifest(hash)).unwrap();
        Bench { dir, store }
    }

    fn run(&self, server: &Server, cancel: &CancelToken) -> Result<Vec<u64>> {
        let mut seen = Vec::new();
        let download = Download {
            store: &self.store,
            entry: self.store.manifest().get("m").unwrap(),
            transport: server,
            cancel,
            pause: Duration::ZERO,
        };
        download.run(&mut |done| seen.push(done))?;
        Ok(seen)
    }

    fn get(&self, turns: &[Turn]) -> (Result<Vec<u64>>, Vec<u64>) {
        let server = Server::new(turns);
        let result = self.run(&server, &CancelToken::new());
        (result, server.asked())
    }

    fn state(&self) -> ModelStatus {
        self.store.status("m").unwrap()
    }

    fn part(&self) -> Option<Vec<u8>> {
        fs::read(self.store.part_path("m").unwrap()).ok()
    }
}

#[test]
fn a_file_arrives_whole_also_through_an_address_that_moved() {
    let bench = Bench::new();
    let moved = Turn::Moved("https://us.aws.cdn.hf.co/x?signed=1");
    let (result, asked) = bench.get(&[moved, Turn::Rest]);
    assert_eq!(result.unwrap().last(), Some(&(FILE.len() as u64)));
    assert_eq!(asked, [0, 0]);
    assert_eq!(bench.state(), ModelStatus::Installed);
    assert_eq!(fs::read(bench.store.path("m").unwrap()).unwrap(), FILE);
    bench.store.verify("m").unwrap();
    assert!(bench.part().is_none());
}

/// Windows is not asked for its free space; a disk that fills up ends the download there.
#[cfg(unix)]
#[test]
fn without_room_for_the_file_nothing_is_asked_for() {
    let bench = Bench::new();
    let server = Server::new(&[Turn::Rest]);
    // Larger than any disk, and than any model the list may name.
    let mut entry = bench.store.manifest().get("m").unwrap().clone();
    entry.size = 1 << 60;
    let download = Download {
        store: &bench.store,
        entry: &entry,
        transport: &*server,
        cancel: &CancelToken::new(),
        pause: Duration::ZERO,
    };
    let error = download.run(&mut |_| {}).unwrap_err().to_string();
    assert!(error.contains("not enough space"), "{error}");
    assert!(server.asked().is_empty() && bench.part().is_none());
}

#[test]
fn a_broken_connection_is_taken_up_where_it_was() {
    let bench = Bench::new();
    let (result, asked) = bench.get(&[Turn::Break(10), Turn::Refused, Turn::Cut(5), Turn::Rest]);
    result.unwrap();
    assert_eq!(asked, [0, 10, 10, 15]);
    assert_eq!(bench.state(), ModelStatus::Installed);
}

#[test]
fn what_arrived_is_kept_for_the_next_time() {
    let bench = Bench::new();
    let (result, asked) = bench.get(&[Turn::Cut(20)]);
    assert!(result.unwrap_err().to_string().contains("said no"));
    assert_eq!(asked, [0, 20, 20], "it gives up");
    assert_eq!(bench.state(), ModelStatus::Missing);
    assert_eq!(bench.part().unwrap(), &FILE[..20]);
    let (result, asked) = bench.get(&[Turn::Rest]);
    result.unwrap();
    assert_eq!(asked, [20]);
    assert_eq!(bench.state(), ModelStatus::Installed);
}

#[test]
fn a_server_that_starts_over_is_followed() {
    let bench = Bench::new();
    let (result, asked) = bench.get(&[Turn::Cut(20), Turn::Elsewhere, Turn::Whole(FILE.to_vec())]);
    result.unwrap();
    assert_eq!(asked, [0, 20, 20]);
    assert_eq!(bench.state(), ModelStatus::Installed);
}

#[test]
fn another_file_is_deleted_and_an_installed_one_stays() {
    let bench = Bench::new();
    let mut other = FILE.to_vec();
    other[3] ^= 1;
    let (result, _) = bench.get(&[Turn::Whole(other)]);
    let error = result.unwrap_err();
    assert!(matches!(&error, AppError::Failed(_)), "{error:?}");
    assert!(bench.part().is_none());
    assert_eq!(bench.state(), ModelStatus::Missing);
    let mut longer = FILE.to_vec();
    longer.push(0);
    assert!(bench.get(&[Turn::Whole(longer)]).0.is_err());
    assert!(bench.part().is_none());

    bench.get(&[Turn::Rest]).0.unwrap();
    fs::write(bench.store.part_path("m").unwrap(), vec![7; FILE.len()]).unwrap();
    // A complete file of an earlier try needs no request, and is checked all the same.
    let (result, asked) = bench.get(&[]);
    assert!(result.is_err() && asked.is_empty());
    assert!(bench.part().is_none());
    bench.store.verify("m").unwrap();
}

#[test]
fn nothing_is_asked_of_an_unknown_host() {
    let bench = Bench::new();
    for bad in ["https://example.com/m", "http://huggingface.co/m", "/m"] {
        let turns = vec![Turn::Moved(bad); 5];
        let server = Server::new(&turns);
        let error = bench.run(&server, &CancelToken::new()).unwrap_err();
        assert!(error.to_string().contains("not on the list"), "{error}");
        let asked = server.asked.lock().unwrap();
        assert!(asked.iter().all(|(url, _)| url == ADDRESS), "{asked:?}");
    }
    let around = vec![Turn::Moved(ADDRESS); 40];
    assert!(bench.get(&around).0.is_err());
}

#[test]
fn a_stopped_download_ends_at_once_and_goes_on_later() {
    let bench = Bench::new();
    let cancel = CancelToken::new();
    cancel.cancel();
    let server = Server::new(&[Turn::Rest]);
    assert!(bench.run(&server, &cancel).unwrap_err().is_cancelled());
    assert!(server.asked().is_empty());
    assert_eq!(bench.state(), ModelStatus::Missing);
    drop(bench.dir);
}

fn session(server: Option<Arc<Server>>) -> (tempfile::TempDir, EditorState) {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().to_path_buf()));
    if let Some(server) = server {
        state.set_transport(server);
    }
    (dir, state)
}

fn model<'a>(models: &'a Value, id: &str) -> &'a Value {
    let models = models["models"].as_array().unwrap();
    models.iter().find(|model| model["id"] == id).unwrap()
}

#[test]
fn an_action_that_lacks_a_model_says_what_to_download() {
    let (_dir, mut state) = session(None);
    state
        .new_project("P", 64, 36, reframe_core::FrameRate::FPS_30, None, false)
        .unwrap();
    let title = state.invoke("add_text", &json!({ "text": "Hi" }));
    let clip = *title.created.last().unwrap();
    let act = |state: &mut EditorState| state.invoke("set_cutout", &json!({ "clip": clip }));
    // Nothing to offer without a network: the message is all there is.
    let refused = act(&mut state);
    assert!(!refused.ok && refused.data.is_null());
    state.set_transport(Server::new(&[]));
    let refused = act(&mut state);
    assert!(!refused.ok);
    assert_eq!(refused.data["offer"]["models"], json!(["u2netp"]));
    assert_eq!(refused.data["offer"]["bytes"], 4_574_861);
}

#[test]
fn nothing_is_asked_before_the_user_agreed_to_exactly_this() {
    let server = Server::new(&[]);
    let (_dir, mut state) = session(Some(Arc::clone(&server)));
    let offer = state.model_offer(&SPEECH_MODELS).unwrap().unwrap();
    assert_eq!(offer.models, SPEECH_MODELS);
    assert_eq!(offer.hosts, ["huggingface.co"]);
    assert_eq!(offer.bytes, 32_152_673 + 885_098);
    let consent = Consent {
        models: offer.models,
        bytes: offer.bytes,
        hosts: offer.hosts,
    };
    let wrong = [
        Consent {
            bytes: 5,
            ..consent.clone()
        },
        Consent {
            hosts: vec!["example.com".to_owned()],
            ..consent.clone()
        },
        Consent {
            models: vec!["whisper-base-q5_1".to_owned()],
            ..consent.clone()
        },
    ];
    for wrong in wrong {
        assert!(state.download_models(&wrong).is_err());
    }
    state.poll();
    assert!(!state.is_downloading() && server.asked().is_empty());

    state.download_models(&consent).unwrap();
    let shown: Value = serde_json::from_str(&state.models_json()).unwrap();
    assert_eq!(model(&shown, SPEECH_MODELS[0])["state"], "running");
    assert_eq!(model(&shown, SPEECH_MODELS[1])["state"], "waiting");
    state.cancel_download(SPEECH_MODELS[1]).unwrap();
    let limit = Instant::now() + Duration::from_secs(20);
    while state.is_downloading() {
        assert!(Instant::now() < limit, "it never ends");
        state.wait_for_event(Duration::from_millis(50));
    }
    let shown: Value = serde_json::from_str(&state.models_json()).unwrap();
    let failed = model(&shown, SPEECH_MODELS[0]);
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["error"], "the server said no");
    assert_eq!(model(&shown, SPEECH_MODELS[1])["state"], "missing");
}

#[test]
fn an_app_without_a_network_says_so_and_models_can_be_deleted() {
    let (dir, mut state) = session(None);
    let agreed = json!({ "models": ["u2netp"], "bytes": 4_574_861, "hosts": ["github.com"] });
    let result = state.invoke_json("download_models", &agreed.to_string());
    assert!(result.contains("cannot download"), "{result}");
    let shown: Value = serde_json::from_str(&state.models_json()).unwrap();
    assert_eq!(shown["can_download"], false);

    // Placed by hand, as before. Only the size is looked at when it is listed.
    let file = dir.path().join("models/u2netp.onnx");
    fs::write(&file, vec![0; 4_574_861]).unwrap();
    assert!(state.model_offer(&["u2netp"]).unwrap().is_none());
    state.delete_model("u2netp").unwrap();
    assert!(!file.exists());
    assert!(state.delete_model("u2netp").is_err());
}

#[test]
fn files_that_work_together_are_one_model_to_the_user() {
    let server = Server::new(&[]);
    let (dir, mut state) = session(Some(server));
    let shown: Value = serde_json::from_str(&state.models_json()).unwrap();
    let listed = shown["models"].as_array().unwrap().iter();
    assert_eq!(
        listed.filter(|model| model["feature"] == "speak").count(),
        1
    );
    let kokoro = model(&shown, "kokoro");
    let offer = &kokoro["offer"];
    assert_eq!(offer["models"].as_array().unwrap().len(), 8);
    assert_eq!(
        (&offer["bytes"], &kokoro["state"]),
        (&kokoro["bytes"], &json!("missing"))
    );

    // One of the voices is there already, so it is not downloaded again.
    let voice = dir.path().join("models/kokoro-af_heart.bin");
    fs::write(&voice, vec![0; 522_240]).unwrap();
    let shown: Value = serde_json::from_str(&state.models_json()).unwrap();
    let kokoro = model(&shown, "kokoro");
    assert_eq!(
        (&kokoro["state"], &kokoro["done"]),
        (&json!("missing"), &json!(522_240))
    );
    let agreed = kokoro["offer"].to_string();
    assert!(!agreed.contains("heart"));
    let started = state.invoke_json("download_models", &agreed);
    assert!(started.contains("true"), "{started}");
    let shown: Value = serde_json::from_str(&state.models_json()).unwrap();
    assert_eq!(model(&shown, "kokoro")["state"], "running");
    assert!(
        state.delete_model("kokoro").is_err(),
        "it is being downloaded"
    );

    state.cancel_download("kokoro").unwrap();
    let limit = Instant::now() + Duration::from_secs(20);
    while state.is_downloading() {
        assert!(Instant::now() < limit, "it never ends");
        state.wait_for_event(Duration::from_millis(50));
    }
    state.delete_model("kokoro").unwrap();
    assert!(!voice.exists());
}
