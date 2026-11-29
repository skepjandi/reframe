//! The one error type of the render crate. Every failure is typed and names what failed: a
//! missing or unreadable file is reported with the asset id and path, never as a bare I/O error.

use std::path::PathBuf;

use reframe_ai::AiError;
use reframe_audio::AudioError;
use reframe_core::project::ProjectError;
use reframe_core::speed::SpeedError;
use reframe_core::time::TimeError;
use reframe_engine::EngineError;
use reframe_frame::FrameError;
use reframe_fx::FxError;
use reframe_media::MediaError;

pub type Result<T> = std::result::Result<T, RenderError>;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// A clip, background or LUT names an asset whose file is not in the project folder.
    #[error("asset {asset} is missing: {path} does not exist")]
    MissingMedia { asset: u64, path: PathBuf },
    /// The asset path resolves outside the project folder (a symlink or a hostile project).
    #[error("asset {asset}: {path} resolves outside the project folder")]
    PathEscape { asset: u64, path: PathBuf },
    /// Decoding or probing an asset failed.
    #[error("asset {asset} ({path}): {source}")]
    Media {
        asset: u64,
        path: PathBuf,
        source: MediaError,
    },
    /// The asset exists but is the wrong kind for what the clip needs.
    #[error("clip {clip}: asset {asset} is not {expected}")]
    WrongAsset {
        clip: u64,
        asset: u64,
        expected: &'static str,
    },
    #[error("clip {clip}: unknown effect {id:?}")]
    UnknownEffect { clip: u64, id: String },
    #[error("clip {clip}: unknown filter {id:?}")]
    UnknownFilter { clip: u64, id: String },
    #[error("clip {clip}: unknown transition {kind:?}")]
    UnknownTransition { clip: u64, kind: String },
    #[error("clip {clip}: unknown animation {id:?}")]
    UnknownAnimation { clip: u64, id: String },
    #[error("clip {clip}: unknown voice effect {id:?}")]
    UnknownVoice { clip: u64, id: String },
    #[error("clip {clip}: unknown text animation {id:?}")]
    UnknownTextAnimation { clip: u64, id: String },
    #[error("clip {clip}: {what}")]
    BadClip { clip: u64, what: String },
    #[error("no clip {0} in the project")]
    NoSuchClip(u64),
    #[error("no track {0} in the project")]
    NoSuchTrack(u64),
    #[error("invalid render options: {0}")]
    InvalidOptions(String),
    #[error("invalid export request: {0}")]
    InvalidRequest(String),
    #[error("time {0} ticks is before the start of the timeline")]
    NegativeTime(i64),
    #[error("the operation was cancelled")]
    Cancelled,
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Fx(#[from] FxError),
    #[error(transparent)]
    Audio(#[from] AudioError),
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error(transparent)]
    Time(#[from] TimeError),
    #[error(transparent)]
    Speed(#[from] SpeedError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Ai(#[from] AiError),
    #[error("clip {0} requests cutout but no neural cutout resolver was supplied")]
    CutoutUnavailable(u64),
    #[error(
        "clip {clip} received a cutout mask of {mask_width}x{mask_height}, expected {width}x{height}"
    )]
    CutoutSize {
        clip: u64,
        width: u32,
        height: u32,
        mask_width: u32,
        mask_height: u32,
    },
    /// An encoder or muxer failure from the export path.
    #[error(transparent)]
    Export(MediaError),
}

impl From<MediaError> for RenderError {
    fn from(error: MediaError) -> RenderError {
        match error {
            MediaError::Cancelled => RenderError::Cancelled,
            other => RenderError::Export(other),
        }
    }
}

impl RenderError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> RenderError {
        RenderError::Io {
            path: path.into(),
            source,
        }
    }

    pub(crate) fn bad_clip(clip: u64, what: impl Into<String>) -> RenderError {
        RenderError::BadClip {
            clip,
            what: what.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_errors_split_into_cancelled_and_export() {
        assert!(matches!(
            RenderError::from(MediaError::Cancelled),
            RenderError::Cancelled
        ));
        assert!(matches!(
            RenderError::from(MediaError::Finished),
            RenderError::Export(_)
        ));
    }

    #[test]
    fn every_message_names_what_failed() {
        let cases: Vec<(RenderError, &str)> = vec![
            (
                RenderError::MissingMedia {
                    asset: 7,
                    path: "media/a.mp4".into(),
                },
                "asset 7",
            ),
            (
                RenderError::PathEscape {
                    asset: 8,
                    path: "x".into(),
                },
                "outside the project",
            ),
            (
                RenderError::Media {
                    asset: 9,
                    path: "m".into(),
                    source: MediaError::Finished,
                },
                "asset 9",
            ),
            (
                RenderError::WrongAsset {
                    clip: 3,
                    asset: 4,
                    expected: "a LUT",
                },
                "a LUT",
            ),
            (
                RenderError::UnknownEffect {
                    clip: 1,
                    id: "e".into(),
                },
                "unknown effect",
            ),
            (
                RenderError::UnknownFilter {
                    clip: 1,
                    id: "f".into(),
                },
                "unknown filter",
            ),
            (
                RenderError::UnknownTransition {
                    clip: 1,
                    kind: "t".into(),
                },
                "unknown transition",
            ),
            (
                RenderError::UnknownAnimation {
                    clip: 1,
                    id: "a".into(),
                },
                "unknown animation",
            ),
            (
                RenderError::UnknownVoice {
                    clip: 1,
                    id: "v".into(),
                },
                "unknown voice",
            ),
            (
                RenderError::UnknownTextAnimation {
                    clip: 1,
                    id: "t".into(),
                },
                "text animation",
            ),
            (RenderError::bad_clip(2, "broken"), "clip 2: broken"),
            (RenderError::NoSuchClip(5), "clip 5"),
            (RenderError::NoSuchTrack(6), "track 6"),
            (
                RenderError::InvalidOptions("o".into()),
                "invalid render options",
            ),
            (
                RenderError::InvalidRequest("r".into()),
                "invalid export request",
            ),
            (RenderError::NegativeTime(-3), "-3"),
            (RenderError::Cancelled, "cancelled"),
            (RenderError::io("p", std::io::Error::other("disk")), "disk"),
        ];
        for (error, needle) in cases {
            let text = error.to_string();
            assert!(text.contains(needle), "{text:?} should contain {needle:?}");
        }
    }
}
