//! Animations keep their places whatever is done to the clip they are on.
#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use reframe_core::camera::{self, Aim, Camera, CameraParam};
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::hand::{Mark as HandMark, MarkShape};
use reframe_core::graphic::layout::{Moment, Placed};
use reframe_core::graphic::{Graphic, Node, NodeKind, Outline};
use reframe_core::keyframe::{CurveEnd, Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::motion::{
    After, Animation, AnimationPreset, AnimationSlot, DEAF, Listen, Mark, Motion, Order, Parts,
    Side, Spread,
};
use reframe_core::op::Edge;
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::text::TextContent;
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_core::visual::Transform;
use reframe_core::{Canvas, OpError, Operation, Project, Rgba, apply};

use AnimationSlot::{In, Loop, Once, Out, Whole};

const FRAME: i64 = TICKS_PER_SECOND / 50;

fn frames(count: i64) -> Ticks {
    Ticks(count * FRAME)
}

fn canvas(rate: u32) -> Canvas {
    Canvas::new(1000, 500, FrameRate::new(rate, 1).unwrap())
}

/// A project with one clip of `length` frames, and that clip's id.
fn project(kind: ClipKind, length: i64) -> (Project, Id) {
    let mut p = Project::new("motion", canvas(50)).unwrap();
    let made = apply(
        &mut p,
        Operation::AddTrack {
            kind: reframe_core::project::TrackKind::Overlay,
            index: None,
        },
    );
    let track = made.unwrap().created[0];
    let add = Operation::AddClip {
        track,
        kind,
        start: Ticks::ZERO,
        duration: frames(length),
        trim_in: Ticks::ZERO,
    };
    let clip = apply(&mut p, add).unwrap().created[0];
    (p, clip)
}

fn title(length: i64) -> (Project, Id) {
    project(
        ClipKind::Text(Box::new(TextContent::new("Two words"))),
        length,
    )
}

fn animation(preset: &str, slot: AnimationSlot, length: i64) -> Animation {
    Animation::new(preset, slot, frames(length))
}

fn add(p: &mut Project, clip: Id, animations: Vec<Animation>) -> Vec<Id> {
    let before = p.clone();
    let done = apply(p, Operation::AddAnimations { clip, animations }).unwrap();
    let mut undone = p.clone();
    apply(&mut undone, done.inverse).unwrap();
    assert_eq!(undone.timeline, before.timeline);
    let json = p.to_json().unwrap();
    assert_eq!(&Project::from_json(&json).unwrap(), p);
    done.created
}

fn refused(p: &mut Project, clip: Id, animation: Animation) -> bool {
    let animations = vec![animation];
    apply(p, Operation::AddAnimations { clip, animations }).is_err()
}

fn clip(p: &Project, id: Id) -> &Clip {
    p.clip(id).unwrap()
}

/// What moves the whole clip `frame` frames after its start.
fn at(clip: &Clip, frame: i64) -> Motion {
    clip.motions(frames(frame), DEAF).of(None)
}

fn close(a: Motion, b: Motion) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    near(a.shift[0], b.shift[0])
        && near(a.shift[1], b.shift[1])
        && near(a.along[0], b.along[0])
        && near(a.along[1], b.along[1])
        && near(a.scale, b.scale)
        && near(a.rotation, b.rotation)
        && near(a.opacity, b.opacity)
        && near(a.blur, b.blur)
        && near(a.glow, b.glow)
        && near(a.drawn, b.drawn)
        && a.wipe.is_some() == b.wipe.is_some()
}

#[test]
fn the_presets_of_older_projects_look_as_they_did() {
    let (mut p, id) = title(100);
    for (slot, preset) in [(In, "slide_left"), (Out, "zoom"), (Loop, "float")] {
        let animation = Some(AnimationPreset {
            id: preset.into(),
            duration: frames(20),
        });
        apply(
            &mut p,
            Operation::SetAnimation {
                clip: id,
                slot,
                animation,
            },
        )
        .unwrap();
    }
    let float = |frame: f64| 0.02 * (std::f64::consts::TAU * (frame / 20.0).fract()).sin();
    let cubed = |part: f64| part.powi(3);
    let expected = [
        // Half way in: an eighth of the way is left.
        (10, [-0.5 * cubed(0.5), float(10.0)], 1.0, 1.0 - cubed(0.5)),
        (20, [0.0, float(20.0)], 1.0, 1.0),
        (55, [0.0, float(55.0)], 1.0, 1.0),
        (80, [0.0, float(80.0)], 1.0, 1.0),
        (
            95,
            [0.0, float(95.0)],
            1.0 - 0.99 * cubed(0.75),
            1.0 - cubed(0.75),
        ),
    ];
    for (frame, shift, scale, opacity) in expected {
        let expected = Motion {
            shift,
            scale,
            opacity,
            ..Motion::REST
        };
        let now = at(clip(&p, id), frame);
        assert!(close(now, expected), "{frame}: {now:?} {expected:?}");
    }
}

#[test]
fn a_clip_too_short_for_both_ends_shortens_both() {
    let (mut p, id) = title(100);
    add(
        &mut p,
        id,
        vec![animation("fade", In, 30), animation("fade", Out, 10)],
    );
    let trim = |delta| Operation::TrimClip {
        clip: id,
        edge: Edge::Tail,
        delta: frames(delta),
        ripple: false,
    };
    apply(&mut p, trim(-80)).unwrap();
    // 40 frames of animation in 20: 15 to come, 5 to go, and one moment of rest between.
    let c = clip(&p, id);
    assert_eq!(at(c, 0).opacity, 0.0);
    assert!(at(c, 14).opacity < 1.0 && at(c, 16).opacity < 1.0);
    assert_eq!(at(c, 15), Motion::REST);
    assert!(at(c, 19).opacity < 0.6);
    apply(&mut p, trim(80)).unwrap();
    assert!(at(clip(&p, id), 29).opacity < 1.0, "and gets its time back");
    assert_eq!(at(clip(&p, id), 30), Motion::REST);
}

#[test]
fn what_comes_after_another_moves_with_it() {
    let (mut p, id) = title(200);
    let mut first = animation("rise", In, 10);
    first.id = Id(900);
    let mut second = animation("pulse", Once, 10);
    second.after = Some(After {
        animation: Id(900),
        at: Mark::End,
    });
    second.delay = frames(5);
    let mut early = animation("shake", Once, 10);
    early.after = Some(After {
        animation: Id(900),
        at: Mark::End,
    });
    early.delay = frames(-5);
    let ids = add(&mut p, id, vec![first, second, early]);
    let grows = |p: &Project| (0..200).find(|f| at(clip(p, id), *f).scale != 1.0);
    assert_eq!(grows(&p), Some(16));
    let change = |changes: &str| Operation::UpdateAnimation {
        clip: id,
        animation: ids[0],
        changes: serde_json::from_str(changes).unwrap(),
    };
    let longer = format!(r#"{{"duration": {}}}"#, frames(50).0);
    apply(&mut p, change(&longer)).unwrap();
    assert_eq!(grows(&p), Some(56));
    // Taking the first one away leaves the others where they are.
    let gone = Operation::RemoveAnimation {
        clip: id,
        animation: ids[0],
    };
    apply(&mut p, gone).unwrap();
    assert_eq!(grows(&p), Some(56));
    assert_eq!(clip(&p, id).animations[1].delay, frames(45));
    let missing = apply(&mut p, change("{}"));
    assert!(matches!(missing, Err(OpError::MissingAnimation { .. })));
}

#[test]
fn an_ease_is_replaced_and_not_mixed() {
    let (mut p, id) = title(100);
    let ids = add(&mut p, id, vec![animation("rise", In, 10)]);
    for ease in [
        r#"{"spring": {"duration": 317520000, "bounce": 0.3}}"#,
        r#"{"back": {"overshoot": 2.0, "end": "out"}}"#,
        r#""anticipate""#,
        "null",
    ] {
        let changes = serde_json::from_str(&format!(r#"{{"ease": {ease}}}"#)).unwrap();
        apply(
            &mut p,
            Operation::UpdateAnimation {
                clip: id,
                animation: ids[0],
                changes,
            },
        )
        .unwrap();
        let expected: Option<Interpolation> = serde_json::from_str(ease).unwrap();
        assert_eq!(clip(&p, id).animations[0].ease, expected);
    }
    for bad in [
        r#"{"id": 3}"#,
        r#"{"ease": {"steps": {"count": 1}}}"#,
        r#"{"nope": 1}"#,
    ] {
        let changes = serde_json::from_str(bad).unwrap();
        assert!(
            apply(
                &mut p,
                Operation::UpdateAnimation {
                    clip: id,
                    animation: ids[0],
                    changes
                }
            )
            .is_err()
        );
    }
}

#[test]
fn what_cannot_work_is_refused() {
    let (mut p, id) = title(100);
    let with = |change: &dyn Fn(&mut Animation)| {
        let mut animation = animation("fade", In, 10);
        change(&mut animation);
        animation
    };
    let spread = |over| {
        Some(Spread {
            over,
            time: frames(5),
            from: Order::First,
        })
    };
    let cases = [
        with(&|a| a.duration = Ticks::ZERO),
        with(&|a| a.delay = frames(-1)),
        with(&|a| a.node = Some(Id(1))),
        with(&|a| {
            a.after = Some(After {
                animation: Id(77),
                at: Mark::End,
            })
        }),
        with(&|a| a.spread = spread(Parts::Children)),
        with(&|a| a.strength = f64::NAN),
        with(&|a| a.path = Some("M0 0 H5".into())),
        with(&|a| a.preset = "path".into()),
        with(&|a| (a.preset, a.path) = ("path".into(), Some("H5".into()))),
        with(&|a| (a.preset, a.path) = ("morph".into(), Some("M0 0 H5".into()))),
        with(&|a| a.preset = "sound_size".into()),
        with(&|a| a.preset = "no such/thing".into()),
    ];
    for case in cases {
        assert!(refused(&mut p, id, case.clone()), "{case:?}");
    }
    // A preset from a newer version is kept, and does nothing here.
    add(&mut p, id, vec![animation("melt", In, 10)]);
    assert_eq!(at(clip(&p, id), 3), Motion::REST);
    add(&mut p, id, vec![with(&|a| a.spread = spread(Parts::Words))]);
}

#[test]
fn parts_go_in_the_order_that_is_asked_for() {
    let (mut p, id) = title(100);
    let starts = |p: &Project, id: Id, count: usize| -> Vec<i64> {
        let c = clip(p, id);
        let begins = |part: usize| {
            (0..100).find(|frame| {
                let motions = c.motions(frames(*frame), DEAF);
                motions
                    .pieces(None)
                    .iter()
                    .all(|piece| piece.motion(part, count).opacity > 0.0)
            })
        };
        (0..count).map(|part| begins(part).unwrap()).collect()
    };
    for (from, expected) in [
        (Order::First, [1, 6, 11, 16, 21]),
        (Order::Last, [21, 16, 11, 6, 1]),
        (Order::Center, [21, 11, 1, 11, 21]),
        (Order::Edges, [1, 11, 21, 11, 1]),
    ] {
        let mut letters = animation("fade", In, 10);
        letters.spread = Some(Spread {
            over: Parts::Letters,
            time: frames(20),
            from,
        });
        let ids = add(&mut p, id, vec![letters]);
        assert_eq!(starts(&p, id, 5), expected, "{from:?}");
        // The time is that of all letters, however many there are.
        assert_eq!(starts(&p, id, 9).into_iter().max(), Some(21));
        apply(
            &mut p,
            Operation::RemoveAnimation {
                clip: id,
                animation: ids[0],
            },
        )
        .unwrap();
    }
    let mut letters = animation("fade", In, 10);
    letters.spread = Some(Spread {
        over: Parts::Letters,
        time: frames(20),
        from: Order::Random,
    });
    add(&mut p, id, vec![letters]);
    let mut random = starts(&p, id, 5);
    assert_ne!(random, [1, 6, 11, 16, 21]);
    random.sort_unstable();
    assert_eq!(random, [1, 6, 11, 16, 21]);
    assert!(
        clip(&p, id)
            .motions(frames(31), DEAF)
            .pieces(None)
            .is_empty(),
        "all of them rest"
    );
}

#[test]
fn poses_are_held() {
    let (mut p, id) = title(100);
    let mut drawn = animation("rise", In, 12);
    drawn.hold = frames(3);
    add(&mut p, id, vec![drawn]);
    let c = clip(&p, id);
    for frame in 0..12 {
        assert_eq!(at(c, frame), at(c, frame / 3 * 3), "{frame}");
    }
    assert_ne!(at(c, 2), at(c, 3));
    assert_eq!(at(c, 12), Motion::REST);
}

#[test]
fn a_path_ends_or_begins_where_the_thing_rests() {
    let (mut p, id) = title(100);
    let along = |slot, at: i64| {
        let mut walk = animation("path", slot, 10);
        walk.path = Some("M500 500 h100 v50".into());
        walk.ease = Some(Interpolation::Linear);
        walk.turn = true;
        walk.delay = frames(at);
        walk
    };
    add(
        &mut p,
        id,
        vec![along(In, 0), along(Once, 40), along(Out, 0)],
    );
    let c = clip(&p, id);
    assert_eq!(at(c, 0).along, [-100.0, -50.0]);
    assert_eq!(at(c, 9).along, [0.0, -15.0]);
    assert_eq!((at(c, 5).rotation, at(c, 9).rotation), (0.0, 90.0));
    assert_eq!(at(c, 10), Motion::REST);
    assert_eq!(at(c, 42).along, [30.0, 0.0]);
    assert_eq!(at(c, 60), Motion::REST);
    assert!((at(c, 99).along[1] - 35.0).abs() < 1e-9, "{:?}", at(c, 99));
}

#[test]
fn a_sound_moves_what_listens_to_it() {
    let (mut p, id) = title(100);
    let mut beat = animation("sound_size", Loop, 1);
    beat.listen = Some(Listen {
        clip: Id(5),
        to: Default::default(),
    });
    beat.delay = frames(10);
    add(&mut p, id, vec![beat]);
    let level = |listen: &Listen, time: Ticks| {
        assert_eq!(listen.clip, Id(5));
        time.0 as f64 / frames(100).0 as f64
    };
    let size = |frame| clip(&p, id).motions(frames(frame), &level).of(None).scale;
    assert_eq!(size(5), 1.0);
    assert!((size(40) - 1.1).abs() < 1e-9);
}

#[test]
fn a_new_entrance_holds_on_to_the_edge_a_split_made() {
    let (mut p, id) = title(100);
    let mut slow = animation("fade", In, 60);
    slow.id = Id(1);
    add(&mut p, id, vec![slow, animation("float", Loop, 30)]);
    apply(
        &mut p,
        Operation::SplitClip {
            clip: id,
            at: frames(50),
        },
    )
    .unwrap();
    let right = p.timeline.overlay[0].clips[1].id;
    assert!(at(clip(&p, right), 0).opacity < 1.0, "still fading");
    let animation = Some(AnimationPreset {
        id: "pop".into(),
        duration: frames(10),
    });
    apply(
        &mut p,
        Operation::SetAnimation {
            clip: right,
            slot: In,
            animation,
        },
    )
    .unwrap();
    assert_eq!(at(clip(&p, right), 0).opacity, 0.0);
    assert_eq!(at(clip(&p, right), 0).scale, 0.0);
    assert_eq!(at(clip(&p, right), 11).opacity, 1.0);
}

fn rect(x: f64) -> Node {
    Node {
        stroke: Some(Outline::new(Rgba::WHITE, 2.0)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(x, 10.0, 50.0, 50.0)
    }
}

#[test]
fn a_node_is_moved_with_its_keys_and_forgotten_with_its_animations() {
    let graphic = Graphic {
        nodes: vec![rect(0.0), rect(100.0)],
        ..Graphic::new(1000.0, 500.0)
    };
    let (mut p, id) = project(ClipKind::Graphic(Box::new(graphic)), 100);
    let ClipKind::Graphic(graphic) = clip(&p, id).kind.clone() else {
        panic!("a graphic")
    };
    let [first, second] = [0, 1].map(|i| graphic.nodes[i].id);
    let position = PropertyPath::Node {
        node: first,
        property: reframe_core::graphic::NodeProperty::Position,
    };
    for (time, x) in [(0, 0.0), (10, 300.0)] {
        let key = Operation::SetKeyframe {
            clip: id,
            path: position.clone(),
            time: frames(time),
            value: KeyValue::Point { point: [x, 10.0] },
            interpolation: Interpolation::Linear,
        };
        apply(&mut p, key).unwrap();
    }
    let changes = serde_json::from_str(r#"{"y": 110.0}"#).unwrap();
    apply(
        &mut p,
        Operation::UpdateNode {
            clip: id,
            node: first,
            changes,
        },
    )
    .unwrap();
    let keys = clip(&p, id).keyframes[&position].keys().to_vec();
    let points = keys.iter().map(|key| key.value);
    let expected = [[0.0, 110.0], [300.0, 110.0]].map(|point| KeyValue::Point { point });
    assert!(points.eq(expected));

    let on = |node| Animation {
        node: Some(node),
        ..animation("rise", In, 10)
    };
    let mut after = on(second);
    after.after = Some(After {
        animation: Id(3),
        at: Mark::End,
    });
    add(
        &mut p,
        id,
        vec![
            Animation {
                id: Id(3),
                ..on(first)
            },
            after,
        ],
    );
    apply(
        &mut p,
        Operation::DeleteNode {
            clip: id,
            node: first,
        },
    )
    .unwrap();
    let left = &clip(&p, id).animations;
    assert_eq!(
        (left.len(), left[0].node, left[0].delay),
        (1, Some(second), frames(10))
    );
    assert!(clip(&p, id).keyframes.is_empty());
}

#[test]
fn moving_a_clip_takes_its_keys_along() {
    let (mut p, id) = title(100);
    let track = |a: f64, b: f64| {
        let key = |time, value: f64| Keyframe {
            time: frames(time),
            value: value.into(),
            interpolation: Interpolation::Linear,
        };
        KeyframeTrack::new(vec![key(0, a), key(10, b)]).unwrap()
    };
    for key in track(-200.0, 0.0).keys() {
        let set = Operation::SetKeyframe {
            clip: id,
            path: PropertyPath::PositionX,
            time: key.time,
            value: key.value,
            interpolation: key.interpolation,
        };
        apply(&mut p, set).unwrap();
    }
    let transform = Transform {
        position_x: 40.0,
        ..Transform::default()
    };
    apply(
        &mut p,
        Operation::SetTransform {
            clip: id,
            transform,
        },
    )
    .unwrap();
    assert_eq!(
        clip(&p, id).keyframes[&PropertyPath::PositionX],
        track(-160.0, 40.0)
    );
}

/// Where the clip is at a frame, with keyframes and animations.
fn place(p: &Project, id: Id, frame: i64) -> [f64; 5] {
    let c = clip(p, id);
    let motion = at(c, frame);
    let value = |path| c.value_at(&path, frames(frame)).unwrap();
    let [x, y] = motion.offset([1000.0, 500.0]);
    [
        value(PropertyPath::PositionX) + x,
        value(PropertyPath::PositionY) + y,
        value(PropertyPath::ScaleX) * motion.scale,
        value(PropertyPath::Rotation) + motion.rotation,
        value(PropertyPath::Opacity) * motion.opacity,
    ]
}

#[test]
fn keyframes_made_from_animations_look_the_same() {
    let (mut p, id) = title(150);
    let transform = Transform {
        position_x: 40.0,
        scale_x: 0.5,
        ..Transform::default()
    };
    apply(
        &mut p,
        Operation::SetTransform {
            clip: id,
            transform,
        },
    )
    .unwrap();
    let mut spring = animation("slide_left", In, 30);
    spring.ease = Interpolation::named("spring_bouncy");
    let all = vec![
        spring,
        animation("spin", Out, 20),
        animation("float", Loop, 60),
        animation("blink", Loop, 7),
        animation("wipe_left", In, 5),
    ];
    let ids = add(&mut p, id, all);
    let before: Vec<_> = (0..150).map(|frame| place(&p, id, frame)).collect();
    let done = apply(
        &mut p,
        Operation::AnimationsToKeyframes {
            clip: id,
            animation: None,
        },
    )
    .unwrap();
    // Keyframes cannot say a wipe, so that one stays.
    let left: Vec<Id> = clip(&p, id).animations.iter().map(|a| a.id).collect();
    assert_eq!(left, ids[4..]);
    for (frame, before) in before.iter().enumerate() {
        let after = place(&p, id, frame as i64);
        for (i, limit) in [0.5, 0.5, 0.01, 0.1, 0.005].into_iter().enumerate() {
            let off = (before[i] - after[i]).abs();
            assert!(off <= limit, "{frame} {i}: {before:?} {after:?}");
        }
    }
    let keys = clip(&p, id).keyframes[&PropertyPath::PositionX].len();
    assert!(keys < 40, "{keys} keys");
    apply(&mut p, done.inverse).unwrap();
    assert_eq!(clip(&p, id).animations.len(), 5);
    let wipe = Operation::AnimationsToKeyframes {
        clip: id,
        animation: Some(ids[4]),
    };
    assert!(matches!(apply(&mut p, wipe), Err(OpError::BadAnimation(_))));
}

#[test]
fn children_get_keyframes_of_their_own() {
    let graphic = Graphic {
        nodes: vec![rect(0.0), rect(100.0), rect(200.0)],
        ..Graphic::new(1000.0, 500.0)
    };
    let (mut p, id) = project(ClipKind::Graphic(Box::new(graphic)), 100);
    let mut rise = animation("rise", In, 10);
    rise.spread = Some(Spread {
        over: Parts::Children,
        time: frames(20),
        from: Order::First,
    });
    add(&mut p, id, vec![rise]);
    apply(
        &mut p,
        Operation::AnimationsToKeyframes {
            clip: id,
            animation: None,
        },
    )
    .unwrap();
    let c = clip(&p, id);
    assert!(c.animations.is_empty());
    // Position and opacity of each.
    assert_eq!(c.keyframes.len(), 6);
    let rests = c.keyframes.iter().filter_map(|(path, track)| {
        let still = track
            .keys()
            .windows(2)
            .find(|pair| pair[0].value == pair[1].value);
        still.map(|_| path.to_string())
    });
    assert_eq!(rests.count(), 6);
}

#[test]
fn eases_start_at_their_start_and_end_at_their_end() {
    let ends = [CurveEnd::In, CurveEnd::Out, CurveEnd::InOut];
    let mut all: Vec<Interpolation> = Interpolation::NAMED.iter().map(|(_, ease)| *ease).collect();
    for end in ends {
        all.extend([
            Interpolation::Power { exponent: 2.0, end },
            Interpolation::Sine { end },
            Interpolation::Expo { end },
            Interpolation::Circ { end },
            Interpolation::Back {
                overshoot: 1.7,
                end,
            },
            Interpolation::Elastic {
                amplitude: 1.5,
                period: 0.4,
                end,
            },
            Interpolation::Bounce { end },
        ]);
    }
    for ease in all {
        ease.validate().unwrap();
        for span in [1, TICKS_PER_SECOND / 10, TICKS_PER_SECOND * 3] {
            let at = |t| ease.progress_over(t, Ticks(span));
            if ease != Interpolation::Hold {
                assert!(
                    at(0.0).abs() < 1e-9 && (at(1.0) - 1.0).abs() < 1e-9,
                    "{ease:?} {span}"
                );
            }
            for i in 0..=100 {
                let value = at(f64::from(i) / 100.0);
                assert!((-2.0..=3.0).contains(&value), "{ease:?} {i}: {value}");
            }
        }
        let json = serde_json::to_string(&ease).unwrap();
        assert_eq!(serde_json::from_str::<Interpolation>(&json).unwrap(), ease);
    }
    // The usual reference points of the named curves.
    let named = |name| Interpolation::named(name).unwrap();
    let half = |ease: Interpolation| ease.progress(0.5);
    assert!((half(named("back")) - 1.087_697_5).abs() < 1e-6);
    assert!((half(named("bounce")) - 0.765_625).abs() < 1e-9);
    let square = Interpolation::Power {
        exponent: 2.0,
        end: CurveEnd::In,
    };
    assert_eq!(half(square), 0.25);
    assert_eq!(half(named("steps")), 2.0 / 3.0);
    let bouncy = named("spring_bouncy");
    let top = (0..=1000).map(|i| bouncy.progress(f64::from(i) / 1000.0));
    let top = top.fold(0.0, f64::max);
    assert!((1.15..1.18).contains(&top), "{top}");
    assert!(named("spring_smooth").length() < bouncy.length());
}

#[derive(Debug, Clone)]
enum Edit {
    Move(i64),
    Head(i64),
    Tail(i64),
    Rate(bool),
    Grow(f64),
}

fn edits() -> impl Strategy<Value = Vec<Edit>> {
    let one = prop_oneof![
        (0i64..500).prop_map(Edit::Move),
        (-30i64..60).prop_map(Edit::Head),
        (-60i64..60).prop_map(Edit::Tail),
        any::<bool>().prop_map(Edit::Rate),
        (0.1f64..3.0).prop_map(Edit::Grow),
    ];
    prop::collection::vec(one, 1..12)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn whatever_is_done_to_a_clip_it_comes_rests_and_goes(edits in edits(), delay in 0i64..20) {
        let (mut p, id) = title(200);
        let mut later = animation("slide_left", In, 15);
        later.delay = frames(delay);
        add(&mut p, id, vec![later, animation("rise", Out, 10)]);
        for edit in edits {
            let op = match edit {
                Edit::Move(to) => {
                    let track = p.timeline.overlay[0].id;
                    Operation::MoveClip { clip: id, track, start: frames(to) }
                }
                Edit::Head(delta) => Operation::TrimClip { clip: id, edge: Edge::Head, delta: frames(delta), ripple: false },
                Edit::Tail(delta) => Operation::TrimClip { clip: id, edge: Edge::Tail, delta: frames(delta), ripple: false },
                Edit::Rate(fast) => Operation::SetCanvas { canvas: canvas(if fast { 60 } else { 25 }) },
                Edit::Grow(scale) => {
                    let transform = Transform { scale_x: scale, scale_y: scale, ..clip(&p, id).transform };
                    Operation::SetTransform { clip: id, transform }
                }
            };
            let _ = apply(&mut p, op);
            let c = clip(&p, id);
            let length = c.duration.0;
            let now = |ticks: i64| c.motions(Ticks(ticks), DEAF).of(None);
            prop_assert_eq!(now(0).opacity, 0.0);
            prop_assert!(now(length - 1).opacity < 1e-3, "{:?}", now(length - 1));
            let (come, go) = ((delay + 15) * FRAME, 10 * FRAME);
            if come + go <= length {
                prop_assert_eq!(now(come), Motion::REST);
                prop_assert_eq!(now(length - go), Motion::REST);
                prop_assert!(now(come - FRAME).shift[0] < 0.0);
                prop_assert!(now(length - go + FRAME).shift[1] > 0.0);
            } else {
                // Neither starts before the other is over.
                let both = (0..=100).map(|i| now((length - 1) * i / 100));
                for motion in both {
                    prop_assert!(motion.shift[0] == 0.0 || motion.shift[1] == 0.0);
                }
            }
        }
    }

    #[test]
    fn a_split_changes_no_frame(
        cuts in prop::collection::vec(1i64..160, 1..4),
        seed in any::<u32>(),
        length in 20i64..160,
        related in any::<bool>(),
    ) {
        let (mut p, id) = title(length);
        let mut wiggle = animation("wiggle", Loop, 13);
        wiggle.seed = seed;
        let mut pulse = animation("pulse", Once, 9);
        pulse.delay = frames(8);
        if related {
            pulse.after = Some(After { animation: Id(1), at: Mark::End });
        }
        let first = Animation { id: Id(1), ..animation("rise", In, 25) };
        let mut wait = animation("blur", Out, 20);
        wait.delay = frames(5);
        let mut wipe = animation("wipe_up", In, 40);
        wipe.delay = frames(3);
        let film = animation("ken_burns", Whole, 1);
        add(&mut p, id, vec![first, pulse, wiggle, wait, wipe, film]);
        let before: Vec<Motion> = (0..length).map(|frame| at(clip(&p, id), frame)).collect();
        for cut in cuts {
            let time = frames(cut);
            let under = p.timeline.overlay[0].clips.iter().find(|c| c.start < time && time < c.end().unwrap());
            if let Some(clip) = under.map(|c| c.id) {
                apply(&mut p, Operation::SplitClip { clip, at: time }).unwrap();
            }
        }
        for (frame, before) in before.into_iter().enumerate() {
            let time = frames(frame as i64);
            let mut clips = p.timeline.overlay[0].clips.iter();
            let c = clips.find(|c| c.start <= time && time < c.end().unwrap()).unwrap();
            let now = c.motions(Ticks(time.0 - c.start.0), DEAF).of(None);
            prop_assert!(close(now, before), "{frame}: {now:?} {before:?}");
            let same = match (now.wipe, before.wipe) {
                (Some(a), Some(b)) => (a.shown - b.shown).abs() < 1e-6 && a.from == Side::Top,
                (a, b) => a == b,
            };
            prop_assert!(same, "{frame}");
        }
    }
}

#[test]
fn only_text_counts() {
    let (mut p, id) = title(100);
    let mut count = animation("count", In, 10);
    count.ease = Some(Interpolation::Linear);
    add(&mut p, id, vec![count.clone()]);
    assert_eq!(at(clip(&p, id), 4).count, 0.4);
    assert_eq!(at(clip(&p, id), 10), Motion::REST);
    let graphic = Graphic {
        nodes: vec![rect(0.0)],
        ..Graphic::new(1000.0, 500.0)
    };
    let (mut p, id) = project(ClipKind::Graphic(Box::new(graphic)), 100);
    assert!(refused(&mut p, id, count));
}

#[test]
fn a_changed_word_keeps_its_animations() {
    let (mut p, id) = title(100);
    let letters = Animation {
        spread: Some(Spread {
            over: Parts::Letters,
            time: frames(10),
            from: Order::First,
        }),
        ..animation("rise", In, 10)
    };
    add(&mut p, id, vec![letters]);
    let before = clip(&p, id).animations.clone();
    let content = TextContent::new("Two longer words");
    apply(&mut p, Operation::UpdateText { clip: id, content }).unwrap();
    assert_eq!(clip(&p, id).animations, before);
    // The letters that are new move like the others.
    let moving = |t: i64| {
        let motions = clip(&p, id).motions(frames(t), DEAF);
        motions.pieces(None).len()
    };
    assert!(moving(5) > 0 && moving(50) == 0);
}

#[test]
fn a_camera_move_fits_itself_to_any_length() {
    let (mut p, id) = title(100);
    add(&mut p, id, vec![animation("push_in", Whole, 1)]);
    let scale = |p: &Project, part: f64| {
        let c = clip(p, id);
        let time = Ticks((c.duration.0 as f64 * part) as i64);
        c.motions(time, DEAF).of(None).scale
    };
    let looks = |p: &Project| {
        assert_eq!(scale(p, 0.0), 1.0);
        assert!((scale(p, 0.5) - 1.125).abs() < 1e-6);
        assert!((scale(p, 1.0) - 1.25).abs() < 1e-6);
    };
    looks(&p);
    let trim = |edge, delta| Operation::TrimClip {
        clip: id,
        edge,
        delta: frames(delta),
        ripple: false,
    };
    apply(&mut p, trim(Edge::Tail, -37)).unwrap();
    looks(&p);
    apply(&mut p, trim(Edge::Head, 20)).unwrap();
    looks(&p);
    apply(&mut p, trim(Edge::Tail, 80)).unwrap();
    looks(&p);
}

#[test]
fn a_camera_move_belongs_to_the_whole_clip_alone() {
    let (mut p, id) = title(100);
    let move_ = |change: fn(&mut Animation)| {
        let mut animation = animation("push_in", Whole, 1);
        change(&mut animation);
        animation
    };
    assert!(refused(&mut p, id, move_(|a| a.delay = frames(3))));
    assert!(refused(&mut p, id, move_(|a| a.node = Some(Id(1)))));
    // Only between the nodes of a graphic that covers the canvas.
    let travel = |a: &mut Animation| {
        a.preset = camera::TRAVEL.into();
        a.aim = Some(Aim {
            from: None,
            to: Some(Id(1)),
        });
    };
    assert!(refused(&mut p, id, move_(travel)));
    assert!(refused(
        &mut p,
        id,
        move_(|a| a.preset = camera::TRAVEL.into())
    ));
}

/// A photo behind, a mark that goes with the camera and a word that stays, on a 1000 by 500 canvas.
fn scene() -> (Project, Id, [Id; 3]) {
    let rect = |x, y, w, h, depth| Node {
        depth,
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(x, y, w, h)
    };
    let word = Node {
        depth: 0.0,
        ..Node::text(TextContent::new("Still")).at(100.0, 50.0, 300.0, 80.0)
    };
    let nodes = vec![
        rect(0.0, 0.0, 1000.0, 500.0, 0.5),
        rect(700.0, 300.0, 100.0, 50.0, 1.0),
        word,
    ];
    let graphic = Graphic {
        nodes,
        ..Graphic::new(1000.0, 500.0)
    };
    let (p, id) = project(ClipKind::Graphic(Box::new(graphic)), 100);
    let ClipKind::Graphic(graphic) = &clip(&p, id).kind else {
        panic!("a graphic");
    };
    let ids = [0, 1, 2].map(|i| graphic.nodes[i].id);
    (p, id, ids)
}

fn seen<T>(p: &Project, id: Id, frame: i64, look: impl Fn(&[Placed<'_>]) -> T) -> T {
    let c = clip(p, id);
    let ClipKind::Graphic(graphic) = &c.kind else {
        panic!("a graphic");
    };
    let motions = c.motions(frames(frame), DEAF);
    let moment = Moment {
        keyframes: &c.keyframes,
        time: frames(frame),
        motions: &motions,
    };
    look(&graphic.layout([1000.0, 500.0], moment, &|_, _, _| [300.0, 80.0]))
}

/// The left upper corner and the width of a node.
fn spot(placed: &[Placed<'_>], node: usize) -> [f64; 3] {
    let placed = &placed[node];
    let [x, y] = placed.local.apply([0.0, 0.0]);
    [x, y, placed.local.apply([placed.size[0], 0.0])[0] - x]
}

#[test]
fn depth_zero_stays_and_depth_one_moves_with_the_camera() {
    let (mut p, id, _) = scene();
    let rest = [0, 1, 2].map(|node| seen(&p, id, 0, |placed| spot(placed, node)));
    let camera = Camera {
        x: 200.0,
        y: 100.0,
        zoom: 2.0,
        rotation: 0.0,
    };
    apply(&mut p, Operation::SetGraphicCamera { clip: id, camera }).unwrap();
    let now = [0, 1, 2].map(|node| seen(&p, id, 0, |placed| spot(placed, node)));
    assert_eq!(now[2], rest[2], "the text");
    // The camera looks at 700, 350.
    assert_eq!(now[1], [500.0, 150.0, 200.0], "the mark");
    let half = 2f64.sqrt();
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(close(now[0][2], 1000.0 * half) && close(now[0][0], 500.0 - half * 600.0));

    // The same from keyframes.
    apply(
        &mut p,
        Operation::SetGraphicCamera {
            clip: id,
            camera: Camera::default(),
        },
    )
    .unwrap();
    for param in CameraParam::ALL {
        for (time, camera) in [(0, Camera::default()), (50, camera)] {
            let key = Operation::SetKeyframe {
                clip: id,
                path: PropertyPath::Camera(param),
                time: frames(time),
                value: camera.get(param).into(),
                interpolation: Interpolation::Linear,
            };
            apply(&mut p, key).unwrap();
        }
    }
    let json = p.to_json().unwrap();
    let p = Project::from_json(&json).unwrap();
    assert_eq!(
        [0, 1, 2].map(|node| seen(&p, id, 0, |placed| spot(placed, node))),
        rest
    );
    assert_eq!(
        [0, 1, 2].map(|node| seen(&p, id, 50, |placed| spot(placed, node))),
        now
    );
}

#[test]
fn a_mark_on_a_still_text_is_still_too() {
    let (mut p, id, [_, _, word]) = scene();
    let mark = HandMark {
        on: word,
        shape: MarkShape::Underline,
        words: None,
        gap: 0.0,
    };
    let node = Node {
        stroke: Some(Outline::new(Rgba::WHITE, 4.0)),
        ..Node::new(NodeKind::Mark(mark))
    };
    let marked = Operation::AddNode {
        clip: id,
        parent: None,
        index: None,
        node: Box::new(node),
    };
    apply(&mut p, marked).unwrap();
    add(&mut p, id, vec![animation("push_in", Whole, 1)]);
    for frame in [0, 60, 100] {
        let [text, mark] = [2, 3].map(|node| seen(&p, id, frame, |placed| spot(placed, node)));
        assert_eq!(text, mark, "{frame}");
    }
}

#[test]
fn a_camera_travels_to_a_node_and_forgets_one_that_is_gone() {
    let (mut p, id, [_, mark, _]) = scene();
    let travel = Animation {
        aim: Some(Aim {
            from: None,
            to: Some(mark),
        }),
        ..animation(camera::TRAVEL, Whole, 1)
    };
    add(&mut p, id, vec![travel]);
    let rest = [700.0, 300.0, 100.0];
    assert_eq!(seen(&p, id, 0, |placed| spot(placed, 1)), rest);
    let [x, y, wide] = seen(&p, id, 100, |placed| spot(placed, 1));
    assert!((wide - 300.0).abs() < 1e-6, "three times as large: {wide}");
    assert!((x + wide / 2.0 - 500.0).abs() < 1e-6 && (y + 75.0 - 250.0).abs() < 1e-6);
    // What is behind still covers the canvas.
    let [x, y, wide] = seen(&p, id, 100, |placed| spot(placed, 0));
    assert!(x <= 0.0 && y <= 0.0 && x + wide >= 1000.0);
    // The clip itself does not move as well.
    assert_eq!(at(clip(&p, id), 100), Motion::REST);

    // A copy goes to its own node.
    let copy = Operation::DuplicateClip {
        clip: id,
        track: None,
        start: None,
    };
    let copied = apply(&mut p, copy).unwrap().created[0];
    let aim = |p: &Project, id| clip(p, id).animations.first().and_then(|a| a.aim?.to);
    assert!(aim(&p, copied).is_some() && aim(&p, copied) != Some(mark));
    let gone = Operation::DeleteNode {
        clip: id,
        node: mark,
    };
    apply(&mut p, gone).unwrap();
    assert!(clip(&p, id).animations.is_empty());
}
