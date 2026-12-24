//! An agent that follows a script. It writes the protocol's JSON by hand, so that the tests do not
//! check the SDK against itself.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::io::Write;

use serde_json::{Value, json};

fn write(value: &Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{value}").unwrap();
    out.flush().unwrap();
}

fn update(update: Value) {
    let params = json!({ "sessionId": "s1", "update": update });
    write(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
}

fn say(text: &str) {
    let content = json!({ "type": "text", "text": text });
    update(json!({ "sessionUpdate": "agent_message_chunk", "content": content }));
}

struct Lines(std::io::Lines<std::io::StdinLock<'static>>);

impl Lines {
    /// The next message; the program ends with its input.
    fn next(&mut self) -> Value {
        match self.0.next() {
            Some(line) => serde_json::from_str(&line.unwrap()).unwrap(),
            None => std::process::exit(0),
        }
    }
}

fn answer(request: &Value, result: Value) {
    write(&json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }));
}

fn refuse(request: &Value, code: i64, message: &str) {
    let error = json!({ "code": code, "message": message });
    write(&json!({ "jsonrpc": "2.0", "id": request["id"], "error": error }));
}

fn ask(lines: &mut Lines, id: u64, call: Value) -> Value {
    let options = json!([
        { "optionId": "always", "name": "Always", "kind": "allow_always" },
        { "optionId": "yes", "name": "Yes", "kind": "allow_once" },
        { "optionId": "no", "name": "No", "kind": "reject_once" }
    ]);
    let params = json!({ "sessionId": "s1", "toolCall": call, "options": options });
    let method = "session/request_permission";
    write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    loop {
        let message = lines.next();
        if message["id"] == id {
            return message["result"]["outcome"].clone();
        }
    }
}

fn settings(model: &str) -> Value {
    json!([{ "id": "model", "name": "Model", "category": "model", "type": "select",
        "currentValue": model,
        "options": [{ "value": "small", "name": "Small" }, { "value": "large", "name": "Large" }] }])
}

fn main() {
    let scene = std::env::args().nth(1).unwrap_or_default();
    let mut lines = Lines(std::io::stdin().lines());
    let mut session = Value::Null;
    if scene == "dies" {
        eprintln!("mock: no such model file");
        std::process::exit(3);
    }
    loop {
        let message = lines.next();
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => {
                assert_eq!(message["params"]["protocolVersion"], 1);
                let abilities = &message["params"]["clientCapabilities"];
                assert_ne!(abilities["terminal"], true);
                assert_ne!(abilities["fs"]["writeTextFile"], true);
                assert_ne!(abilities["fs"]["readTextFile"], true);
                let http = scene != "no-http";
                answer(
                    &message,
                    json!({
                        "protocolVersion": if scene == "old" { 0 } else { 1 },
                        "agentCapabilities": { "mcpCapabilities": { "http": http } },
                        "agentInfo": { "name": "mock", "title": "Mock", "version": "1" },
                        "authMethods": [{ "id": "login", "name": "Log in with Mock" }]
                    }),
                );
            }
            "session/new" if scene == "sign-in" => refuse(&message, -32000, "who are you?"),
            "session/new" => {
                session = message["params"].clone();
                answer(
                    &message,
                    json!({
                        "sessionId": "s1",
                        "configOptions": settings("small"),
                        "modes": { "currentModeId": "ask", "availableModes": [
                            { "id": "ask", "name": "Ask" }, { "id": "go", "name": "Go" }] }
                    }),
                );
                let commands = json!([{ "name": "compact", "description": "Shorten" }]);
                update(
                    json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }),
                );
            }
            "session/set_config_option" => {
                let value = message["params"]["value"].as_str().unwrap_or_default();
                if value == "large" {
                    answer(&message, json!({ "configOptions": settings(value) }));
                } else {
                    refuse(&message, -32602, "no such model");
                }
            }
            "session/set_mode" => answer(&message, json!({})),
            "session/prompt" => {
                let words = message["params"]["prompt"][0]["text"].as_str().unwrap();
                match words {
                    "tour" => tour(&mut lines),
                    "echo" => say(&json!({ "prompt": message["params"]["prompt"],
                        "session": session, "cwd": std::env::current_dir().unwrap() })
                    .to_string()),
                    "crash" => {
                        eprintln!("mock: out of memory");
                        std::process::exit(9);
                    }
                    "logged out" => {
                        refuse(&message, -32000, "expired");
                        continue;
                    }
                    "refuse" => {
                        refuse(&message, -32603, "the model is busy");
                        continue;
                    }
                    "long" | "deaf" => {
                        say("Working");
                        while lines.next()["method"] != "session/cancel" || words == "deaf" {}
                        answer(&message, json!({ "stopReason": "cancelled" }));
                        continue;
                    }
                    "held" => {
                        let outcome = ask(
                            &mut lines,
                            90,
                            json!({ "toolCallId": "x", "title": "Delete" }),
                        );
                        say(&outcome.to_string());
                        answer(&message, json!({ "stopReason": "cancelled" }));
                        continue;
                    }
                    other => say(other),
                }
                answer(&message, json!({ "stopReason": "end_turn" }));
            }
            _ => {}
        }
    }
}

/// A turn with everything in it, and with things nobody knows.
fn tour(lines: &mut Lines) {
    let thought = json!({ "type": "text", "text": "Hm." });
    update(json!({ "sessionUpdate": "agent_thought_chunk", "content": thought }));
    update(json!({ "sessionUpdate": "from_the_future", "content": 7 }));
    println!("this is not JSON");
    let entries = json!([
        { "content": "Look", "priority": "high", "status": "completed" },
        { "content": "Cut", "priority": "high", "status": "in_progress" }
    ]);
    update(json!({ "sessionUpdate": "plan", "entries": entries }));

    // One of reframe's tools needs no second permission.
    let own = json!({ "toolCallId": "a", "title": "mcp__reframe__apply_edits", "kind": "other",
        "rawInput": { "label": "Trim" } });
    let mut call = own.clone();
    call["sessionUpdate"] = "tool_call".into();
    update(call);
    let outcome = ask(lines, 91, own);
    assert_eq!(outcome, json!({ "outcome": "selected", "optionId": "yes" }));
    update(
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "status": "completed",
        "content": [{ "type": "content", "content": { "type": "text", "text": "ok" } }] }),
    );

    // Its own command does.
    let shell = json!({ "toolCallId": "b", "title": "ls -la", "kind": "execute" });
    let outcome = ask(lines, 92, shell);
    say(outcome["optionId"].as_str().unwrap_or("cancelled"));
    let cost = json!({ "amount": 0.25, "currency": "USD" });
    update(json!({ "sessionUpdate": "usage_update", "used": 1200, "size": 200_000, "cost": cost }));
}
