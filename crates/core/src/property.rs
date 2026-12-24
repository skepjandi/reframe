//! Addresses of animatable properties on a clip, written as dotted strings in project files
//! (`opacity`, `transform.position_x`, `audio.volume`, `adjust.brightness`,
//! `effect.<uid>.<param>`, `mask.feather`, `camera.zoom`, `node.<id>.position`).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::camera::CameraParam;
use crate::effects::valid_param_name;
use crate::graphic::NodeProperty;
use crate::keyframe::ValueKind;
use crate::project::Id;
use crate::visual::AdjustmentParam;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MaskParam {
    CenterX,
    CenterY,
    Width,
    Height,
    Rotation,
    Feather,
    Expansion,
}

impl MaskParam {
    pub const ALL: [MaskParam; 7] = [
        MaskParam::CenterX,
        MaskParam::CenterY,
        MaskParam::Width,
        MaskParam::Height,
        MaskParam::Rotation,
        MaskParam::Feather,
        MaskParam::Expansion,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MaskParam::CenterX => "center_x",
            MaskParam::CenterY => "center_y",
            MaskParam::Width => "width",
            MaskParam::Height => "height",
            MaskParam::Rotation => "rotation",
            MaskParam::Feather => "feather",
            MaskParam::Expansion => "expansion",
        }
    }

    pub fn range(self) -> (f64, f64) {
        match self {
            MaskParam::CenterX | MaskParam::CenterY => (0.0, 1.0),
            MaskParam::Width | MaskParam::Height => (0.001, 10.0),
            MaskParam::Rotation => (-3600.0, 3600.0),
            MaskParam::Feather => (0.0, 100.0),
            MaskParam::Expansion => (-100.0, 100.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PropertyPath {
    Opacity,
    PositionX,
    PositionY,
    ScaleX,
    ScaleY,
    Rotation,
    CropLeft,
    CropTop,
    CropRight,
    CropBottom,
    /// Audio gain in dB.
    Volume,
    Pan,
    Adjustment(AdjustmentParam),
    Effect {
        uid: Id,
        param: String,
    },
    Mask(MaskParam),
    FlipH,
    FlipV,
    /// The colour of a text clip's letters.
    TextColor,
    /// How heavy they are, from 100 to 900.
    TextWeight,
    /// Where the camera of a graphic clip looks.
    Camera(CameraParam),
    /// A value of a node of a graphic clip.
    Node {
        node: Id,
        property: NodeProperty,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a property path")]
pub struct PathError(pub String);

/// Keyframed values for effect parameters may be any finite number in this range.
pub const EFFECT_PARAM_RANGE: (f64, f64) = (-1.0e9, 1.0e9);

impl PropertyPath {
    /// Every property that may move over time, except the parameters of effects and the values of nodes.
    pub fn fixed() -> Vec<PropertyPath> {
        let mut paths = vec![
            PropertyPath::Opacity,
            PropertyPath::PositionX,
            PropertyPath::PositionY,
            PropertyPath::ScaleX,
            PropertyPath::ScaleY,
            PropertyPath::Rotation,
            PropertyPath::CropLeft,
            PropertyPath::CropTop,
            PropertyPath::CropRight,
            PropertyPath::CropBottom,
            PropertyPath::Volume,
            PropertyPath::Pan,
            PropertyPath::FlipH,
            PropertyPath::FlipV,
            PropertyPath::TextColor,
            PropertyPath::TextWeight,
        ];
        paths.extend(
            AdjustmentParam::ALL
                .into_iter()
                .map(PropertyPath::Adjustment),
        );
        paths.extend(MaskParam::ALL.into_iter().map(PropertyPath::Mask));
        paths.extend(CameraParam::ALL.into_iter().map(PropertyPath::Camera));
        paths
    }

    /// The legal `[min, max]` of the property (effect parameters get the wide range; a registry
    /// narrows it).
    pub fn range(&self) -> (f64, f64) {
        match self {
            PropertyPath::Opacity => (0.0, 1.0),
            PropertyPath::PositionX | PropertyPath::PositionY => (-100_000.0, 100_000.0),
            PropertyPath::ScaleX | PropertyPath::ScaleY => (0.01, 100.0),
            PropertyPath::Rotation => (-3600.0, 3600.0),
            PropertyPath::CropLeft
            | PropertyPath::CropTop
            | PropertyPath::CropRight
            | PropertyPath::CropBottom => (0.0, 0.99),
            PropertyPath::Volume => (crate::audio::MIN_GAIN_DB, crate::audio::MAX_GAIN_DB),
            PropertyPath::Pan => (-1.0, 1.0),
            PropertyPath::Adjustment(param) => param.range(),
            PropertyPath::Effect { .. } => EFFECT_PARAM_RANGE,
            PropertyPath::Mask(param) => param.range(),
            PropertyPath::Camera(param) => param.range(),
            PropertyPath::Node { property, .. } => property.range(),
            PropertyPath::TextWeight => (100.0, 900.0),
            PropertyPath::FlipH | PropertyPath::FlipV | PropertyPath::TextColor => (0.0, 1.0),
        }
    }

    /// What a keyframe of this property holds.
    pub fn kind(&self) -> ValueKind {
        match self {
            PropertyPath::FlipH | PropertyPath::FlipV => ValueKind::Switch,
            PropertyPath::TextColor => ValueKind::Color,
            PropertyPath::Node { property, .. } => property.kind(),
            _ => ValueKind::Number,
        }
    }
}

impl fmt::Display for PropertyPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PropertyPath::Opacity => f.write_str("opacity"),
            PropertyPath::PositionX => f.write_str("transform.position_x"),
            PropertyPath::PositionY => f.write_str("transform.position_y"),
            PropertyPath::ScaleX => f.write_str("transform.scale_x"),
            PropertyPath::ScaleY => f.write_str("transform.scale_y"),
            PropertyPath::Rotation => f.write_str("transform.rotation"),
            PropertyPath::CropLeft => f.write_str("transform.crop.left"),
            PropertyPath::CropTop => f.write_str("transform.crop.top"),
            PropertyPath::CropRight => f.write_str("transform.crop.right"),
            PropertyPath::CropBottom => f.write_str("transform.crop.bottom"),
            PropertyPath::Volume => f.write_str("audio.volume"),
            PropertyPath::Pan => f.write_str("audio.pan"),
            PropertyPath::Adjustment(param) => write!(f, "adjust.{}", param.name()),
            PropertyPath::Effect { uid, param } => write!(f, "effect.{}.{param}", uid.0),
            PropertyPath::Mask(param) => write!(f, "mask.{}", param.name()),
            PropertyPath::Camera(param) => write!(f, "camera.{}", param.name()),
            PropertyPath::FlipH => f.write_str("transform.flip_h"),
            PropertyPath::FlipV => f.write_str("transform.flip_v"),
            PropertyPath::TextColor => f.write_str("text.color"),
            PropertyPath::TextWeight => f.write_str("text.weight"),
            PropertyPath::Node { node, property } => write!(f, "node.{}.{property}", node.0),
        }
    }
}

impl FromStr for PropertyPath {
    type Err = PathError;

    fn from_str(text: &str) -> Result<Self, PathError> {
        let bad = || PathError(text.to_owned());
        let id = |digits: &str| {
            let id = digits.parse::<u64>().ok();
            id.filter(|n| n.to_string() == digits).map(Id)
        };
        Ok(match text {
            "opacity" => PropertyPath::Opacity,
            "transform.position_x" => PropertyPath::PositionX,
            "transform.position_y" => PropertyPath::PositionY,
            "transform.scale_x" => PropertyPath::ScaleX,
            "transform.scale_y" => PropertyPath::ScaleY,
            "transform.rotation" => PropertyPath::Rotation,
            "transform.crop.left" => PropertyPath::CropLeft,
            "transform.crop.top" => PropertyPath::CropTop,
            "transform.crop.right" => PropertyPath::CropRight,
            "transform.crop.bottom" => PropertyPath::CropBottom,
            "audio.volume" => PropertyPath::Volume,
            "audio.pan" => PropertyPath::Pan,
            "transform.flip_h" => PropertyPath::FlipH,
            "transform.flip_v" => PropertyPath::FlipV,
            "text.color" => PropertyPath::TextColor,
            "text.weight" => PropertyPath::TextWeight,
            _ => {
                if let Some(name) = text.strip_prefix("adjust.") {
                    PropertyPath::Adjustment(AdjustmentParam::from_name(name).ok_or_else(bad)?)
                } else if let Some(name) = text.strip_prefix("mask.") {
                    let param = MaskParam::ALL
                        .into_iter()
                        .find(|p| p.name() == name)
                        .ok_or_else(bad)?;
                    PropertyPath::Mask(param)
                } else if let Some(name) = text.strip_prefix("camera.") {
                    let mut all = CameraParam::ALL.into_iter();
                    PropertyPath::Camera(all.find(|p| p.name() == name).ok_or_else(bad)?)
                } else if let Some(rest) = text.strip_prefix("effect.") {
                    let (uid, param) = rest.split_once('.').ok_or_else(bad)?;
                    if !valid_param_name(param) {
                        return Err(bad());
                    }
                    PropertyPath::Effect {
                        uid: id(uid).ok_or_else(bad)?,
                        param: param.to_owned(),
                    }
                } else if let Some(rest) = text.strip_prefix("node.") {
                    let (node, name) = rest.split_once('.').ok_or_else(bad)?;
                    PropertyPath::Node {
                        node: id(node).ok_or_else(bad)?,
                        property: name.parse().map_err(|()| bad())?,
                    }
                } else {
                    return Err(bad());
                }
            }
        })
    }
}

impl Serialize for PropertyPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PropertyPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_paths() -> Vec<PropertyPath> {
        let mut paths = PropertyPath::fixed();
        paths.push(PropertyPath::Effect {
            uid: Id(12),
            param: "radius".into(),
        });
        paths.extend(NodeProperty::ALL.into_iter().map(|property| {
            let node = Id(3);
            PropertyPath::Node { node, property }
        }));
        paths
    }

    #[test]
    fn every_path_round_trips_through_text_and_json() {
        for path in all_paths() {
            let text = path.to_string();
            assert_eq!(text.parse::<PropertyPath>().unwrap(), path, "{text}");
            let json = serde_json::to_string(&path).unwrap();
            assert_eq!(serde_json::from_str::<PropertyPath>(&json).unwrap(), path);
            let (min, max) = path.range();
            assert!(min < max);
        }
    }

    #[test]
    fn garbage_paths_are_rejected() {
        for bad in [
            "",
            "opacity ",
            "Opacity",
            "transform",
            "transform.x",
            "adjust.",
            "adjust.bogus",
            "mask.bogus",
            "effect.",
            "effect.1",
            "effect.1.",
            "effect.x.radius",
            "effect.01.radius",
            "effect.1.Bad",
            "effect.-1.a",
            "effect.99999999999999999999.a",
        ] {
            assert!(bad.parse::<PropertyPath>().is_err(), "{bad:?}");
        }
        assert!(serde_json::from_str::<PropertyPath>("5").is_err());
    }

    #[test]
    fn works_as_a_json_map_key() {
        let mut map = std::collections::BTreeMap::new();
        map.insert(PropertyPath::Opacity, 1);
        map.insert(
            PropertyPath::Effect {
                uid: Id(3),
                param: "x".into(),
            },
            2,
        );
        let json = serde_json::to_string(&map).unwrap();
        assert_eq!(
            serde_json::from_str::<std::collections::BTreeMap<PropertyPath, i32>>(&json).unwrap(),
            map
        );
    }
}
