//! What is done to a picture in a graphic. The file is never changed; these are the same values that a
//! clip has, and they are drawn by the same functions.
//!
//! Repairs come first. Then the order is that of a clip, so that the same values look the same in both: cutout, filter,
//! adjustments with curves and LUT, local changes, and then the crop. A vignette is therefore that of the
//! whole picture, and moving the crop does not mean working out the colours again.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::affine::Affine;
use super::brush::{Brush, Repair, Stroke, validate_repairs, validate_strokes};
use super::{ImageFit, NodeProperty};
use crate::project::Id;
use crate::visual::{
    Adjustments, CropRect, FieldResult, Filter, Mask, check, in_range, is_default,
};

/// Changes to parts of one picture.
pub const MAX_LOCAL: usize = 8;
/// How far a picture can be straightened, in degrees.
pub const MAX_STRAIGHTEN: f64 = 45.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Photo {
    /// What is cut off, of the picture as it is turned and straightened.
    #[serde(skip_serializing_if = "is_default")]
    pub crop: CropRect,
    /// Clockwise quarter turns, 0 to 3.
    #[serde(skip_serializing_if = "is_default")]
    pub turns: u8,
    /// Mirrored before it is turned.
    #[serde(skip_serializing_if = "is_default")]
    pub flip_h: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub flip_v: bool,
    /// Clockwise degrees. The picture gets as much larger as it must to fill its corners.
    #[serde(skip_serializing_if = "is_default")]
    pub straighten: f64,
    /// Which part is seen when it is larger than its box: 0 is the left or top, 1 the right or bottom.
    #[serde(skip_serializing_if = "is_middle")]
    pub focus: [f64; 2],
    /// Only the subject is shown. Needs the model for that.
    #[serde(skip_serializing_if = "is_default")]
    pub cutout: bool,
    /// Puts right what the model took for the subject or missed: strokes show, those that erase hide.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cutout_strokes: Vec<Stroke>,
    /// Places covered with others, before anything else, one after the other.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repairs: Vec<Repair>,
    #[serde(skip_serializing_if = "is_default")]
    pub adjustments: Adjustments,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    /// A LUT asset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lut: Option<Id>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub local: Vec<LocalChange>,
}

/// Adjustments of a part of a picture, after those of the whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LocalChange {
    /// In the picture of the file, before it is turned and cropped.
    pub mask: Mask,
    /// Painted, in place of the shape of `mask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<Brush>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub adjustments: Adjustments,
    #[serde(default, skip_serializing_if = "is_default")]
    pub hidden: bool,
}

fn is_middle(focus: &[f64; 2]) -> bool {
    *focus == [0.5; 2]
}

impl Default for Photo {
    fn default() -> Photo {
        Photo {
            crop: CropRect::default(),
            turns: 0,
            flip_h: false,
            flip_v: false,
            straighten: 0.0,
            focus: [0.5; 2],
            cutout: false,
            cutout_strokes: Vec::new(),
            repairs: Vec::new(),
            adjustments: Adjustments::default(),
            filter: None,
            lut: None,
            local: Vec::new(),
        }
    }
}

/// Where a picture lies in the box of its node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lie {
    /// From the pixels of the file to the box.
    pub place: Affine,
    /// The part of the box that has a picture: left, top, width and height.
    pub seen: [f64; 4],
}

impl Photo {
    pub(super) fn validate(&self) -> FieldResult {
        self.crop.validate()?;
        check(self.turns < 4, "photo.turns")?;
        let level = in_range(self.straighten, -MAX_STRAIGHTEN, MAX_STRAIGHTEN);
        check(level, "photo.straighten")?;
        let inside = self.focus.iter().all(|v| in_range(*v, 0.0, 1.0));
        check(inside, "photo.focus")?;
        validate_strokes(&self.cutout_strokes)?;
        validate_repairs(&self.repairs)?;
        self.adjustments.validate()?;
        if let Some(filter) = &self.filter {
            filter.validate()?;
        }
        check(self.local.len() <= MAX_LOCAL, "photo.local")?;
        for local in &self.local {
            local.mask.validate()?;
            if let Some(brush) = &local.brush {
                validate_strokes(&brush.strokes)?;
            }
            local.adjustments.validate()?;
        }
        Ok(())
    }

    pub(super) fn get(&self, property: NodeProperty) -> Option<f64> {
        Some(match property {
            NodeProperty::Adjust(param) => self.adjustments.get(param),
            NodeProperty::CropLeft => self.crop.left,
            NodeProperty::CropTop => self.crop.top,
            NodeProperty::CropRight => self.crop.right,
            NodeProperty::CropBottom => self.crop.bottom,
            NodeProperty::Straighten => self.straighten,
            NodeProperty::FocusX => self.focus[0],
            NodeProperty::FocusY => self.focus[1],
            _ => return None,
        })
    }

    /// With the values of a moment.
    pub fn at(&self, now: impl Fn(NodeProperty) -> Option<f64>) -> Photo {
        let mut photo = self.clone();
        for property in NodeProperty::PHOTO {
            let Some(value) = now(property) else {
                continue;
            };
            match property {
                NodeProperty::Adjust(param) => photo.adjustments.set(param, value),
                NodeProperty::CropLeft => photo.crop.left = value,
                NodeProperty::CropTop => photo.crop.top = value,
                NodeProperty::CropRight => photo.crop.right = value,
                NodeProperty::CropBottom => photo.crop.bottom = value,
                NodeProperty::Straighten => photo.straighten = value,
                NodeProperty::FocusX => photo.focus[0] = value,
                NodeProperty::FocusY => photo.focus[1] = value,
                _ => {}
            }
        }
        photo
    }

    /// The same without what only moves the picture: what its colours come from.
    pub fn colors(&self) -> Photo {
        Photo {
            cutout: self.cutout,
            cutout_strokes: self.cutout_strokes.clone(),
            repairs: self.repairs.clone(),
            adjustments: self.adjustments.clone(),
            filter: self.filter.clone(),
            lut: self.lut,
            local: self.local.clone(),
            ..Photo::default()
        }
    }

    /// Its colours as changes to a node, with what is at rest here taken back there.
    pub fn color_changes(&self) -> Value {
        let mut adjustments = json!(self.adjustments);
        for list in ["hsl", "curves"] {
            if adjustments.get(list).is_none() {
                adjustments[list] = Value::Null;
            }
        }
        json!({
            "cutout": self.cutout,
            "adjustments": adjustments,
            "filter": self.filter,
            "lut": self.lut,
            "local": self.local,
        })
    }

    /// The size of the picture once it is turned.
    pub fn turned_size(&self, [w, h]: [f64; 2]) -> [f64; 2] {
        match self.turns % 2 {
            0 => [w, h],
            _ => [h, w],
        }
    }

    /// The size of what is left after the crop, in pixels of the file.
    pub fn cropped_size(&self, file: [f64; 2]) -> [f64; 2] {
        let [w, h] = self.turned_size(file);
        let crop = &self.crop;
        [
            w * (1.0 - crop.left - crop.right).max(0.001),
            h * (1.0 - crop.top - crop.bottom).max(0.001),
        ]
    }

    /// Turned, mirrored and straightened, but not cropped: from pixels of the file to pixels of a picture of
    /// [`Photo::turned_size`].
    pub fn upright(&self, file: [f64; 2]) -> Affine {
        let [w, h] = file;
        let [tw, th] = self.turned_size(file);
        let flip = |on: bool| if on { -1.0 } else { 1.0 };
        let mirrored = Affine::scale(flip(self.flip_h), flip(self.flip_v));
        let turned = Affine::rotate(90.0 * f64::from(self.turns % 4));
        let angle = self.straighten.to_radians().abs();
        let larger = angle.cos() + angle.sin() * (tw / th).max(th / tw);
        let level = Affine::rotate(self.straighten).after(Affine::scale(larger, larger));
        let level = match self.straighten == 0.0 {
            true => Affine::IDENTITY,
            false => level,
        };
        Affine::translate(tw / 2.0, th / 2.0)
            .after(level)
            .after(turned)
            .after(mirrored)
            .after(Affine::translate(-w / 2.0, -h / 2.0))
    }

    /// The part of the turned picture that a box of this size shows, as a crop.
    pub fn seen_crop(&self, file: [f64; 2], room: [f64; 2], fit: ImageFit) -> CropRect {
        let lie = self.lie(file, room, fit);
        let [left, top, wide, high] = lie.seen;
        let turned = self.turned_size(file);
        let back = self
            .upright(file)
            .after(lie.place.inverse().unwrap_or(Affine::IDENTITY));
        let from = back.apply([left, top]);
        let to = back.apply([left + wide, top + high]);
        let part = |i: usize, at: f64| (at / turned[i]).clamp(0.0, 0.99);
        CropRect {
            left: part(0, from[0]),
            top: part(1, from[1]),
            right: part(0, turned[0] - to[0]),
            bottom: part(1, turned[1] - to[1]),
        }
    }

    /// How a file of this size lies in a box.
    pub fn lie(&self, file: [f64; 2], room: [f64; 2], fit: ImageFit) -> Lie {
        let cropped = self.cropped_size(file);
        let turned = self.turned_size(file);
        let by = [room[0] / cropped[0], room[1] / cropped[1]];
        let by = match fit {
            ImageFit::Contain => [by[0].min(by[1]); 2],
            ImageFit::Cover => [by[0].max(by[1]); 2],
            ImageFit::Stretch => by,
        };
        let drawn = [cropped[0] * by[0], cropped[1] * by[1]];
        let corner = [0, 1].map(|i| {
            let left = room[i] - drawn[i];
            left * if left < 0.0 { self.focus[i] } else { 0.5 }
        });
        let cut = Affine::translate(-turned[0] * self.crop.left, -turned[1] * self.crop.top);
        let place = Affine::translate(corner[0], corner[1])
            .after(Affine::scale(by[0], by[1]))
            .after(cut)
            .after(self.upright(file));
        Lie {
            place,
            seen: [
                corner[0].max(0.0),
                corner[1].max(0.0),
                room[0].min(drawn[0]),
                room[1].min(drawn[1]),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6, "{a:?} {b:?}");
    }

    const FILE: [f64; 2] = [400.0, 200.0];

    #[test]
    fn untouched_it_lies_as_before() {
        let lie = Photo::default().lie(FILE, [100.0, 100.0], ImageFit::Contain);
        assert_eq!(lie.seen, [0.0, 25.0, 100.0, 50.0]);
        near(lie.place.apply([400.0, 200.0]), [100.0, 75.0]);
        let lie = Photo::default().lie(FILE, [100.0, 100.0], ImageFit::Cover);
        assert_eq!(lie.seen, [0.0, 0.0, 100.0, 100.0]);
        near(lie.place.apply([200.0, 100.0]), [50.0, 50.0]);
    }

    #[test]
    fn a_quarter_turn_is_clockwise_and_mirroring_comes_first() {
        let photo = Photo {
            turns: 1,
            ..Photo::default()
        };
        // The upper left corner goes to the upper right.
        near(photo.upright(FILE).apply([0.0, 0.0]), [200.0, 0.0]);
        let photo = Photo {
            flip_h: true,
            ..photo
        };
        near(photo.upright(FILE).apply([0.0, 0.0]), [200.0, 400.0]);
    }

    #[test]
    fn straightened_it_still_covers_its_corners() {
        for straighten in [-45.0, -7.0, 0.5, 30.0] {
            for turns in 0..4 {
                let photo = Photo {
                    straighten,
                    turns,
                    ..Photo::default()
                };
                let [w, h] = photo.turned_size(FILE);
                let back = photo.upright(FILE).inverse().unwrap();
                for corner in [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]] {
                    let [x, y] = back.apply(corner);
                    let inside = (-1e-6..=FILE[0] + 1e-6).contains(&x)
                        && (-1e-6..=FILE[1] + 1e-6).contains(&y);
                    assert!(inside, "{straighten} {turns}: {x} {y}");
                }
            }
        }
    }

    #[test]
    fn what_is_cut_off_is_outside_and_the_focus_moves_the_rest() {
        let photo = Photo {
            crop: CropRect {
                left: 0.5,
                ..CropRect::default()
            },
            ..Photo::default()
        };
        let lie = photo.lie(FILE, [100.0, 100.0], ImageFit::Contain);
        near(lie.place.apply([200.0, 0.0]), [0.0, 0.0]);
        near(lie.place.apply([400.0, 200.0]), [100.0, 100.0]);
        let photo = Photo {
            focus: [0.0, 1.0],
            straighten: 10.0,
            ..Photo::default()
        };
        let seen = photo.seen_crop(FILE, [100.0, 100.0], ImageFit::Cover);
        assert!(
            seen.left < 1e-9 && (seen.right - 0.5).abs() < 1e-9,
            "{seen:?}"
        );
        let photo = Photo {
            straighten: 0.0,
            ..photo
        };
        let lie = photo.lie(FILE, [100.0, 100.0], ImageFit::Cover);
        near(lie.place.apply([0.0, 0.0]), [0.0, 0.0]);
    }
}
