#![cfg(feature = "project-tests")]
#![allow(clippy::unwrap_used, clippy::panic)]
//! The program ends in the middle of a turn, at every kind of moment, and goes on afterwards. It
//! really ends: this file starts itself once more and that one aborts.

#[path = "../../tools/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::Bench;
use reframe_agent::conversation::{Conversation, Outcome, Record};
use reframe_agent::engine::{Engine, Event, Message, Settings};
use reframe_agent::fake::{Fake, Step};
use reframe_agent::model::{Block, Cancel, Capabilities, Request};
use reframe_agent::project::ProjectTools;
use reframe_session::audio_engine::silent_factory;
use reframe_session::export_job::ExportState;
use reframe_session::state::EditorState;
use reframe_tools::desk::{Answer, Desk};
use reframe_tools::policy::{Decision, Mode, Policy};
use serde_json::{Value, json};

const CUT: &str = "REFRAME_TEST_CUT";
const PLACE: &str = "REFRAME_TEST_PLACE";

/// Ends the program at one moment, such as the third event.
#[derive(Clone)]
struct Moments {
    cut: String,
    seen: Arc<Mutex<BTreeMap<&'static str, u32>>>,
}

impl Moments {
    fn new(cut: &str) -> Moments {
        Moments {
            cut: cut.to_owned(),
            seen: Arc::default(),
        }
    }

    fn pass(&self, kind: &'static str) {
        let mut seen = self.seen.lock().unwrap();
        let count = seen.entry(kind).or_default();
        *count += 1;
        if format!("{kind} {count}") == self.cut {
            std::process::abort();
        }
    }
}

fn open(folder: &Path) -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    let summary = state.open_project(folder, false).unwrap();
    if summary.recoverable_ops > 0 {
        state.recover_project().unwrap();
    }
    state
}

/// One turn. Whatever the agent asks is allowed.
fn turn(
    state: &mut EditorState,
    mut conversation: Conversation,
    fake: Fake,
    words: &str,
    moments: &Moments,
) -> (Outcome, Conversation) {
    let mut desk = Desk::new(Arc::new(|| {}));
    let tools = ProjectTools::new(desk.seat("Reframe", Policy::new(Mode::Edit)), |_| true);
    let (theirs, message) = (moments.clone(), Message::new(words));
    let agent = std::thread::spawn(move || {
        let outcome = Engine {
            provider: &fake,
            tools: &tools,
            settings: &Settings::new("fake", Capabilities::default()),
            mailbox: &(),
            cancel: &Cancel::new(),
            on_event: &mut |_: Event| theirs.pass("event"),
        }
        .run(&mut conversation, message);
        (outcome, conversation)
    });
    let limit = Instant::now() + Duration::from_secs(60);
    let (mut revision, mut exporting) = (state.revision(), false);
    while !agent.is_finished() {
        desk.wait(state, Duration::from_millis(2));
        state.poll();
        for question in desk.questions() {
            let _ = desk.answer(question.id, Answer::Decision(Decision::Once), state);
        }
        if state.revision() != revision {
            revision = state.revision();
            moments.pass("edit");
        }
        if !exporting && state.export_status().state == ExportState::Running {
            exporting = true;
            moments.pass("export");
        }
        assert!(Instant::now() < limit, "the turn never ends");
    }
    agent.join().unwrap()
}

/// The last tool result a request holds.
fn data(request: &Request) -> Value {
    let results = request.turns.iter().flat_map(|turn| &turn.blocks);
    let text = results.rev().find_map(|block| match block {
        Block::ToolResult(result) => result.content.iter().find_map(|block| match block {
            Block::Text(text) => Some(text.as_str()),
            _ => None,
        }),
        _ => None,
    });
    let text = text.unwrap();
    let inside = text.strip_prefix("<from_the_project>\n").unwrap_or(text);
    let inside = inside.strip_suffix("\n</from_the_project>");
    serde_json::from_str(inside.unwrap_or(text)).unwrap()
}

fn mark(label: &str, revision: &Value) -> (String, Value) {
    let edits = json!([{ "do": "add_marker", "at": "0.2", "label": label }]);
    let batch = json!({ "label": label, "base_revision": revision, "edits": edits });
    ("apply_edits".to_owned(), batch)
}

fn export() -> (String, Value) {
    ("export".to_owned(), json!({ "name": "Cut" }))
}

/// Two marks and an export, with a plan, thoughts of several calls in one message, and a look.
fn whole() -> Fake {
    let plan = json!({ "steps": [{ "text": "Mark", "state": "doing" }] });
    Fake::new([
        Step::call("get_project", json!({})),
        Step::decide(move |request| {
            let first = mark("one", &data(request)["revision"]);
            Step::Call("I mark it.".into(), vec![("plan".into(), plan), first])
        }),
        Step::decide(|request| {
            let second = mark("two", &data(request)["revision"]);
            Step::Call(String::new(), vec![second, export()])
        }),
        Step::call("look", json!({ "count": 1 })),
        Step::Say("There are two marks.".into()),
    ])
}

/// A model that was told to look and does: only what is missing is done.
fn rest() -> Fake {
    Fake::new([
        Step::call("get_project", json!({})),
        Step::decide(|request| {
            let project = data(request);
            let marks = project["markers"].as_array().cloned().unwrap_or_default();
            let there = |label: &str| marks.iter().any(|mark| mark["label"] == label);
            let mut edits = Vec::new();
            for label in ["one", "two"].into_iter().filter(|label| !there(label)) {
                edits.push(json!({ "do": "add_marker", "at": "0.2", "label": label }));
            }
            let mut calls = Vec::new();
            if !edits.is_empty() {
                let batch = json!({ "label": "The rest", "edits": edits,
                    "base_revision": project["revision"] });
                calls.push(("apply_edits".to_owned(), batch));
            }
            if project["exports"].is_null() {
                calls.push(export());
            }
            if calls.is_empty() {
                Step::Say("It is all there.".into())
            } else {
                Step::Call(String::new(), calls)
            }
        }),
        Step::Say("Now it is all there.".into()),
    ])
}

/// Not a test of its own: the program that is ended.
#[test]
fn the_program_that_is_ended() {
    let (Ok(cut), Ok(place)) = (std::env::var(CUT), std::env::var(PLACE)) else {
        return;
    };
    let folder = PathBuf::from(place);
    let mut state = open(&folder);
    let conversation = Conversation::create(&folder.join("conversations")).unwrap();
    let (outcome, _) = turn(&mut state, conversation, whole(), "Go", &Moments::new(&cut));
    assert_eq!(outcome, Outcome::Finished);
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn labels(state: &EditorState) -> Vec<String> {
    let markers = state.project().markers.iter();
    let mut labels: Vec<String> = markers.map(|marker| marker.label.clone()).collect();
    labels.sort();
    labels
}

fn exports(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder.join("exports"))
        .into_iter()
        .flatten();
    let names = entries.flatten().map(|entry| entry.file_name());
    names.map(|name| name.into_string().unwrap()).collect()
}

/// The successful calls the conversation knows of.
fn known(conversation: &Conversation) -> Vec<&str> {
    let messages = conversation
        .records()
        .iter()
        .filter_map(|record| match record {
            Record::Message { message, .. } => Some(&message.blocks),
            _ => None,
        });
    let results = messages.flatten().filter_map(|block| match block {
        Block::ToolResult(result) if !result.is_error => Some(result.name.as_str()),
        _ => None,
    });
    results.collect()
}

/// Ends the program at `cut` and goes on. `false`: that moment never came.
fn survives(project: &Path, cut: &str) -> bool {
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().join("project");
    copy(project, &folder);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_program_that_is_ended"])
        .env(CUT, cut)
        .env(PLACE, &folder)
        .output()
        .unwrap();
    if output.status.success() {
        return false;
    }
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(!said.contains("panicked"), "{cut}: {said}");

    let mut state = open(&folder);
    let before = labels(&state);
    assert!(
        ["", "one", "one two"].contains(&before.join(" ").as_str()),
        "{cut}: {before:?}"
    );
    let conversations = folder.join("conversations");
    let listed = Conversation::list(&conversations);
    assert_eq!(listed.len(), 1, "{cut}");
    let conversation = Conversation::open(&conversations, &listed[0].id).unwrap();
    // What the model was told is there. The other way round it is told to look.
    let told = known(&conversation);
    let count = |name: &str| told.iter().filter(|told| **told == name).count();
    assert!(
        count("apply_edits") <= before.len(),
        "{cut}: {told:?} but {before:?}"
    );
    assert!(count("export") <= exports(&folder).len(), "{cut}: {told:?}");

    let moments = Moments::new("");
    let (outcome, conversation) = turn(&mut state, conversation, rest(), "Continue", &moments);
    assert_eq!(outcome, Outcome::Finished, "{cut}");
    assert_eq!(labels(&state), ["one", "two"], "{cut}");
    let made: Vec<String> = exports(&folder);
    let films: Vec<&String> = made.iter().filter(|name| name.ends_with(".mp4")).collect();
    assert_eq!(films, ["Cut.mp4"], "{cut}: {made:?}");
    reframe_media::probe(folder.join("exports/Cut.mp4")).unwrap_or_else(|e| panic!("{cut}: {e}"));
    assert!(conversation.interrupted().is_none(), "{cut}");
    drop(state);
    assert_eq!(labels(&open(&folder)), ["one", "two"], "{cut}");
    true
}

#[test]
fn a_turn_goes_on_wherever_the_program_ended() {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "to": "0.5" }]));
    bench.state.save_project().unwrap();
    drop(bench.state);
    let project = bench.folder.path().join("project");
    let mut survived = Vec::new();
    for kind in ["event", "edit", "export"] {
        let cuts = (1..200).map(|count| format!("{kind} {count}"));
        let ended = cuts.take_while(|cut| survives(&project, cut)).count();
        survived.push((kind, ended));
    }
    // All of them happened: every event of the turn, both edits, and the export.
    assert!(survived[0].1 > 15, "{survived:?}");
    assert_eq!(survived[1..], [("edit", 2), ("export", 1)]);
}
