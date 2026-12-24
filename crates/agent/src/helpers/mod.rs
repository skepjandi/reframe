//! Helpers: agents that the main agent starts for a part of its work. Each one runs the same loop
//! with a conversation of its own, and brings back a result of a fixed shape. The main conversation
//! grows by the results only.
//!
//! [`Helpers`] runs them, [`Delegating`] gives the main agent the tools for it, and a [`Workshop`]
//! says what a helper may do, which is never more than the agent that started it.

mod built_in;
mod definition;
mod runtime;
mod saved;
mod schema;
mod tool;

pub use definition::{Budget, Definition, Left, Roster, Which};
pub use runtime::{Helpers, Room, Staff, Workshop};
pub use saved::{Helper, State};
pub use schema::check;
pub use tool::{DELEGATE, Delegating, HELPER};
