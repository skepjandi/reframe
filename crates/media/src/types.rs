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
