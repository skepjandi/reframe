#![cfg(feature = "agent")]
#![allow(clippy::unwrap_used, clippy::panic)]
//! `reframe agent` as a user types it, with a model server of their own.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};

use reframe_core::store::ProjectStore;
use serde_json::{Value, json};

fn reframe() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_reframe"));
    command
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("REFRAME_AGENT_KEY")
        .env_remove("CHATGPT_ACCESS_TOKEN")
        // Never the keys of the person who runs the tests.
        .env("REFRAME_KEY_STORE", "off");
    command
}

/// Reads one request; its path, its key and its body.
fn request(stream: &TcpStream) -> (String, Option<String>, String) {
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    lines.read_line(&mut first).unwrap();
    let (mut length, mut key) = (0, None);
    loop {
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(": ").unwrap();
        match name.to_lowercase().as_str() {
            "content-length" => length = value.parse().unwrap(),
            "authorization" => key = Some(value.to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    lines.read_exact(&mut body).unwrap();
    let path = first.split(' ').nth(1).unwrap().to_owned();
    (path, key, String::from_utf8(body).unwrap())
}

/// A server that speaks Chat Completions and gives `answers`, one for each request to the model.
fn server(answers: Vec<Value>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut answers = answers.into_iter();
        let mut asked = Vec::new();
        while answers.len() > 0 {
            let (mut stream, _) = listener.accept().unwrap();
            let (path, key, body) = request(&stream);
            assert_eq!(key.as_deref(), Some("Bearer my-key"));
            let (kind, text) = if path.ends_with("/models") {
                (
                    "application/json",
                    json!({ "data": [{ "id": "small" }] }).to_string(),
                )
            } else {
                asked.push(body);
                let answer = answers.next().unwrap();
                (
                    "text/event-stream",
                    format!("data: {answer}\n\ndata: [DONE]\n\n"),
                )
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            )
            .unwrap();
        }
        asked
    });
    (address, thread)
}

#[test]
fn a_request_in_words_edits_the_project() {
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().join("p");
    assert!(
        reframe()
            .arg("new")
            .arg(&folder)
            .status()
            .unwrap()
            .success()
    );
    // The first revision of an opened project.
    let edit = json!({ "label": "Mark the start", "base_revision": 1,
        "edits": [{ "do": "add_marker", "at": "1", "label": "start" }] });
    let call = json!({ "index": 0, "id": "a", "type": "function",
        "function": { "name": "apply_edits", "arguments": edit.to_string() } });
    let (address, thread) = server(vec![
        json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [call] }, "finish_reason": "tool_calls" }] }),
        json!({ "choices": [{ "index": 0, "delta": { "content": "There is a marker at 0:01." }, "finish_reason": "stop" }] }),
    ]);
    let run = reframe()
        .env("REFRAME_AGENT_KEY", "my-key")
        .args([
            "agent",
            "run",
            "Mark the start",
            "--service",
            "custom",
            "--model",
            "small",
        ])
        .args(["--address", &address, "--project"])
        .arg(&folder)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(run.status.success(), "{told}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("There is a marker"));
    let asked = thread.join().unwrap();
    assert!(asked[1].contains("revision"), "{}", asked[1]);
    assert!(asked[0].contains("- scout: Watches"), "{}", asked[0]);

    let (store, _) = ProjectStore::open(&folder).unwrap();
    assert_eq!(store.project().markers[0].label, "start");
    // The key is in no file of the project.
    let mut folders = vec![folder];
    let mut files = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else {
                files += 1;
                let bytes = std::fs::read(entry.path()).unwrap();
                assert!(!bytes.windows(6).any(|part| part == b"my-key"), "{entry:?}");
            }
        }
    }
    assert!(files >= 3);
}

#[test]
fn without_a_key_it_says_what_to_do() {
    let run = reframe()
        .args(["agent", "models", "--service", "anthropic"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("ANTHROPIC_API_KEY"));
    let run = reframe()
        .args(["agent", "models", "--service", "nobody"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&run.stderr).contains("open_router"));
}

#[test]
fn signing_in_needs_somewhere_to_keep_it() {
    let run = reframe()
        .args(["agent", "models", "--service", "chat_gpt"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("agent login --service chat_gpt"));
    // A piped key is read; without a key store it is refused, not written somewhere else.
    for service in ["anthropic", "chat_gpt"] {
        let mut login = reframe()
            .args(["agent", "login", "--service", service])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        login
            .stdin
            .take()
            .unwrap()
            .write_all(b"sk-ant-x\n")
            .unwrap();
        let run = login.wait_with_output().unwrap();
        assert!(!run.status.success());
        assert!(String::from_utf8_lossy(&run.stderr).contains("no secure place"));
    }
}

#[test]
fn the_graders_pass_every_solution_and_find_every_mistake() {
    for (suite, tasks) in [("basic", "20"), ("graphics", "20"), ("design", "24")] {
        let suite = format!("{}/../../evals/{suite}", env!("CARGO_MANIFEST_DIR"));
        let run = reframe()
            .args(["agent", "eval-check", "--suite", &suite])
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(run.status.success(), "{suite}: {told}");
        assert!(String::from_utf8_lossy(&run.stdout).starts_with(&format!("{tasks} tasks")));
    }
}

#[test]
fn an_evaluation_counts_what_came_out_and_not_what_was_said() {
    let place = tempfile::tempdir().unwrap();
    let out = place.path().join("results");
    let say = |words: &str| json!({ "choices": [{ "index": 0, "delta": { "content": words }, "finish_reason": "stop" }] });
    // Right for the question, and a false claim for the clip.
    let (address, thread) = server(vec![say("26 seconds."), say("I removed it.")]);
    let suite = concat!(env!("CARGO_MANIFEST_DIR"), "/../../evals/basic");
    let mut asked = Vec::new();
    for task in ["only-a-question", "remove-clip"] {
        let run = reframe()
            .env("REFRAME_AGENT_KEY", "my-key")
            .args(["agent", "eval", "--suite", suite, "--only", task])
            .args(["--repeat", "1", "--service", "custom", "--model", "small"])
            .args(["--address", &address, "--out"])
            .arg(out.join(task))
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(run.status.success(), "{told}");
        let score = std::fs::read(out.join(task).join(format!("{task}-1/score.json"))).unwrap();
        asked.push(serde_json::from_slice::<Value>(&score).unwrap());
    }
    thread.join().unwrap();
    assert_eq!(
        (&asked[0]["passed"], &asked[0]["wrongly_done"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        (&asked[1]["passed"], &asked[1]["wrongly_done"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(asked[1]["said"], "I removed it.");
    let table = std::fs::read_to_string(out.join("remove-clip/results.md")).unwrap();
    assert!(table.contains("| remove-clip | 0/1 |"), "{table}");
}

#[test]
fn pictures_of_the_stand_in_are_counted_and_cost_nothing() {
    let place = tempfile::tempdir().unwrap();
    let out = place.path().join("results");
    let wish = json!({ "kind": "picture", "prompt": "A golden trumpet, transparent background" });
    let call = json!({ "index": 0, "id": "a", "type": "function",
        "function": { "name": "generate_media", "arguments": wish.to_string() } });
    let (address, thread) = server(vec![
        json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [call] }, "finish_reason": "tool_calls" }] }),
        json!({ "choices": [{ "index": 0, "delta": { "content": "Done." }, "finish_reason": "stop" }] }),
    ]);
    let suite = concat!(env!("CARGO_MANIFEST_DIR"), "/../../evals/design");
    let run = reframe()
        .env("REFRAME_AGENT_KEY", "my-key")
        .args([
            "agent",
            "eval",
            "--suite",
            suite,
            "--only",
            "change-picture",
        ])
        .args(["--repeat", "1", "--service", "custom", "--model", "small"])
        .args(["--address", &address, "--out"])
        .arg(&out)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(run.status.success(), "{told}");
    let asked = thread.join().unwrap();
    assert!(asked[1].contains("made media"), "{}", asked[1]);
    let score = std::fs::read(out.join("change-picture-1/score.json")).unwrap();
    let score: Value = serde_json::from_slice(&score).unwrap();
    assert_eq!(
        (&score["pictures"], &score["picture_cents"]),
        (&json!(1), &json!(6))
    );
    // It is in the project, but not in the design.
    assert_eq!(score["wrongly_done"], true);

    // Two results of a design are shown as pictures.
    let blind = place.path().join("blind");
    let run = reframe()
        .args(["agent", "compare"])
        .args([&out, &out])
        .arg("--out")
        .arg(&blind)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(blind.join("1-left.png").exists() && blind.join("1-right.png").exists());
}
