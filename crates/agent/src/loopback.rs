//! The return of a browser sign-in: a port on this computer that waits for one visit carrying the
//! secret of this attempt, and the random values of OAuth with PKCE.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::model::{Cancel, ModelError, Result};

/// The user reads, signs up, perhaps pays. Then the port closes.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
const MAX_REQUEST: usize = 8 * 1024;
const DONE: &str = "<!doctype html><meta charset=utf-8><title>reframe</title><body style=\"font:16px sans-serif;margin:3em\">You can go back to reframe now.";

/// 32 random bytes as text.
pub(crate) fn random() -> Result<String> {
    let mut bytes = Zeroizing::new([0_u8; 32]);
    getrandom::fill(&mut *bytes).map_err(|_| ModelError::Network)?;
    Ok(URL_SAFE_NO_PAD.encode(*bytes))
}

/// The PKCE challenge of a verifier (method `S256`).
pub(crate) fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub(crate) struct Loopback {
    listener: TcpListener,
    port: u16,
}

impl Loopback {
    pub(crate) fn open() -> Result<Loopback> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0));
        let listener = listener.map_err(|_| ModelError::Network)?;
        listener
            .set_nonblocking(true)
            .map_err(|_| ModelError::Network)?;
        let port = listener
            .local_addr()
            .map_err(|_| ModelError::Network)?
            .port();
        Ok(Loopback { listener, port })
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// Waits until a visit's path and query mean something to `accept`; every other visit sees
    /// nothing and changes nothing. Blocks.
    pub(crate) fn wait<T>(&self, cancel: &Cancel, accept: impl Fn(&str) -> Option<T>) -> Result<T> {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if cancel.is_cancelled() {
                return Err(ModelError::Cancelled);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(found) = visit(stream, &accept) {
                        return Ok(found);
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        Err(ModelError::Cancelled)
    }
}

fn visit<T>(mut stream: TcpStream, accept: &impl Fn(&str) -> Option<T>) -> Option<T> {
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
    let found = line
        .strip_prefix("GET ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(accept);
    let (status, page) = if found.is_some() {
        ("200 OK", DONE)
    } else {
        ("404 Not Found", "")
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    found
}

#[cfg(test)]
pub(crate) fn browse(port: u16, target: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    write!(stream, "GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}
