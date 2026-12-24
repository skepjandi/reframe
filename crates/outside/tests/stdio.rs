#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Tests the child-process side. This binary has no test harness: the same
//! binary runs as the child server when `REFRAME_OUTSIDE_SERVER` is set. The
//! client starts it with a clean environment that holds only that variable.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reframe_outside::{Connection, Credentials, OutsideError, Piece, Place, ServerConfig, Stop};
use serde_json::{Value, json};

const CHILD_VARIABLE: &str = "REFRAME_OUTSIDE_SERVER";

#[derive(Default)]
struct Memory(Mutex<HashMap<String, String>>);

impl Credentials for Memory {
    fn load(&self, server: &str) -> Option<String> {
        self.0.lock().unwrap().get(server).cloned()
    }
    fn save(&self, server: &str, credentials: &str) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .insert(server.to_string(), credentials.to_string());
        Ok(())
    }
    fn delete(&self, server: &str) {
        self.0.lock().unwrap().remove(server);
    }
}

fn main() {
    if std::env::var_os(CHILD_VARIABLE).is_some() {
        child();
        return;
    }
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return;
    }
    let tests: &[(&str, fn())] = &[
        ("lists_and_calls_tools", lists_and_calls_tools),
        ("child_is_gone_after_drop", child_is_gone_after_drop),
        (
            "missing_program_fails_to_start",
            missing_program_fails_to_start,
        ),
        ("endless_line_is_refused", endless_line_is_refused),
    ];
    println!("\nrunning {} tests", tests.len());
    let mut failed = 0;
    for (name, test) in tests {
        match std::panic::catch_unwind(*test) {
            Ok(()) => println!("test {name} ... ok"),
            Err(_) => {
                println!("test {name} ... FAILED");
                failed += 1;
            }
        }
    }
    let passed = tests.len() - failed;
    let verdict = if failed == 0 { "ok" } else { "FAILED" };
    println!("\ntest result: {verdict}. {passed} passed; {failed} failed");
    if failed > 0 {
        std::process::exit(1);
    }
}

fn child_config() -> ServerConfig {
    let program = std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut environment = BTreeMap::new();
    environment.insert(CHILD_VARIABLE.to_string(), "1".to_string());
    ServerConfig {
        id: "child".into(),
        name: "Child".into(),
        place: Place::Program {
            program,
            arguments: Vec::new(),
            environment,
        },
    }
}

fn open(config: &ServerConfig) -> Connection {
    Connection::open(config, Arc::new(Memory::default()), &Stop::default())
        .expect("the child should start")
}

fn lists_and_calls_tools() {
    let connection = open(&child_config());
    let stop = Stop::default();
    let tools = connection.tools(&stop).unwrap();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["echo", "pid", "endless"]);
    let outcome = connection
        .call("echo", json!({"text": "hi"}), &stop)
        .unwrap();
    assert_eq!(outcome.pieces, vec![Piece::Text("hi".into())]);
}

fn child_is_gone_after_drop() {
    let connection = open(&child_config());
    let outcome = connection.call("pid", json!({}), &Stop::default()).unwrap();
    let Piece::Text(pid) = &outcome.pieces[0] else {
        panic!("expected the child's process id");
    };
    let pid = pid.clone();

    drop(connection);
    let started = Instant::now();
    loop {
        // An exited child that nobody has reaped shows as a zombie ("Z").
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output()
            .unwrap();
        let stat = String::from_utf8_lossy(&state.stdout).trim().to_string();
        if stat.is_empty() || stat.starts_with('Z') {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "child {pid} still running after drop: {stat}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn missing_program_fails_to_start() {
    let config = ServerConfig {
        id: "missing".into(),
        name: "Missing".into(),
        place: Place::Program {
            program: "/nonexistent/reframe-outside-test".into(),
            arguments: Vec::new(),
            environment: BTreeMap::new(),
        },
    };
    let result = Connection::open(&config, Arc::new(Memory::default()), &Stop::default());
    assert_eq!(result.err(), Some(OutsideError::Start));
}

fn endless_line_is_refused() {
    let connection = open(&child_config());
    let result = connection.call("endless", json!({}), &Stop::default());
    assert!(result.is_err());
}

/// The child server. It answers one JSON-RPC line at a time and ignores
/// notifications. Its tools are fixed, so the parent can check them.
fn child() {
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id").cloned() else {
            continue;
        };
        let params = request["params"].clone();
        if request["method"].as_str() == Some("server/discover") {
            // A legacy server does not know discovery; the client then falls back to initialize.
            let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}});
            if writeln!(out, "{error}").is_err() || out.flush().is_err() {
                return;
            }
            continue;
        }
        let result = match request["method"].as_str().unwrap_or("") {
            "initialize" => json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "child", "version": "1"},
            }),
            "tools/list" => json!({"tools": [
                tool("echo"),
                tool("pid"),
                tool("endless"),
            ]}),
            "tools/call" => match params["name"].as_str().unwrap_or("") {
                "echo" => text_result(params["arguments"]["text"].as_str().unwrap_or("")),
                "pid" => text_result(&std::process::id().to_string()),
                "endless" => {
                    // One line well over the client's line limit, never ended early.
                    let filler = "x".repeat(100 * 1024 * 1024);
                    let line = format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{filler}\"}}],\"isError\":false}}}}\n"
                    );
                    if out.write_all(line.as_bytes()).is_err() || out.flush().is_err() {
                        return;
                    }
                    continue;
                }
                _ => json!({"content": [], "isError": true}),
            },
            _ => json!({}),
        };
        let response = json!({"jsonrpc": "2.0", "id": id, "result": result});
        if writeln!(out, "{response}").is_err() || out.flush().is_err() {
            return;
        }
    }
}

fn tool(name: &str) -> Value {
    json!({
        "name": name,
        "description": name,
        "inputSchema": {"type": "object"},
    })
}

fn text_result(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": false})
}
