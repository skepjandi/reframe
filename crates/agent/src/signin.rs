//! Getting a key from OpenRouter without copying one: the user agrees in their browser, and the
//! browser comes back to a port on this computer with a code (OAuth with PKCE).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::model::http::{Auth, Call, send};
use crate::model::{Cancel, Endpoint, ModelError, Result};

const PAGE: &str = "https://openrouter.ai/auth";
const API: &str = "https://openrouter.ai/api/v1";
/// The user reads, signs up, perhaps pays. Then the port closes.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
const MAX_REQUEST: usize = 8 * 1024;
const DONE: &str = "<!doctype html><meta charset=utf-8><title>reframe</title><body style=\"font:16px sans-serif;margin:3em\">You can go back to reframe now.";

/// A sign-in that waits for the browser.
pub struct SignIn {
    listener: TcpListener,
    verifier: Zeroizing<String>,
    /// Comes back with the code, so that no other page can slip in one of its own.
    state: String,
    api: Endpoint,
}

fn random() -> Result<String> {
    let mut bytes = Zeroizing::new([0_u8; 32]);
    getrandom::fill(&mut *bytes).map_err(|_| ModelError::Network)?;
    Ok(URL_SAFE_NO_PAD.encode(*bytes))
}

impl SignIn {
    pub fn start() -> Result<SignIn> {
        SignIn::with(Endpoint::parse(API)?)
    }

    fn with(api: Endpoint) -> Result<SignIn> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0));
        let listener = listener.map_err(|_| ModelError::Network)?;
        listener
            .set_nonblocking(true)
            .map_err(|_| ModelError::Network)?;
        Ok(SignIn {
            listener,
            verifier: Zeroizing::new(random()?),
            state: random()?,
            api,
        })
    }

    /// The page for the user's browser.
    pub fn url(&self) -> Result<String> {
        let address = self
            .listener
            .local_addr()
            .map_err(|_| ModelError::Network)?;
        let back = format!(
            "http%3A%2F%2Flocalhost%3A{}%2F{}",
            address.port(),
            self.state
        );
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        Ok(format!(
            "{PAGE}?callback_url={back}&code_challenge={challenge}&code_challenge_method=S256"
        ))
    }

    /// Waits for the browser and fetches the key. Blocks.
    pub fn finish(self, cancel: &Cancel) -> Result<Zeroizing<String>> {
        let code = self.code(cancel)?;
        let body = json!({
            "code": code,
            "code_verifier": self.verifier.as_str(),
            "code_challenge_method": "S256",
        });
        let call = Call {
            endpoint: &self.api,
            path: "/auth/keys",
            auth: Auth::None,
            headers: &[("content-type", "application/json")],
            body: Some(body.to_string().into_bytes()),
        };
        let mut answer = send(call, cancel, |_, _| None)?.json()?;
        match answer["key"].take() {
            serde_json::Value::String(key) => Ok(Zeroizing::new(key)),
            _ => Err(ModelError::Protocol("no key in the answer")),
        }
    }

    fn code(&self, cancel: &Cancel) -> Result<String> {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if cancel.is_cancelled() {
                return Err(ModelError::Cancelled);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(code) = self.visit(stream) {
                        return Ok(code);
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        Err(ModelError::Cancelled)
    }

    /// Answers a browser. Only a visit with our own state brings a code; others see nothing.
    fn visit(&self, mut stream: TcpStream) -> Option<String> {
        let wait = Some(Duration::from_secs(5));
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(wait).ok()?;
        stream.set_write_timeout(wait).ok()?;
        let mut request = Vec::new();
        let mut part = [0; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") && request.len() < MAX_REQUEST {
            match stream.read(&mut part) {
                Ok(count) if count > 0 => request.extend_from_slice(&part[..count]),
                _ => break,
            }
        }
        let line = String::from_utf8_lossy(&request);
        let target = line.strip_prefix("GET /")?.split(' ').next()?;
        let code = target
            .strip_prefix(self.state.as_str())
            .and_then(|rest| rest.strip_prefix('?'))
            .and_then(|query| query.split('&').find_map(|pair| pair.strip_prefix("code=")));
        let plain = |code: &&str| {
            let letters = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
            (1..=1024).contains(&code.len()) && code.bytes().all(letters)
        };
        let code = code.filter(plain).map(str::to_owned);
        let (status, page) = if code.is_some() {
            ("200 OK", DONE)
        } else {
            ("404 Not Found", "")
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::testing::{Script, Server};

    fn visit(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(stream, "GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_browser_brings_the_code_and_the_code_a_key() {
        let server = Server::start(vec![Script::json(200, r#"{"key":"sk-or-new"}"#)]);
        let signin = SignIn::with(server.endpoint()).unwrap();
        let url = signin.url().unwrap();
        assert!(
            url.starts_with("https://openrouter.ai/auth?callback_url=http%3A%2F%2Flocalhost%3A")
        );
        assert!(
            !url.contains(signin.verifier.as_str()),
            "the secret stays here"
        );
        let port = signin.listener.local_addr().unwrap().port();
        let state = signin.state.clone();
        let verifier = signin.verifier.to_string();
        let waiting = std::thread::spawn(move || signin.finish(&Cancel::new()));
        // Another page that found the port learns nothing and changes nothing.
        for wrong in ["/?code=evil", "/favicon.ico", "/x?code=evil"] {
            assert!(visit(port, wrong).starts_with("HTTP/1.1 404"));
        }
        assert!(visit(port, &format!("/{state}?code=good")).contains("go back to reframe"));
        assert_eq!(waiting.join().unwrap().unwrap().as_str(), "sk-or-new");
        let asked = server.requests().remove(0);
        assert!(asked.body.contains("good") && asked.body.contains(&verifier));
    }

    #[test]
    fn it_can_be_given_up() {
        let signin = SignIn::start().unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(signin.finish(&cancel).err(), Some(ModelError::Cancelled));
    }
}
