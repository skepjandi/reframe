use std::path::PathBuf;

use reframe_core::time::TimeError;
use reframe_frame::FrameError;

pub type Result<T> = std::result::Result<T, MediaError>;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("cannot open {path}: {message}")]
    Open { path: PathBuf, message: String },
    #[error("{0} contains no video stream")]
    NoVideo(PathBuf),
    #[error("{0} contains no audio stream")]
    NoAudio(PathBuf),
    #[error("{context}: {message} (FFmpeg error {code})")]
    Ffmpeg {
        context: &'static str,
        code: i32,
        message: String,
    },
    #[error("no {kind} codec {name} in this FFmpeg build")]
    CodecUnavailable { kind: &'static str, name: String },
    #[error("hardware {what} is required but not available: {reason}")]
    HardwareUnavailable { what: &'static str, reason: String },
    #[error("{0}")]
    EncoderRefused(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("invalid export settings: {0}")]
    InvalidSettings(String),
    #[error("{0}x{1} is larger than the decoder will allocate")]
    TooLarge(u64, u64),
    #[error("time {0} is outside the media")]
    OutOfRange(String),
    #[error("frame {got} was pushed after frame {last}; indices must increase")]
    NonMonotonic { last: i64, got: i64 },
    #[error("the operation was cancelled")]
    Cancelled,
    #[error("the encoder is already finished")]
    Finished,
    #[error("{0} cannot be decoded: {1}")]
    Image(PathBuf, String),
    #[error("this video cannot be shown: {0}")]
    UnsupportedColour(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("time: {0}")]
    Time(#[from] TimeError),
    #[error("buffer: {0}")]
    Buffer(#[from] FrameError),
    #[error("FFmpeg build is not LGPL-clean: {0}")]
    NotLgpl(String),
}

impl MediaError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> MediaError {
        MediaError::Io {
            path: path.into(),
            source,
        }
    }
}
