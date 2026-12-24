//! Decode, encode, probe, proxies and waveforms on a vendored LGPL FFmpeg.

mod audio;
mod cancel;
mod colour;
mod encode;
mod error;
mod ffi;
mod gif;
mod heif;
mod icc;
mod picture;
mod probe;
mod proxy;
mod signal;
mod timing;
mod types;
mod video;

pub use audio::{
    AudioDecoder, MAX_WAVEFORM_BUCKETS, Peak, decode_audio, waveform_peaks,
    waveform_peaks_cancellable,
};
pub use cancel::{CancelToken, Progress};
pub use encode::*;
pub use error::{MediaError, Result};
pub use gif::{GifEncoder, GifRepeat, GifSettings};
pub use picture::{ImageFrame, ImageSource, encode_jpeg, encode_png};
pub use probe::probe;
pub use proxy::generate_proxy;
pub use signal::VideoColors;
pub use timing::{TimeBase, frame_index_at, frame_rate_from, frames_covering};
pub use types::*;
pub use video::{
    DecodeCounters, DecodeOptions, DecodeSample, FrameIter, TimedFrame, VideoDecoder, rotate_frame,
    thumbnail_strip,
};
