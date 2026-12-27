//! Generative models that run on this device. Nothing here knows a project, a file format of ours or
//! the network: it takes model files and words, and gives back pixels or samples.
//!
//! The models are ports of their published reference code (`docs/wiki/generate-crate.md`).

pub mod error;
pub mod picture;
pub mod speech;

mod device;
mod memory;
mod noise;

pub use device::has_graphics;
pub use error::{GenerateError, Result};

/// How far something is, from 0 to 1. Returning `false` stops it: [`GenerateError::Stopped`].
pub type Progress<'a> = dyn FnMut(f32) -> bool + 'a;

/// Reports `done` and stops when nobody wants the result any more.
pub(crate) fn step(progress: &mut Progress<'_>, done: f32) -> Result<()> {
    match progress(done.clamp(0.0, 1.0)) {
        true => Ok(()),
        false => Err(GenerateError::Stopped),
    }
}
