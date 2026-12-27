//! What can go wrong while something is made.

use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, GenerateError>;

#[derive(Debug, thiserror::Error)]
pub enum GenerateError {
    #[error("stopped")]
    Stopped,
    /// Something about the request, in words for whoever asked.
    #[error("{0}")]
    Request(String),
    #[error("the model file {} could not be read: {reason}", .file.display())]
    Model { file: PathBuf, reason: String },
    /// Black, noise or silence where a picture or a voice should be.
    #[error("the model made nothing usable on this device")]
    Unusable,
    #[error("the computation failed: {0}")]
    Compute(#[from] candle_core::Error),
}

impl GenerateError {
    pub(crate) fn model(file: &std::path::Path, reason: impl std::fmt::Display) -> GenerateError {
        GenerateError::Model {
            file: file.to_path_buf(),
            reason: reason.to_string(),
        }
    }
}
