//! The agent as the app shows it, without Qt: which provider the user chose, its key, what may be
//! sent, and the conversation as a list to draw. [`Assistant`] is what the interface talks to.

mod assistant;
mod chat;
#[cfg(test)]
#[path = "../../tools/tests/common/mod.rs"]
#[allow(dead_code, clippy::unwrap_used, clippy::panic)]
mod common;
#[cfg(feature = "connect")]
mod connect;
mod context;
mod download;
mod making;
pub mod markdown;
mod provider;
pub mod secrets;
mod servers;
pub mod settings;
mod skills;
mod things;

pub use assistant::{ACTIONS, Assistant};
pub use chat::{ChatDelta, Item, ItemKind, StepState};
pub use download::Web;
pub use provider::{Kinds, SentRequest};
