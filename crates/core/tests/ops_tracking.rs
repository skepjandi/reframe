#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `attach_track`: the op that stores a motion track as overlay transform keyframes.

mod common;

use common::*;
use reframe_core::keyframe::{Interpolation, MAX_KEYFRAMES};
use reframe_core::op::TrackKey;
use reframe_core::project::{Id, TrackKind};
use reframe_core::text::TextContent;
use reframe_core::{ClipKind, OpError, Operation, Project, Ticks};

fn content(text: &str) -> TextContent {
    serde_json::from_str(&format!("{{\"text\":\"{text}\"}}")).unwrap()
}

fn key(time: Ticks, x: f64) -> TrackKey {
    TrackKey {
        time,
        position_x: x,
        position_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation: 0.0,
    }
}

fn text_clip(project: &mut Project, start: i64, dur: i64) -> Id {
    let track = add_track(project, TrackKind::Overlay);
    ok(
        project,
        Operation::AddText {
            track,
            content: content("Hi"),
            start: secs(start),
            duration: secs(dur),
        },
    )
    .created[0]
}

fn keys_of(project: &Project, id: Id, path: &str) -> Vec<(Ticks, f64)> {
    project
        .clip(id)
        .unwrap_or_else(|| panic!("no clip {id:?}"))
        .keyframes
        .get(&path.parse().unwrap())
        .map(|track| {
            track
                .keys()
                .iter()
                .map(|k| (k.time, k.value.number().unwrap()))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn attach_track_replaces_the_transform_keyframes_and_undoes() {
    let mut f = fixture();
    let text = text_clip(&mut f.project, 0, 10);
    // A stray transform key and an unrelated opacity key: the op replaces the first and
    // keeps the second.
    for (path, value) in [("transform.position_x", 5.0), ("opacity", 0.5)] {
        ok(
            &mut f.project,
            Operation::SetKeyframe {
                clip: text,
                path: path.parse().unwrap(),
                time: secs(1),
                value: value.into(),
                interpolation: Interpolation::Linear,
            },
        );
    }
    let before = f.project.to_json().unwrap();

    let applied = ok(
        &mut f.project,
        Operation::AttachTrack {
            clip: text,
            keys: vec![key(secs(1), -10.0), key(secs(2), -5.0), key(secs(3), 0.0)],
        },
    );
    let samples = [secs(1), secs(2), secs(3)];
    for path in [
        "transform.position_x",
        "transform.position_y",
        "transform.scale_x",
        "transform.scale_y",
        "transform.rotation",
    ] {
        let keys = keys_of(&f.project, text, path);
        assert_eq!(
            keys.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
            samples,
            "{path} must hold one key per sample"
        );
    }
    assert_eq!(
        keys_of(&f.project, text, "transform.position_x"),
        vec![(secs(1), -10.0), (secs(2), -5.0), (secs(3), 0.0)]
    );
    assert_eq!(keys_of(&f.project, text, "opacity"), vec![(secs(1), 0.5)]);

    // The recorded inverse restores the project byte for byte.
    ok(&mut f.project, applied.inverse);
    assert_eq!(f.project.to_json().unwrap(), before);

    // Empty keys detach the track; undo puts it back.
    let detached = ok(
        &mut f.project,
        Operation::AttachTrack {
            clip: text,
            keys: Vec::new(),
        },
    );
    assert!(keys_of(&f.project, text, "transform.position_x").is_empty());
    assert_eq!(keys_of(&f.project, text, "opacity"), vec![(secs(1), 0.5)]);
    ok(&mut f.project, detached.inverse);
    assert_eq!(f.project.to_json().unwrap(), before);
}

#[test]
fn stickers_can_carry_a_track_and_keys_sample_linearly() {
    let mut f = fixture();
    let track = add_track(&mut f.project, TrackKind::Overlay);
    let sticker = ok(
        &mut f.project,
        Operation::AddSticker {
            track,
            asset: f.image,
            start: secs(0),
            duration: secs(4),
        },
    )
    .created[0];
    ok(
        &mut f.project,
        Operation::AttachTrack {
            clip: sticker,
            keys: vec![
                key(Ticks::ZERO, 0.0),
                key(secs(2), 8.0),
                key(Ticks(secs(4).0 - 1), 16.0),
            ],
        },
    );
    let c = clip(&f.project, sticker);
    let path: reframe_core::property::PropertyPath = "transform.position_x".parse().unwrap();
    let at = |t: Ticks| c.value_at(&path, t).unwrap();
    let near = |got: f64, want: f64| (got - want).abs() < 1e-6;
    assert!(near(at(Ticks::ZERO), 0.0));
    assert!(near(at(secs(1)), 4.0));
    assert!(near(at(secs(3)), 12.0));
    // Past the last key the track holds its value.
    assert!(near(at(secs(5)), 16.0));
    assert!(c.keyframes.get(&path).unwrap().keys().len() == 3);
}

#[test]
fn attach_track_refuses_wrong_kinds_and_hostile_keys() {
    let mut f = fixture();
    let text = text_clip(&mut f.project, 0, 10);
    ok(
        &mut f.project,
        Operation::AttachTrack {
            clip: text,
            keys: vec![key(secs(1), 1.0)],
        },
    );
    // A media clip cannot follow a subject.
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AttachTrack {
                clip: f.a,
                keys: vec![key(secs(1), 1.0)]
            }
        ),
        OpError::Invalid("attach_track clip")
    ));
    for (keys, what) in [
        (
            vec![key(secs(2), 1.0), key(secs(1), 1.0)],
            "unsorted keyframe times",
        ),
        (
            vec![key(secs(1), 1.0), key(secs(1), 2.0)],
            "duplicated keyframe times",
        ),
        (vec![key(Ticks(-1), 1.0)], "negative time"),
        (vec![key(secs(11), 1.0)], "time past the clip end"),
    ] {
        assert!(
            matches!(
                fails(&mut f.project, Operation::AttachTrack { clip: text, keys }),
                OpError::Invalid(_)
            ),
            "{what} must be refused"
        );
    }
    // Values outside the property ranges fail project validation.
    let mut zero_scale = key(secs(1), 1.0);
    zero_scale.scale_x = 0.0;
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AttachTrack {
                clip: text,
                keys: vec![zero_scale]
            }
        ),
        OpError::Project(_)
    ));
    let mut nan_position = key(secs(1), 1.0);
    nan_position.position_y = f64::NAN;
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AttachTrack {
                clip: text,
                keys: vec![nan_position]
            }
        ),
        OpError::Project(_)
    ));
    // More keys than any track may hold.
    let many: Vec<TrackKey> = (0..=MAX_KEYFRAMES)
        .map(|i| key(Ticks(i as i64 * SEC), 1.0))
        .collect();
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AttachTrack {
                clip: text,
                keys: many
            }
        ),
        OpError::Invalid(_)
    ));
    // Unknown clip.
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AttachTrack {
                clip: Id(999_999),
                keys: Vec::new()
            }
        ),
        OpError::MissingClip(_)
    ));
}

#[test]
fn attach_track_survives_a_json_round_trip() {
    let mut f = fixture();
    let text = text_clip(&mut f.project, 0, 10);
    let keys = vec![key(secs(1), -3.5), key(secs(2), 2.25)];
    ok(
        &mut f.project,
        Operation::AttachTrack {
            clip: text,
            keys: keys.clone(),
        },
    );
    let json = f.project.to_json().unwrap();
    let back: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(back.to_json().unwrap(), json);
    assert_eq!(
        keys_of(&back, text, "transform.rotation"),
        vec![(secs(1), 0.0), (secs(2), 0.0)]
    );
    // The op itself round-trips through its own JSON shape.
    let op = Operation::AttachTrack { clip: text, keys };
    let op_json = serde_json::to_string(&op).unwrap();
    assert!(op_json.contains("\"attach_track\""));
    assert_eq!(
        serde_json::from_str::<Operation>(&op_json).unwrap(),
        op,
        "{op_json}"
    );
    assert!(matches!(clip(&back, text).kind, ClipKind::Text(_)));
}
