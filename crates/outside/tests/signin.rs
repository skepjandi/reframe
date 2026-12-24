#![allow(clippy::unwrap_used, clippy::panic)]

//! Signing in, from the refused request to the first call with a token, against a server on this
//! computer that is both the tools' server and the one that signs in.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reframe_outside::{Connection, Credentials, OutsideError, Place, ServerConfig, SignIn, Stop};
use reqwest::Url;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// As Google's look: with a slash.
const CODE: &str = "4/0Ab-c_d=";

#[derive(Default)]
struct Memory(Mutex<HashMap<String, String>>);

impl Credentials for Memory {
    fn load(&self, server: &str) -> Option<String> {
        self.0.lock().unwrap().get(server).cloned()
    }
    fn save(&self, server: &str, credentials: &str) -> Result<(), String> {
        let mut kept = self.0.lock().unwrap();
        kept.insert(server.to_owned(), credentials.to_owned());
        Ok(())
    }
    fn delete(&self, server: &str) {
        self.0.lock().unwrap().remove(server);
    }
}

type Form = HashMap<String, String>;

fn form(text: &str) -> Form {
    let url = Url::parse(&format!("http://x/?{text}")).unwrap();
    url.query_pairs().into_owned().collect()
}

/// Returns its address and what was sent to get a token.
fn server() -> (String, Arc<Mutex<Vec<Form>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (address, theirs) = (base.clone(), Arc::clone(&asked));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (address, theirs) = (address.clone(), Arc::clone(&theirs));
            thread::spawn(move || serve(stream, &address, &theirs));
        }
    });
    (base, asked)
}

fn serve(mut stream: TcpStream, base: &str, asked: &Mutex<Vec<Form>>) {
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    while lines.read_line(&mut head).unwrap_or(0) > 2 {}
    let field = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(": ")?;
            key.eq_ignore_ascii_case(name).then(|| value.to_owned())
        })
    };
    let length = field("content-length").and_then(|length| length.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    lines.read_exact(&mut body).unwrap();
    let body = String::from_utf8(body).unwrap();
    let path = head.split(' ').nth(1).unwrap_or_default();
    let mut extra = String::new();
    let (status, answer) = match path {
        "/register" => (
            201,
            json!({ "client_id": "client-1", "redirect_uris": [], "client_name": "reframe" }),
        ),
        "/token" => {
            asked.lock().unwrap().push(form(&body));
            (
                200,
                json!({ "access_token": "token-1", "token_type": "Bearer", "expires_in": 3600 }),
            )
        }
        path if path.starts_with("/.well-known/oauth-protected-resource") => (
            200,
            json!({ "resource": format!("{base}/mcp"), "authorization_servers": [base] }),
        ),
        path if path.starts_with("/.well-known/oauth-authorization-server") => (
            200,
            json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "registration_endpoint": format!("{base}/register"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
            }),
        ),
        "/mcp" if field("authorization").as_deref() != Some("Bearer token-1") => {
            let place = format!("{base}/.well-known/oauth-protected-resource");
            extra = format!("WWW-Authenticate: Bearer resource_metadata=\"{place}\"\r\n");
            (401, Value::Null)
        }
        "/mcp" => tools(&serde_json::from_str(&body).unwrap_or_default()),
        _ => (404, Value::Null),
    };
    let answer = match answer {
        Value::Null => String::new(),
        answer => answer.to_string(),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    );
}

fn tools(asked: &Value) -> (u16, Value) {
    let id = &asked["id"];
    let result = match asked["method"].as_str() {
        _ if id.is_null() => return (202, Value::Null),
        Some("initialize") => json!({ "protocolVersion": "2025-11-25",
            "capabilities": { "tools": {} }, "serverInfo": { "name": "x", "version": "1" } }),
        Some("tools/list") => json!({ "tools": [{ "name": "search",
            "inputSchema": { "type": "object" } }] }),
        _ => {
            let error = json!({ "code": -32601, "message": "unknown" });
            return (200, json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        }
    };
    (200, json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Opens an address as the browser would. Returns the status.
fn visit(address: &Url) -> u16 {
    let host = (address.host_str().unwrap(), address.port().unwrap());
    let mut stream = TcpStream::connect(host).unwrap();
    let target = format!("{}?{}", address.path(), address.query().unwrap());
    write!(stream, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

#[test]
fn a_user_signs_in_once_and_only_our_own_browser_visit_counts() {
    let (base, asked) = server();
    let config = ServerConfig {
        id: "server-1".to_owned(),
        name: "Library".to_owned(),
        place: Place::Remote {
            address: format!("{base}/mcp"),
        },
    };
    let (kept, stop) = (Arc::new(Memory::default()), Stop::default());
    let keys = || Arc::clone(&kept) as Arc<dyn Credentials>;
    let refused = Connection::open(&config, keys(), &stop).map(|_| ());
    assert!(
        matches!(refused, Err(OutsideError::SignInNeeded)),
        "{refused:?}"
    );

    let signing = SignIn::begin(&config).unwrap();
    let page = Url::parse(&signing.url).unwrap();
    assert_eq!(page.path(), "/authorize");
    let sent = form(page.query().unwrap());
    assert_eq!(sent["code_challenge_method"], "S256");
    let back = |state: &str, code: &str| {
        let mut url = Url::parse(&sent["redirect_uri"]).unwrap();
        url.query_pairs_mut()
            .append_pair("state", state)
            .append_pair("code", code);
        url
    };
    let (foreign, ours) = (back("another", "stolen"), back(&sent["state"], CODE));
    let browser = thread::spawn(move || (visit(&foreign), visit(&ours)));
    signing.finish(&*kept, &stop).unwrap();
    assert_eq!(browser.join().unwrap(), (404, 200));

    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "the foreign code was not used: {asked:?}");
    assert_eq!(asked[0]["code"], CODE);
    // Only who began can end it: the page got the hash, the token request has what was hashed.
    let hash = URL_SAFE_NO_PAD.encode(Sha256::digest(&asked[0]["code_verifier"]));
    assert_eq!(hash, sent["code_challenge"]);

    // Kept, and enough for the next time.
    let open = Connection::open(&config, keys(), &stop).unwrap();
    assert_eq!(open.tools(&stop).unwrap()[0].name, "search");
}

#[test]
fn a_sign_in_can_be_given_up() {
    let (base, asked) = server();
    let config = ServerConfig {
        id: "server-1".to_owned(),
        name: "Library".to_owned(),
        place: Place::Remote {
            address: format!("{base}/mcp"),
        },
    };
    let (kept, stop) = (Memory::default(), Stop::default());
    let signing = SignIn::begin(&config).unwrap();
    stop.stop();
    assert!(matches!(
        signing.finish(&kept, &stop),
        Err(OutsideError::Stopped)
    ));
    assert!(asked.lock().unwrap().is_empty() && kept.load("server-1").is_none());
}
