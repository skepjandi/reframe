//! The output canvas: size, frame rate, background, and aspect-ratio presets.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::project::{Id, ProjectError};
use crate::time::FrameRate;
use crate::visual::in_range;

pub const MAX_DIMENSION: u32 = 8192;
pub const MIN_DIMENSION: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Background {
    Solid(Rgba),
    /// A blurred, enlarged copy of the main track; `radius` in percent of the canvas width.
    BlurMain {
        radius: f64,
    },
    Image {
        asset: Id,
    },
}

impl Default for Background {
    fn default() -> Self {
        Background::Solid(Rgba::BLACK)
    }
}

impl Background {
    pub fn validate_value(&self) -> bool {
        match self {
            Background::BlurMain { radius } => in_range(*radius, 0.0, 100.0),
            Background::Solid(_) | Background::Image { .. } => true,
        }
    }
}

/// The brightness and colours a project can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ColorRange {
    /// What every screen shows (BT.709).
    #[default]
    Normal,
    /// Highlights brighter than white, and more saturated colours (BT.2020).
    Hdr,
}

/// How finely colours are calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ColorPrecision {
    /// 256 levels per channel.
    #[default]
    Standard,
    /// More than 1,024 levels, for 10-bit video and strong grading. Slower, and twice the memory.
    High,
}

/// How pictures are averaged: in transparency, blurs and resizing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ColorBlending {
    /// By their stored values, as most editors do.
    #[default]
    Classic,
    /// By their light, as a camera would see it.
    Light,
}

/// The colours of a project. HDR and blending by light always use [`ColorPrecision::High`]; see
/// [`ColorSettings::is_high_precision`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ColorSettings {
    #[serde(default)]
    pub range: ColorRange,
    #[serde(default)]
    pub precision: ColorPrecision,
    #[serde(default)]
    pub blending: ColorBlending,
}

impl ColorSettings {
    /// Whether pictures are calculated in more than 8 bits. Bytes have too few dark levels for
    /// blending by light, and no room for highlights.
    pub fn is_high_precision(&self) -> bool {
        self.range == ColorRange::Hdr
            || self.precision == ColorPrecision::High
            || self.blending == ColorBlending::Light
    }

    fn is_default(&self) -> bool {
        *self == ColorSettings::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    #[serde(default, skip_serializing_if = "is_default_background")]
    pub background: Background,
    #[serde(default, skip_serializing_if = "ColorSettings::is_default")]
    pub color: ColorSettings,
}

fn is_default_background(background: &Background) -> bool {
    *background == Background::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AspectPreset {
    /// 9:16 vertical short-form video.
    Vertical9x16,
    Landscape16x9,
    Square1x1,
    Portrait4x5,
    Landscape4x3,
    Portrait3x4,
    Ultrawide21x9,
    /// 2.35:1 cinema scope.
    Cinema2_35,
    Custom {
        width: u32,
        height: u32,
    },
}

impl AspectPreset {
    pub const NAMED: [AspectPreset; 8] = [
        AspectPreset::Vertical9x16,
        AspectPreset::Landscape16x9,
        AspectPreset::Square1x1,
        AspectPreset::Portrait4x5,
        AspectPreset::Landscape4x3,
        AspectPreset::Portrait3x4,
        AspectPreset::Ultrawide21x9,
        AspectPreset::Cinema2_35,
    ];

    /// Width and height of the ratio.
    pub fn ratio(self) -> (u32, u32) {
        match self {
            AspectPreset::Vertical9x16 => (9, 16),
            AspectPreset::Landscape16x9 => (16, 9),
            AspectPreset::Square1x1 => (1, 1),
            AspectPreset::Portrait4x5 => (4, 5),
            AspectPreset::Landscape4x3 => (4, 3),
            AspectPreset::Portrait3x4 => (3, 4),
            AspectPreset::Ultrawide21x9 => (21, 9),
            AspectPreset::Cinema2_35 => (47, 20),
            AspectPreset::Custom { width, height } => (width, height),
        }
    }

    /// The canvas size whose longer side is `long_side` pixels (rounded to an even number).
    pub fn size_for_long_side(self, long_side: u32) -> Result<(u32, u32), ProjectError> {
        let (rw, rh) = self.ratio();
        let bad = |w, h| ProjectError::BadCanvas {
            width: w,
            height: h,
        };
        if rw == 0 || rh == 0 {
            return Err(bad(rw, rh));
        }
        let (long, short) = (rw.max(rh), rw.min(rh));
        let scaled =
            (u64::from(long_side) * u64::from(short) + u64::from(long) / 2) / u64::from(long);
        let short_side = u32::try_from(scaled).map_err(|_| bad(long_side, long_side))? & !1;
        let (w, h) = if rw >= rh {
            (long_side & !1, short_side)
        } else {
            (short_side, long_side & !1)
        };
        let ok = |s: u32| (MIN_DIMENSION..=MAX_DIMENSION).contains(&s);
        if ok(w) && ok(h) {
            Ok((w, h))
        } else {
            Err(bad(w, h))
        }
    }

    /// The named preset whose ratio matches `width:height`, exactly or after the even rounding of
    /// [`AspectPreset::size_for_long_side`], else `Custom`.
    pub fn detect(width: u32, height: u32) -> AspectPreset {
        AspectPreset::NAMED
            .into_iter()
            .find(|p| {
                let (rw, rh) = p.ratio();
                u64::from(width) * u64::from(rh) == u64::from(height) * u64::from(rw)
                    || p.size_for_long_side(width.max(height)) == Ok((width, height))
            })
            .unwrap_or(AspectPreset::Custom { width, height })
    }
}

impl Canvas {
    pub fn new(width: u32, height: u32, frame_rate: FrameRate) -> Canvas {
        Canvas {
            width,
            height,
            frame_rate,
            background: Background::default(),
            color: ColorSettings::default(),
        }
    }

    pub fn from_aspect(
        preset: AspectPreset,
        long_side: u32,
        frame_rate: FrameRate,
    ) -> Result<Canvas, ProjectError> {
        let (width, height) = preset.size_for_long_side(long_side)?;
        Ok(Canvas::new(width, height, frame_rate))
    }

    pub fn aspect(&self) -> AspectPreset {
        AspectPreset::detect(self.width, self.height)
    }

    pub fn validate_size(&self) -> Result<(), ProjectError> {
        let side_ok = |s: u32| (MIN_DIMENSION..=MAX_DIMENSION).contains(&s) && s.is_multiple_of(2);
        if side_ok(self.width) && side_ok(self.height) {
            Ok(())
        } else {
            Err(ProjectError::BadCanvas {
                width: self.width,
                height: self.height,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_produce_expected_sizes() {
        let cases = [
            (AspectPreset::Vertical9x16, 1920, (1080, 1920)),
            (AspectPreset::Landscape16x9, 1920, (1920, 1080)),
            (AspectPreset::Square1x1, 1080, (1080, 1080)),
            (AspectPreset::Portrait4x5, 1350, (1080, 1350)),
            (AspectPreset::Landscape4x3, 1440, (1440, 1080)),
            (AspectPreset::Portrait3x4, 1440, (1080, 1440)),
            (AspectPreset::Ultrawide21x9, 2520, (2520, 1080)),
            (AspectPreset::Cinema2_35, 2350, (2350, 1000)),
            (
                AspectPreset::Custom {
                    width: 5,
                    height: 2,
                },
                1000,
                (1000, 400),
            ),
        ];
        for (preset, long, expected) in cases {
            assert_eq!(
                preset.size_for_long_side(long).unwrap(),
                expected,
                "{preset:?}"
            );
        }
    }

    #[test]
    fn sizes_are_even_and_bounded() {
        assert_eq!(
            AspectPreset::Vertical9x16
                .size_for_long_side(1921)
                .unwrap()
                .1
                % 2,
            0
        );
        assert!(AspectPreset::Landscape16x9.size_for_long_side(10).is_err());
        assert!(
            AspectPreset::Landscape16x9
                .size_for_long_side(9000)
                .is_err()
        );
        assert!(
            AspectPreset::Custom {
                width: 0,
                height: 1
            }
            .size_for_long_side(1000)
            .is_err()
        );
        assert!(
            AspectPreset::Custom {
                width: 1,
                height: 100
            }
            .size_for_long_side(1000)
            .is_err()
        );
        assert!(
            AspectPreset::Landscape16x9
                .size_for_long_side(u32::MAX)
                .is_err()
        );
    }

    #[test]
    fn detection_round_trips() {
        for preset in AspectPreset::NAMED {
            let (w, h) = preset.size_for_long_side(2350).unwrap_or((0, 0));
            if w == 0 {
                continue;
            }
            assert_eq!(AspectPreset::detect(w, h), preset);
        }
        assert_eq!(AspectPreset::detect(1080, 1920), AspectPreset::Vertical9x16);
        assert_eq!(AspectPreset::detect(1000, 1000), AspectPreset::Square1x1);
        assert_eq!(
            AspectPreset::detect(1234, 800),
            AspectPreset::Custom {
                width: 1234,
                height: 800
            }
        );
    }

    #[test]
    fn canvas_construction_and_validation() {
        let canvas =
            Canvas::from_aspect(AspectPreset::Vertical9x16, 1920, FrameRate::FPS_30).unwrap();
        assert_eq!((canvas.width, canvas.height), (1080, 1920));
        assert_eq!(canvas.aspect(), AspectPreset::Vertical9x16);
        assert!(canvas.validate_size().is_ok());
        assert!(
            Canvas::new(1081, 1920, FrameRate::FPS_30)
                .validate_size()
                .is_err()
        );
        assert!(
            Canvas::new(8194, 1920, FrameRate::FPS_30)
                .validate_size()
                .is_err()
        );
        assert!(Canvas::from_aspect(AspectPreset::Square1x1, 5, FrameRate::FPS_30).is_err());
    }

    #[test]
    fn normal_colours_are_not_written_and_hdr_comes_back() {
        let mut canvas = Canvas::new(1080, 1920, FrameRate::FPS_30);
        assert!(!serde_json::to_string(&canvas).unwrap().contains("color"));
        canvas.color.range = ColorRange::Hdr;
        let json = serde_json::to_string(&canvas).unwrap();
        assert_eq!(serde_json::from_str::<Canvas>(&json).unwrap(), canvas);
        let unknown = json.replace("\"hdr\"", "\"dolby\"");
        assert!(serde_json::from_str::<Canvas>(&unknown).is_err());
    }

    #[test]
    fn hdr_and_light_need_high_precision() {
        let normal = ColorSettings::default();
        assert!(!normal.is_high_precision());
        let settings = [
            ColorSettings {
                range: ColorRange::Hdr,
                ..normal
            },
            ColorSettings {
                precision: ColorPrecision::High,
                ..normal
            },
            ColorSettings {
                blending: ColorBlending::Light,
                ..normal
            },
        ];
        assert!(settings.iter().all(ColorSettings::is_high_precision));
    }

    #[test]
    fn background_serde_and_validation() {
        assert!(Background::default().validate_value());
        assert!(Background::BlurMain { radius: 50.0 }.validate_value());
        assert!(!Background::BlurMain { radius: 500.0 }.validate_value());
        assert!(!Background::BlurMain { radius: f64::NAN }.validate_value());
        assert!(Background::Image { asset: Id(2) }.validate_value());
        let canvas = Canvas::new(1080, 1920, FrameRate::FPS_30);
        assert!(
            !serde_json::to_string(&canvas)
                .unwrap()
                .contains("background")
        );
        for bg in [
            Background::Solid(Rgba::WHITE),
            Background::BlurMain { radius: 20.0 },
            Background::Image { asset: Id(9) },
        ] {
            let json = serde_json::to_string(&bg).unwrap();
            assert_eq!(serde_json::from_str::<Background>(&json).unwrap(), bg);
        }
    }
}
