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
    /// Of the first video track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorFacts>,
    /// The file's size.
    pub bytes: u64,
}

/// The colour labels of a video, as the numbers of ITU-T H.273, which every video format uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ColorFacts {
    /// 1 is BT.709, 9 is BT.2020, 12 is Display P3, 2 is not known.
    pub primaries: u8,
    /// 1 is BT.709, 13 is sRGB, 16 is PQ, 18 is HLG, 2 is not known.
    pub transfer: u8,
    /// 0 is RGB, 1 is BT.709, 6 is BT.601, 9 is BT.2020, 2 is not known.
    pub matrix: u8,
    #[serde(default, skip_serializing_if = "is_default")]
    pub full_range: bool,
    pub bit_depth: u8,
    /// The Dolby Vision profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dolby_vision: Option<u8>,
}

impl ColorFacts {
    /// Whether the video has highlights brighter than white (HLG or PQ).
    pub fn is_hdr(&self) -> bool {
        matches!(self.transfer, 16 | 18)
    }

    /// Whether the video has more light or colour than a normal picture, so that it is converted.
    pub fn beyond_sdr(&self) -> bool {
        self.is_hdr() || matches!(self.primaries, 9 | 12)
    }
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
