//! Reframe's offline audio engine. See `docs/wiki/audio-crate.md`.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::approx_constant, clippy::needless_range_loop))]

pub mod channels;
pub mod dsp;
pub mod error;
pub mod fade;
pub mod fft;
pub mod library;
pub mod loudness;
pub mod mixer;
pub mod peaks;
pub mod playback;
pub mod resample;
pub mod stretch;
pub mod units;
pub mod vocals;
pub mod voice;

pub use error::{AudioError, Result};
