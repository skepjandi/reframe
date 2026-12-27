//! The project that is open in the app, for programs on this computer. Off until the user turns it
//! on. Loopback only, with a token, and closed to web pages.

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{AUTHORIZATION, HOST, ORIGIN, WWW_AUTHENTICATE};
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use reframe_tools::desk::Caller;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, oneshot};

use crate::{Extra, RunningTurn, Server, Token};

pub const PATH: &str = "/mcp";
/// The first choice, so that a client's configuration stays right. Another one if it is taken.
const PORT: u16 = 47_823;
const MAX_BODY: usize = 2 << 20;
const MAX_CONNECTIONS: usize = 32;
const HEADER_TIME: Duration = Duration::from_secs(10);

type Body = http_body_util::combinators::BoxBody<Bytes, Infallible>;
type Service = StreamableHttpService<Server, LocalSessionManager>;

#[derive(Debug, thiserror::Error)]
pub enum LiveError {
    #[error("no port could be opened on this computer: {0}")]
    Port(String),
}

fn with(server: Server, extra: Option<&Arc<dyn Extra>>) -> Server {
    match extra {
        Some(extra) => server.with_extra(Arc::clone(extra)),
        None => server,
    }
}

/// Listens until it is dropped.
pub struct Live {
    address: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
}

impl Live {
    pub fn start(
        caller: &Caller,
        token: &Token,
        extra: Option<&Arc<dyn Extra>>,
    ) -> Result<Live, LiveError> {
        // Whoever connects is one agent to the user. Turns have names, so calls need no session.
        let server = || with(Server::new(caller.clone(), |_| true), extra);
        Live::on(PORT, server(), token).or_else(|_| Live::on(0, server(), token))
    }

    /// For an agent that works in the app's chat: it can do something only while `turn` runs, and
    /// all of it belongs to that turn.
    pub fn for_chat(
        caller: &Caller,
        token: &Token,
        turn: &RunningTurn,
        extra: Option<&Arc<dyn Extra>>,
    ) -> Result<Live, LiveError> {
        let server = Server::for_chat(caller.clone(), turn.clone(), |_| true);
        Live::on(0, with(server, extra), token)
    }

    fn on(port: u16, server: Server, token: &Token) -> Result<Live, LiveError> {
        let (told, address) = mpsc::channel();
        let (stop, stopped) = oneshot::channel();
        let secret = token.clone();
        let thread = std::thread::Builder::new().name("mcp-http".to_owned());
        let spawned = thread.spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let runtime = match runtime {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = told.send(Err(error.to_string()));
                    return;
                }
            };
            runtime.block_on(async {
                match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
                    Ok(listener) => {
                        let _ = told.send(listener.local_addr().map_err(|e| e.to_string()));
                        listen(listener, server, secret, stopped).await;
                    }
                    Err(error) => {
                        let _ = told.send(Err(error.to_string()));
                    }
                }
            });
            runtime.shutdown_background();
        });
        let address = spawned.map_err(|error| error.to_string()).and_then(|_| {
            address
                .recv()
                .unwrap_or_else(|_| Err("it stopped at once".to_owned()))
        });
        Ok(Live {
            address: address.map_err(LiveError::Port)?,
            stop: Some(stop),
        })
    }

    /// Where a client connects to.
    pub fn url(&self) -> String {
        format!("http://{}{PATH}", self.address)
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

async fn listen(
    listener: TcpListener,
    server: Server,
    token: Token,
    mut stopped: oneshot::Receiver<()>,
) {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation()
        .with_max_request_body_bytes(MAX_BODY);
    let ending = config.cancellation_token.clone();
    let service: Service =
        StreamableHttpService::new(move || Ok(server.clone()), Arc::default(), config);
    let token = Arc::new(token);
    let places = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let stream = tokio::select! {
            _ = &mut stopped => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, from)) if from.ip().is_loopback() => stream,
                Ok(_) => continue,
                Err(_) => {
                    // Out of files, for example. Trying again at once would only burn power.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let Ok(place) = Arc::clone(&places).try_acquire_owned() else {
            continue;
        };
        let (service, token) = (service.clone(), Arc::clone(&token));
        tokio::spawn(async move {
            let answer = service_fn(move |request| {
                let (service, token) = (service.clone(), Arc::clone(&token));
                async move { Ok::<_, Infallible>(answer(&service, &token, request).await) }
            });
            let mut http = hyper::server::conn::http1::Builder::new();
            http.timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIME);
            let _ = http.serve_connection(TokioIo::new(stream), answer).await;
            drop(place);
        });
    }
    ending.cancel();
}

/// Checks a request before a word of it is read.
async fn answer(service: &Service, token: &Token, request: Request<Incoming>) -> Response<Body> {
    // A browser says where a page comes from. No page has business here.
    if request.headers().contains_key(ORIGIN) {
        return refusal(StatusCode::FORBIDDEN);
    }
    // A name that an attacker points at this computer is still their name.
    let host = request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok());
    if !host.is_some_and(is_local) {
        return refusal(StatusCode::FORBIDDEN);
    }
    if request.uri().path() != PATH {
        return refusal(StatusCode::NOT_FOUND);
    }
    let given = request.headers().get(AUTHORIZATION);
    let given = given.and_then(|value| value.to_str().ok());
    let given = given.and_then(|value| value.strip_prefix("Bearer "));
    if !given.is_some_and(|given| token.matches(given)) {
        return refusal(StatusCode::UNAUTHORIZED);
    }
    service.handle(request).await
}

fn is_local(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(name, port)| {
        if port.bytes().all(|b| b.is_ascii_digit()) {
            name
        } else {
            host
        }
    });
    matches!(name, "127.0.0.1" | "localhost")
}

fn refusal(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Full::default().boxed());
    *response.status_mut() = status;
    if status == StatusCode::UNAUTHORIZED {
        let ask = hyper::header::HeaderValue::from_static("Bearer");
        response.headers_mut().insert(WWW_AUTHENTICATE, ask);
    }
    response
}
