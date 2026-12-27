#![allow(clippy::unwrap_used, clippy::panic)]
//! The server of the running app, talked to over a plain socket, the way a client or an attacker
//! would.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use reframe_mcp::{Live, RunningTurn, Server, Token};
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use reframe_tools::desk::{Answer, Caller, Desk, Turn};
use reframe_tools::policy::{Mode, Policy};
use serde_json::{Value, json};

/// What the project was when the app closed.
struct Ended {
    markers: usize,
    turn: Option<String>,
    /// After the last turn was taken back.
    markers_before: usize,
}

/// The app: a project, a desk that is served, and the port.
struct App {
    live: Option<Live>,
    token: Token,
    over: Arc<AtomicBool>,
    thread: Option<JoinHandle<Ended>>,
    _config: tempfile::TempDir,
}

impl App {
    fn new() -> App {
        App::with(|caller, token| Live::start(caller, token, None).unwrap())
    }

    fn with(live: impl FnOnce(&Caller, &Token) -> Live) -> App {
        let config = tempfile::tempdir().unwrap();
        let token = Token::load(config.path()).unwrap();
        let mut desk = Desk::new(Arc::new(|| {}));
        let caller = desk.seat("Connected agent", Policy::new(Mode::Edit));
        let live = live(&caller, &token);
        let over = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&over);
        let thread = std::thread::spawn(move || {
            let mut state = EditorState::with_audio(silent_factory());
            while !ended.load(Ordering::Relaxed) {
                desk.wait(&mut state, Duration::from_millis(5));
                state.poll();
            }
            let markers = state.project().markers.len();
            let turn = state.history_snapshot().turn;
            if let Some(turn) = &turn {
                state.undo_turn(&turn.id).unwrap();
            }
            Ended {
                markers,
                turn: turn.map(|turn| turn.label),
                markers_before: state.project().markers.len(),
            }
        });
        App {
            live: Some(live),
            token,
            over,
            thread: Some(thread),
            _config: config,
        }
    }

    /// Sends `head` lines and a body as they are; the status and the whole answer come back.
    fn raw(&self, head: &[&str], body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(self.live.as_ref().unwrap().address()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let head = head.join("\r\n");
        let text = format!(
            "{head}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        // The server may hang up before it read everything.
        let _ = stream.write_all(text.as_bytes());
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        let answer = String::from_utf8_lossy(&answer).into_owned();
        let status = answer.split(' ').nth(1).and_then(|code| code.parse().ok());
        (status.unwrap_or(0), answer)
    }

    fn head(&self) -> Vec<String> {
        vec![
            "POST /mcp HTTP/1.1".to_owned(),
            "Host: 127.0.0.1".to_owned(),
            "Content-Type: application/json".to_owned(),
            "Accept: application/json, text/event-stream".to_owned(),
            format!("Authorization: Bearer {}", self.token.reveal()),
        ]
    }

    fn post(&self, extra: &[&str], body: &Value) -> (u16, Value) {
        let head = self.head();
        let head: Vec<&str> = head
            .iter()
            .map(String::as_str)
            .chain(extra.iter().copied())
            .collect();
        let (status, answer) = self.raw(&head, &body.to_string());
        let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        let json = body.find('{').zip(body.rfind('}'));
        let json = json.map_or(Value::Null, |(from, to)| {
            serde_json::from_str(&body[from..=to]).unwrap_or(Value::Null)
        });
        (status, json)
    }

    fn close(mut self) -> Ended {
        self.live = None;
        self.over.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap()
    }
}

/// A request as clients of the version without a handshake send it.
fn modern(method: &str, mut params: Value) -> (Vec<String>, Value) {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    let mut head = vec![
        "MCP-Protocol-Version: 2026-07-28".to_owned(),
        format!("Mcp-Method: {method}"),
    ];
    if let Some(name) = params["name"].as_str() {
        head.push(format!("Mcp-Name: {name}"));
    }
    (
        head,
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
    )
}

fn ask(app: &App, method: &str, params: Value) -> Value {
    let (head, body) = modern(method, params);
    let head: Vec<&str> = head.iter().map(String::as_str).collect();
    let (status, answer) = app.post(&head, &body);
    assert_eq!(status, 200, "{answer}");
    answer["result"].clone()
}

#[test]
fn a_new_client_edits_the_open_project() {
    let app = App::new();
    let tools = ask(&app, "tools/list", json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    let known: Vec<&str> = reframe_tools::catalogue()
        .iter()
        .map(|tool| tool.name)
        // For an agent with helpers of ours, and for models that take video.
        .filter(|name| ![reframe_tools::DRAFT, "watch"].contains(name))
        .chain(["wait_for_job", "use_skill"])
        .collect();
    assert_eq!(names, known);

    let skill = json!({ "name": "use_skill", "arguments": { "name": "sound", "turn": "t" } });
    let skill = ask(&app, "tools/call", skill);
    let words = skill["content"][0]["text"].as_str().unwrap();
    assert!(
        words.starts_with("<skill name=\"sound\">\n# Sound"),
        "{words}"
    );
    let none = json!({ "name": "use_skill", "arguments": { "name": "../sound" } });
    assert_eq!(ask(&app, "tools/call", none)["isError"], true);

    let edit = json!({ "label": "Mark", "base_revision": 0, "turn": "t",
        "edits": [{ "do": "add_marker", "at": "1", "label": "here" }] });
    let done = ask(
        &app,
        "tools/call",
        json!({ "name": "apply_edits", "arguments": edit }),
    );
    assert_ne!(done["isError"], true, "{done}");
    let wrong = ask(
        &app,
        "tools/call",
        json!({ "name": "get_clips", "arguments": { "clips": [] } }),
    );
    assert_eq!(wrong["isError"], true);
    assert!(
        wrong["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("invalid_value")
    );
    let ended = app.close();
    assert_eq!((ended.markers, ended.turn.as_deref()), (1, Some("Mark")));
}

#[test]
fn an_agent_in_the_chat_works_only_while_a_turn_runs() {
    let turn = RunningTurn::default();
    let app = App::with(|caller, token| Live::for_chat(caller, token, &turn, None).unwrap());
    let edit = |label: &str| {
        let project = json!({ "name": "get_project", "arguments": {} });
        let project = ask(&app, "tools/call", project);
        let text = project["content"][0]["text"].as_str().unwrap().to_owned();
        let known = text.split("\"revision\":").nth(1).unwrap_or("0");
        let known: String = known.chars().take_while(char::is_ascii_digit).collect();
        let edits = json!([{ "do": "add_marker", "at": "1", "label": label }]);
        let arguments = json!({ "label": label, "base_revision": known.parse::<u64>().unwrap_or(0),
            "edits": edits });
        let call = json!({ "name": "apply_edits", "arguments": arguments });
        ask(&app, "tools/call", call)
    };
    let tools = ask(&app, "tools/list", json!({}));
    assert!(!tools.to_string().contains("serve one request"));
    // It may start before the user said anything, and go on after it was stopped.
    let early = edit("early");
    assert_eq!(early["isError"], true);
    assert!(early.to_string().contains("not_now"), "{early}");

    turn.set(Some(Turn {
        name: "t1".into(),
        label: "Mark two things".into(),
    }));
    for label in ["one", "two"] {
        let done = edit(label);
        assert_ne!(done["isError"], true, "{done}");
    }
    turn.set(None);
    assert_eq!(edit("late")["isError"], true);
    let ended = app.close();
    assert_eq!(
        (ended.markers, ended.markers_before),
        (2, 0),
        "one turn for both"
    );
}

#[test]
fn a_client_with_the_old_handshake_works_too() {
    let app = App::new();
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "old", "version": "1" } } });
    let (status, answer) = app.post(&[], &hello);
    assert_eq!(
        (status, &answer["result"]["protocolVersion"]),
        (200, &json!("2025-06-18"))
    );
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(
        app.post(&["MCP-Protocol-Version: 2025-06-18"], &ready).0,
        202
    );
    let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "get_project", "arguments": {} } });
    let (status, answer) = app.post(&["MCP-Protocol-Version: 2025-06-18"], &call);
    assert_eq!(status, 200, "{answer}");
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("from_the_project") && text.contains("revision"),
        "{text}"
    );
}

#[test]
fn web_pages_strangers_and_other_names_are_turned_away() {
    let app = App::new();
    let (extra, body) = modern("tools/list", json!({}));
    let body = body.to_string();
    let good: Vec<String> = app.head().into_iter().chain(extra).collect();
    let send = |head: &[String]| {
        app.raw(&head.iter().map(String::as_str).collect::<Vec<_>>(), &body)
            .0
    };
    assert_eq!(send(&good), 200);
    let without = |start: &str| -> Vec<String> {
        good.iter()
            .filter(|line| !line.starts_with(start))
            .cloned()
            .collect()
    };
    let with = |start: &str, line: &str| -> Vec<String> {
        without(start)
            .into_iter()
            .chain([line.to_owned()])
            .collect()
    };
    for origin in [
        "https://evil.example",
        "null",
        "http://127.0.0.1",
        "http://localhost:3000",
    ] {
        assert_eq!(
            send(&with("Origin", &format!("Origin: {origin}"))),
            403,
            "{origin}"
        );
    }
    for host in [
        "evil.example",
        "127.0.0.1.evil.example",
        "localhost.evil.example:80",
        "[::1]",
        "0.0.0.0",
        "",
    ] {
        assert_eq!(send(&with("Host", &format!("Host: {host}"))), 403, "{host}");
    }
    assert_eq!(send(&with("Host", "Host: localhost:1234")), 200);
    assert_eq!(send(&without("Authorization")), 401);
    let token = app.token.reveal();
    for wrong in [
        "Bearer ",
        "Bearer x",
        token,
        &format!("Bearer {token}0"),
        &format!("Basic {token}"),
    ] {
        assert_eq!(
            send(&with("Authorization", &format!("Authorization: {wrong}"))),
            401,
            "{wrong}"
        );
    }
    let mut other = good.clone();
    other[0] = "POST / HTTP/1.1".to_owned();
    assert_eq!(send(&other), 404);
    // What a browser sends before a request with a token. No permission comes back.
    let ask = [
        "OPTIONS /mcp HTTP/1.1",
        "Host: 127.0.0.1",
        "Origin: https://evil.example",
        "Access-Control-Request-Method: POST",
        "Access-Control-Request-Headers: authorization",
    ];
    let (status, answer) = app.raw(&ask, "");
    assert_eq!(status, 403);
    assert!(!answer.to_lowercase().contains("access-control-allow"));
}

#[test]
fn a_huge_request_is_not_read() {
    let app = App::new();
    let (_, mut body) = modern("tools/call", json!({ "name": "find_media" }));
    body["params"]["arguments"] = json!({ "query": "x".repeat(3 << 20) });
    let (status, _) = app.post(&[], &body);
    assert!(status == 413 || status == 0, "{status}");
    // It still answers others.
    ask(&app, "tools/list", json!({}));
}

#[test]
fn switching_it_off_closes_the_port() {
    let app = App::new();
    let address = app.live.as_ref().unwrap().address();
    assert!(address.ip().is_loopback());
    app.close();
    std::thread::sleep(Duration::from_millis(200));
    assert!(TcpStream::connect(address).is_err());
}

#[test]
fn what_takes_long_becomes_a_job() {
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("Slow", Policy::new(Mode::Edit));
    let server = Server::new(caller, |_| true).with_patience(Duration::from_millis(300));
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let talk = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            use rmcp::ServiceExt;
            use rmcp::model::CallToolRequestParams;
            let (server, client) = tokio::join!(server.serve(theirs), ().serve(ours));
            let (_server, client) = (server.unwrap(), client.unwrap());
            let call = |name: &'static str, arguments: Value| {
                let request = CallToolRequestParams::new(name);
                client.call_tool(request.with_arguments(arguments.as_object().unwrap().clone()))
            };
            let text = |result: rmcp::model::CallToolResult| -> Value {
                let text = result.content[0].as_text().unwrap().text.clone();
                serde_json::from_str(&text).unwrap_or(Value::String(text))
            };
            let question = json!({ "question": "Which?", "options": ["A", "B"] });
            let mut answer = text(call("ask_user", question).await.unwrap());
            let mut asked = 0;
            while let Some(job) = answer["job"].as_u64() {
                asked += 1;
                assert!(asked < 100, "the job never ends");
                answer = text(call("wait_for_job", json!({ "job": job })).await.unwrap());
            }
            assert!(asked >= 1);
            answer
        })
    });
    let mut state = EditorState::with_audio(silent_factory());
    let begun = std::time::Instant::now();
    while !talk.is_finished() {
        desk.wait(&mut state, Duration::from_millis(5));
        // The user takes a moment.
        if begun.elapsed() > Duration::from_millis(1200) {
            for ask in desk.questions() {
                desk.answer(ask.id, Answer::Text("B".to_owned()), &mut state)
                    .unwrap();
            }
        }
    }
    assert_eq!(talk.join().unwrap(), "B");
}
