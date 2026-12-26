//! Typed errors for the neural layer. Nothing in this crate panics on hostile input.

use std::path::PathBuf;

/// Everything that can go wrong in model management, pre/post-processing and inference.
#[derive(Debug, thiserror::Error)]
pub enum NeuralError {
    /// The manifest text is not valid TOML or violates a manifest rule.
    #[error("invalid model manifest: {0}")]
    Manifest(String),
    /// No manifest entry has this id.
    #[error("unknown model id `{0}`")]
    UnknownModel(String),
    /// The model is listed but its file is not in the store.
    #[error("model `{0}` is not installed")]
    NotInstalled(String),
    /// Size on disk differs from the manifest.
    #[error("size mismatch: expected {expected} bytes, found {actual}")]
    SizeMismatch { expected: u64, actual: u64 },
    /// SHA-256 differs from the manifest.
    #[error("SHA-256 mismatch: expected {expected}, found {actual}")]
    HashMismatch { expected: String, actual: String },
    /// The source path is a symlink, directory, device or otherwise not a plain file.
    #[error("`{}` is not a regular file (symlinks are refused)", .0.display())]
    NotRegularFile(PathBuf),
    /// Filesystem failure.
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    /// The caller supplied audio, pixels or parameters the feature cannot accept.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The inference runtime failed to load or run a model.
    #[error("runtime error: {0}")]
    Runtime(String),
    /// The model produced output that does not have the documented shape or range.
    #[error("unexpected model output: {0}")]
    ModelOutput(String),
    /// The processor lacks instructions that whisper.cpp was compiled with.
    #[error("speech recognition needs a processor with AVX2 (Intel since 2013, AMD since 2015)")]
    Processor,
    /// The feature is not compiled into this build.
    #[error("feature unavailable in this build: {0}")]
    Unavailable(&'static str),
}

impl NeuralError {
    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> NeuralError {
        NeuralError::Io {
            context: context.into(),
            source,
        }
    }

    pub(crate) fn runtime(err: impl std::fmt::Display) -> NeuralError {
        NeuralError::Runtime(err.to_string())
    }
}

/// Crate result alias.
pub type Result<T> = std::result::Result<T, NeuralError>;
