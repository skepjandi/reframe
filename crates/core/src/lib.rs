//! Reframe core: integer time, the project model, operations, history and persistence. No UI
//! toolkit; the Qt app, the CLI and any future front end are all clients of this crate.

pub mod analysis;
pub mod apply;
pub(crate) mod apply_captions;
mod apply_helpers;
pub mod audio;
pub mod brand;
pub mod brief;
pub mod camera;
pub mod canvas;
pub mod caption;
pub mod caption_io;
pub mod checkpoint;
pub mod clip;
pub(crate) mod clipedit;
pub mod color;
pub mod credit;
pub(crate) mod diff;
pub mod draft;
mod ease;
pub mod effects;
pub mod extensions;
pub mod facts;
pub mod font;
pub mod graphic;
pub mod history;
pub mod import;
pub mod journal;
pub mod keyframe;
pub mod links;
pub mod merge;
pub mod migrate;
pub mod motion;
pub mod op;
pub mod origin;
pub mod otio;
pub mod page;
pub mod pin;
pub mod placed;
pub mod project;
pub mod property;
pub mod rational;
#[cfg(feature = "schema")]
pub mod schema;
pub mod snap;
pub mod speed;
pub mod still;
pub mod store;
pub mod teleprompter;
pub mod template;
pub mod text;
pub mod time;
pub mod visual;

pub use apply::{apply, apply_with};
pub use brief::{Brief, BriefChange, BriefField};
pub use canvas::{
    AspectPreset, Background, Canvas, ColorBlending, ColorPrecision, ColorRange, ColorSettings,
};
pub use clip::{Clip, ClipKind, Deflicker, Link, SourceColor, Stabilization};
pub use color::Rgba;
pub use facts::{AssetFacts, ColorFacts};
pub use graphic::Graphic;
pub use op::{Applied, ChangeKind, ChangeSet, OpError, Operation, Patch};
pub use project::{
    Asset, AssetKind, FORMAT_VERSION, Group, How, Id, LutColors, MAX_MADE_FROM, Made, Marker,
    Project, ProjectError, ProjectKind, TableColors, Timeline, Track, TrackKind,
};
pub use teleprompter::Teleprompter;
pub use time::{FrameRate, TICKS_PER_SECOND, Ticks, TimeError};
