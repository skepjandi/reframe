//! One open connection to a server. The MCP session lives on a worker
//! thread with its own runtime, so the public calls stay blocking.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, JsonObject};
use rmcp::service::ServiceError;
use rmcp::transport::AuthClient;
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};

use crate::client::{self, Session, sign_in_needed};
use crate::config::{Place, ServerConfig, check_program, parse_address};
use crate::credentials::{Credentials, Store};
use crate::error::OutsideError;
use crate::limits::{CALL_LIMIT, CONNECT_LIMIT, MAX_MESSAGE_BYTES, POLL};
use crate::stop::Stop;
use crate::tool::{Outcome, OutsideTool, outcome_from, tools_from};
use crate::transport::{authorization_manager, http_client};

/// How long the worker waits for the server to close after a stop.
const QUIT_LIMIT: Duration = Duration::from_secs(1);

/// An open session with one server. Dropping it ends the session and,
/// for a program, the child process.
pub struct Connection {
    jobs: Option<UnboundedSender<Job>>,
    closing: Stop,
}

enum Job {
    List {
        stop: Stop,
        reply: Sender<Result<Vec<OutsideTool>, OutsideError>>,
    },
    Call {
        name: String,
        arguments: JsonObject,
        stop: Stop,
        reply: Sender<Result<Outcome, OutsideError>>,
    },
}

impl Connection {
    /// Connects to the server. The caller's `stop` ends the attempt early.
    pub fn open(
        config: &ServerConfig,
        credentials: Arc<dyn Credentials>,
        stop: &Stop,
    ) -> Result<Connection, OutsideError> {
        match &config.place {
            Place::Remote { address } => {
                parse_address(address)?;
            }
            Place::Program {
                program,
                environment,
                ..
            } => check_program(program, environment)?,
        }

        let place = config.place.clone();
        let id = config.id.clone();
        let closing = Stop::default();
        let (jobs, receiver) = unbounded_channel();
        let (ready, answer) = channel();
        // The worker is detached. The connection stops it when dropped, so
        // no join is needed.
        {
            let closing = closing.clone();
            let caller = stop.clone();
            std::thread::Builder::new()
                .name("reframe-outside".to_owned())
                .spawn(move || {
                    work(place, id, credentials, caller, closing, receiver, ready);
                })
                .map_err(|_| OutsideError::Start)?;
        }

        // On an error the connection drops here and stops the worker.
        let connection = Connection {
            jobs: Some(jobs),
            closing,
        };
        wait_for(&answer, stop)?;
        Ok(connection)
    }

    /// Lists the server's tools.
    pub fn tools(&self, stop: &Stop) -> Result<Vec<OutsideTool>, OutsideError> {
        let (reply, answer) = channel();
        self.send(Job::List {
            stop: stop.clone(),
            reply,
        })?;
        wait_for(&answer, stop)
    }

    /// Calls one tool. `arguments` must be a JSON object, or null for none.
    pub fn call(&self, tool: &str, arguments: Value, stop: &Stop) -> Result<Outcome, OutsideError> {
        let arguments = match arguments {
            Value::Null => JsonObject::new(),
            Value::Object(map) => map,
            _ => return Err(OutsideError::Protocol("arguments must be an object")),
        };
        let (reply, answer) = channel();
        self.send(Job::Call {
            name: tool.to_owned(),
            arguments,
            stop: stop.clone(),
            reply,
        })?;
        wait_for(&answer, stop)
    }

    fn send(&self, job: Job) -> Result<(), OutsideError> {
        self.jobs
            .as_ref()
            .ok_or(OutsideError::Unreachable)?
            .send(job)
            .map_err(|_| OutsideError::Unreachable)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Dropping runs on the UI thread, so it never waits. Stopping and
        // dropping the sender let the worker finish on its own.
        self.closing.stop();
        self.jobs.take();
    }
}

/// Waits for the worker's answer. Checks the caller's `stop` between waits.
fn wait_for<T>(answer: &Receiver<Result<T, OutsideError>>, stop: &Stop) -> Result<T, OutsideError> {
    loop {
        match answer.recv_timeout(POLL) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Timeout) => {
                if stop.is_stopped() {
                    return Err(OutsideError::Stopped);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Err(OutsideError::Unreachable),
        }
    }
}

fn work(
    place: Place,
    id: String,
    credentials: Arc<dyn Credentials>,
    caller: Stop,
    closing: Stop,
    mut jobs: UnboundedReceiver<Job>,
    ready: Sender<Result<(), OutsideError>>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            let _ = ready.send(Err(OutsideError::Start));
            return;
        }
    };

    runtime.block_on(async {
        let connected = until_stopped(
            timeout(CONNECT_LIMIT, connect(place, id, credentials)),
            &[&closing, &caller],
        )
        .await;
        let session = match connected {
            None => {
                let _ = ready.send(Err(OutsideError::Stopped));
                return;
            }
            Some(Err(_elapsed)) => {
                let _ = ready.send(Err(OutsideError::Unreachable));
                return;
            }
            Some(Ok(Err(error))) => {
                let _ = ready.send(Err(error));
                return;
            }
            Some(Ok(Ok(session))) => session,
        };
        let _ = ready.send(Ok(()));

        let mut known = BTreeSet::new();
        while let Some(job) = jobs.recv().await {
            if closing.is_stopped() {
                break;
            }
            match job {
                Job::List { stop, reply } => {
                    let result = list(&session, &closing, &stop, &mut known).await;
                    let _ = reply.send(result);
                }
                Job::Call {
                    name,
                    arguments,
                    stop,
                    reply,
                } => {
                    let result = call(&session, &closing, &stop, &mut known, name, arguments).await;
                    let _ = reply.send(result);
                }
            }
        }
        let _ = timeout(QUIT_LIMIT, session.cancel()).await;
    });
}

async fn connect(
    place: Place,
    id: String,
    credentials: Arc<dyn Credentials>,
) -> Result<Session, OutsideError> {
    match place {
        Place::Remote { address } => {
            let url = parse_address(&address)?;
            let http = http_client()?;
            let mut manager = authorization_manager(&url)
                .await
                .map_err(|_| OutsideError::Unreachable)?;
            manager.set_credential_store(Store::new(id, credentials));
            let has_token = manager
                .initialize_from_store()
                .await
                .map_err(|_| OutsideError::SignInNeeded)?;
            let mut config = StreamableHttpClientTransportConfig::with_uri(url.as_str());
            config.max_sse_event_size = MAX_MESSAGE_BYTES;
            config.max_json_response_size = MAX_MESSAGE_BYTES;
            if has_token {
                // The stored token is attached and refreshed by the auth client.
                let transport = StreamableHttpClientTransport::with_client(
                    AuthClient::new(http, manager),
                    config,
                );
                client::serve(transport).await
            } else {
                let transport = StreamableHttpClientTransport::with_client(http, config);
                client::serve(transport).await
            }
        }
        Place::Program {
            program,
            arguments,
            environment,
        } => serve_program(&program, &arguments, &environment).await,
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
async fn serve_program(
    program: &str,
    arguments: &[String],
    environment: &BTreeMap<String, String>,
) -> Result<Session, OutsideError> {
    let child = crate::transport::spawn_program(program, arguments, environment)?;
    client::serve(child).await
}

#[cfg(any(target_os = "android", target_os = "ios"))]
async fn serve_program(
    _program: &str,
    _arguments: &[String],
    _environment: &BTreeMap<String, String>,
) -> Result<Session, OutsideError> {
    Err(OutsideError::NotOnThisDevice)
}

/// Runs `future` until it finishes, or returns `None` once a stop is set.
async fn until_stopped<F: Future>(future: F, stops: &[&Stop]) -> Option<F::Output> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            output = &mut future => return Some(output),
            () = sleep(POLL) => {
                if stops.iter().any(|stop| stop.is_stopped()) {
                    return None;
                }
            }
        }
    }
}

/// Runs one request under the time limit and the stops.
async fn run<T>(
    stops: &[&Stop],
    request: impl Future<Output = Result<T, ServiceError>>,
) -> Result<T, OutsideError> {
    match until_stopped(timeout(CALL_LIMIT, request), stops).await {
        None => Err(OutsideError::Stopped),
        Some(Err(_elapsed)) => Err(OutsideError::TooSlow),
        Some(Ok(Err(error))) => Err(map_service(error)),
        Some(Ok(Ok(value))) => Ok(value),
    }
}

async fn list(
    session: &Session,
    closing: &Stop,
    stop: &Stop,
    known: &mut BTreeSet<String>,
) -> Result<Vec<OutsideTool>, OutsideError> {
    let listed = run(&[closing, stop], session.list_all_tools()).await?;
    let tools = tools_from(listed)?;
    *known = tools.iter().map(|tool| tool.name.clone()).collect();
    Ok(tools)
}

async fn call(
    session: &Session,
    closing: &Stop,
    stop: &Stop,
    known: &mut BTreeSet<String>,
    name: String,
    arguments: JsonObject,
) -> Result<Outcome, OutsideError> {
    // A tool added after the last list is found by one relist.
    if !known.contains(&name) {
        list(session, closing, stop, known).await?;
        if !known.contains(&name) {
            return Err(OutsideError::UnknownTool);
        }
    }
    let params = CallToolRequestParams::new(name).with_arguments(arguments);
    let result = run(&[closing, stop], session.call_tool(params)).await?;
    outcome_from(result)
}

fn map_service(error: ServiceError) -> OutsideError {
    match error {
        ServiceError::TransportSend(error) if sign_in_needed(&error) => OutsideError::SignInNeeded,
        ServiceError::TransportSend(_) | ServiceError::TransportClosed => OutsideError::Unreachable,
        ServiceError::Timeout { .. } => OutsideError::TooSlow,
        ServiceError::Cancelled { .. } => OutsideError::Stopped,
        ServiceError::ResponseTooLarge { .. } | ServiceError::ListPaginationExceeded { .. } => {
            OutsideError::TooLarge("the server's answer")
        }
        ServiceError::McpError(_)
        | ServiceError::UnexpectedResponse
        | ServiceError::ResponseDecode { .. } => {
            OutsideError::Protocol("the server sent a bad answer")
        }
        _ => OutsideError::Protocol("the server sent a bad answer"),
    }
}
