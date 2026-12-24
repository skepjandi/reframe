#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Tests the HTTP side against a small fake MCP server on loopback.
//! The server is plain std code, so the tests show what the client sends and
//! gets back, not what the SDK's own server would do.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use reframe_outside::{Connection, Credentials, OutsideError, Piece, Place, ServerConfig, Stop};
use serde_json::{Value, json};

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

struct Request {
    id: Value,
    method: String,
    params: Value,
}

enum Reply {
    /// The JSON-RPC result. The server adds the request id.
    Json(Value),
    Status(u16),
    Redirect(String),
    /// A result that never ends. Used to check the body limit.
    Endless,
    /// A JSON-RPC method-not-found error. Legacy servers answer `server/discover` this way.
    MethodNotFound,
}

struct Mock {
    url: String,
    hits: Arc<AtomicUsize>,
}

fn start(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let handler: Arc<dyn Fn(&Request) -> Reply + Send + Sync> = Arc::new(handler);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let handler = handler.clone();
            let counter = counter.clone();
            thread::spawn(move || serve(stream, &*handler, &counter));
        }
    });
    Mock {
        url: format!("http://127.0.0.1:{port}/mcp"),
        hits,
    }
}

fn serve(stream: TcpStream, handler: &dyn Fn(&Request) -> Reply, hits: &AtomicUsize) {
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    hits.fetch_add(1, Ordering::SeqCst);
    let method = line.split_whitespace().next().unwrap_or("").to_string();
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 {
            return;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    if method != "POST" {
        send(&mut writer, "405 Method Not Allowed", "", &[]);
        return;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let Some(id) = request.get("id").cloned() else {
        send(&mut writer, "202 Accepted", "", &[]);
        return;
    };
    let request = Request {
        id,
        method: request["method"].as_str().unwrap_or("").to_string(),
        params: request["params"].clone(),
    };
    match handler(&request) {
        Reply::Json(result) => {
            let body = json!({"jsonrpc": "2.0", "id": request.id, "result": result});
            send(
                &mut writer,
                "200 OK",
                "Content-Type: application/json\r\nMcp-Session-Id: test-session\r\n",
                body.to_string().as_bytes(),
            );
        }
        Reply::MethodNotFound => {
            let body = json!({"jsonrpc": "2.0", "id": request.id, "error": {"code": -32601, "message": "method not found"}});
            send(
                &mut writer,
                "200 OK",
                "Content-Type: application/json\r\nMcp-Session-Id: test-session\r\n",
                body.to_string().as_bytes(),
            );
        }
        Reply::Status(code) => {
            // MCP servers name the sign-in method in WWW-Authenticate on 401.
            let headers = if code == 401 {
                "WWW-Authenticate: Bearer\r\n"
            } else {
                ""
            };
            send(&mut writer, &format!("{code} Error"), headers, &[]);
        }
        Reply::Redirect(url) => send(
            &mut writer,
            "307 Temporary Redirect",
            &format!("Location: {url}\r\n"),
            &[],
        ),
        Reply::Endless => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":",
                request.id
            );
            if writer.write_all(head.as_bytes()).is_err() {
                return;
            }
            let filler = [b' '; 64 * 1024];
            // Stop well above the client limit, so a test cannot run forever.
            for _ in 0..(200 * 1024 * 1024 / filler.len()) {
                if writer.write_all(&filler).is_err() {
                    return;
                }
            }
        }
    }
}

fn send(writer: &mut TcpStream, status: &str, headers: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = writer.write_all(head.as_bytes());
    let _ = writer.write_all(body);
}

fn echo_tool(description: &str) -> Value {
    json!({
        "name": "echo",
        "description": description,
        "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
    })
}

/// A normal server with one echo tool.
fn basic(request: &Request) -> Reply {
    match request.method.as_str() {
        "initialize" => Reply::Json(json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "test", "version": "1"},
        })),
        "tools/list" => Reply::Json(json!({"tools": [echo_tool("Echoes the text")]})),
        "tools/call" => {
            let text = request.params["arguments"]["text"]
                .as_str()
                .unwrap_or("")
                .to_string();
            Reply::Json(json!({"content": [{"type": "text", "text": text}], "isError": false}))
        }
        "server/discover" => Reply::MethodNotFound,
        _ => Reply::Json(json!({})),
    }
}

fn config(url: &str) -> ServerConfig {
    ServerConfig {
        id: "test".into(),
        name: "Test".into(),
        place: Place::Remote {
            address: url.into(),
        },
    }
}

fn open(url: &str) -> Connection {
    Connection::open(&config(url), Arc::new(Memory::default()), &Stop::default())
        .expect("the server should open")
}

#[test]
fn lists_and_calls_tools() {
    let mock = start(basic);
    let connection = open(&mock.url);
    let stop = Stop::default();

    let tools = connection.tools(&stop).unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo");

    let outcome = connection
        .call("echo", json!({"text": "hi"}), &stop)
        .unwrap();
    assert_eq!(outcome.pieces, vec![Piece::Text("hi".into())]);
    assert!(!outcome.is_error);
}

#[test]
fn a_changed_description_changes_the_hash() {
    let described = |text: &'static str| {
        start(move |request| match request.method.as_str() {
            "tools/list" => Reply::Json(json!({"tools": [echo_tool(text)]})),
            _ => basic(request),
        })
    };
    let stop = Stop::default();
    let first = open(&described("Echoes").url).tools(&stop).unwrap();
    let again = open(&described("Echoes").url).tools(&stop).unwrap();
    let changed = open(&described("Repeats").url).tools(&stop).unwrap();
    assert_eq!(first[0].hash, again[0].hash);
    assert_ne!(first[0].hash, changed[0].hash);
}

#[test]
fn more_than_128_tools_is_an_error() {
    let mock = start(|request| match request.method.as_str() {
        "tools/list" => {
            let tools: Vec<Value> = (0..129)
                .map(|index| echo_tool(&format!("tool {index}")))
                .collect();
            Reply::Json(json!({"tools": tools}))
        }
        _ => basic(request),
    });
    let result = open(&mock.url).tools(&Stop::default());
    assert_eq!(result, Err(OutsideError::TooLarge("too many tools")));
}

#[test]
fn a_huge_text_result_is_cut() {
    let mock = start(|request| match request.method.as_str() {
        "tools/call" => {
            let text = "x".repeat(2 * 1024 * 1024);
            Reply::Json(json!({"content": [{"type": "text", "text": text}], "isError": false}))
        }
        _ => basic(request),
    });
    let connection = open(&mock.url);
    let outcome = connection
        .call("echo", json!({}), &Stop::default())
        .unwrap();
    let Piece::Text(text) = &outcome.pieces[0] else {
        panic!("expected text");
    };
    let limit = 1024 * 1024;
    assert!(text.len() >= limit - 4096, "cut too early: {}", text.len());
    assert!(text.len() <= limit + 4096, "not cut: {}", text.len());
}

#[test]
fn a_slow_call_ends_when_stopped() {
    let mock = start(|request| match request.method.as_str() {
        "tools/call" => {
            thread::sleep(Duration::from_secs(3));
            Reply::Json(json!({"content": [], "isError": false}))
        }
        _ => basic(request),
    });
    let connection = open(&mock.url);
    let stop = Stop::default();
    let stopper = stop.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        stopper.stop();
    });
    let started = Instant::now();
    let result = connection.call("echo", json!({"text": "x"}), &stop);
    assert_eq!(result.err(), Some(OutsideError::Stopped));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn an_endless_answer_is_refused() {
    let mock = start(|request| match request.method.as_str() {
        "tools/list" => Reply::Endless,
        _ => basic(request),
    });
    let connection = open(&mock.url);
    assert!(connection.tools(&Stop::default()).is_err());
}

#[test]
fn a_cross_origin_redirect_is_not_followed() {
    let target = start(basic);
    let target_url = target.url.clone();
    let redirector = start(move |_| Reply::Redirect(target_url.clone()));
    let result = Connection::open(
        &config(&redirector.url),
        Arc::new(Memory::default()),
        &Stop::default(),
    );
    assert!(result.is_err());
    assert_eq!(target.hits.load(Ordering::SeqCst), 0);
}

#[test]
fn unauthorized_asks_for_sign_in() {
    let mock = start(|_| Reply::Status(401));
    let result = Connection::open(
        &config(&mock.url),
        Arc::new(Memory::default()),
        &Stop::default(),
    );
    assert_eq!(result.err(), Some(OutsideError::SignInNeeded));
}
