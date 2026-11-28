use reframe_core::TimeError;
use reframe_frame::FrameError;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AiError {
    #[error("{0} needs at least one input")]
    Empty(&'static str),
    #[error("frame {index} is {got_w}x{got_h}, expected {want_w}x{want_h}")]
    SizeMismatch {
        index: usize,
        want_w: u32,
        want_h: u32,
        got_w: u32,
        got_h: u32,
    },
    #[error("parameter `{0}` is out of range or not finite")]
    InvalidParameter(&'static str),
    #[error("audio has no samples")]
    EmptyAudio,
    #[error("buffer of {got} elements does not match {w}x{h}")]
    BadBuffer { w: usize, h: usize, got: usize },
    #[error("FFT size {0} is not a power of two of at least 2")]
    BadFftSize(usize),
    #[error("region {x},{y} {w}x{h} does not lie inside the {fw}x{fh} frame")]
    RegionOutside {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fw: u32,
        fh: u32,
    },
    #[error("the tracked region has no texture to follow")]
    FlatRegion,
    #[error("sequence too long for the time base")]
    Time(#[from] TimeError),
    #[error("invalid buffer: {0}")]
    Frame(#[from] FrameError),
}

/// Checks `lo <= value <= hi` (false for NaN).
pub(crate) fn check_range(name: &'static str, value: f64, lo: f64, hi: f64) -> Result<(), AiError> {
    if value.is_finite() && value >= lo && value <= hi {
        Ok(())
    } else {
        Err(AiError::InvalidParameter(name))
    }
}
