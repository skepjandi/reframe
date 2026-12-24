//! The camera. A move over a whole clip is an animation in the slot [`AnimationSlot::Whole`], so it
//! fits itself to any length. A graphic that covers the canvas is a scene: its camera moves the
//! topmost nodes, each by its depth. Everything else moves as one picture.
//!
//! Every ready move stays inside a picture that covers the canvas: what it is moved by is at most
//! half of what it is larger, at both ends and therefore all the way.

use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::graphic::affine::Affine;
use crate::motion::{AnimationPreset, AnimationSlot, Motion, smooth_noise};
use crate::op::Operation;
use crate::project::Id;
use crate::property::PropertyPath;
use crate::visual::{FieldResult, check, in_range, is_default, is_one, one};

/// Every ready move, in picker order.
pub const PRESETS: [&str; 9] = [
    "push_in",
    "pull_out",
    "pan_left",
    "pan_right",
    "pan_up",
    "pan_down",
    "drift",
    "ken_burns",
    "shake",
];
/// Goes from one node of a scene to another, or between a node and the whole picture.
pub const TRAVEL: &str = "travel";

pub const MAX_DEPTH: f64 = 4.0;

/// A node that a camera travels to fills this part of the frame, but is never enlarged more than
/// `CLOSEST` times.
const FILLS: f64 = 0.8;
const CLOSEST: f64 = 3.0;
/// Shakes of a hand per second.
const SHAKES: f64 = 6.0;

/// Where the camera of a graphic is when no animation moves it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    /// How far it looks to the right of the middle, in the units of the graphic.
    #[serde(skip_serializing_if = "is_default")]
    pub x: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub y: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub zoom: f64,
    /// Degrees the picture turns clockwise.
    #[serde(skip_serializing_if = "is_default")]
    pub rotation: f64,
}

impl Default for Camera {
    fn default() -> Camera {
        Camera {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            rotation: 0.0,
        }
    }
}

/// A value of the camera that keyframes can animate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CameraParam {
    X,
    Y,
    Zoom,
    Rotation,
}

impl CameraParam {
    pub const ALL: [CameraParam; 4] = [
        CameraParam::X,
        CameraParam::Y,
        CameraParam::Zoom,
        CameraParam::Rotation,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CameraParam::X => "x",
            CameraParam::Y => "y",
            CameraParam::Zoom => "zoom",
            CameraParam::Rotation => "rotation",
        }
    }

    pub fn range(self) -> (f64, f64) {
        match self {
            CameraParam::X | CameraParam::Y => (-100_000.0, 100_000.0),
            CameraParam::Zoom => (0.05, 20.0),
            CameraParam::Rotation => (-3_600.0, 3_600.0),
        }
    }
}

impl Camera {
    pub fn get(&self, param: CameraParam) -> f64 {
        match param {
            CameraParam::X => self.x,
            CameraParam::Y => self.y,
            CameraParam::Zoom => self.zoom,
            CameraParam::Rotation => self.rotation,
        }
    }

    pub(crate) fn validate(&self) -> FieldResult {
        let fits = |param: CameraParam| {
            let (min, max) = param.range();
            in_range(self.get(param), min, max)
        };
        check(CameraParam::ALL.into_iter().all(fits), "graphic.camera")
    }
}

/// Where a camera looks, in the units of a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// From the middle of the frame to what is in the middle of the picture.
    pub offset: [f64; 2],
    pub zoom: f64,
    pub rotation: f64,
}

impl View {
    /// All of the frame.
    pub const REST: View = View {
        offset: [0.0, 0.0],
        zoom: 1.0,
        rotation: 0.0,
    };

    pub(crate) fn of(camera: Camera) -> View {
        View {
            offset: [camera.x, camera.y],
            zoom: camera.zoom,
            rotation: camera.rotation,
        }
    }

    /// The same as moving the whole picture.
    pub(crate) fn from_motion(motion: &Motion, frame: [f64; 2]) -> View {
        let zoom = motion.scale.max(0.01);
        let moved = motion.offset(frame);
        View {
            offset: moved.map(|by| -by / zoom),
            zoom,
            rotation: motion.rotation,
        }
    }

    /// `other` seen through this one.
    pub(crate) fn then(self, other: View) -> View {
        View {
            offset: [0, 1].map(|i| self.offset[i] + other.offset[i] / self.zoom),
            zoom: self.zoom * other.zoom,
            rotation: self.rotation + other.rotation,
        }
    }

    /// Looks at the box around `middle` of something at `depth`, without looking past the edges of
    /// the frame.
    pub(crate) fn onto(middle: [f64; 2], size: [f64; 2], depth: f64, frame: [f64; 2]) -> View {
        // What hardly moves cannot be travelled to.
        if depth < 0.1 {
            return View::REST;
        }
        let side = |i: usize| match size[i] > 0.0 {
            true => frame[i] * FILLS / size[i],
            false => CLOSEST,
        };
        let zoom = side(0).min(side(1)).clamp(1.0, CLOSEST);
        let zoom = zoom.powf(1.0 / depth).min(CLOSEST);
        let offset = [0, 1].map(|i| {
            let most = frame[i] / 2.0 * (1.0 - 1.0 / zoom);
            ((middle[i] - frame[i] / 2.0) / depth).clamp(-most, most)
        });
        View {
            offset,
            zoom,
            rotation: 0.0,
        }
    }

    /// Between this view and `to`. The way and the size of what is seen change together, so that a
    /// view between two that are inside of the frame is inside as well.
    pub(crate) fn toward(self, to: View, part: f64) -> View {
        let zoom = self.zoom * (to.zoom / self.zoom).powf(part);
        let seen = |zoom: f64| 1.0 / zoom;
        let change = seen(self.zoom) - seen(to.zoom);
        let left = match change.abs() < 1e-6 {
            true => 1.0 - part,
            false => (seen(zoom) - seen(to.zoom)) / change,
        };
        View {
            offset: [0, 1].map(|i| to.offset[i] + (self.offset[i] - to.offset[i]) * left),
            zoom,
            rotation: self.rotation + (to.rotation - self.rotation) * part,
        }
    }

    /// Where the camera puts what lies at `depth`: 0 stays where it is, 1 moves with the camera.
    pub fn at(&self, depth: f64, frame: [f64; 2]) -> Affine {
        if depth == 0.0 || *self == View::REST {
            return Affine::IDENTITY;
        }
        let zoom = self.zoom.powf(depth);
        let [x, y] = self.offset.map(|by| -by * depth);
        Affine::scale(zoom, zoom)
            .after(Affine::rotate(self.rotation * depth))
            .after(Affine::translate(x, y))
            .about(frame.map(|side| side / 2.0))
    }
}

/// What a ready move does to a picture. `eased` runs from 0 to 1 over the clip; `since` and `left` are
/// seconds from its start and to its end.
pub(crate) fn motion(
    preset: &str,
    eased: f64,
    [since, left]: [f64; 2],
    strength: f64,
    seed: u32,
) -> Motion {
    // Shift as a fraction of the frame, and size: at the start and at the end.
    let from_to = |from: ([f64; 2], f64), to: ([f64; 2], f64)| {
        let between = |a: f64, b: f64| a + (b - a) * eased;
        let grown = between(from.1, to.1) - 1.0;
        Motion {
            shift: [0, 1].map(|i| between(from.0[i], to.0[i]) * strength),
            scale: 1.0 + grown * strength.abs(),
            ..Motion::REST
        }
    };
    const WHOLE: ([f64; 2], f64) = ([0.0, 0.0], 1.0);
    let pan = |x: f64, y: f64| from_to(([-x, -y], 1.25), ([x, y], 1.25));
    match preset {
        "push_in" => from_to(WHOLE, ([0.0, 0.0], 1.25)),
        "pull_out" => from_to(([0.0, 0.0], 1.25), WHOLE),
        "pan_left" => pan(-0.12, 0.0),
        "pan_right" => pan(0.12, 0.0),
        "pan_up" => pan(0.0, -0.12),
        "pan_down" => pan(0.0, 0.12),
        "drift" => from_to(([0.035, -0.025], 1.08), ([-0.035, 0.025], 1.12)),
        "ken_burns" => from_to(WHOLE, ([0.07, -0.05], 1.15)),
        "shake" => {
            // Held still at both ends.
            let awake = (since.min(left) * 4.0).clamp(0.0, 1.0);
            let noise = |axis: u64| {
                let salt = (u64::from(seed) << 32) ^ axis;
                smooth_noise(salt, since * SHAKES) * awake * strength
            };
            Motion {
                shift: [0.01 * noise(0), 0.01 * noise(1)],
                rotation: 0.3 * noise(2),
                scale: 1.0 + 0.04 * strength.abs(),
                ..Motion::REST
            }
        }
        _ => Motion::REST,
    }
}

/// The transform that camera moves were written into as keyframes before they became animations.
const PATHS: [PropertyPath; 5] = [
    PropertyPath::PositionX,
    PropertyPath::PositionY,
    PropertyPath::ScaleX,
    PropertyPath::ScaleY,
    PropertyPath::Rotation,
];

/// Gives the clip this ready move instead of the one it has.
pub fn set(clip: &Clip, preset: &str) -> Operation {
    Operation::SetAnimation {
        clip: clip.id,
        slot: AnimationSlot::Whole,
        animation: Some(AnimationPreset {
            id: preset.to_owned(),
            duration: clip.duration,
        }),
    }
}

/// Takes the camera move away: the animation, or in a clip without one the keyframes of its place,
/// size and turn. Empty when the clip has neither.
pub fn clear(clip: &Clip) -> Vec<Operation> {
    if clip.animation(AnimationSlot::Whole).is_some() {
        return vec![Operation::SetAnimation {
            clip: clip.id,
            slot: AnimationSlot::Whole,
            animation: None,
        }];
    }
    let tracks = PATHS.iter().filter_map(|path| {
        let track = clip.keyframes.get(path)?;
        Some(track.keys().iter().map(|key| Operation::RemoveKeyframe {
            clip: clip.id,
            path: path.clone(),
            time: key.time,
        }))
    });
    tracks.flatten().collect()
}

/// The nodes that a camera travels between; nothing stands for the whole picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Aim {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<Id>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: [f64; 2] = [1920.0, 1080.0];

    fn now(preset: &str, part: f64, strength: f64) -> Motion {
        let eased = part * part * (3.0 - 2.0 * part);
        let since = part * 8.0;
        motion(preset, eased, [since, 8.0 - since], strength, 7)
    }

    /// Whether what covered the frame still does.
    fn covers(place: Affine, frame: [f64; 2]) -> bool {
        let back = place.inverse().unwrap();
        let corners = [[0.0, 0.0], [frame[0], 0.0], [0.0, frame[1]], frame];
        corners.into_iter().all(|corner| {
            let p = back.apply(corner);
            (0..2).all(|i| p[i] >= -1e-6 && p[i] <= frame[i] + 1e-6)
        })
    }

    #[test]
    fn no_ready_move_shows_an_edge() {
        for preset in PRESETS {
            for strength in [0.3, 1.0, 2.0, -1.0] {
                for step in 0..=200 {
                    let motion = now(preset, f64::from(step) / 200.0, strength);
                    for frame in [FRAME, [1080.0, 1920.0], [1000.0, 1000.0]] {
                        let view = View::from_motion(&motion, frame);
                        for depth in [0.0, 0.3, 0.7, 1.0] {
                            let place = view.at(depth, frame);
                            assert!(covers(place, frame), "{preset} {strength} {step} {depth}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_ready_move_moves() {
        for preset in PRESETS {
            let moves = (0..=10).any(|i| now(preset, f64::from(i) / 10.0, 1.0) != Motion::REST);
            assert!(moves, "{preset}");
        }
    }

    #[test]
    fn a_depth_of_one_is_the_whole_move_and_zero_is_none() {
        let view = View {
            offset: [100.0, -40.0],
            zoom: 2.0,
            rotation: 0.0,
        };
        assert_eq!(view.at(0.0, FRAME), Affine::IDENTITY);
        // The point the camera looks at is in the middle, and a pixel beside it two away.
        let place = view.at(1.0, FRAME);
        assert_eq!(place.apply([1060.0, 500.0]), [960.0, 540.0]);
        assert_eq!(place.apply([1061.0, 500.0]), [962.0, 540.0]);
    }

    #[test]
    fn travelling_ends_on_the_target_and_never_leaves_the_frame() {
        let to = View::onto([1700.0, 200.0], [300.0, 200.0], 1.0, FRAME);
        assert!(to.zoom > 2.0 && to.zoom <= CLOSEST);
        let from = View::onto([300.0, 900.0], [700.0, 200.0], 1.0, FRAME);
        for (a, b) in [(View::REST, to), (to, View::REST), (from, to), (to, from)] {
            assert_eq!(a.toward(b, 0.0).zoom, a.zoom);
            for i in 0..2 {
                assert!((a.toward(b, 0.0).offset[i] - a.offset[i]).abs() < 1e-9);
                assert!((a.toward(b, 1.0).offset[i] - b.offset[i]).abs() < 1e-9);
            }
            for step in 0..=100 {
                let view = a.toward(b, f64::from(step) / 100.0);
                for depth in [0.2, 0.5, 1.0] {
                    let place = view.at(depth, FRAME);
                    assert!(covers(place, FRAME), "{a:?} {b:?} {step} {depth}");
                }
                let back = b.toward(a, 1.0 - f64::from(step) / 100.0);
                assert!(
                    (back.offset[0] - view.offset[0]).abs() < 1e-9,
                    "the same way back"
                );
            }
        }
    }
}
