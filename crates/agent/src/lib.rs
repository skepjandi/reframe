//! The built-in editing agent, without Qt and without a server of ours.
//!
//! [`model`] talks to the user's own provider: one typed conversation, streamed, whichever provider
//! answers. [`engine`] runs one turn: the model works with [`engine::Tools`] until it is done or a
//! limit is reached. [`conversation`] writes every step down, and [`agent`] is what an interface
//! talks to. With the feature `project`, [`project`] connects it to an open project.
//!
//! Nothing in this crate runs unless the user set a provider up.

pub mod agent;
pub mod chatgpt;
pub mod conversation;
pub mod engine;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod generate;
pub mod helpers;
mod loopback;
pub mod model;
pub mod notes;
pub mod plan;
#[cfg(feature = "project")]
pub mod project;
pub mod prompt;
pub mod service;
pub mod signin;
pub mod skills;
