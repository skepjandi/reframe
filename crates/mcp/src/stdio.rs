//! `reframe mcp`: a project without the app, over standard input and output.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use reframe_session::error::AppError;
use reframe_session::state::EditorState;
use reframe_tools::desk::Desk;
use reframe_tools::policy::{Mode, Policy};
use rmcp::service::ServiceExt;

use crate::Server;

/// An edit is saved when nothing happened for so long.
const QUIET: Duration = Duration::from_millis(500);
const TICK: Duration = Duration::from_millis(50);

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error(transparent)]
    Project(#[from] AppError),
    #[error("this project holds {0} edits of a session that crashed; run `reframe recover` first")]
    Recover(usize),
    #[error("the connection could not be set up: {0}")]
    Connection(String),
}

/// Opens the project in `folder` and serves it until the client hangs up. The project is locked
/// meanwhile, so the app cannot open it for writing.
pub fn serve_folder(folder: &Path, mode: Mode) -> Result<(), ServeError> {
    let mut state = EditorState::new();
    let summary = state.open_project(folder, false)?;
    if summary.recoverable_ops > 0 {
        return Err(ServeError::Recover(summary.recoverable_ops));
    }
    // Nobody sits here to answer. Exports go into the project, so they need no question.
    let policy = Policy::alone(mode, ["export"]);
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("MCP client", policy);
    let server = Server::new(caller, |tool| {
        !matches!(tool.name, "ask_user" | "show_user")
    });
    let (over, ended) = mpsc::channel();
    let connection = std::thread::Builder::new().name("mcp".to_owned());
    let connection = connection.spawn(move || {
        let _ = over.send(talk(server));
    });
    connection.map_err(|error| ServeError::Connection(error.to_string()))?;
    let result = attend(&mut state, &mut desk, &ended);
    if state.is_dirty() {
        state.save_project()?;
    }
    result
}

/// Serves calls until the connection ends, and saves in quiet moments.
fn attend(
    state: &mut EditorState,
    desk: &mut Desk,
    ended: &mpsc::Receiver<Result<(), ServeError>>,
) -> Result<(), ServeError> {
    let (mut seen, mut since) = (state.revision(), Instant::now());
    loop {
        desk.wait(state, TICK);
        state.poll();
        if state.revision() != seen {
            (seen, since) = (state.revision(), Instant::now());
        }
        if state.is_dirty() && !desk.is_busy() && since.elapsed() > QUIET {
            state.save_project()?;
            seen = state.revision();
        }
        match ended.try_recv() {
            Ok(result) => return result,
            Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}

fn talk(server: Server) -> Result<(), ServeError> {
    let failed = |error: String| ServeError::Connection(error);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let runtime = runtime.map_err(|error| failed(error.to_string()))?;
    let result = runtime.block_on(async {
        let running = server.serve(rmcp::transport::stdio()).await;
        let running = running.map_err(|error| failed(error.to_string()))?;
        let ended = running.waiting().await;
        ended.map(|_| ()).map_err(|error| failed(error.to_string()))
    });
    // Reading standard input cannot be interrupted, and the program ends anyway.
    runtime.shutdown_background();
    result
}
