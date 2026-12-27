//! The tools of `reframe-tools` for programs that speak the Model Context Protocol: Claude Code,
//! Codex, Cursor and others. Same tools, same permissions, same undo as the agent in the app.
//!
//! [`serve_folder`] opens a project itself and talks over standard input and output, without a
//! port. [`Live`] lets programs on this computer into the project that is open in the app, and gives
//! an agent that works in the app's own chat a door of its own.

mod http;
mod server;
mod stdio;
mod token;

pub use http::{Live, LiveError};
pub use server::{Extra, Outcome, RunningTurn, Server};
pub use stdio::{Folders, ServeError, serve_folder};
pub use token::Token;
