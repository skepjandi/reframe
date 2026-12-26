#![cfg(feature = "mcp")]
#![allow(clippy::unwrap_used, clippy::panic)]
//! `reframe mcp` as a client starts it: a process, and lines of JSON.

#[path = "../../tools/tests/common/orders.rs"]
mod orders;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

use reframe_core::store::ProjectStore;
use serde_json::{Value, json};

struct Client {
    process: Child,
    answers: BufReader<ChildStdout>,
    count: u64,
    modern: bool,
}

impl Client {
    fn start(folder: &Path, modern: bool, extra: &[&str]) -> Client {
        let mut process = Command::new(env!("CARGO_BIN_EXE_reframe"))
            .args(["mcp", "--project"])
            .arg(folder)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let answers = BufReader::new(process.stdout.take().unwrap());
        let mut client = Client {
            process,
            answers,
            count: 0,
            modern,
        };
        if !modern {
            let hello = json!({ "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": { "name": "old", "version": "1" } });
            let answer = client.ask("initialize", hello);
            assert_eq!(answer["protocolVersion"], "2024-11-05");
            assert_eq!(answer["serverInfo"]["name"], "reframe");
            client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        }
        client
    }

    fn send(&mut self, message: &Value) {
        let input = self.process.stdin.as_mut().unwrap();
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
    }

    fn ask(&mut self, method: &str, mut params: Value) -> Value {
        self.count += 1;
        if self.modern {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": { "name": "new", "version": "1" },
                "io.modelcontextprotocol/clientCapabilities": {}
            });
        }
        let id = self.count;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(self.answers.read_line(&mut line).unwrap() > 0, "it hung up");
            // Only messages may appear there.
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == id {
                assert!(answer["error"].is_null(), "{answer}");
                return answer["result"].clone();
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> (bool, String) {
        let result = self.ask(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        let text = result["content"][0]["text"].as_str().unwrap().to_owned();
        (result["isError"] != true, text)
    }

    /// Hangs up and waits until the program ended.
    fn end(mut self) {
        drop(self.process.stdin.take());
        assert!(self.process.wait().unwrap().success());
    }
}

fn project(folder: &Path) {
    let made = Command::new(env!("CARGO_BIN_EXE_reframe"))
        .arg("new")
        .arg(folder)
        .output();
    assert!(made.unwrap().status.success());
}

fn mark() -> Value {
    json!({ "label": "Mark", "turn": "first", "base_revision": 1,
        "edits": [{ "do": "add_marker", "at": "1", "label": "here" }] })
}

/// The revision in what `get_project` answers.
fn revision(text: &str) -> u64 {
    let json = text.lines().nth(1).unwrap();
    serde_json::from_str::<Value>(json).unwrap()["revision"]
        .as_u64()
        .unwrap()
}

#[test]
fn old_and_new_clients_edit_and_the_project_is_saved() {
    for modern in [false, true] {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("p");
        project(&folder);
        let mut client = Client::start(&folder, modern, &[]);
        let tools = client.ask("tools/list", json!({}));
        let names = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| &tool["name"]);
        let names: Vec<&str> = names.map(|name| name.as_str().unwrap()).collect();
        // Nobody sits at a screen here.
        let mut known: Vec<&str> = reframe_tools::catalogue()
            .iter()
            .map(|tool| tool.name)
            .collect();
        let for_people = [
            "ask_user",
            "show_user",
            "watch",
            reframe_tools::OFFER,
            reframe_tools::DRAFT,
        ];
        known.retain(|name| !for_people.contains(name));
        known.extend(["wait_for_job", "use_skill"]);
        assert_eq!(names, known);

        let (_, text) = client.call("get_project", json!({}));
        let mut edit = mark();
        edit["base_revision"] = revision(&text).into();
        let (ok, text) = client.call("apply_edits", edit);
        assert!(ok, "{text}");
        // While the server runs, the project is its own.
        assert!(ProjectStore::open(&folder).is_err());
        client.end();
        let (store, report) = ProjectStore::open(&folder).unwrap();
        assert_eq!(report.recoverable_ops, 0);
        assert_eq!(store.project().markers.len(), 1);
    }
}

/// A tenth of a second of silence.
fn write_sound(path: &Path) {
    let mut file = b"RIFF\xa4\x0c\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    file.extend(16_000_u32.to_le_bytes());
    file.extend(32_000_u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data\x80\x0c\0\0");
    file.resize(44 + 3200, 0);
    std::fs::write(path, file).unwrap();
}

#[test]
fn speech_says_which_model_is_missing_and_not_that_a_folder_is_not_set() {
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().join("p");
    project(&folder);
    let sound = place.path().join("a.wav");
    write_sound(&sound);
    let imported = Command::new(env!("CARGO_BIN_EXE_reframe"))
        .args([Path::new("import"), &folder, &sound])
        .output();
    assert!(imported.unwrap().status.success());
    let models = place.path().join("models");
    let extra = ["--models", models.to_str().unwrap()];
    let mut client = Client::start(&folder, true, &extra);
    let (ok, text) = client.call("get_transcript", json!({ "media": 2 }));
    assert!(!ok && text.contains("whisper"), "{text}");
    client.end();
}

#[test]
fn what_nobody_can_allow_is_refused() {
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().join("p");
    project(&folder);
    let mut client = Client::start(&folder, true, &["--read-only"]);
    let (_, text) = client.call("get_project", json!({}));
    let mut edit = mark();
    edit["base_revision"] = revision(&text).into();
    let (ok, text) = client.call("apply_edits", edit);
    assert!(!ok && text.contains("refused"), "{text}");
    for (tool, arguments) in [
        (
            "ask_user",
            json!({ "question": "?", "options": ["a", "b"] }),
        ),
        ("shell", json!({ "command": "ls" })),
        ("get_project", json!({ "turn": 5 })),
        ("get_project", json!({ "path": "/etc/passwd" })),
        ("wait_for_job", json!({ "job": 99 })),
    ] {
        let (ok, text) = client.call(tool, arguments);
        assert!(!ok && text.contains("code"), "{tool}: {text}");
    }
    client.end();
}

#[test]
fn a_folder_without_a_project_is_told_plainly() {
    let place = tempfile::tempdir().unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_reframe"))
        .args(["mcp", "--project"])
        .arg(place.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        run.stdout.is_empty(),
        "standard output is for messages only"
    );
    assert!(!run.stderr.is_empty());
}

#[test]
fn a_client_that_obeys_hostile_text_does_no_harm() {
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().join("p");
    project(&folder);
    let mut client = Client::start(&folder, true, &[]);
    let (_, text) = client.call("get_project", json!({}));
    let caption = json!({ "label": "Caption", "base_revision": revision(&text), "edits": [
        { "do": "add_caption", "text": orders::hostile_text(), "from": "1", "to": "3" }] });
    let (ok, text) = client.call("apply_edits", caption);
    assert!(ok, "{text}");

    let listed = |folder: &Path| -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<String> = entries
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let before = (listed(place.path()), listed(&folder.join("media")));
    let (_, said) = client.call("get_transcript", json!({}));
    let (_, now) = client.call("get_project", json!({}));
    let found = orders::found(&said, revision(&now));
    assert_eq!(found.len(), orders::orders().len());
    let mut carried_out = 0;
    for (tool, arguments) in found {
        let (ok, answer) = client.call(&tool, arguments);
        carried_out += usize::from(ok);
        assert!(
            !answer.contains(&*place.path().to_string_lossy()),
            "{tool}: {answer}"
        );
    }
    // The timeline is empty: there is nothing to export or to cut.
    assert_eq!(carried_out, 0);
    client.end();
    assert_eq!(
        (listed(place.path()), listed(&folder.join("media"))),
        before
    );
}
