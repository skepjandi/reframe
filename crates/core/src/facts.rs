//! What a media file said about itself when it was last read, so a project can be laid out and
//! checked while the file is missing.

use serde::{Deserialize, Serialize};

use crate::time::{FrameRate, Ticks};
use crate::visual::{FieldResult, check, is_default};

/// Claims by the file, not measurements: never a basis for memory limits. A value that does not
/// apply is left out (a photo has no duration, a sound no size).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct AssetFacts {
    /// The size as shown, with `rotation` applied.
    #[serde(skip_serializing_if = "is_default")]
    pub width: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub height: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub duration: Ticks,
    /// Absent when the file has no constant rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRate>,
    /// Degrees counter-clockwise the stored picture is turned to be shown: 0, 90, 180 or 270.
    #[serde(skip_serializing_if = "is_default")]
    pub rotation: u16,
    #[serde(skip_serializing_if = "is_default")]
    pub has_audio: bool,
    /// The file's size.
    pub bytes: u64,
}

impl AssetFacts {
    pub fn validate(&self) -> FieldResult {
        check(self.duration >= Ticks::ZERO, "facts.duration")?;
        check(
            self.rotation < 360 && self.rotation.is_multiple_of(90),
            "facts.rotation",
        )
    }
}
