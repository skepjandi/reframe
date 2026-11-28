//! Colour grading, filters, effects and text rendering on [`reframe_frame::Frame`]
//! (RGBA8, straight alpha, sRGB).
//!
//! Every operation is a pure function of its inputs (frame, parameters, time, seed) and runs
//! row-parallel on rayon; output is bit-identical for any thread count.

pub mod adjust;
pub mod color;
pub mod curves;
pub mod effects;
pub mod error;
pub mod filters;
pub mod grade;
pub mod hsl;
pub mod lut;
pub mod pixels;
pub mod text;

pub use adjust::{ADJUSTMENT_PARAMS, AdjustmentParam, Adjustments};
pub use curves::{Curve, Curves};
pub use error::FxError;
pub use grade::{ColorBalance, Levels, Look, LutLayer};
pub use hsl::{Hsl, HslBand};
pub use lut::{Interpolation, Lut, LutError};
