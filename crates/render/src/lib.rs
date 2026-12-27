#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
//! One function from a project and a time to a picture, and one export path that uses it.
//!
//! [`Renderer::render_frame`] builds the frame graph for a time (see the order of operations in
//! [`renderer`]); [`export`] writes every frame of a project through that same function, so what
//! the preview shows is what the file contains. [`Renderer::audio_mix`] and [`AudioPlan`] are the
//! audio counterpart, [`Renderer::clip_thumbnails`] and [`Renderer::track_waveforms`] feed the
//! timeline.

pub mod audio;
mod cache;
mod cache_files;
pub mod convert;
mod device;
pub mod error;
pub mod export;
mod graphic;
mod hearing;
mod in_order;
mod kind;
mod look;
mod mix;
mod motion_blur;
pub mod options;
mod page;
mod pool;
pub mod renderer;
mod sound;
mod source;
pub mod text;
pub mod timeline_media;
pub mod track;
pub mod unavailable;

pub use audio::{AudioPlan, MixOptions, NORMALIZE_CEILING_DBTP, NORMALIZE_LUFS};
pub use cache::FrameCache;
pub use cache_files::file_stamp;
pub use error::{RenderError, Result};
#[cfg(feature = "neural")]
pub use export::export_with_cutout_resolver;
pub use export::{
    AudioOnly, ExportKind, ExportProgress, ExportRequest, GifExport, Preset, VideoExport,
    check_export, export, fit_app_preview,
};
pub use graphic::{
    Drawn, NodePlace, Parts, Sheet, Window, letters as text_shape, measured as node_text_size,
    node_places, part_of, text_outline, visible_part,
};
pub use kind::kind_of;
pub use options::RenderOptions;
pub use page::{Boxes, Layers, page_box};
pub use pool::{BUDGET, Budget};
pub use reframe_page::{Placed, parts, values};
#[cfg(feature = "neural")]
pub use renderer::CutoutResolver;
pub use renderer::{CacheStats, Quality, RenderCounters, RenderedFrame, Renderer};
pub use sound::SoundCache;
pub use source::proxy_path;
pub use timeline_media::ClipWaveform;
pub use unavailable::{Unavailable, unavailable};
