//! `reframe mcp`: a project without the app, over standard input and output.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;

use reframe_session::error::AppError;
use reframe_session::state::EditorState;
use reframe_tools::desk::Desk;
use reframe_tools::policy::{Mode, Policy};
use rmcp::service::ServiceExt;

use crate::Server;

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error(transparent)]
    Project(#[from] AppError),
    #[error("this project holds {0} edits of a session that crashed; run `reframe recover` first")]
    Recover(usize),
    #[error("the connection could not be set up: {0}")]
    Connection(String),
}

/// Folders of the user's own, outside of the project.
#[derive(Debug, Clone, Default)]
pub struct Folders {
    /// The settings folder of the app: on-device models, brand kits, templates, library folders.
    pub settings: Option<PathBuf>,
    /// On-device models that are somewhere else.
    pub models: Option<PathBuf>,
}

/// Opens the project in `folder` and serves it until the client hangs up. The project is locked
/// meanwhile, so the app cannot open it for writing.
pub fn serve_folder(folder: &Path, mode: Mode, own: Folders) -> Result<(), ServeError> {
    let mut state = EditorState::new();
    let summary = state.open_project(folder, false)?;
    if summary.recoverable_ops > 0 {
        return Err(ServeError::Recover(summary.recoverable_ops));
    }
    // After the project, so that it does not become a recent one of the app.
    state.set_config_dir(own.settings);
    if let Some(models) = own.models {
        state.set_models_dir(models);
    }
    // Nobody sits here to answer. Exports go into the project, so they need no question.
    let policy = Policy::alone(mode, ["export"]);
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("MCP client", policy);
    let server = Server::new(caller, |tool| {
        !matches!(tool.name, "ask_user" | "offer_versions" | "show_user")
    });
    let (over, ended) = mpsc::channel();
    let connection = std::thread::Builder::new().name("mcp".to_owned());
    let connection = connection.spawn(move || {
        let _ = over.send(talk(server));
    });
    connection.map_err(|error| ServeError::Connection(error.to_string()))?;
    let mut result = Ok(());
    let over = || match ended.try_recv() {
        Ok(how) => {
            result = how;
            true
        }
        Err(mpsc::TryRecvError::Disconnected) => true,
        Err(mpsc::TryRecvError::Empty) => false,
    };
    desk.attend(&mut state, over)?;
    result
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
