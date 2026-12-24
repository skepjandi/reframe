//! Signing in to a server that asks for it. The user agrees in their browser,
//! and the browser comes back to a port on this computer with a code
//! (OAuth with PKCE). Only a visit with our own state brings a code.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::Url;
use rmcp::transport::AuthorizationManager;
use rmcp::transport::auth::StoredCredentials;

use crate::config::{Place, ServerConfig, parse_address};
use crate::credentials::{Credentials, save_stored};
use crate::error::OutsideError;
use crate::limits::{POLL, SIGN_IN_LIMIT};
use crate::stop::Stop;
use crate::transport::authorization_manager;

/// Longest request head read from the browser.
const MAX_REQUEST: usize = 8 * 1024;
/// A silent local client must not hold the wait for long.
const VISIT_LIMIT: Duration = Duration::from_secs(2);
/// Longest code the browser may send back.
const MAX_CODE: usize = 1024;
/// Fixed page. It never shows text from the server.
const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>reframe</title><p>You can close this tab and go back to reframe.</p>";

/// A sign-in that waits for the browser.
pub struct SignIn {
    /// The page the user opens in their browser.
    pub url: String,
    id: String,
    manager: AuthorizationManager,
    runtime: tokio::runtime::Runtime,
    listener: TcpListener,
    client_id: String,
    issuer: Option<String>,
    state: String,
}

/// What the browser brought back: the code and the issuer it names, if any.
struct Callback {
    code: String,
    issuer: Option<String>,
}

impl SignIn {
    /// Starts the sign-in for a remote server. Fails for a program.
    pub fn begin(config: &ServerConfig) -> Result<SignIn, OutsideError> {
        let Place::Remote { address } = &config.place else {
            return Err(OutsideError::SignInFailed("this server does not sign in"));
        };
        let server = parse_address(address)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| OutsideError::Start)?;
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| OutsideError::Start)?;
        listener
            .set_nonblocking(true)
            .map_err(|_| OutsideError::Start)?;
        let port = listener
            .local_addr()
            .map_err(|_| OutsideError::Start)?
            .port();
        let redirect = format!("http://127.0.0.1:{port}/callback");

        let setup = || OutsideError::SignInFailed("the server's sign-in setup failed");
        let (manager, client_id, issuer, url) = runtime.block_on(async {
            let mut manager = authorization_manager(&server).await.map_err(|_| setup())?;
            let resolution = manager.resolve_metadata().await.map_err(|_| setup())?;
            let metadata = resolution.metadata;
            let issuer = metadata
                .issuer
                .clone()
                .or_else(|| Some(metadata.token_endpoint.clone()));
            manager.set_metadata(metadata);
            let registered = manager
                .register_client("reframe", &redirect, &[])
                .await
                .map_err(|_| setup())?;
            let url = manager
                .get_authorization_url(&[])
                .await
                .map_err(|_| setup())?;
            Ok::<_, OutsideError>((manager, registered.client_id, issuer, url))
        })?;
        let state = state_of(&url).ok_or_else(setup)?;

        Ok(SignIn {
            url,
            id: config.id.clone(),
            manager,
            runtime,
            listener,
            client_id,
            issuer,
            state,
        })
    }

    /// Waits for the browser, exchanges the code and saves the token.
    /// The caller's `stop` ends the wait.
    pub fn finish(self, credentials: &dyn Credentials, stop: &Stop) -> Result<(), OutsideError> {
        let callback = self.wait_for_callback(stop)?;
        let token = self
            .runtime
            .block_on(self.manager.exchange_code_for_token_with_issuer(
                &callback.code,
                &self.state,
                callback.issuer.as_deref(),
            ))
            .map_err(|_| OutsideError::SignInFailed("the server did not give a token"))?;
        let stored =
            StoredCredentials::new(self.client_id, Some(token), Vec::new(), Some(now_secs()))
                .with_issuer(self.issuer);
        save_stored(credentials, &self.id, &stored)
            .map_err(|_| OutsideError::SignInFailed("the sign-in cannot be saved"))
    }

    fn wait_for_callback(&self, stop: &Stop) -> Result<Callback, OutsideError> {
        let deadline = Instant::now() + SIGN_IN_LIMIT;
        while Instant::now() < deadline {
            if stop.is_stopped() {
                return Err(OutsideError::Stopped);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(callback) = self.visit(stream)? {
                        return Ok(callback);
                    }
                }
                Err(_) => sleep(POLL),
            }
        }
        Err(OutsideError::SignInFailed("the sign-in took too long"))
    }

    /// Answers one browser visit. `Ok(None)` means it was not our callback.
    fn visit(&self, mut stream: TcpStream) -> Result<Option<Callback>, OutsideError> {
        // An accepted socket may inherit non-blocking mode from the listener.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(VISIT_LIMIT));
        let _ = stream.set_write_timeout(Some(VISIT_LIMIT));

        let head = read_head(&mut stream);
        let url = request_target(&head)
            .and_then(|target| Url::parse(&format!("http://127.0.0.1{target}")).ok());
        let Some(url) = url else {
            respond(&mut stream, "404 Not Found", "");
            return Ok(None);
        };
        let query = |key: &str| {
            url.query_pairs()
                .find(|(name, _)| name.as_ref() == key)
                .map(|(_, value)| value.into_owned())
        };
        let ours = url.path() == "/callback" && query("state").as_deref() == Some(&self.state);
        if !ours {
            respond(&mut stream, "404 Not Found", "");
            return Ok(None);
        }
        if query("error").is_some() {
            respond(&mut stream, "400 Bad Request", "");
            return Err(OutsideError::SignInFailed("the sign-in was refused"));
        }
        match query("code") {
            Some(code) if valid_code(&code) => {
                respond(&mut stream, "200 OK", DONE_PAGE);
                Ok(Some(Callback {
                    code,
                    issuer: query("iss"),
                }))
            }
            _ => {
                respond(&mut stream, "400 Bad Request", "");
                Err(OutsideError::SignInFailed("the browser sent no code"))
            }
        }
    }
}

/// The `state` value in the authorization page the user opens.
fn state_of(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(name, _)| name.as_ref() == "state")
        .map(|(_, value)| value.into_owned())
}

/// Reads the request head, up to the blank line and `MAX_REQUEST` bytes.
fn read_head(stream: &mut TcpStream) -> Vec<u8> {
    let mut head = Vec::new();
    let mut chunk = [0_u8; 1024];
    while head.len() < MAX_REQUEST && !head.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(count) => head.extend_from_slice(&chunk[..count]),
        }
    }
    head.truncate(MAX_REQUEST);
    head
}

/// The path and query of a `GET` request line.
fn request_target(head: &[u8]) -> Option<String> {
    let line = head.split(|byte| *byte == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut parts = line.split(' ');
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    target.starts_with('/').then(|| target.to_owned())
}

/// Some providers put a slash or an equals sign in their codes; RFC 6749 allows all of this.
fn valid_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= MAX_CODE
        && code.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Sends a short answer and closes. Write errors do not matter to us.
fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nReferrer-Policy: no-referrer\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_target_reads_a_get_path() {
        let head = b"GET /callback?code=abc&state=s HTTP/1.1\r\nHost: localhost\r\n\r\n";
        assert_eq!(
            request_target(head).as_deref(),
            Some("/callback?code=abc&state=s")
        );
    }

    #[test]
    fn request_target_refuses_other_methods_and_absolute_targets() {
        assert_eq!(request_target(b"POST /callback HTTP/1.1\r\n\r\n"), None);
        assert_eq!(
            request_target(b"GET http://evil.example/ HTTP/1.1\r\n\r\n"),
            None
        );
    }

    #[test]
    fn a_code_is_short_and_has_no_blanks() {
        assert!(valid_code("abc-DEF_123.~"));
        assert!(!valid_code(""));
        assert!(!valid_code("a b"));
        assert!(valid_code("4/0Ab-c_d="), "as Google writes them");
        assert!(!valid_code("a\nb"));
        assert!(!valid_code(&"x".repeat(MAX_CODE + 1)));
    }

    #[test]
    fn state_of_reads_the_state_parameter() {
        assert_eq!(
            state_of("https://auth.example/authorize?client_id=c&state=xyz").as_deref(),
            Some("xyz")
        );
        assert_eq!(state_of("https://auth.example/authorize?client_id=c"), None);
    }
}
