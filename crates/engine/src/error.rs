use reframe_frame::FrameError;

/// Every way an engine operation can reject its input. Nothing in this crate panics on bad
/// parameters; it returns one of these.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("size mismatch: expected {expected_w}x{expected_h}, got {got_w}x{got_h}")]
    SizeMismatch {
        expected_w: u32,
        expected_h: u32,
        got_w: u32,
        got_h: u32,
    },
    #[error("{field} must be finite")]
    NonFinite { field: &'static str },
    #[error("{field} must be within {min} to {max}")]
    OutOfRange {
        field: &'static str,
        min: f64,
        max: f64,
    },
    #[error("{what} is degenerate (it would cover no pixels)")]
    Degenerate { what: &'static str },
    #[error("invalid shape: {0}")]
    InvalidShape(&'static str),
    #[error("unknown name {0:?}")]
    UnknownName(String),
}
