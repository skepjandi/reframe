#![cfg(feature = "connect")]
#![allow(clippy::unwrap_used, clippy::panic)]
//! An agent of the user's own in the chat. This program starts itself once more as that agent: it
//! writes the Agent Client Protocol by hand and edits through the server it is given.

#[path = "../../tools/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::Bench;
use reframe_assistant::Assistant;
use reframe_assistant::secrets::SessionStore;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const AGENT: &str = "please-be-the-agent";

// ---------------------------------------------------------------- the agent

fn write(value: &Value) {
    let mut out = std::io::stdout().lock();
    // The test harness may have written half a line before.
    write!(out, "\n{value}\n").unwrap();
    out.flush().unwrap();
}

fn update(update: Value) {
    let params = json!({ "sessionId": "s", "update": update });
    write(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
}

fn say(text: &str) {
    let content = json!({ "type": "text", "text": text });
    update(json!({ "sessionUpdate": "agent_message_chunk", "content": content }));
}

/// Calls a tool of the server that the session was opened with. The answer as it was sent.
fn call(server: &Value, tool: &str, arguments: &Value) -> String {
    let url = server["url"].as_str().unwrap();
    let host = url.strip_prefix("http://").unwrap();
    let host = host.strip_suffix("/mcp").unwrap();
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": tool, "arguments": arguments,
        "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
            "io.modelcontextprotocol/clientCapabilities": {}
        } } })
    .to_string();
    let secret = server["headers"][0]["value"].as_str().unwrap();
    let head = [
        "POST /mcp HTTP/1.1".to_owned(),
        "Host: 127.0.0.1".to_owned(),
        "Content-Type: application/json".to_owned(),
        "Accept: application/json, text/event-stream".to_owned(),
        format!("Authorization: {secret}"),
        "MCP-Protocol-Version: 2026-07-28".to_owned(),
        "Mcp-Method: tools/call".to_owned(),
        format!("Mcp-Name: {tool}"),
        "Connection: close".to_owned(),
        format!("Content-Length: {}", body.len()),
    ];
    let mut stream = TcpStream::connect(host).unwrap();
    stream
        .write_all(format!("{}\r\n\r\n{body}", head.join("\r\n")).as_bytes())
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

fn failed(answer: &str) -> bool {
    answer.replace(' ', "").contains(r#""isError":true"#)
}

/// Returns whether it was done.
fn mark(server: &Value, label: &str) -> bool {
    let project = call(server, "get_project", &json!({}));
    // It is JSON inside of JSON, so there are other signs between the name and the number.
    let known = project.split("revision").nth(1).unwrap_or_default();
    let known = known.trim_start_matches(|c: char| !c.is_ascii_digit());
    let known: String = known.chars().take_while(char::is_ascii_digit).collect();
    let edits = json!([{ "do": "add_marker", "at": "0", "label": label }]);
    let arguments = json!({ "label": label, "edits": edits,
        "base_revision": known.parse::<u64>().unwrap_or(0) });
    let id = format!("call {label}");
    update(
        json!({ "sessionUpdate": "tool_call", "toolCallId": id, "kind": "other",
        "title": "mcp__reframe__apply_edits", "rawInput": arguments }),
    );
    let done = !failed(&call(server, "apply_edits", &arguments));
    let status = if done { "completed" } else { "failed" };
    update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": status }));
    done
}

/// Not a test of its own.
#[test]
fn the_agent_itself() {
    if !std::env::args().any(|argument| argument == AGENT) {
        return;
    }
    let mut lines = std::io::stdin().lines();
    let mut next = || -> Value {
        match lines.next() {
            Some(line) => serde_json::from_str(&line.unwrap()).unwrap(),
            None => std::process::exit(0),
        }
    };
    let mut server = Value::Null;
    loop {
        let message = next();
        let answer = |result: Value| {
            write(&json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }));
        };
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => answer(json!({ "protocolVersion": 1,
                "agentCapabilities": { "mcpCapabilities": { "http": true } },
                "agentInfo": { "name": "own", "title": "My agent", "version": "1" } })),
            "session/new" => {
                server = message["params"]["mcpServers"][0].clone();
                answer(json!({ "sessionId": "s" }));
                let commands = json!([{ "name": "compact", "description": "Shorten" }]);
                update(
                    json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }),
                );
            }
            "session/prompt" => {
                let prompt = &message["params"]["prompt"];
                let words = prompt[0]["text"].as_str().unwrap();
                let mut stop = "end_turn";
                match words {
                    "two marks" => {
                        mark(&server, "one");
                        mark(&server, "two");
                        say("There are two marks.");
                    }
                    "may I" => {
                        let options = json!([
                            { "optionId": "y", "name": "Allow", "kind": "allow_once" },
                            { "optionId": "n", "name": "Reject", "kind": "reject_once" }]);
                        let params = json!({ "sessionId": "s", "options": options,
                            "toolCall": { "toolCallId": "x", "title": "rm -rf build", "kind": "execute" } });
                        write(&json!({ "jsonrpc": "2.0", "id": 77,
                            "method": "session/request_permission", "params": params }));
                        // It is also told that what the test harness prints is no message.
                        let mut reply = next();
                        while reply["id"] != 77 {
                            reply = next();
                        }
                        let outcome = reply["result"]["outcome"]["optionId"].as_str();
                        say(outcome.unwrap_or_else(|| panic!("no option in {reply}")));
                    }
                    "go on for ever" => {
                        say("Working");
                        while next()["method"] != "session/cancel" {}
                        // It tries to finish its work all the same.
                        let late = mark(&server, "late");
                        say(if late { "done anyway" } else { "refused" });
                        stop = "cancelled";
                    }
                    "die" => std::process::exit(5),
                    // Everything it was told, so that the test can look at it.
                    _ => say(&prompt.to_string()),
                }
                answer(json!({ "stopReason": stop }));
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- the app

struct App {
    state: EditorState,
    assistant: Assistant,
    chat: BTreeMap<u64, Value>,
    _config: tempfile::TempDir,
    _folder: tempfile::TempDir,
}

impl App {
    fn new() -> App {
        let bench = Bench::new();
        let mut assistant = Assistant::new(Arc::new(SessionStore::default()), Arc::new(|| {}));
        let config = tempfile::tempdir().unwrap();
        assistant.set_folder(config.path());
        App {
            state: bench.state,
            assistant,
            chat: BTreeMap::new(),
            _config: config,
            _folder: bench.folder,
        }
    }

    /// With the agent chosen and agreed to.
    fn ready() -> App {
        let mut app = App::new();
        app.act("choose_agent", &chosen()).unwrap();
        assert_eq!(app.status()["ready"], "no_agent_consent");
        assert!(app.act("send", &json!({ "text": "two marks" })).is_err());
        app.act("agree_agent", &json!({})).unwrap();
        app
    }

    fn act(&mut self, action: &str, arguments: &Value) -> Result<Value, String> {
        let result = self.assistant.act(&mut self.state, action, arguments);
        self.poll();
        result
    }

    fn poll(&mut self) {
        self.assistant.poll(&mut self.state);
        self.state.poll();
        if let Some(delta) = self.assistant.chat_json() {
            let delta: Value = serde_json::from_str(&delta).unwrap();
            if delta["reset"] == true {
                self.chat.clear();
            }
            for item in delta["items"].as_array().unwrap() {
                let index = item["index"].as_u64().unwrap();
                self.chat.insert(index, item.clone());
            }
        }
    }

    fn status(&self) -> Value {
        serde_json::from_str(&self.assistant.status_json(&self.state)).unwrap()
    }

    fn until(&mut self, done: impl Fn(&App) -> bool) {
        let limit = Instant::now() + Duration::from_secs(30);
        while !done(self) {
            self.poll();
            std::thread::sleep(Duration::from_millis(3));
            assert!(Instant::now() < limit, "it never happens: {:#?}", self.chat);
        }
    }

    fn of_kind(&self, kind: &str) -> Vec<&Value> {
        let items = self.chat.values();
        items.filter(|item| item["kind"] == kind).collect()
    }

    /// Says something and waits for the end of that turn.
    fn turn(&mut self, words: &str) -> Value {
        let ends = self.of_kind("end").len();
        self.act("send", &json!({ "text": words })).unwrap();
        self.until(|app| app.of_kind("end").len() > ends);
        self.of_kind("end").last().unwrap()["outcome"].clone()
    }

    fn last_words(&self) -> String {
        let answers = self.of_kind("answer");
        answers.last().unwrap()["blocks"].to_string()
    }

    fn marks(&self) -> usize {
        self.state.project().markers.len()
    }
}

fn chosen() -> Value {
    let program = std::env::current_exe().unwrap();
    let command = format!(
        "\"{}\" --nocapture the_agent_itself {AGENT}",
        program.display()
    );
    json!({ "id": "other", "command": command })
}

#[test]
fn one_message_is_one_turn_and_one_undo() {
    let mut app = App::ready();
    assert_eq!(app.turn("two marks"), "finished");
    assert_eq!(app.marks(), 2);
    let steps = app.of_kind("step");
    assert!(
        steps
            .iter()
            .all(|step| step["tool"] == "apply_edits" && step["state"] == "done")
    );
    assert_eq!(steps.len(), 2);
    let status = app.status();
    assert_eq!(status["own_agent"]["name"], "My agent");
    assert_eq!(status["own_agent"]["commands"][0]["call"], "compact");
    let turn = app.of_kind("end")[0]["turn"].clone();
    app.act("undo_turn", &json!({ "turn": turn })).unwrap();
    assert_eq!(app.marks(), 0);
}

#[test]
fn a_stopped_agent_can_do_nothing_more() {
    let mut app = App::ready();
    app.act("send", &json!({ "text": "go on for ever" }))
        .unwrap();
    app.until(|app| !app.of_kind("answer").is_empty());
    // What is said meanwhile waits, and waits on after a stop.
    app.act("send", &json!({ "text": "two marks" })).unwrap();
    assert_eq!(app.status()["waiting"][0]["text"], "two marks");
    app.act("stop", &json!({})).unwrap();
    app.until(|app| !app.of_kind("end").is_empty());
    assert_eq!(app.of_kind("end")[0]["outcome"], "stopped");
    assert!(app.last_words().contains("refused"), "{}", app.last_words());
    assert_eq!(
        (
            app.marks(),
            app.status()["waiting"].as_array().unwrap().len()
        ),
        (0, 1)
    );
}

#[test]
fn its_own_questions_are_cards_in_the_chat() {
    let mut app = App::ready();
    for (choice, heard) in [("Allow", "\"y"), ("Reject", "\"n")] {
        let asked = app.of_kind("ask").len();
        app.act("send", &json!({ "text": "may I" })).unwrap();
        app.until(|app| app.of_kind("ask").len() > asked);
        assert_eq!(app.status()["asking"], true);
        let ask = app.of_kind("ask").last().unwrap()["ask"].clone();
        let text = app.of_kind("ask").last().unwrap().to_string();
        assert!(text.contains("rm -rf build"), "{text}");
        let ends = app.of_kind("end").len();
        app.act("answer", &json!({ "ask": ask, "text": choice }))
            .unwrap();
        app.until(|app| app.of_kind("end").len() > ends);
        let outcome = &app.of_kind("end").last().unwrap()["outcome"];
        assert_eq!(outcome, "finished", "{choice}: {:#?}", app.chat);
        assert!(app.last_words().contains(heard), "{}", app.last_words());
    }
}

#[test]
fn after_a_crash_the_next_message_starts_it_again_and_it_is_told_what_was_said() {
    let mut app = App::ready();
    assert_eq!(app.turn("two marks"), "finished");
    let died = app.turn("die");
    assert_eq!(died["failed"]["code"], "agent", "{died}");
    app.until(|app| app.status()["own_agent"].is_null());
    assert_eq!(app.turn("what do you know"), "finished");
    let told = app.last_words();
    assert!(told.contains("There are two marks"), "{told}");
    assert!(app.status()["own_agent"]["name"] == "My agent");
    // A command of its own is no skill of ours, and reaches it as it is.
    assert_eq!(app.turn("/compact now"), "finished");
    assert!(app.last_words().contains("/compact now"));
}

#[test]
fn a_program_that_cannot_work_here_says_why() {
    let mut app = App::new();
    let program = std::env::current_exe().unwrap();
    // It lists its tests and ends, without a word of the protocol.
    let command = format!("\"{}\" --list", program.display());
    let wrong = json!({ "id": "other", "command": command });
    app.act("choose_agent", &wrong).unwrap();
    app.act("agree_agent", &json!({})).unwrap();
    let outcome = app.turn("hello");
    assert!(
        outcome["failed"]["message"]
            .as_str()
            .is_some_and(|why| !why.is_empty()),
        "{outcome}"
    );
    app.until(|app| app.status()["own_agent"].is_null());
}

#[test]
fn another_choice_asks_again_and_what_is_missing_is_said_at_once() {
    let mut app = App::ready();
    let missing = json!({ "id": "other", "command": "surely-not-installed acp" });
    assert_eq!(
        app.act("choose_agent", &missing).unwrap_err(),
        "not_installed"
    );
    let nonsense = json!({ "id": "other", "command": "\"" });
    assert_eq!(
        app.act("choose_agent", &nonsense).unwrap_err(),
        "no_command"
    );
    assert_eq!(app.status()["ready"], "ready", "the choice stays");
    app.act("choose_agent", &chosen()).unwrap();
    assert_eq!(app.status()["ready"], "no_agent_consent");
    app.act("leave_agent", &json!({})).unwrap();
    assert_eq!(app.status()["ready"], "no_provider");
    let found = app.act("find_agents", &json!({})).unwrap();
    assert!(
        found
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["id"] == "omp")
    );
}
