//! CPU reference compositor.
//!
//! Every operation works on [`reframe_frame::Frame`] (RGBA8, straight alpha, sRGB-encoded).
//! This crate is the golden-test reference: a GPU path must match it within a per-pixel
//! tolerance. Rows are processed in parallel with `rayon`; every output pixel depends only on
//! its own inputs, so results are bit-identical for any thread count.
//!
//! # Colour model
//!
//! * Alpha compositing and all blend modes follow the W3C Compositing and Blending Level 1
//!   formulas evaluated on **sRGB-encoded** values (what browsers and the
//!   GPU path do), with straight-alpha inputs and outputs.
//! * Resampling in [`transform`] interpolates **premultiplied** sRGB-encoded values, so
//!   transparent texels never bleed colour into their neighbours.
//! * [`resize`] (proxies, previews) filters in **linear light** on premultiplied values, where
//!   averaging is physically correct.
//! * Blurs and gradients interpolate premultiplied sRGB-encoded values.

#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

pub mod background;
pub mod blend;
pub mod chroma;
pub mod color;
pub mod error;
pub mod generate;
pub mod layers;
pub mod mask;
pub mod resize;
pub mod scopes;
pub mod testing;
pub mod transform;
pub mod transition;
mod util;

pub use background::{Background, BlurKind, blur, letterbox};
pub use blend::{BlendMode, blend_rgb, composite, composite_in, composite_pixel};
pub use chroma::{ChromaKey, chroma_key};
pub use error::EngineError;
pub use layers::{Layer, render_layers};
pub use mask::{CubicSegment, FillRule, Mask, MaskShape, MaskSpec};
pub use resize::{ResizeFilter, resize};
pub use scopes::{Scope, Scopes};
pub use transform::{Crop, FitMode, Sampling, Transform, transform_frame};
pub use transition::{Ease, TransitionKind, luma_wipe, transition};
