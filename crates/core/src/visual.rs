//! Per-clip visual properties: transform, blend, masks, keying, color adjustments, filters,
//! transitions and animation presets. Plain data with range validation; the engine renders it.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::effects::valid_identifier;
use crate::keyframe::Interpolation;
use crate::time::Ticks;

/// A validation failure: the name of the offending field.
pub type FieldResult = Result<(), &'static str>;

pub fn in_range(value: f64, min: f64, max: f64) -> bool {
    value.is_finite() && value >= min && value <= max
}

pub fn check(ok: bool, field: &'static str) -> FieldResult {
    if ok { Ok(()) } else { Err(field) }
}

pub fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct CropRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Default for CropRect {
    fn default() -> Self {
        CropRect {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        }
    }
}

impl CropRect {
    pub fn validate(&self) -> FieldResult {
        let sides = [self.left, self.top, self.right, self.bottom];
        check(sides.iter().all(|s| in_range(*s, 0.0, 0.99)), "crop")?;
        check(
            self.left + self.right <= 0.99 && self.top + self.bottom <= 0.99,
            "crop",
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Transform {
    /// Offset of the clip's anchor from the canvas center, in canvas pixels.
    pub position_x: f64,
    pub position_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    /// Clockwise degrees.
    pub rotation: f64,
    /// Anchor inside the clip, 0..1 on each axis (0.5, 0.5 = center).
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub crop: CropRect,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            position_x: 0.0,
            position_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            anchor_x: 0.5,
            anchor_y: 0.5,
            flip_h: false,
            flip_v: false,
            crop: CropRect::default(),
        }
    }
}

impl Transform {
    pub fn validate(&self) -> FieldResult {
        check(
            in_range(self.position_x, -100_000.0, 100_000.0),
            "position_x",
        )?;
        check(
            in_range(self.position_y, -100_000.0, 100_000.0),
            "position_y",
        )?;
        check(in_range(self.scale_x, 0.01, 100.0), "scale_x")?;
        check(in_range(self.scale_y, 0.01, 100.0), "scale_y")?;
        check(in_range(self.rotation, -3600.0, 3600.0), "rotation")?;
        check(in_range(self.anchor_x, 0.0, 1.0), "anchor_x")?;
        check(in_range(self.anchor_y, 0.0, 1.0), "anchor_y")?;
        self.crop.validate()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Add,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [BlendMode; 17] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Add,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A vertex of a custom mask path, in clip-normalized coordinates (0..1 spans the clip). Handles
/// are offsets from the vertex; a vertex with neither handle is a corner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PathPoint {
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_in: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_out: Option<Point>,
}

pub const MAX_PATH_POINTS: usize = 256;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MaskShape {
    Linear,
    Mirror,
    Circle,
    Rectangle {
        corner_radius: f64,
    },
    Heart,
    Star {
        points: u8,
        inner_ratio: f64,
    },
    /// A closed polygon or bezier path.
    Path {
        points: Vec<PathPoint>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Mask {
    pub shape: MaskShape,
    /// Center within the clip, 0..1.
    #[serde(default = "half")]
    pub center_x: f64,
    #[serde(default = "half")]
    pub center_y: f64,
    /// Size as a fraction of the clip.
    #[serde(default = "one")]
    pub width: f64,
    #[serde(default = "one")]
    pub height: f64,
    #[serde(default)]
    pub rotation: f64,
    /// Edge softness as a percentage of the shorter side, 0 to 100.
    #[serde(default)]
    pub feather: f64,
    #[serde(default)]
    pub invert: bool,
    /// Grow (positive) or shrink (negative) the mask, in percent of the shorter side.
    #[serde(default)]
    pub expansion: f64,
}

fn half() -> f64 {
    0.5
}

fn one() -> f64 {
    1.0
}

impl Mask {
    pub fn new(shape: MaskShape) -> Mask {
        Mask {
            shape,
            center_x: 0.5,
            center_y: 0.5,
            width: 1.0,
            height: 1.0,
            rotation: 0.0,
            feather: 0.0,
            invert: false,
            expansion: 0.0,
        }
    }

    pub fn validate(&self) -> FieldResult {
        check(in_range(self.center_x, 0.0, 1.0), "mask.center_x")?;
        check(in_range(self.center_y, 0.0, 1.0), "mask.center_y")?;
        check(in_range(self.width, 0.001, 10.0), "mask.width")?;
        check(in_range(self.height, 0.001, 10.0), "mask.height")?;
        check(in_range(self.rotation, -3600.0, 3600.0), "mask.rotation")?;
        check(in_range(self.feather, 0.0, 100.0), "mask.feather")?;
        check(in_range(self.expansion, -100.0, 100.0), "mask.expansion")?;
        match &self.shape {
            MaskShape::Rectangle { corner_radius } => {
                check(in_range(*corner_radius, 0.0, 1.0), "mask.corner_radius")
            }
            MaskShape::Star {
                points,
                inner_ratio,
            } => {
                check((3..=12).contains(points), "mask.points")?;
                check(in_range(*inner_ratio, 0.05, 0.95), "mask.inner_ratio")
            }
            MaskShape::Path { points } => {
                check((3..=MAX_PATH_POINTS).contains(&points.len()), "mask.path")?;
                let coord = |v: f64| in_range(v, -2.0, 3.0);
                let offset = |p: &Option<Point>| {
                    p.is_none_or(|p| in_range(p.x, -4.0, 4.0) && in_range(p.y, -4.0, 4.0))
                };
                for point in points {
                    check(coord(point.x) && coord(point.y), "mask.path")?;
                    check(
                        offset(&point.handle_in) && offset(&point.handle_out),
                        "mask.path",
                    )?;
                }
                Ok(())
            }
            MaskShape::Linear | MaskShape::Mirror | MaskShape::Circle | MaskShape::Heart => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ChromaKey {
    pub color: Rgba,
    /// How far from the key color still counts as background, 0 to 100.
    pub intensity: f64,
    /// Shadow retention, 0 to 100.
    #[serde(default)]
    pub shadow: f64,
}

impl ChromaKey {
    pub fn validate(&self) -> FieldResult {
        check(in_range(self.intensity, 0.0, 100.0), "chroma_key.intensity")?;
        check(in_range(self.shadow, 0.0, 100.0), "chroma_key.shadow")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HslRange {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Magenta,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct HslQualifier {
    pub range: HslRange,
    #[serde(default)]
    pub hue: f64,
    #[serde(default)]
    pub saturation: f64,
    #[serde(default)]
    pub luminance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
}

/// Tone curves; an empty list is the identity. Points have strictly increasing `x` in 0..1.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Curves {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub master: Vec<CurvePoint>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub red: Vec<CurvePoint>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub green: Vec<CurvePoint>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blue: Vec<CurvePoint>,
}

pub const MAX_CURVE_POINTS: usize = 32;

impl Curves {
    pub fn validate(&self) -> FieldResult {
        for points in [&self.master, &self.red, &self.green, &self.blue] {
            check(points.len() <= MAX_CURVE_POINTS, "curves")?;
            check(
                points
                    .iter()
                    .all(|p| in_range(p.x, 0.0, 1.0) && in_range(p.y, 0.0, 1.0)),
                "curves",
            )?;
            check(points.windows(2).all(|w| w[0].x < w[1].x), "curves")?;
        }
        Ok(())
    }

    /// Evaluate one channel's curve (piecewise linear through the points); identity if empty.
    pub fn eval(points: &[CurvePoint], x: f64) -> f64 {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return x;
        };
        if x <= first.x {
            return first.y;
        }
        if x >= last.x {
            return last.y;
        }
        let after = points.partition_point(|p| p.x <= x);
        let (a, b) = (points[after - 1], points[after]);
        a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Adjustments {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub exposure: f64,
    pub temperature: f64,
    pub tint: f64,
    pub highlights: f64,
    pub shadows: f64,
    /// 0 to 100.
    pub sharpen: f64,
    /// 0 to 100.
    pub vignette: f64,
    /// 0 to 100.
    pub grain: f64,
    /// -180 to 180 degrees.
    pub hue: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hsl: Vec<HslQualifier>,
    #[serde(skip_serializing_if = "is_default")]
    pub curves: Curves,
}

/// The scalar adjustment parameters, which are the keyframeable ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AdjustmentParam {
    Brightness,
    Contrast,
    Saturation,
    Exposure,
    Temperature,
    Tint,
    Highlights,
    Shadows,
    Sharpen,
    Vignette,
    Grain,
    Hue,
}

impl AdjustmentParam {
    pub const ALL: [AdjustmentParam; 12] = [
        AdjustmentParam::Brightness,
        AdjustmentParam::Contrast,
        AdjustmentParam::Saturation,
        AdjustmentParam::Exposure,
        AdjustmentParam::Temperature,
        AdjustmentParam::Tint,
        AdjustmentParam::Highlights,
        AdjustmentParam::Shadows,
        AdjustmentParam::Sharpen,
        AdjustmentParam::Vignette,
        AdjustmentParam::Grain,
        AdjustmentParam::Hue,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AdjustmentParam::Brightness => "brightness",
            AdjustmentParam::Contrast => "contrast",
            AdjustmentParam::Saturation => "saturation",
            AdjustmentParam::Exposure => "exposure",
            AdjustmentParam::Temperature => "temperature",
            AdjustmentParam::Tint => "tint",
            AdjustmentParam::Highlights => "highlights",
            AdjustmentParam::Shadows => "shadows",
            AdjustmentParam::Sharpen => "sharpen",
            AdjustmentParam::Vignette => "vignette",
            AdjustmentParam::Grain => "grain",
            AdjustmentParam::Hue => "hue",
        }
    }

    pub fn from_name(name: &str) -> Option<AdjustmentParam> {
        AdjustmentParam::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn range(self) -> (f64, f64) {
        match self {
            AdjustmentParam::Sharpen | AdjustmentParam::Vignette | AdjustmentParam::Grain => {
                (0.0, 100.0)
            }
            AdjustmentParam::Hue => (-180.0, 180.0),
            _ => (-100.0, 100.0),
        }
    }
}

pub const MAX_HSL_QUALIFIERS: usize = 8;

impl Adjustments {
    pub fn get(&self, param: AdjustmentParam) -> f64 {
        match param {
            AdjustmentParam::Brightness => self.brightness,
            AdjustmentParam::Contrast => self.contrast,
            AdjustmentParam::Saturation => self.saturation,
            AdjustmentParam::Exposure => self.exposure,
            AdjustmentParam::Temperature => self.temperature,
            AdjustmentParam::Tint => self.tint,
            AdjustmentParam::Highlights => self.highlights,
            AdjustmentParam::Shadows => self.shadows,
            AdjustmentParam::Sharpen => self.sharpen,
            AdjustmentParam::Vignette => self.vignette,
            AdjustmentParam::Grain => self.grain,
            AdjustmentParam::Hue => self.hue,
        }
    }

    pub fn set(&mut self, param: AdjustmentParam, value: f64) {
        let slot = match param {
            AdjustmentParam::Brightness => &mut self.brightness,
            AdjustmentParam::Contrast => &mut self.contrast,
            AdjustmentParam::Saturation => &mut self.saturation,
            AdjustmentParam::Exposure => &mut self.exposure,
            AdjustmentParam::Temperature => &mut self.temperature,
            AdjustmentParam::Tint => &mut self.tint,
            AdjustmentParam::Highlights => &mut self.highlights,
            AdjustmentParam::Shadows => &mut self.shadows,
            AdjustmentParam::Sharpen => &mut self.sharpen,
            AdjustmentParam::Vignette => &mut self.vignette,
            AdjustmentParam::Grain => &mut self.grain,
            AdjustmentParam::Hue => &mut self.hue,
        };
        *slot = value;
    }

    pub fn validate(&self) -> FieldResult {
        for param in AdjustmentParam::ALL {
            let (min, max) = param.range();
            check(in_range(self.get(param), min, max), param.name())?;
        }
        check(self.hsl.len() <= MAX_HSL_QUALIFIERS, "hsl")?;
        for q in &self.hsl {
            let ok = [q.hue, q.saturation, q.luminance]
                .iter()
                .all(|v| in_range(*v, -100.0, 100.0));
            check(ok, "hsl")?;
        }
        let mut ranges: Vec<_> = self.hsl.iter().map(|q| q.range).collect();
        ranges.sort();
        check(ranges.windows(2).all(|w| w[0] != w[1]), "hsl")?;
        self.curves.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub id: String,
    #[serde(default = "one")]
    pub intensity: f64,
}

impl Filter {
    pub fn validate(&self) -> FieldResult {
        check(valid_identifier(&self.id), "filter.id")?;
        check(in_range(self.intensity, 0.0, 1.0), "filter.intensity")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub kind: String,
    pub duration: Ticks,
    #[serde(default = "linear")]
    pub ease: Interpolation,
}

fn linear() -> Interpolation {
    Interpolation::Linear
}

impl Transition {
    pub fn validate(&self) -> FieldResult {
        check(valid_identifier(&self.kind), "transition.kind")?;
        check(self.duration > Ticks::ZERO, "transition.duration")?;
        check(self.ease.validate().is_ok(), "transition.ease")
    }
}

/// An in, out or loop animation preset: an id the engine defines plus how long it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Animation {
    pub id: String,
    pub duration: Ticks,
}

impl Animation {
    pub fn validate(&self) -> FieldResult {
        check(valid_identifier(&self.id), "animation.id")?;
        check(self.duration > Ticks::ZERO, "animation.duration")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_transform_is_identity_and_valid() {
        let t = Transform::default();
        assert_eq!(t.validate(), Ok(()));
        assert_eq!((t.scale_x, t.anchor_x, t.rotation), (1.0, 0.5, 0.0));
    }

    #[test]
    fn transform_bounds() {
        let bad = |f: &dyn Fn(&mut Transform)| {
            let mut t = Transform::default();
            f(&mut t);
            t.validate()
        };
        assert_eq!(bad(&|t| t.position_x = 1e9), Err("position_x"));
        assert_eq!(bad(&|t| t.position_y = f64::NAN), Err("position_y"));
        assert_eq!(bad(&|t| t.scale_x = 0.0), Err("scale_x"));
        assert_eq!(bad(&|t| t.scale_y = 101.0), Err("scale_y"));
        assert_eq!(bad(&|t| t.rotation = f64::INFINITY), Err("rotation"));
        assert_eq!(bad(&|t| t.anchor_x = -0.1), Err("anchor_x"));
        assert_eq!(bad(&|t| t.anchor_y = 1.1), Err("anchor_y"));
        assert_eq!(bad(&|t| t.crop.left = 0.6), Ok(()));
        assert_eq!(
            bad(&|t| {
                t.crop.left = 0.6;
                t.crop.right = 0.6
            }),
            Err("crop")
        );
        assert_eq!(bad(&|t| t.crop.top = -0.1), Err("crop"));
        assert_eq!(
            bad(&|t| {
                t.crop.top = 0.5;
                t.crop.bottom = 0.5
            }),
            Err("crop")
        );
        assert_eq!(
            bad(&|t| {
                t.scale_x = 100.0;
                t.rotation = 3600.0
            }),
            Ok(())
        );
    }

    #[test]
    fn blend_modes_round_trip_by_name() {
        for mode in BlendMode::ALL {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<BlendMode>(&json).unwrap(), mode);
        }
        assert_eq!(
            serde_json::to_string(&BlendMode::ColorDodge).unwrap(),
            "\"color_dodge\""
        );
        assert_eq!(BlendMode::default(), BlendMode::Normal);
        assert!(serde_json::from_str::<BlendMode>("\"nope\"").is_err());
    }

    fn pt(x: f64, y: f64) -> PathPoint {
        PathPoint {
            x,
            y,
            handle_in: None,
            handle_out: None,
        }
    }

    #[test]
    fn mask_validation_per_shape() {
        for shape in [
            MaskShape::Linear,
            MaskShape::Mirror,
            MaskShape::Circle,
            MaskShape::Heart,
            MaskShape::Rectangle { corner_radius: 0.2 },
            MaskShape::Star {
                points: 5,
                inner_ratio: 0.4,
            },
            MaskShape::Path {
                points: vec![pt(0.0, 0.0), pt(1.0, 0.0), pt(0.5, 1.0)],
            },
        ] {
            assert_eq!(Mask::new(shape).validate(), Ok(()));
        }
        let bad_shapes = [
            (
                MaskShape::Rectangle { corner_radius: 2.0 },
                "mask.corner_radius",
            ),
            (
                MaskShape::Star {
                    points: 2,
                    inner_ratio: 0.4,
                },
                "mask.points",
            ),
            (
                MaskShape::Star {
                    points: 13,
                    inner_ratio: 0.4,
                },
                "mask.points",
            ),
            (
                MaskShape::Star {
                    points: 5,
                    inner_ratio: 1.0,
                },
                "mask.inner_ratio",
            ),
            (
                MaskShape::Path {
                    points: vec![pt(0.0, 0.0), pt(1.0, 1.0)],
                },
                "mask.path",
            ),
            (
                MaskShape::Path {
                    points: vec![pt(0.0, 0.0), pt(f64::NAN, 0.0), pt(1.0, 1.0)],
                },
                "mask.path",
            ),
            (
                MaskShape::Path {
                    points: (0..=MAX_PATH_POINTS)
                        .map(|i| pt(i as f64 / 300.0, 0.5))
                        .collect(),
                },
                "mask.path",
            ),
        ];
        for (shape, field) in bad_shapes {
            assert_eq!(Mask::new(shape).validate(), Err(field));
        }
        let mut with_handle = pt(0.5, 0.5);
        with_handle.handle_out = Some(Point { x: 9.0, y: 0.0 });
        let path = MaskShape::Path {
            points: vec![pt(0.0, 0.0), pt(1.0, 0.0), with_handle],
        };
        assert_eq!(Mask::new(path).validate(), Err("mask.path"));

        let tweak = |f: &dyn Fn(&mut Mask)| {
            let mut m = Mask::new(MaskShape::Circle);
            f(&mut m);
            m.validate()
        };
        assert_eq!(tweak(&|m| m.center_x = 2.0), Err("mask.center_x"));
        assert_eq!(tweak(&|m| m.center_y = -1.0), Err("mask.center_y"));
        assert_eq!(tweak(&|m| m.width = 0.0), Err("mask.width"));
        assert_eq!(tweak(&|m| m.height = 11.0), Err("mask.height"));
        assert_eq!(tweak(&|m| m.rotation = f64::NAN), Err("mask.rotation"));
        assert_eq!(tweak(&|m| m.feather = 101.0), Err("mask.feather"));
        assert_eq!(tweak(&|m| m.expansion = -101.0), Err("mask.expansion"));
        assert_eq!(
            tweak(&|m| {
                m.invert = true;
                m.feather = 100.0
            }),
            Ok(())
        );
    }

    #[test]
    fn mask_json_defaults() {
        let mask: Mask = serde_json::from_str(r#"{"shape":"circle"}"#).unwrap();
        assert_eq!(mask, Mask::new(MaskShape::Circle));
        let star: Mask =
            serde_json::from_str(r#"{"shape":{"star":{"points":5,"inner_ratio":0.5}}}"#).unwrap();
        assert!(matches!(star.shape, MaskShape::Star { points: 5, .. }));
    }

    #[test]
    fn chroma_key_bounds() {
        let ok = ChromaKey {
            color: Rgba::GREEN,
            intensity: 40.0,
            shadow: 10.0,
        };
        assert_eq!(ok.validate(), Ok(()));
        assert_eq!(
            ChromaKey {
                intensity: 101.0,
                ..ok
            }
            .validate(),
            Err("chroma_key.intensity")
        );
        assert_eq!(
            ChromaKey {
                shadow: f64::NAN,
                ..ok
            }
            .validate(),
            Err("chroma_key.shadow")
        );
    }

    #[test]
    fn adjustments_validate_every_parameter() {
        assert_eq!(Adjustments::default().validate(), Ok(()));
        for param in AdjustmentParam::ALL {
            let (min, max) = param.range();
            let mut a = Adjustments::default();
            a.set(param, max);
            assert_eq!(a.validate(), Ok(()), "{param:?}");
            assert_eq!(a.get(param), max);
            a.set(param, min);
            assert_eq!(a.validate(), Ok(()));
            a.set(param, max + 1.0);
            assert_eq!(a.validate(), Err(param.name()));
            a.set(param, f64::NAN);
            assert_eq!(a.validate(), Err(param.name()));
            assert_eq!(AdjustmentParam::from_name(param.name()), Some(param));
        }
        assert_eq!(AdjustmentParam::from_name("bogus"), None);
        let mut a = Adjustments {
            hsl: vec![HslQualifier {
                range: HslRange::Red,
                hue: 0.0,
                saturation: 200.0,
                luminance: 0.0,
            }],
            ..Adjustments::default()
        };
        assert_eq!(a.validate(), Err("hsl"));
        let q = |range| HslQualifier {
            range,
            hue: 1.0,
            saturation: 1.0,
            luminance: 1.0,
        };
        a.hsl = vec![q(HslRange::Red), q(HslRange::Red)];
        assert_eq!(a.validate(), Err("hsl"));
        a.hsl = vec![q(HslRange::Red), q(HslRange::Blue)];
        assert_eq!(a.validate(), Ok(()));
        a.hsl = [
            HslRange::Red,
            HslRange::Orange,
            HslRange::Yellow,
            HslRange::Green,
            HslRange::Cyan,
            HslRange::Blue,
            HslRange::Purple,
            HslRange::Magenta,
        ]
        .into_iter()
        .map(q)
        .chain(std::iter::once(q(HslRange::Red)))
        .collect();
        assert_eq!(a.validate(), Err("hsl"));
    }

    #[test]
    fn curves_validate_and_evaluate() {
        let c = |x, y| CurvePoint { x, y };
        let mut curves = Curves::default();
        assert_eq!(curves.validate(), Ok(()));
        assert_eq!(Curves::eval(&curves.master, 0.3), 0.3);
        curves.master = vec![c(0.0, 0.0), c(0.5, 0.25), c(1.0, 1.0)];
        assert_eq!(curves.validate(), Ok(()));
        assert!((Curves::eval(&curves.master, 0.25) - 0.125).abs() < 1e-12);
        assert_eq!(Curves::eval(&curves.master, -1.0), 0.0);
        assert_eq!(Curves::eval(&curves.master, 2.0), 1.0);
        assert_eq!(Curves::eval(&curves.master, 0.5), 0.25);
        curves.red = vec![c(0.5, 0.5), c(0.5, 0.6)];
        assert_eq!(curves.validate(), Err("curves"));
        curves.red = vec![c(0.0, 1.5)];
        assert_eq!(curves.validate(), Err("curves"));
        curves.red = (0..=MAX_CURVE_POINTS)
            .map(|i| c(i as f64 / 100.0, 0.5))
            .collect();
        assert_eq!(curves.validate(), Err("curves"));
        curves.red = vec![];
        curves.blue = vec![c(f64::NAN, 0.0)];
        assert_eq!(curves.validate(), Err("curves"));
        let adjustments = Adjustments::default();
        assert!(
            !serde_json::to_string(&adjustments)
                .unwrap()
                .contains("curves")
        );
    }

    #[test]
    fn filter_transition_animation_validation() {
        assert_eq!(
            Filter {
                id: "film.warm".into(),
                intensity: 0.5
            }
            .validate(),
            Ok(())
        );
        assert_eq!(
            Filter {
                id: "Bad Id".into(),
                intensity: 0.5
            }
            .validate(),
            Err("filter.id")
        );
        assert_eq!(
            Filter {
                id: "a".into(),
                intensity: 1.5
            }
            .validate(),
            Err("filter.intensity")
        );
        let t = Transition {
            kind: "dissolve".into(),
            duration: Ticks(10),
            ease: Interpolation::Linear,
        };
        assert_eq!(t.validate(), Ok(()));
        assert_eq!(
            Transition {
                kind: "".into(),
                ..t.clone()
            }
            .validate(),
            Err("transition.kind")
        );
        assert_eq!(
            Transition {
                duration: Ticks(0),
                ..t.clone()
            }
            .validate(),
            Err("transition.duration")
        );
        let bad_ease = Interpolation::Cubic {
            x1: 5.0,
            y1: 0.0,
            x2: 0.0,
            y2: 0.0,
        };
        assert_eq!(
            Transition {
                ease: bad_ease,
                ..t
            }
            .validate(),
            Err("transition.ease")
        );
        assert_eq!(
            Animation {
                id: "fade_in".into(),
                duration: Ticks(1)
            }
            .validate(),
            Ok(())
        );
        assert_eq!(
            Animation {
                id: "x y".into(),
                duration: Ticks(1)
            }
            .validate(),
            Err("animation.id")
        );
        assert_eq!(
            Animation {
                id: "a".into(),
                duration: Ticks(0)
            }
            .validate(),
            Err("animation.duration")
        );
        let f: Filter = serde_json::from_str(r#"{"id":"a"}"#).unwrap();
        assert_eq!(f.intensity, 1.0);
    }
}
