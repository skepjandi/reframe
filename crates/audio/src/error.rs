use reframe_core::TimeError;
use reframe_frame::FrameError;

/// Every fallible operation in this crate returns this. Nothing here panics on bad input.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AudioError {
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error(transparent)]
    Time(#[from] TimeError),
    #[error("invalid parameter `{name}`: {reason}")]
    InvalidParameter {
        name: &'static str,
        reason: &'static str,
    },
    #[error("no conversion from {from} to {to} channels (supported layouts: 1, 2 and 6)")]
    UnsupportedChannels { from: u16, to: u16 },
    #[error("expected {expected} Hz / {expected_channels} ch, got {got} Hz / {got_channels} ch")]
    FormatMismatch {
        expected: u32,
        expected_channels: u16,
        got: u32,
        got_channels: u16,
    },
    #[error("buffer of {len} samples is not a whole number of {channels}-channel frames")]
    BadBufferLength { len: usize, channels: u16 },
    #[error("range is empty or reversed")]
    BadRange,
    #[error("{frames} frames is more than the offline renderer will allocate")]
    TooLong { frames: u64 },
    #[error("audio is silent: loudness is undefined")]
    Silent,
    #[error("resampler failure: {0}")]
    Resample(String),
    #[error("malformed peak data: {0}")]
    PeaksFormat(&'static str),
    #[error("audio device error: {0}")]
    Device(String),
}

pub type Result<T> = std::result::Result<T, AudioError>;

pub(crate) fn invalid(name: &'static str, reason: &'static str) -> AudioError {
    AudioError::InvalidParameter { name, reason }
}

/// `Ok` only when `value` is finite and within `lo..=hi`.
pub(crate) fn check_range(name: &'static str, value: f32, lo: f32, hi: f32) -> Result<f32> {
    if value.is_finite() && value >= lo && value <= hi {
        Ok(value)
    } else {
        Err(invalid(
            name,
            "must be finite and within its documented range",
        ))
    }
}

pub(crate) fn check_rate(rate: u32) -> Result<u32> {
    if rate == 0 {
        Err(invalid("sample_rate", "must be greater than zero"))
    } else {
        Ok(rate)
    }
}

pub(crate) fn check_channels(channels: u16) -> Result<u16> {
    if channels == 0 || channels > 8 {
        Err(invalid("channels", "must be 1 to 8"))
    } else {
        Ok(channels)
    }
}
