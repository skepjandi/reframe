//! Connects the agent to MCP servers that the user adds.
//!
//! Everything a server sends is untrusted. This crate checks names, sizes and
//! addresses, and never sends a token anywhere but the server it belongs to.

mod client;
mod config;
mod connection;
mod credentials;
mod error;
mod limits;
mod signin;
mod stop;
mod tool;
mod transport;

pub use config::{Place, ServerConfig};
pub use connection::Connection;
pub use credentials::Credentials;
pub use error::OutsideError;
pub use signin::SignIn;
pub use stop::Stop;
pub use tool::{Outcome, OutsideTool, Piece};
