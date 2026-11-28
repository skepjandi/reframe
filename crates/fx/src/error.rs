//! The error type shared by every fx operation that can reject its input.

use reframe_frame::FrameError;

use crate::lut::LutError;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FxError {
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("parameter `{name}` {reason}")]
    BadParam { name: String, reason: String },
    #[error("unknown parameter `{0}`")]
    UnknownParam(String),
    #[error("unknown effect or filter `{0}`")]
    UnknownId(String),
    #[error("time {0} is not a finite number of seconds")]
    BadTime(f64),
    #[error(transparent)]
    Lut(#[from] LutError),
    #[error("font error: {0}")]
    Font(String),
}

impl FxError {
    pub(crate) fn bad_param(name: &str, reason: impl Into<String>) -> FxError {
        FxError::BadParam {
            name: name.to_owned(),
            reason: reason.into(),
        }
    }
}

/// Rejects NaN, infinities and values outside `min..=max`.
pub(crate) fn check_range(name: &str, value: f64, min: f64, max: f64) -> Result<(), FxError> {
    if !value.is_finite() {
        return Err(FxError::bad_param(
            name,
            format!("must be finite, got {value}"),
        ));
    }
    if value < min || value > max {
        return Err(FxError::bad_param(
            name,
            format!("must be within {min}..={max}, got {value}"),
        ));
    }
    Ok(())
}
