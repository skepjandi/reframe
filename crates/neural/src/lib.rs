//! On-device neural inference for Reframe: model store, voice activity, transcription, matting,
//! faces and optional denoise. Fully offline; see `docs/wiki/neural-crate.md`.

pub mod error;
pub mod models;

pub use error::{NeuralError, Result};
pub mod choose;
pub mod denoise;
pub mod faces;
pub mod matte;
pub mod read;
pub mod resample;
pub mod transcribe;
pub mod vad;
#[cfg(feature = "whisper")]
pub mod whisper;

#[cfg(test)]
mod testutil;
