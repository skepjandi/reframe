//! HTTPS for the adapters: one request, one connection, cancellable at any moment.

use std::io::Read as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;
use ureq::http::{HeaderValue, Request as HttpRequest};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use super::{ApiKey, Cancel, Endpoint, Hooked, MAX_ANSWER_BYTES, ModelError, Result};

const USER_AGENT: &str = concat!("reframe/", env!("CARGO_PKG_VERSION"));
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest silence before the first byte and between two reads. Models think for minutes, but
/// providers send keep-alives meanwhile.
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_ERROR_BYTES: u64 = 64 * 1024;

/// What went to providers and came back since the program started, in bytes, helpers and repeated
/// attempts included.
static TRAFFIC: AtomicU64 = AtomicU64::new(0);

pub fn traffic() -> u64 {
    TRAFFIC.load(Ordering::Relaxed)
}

/// Bytes that arrive over time.
pub(crate) trait Source {
    /// Fills part of `buffer`; 0 means the end.
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize>;
}

/// The key in the header a provider wants it in.
#[derive(Clone)]
pub(crate) enum Auth<'a> {
    None,
    Bearer(&'a ApiKey),
    Header(&'static str, &'a ApiKey),
    /// `Authorization` with another word than `Bearer` before the key.
    Word(&'static str, &'a ApiKey),
}

/// One request. `body: None` sends a GET.
#[derive(Clone)]
pub(crate) struct Call<'a> {
    pub endpoint: &'a Endpoint,
    pub path: &'a str,
    pub auth: Auth<'a>,
    pub headers: &'a [(&'static str, &'a str)],
    pub body: Option<Vec<u8>>,
}

/// A successful response.
pub(crate) struct Reply {
    reader: ureq::BodyReader<'static>,
    left: u64,
    cancel: Cancel,
    /// Shuts the connection down while the answer is read.
    _closes: Hooked,
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reply(..)")
    }
}

/// What a provider's error body means, given the status. `None` leaves it to the status alone.
pub(crate) type Explain = fn(u16, &Value) -> Option<ModelError>;

/// Sends `call`. Anything but a success becomes an error; its body is read only by `explain`.
pub(crate) fn send(call: Call<'_>, cancel: &Cancel, explain: Explain) -> Result<Reply> {
    send_within(call, cancel, explain, IDLE_TIMEOUT)
}

pub(crate) fn send_within(
    call: Call<'_>,
    cancel: &Cancel,
    explain: Explain,
    idle: Duration,
) -> Result<Reply> {
    let method = if call.body.is_some() { "POST" } else { "GET" };
    send_as(method, call, cancel, explain, idle)
}

pub(crate) fn send_as(
    method: &str,
    call: Call<'_>,
    cancel: &Cancel,
    explain: Explain,
    idle: Duration,
) -> Result<Reply> {
    if cancel.is_cancelled() {
        return Err(ModelError::Cancelled);
    }
    let agent = agent(call.endpoint.is_encrypted(), idle);
    let closer = agent.clone();
    let closes = cancel.on_cancel(move || closer.shutdown());

    let request = build(method, &call)?;
    let response = match call.body {
        Some(body) => {
            TRAFFIC.fetch_add(body.len() as u64, Ordering::Relaxed);
            agent.run(request.map(|()| body))
        }
        None => agent.run(request),
    };
    let response = response.map_err(|_| stopped_or(cancel, ModelError::Network))?;

    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.trim().parse::<f64>().ok())
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
    let mut reply = Reply {
        reader: response.into_body().into_reader(),
        left: MAX_ANSWER_BYTES,
        cancel: cancel.clone(),
        _closes: closes,
    };
    match status {
        200..=299 => Ok(reply),
        // Following it could hand the key to another host.
        300..=399 => Err(ModelError::Address("the server points to another address")),
        _ => {
            reply.left = MAX_ERROR_BYTES;
            let body = reply.json().unwrap_or(Value::Null);
            Err(explain(status, &body)
                .map(|error| match error {
                    ModelError::RateLimited { retry_after: None } => {
                        ModelError::RateLimited { retry_after }
                    }
                    other => other,
                })
                .unwrap_or_else(|| ModelError::from_status(status, retry_after)))
        }
    }
}

fn stopped_or(cancel: &Cancel, error: ModelError) -> ModelError {
    if cancel.is_cancelled() {
        ModelError::Cancelled
    } else {
        error
    }
}

/// Whom the system trusts.
#[cfg(not(target_os = "android"))]
fn trusted() -> RootCerts {
    RootCerts::PlatformVerifier
}

/// Android's verifier can only be reached through a Java library of its own, and panics without it.
/// The certificates it goes by are files that every app can read.
#[cfg(target_os = "android")]
fn trusted() -> RootCerts {
    use std::sync::OnceLock;
    use ureq::tls::Certificate;
    static SYSTEM: OnceLock<Arc<Vec<Certificate<'static>>>> = OnceLock::new();
    let certificates = SYSTEM.get_or_init(|| {
        // Newer systems update them as a module, in the first folder.
        let folders = [
            "/apex/com.android.conscrypt/cacerts",
            "/system/etc/security/cacerts",
        ];
        let read = |folder: &str| -> Vec<Certificate<'static>> {
            let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let contents = files.filter_map(|file| std::fs::read(file.path()).ok());
            contents
                .filter_map(|pem| Certificate::from_pem(&pem).ok())
                .collect()
        };
        let found = folders
            .into_iter()
            .map(read)
            .find(|found| !found.is_empty());
        Arc::new(found.unwrap_or_default())
    });
    RootCerts::Specific(Arc::clone(certificates))
}

/// Follows no redirects.
pub(super) fn agent(encrypted: bool, idle: Duration) -> ureq::Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(trusted())
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    let mut config = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(encrypted)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(idle))
        .timeout_per_read(Some(idle))
        .user_agent(USER_AGENT);
    if !encrypted {
        // A server on the user's own network is reached directly.
        config = config.proxy(None);
    }
    config.build().new_agent()
}

fn build(method: &str, call: &Call<'_>) -> Result<HttpRequest<()>> {
    let mut request = HttpRequest::builder()
        .method(method)
        .uri(call.endpoint.url(call.path));
    let typed = call.headers.iter().any(|(name, _)| *name == "content-type");
    if call.body.is_some() && !typed {
        request = request.header("content-type", "application/json");
    }
    for (name, value) in call.headers {
        request = request.header(*name, *value);
    }
    match &call.auth {
        Auth::None => {}
        Auth::Bearer(key) => request = request.header("authorization", worded("Bearer", key)?),
        Auth::Word(word, key) => request = request.header("authorization", worded(word, key)?),
        Auth::Header(name, key) => request = request.header(*name, secret(key.expose())?),
    }
    request
        .body(())
        .map_err(|_| ModelError::Address("it is not a web address"))
}

fn worded(word: &str, key: &ApiKey) -> Result<HeaderValue> {
    secret(&zeroize::Zeroizing::new(format!("{word} {}", key.expose())))
}

/// A header value that no log prints.
fn secret(text: &str) -> Result<HeaderValue> {
    let mut value = HeaderValue::from_str(text).map_err(|_| ModelError::BadKey)?;
    value.set_sensitive(true);
    Ok(value)
}

impl Reply {
    /// Lets the body have so many bytes instead of what an answer in words may have.
    pub fn up_to(mut self, bytes: u64) -> Reply {
        self.left = bytes;
        self
    }

    /// The whole body as JSON.
    pub fn json(&mut self) -> Result<Value> {
        let bytes = self.bytes()?;
        serde_json::from_slice(&bytes).map_err(|_| ModelError::Protocol("it is not JSON"))
    }

    /// The whole body.
    pub fn bytes(&mut self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut chunk = [0; 16 * 1024];
        loop {
            match self.read(&mut chunk)? {
                0 => break,
                n => bytes.extend_from_slice(&chunk[..n]),
            }
        }
        Ok(bytes)
    }
}

impl Source for Reply {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }
        let n = self
            .reader
            .read(buffer)
            .map_err(|_| stopped_or(&self.cancel, ModelError::Interrupted))?;
        if self.cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }
        TRAFFIC.fetch_add(n as u64, Ordering::Relaxed);
        self.left = self
            .left
            .checked_sub(n as u64)
            .ok_or(ModelError::TooLarge("the whole answer"))?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::testing::{Script, Server};
    use super::*;

    fn call<'a>(endpoint: &'a Endpoint, key: &'a ApiKey) -> Call<'a> {
        Call {
            endpoint,
            path: "/chat",
            auth: Auth::Bearer(key),
            headers: &[("x-extra", "1")],
            body: Some(b"{}".to_vec()),
        }
    }

    fn no_opinion(_: u16, _: &Value) -> Option<ModelError> {
        None
    }

    fn key() -> ApiKey {
        ApiKey::new("sk-very-secret").unwrap()
    }

    #[test]
    fn a_request_carries_the_key_only_in_its_header() {
        let server = Server::start(vec![Script::json(200, r#"{"ok":true}"#)]);
        let endpoint = server.endpoint();
        let mut reply = send(call(&endpoint, &key()), &Cancel::new(), no_opinion).unwrap();
        assert_eq!(reply.json().unwrap()["ok"], true);
        let request = &server.requests()[0];
        assert!(request.head.starts_with("POST /v1/chat HTTP/1.1"));
        assert_eq!(
            request.header("authorization"),
            Some("Bearer sk-very-secret")
        );
        assert_eq!(request.header("x-extra"), Some("1"));
        assert_eq!(request.body, "{}");
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let target = Server::start(vec![Script::json(200, "{}")]);
        let location = format!("location: {}", target.endpoint().url("/steal"));
        let server = Server::start(vec![Script::json(302, "{}").header(&location)]);
        let error = send(call(&server.endpoint(), &key()), &Cancel::new(), no_opinion).unwrap_err();
        assert!(matches!(error, ModelError::Address(_)));
        assert!(target.requests().is_empty());
    }

    #[test]
    fn statuses_become_typed_errors_without_any_text_from_the_server() {
        for (status, expected) in [
            (401, ModelError::BadKey),
            (402, ModelError::NoCredit),
            (404, ModelError::UnknownModel),
            (400, ModelError::BadRequest),
            (503, ModelError::Overloaded),
            (529, ModelError::Overloaded),
        ] {
            let body = r#"{"error":"sk-very-secret leaked"}"#;
            let server = Server::start(vec![Script::json(status, body)]);
            let error =
                send(call(&server.endpoint(), &key()), &Cancel::new(), no_opinion).unwrap_err();
            assert_eq!(error, expected);
            assert!(!format!("{error} {error:?}").contains("secret"));
        }
        let limited = Script::json(429, "{}").header("retry-after: 7");
        let server = Server::start(vec![limited]);
        let error = send(call(&server.endpoint(), &key()), &Cancel::new(), no_opinion).unwrap_err();
        let retry_after = Some(Duration::from_secs(7));
        assert_eq!(error, ModelError::RateLimited { retry_after });
    }

    #[test]
    fn cancelling_interrupts_a_silent_server_and_a_stalled_body() {
        let stalled = Script::stream(&["data: 1\n\n"]).and_hold();
        for script in [Script::silent(), stalled] {
            let server = Server::start(vec![script]);
            let cancel = Cancel::new();
            let other = cancel.clone();
            let endpoint = server.endpoint();
            let start = Instant::now();
            let worker = std::thread::spawn(move || {
                let mut reply = send(call(&endpoint, &key()), &other, no_opinion)?;
                let mut buffer = [0; 64];
                loop {
                    if reply.read(&mut buffer)? == 0 {
                        return Ok(());
                    }
                }
            });
            std::thread::sleep(Duration::from_millis(200));
            cancel.cancel();
            assert_eq!(worker.join().unwrap(), Err(ModelError::Cancelled));
            assert!(start.elapsed() < Duration::from_secs(5));
        }
        let used = Cancel::new();
        used.cancel();
        let server = Server::start(vec![Script::json(200, "{}")]);
        let error = send(call(&server.endpoint(), &key()), &used, no_opinion).unwrap_err();
        assert_eq!(error, ModelError::Cancelled);
        assert!(server.requests().is_empty());
    }

    #[test]
    fn silence_ends_a_stream_and_a_closed_port_is_a_network_error() {
        let server = Server::start(vec![Script::stream(&["x"]).and_hold()]);
        let idle = Duration::from_millis(300);
        let endpoint = server.endpoint();
        let mut reply =
            send_within(call(&endpoint, &key()), &Cancel::new(), no_opinion, idle).unwrap();
        let mut buffer = [0; 8];
        assert_eq!(reply.read(&mut buffer), Ok(1));
        assert_eq!(reply.read(&mut buffer), Err(ModelError::Interrupted));

        let closed = Endpoint::parse("http://127.0.0.1:1/v1").unwrap();
        let error = send(call(&closed, &key()), &Cancel::new(), no_opinion).unwrap_err();
        assert_eq!(error, ModelError::Network);
    }
}
