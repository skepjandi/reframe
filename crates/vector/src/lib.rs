//! Vector files of other programs as graphics: SVG and Lottie. Everything becomes nodes that can be
//! edited, or is named in [`Imported::notes`].
//!
//! The files come from strangers. Nothing here opens another file or a connection, no script or
//! expression is run, and every size has a limit.

pub mod lottie;
pub mod svg;

use reframe_core::graphic::{Graphic, NodeProperty};
use reframe_core::keyframe::{KeyValue, KeyframeTrack};
use reframe_core::{Id, Ticks};

/// The largest file that is read, and the most an archive may unpack to.
pub const MAX_BYTES: usize = 20 * 1024 * 1024;
/// Notes about one file.
pub const MAX_NOTES: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    /// Its nodes have ids of their own, from 1. An image node's `asset` is the place of its picture
    /// in `pictures`, counted from 1; the project gives out the real one.
    pub graphic: Graphic,
    /// Times count from the start of the clip.
    pub keyframes: Vec<(Id, NodeProperty, KeyframeTrack<KeyValue>)>,
    /// How long an animation is; `None` for a still.
    pub duration: Option<Ticks>,
    /// PNG or JPEG files.
    pub pictures: Vec<Vec<u8>>,
    /// What is not as in the file, in words for the user: left out, or drawn as a picture.
    pub notes: Vec<String>,
}

/// Why a file is refused. No text of the file is in here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VectorError {
    #[error("the file is too large")]
    TooLarge,
    #[error("this is no file of this kind: {0}")]
    NotReadable(&'static str),
    /// Scripts, links to elsewhere, embedded pages, entities.
    #[error("the file is refused: {0}")]
    Refused(&'static str),
    #[error("there is too much in it: {0}")]
    TooMuch(&'static str),
    #[error("there is nothing to draw in it")]
    Empty,
}
