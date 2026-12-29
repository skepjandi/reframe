//! One error type for everything the editor session can refuse. Every variant has a readable
//! message; the QObject publishes `to_string()` to QML, tests match on the variant.

use reframe_ai::AiError;
use reframe_audio::AudioError;
use reframe_core::caption_io::CaptionIoError;
use reframe_core::store::StoreError;
use reframe_core::time::TimeError;
use reframe_core::{OpError, ProjectError};
use reframe_media::MediaError;
use reframe_render::RenderError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// A caller mistake: a missing or malformed argument, an unknown name, an out-of-range value.
    #[error("{0}")]
    Invalid(String),
    /// A thing the request names does not exist (clip, asset, track, marker, track kind...).
    #[error("{0}")]
    NotFound(String),
    /// The action cannot run in the editor's current state (no project folder, export running...).
    #[error("{0}")]
    State(String),
    /// Edits of the agent that would overwrite something changed meanwhile. Read again, then retry.
    #[error("{0}")]
    Stale(String),
    /// The work was done and did not succeed; trying again changes nothing.
    #[error("{0}")]
    Failed(String),
    /// A locally installed model is required.
    #[error("model {model:?} is not installed; place {file} in {directory}")]
    ModelMissing {
        model: String,
        file: String,
        directory: String,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Op(#[from] OpError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error(transparent)]
    Media(#[from] MediaError),
    #[error(transparent)]
    Audio(#[from] AudioError),
    #[error(transparent)]
    Ai(#[from] AiError),
    #[error(transparent)]
    Caption(#[from] CaptionIoError),
    #[error(transparent)]
    Time(#[from] TimeError),
    #[error("{context}: {source}")]
    Io {
        context: String,
        source: std::io::Error,
    },
}

impl AppError {
    pub fn invalid(message: impl Into<String>) -> AppError {
        AppError::Invalid(message.into())
    }

    pub fn missing(message: impl Into<String>) -> AppError {
        AppError::NotFound(message.into())
    }

    pub fn state(message: impl Into<String>) -> AppError {
        AppError::State(message.into())
    }

    pub fn io(context: impl Into<String>, source: std::io::Error) -> AppError {
        AppError::Io {
            context: context.into(),
            source,
        }
    }

    /// The refusal of an operation, and what was wrong with the project it would have made.
    pub(crate) fn of_core(&self) -> (Option<&OpError>, Option<&ProjectError>) {
        match self {
            AppError::Op(op) | AppError::Store(StoreError::Op(op)) => match op {
                OpError::Project(project) => (Some(op), Some(project)),
                _ => (Some(op), None),
            },
            AppError::Project(project) | AppError::Store(StoreError::Project(project)) => {
                (None, Some(project))
            }
            _ => (None, None),
        }
    }

    /// True when the error is the user cancelling an export or a render.
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            AppError::Render(RenderError::Cancelled) | AppError::Media(MediaError::Cancelled)
        )
    }
}

pub type Result<T, E = AppError> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_and_display() {
        assert_eq!(AppError::invalid("bad").to_string(), "bad");
        assert_eq!(AppError::missing("no clip").to_string(), "no clip");
        assert_eq!(AppError::state("busy").to_string(), "busy");
        let io = AppError::io("saving", std::io::Error::other("disk"));
        assert_eq!(io.to_string(), "saving: disk");
        assert!(!io.is_cancelled());
    }

    #[test]
    fn cancellation_is_recognised() {
        assert!(AppError::Render(RenderError::Cancelled).is_cancelled());
        assert!(AppError::Media(MediaError::Cancelled).is_cancelled());
    }

    #[test]
    fn core_errors_pass_through() {
        let error: AppError = OpError::MainTrack.into();
        assert_eq!(error.to_string(), OpError::MainTrack.to_string());
        let error: AppError = StoreError::Locked.into();
        assert!(error.to_string().contains("another process"));
    }
}
