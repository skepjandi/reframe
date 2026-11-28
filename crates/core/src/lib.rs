//! Reframe core: integer time, the project model and its validation. No UI toolkit, no I/O
//! beyond what the caller hands in; the Qt app, the CLI and any future front end are all clients.

pub mod project;
pub mod time;

pub use project::{
    Asset, AssetKind, Canvas, Clip, FORMAT_VERSION, Id, Project, ProjectError, Timeline, Track,
};
pub use time::{FrameRate, TICKS_PER_SECOND, Ticks, TimeError};
