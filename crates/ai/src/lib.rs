//! Classical smart features: everything CapCut calls "smart" that needs no downloaded model.
//!
//! Inputs are [`reframe_frame::Frame`] sequences and [`reframe_frame::Audio`]; outputs are plain
//! data (tick times, transforms, parameters) that the project model stores through operations.
//! Nothing here touches the network, the disk or a model file. Every entry point validates its
//! arguments and returns [`AiError`]; none panics on empty, degenerate or non-finite input.
//!
//! Numeric kernels index several buffers in lockstep, so `needless_range_loop` is allowed
//! crate-wide: the iterator rewrite is harder to read there, not easier.
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]

pub mod audio;
pub mod beat;
pub mod colormatch;
pub mod deflicker;
pub mod error;
pub mod fft;
pub mod flow;
pub mod gray;
pub mod interp;
pub mod lk;
pub mod motion;
pub mod planner;
pub mod reframe;
pub mod saliency;
pub mod scene;
pub mod stabilize;
pub mod track;
pub mod types;
pub mod upscale;
pub mod vad;

#[cfg(test)]
pub(crate) mod testutil;

pub use error::AiError;
pub use types::{TimeRange, secs_to_ticks, ticks_to_secs};
