//! Camera-style motion presets — the "AI movement" other editors gate behind a plan, as plain
//! procedural data.
//!
//! A preset is a fixed function of the clip's duration, its rest transform and the canvas
//! size that expands into [`Operation::SetKeyframe`]s on the clip's transform properties. It
//! is the same expansion route the CLI's smart reframe uses for crop paths: a camera move is
//! an ordinary undoable batch — no new operation kind, nothing new in the project format.
//! Applying a preset first removes the keys its own properties already hold, so switching
//! presets replaces those tracks instead of blending with them, while properties a preset
//! does not touch keep their keys (push_in then pan_left is a zooming pan).
//!
//! [`PRESETS`] is the complete catalog; an unknown id is a typed error, never a silent no-op.

use crate::canvas::Canvas;
use crate::clip::Clip;
use crate::keyframe::{Interpolation, MAX_KEYFRAMES};
use crate::op::{MAX_BATCH, Operation};
use crate::property::PropertyPath;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::Transform;

/// Every preset id, in picker order.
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

/// The transform paths a camera move can own; [`clear`] removes every key on them.
pub const PATHS: [PropertyPath; 5] = [
    PropertyPath::PositionX,
    PropertyPath::PositionY,
    PropertyPath::ScaleX,
    PropertyPath::ScaleY,
    PropertyPath::Rotation,
];

/// A pan crosses this fraction of the canvas side; a push-in ends this much larger (and a
/// pull-out starts this much larger).
const PAN: f64 = 0.25;
const ZOOM: f64 = 1.25;
/// `drift` and `ken_burns` combine a smaller pan with a smaller zoom: (x, y) fractions of
/// the canvas sides and an end scale factor.
const DRIFT: (f64, f64, f64) = (-0.12, 0.08, 1.06);
const KEN_BURNS: (f64, f64, f64) = (0.10, -0.07, 1.15);
/// Handheld shake: a key pair this often, jittering within [`SHAKE_AMP`] of each canvas side,
/// following [`SHAKE_JITTER`] (entry 0 is rest; the move settles back to rest at the end).
const SHAKE_STEP: i64 = TICKS_PER_SECOND / 12;
const SHAKE_AMP: f64 = 0.015;
const SHAKE_JITTER: [(f64, f64); 12] = [
    (0.0, 0.0),
    (0.72, -0.41),
    (-0.55, 0.83),
    (0.28, 0.26),
    (-0.83, -0.62),
    (0.6, -0.15),
    (-0.12, 0.71),
    (0.44, -0.86),
    (-0.67, 0.38),
    (0.91, 0.52),
    (-0.36, -0.77),
    (0.15, 0.64),
];

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CameraError {
    #[error("there is no camera preset {0:?}")]
    Unknown(String),
    #[error("a camera move needs a clip with a positive duration")]
    ZeroDuration,
    #[error("the {preset} preset would push {path} outside its range")]
    OutOfRange { preset: String, path: String },
    #[error("the {preset} preset needs {keys} keyframes, but a clip holds at most {MAX_KEYFRAMES}")]
    TooManyKeys { preset: String, keys: usize },
    #[error("the camera move would need {ops} operations, but one batch holds at most {MAX_BATCH}")]
    TooManyOperations { ops: usize },
}

/// One keyframe: (time relative to the clip's start, value, interpolation to the next key).
type PresetKey = (Ticks, f64, Interpolation);

/// The preset's keyframes: the rest pose at the clip's start, the end pose at its end, eased
/// between — except `shake`, which walks its jitter table and settles.
fn preset_keys(
    preset: &str,
    rest: &Transform,
    canvas: &Canvas,
    duration: Ticks,
) -> Result<Vec<(PropertyPath, Vec<PresetKey>)>, CameraError> {
    let w = f64::from(canvas.width);
    let h = f64::from(canvas.height);
    let smooth = |from: f64, to: f64| -> Vec<PresetKey> {
        vec![
            (Ticks::ZERO, from, Interpolation::EaseInOut),
            (duration, to, Interpolation::Linear),
        ]
    };
    let pan_x = |to: f64| (PropertyPath::PositionX, smooth(rest.position_x, to));
    let pan_y = |to: f64| (PropertyPath::PositionY, smooth(rest.position_y, to));
    let pan_zoom = |pan: (f64, f64), zoom: f64| -> Vec<(PropertyPath, Vec<PresetKey>)> {
        vec![
            pan_x(rest.position_x + pan.0 * w),
            pan_y(rest.position_y + pan.1 * h),
            (
                PropertyPath::ScaleX,
                smooth(rest.scale_x, rest.scale_x * zoom),
            ),
            (
                PropertyPath::ScaleY,
                smooth(rest.scale_y, rest.scale_y * zoom),
            ),
        ]
    };
    Ok(match preset {
        "push_in" => vec![
            (
                PropertyPath::ScaleX,
                smooth(rest.scale_x, rest.scale_x * ZOOM),
            ),
            (
                PropertyPath::ScaleY,
                smooth(rest.scale_y, rest.scale_y * ZOOM),
            ),
        ],
        "pull_out" => vec![
            (
                PropertyPath::ScaleX,
                smooth(rest.scale_x * ZOOM, rest.scale_x),
            ),
            (
                PropertyPath::ScaleY,
                smooth(rest.scale_y * ZOOM, rest.scale_y),
            ),
        ],
        "pan_left" => vec![pan_x(rest.position_x - PAN * w)],
        "pan_right" => vec![pan_x(rest.position_x + PAN * w)],
        "pan_up" => vec![pan_y(rest.position_y - PAN * h)],
        "pan_down" => vec![pan_y(rest.position_y + PAN * h)],
        "drift" => pan_zoom((DRIFT.0, DRIFT.1), DRIFT.2),
        "ken_burns" => pan_zoom((KEN_BURNS.0, KEN_BURNS.1), KEN_BURNS.2),
        "shake" => {
            let mut x = vec![(Ticks::ZERO, rest.position_x, Interpolation::Linear)];
            let mut y = vec![(Ticks::ZERO, rest.position_y, Interpolation::Linear)];
            let mut step = 1i64;
            loop {
                let time = match step.checked_mul(SHAKE_STEP) {
                    Some(time) if time < duration.0 => Ticks(time),
                    _ => break,
                };
                if x.len() >= MAX_KEYFRAMES {
                    return Err(CameraError::TooManyKeys {
                        preset: preset.to_owned(),
                        keys: MAX_KEYFRAMES + 1,
                    });
                }
                let (jx, jy) = SHAKE_JITTER[(step as usize) % SHAKE_JITTER.len()];
                x.push((
                    time,
                    rest.position_x + SHAKE_AMP * w * jx,
                    Interpolation::Linear,
                ));
                y.push((
                    time,
                    rest.position_y + SHAKE_AMP * h * jy,
                    Interpolation::Linear,
                ));
                step += 1;
            }
            if x.len() >= MAX_KEYFRAMES {
                return Err(CameraError::TooManyKeys {
                    preset: preset.to_owned(),
                    keys: MAX_KEYFRAMES + 1,
                });
            }
            x.push((duration, rest.position_x, Interpolation::Linear));
            y.push((duration, rest.position_y, Interpolation::Linear));
            vec![(PropertyPath::PositionX, x), (PropertyPath::PositionY, y)]
        }
        _ => return Err(CameraError::Unknown(preset.to_owned())),
    })
}

/// The undoable batch that applies `preset` to `clip`: the keys the preset's own properties
/// already hold are removed first (so switching presets replaces those tracks), then the
/// preset's keys are set. Refused, with no operations returned, for an unknown preset, a
/// zero-length clip, a rest transform the preset would push out of range, a shake too long
/// for a clip's keyframe limit, or a move too large for one batch.
pub fn expand(clip: &Clip, canvas: &Canvas, preset: &str) -> Result<Vec<Operation>, CameraError> {
    if !PRESETS.contains(&preset) {
        return Err(CameraError::Unknown(preset.to_owned()));
    }
    if clip.duration <= Ticks::ZERO {
        return Err(CameraError::ZeroDuration);
    }
    let moves = preset_keys(preset, &clip.transform, canvas, clip.duration)?;
    for (path, keys) in &moves {
        let (min, max) = path.range();
        for (_, value, _) in keys {
            if !value.is_finite() || *value < min || *value > max {
                return Err(CameraError::OutOfRange {
                    preset: preset.to_owned(),
                    path: path.to_string(),
                });
            }
        }
    }
    let mut ops = Vec::new();
    for (path, _) in &moves {
        if let Some(track) = clip.keyframes.get(path) {
            for key in track.keys() {
                ops.push(Operation::RemoveKeyframe {
                    clip: clip.id,
                    path: path.clone(),
                    time: key.time,
                });
            }
        }
    }
    for (path, keys) in moves {
        for (time, value, interpolation) in keys {
            ops.push(Operation::SetKeyframe {
                clip: clip.id,
                path: path.clone(),
                time,
                value: value.into(),
                interpolation,
            });
        }
    }
    if ops.len() > MAX_BATCH {
        return Err(CameraError::TooManyOperations { ops: ops.len() });
    }
    Ok(ops)
}

/// The undoable batch that removes the clip's whole camera move: every keyframe on the five
/// transform paths. Empty when the clip has none.
pub fn clear(clip: &Clip) -> Vec<Operation> {
    let mut ops = Vec::new();
    for path in &PATHS {
        if let Some(track) = clip.keyframes.get(path) {
            for key in track.keys() {
                ops.push(Operation::RemoveKeyframe {
                    clip: clip.id,
                    path: path.clone(),
                    time: key.time,
                });
            }
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::apply;
    use crate::clip::Clip;
    use crate::keyframe::Keyframe;
    use crate::project::{Asset, AssetKind, Id, Project};
    use crate::time::FrameRate;
    type ExpectedPreset = (&'static str, &'static [(PropertyPath, f64, f64)]);

    /// A 4-second clip on a 1920x1080 canvas, with `transform` as its rest pose.
    fn project_with_clip(duration: Ticks, transform: Transform) -> (Project, Id) {
        let mut project =
            Project::new("Camera", Canvas::new(1920, 1080, FrameRate::FPS_30)).unwrap();
        let asset = project.alloc_id();
        project.assets.push(Asset::new(
            asset,
            AssetKind::Video,
            "media/camera.mp4".into(),
        ));
        let id = project.alloc_id();
        let mut clip = Clip::media(id, asset, Ticks::ZERO, duration, Ticks::ZERO);
        clip.transform = transform;
        project.timeline.main.clips.push(clip);
        (project, id)
    }

    fn clip_of(project: &Project, id: Id) -> &Clip {
        project.timeline.clip(id).unwrap()
    }

    fn move_of(project: &Project, clip: &Clip, preset: &str) -> Vec<Operation> {
        expand(clip, &project.canvas, preset).unwrap()
    }

    /// Every smooth preset lands its exact keys at the clip's start and end, and its exact
    /// eased midpoint halfway (an ease-in-out key pair is symmetric: the midpoint value is the
    /// average of the two keys).
    #[test]
    fn every_smooth_preset_lands_its_exact_keys() {
        let duration = Ticks(4 * TICKS_PER_SECOND);
        let mid = Ticks(duration.0 / 2);
        let expected: &[ExpectedPreset] = &[
            (
                "push_in",
                &[
                    (PropertyPath::ScaleX, 1.0, 1.25),
                    (PropertyPath::ScaleY, 1.0, 1.25),
                ],
            ),
            (
                "pull_out",
                &[
                    (PropertyPath::ScaleX, 1.25, 1.0),
                    (PropertyPath::ScaleY, 1.25, 1.0),
                ],
            ),
            ("pan_left", &[(PropertyPath::PositionX, 0.0, -480.0)]),
            ("pan_right", &[(PropertyPath::PositionX, 0.0, 480.0)]),
            ("pan_up", &[(PropertyPath::PositionY, 0.0, -270.0)]),
            ("pan_down", &[(PropertyPath::PositionY, 0.0, 270.0)]),
            (
                "drift",
                &[
                    (PropertyPath::PositionX, 0.0, -230.4),
                    (PropertyPath::PositionY, 0.0, 86.4),
                    (PropertyPath::ScaleX, 1.0, 1.06),
                    (PropertyPath::ScaleY, 1.0, 1.06),
                ],
            ),
            (
                "ken_burns",
                &[
                    (PropertyPath::PositionX, 0.0, 192.0),
                    (PropertyPath::PositionY, 0.0, -75.6),
                    (PropertyPath::ScaleX, 1.0, 1.15),
                    (PropertyPath::ScaleY, 1.0, 1.15),
                ],
            ),
        ];

        for (preset, paths) in expected {
            let (mut project, id) = project_with_clip(duration, Transform::default());
            let ops = move_of(&project, clip_of(&project, id), preset);
            apply(&mut project, Operation::Batch { ops }).unwrap();
            let clip = clip_of(&project, id);
            assert_eq!(clip.keyframes.len(), paths.len(), "{preset} tracks");
            for (path, start, end) in *paths {
                let track = clip.keyframes.get(path).unwrap();
                let keys = track.keys();
                assert_eq!(keys.len(), 2, "{preset} key count");
                assert_eq!(
                    (keys[0].time, keys[0].interpolation),
                    (Ticks::ZERO, Interpolation::EaseInOut),
                    "{preset} start key"
                );
                assert_eq!(
                    (keys[1].time, keys[1].interpolation),
                    (duration, Interpolation::Linear),
                    "{preset} end key"
                );
                assert!(
                    (keys[0].value.number().unwrap() - start).abs() < 1e-9,
                    "{preset} start value"
                );
                assert!(
                    (keys[1].value.number().unwrap() - end).abs() < 1e-9,
                    "{preset} end value"
                );
                let value = clip.value_at(path, mid).unwrap();
                let want = start + (end - start) / 2.0;
                assert!((value - want).abs() < 1e-9, "{preset} midpoint");
            }
        }
    }

    /// A rest pose the preset moves from is baked into every key: the pan starts at the
    /// clip's own position, not at zero.
    #[test]
    fn presets_start_from_the_clip_rest_pose() {
        let duration = Ticks(4 * TICKS_PER_SECOND);
        let rest = Transform {
            position_x: 10.0,
            scale_x: 2.0,
            scale_y: 2.0,
            ..Transform::default()
        };
        let (mut project, id) = project_with_clip(duration, rest);
        let ops = move_of(&project, clip_of(&project, id), "pan_right");
        apply(&mut project, Operation::Batch { ops }).unwrap();
        let clip = clip_of(&project, id);
        let keys = clip.keyframes.get(&PropertyPath::PositionX).unwrap().keys();
        assert_eq!(
            (
                keys[0].value.number().unwrap(),
                keys[1].value.number().unwrap()
            ),
            (10.0, 10.0 + 480.0)
        );

        let (mut project, id) = project_with_clip(duration, rest);
        let ops = move_of(&project, clip_of(&project, id), "push_in");
        apply(&mut project, Operation::Batch { ops }).unwrap();
        let keys = clip_of(&project, id)
            .keyframes
            .get(&PropertyPath::ScaleX)
            .unwrap()
            .keys();
        assert_eq!(
            (
                keys[0].value.number().unwrap(),
                keys[1].value.number().unwrap()
            ),
            (2.0, 2.5)
        );
    }

    /// Shake walks its table: rest at the start, the first jitter one twelfth of a second in,
    /// the table's rest entry exactly at a multiple-of-twelve midpoint, and a settle key at
    /// the clip's end. A duration that is not a whole number of steps still gets its settle
    /// key exactly at the end.
    #[test]
    fn shake_jitters_then_settles() {
        let duration = Ticks(4 * TICKS_PER_SECOND);
        let (mut project, id) = project_with_clip(duration, Transform::default());
        let ops = move_of(&project, clip_of(&project, id), "shake");
        apply(&mut project, Operation::Batch { ops }).unwrap();
        let clip = clip_of(&project, id);
        let x = clip.keyframes.get(&PropertyPath::PositionX).unwrap();
        let y = clip.keyframes.get(&PropertyPath::PositionY).unwrap();
        // 4 s at twelve keys a second: keys at steps 0..=47 plus the settle at the end.
        assert_eq!(x.keys().len(), 49);
        assert_eq!(x.keys()[0].value.number().unwrap(), 0.0);
        assert_eq!(x.keys()[1].time, Ticks(SHAKE_STEP));
        assert!((y.keys()[1].value.number().unwrap() + 6.642).abs() < 1e-9);
        assert!((x.keys()[1].value.number().unwrap() - 20.736).abs() < 1e-9);
        // Half the clip is exactly 24 steps: the table's rest entry.
        assert_eq!(
            clip.value_at(&PropertyPath::PositionX, Ticks(duration.0 / 2))
                .unwrap(),
            0.0
        );
        let last = x.keys().last().unwrap();
        assert_eq!((last.time, last.value), (duration, 0.0.into()));
        assert_eq!(y.keys().len(), 49);

        let odd = Ticks((4 * TICKS_PER_SECOND) + SHAKE_STEP / 2);
        let (mut project, id) = project_with_clip(odd, Transform::default());
        let ops = move_of(&project, clip_of(&project, id), "shake");
        apply(&mut project, Operation::Batch { ops }).unwrap();
        let x = clip_of(&project, id)
            .keyframes
            .get(&PropertyPath::PositionX)
            .unwrap();
        let last = x.keys().last().unwrap();
        assert_eq!((last.time, last.value), (odd, 0.0.into()));
        assert_eq!(x.keys().len(), 50); // steps 0..=48 plus the settle
    }

    #[test]
    fn a_camera_move_applies_and_undoes_as_one_batch() {
        let (mut project, id) =
            project_with_clip(Ticks(4 * TICKS_PER_SECOND), Transform::default());
        let before = project.clone();
        let ops = move_of(&project, clip_of(&project, id), "drift");
        let applied = apply(&mut project, Operation::Batch { ops }).unwrap();
        assert_eq!(clip_of(&project, id).keyframes.len(), 4);
        apply(&mut project, applied.inverse).unwrap();
        assert_eq!(project, before);
    }

    /// Presets compose across properties and replace their own: re-applying a preset swaps
    /// only the tracks it owns, and [`clear`] removes the whole move.
    #[test]
    fn presets_replace_their_own_tracks_and_clear_removes_the_move() {
        let duration = Ticks(4 * TICKS_PER_SECOND);
        let (mut project, id) = project_with_clip(duration, Transform::default());
        let ops = move_of(&project, clip_of(&project, id), "push_in");
        apply(&mut project, Operation::Batch { ops }).unwrap();

        let ops = move_of(&project, clip_of(&project, id), "pan_left");
        apply(&mut project, Operation::Batch { ops }).unwrap();
        let clip = clip_of(&project, id);
        assert_eq!(clip.keyframes.len(), 3);
        let position = clip.keyframes.get(&PropertyPath::PositionX).unwrap().keys();
        assert_eq!(
            (
                position[0].value.number().unwrap(),
                position[1].value.number().unwrap()
            ),
            (0.0, -480.0),
            "pan_left replaced the pan"
        );

        // Re-applying pan_right replaces the pan track and leaves the zoom alone.
        let ops = move_of(&project, clip_of(&project, id), "pan_right");
        assert_eq!(ops.len(), 4, "two removals of the pan keys plus two sets");
        apply(&mut project, Operation::Batch { ops }).unwrap();
        let clip = clip_of(&project, id);
        let position = clip.keyframes.get(&PropertyPath::PositionX).unwrap().keys();
        assert_eq!(
            (
                position[0].value.number().unwrap(),
                position[1].value.number().unwrap()
            ),
            (0.0, 480.0)
        );
        let scale = clip.keyframes.get(&PropertyPath::ScaleX).unwrap().keys();
        assert_eq!(
            (
                scale[0].value.number().unwrap(),
                scale[1].value.number().unwrap()
            ),
            (1.0, 1.25)
        );

        let removals = clear(clip_of(&project, id));
        assert_eq!(removals.len(), 6, "the pan pair and both scale pairs");
        apply(&mut project, Operation::Batch { ops: removals }).unwrap();
        assert!(clip_of(&project, id).keyframes.is_empty());
        assert!(clear(clip_of(&project, id)).is_empty());
    }

    #[test]
    fn hostile_input_is_refused() {
        let (project, id) = project_with_clip(Ticks(4 * TICKS_PER_SECOND), Transform::default());
        let clip = clip_of(&project, id);
        assert_eq!(
            expand(clip, &project.canvas, "warp"),
            Err(CameraError::Unknown("warp".to_owned()))
        );

        let (project, id) = project_with_clip(Ticks::ZERO, Transform::default());
        assert_eq!(
            expand(clip_of(&project, id), &project.canvas, "push_in"),
            Err(CameraError::ZeroDuration)
        );

        // A rest scale at the top of its range: pushing in would leave it.
        let huge = Transform {
            scale_x: PropertyPath::ScaleX.range().1,
            ..Transform::default()
        };
        let (project, id) = project_with_clip(Ticks(4 * TICKS_PER_SECOND), huge);
        assert_eq!(
            expand(clip_of(&project, id), &project.canvas, "push_in"),
            Err(CameraError::OutOfRange {
                preset: "push_in".to_owned(),
                path: "transform.scale_x".to_owned()
            })
        );

        // A shake longer than a clip's keyframe limit (400 s is 4800 keys).
        let (project, id) = project_with_clip(Ticks(400 * TICKS_PER_SECOND), Transform::default());
        assert_eq!(
            expand(clip_of(&project, id), &project.canvas, "shake"),
            Err(CameraError::TooManyKeys {
                preset: "shake".to_owned(),
                keys: MAX_KEYFRAMES + 1
            })
        );

        // A clip whose tracks are full: removing four full tracks plus the drift keys is more
        // than one batch may hold.
        let (mut project, id) = project_with_clip(Ticks(3000), Transform::default());
        for path in [
            PropertyPath::PositionX,
            PropertyPath::PositionY,
            PropertyPath::ScaleX,
            PropertyPath::ScaleY,
        ] {
            let value = match path {
                PropertyPath::ScaleX | PropertyPath::ScaleY => 1.0,
                _ => 0.0,
            };
            let track = project
                .timeline
                .main
                .clips
                .last_mut()
                .unwrap()
                .keyframes
                .entry(path)
                .or_default();
            for time in 0..2500 {
                track
                    .insert(Keyframe {
                        time: Ticks(time),
                        value: value.into(),
                        interpolation: Interpolation::Linear,
                    })
                    .unwrap();
            }
        }
        assert_eq!(
            expand(clip_of(&project, id), &project.canvas, "drift"),
            Err(CameraError::TooManyOperations { ops: 10_008 })
        );
    }
}
