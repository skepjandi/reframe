//! Decode, encode, probe, proxies and waveforms on a vendored LGPL FFmpeg.

mod audio;
mod camera;
mod cancel;
mod colour;
mod edges;
mod encode;
mod error;
mod ffi;
mod gif;
mod heif;
mod icc;
mod picture;
mod probe;
mod proxy;
mod sequence;
mod signal;
mod timing;
mod types;
mod video;
mod webp;

pub use audio::{
    AudioDecoder, MAX_WAVEFORM_BUCKETS, Peak, decode_audio, waveform_peaks,
    waveform_peaks_cancellable,
};
pub use camera::{CameraData, camera_data, kept as kept_camera_data};
pub use cancel::{CancelToken, Progress};
pub use encode::*;
pub use error::{MediaError, Result};
pub use gif::{GifEncoder, GifRepeat, GifSettings};
pub use picture::{
    ImageFrame, ImageSource, PictureFormat, encode_jpeg, encode_picture, encode_picture_with,
    encode_png, resized,
};
pub use probe::probe;
pub use proxy::generate_proxy;
pub use sequence::PictureSequence;
pub use signal::VideoColors;
pub use timing::{TimeBase, frame_index_at, frame_rate_from, frames_covering};
pub use types::*;
pub use video::{
    DecodeCounters, DecodeOptions, DecodeSample, FrameIter, TimedFrame, VideoDecoder, rotate_frame,
    thumbnail_strip,
};
pub use webp::WebpEncoder;
