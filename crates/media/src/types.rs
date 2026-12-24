//! Plain data shared by the decode, probe and encode APIs.

use reframe_core::time::{FrameRate, Ticks};

/// Whether to use the operating system's hardware codecs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HwPolicy {
    /// Try hardware, fall back to software when it is missing or fails.
    #[default]
    Auto,
    /// Software only.
    Off,
    /// Hardware only: error when it is not available.
    Required,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Attachment,
    Data,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamInfo {
    pub index: usize,
    pub kind: StreamKind,
    pub codec: String,
    /// A cover picture, not a playable video stream.
    pub attached_picture: bool,
    pub duration: Option<Ticks>,
}

/// Counter-clockwise display rotation stored in the file, snapped to quarter turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarter,
}

impl Rotation {
    /// Rounds any angle in degrees (any sign, any magnitude, NaN) to the nearest quarter turn.
    pub fn from_degrees(degrees: f64) -> Rotation {
        if !degrees.is_finite() {
            return Rotation::None;
        }
        let quarters = (degrees / 90.0).round().rem_euclid(4.0) as i64;
        match quarters {
            1 => Rotation::Quarter,
            2 => Rotation::Half,
            3 => Rotation::ThreeQuarter,
            _ => Rotation::None,
        }
    }

    pub fn degrees(self) -> u16 {
        match self {
            Rotation::None => 0,
            Rotation::Quarter => 90,
            Rotation::Half => 180,
            Rotation::ThreeQuarter => 270,
        }
    }

    /// True when width and height swap on display.
    pub fn swaps_axes(self) -> bool {
        matches!(self, Rotation::Quarter | Rotation::ThreeQuarter)
    }
}

/// Colour primaries after unspecified values are resolved (see `probe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourPrimaries {
    Bt709,
    Bt2020,
    DisplayP3,
    Other,
}

/// Transfer characteristic. `Pq` and `Hlg` are the HDR transfers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourTransfer {
    Bt709,
    Srgb,
    Pq,
    Hlg,
    Other,
}

/// YCbCr matrix. `Unspecified` is kept only for untagged SD and HD content, which keeps the
/// size-based rule of the SDR path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourMatrix {
    Bt709,
    Bt601,
    Bt2020Ncl,
    /// Red, green and blue are stored as they are.
    Rgb,
    Unspecified,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourRange {
    Limited,
    Full,
}

/// Dolby Vision configuration. `compatibility_id` selects the base layer: 1 is PQ, 2 is SDR, 4 is HLG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DolbyVision {
    pub profile: u8,
    pub compatibility_id: u8,
}

/// Colour description of a video stream, with unspecified tags resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColourInfo {
    pub primaries: ColourPrimaries,
    pub transfer: ColourTransfer,
    pub matrix: ColourMatrix,
    pub range: ColourRange,
    pub dolby_vision: Option<DolbyVision>,
    pub max_cll_nits: Option<u32>,
    pub mastering_max_nits: Option<u32>,
}

impl ColourInfo {
    pub fn is_hdr(&self) -> bool {
        matches!(self.transfer, ColourTransfer::Pq | ColourTransfer::Hlg)
    }

    /// Whether decoding converts this stream to BT.709: HDR or wide colour with labels that say how.
    pub fn needs_conversion(&self) -> bool {
        let labelled = self.primaries != ColourPrimaries::Other
            && self.transfer != ColourTransfer::Other
            && !matches!(self.matrix, ColourMatrix::Unspecified | ColourMatrix::Other);
        labelled && (self.is_hdr() || self.primaries != ColourPrimaries::Bt709)
    }

    /// Primaries, transfer and matrix as the numbers of ITU-T H.273. 2 stands for unknown.
    pub fn numbers(&self) -> (u8, u8, u8) {
        let primaries = match self.primaries {
            ColourPrimaries::Bt709 => 1,
            ColourPrimaries::Bt2020 => 9,
            ColourPrimaries::DisplayP3 => 12,
            ColourPrimaries::Other => 2,
        };
        let transfer = match self.transfer {
            ColourTransfer::Bt709 => 1,
            ColourTransfer::Srgb => 13,
            ColourTransfer::Pq => 16,
            ColourTransfer::Hlg => 18,
            ColourTransfer::Other => 2,
        };
        let matrix = match self.matrix {
            ColourMatrix::Bt709 => 1,
            ColourMatrix::Bt601 => 6,
            ColourMatrix::Bt2020Ncl => 9,
            ColourMatrix::Rgb => 0,
            ColourMatrix::Unspecified | ColourMatrix::Other => 2,
        };
        (primaries, transfer, matrix)
    }

    /// Content peak in nits: MaxCLL, else mastering maximum, else 1000. Zero counts as absent.
    pub fn peak_nits(&self) -> u32 {
        [self.max_cll_nits, self.mastering_max_nits]
            .into_iter()
            .flatten()
            .find(|&nits| nits > 0)
            .unwrap_or(1000)
    }
}

/// Whether HDR video is converted to SDR when it is decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HdrToSdr {
    /// Convert HDR streams to BT.709 SDR; leave other streams unchanged.
    #[default]
    Automatic,
    /// Keep the legacy conversion for every stream.
    Off,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    /// Displayed size: the stored size with `rotation` applied.
    pub width: u32,
    pub height: u32,
    pub coded_width: u32,
    pub coded_height: u32,
    /// `None` for variable-frame-rate streams that report no constant rate.
    pub frame_rate: Option<FrameRate>,
    pub codec: String,
    pub rotation: Rotation,
    pub pixel_format: String,
    pub has_alpha: bool,
    pub bit_depth: u8,
    pub duration: Option<Ticks>,
    pub colour: ColourInfo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub codec: String,
    pub duration: Option<Ticks>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub container: String,
    pub duration: Ticks,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
    pub streams: Vec<StreamInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_snaps_to_quarter_turns() {
        assert_eq!(Rotation::from_degrees(0.0), Rotation::None);
        assert_eq!(Rotation::from_degrees(90.0), Rotation::Quarter);
        assert_eq!(Rotation::from_degrees(-90.0), Rotation::ThreeQuarter);
        assert_eq!(Rotation::from_degrees(180.4), Rotation::Half);
        assert_eq!(Rotation::from_degrees(270.0), Rotation::ThreeQuarter);
        assert_eq!(Rotation::from_degrees(360.0), Rotation::None);
        assert_eq!(Rotation::from_degrees(-450.0), Rotation::ThreeQuarter);
        assert_eq!(Rotation::from_degrees(44.0), Rotation::None);
        assert_eq!(Rotation::from_degrees(46.0), Rotation::Quarter);
        assert_eq!(Rotation::from_degrees(f64::NAN), Rotation::None);
        assert_eq!(Rotation::from_degrees(f64::INFINITY), Rotation::None);
        assert_eq!(Rotation::from_degrees(1e300), Rotation::None);
    }

    #[test]
    fn rotation_degrees_and_axes() {
        assert_eq!(Rotation::None.degrees(), 0);
        assert_eq!(Rotation::Quarter.degrees(), 90);
        assert_eq!(Rotation::Half.degrees(), 180);
        assert_eq!(Rotation::ThreeQuarter.degrees(), 270);
        assert!(Rotation::Quarter.swaps_axes() && Rotation::ThreeQuarter.swaps_axes());
        assert!(!Rotation::None.swaps_axes() && !Rotation::Half.swaps_axes());
        assert_eq!(HwPolicy::default(), HwPolicy::Auto);
    }
}
