//! Editing know-how as files, in the open [Agent Skills](https://agentskills.io/specification)
//! format. A skill is text that a model reads when a task calls for it. Nothing in a skill is ever
//! run, and no skill can allow an agent anything.
//!
//! [`Library`] knows the skills of all places and which of them the user lets the agent read.
//! [`hand`] is how a model gets one.

mod built_in;
mod choices;
mod community;
mod document;
mod folder;
pub mod front;
pub mod hand;
pub mod install;
mod library;
mod mine;

pub use choices::Choices;
pub use community::{ADDRESS, Community, CommunityError, Entry, FORMAT, MAX_BYTES};
pub use document::Document;
pub use folder::{File, Pack, Refusal};
pub use library::{Library, NotFound, Places, Refused, Skill, Source, State};
pub use mine::{Mine, MineError};
