#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::collections::BTreeMap;

use common::*;
use reframe_core::audio::AudioProps;
use reframe_core::effects::{EffectSpec, ParamSpec, ParamValue, StaticRegistry};
use reframe_core::keyframe::Interpolation;
use reframe_core::op::{AnimationSlot, Edge};
use reframe_core::project::{Id, LutColors, ProjectError, TableColors, TrackKind};
use reframe_core::property::{MaskParam, PropertyPath};
use reframe_core::speed::{SpeedCurve, SpeedPoint};
use reframe_core::text::TextContent;
use reframe_core::visual::{
    Adjustments, Animation, BlendMode, ChromaKey, CropRect, Filter, Mask, MaskShape, Transform,
    Transition,
};
use reframe_core::{
    ClipKind, ColorBlending, ColorRange, ColorSettings, Deflicker, OpError, Operation, Project,
    Rgba, Stabilization, Ticks, apply_with,
};

#[test]
fn smart_processing_is_validated_undoable_and_reported() {
    let mut f = fixture();
    let before = clip(&f.project, f.a);
    let key = |name: &str| Some(name.parse().unwrap());
    let stabilization = Stabilization {
        strength: 0.5,
        analysis: key("stabilize-1-00000000000000ff-0-100-10"),
    };
    let deflicker = Deflicker {
        analysis: key("deflicker-1-00000000000000ff-0-100-10"),
    };
    let applied = ok(
        &mut f.project,
        Operation::SetSmartProcessing {
            clip: f.a,
            stabilization: Some(stabilization),
            deflicker: Some(deflicker),
            slowmo: true,
            cutout: true,
        },
    );
    assert_eq!(applied.changes.clips, vec![f.a]);
    assert_eq!(clip(&f.project, f.a).stabilization, Some(stabilization));
    assert_eq!(clip(&f.project, f.a).deflicker, Some(deflicker));
    assert!(clip(&f.project, f.a).slowmo);
    assert!(clip(&f.project, f.a).cutout);
    ok(&mut f.project, applied.inverse);
    assert_eq!(clip(&f.project, f.a), before);

    let too_strong = Stabilization {
        strength: 1.5,
        ..stabilization
    };
    let of_another_kind = Stabilization {
        analysis: deflicker.analysis,
        ..stabilization
    };
    for invalid in [too_strong, of_another_kind] {
        let set = Operation::SetSmartProcessing {
            clip: f.a,
            stabilization: Some(invalid),
            deflicker: None,
            slowmo: false,
            cutout: false,
        };
        assert!(matches!(
            fails(&mut f.project, set),
            OpError::Project(ProjectError::InvalidField { .. })
        ));
    }
}

#[test]
fn visual_setters_round_trip_and_reject_bad_values() {
    let mut f = fixture();
    let t = Transform {
        position_x: 10.0,
        scale_x: 2.0,
        rotation: 45.0,
        flip_h: true,
        ..Transform::default()
    };
    ok(
        &mut f.project,
        Operation::SetTransform {
            clip: f.a,
            transform: t,
        },
    );
    assert_eq!(clip(&f.project, f.a).transform, t);
    let bad = Transform {
        scale_x: 0.0,
        ..Transform::default()
    };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetTransform {
                clip: f.a,
                transform: bad
            }
        ),
        OpError::Project(ProjectError::InvalidField { .. })
    ));
    let nan = Transform {
        position_x: f64::NAN,
        ..Transform::default()
    };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetTransform {
                clip: f.a,
                transform: nan
            }
        ),
        OpError::Project(_)
    ));

    for v in [0.0, 0.5, 1.0] {
        ok(
            &mut f.project,
            Operation::SetOpacity {
                clip: f.a,
                opacity: v,
            },
        );
        assert_eq!(clip(&f.project, f.a).opacity, v);
    }
    for v in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            fails(
                &mut f.project,
                Operation::SetOpacity {
                    clip: f.a,
                    opacity: v
                }
            ),
            OpError::Project(_)
        ));
    }
    for blend in BlendMode::ALL {
        ok(&mut f.project, Operation::SetBlend { clip: f.a, blend });
        assert_eq!(clip(&f.project, f.a).blend, blend);
    }
    let crop = CropRect {
        left: 0.1,
        top: 0.2,
        right: 0.3,
        bottom: 0.1,
    };
    ok(&mut f.project, Operation::SetCrop { clip: f.a, crop });
    assert_eq!(clip(&f.project, f.a).transform.crop, crop);
    let overcrop = CropRect {
        left: 0.6,
        top: 0.0,
        right: 0.6,
        bottom: 0.0,
    };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetCrop {
                clip: f.a,
                crop: overcrop
            }
        ),
        OpError::Project(_)
    ));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::SetOpacity {
                clip: Id(9999),
                opacity: 1.0
            }
        ),
        OpError::MissingClip(Id(9999))
    );
}

#[test]
fn mask_chroma_adjustments_filter_lut() {
    let mut f = fixture();
    let mask = Mask::new(MaskShape::Circle);
    ok(
        &mut f.project,
        Operation::SetMask {
            clip: f.a,
            mask: Some(mask.clone()),
        },
    );
    ok(
        &mut f.project,
        Operation::SetKeyframe {
            clip: f.a,
            path: PropertyPath::Mask(MaskParam::Feather),
            time: Ticks::ZERO,
            value: 1.0.into(),
            interpolation: Interpolation::Linear,
        },
    );
    // Removing the mask drops its keyframes (they would dangle).
    ok(
        &mut f.project,
        Operation::SetMask {
            clip: f.a,
            mask: None,
        },
    );
    let a = clip(&f.project, f.a);
    assert!(a.mask.is_none() && a.keyframes.is_empty());
    let mut bad = Mask::new(MaskShape::Circle);
    bad.feather = -5.0;
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetMask {
                clip: f.a,
                mask: Some(bad)
            }
        ),
        OpError::Project(_)
    ));

    let key = ChromaKey {
        color: Rgba::GREEN,
        intensity: 40.0,
        shadow: 10.0,
    };
    ok(
        &mut f.project,
        Operation::SetChromaKey {
            clip: f.a,
            chroma_key: Some(key),
        },
    );
    assert_eq!(clip(&f.project, f.a).chroma_key, Some(key));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetChromaKey {
                clip: f.a,
                chroma_key: Some(ChromaKey {
                    intensity: 101.0,
                    ..key
                })
            }
        ),
        OpError::Project(_)
    ));
    ok(
        &mut f.project,
        Operation::SetChromaKey {
            clip: f.a,
            chroma_key: None,
        },
    );

    let adjustments = Adjustments {
        brightness: 20.0,
        contrast: -10.0,
        ..Adjustments::default()
    };
    ok(
        &mut f.project,
        Operation::SetAdjustment {
            clip: f.a,
            adjustments: adjustments.clone(),
        },
    );
    assert_eq!(clip(&f.project, f.a).adjustments, adjustments);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetAdjustment {
                clip: f.a,
                adjustments: Adjustments {
                    brightness: 900.0,
                    ..Adjustments::default()
                }
            }
        ),
        OpError::Project(_)
    ));

    ok(
        &mut f.project,
        Operation::SetFilter {
            clip: f.a,
            filter: Some(Filter {
                id: "warm".into(),
                intensity: 0.5,
            }),
        },
    );
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetFilter {
                clip: f.a,
                filter: Some(Filter {
                    id: "bad id".into(),
                    intensity: 0.5
                })
            }
        ),
        OpError::Project(_)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetFilter {
                clip: f.a,
                filter: Some(Filter {
                    id: "warm".into(),
                    intensity: 2.0
                })
            }
        ),
        OpError::Project(_)
    ));
    ok(
        &mut f.project,
        Operation::SetFilter {
            clip: f.a,
            filter: None,
        },
    );

    ok(
        &mut f.project,
        Operation::SetLut {
            clip: f.a,
            lut: Some(f.lut),
        },
    );
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetLut {
                clip: f.a,
                lut: Some(f.video)
            }
        ),
        OpError::Project(ProjectError::WrongAssetKind { .. })
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetLut {
                clip: f.a,
                lut: Some(Id(9999))
            }
        ),
        OpError::Project(ProjectError::MissingAsset { .. })
    ));
    ok(
        &mut f.project,
        Operation::SetLut {
            clip: f.a,
            lut: None,
        },
    );
}

#[test]
fn only_a_lut_states_its_colours() {
    let mut f = fixture();
    let before = f.project.to_json().unwrap();
    let colors = LutColors {
        input: TableColors::Hlg,
        output: TableColors::Normal,
    };
    let set = |asset| Operation::SetLutColors { asset, colors };
    let applied = ok(&mut f.project, set(f.lut));
    assert_eq!(f.project.asset(f.lut).unwrap().lut_colors, colors);
    assert_eq!(applied.changes.time_range, Some((Ticks::ZERO, secs(20))));
    let read = Project::from_json(&f.project.to_json().unwrap()).unwrap();
    assert_eq!(read, f.project);
    ok(&mut f.project, applied.inverse);
    assert_eq!(f.project.to_json().unwrap(), before);
    assert!(matches!(
        fails(&mut f.project, set(f.video)),
        OpError::Project(ProjectError::WrongAssetKind { .. })
    ));
    assert!(matches!(
        fails(&mut f.project, set(Id(9999))),
        OpError::MissingAsset(_)
    ));
}

#[test]
fn transitions_and_animations() {
    let mut f = fixture();
    let fade = Transition {
        kind: "fade".into(),
        duration: secs(1),
        ease: Interpolation::EaseInOut,
    };
    ok(
        &mut f.project,
        Operation::SetTransition {
            clip: f.a,
            edge: Edge::Head,
            transition: Some(fade.clone()),
        },
    );
    ok(
        &mut f.project,
        Operation::SetTransition {
            clip: f.a,
            edge: Edge::Tail,
            transition: Some(fade.clone()),
        },
    );
    let a = clip(&f.project, f.a);
    assert_eq!(
        (a.transition_in.as_ref(), a.transition_out.as_ref()),
        (Some(&fade), Some(&fade))
    );
    let long = Transition {
        duration: secs(10),
        ..fade.clone()
    };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetTransition {
                clip: f.a,
                edge: Edge::Head,
                transition: Some(long)
            }
        ),
        OpError::Project(_)
    ));
    let zero = Transition {
        duration: Ticks::ZERO,
        ..fade.clone()
    };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetTransition {
                clip: f.a,
                edge: Edge::Head,
                transition: Some(zero)
            }
        ),
        OpError::Project(_)
    ));
    ok(
        &mut f.project,
        Operation::SetTransition {
            clip: f.a,
            edge: Edge::Head,
            transition: None,
        },
    );
    assert!(clip(&f.project, f.a).transition_in.is_none());

    let anim = Animation {
        id: "zoom_in".into(),
        duration: secs(2),
    };
    for slot in [AnimationSlot::In, AnimationSlot::Out, AnimationSlot::Loop] {
        ok(
            &mut f.project,
            Operation::SetAnimation {
                clip: f.a,
                slot,
                animation: Some(anim.clone()),
            },
        );
    }
    let a = clip(&f.project, f.a);
    assert!(a.animation_in.is_some() && a.animation_out.is_some() && a.animation_loop.is_some());
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetAnimation {
                clip: f.a,
                slot: AnimationSlot::Loop,
                animation: Some(Animation {
                    id: "x".into(),
                    duration: secs(11)
                })
            }
        ),
        OpError::Project(_)
    ));
    for slot in [AnimationSlot::In, AnimationSlot::Out, AnimationSlot::Loop] {
        ok(
            &mut f.project,
            Operation::SetAnimation {
                clip: f.a,
                slot,
                animation: None,
            },
        );
    }
    assert!(clip(&f.project, f.a).animation_in.is_none());
}

#[test]
fn constant_speed_changes_the_timeline_length() {
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: f.a,
            rate: r(2, 1),
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(0, 5), (5, 10)]);
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: f.a,
            rate: r(1, 2),
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(0, 20), (20, 10)]);
    // The source range stays the same 10 s.
    assert_eq!(
        clip(&f.project, f.a).time_map().unwrap().source_span(),
        secs(10)
    );
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: f.a,
            rate: r(1, 1),
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(0, 10), (10, 10)]);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetSpeed {
                clip: f.a,
                rate: r(1000, 1)
            }
        ),
        OpError::Speed(_)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetSpeed {
                clip: f.a,
                rate: r(1, 1000)
            }
        ),
        OpError::Speed(_)
    ));
}

#[test]
fn speed_on_overlay_collides_instead_of_pushing() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 0, 4);
    add_media(&mut f.project, overlay, f.video, 5, 4);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetSpeed {
                clip: x,
                rate: r(1, 2)
            }
        ),
        OpError::Project(ProjectError::Overlap { .. })
    ));
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: x,
            rate: r(2, 1),
        },
    );
    assert_eq!(starts(&f.project, overlay)[0], (0, 2));
}

#[test]
fn speed_is_refused_on_clips_that_have_no_source() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let text = ok(
        &mut f.project,
        Operation::AddText {
            track: overlay,
            content: TextContent::new("hi"),
            start: Ticks::ZERO,
            duration: secs(2),
        },
    )
    .created[0];
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetSpeed {
                clip: text,
                rate: r(2, 1)
            }
        ),
        OpError::Project(ProjectError::InvalidField { field: "speed", .. })
    ));
}

#[test]
fn speed_curve_integrates_to_the_expected_source_length() {
    let mut f = fixture();
    // The clip plays 10 s of source. A 1x -> 3x linear ramp spread over the whole clip consumes
    // on average 2x, so the clip shortens to 5 s of timeline.
    let curve = SpeedCurve {
        points: vec![
            SpeedPoint::new(Ticks::ZERO, r(1, 1)),
            SpeedPoint::new(secs(5), r(3, 1)),
        ],
    };
    ok(
        &mut f.project,
        Operation::SetSpeedCurve {
            clip: f.a,
            curve: Some(curve),
        },
    );
    let a = clip(&f.project, f.a);
    let map = a.time_map().unwrap();
    assert_eq!(a.duration, secs(5));
    assert_eq!(map.source_span(), secs(10));
    assert_eq!(map.source_time(secs(5)).unwrap(), secs(10));
    // Clearing the curve returns to constant 1x over the same source span.
    ok(
        &mut f.project,
        Operation::SetSpeedCurve {
            clip: f.a,
            curve: None,
        },
    );
    assert_eq!(clip(&f.project, f.a).duration, secs(10));
    let bad = SpeedCurve { points: vec![] };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetSpeedCurve {
                clip: f.a,
                curve: Some(bad)
            }
        ),
        OpError::Speed(_) | OpError::Project(_)
    ));
    let wild = SpeedCurve {
        points: vec![SpeedPoint::new(Ticks::ZERO, r(1000, 1))],
    };
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetSpeedCurve {
                clip: f.a,
                curve: Some(wild)
            }
        ),
        OpError::Speed(_) | OpError::Project(_)
    ));
}

#[test]
fn reverse_and_freeze() {
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::Reverse {
            clip: f.a,
            reverse: true,
        },
    );
    assert!(clip(&f.project, f.a).speed.reverse);
    ok(
        &mut f.project,
        Operation::Reverse {
            clip: f.a,
            reverse: false,
        },
    );
    assert!(!clip(&f.project, f.a).speed.reverse);

    let applied = ok(
        &mut f.project,
        Operation::Freeze {
            clip: f.a,
            at: secs(4),
            duration: secs(3),
        },
    );
    assert_eq!(applied.created.len(), 2, "freeze clip and the right half");
    assert_eq!(
        starts(&f.project, f.main),
        vec![(0, 4), (4, 3), (7, 6), (13, 10)]
    );
    let freeze = clip(&f.project, applied.created[0]);
    assert_eq!(
        freeze.kind,
        ClipKind::Freeze {
            asset: f.video,
            source_time: secs(4)
        }
    );
    // Freeze at the very start does not split.
    let b_freeze = ok(
        &mut f.project,
        Operation::Freeze {
            clip: f.b,
            at: secs(13),
            duration: secs(1),
        },
    );
    assert_eq!(b_freeze.created.len(), 1);
    assert_eq!(
        starts(&f.project, f.main),
        vec![(0, 4), (4, 3), (7, 6), (13, 1), (14, 10)]
    );

    for (at, dur) in [
        (secs(100), secs(1)),
        (secs(14), Ticks::ZERO),
        (Ticks(-1), secs(1)),
    ] {
        assert!(matches!(
            fails(
                &mut f.project,
                Operation::Freeze {
                    clip: f.b,
                    at,
                    duration: dur
                }
            ),
            OpError::Invalid(_)
        ));
    }
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let text = ok(
        &mut f.project,
        Operation::AddText {
            track: overlay,
            content: TextContent::new("x"),
            start: Ticks::ZERO,
            duration: secs(2),
        },
    )
    .created[0];
    assert_eq!(
        fails(
            &mut f.project,
            Operation::Freeze {
                clip: text,
                at: secs(1),
                duration: secs(1)
            }
        ),
        OpError::Invalid("freeze source")
    );
}

#[test]
fn freeze_of_a_reversed_clip_uses_the_mapped_source_frame() {
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::Reverse {
            clip: f.a,
            reverse: true,
        },
    );
    let applied = ok(
        &mut f.project,
        Operation::Freeze {
            clip: f.a,
            at: secs(2),
            duration: secs(1),
        },
    );
    let freeze = clip(&f.project, applied.created[0]);
    assert_eq!(
        freeze.kind,
        ClipKind::Freeze {
            asset: f.video,
            source_time: secs(8)
        }
    );
}

#[test]
fn effects_lifecycle() {
    let mut f = fixture();
    let p = |v: f64| -> BTreeMap<String, ParamValue> {
        [("radius".to_owned(), ParamValue::Float(v))].into()
    };
    let e1 = ok(
        &mut f.project,
        Operation::AddEffect {
            clip: f.a,
            id: "blur".into(),
            params: p(1.0),
            index: None,
        },
    )
    .created[0];
    let e2 = ok(
        &mut f.project,
        Operation::AddEffect {
            clip: f.a,
            id: "glow".into(),
            params: BTreeMap::new(),
            index: Some(0),
        },
    )
    .created[0];
    let ids = |f: &Fixture| {
        clip(&f.project, f.a)
            .effects
            .iter()
            .map(|e| e.uid)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&f), vec![e2, e1]);
    ok(
        &mut f.project,
        Operation::ReorderEffect {
            clip: f.a,
            uid: e2,
            index: 1,
        },
    );
    assert_eq!(ids(&f), vec![e1, e2]);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::ReorderEffect {
                clip: f.a,
                uid: e2,
                index: 2
            }
        ),
        OpError::Invalid("effect index")
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddEffect {
                clip: f.a,
                id: "x".into(),
                params: BTreeMap::new(),
                index: Some(9)
            }
        ),
        OpError::Invalid("effect index")
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddEffect {
                clip: f.a,
                id: "bad id".into(),
                params: BTreeMap::new(),
                index: None
            }
        ),
        OpError::Project(_)
    ));

    ok(
        &mut f.project,
        Operation::SetKeyframe {
            clip: f.a,
            path: PropertyPath::Effect {
                uid: e1,
                param: "radius".into(),
            },
            time: Ticks::ZERO,
            value: 2.0.into(),
            interpolation: Interpolation::Linear,
        },
    );
    ok(
        &mut f.project,
        Operation::UpdateEffect {
            clip: f.a,
            uid: e1,
            params: None,
            enabled: Some(false),
        },
    );
    assert!(!clip(&f.project, f.a).effects[0].enabled);
    ok(
        &mut f.project,
        Operation::UpdateEffect {
            clip: f.a,
            uid: e1,
            params: Some(p(5.0)),
            enabled: None,
        },
    );
    assert_eq!(
        clip(&f.project, f.a).effects[0].params["radius"],
        ParamValue::Float(5.0)
    );
    assert_eq!(
        clip(&f.project, f.a).keyframes.len(),
        1,
        "param still exists, keyframes kept"
    );
    ok(
        &mut f.project,
        Operation::UpdateEffect {
            clip: f.a,
            uid: e1,
            params: Some(BTreeMap::new()),
            enabled: None,
        },
    );
    assert!(
        clip(&f.project, f.a).keyframes.is_empty(),
        "keyframes of removed params are dropped"
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::UpdateEffect {
                clip: f.a,
                uid: Id(9999),
                params: None,
                enabled: None
            }
        ),
        OpError::MissingEffect {
            clip: f.a,
            uid: Id(9999)
        }
    );

    ok(
        &mut f.project,
        Operation::UpdateEffect {
            clip: f.a,
            uid: e1,
            params: Some(p(1.0)),
            enabled: None,
        },
    );
    ok(
        &mut f.project,
        Operation::SetKeyframe {
            clip: f.a,
            path: PropertyPath::Effect {
                uid: e1,
                param: "radius".into(),
            },
            time: Ticks::ZERO,
            value: 2.0.into(),
            interpolation: Interpolation::Hold,
        },
    );
    ok(
        &mut f.project,
        Operation::RemoveEffect { clip: f.a, uid: e1 },
    );
    assert!(clip(&f.project, f.a).keyframes.is_empty());
    assert_eq!(
        fails(
            &mut f.project,
            Operation::RemoveEffect { clip: f.a, uid: e1 }
        ),
        OpError::MissingEffect { clip: f.a, uid: e1 }
    );
}

#[test]
fn effects_are_checked_against_a_registry() {
    let mut f = fixture();
    let registry = StaticRegistry::new().with(EffectSpec {
        id: "blur".into(),
        params: [(
            "radius".to_owned(),
            ParamSpec::Float {
                min: 0.0,
                max: 10.0,
                default: 1.0,
            },
        )]
        .into(),
    });
    let add = |id: &str, v: f64| Operation::AddEffect {
        clip: f.a,
        id: id.into(),
        params: [("radius".to_owned(), ParamValue::Float(v))].into(),
        index: None,
    };
    assert!(apply_with(&mut f.project, add("blur", 5.0), &registry).is_ok());
    let before = f.project.to_json().unwrap();
    assert!(matches!(
        apply_with(&mut f.project, add("blur", 50.0), &registry),
        Err(OpError::Project(ProjectError::InvalidField {
            field: "param.range",
            ..
        }))
    ));
    assert!(matches!(
        apply_with(&mut f.project, add("nope", 1.0), &registry),
        Err(OpError::Project(ProjectError::InvalidField {
            field: "effect.unknown",
            ..
        }))
    ));
    assert_eq!(f.project.to_json().unwrap(), before);
}

#[test]
fn keyframes_set_replace_remove_and_sample() {
    let mut f = fixture();
    let set = |t: i64, v: f64, i| Operation::SetKeyframe {
        clip: f.a,
        path: PropertyPath::Opacity,
        time: secs(t),
        value: v.into(),
        interpolation: i,
    };
    ok(&mut f.project, set(0, 0.0, Interpolation::Linear));
    ok(&mut f.project, set(4, 1.0, Interpolation::Linear));
    ok(&mut f.project, set(2, 0.0, Interpolation::Hold));
    let a = clip(&f.project, f.a);
    assert_eq!(a.keyframes[&PropertyPath::Opacity].len(), 3);
    assert_eq!(a.value_at(&PropertyPath::Opacity, secs(1)), Some(0.0));
    assert_eq!(
        a.value_at(&PropertyPath::Opacity, secs(3)),
        Some(0.0),
        "hold keeps the earlier value"
    );
    // Replace a key at the same time.
    ok(&mut f.project, set(2, 0.5, Interpolation::Linear));
    assert_eq!(
        clip(&f.project, f.a).keyframes[&PropertyPath::Opacity].len(),
        3
    );
    assert!(
        (clip(&f.project, f.a)
            .value_at(&PropertyPath::Opacity, secs(3))
            .unwrap()
            - 0.75)
            .abs()
            < 1e-12
    );
    // Out of range value / negative time / bad bezier are refused and change nothing.
    assert!(matches!(
        fails(&mut f.project, set(5, 2.0, Interpolation::Linear)),
        OpError::Project(ProjectError::Keyframes { .. })
    ));
    assert!(matches!(
        fails(&mut f.project, set(-1, 0.5, Interpolation::Linear)),
        OpError::Project(ProjectError::Keyframes { .. })
    ));
    let bad = Interpolation::Cubic {
        x1: 2.0,
        y1: 0.0,
        x2: 0.5,
        y2: 1.0,
    };
    assert!(matches!(
        fails(&mut f.project, set(5, 0.5, bad)),
        OpError::Keyframe(_)
    ));
    let bad_first = Operation::SetKeyframe {
        clip: f.b,
        path: PropertyPath::Opacity,
        time: Ticks::ZERO,
        value: 0.5.into(),
        interpolation: bad,
    };
    assert!(matches!(
        fails(&mut f.project, bad_first),
        OpError::Keyframe(_)
    ));
    // A property the clip does not have.
    let ghost = Operation::SetKeyframe {
        clip: f.a,
        path: PropertyPath::Mask(MaskParam::Feather),
        time: Ticks::ZERO,
        value: 1.0.into(),
        interpolation: Interpolation::Linear,
    };
    assert!(matches!(
        fails(&mut f.project, ghost),
        OpError::Project(ProjectError::BadKeyframePath { .. })
    ));

    for t in [0, 2, 4] {
        ok(
            &mut f.project,
            Operation::RemoveKeyframe {
                clip: f.a,
                path: PropertyPath::Opacity,
                time: secs(t),
            },
        );
    }
    assert!(clip(&f.project, f.a).keyframes.is_empty());
    assert_eq!(
        fails(
            &mut f.project,
            Operation::RemoveKeyframe {
                clip: f.a,
                path: PropertyPath::Opacity,
                time: secs(0)
            }
        ),
        OpError::Invalid("keyframe")
    );
    ok(&mut f.project, set(1, 0.5, Interpolation::Linear));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::RemoveKeyframe {
                clip: f.a,
                path: PropertyPath::Opacity,
                time: secs(9)
            }
        ),
        OpError::Invalid("keyframe")
    );
}

#[test]
fn keyframes_on_every_animatable_path() {
    let mut f = fixture();
    let paths = [
        PropertyPath::Opacity,
        PropertyPath::PositionX,
        PropertyPath::PositionY,
        PropertyPath::ScaleX,
        PropertyPath::ScaleY,
        PropertyPath::Rotation,
        PropertyPath::Volume,
        PropertyPath::Pan,
        PropertyPath::Adjustment(reframe_core::visual::AdjustmentParam::Contrast),
    ];
    for path in paths {
        let (min, max) = path.range();
        let mid = (min + max) / 2.0;
        ok(
            &mut f.project,
            Operation::SetKeyframe {
                clip: f.a,
                path: path.clone(),
                time: Ticks::ZERO,
                value: mid.into(),
                interpolation: Interpolation::Linear,
            },
        );
        ok(
            &mut f.project,
            Operation::SetKeyframe {
                clip: f.a,
                path: path.clone(),
                time: secs(1),
                value: max.into(),
                interpolation: Interpolation::EaseOut,
            },
        );
        assert_eq!(clip(&f.project, f.a).value_at(&path, secs(1)), Some(max));
        assert!(matches!(
            fails(
                &mut f.project,
                Operation::SetKeyframe {
                    clip: f.a,
                    path: path.clone(),
                    time: secs(2),
                    value: (max * 2.0 + 1.0).into(),
                    interpolation: Interpolation::Linear
                }
            ),
            OpError::Project(_)
        ));
    }
}

#[test]
fn text_and_sticker() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let text = ok(
        &mut f.project,
        Operation::AddText {
            track: overlay,
            content: TextContent::new("Hello"),
            start: secs(1),
            duration: secs(3),
        },
    )
    .created[0];
    let mut content = TextContent::new("World");
    content.bold = true;
    content.size = 72.0;
    ok(
        &mut f.project,
        Operation::UpdateText {
            clip: text,
            content: content.clone(),
        },
    );
    assert_eq!(
        clip(&f.project, text).kind,
        ClipKind::Text(Box::new(content))
    );
    let mut bad = TextContent::new("x");
    bad.size = -1.0;
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::UpdateText {
                clip: text,
                content: bad
            }
        ),
        OpError::Project(_)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::UpdateText {
                clip: text,
                content: TextContent::new(&"a".repeat(10_001))
            }
        ),
        OpError::Project(_)
    ));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::UpdateText {
                clip: f.a,
                content: TextContent::new("x")
            }
        ),
        OpError::Invalid("clip kind")
    );
    // Text cannot go on the main track.
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddText {
                track: f.main,
                content: TextContent::new("x"),
                start: Ticks::ZERO,
                duration: secs(1)
            }
        ),
        OpError::Project(ProjectError::WrongTrackKind(_))
    ));

    let sticker = ok(
        &mut f.project,
        Operation::AddSticker {
            track: overlay,
            asset: f.image,
            start: secs(5),
            duration: secs(2),
        },
    )
    .created[0];
    assert_eq!(
        clip(&f.project, sticker).kind,
        ClipKind::Sticker { asset: f.image }
    );
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddSticker {
                track: overlay,
                asset: f.audio,
                start: secs(8),
                duration: secs(2)
            }
        ),
        OpError::Project(_)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddSticker {
                track: overlay,
                asset: f.image,
                start: secs(6),
                duration: secs(2)
            }
        ),
        OpError::Overlap { .. }
    ));
}

#[test]
fn effect_layer_clips_sit_on_overlay_tracks() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let layer = ok(
        &mut f.project,
        Operation::AddClip {
            track: overlay,
            kind: ClipKind::Effect,
            start: Ticks::ZERO,
            duration: secs(5),
            trim_in: Ticks::ZERO,
        },
    )
    .created[0];
    ok(
        &mut f.project,
        Operation::SetAdjustment {
            clip: layer,
            adjustments: Adjustments {
                saturation: 30.0,
                ..Adjustments::default()
            },
        },
    );
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddClip {
                track: f.main,
                kind: ClipKind::Effect,
                start: Ticks::ZERO,
                duration: secs(5),
                trim_in: Ticks::ZERO
            }
        ),
        OpError::Project(ProjectError::WrongTrackKind(_))
    ));
}

#[test]
fn markers() {
    let mut f = fixture();
    let m = |t: i64| Operation::AddMarker {
        time: secs(t),
        label: format!("m{t}"),
        color: Rgba::GREEN,
        follow: false,
    };
    let m5 = ok(&mut f.project, m(5)).created[0];
    let m2 = ok(&mut f.project, m(2)).created[0];
    assert_eq!(
        f.project.markers.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![m2, m5]
    );
    ok(
        &mut f.project,
        Operation::MoveMarker {
            marker: m2,
            time: secs(9),
        },
    );
    assert_eq!(
        f.project.markers.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![m5, m2]
    );
    assert_eq!(f.project.marker_times(), vec![secs(5), secs(9)]);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::MoveMarker {
                marker: m2,
                time: Ticks(-1)
            }
        ),
        OpError::Project(_)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddMarker {
                time: secs(1),
                label: "x".repeat(201),
                color: Rgba::GREEN,
                follow: false
            }
        ),
        OpError::Project(_)
    ));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::MoveMarker {
                marker: Id(9999),
                time: secs(1)
            }
        ),
        OpError::MissingMarker(Id(9999))
    );
    ok(&mut f.project, Operation::RemoveMarker { marker: m5 });
    assert_eq!(
        fails(&mut f.project, Operation::RemoveMarker { marker: m5 }),
        OpError::MissingMarker(m5)
    );
}

#[test]
fn canvas_background_and_name() {
    use reframe_core::{AspectPreset, Background, Canvas, FrameRate};
    let mut f = fixture();
    let canvas = Canvas::from_aspect(AspectPreset::Landscape16x9, 1920, FrameRate::FPS_60).unwrap();
    let applied = ok(
        &mut f.project,
        Operation::SetCanvas {
            canvas: canvas.clone(),
        },
    );
    assert_eq!(f.project.canvas, canvas);
    assert_eq!(
        applied.changes.kinds,
        vec![reframe_core::ChangeKind::Canvas]
    );
    assert_eq!(applied.changes.time_range, Some((Ticks::ZERO, secs(20))));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetCanvas {
                canvas: Canvas::new(15, 100, FrameRate::FPS_30)
            }
        ),
        OpError::Project(ProjectError::BadCanvas { .. })
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetCanvas {
                canvas: Canvas::new(8194, 100, FrameRate::FPS_30)
            }
        ),
        OpError::Project(_)
    ));
    ok(
        &mut f.project,
        Operation::SetBackground {
            background: Background::BlurMain { radius: 20.0 },
        },
    );
    ok(
        &mut f.project,
        Operation::SetBackground {
            background: Background::Solid(Rgba::WHITE),
        },
    );
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetBackground {
                background: Background::BlurMain { radius: 500.0 }
            }
        ),
        OpError::Project(_)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::SetBackground {
                background: Background::Image { asset: f.video }
            }
        ),
        OpError::Project(_)
    ));
    ok(
        &mut f.project,
        Operation::SetBackground {
            background: Background::Image { asset: f.image },
        },
    );
    ok(
        &mut f.project,
        Operation::RenameProject {
            name: "Renamed".into(),
        },
    );
    assert_eq!(f.project.name, "Renamed");
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::RenameProject {
                name: String::new()
            }
        ),
        OpError::Project(ProjectError::BadName)
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::RenameProject {
                name: "x".repeat(201)
            }
        ),
        OpError::Project(ProjectError::BadName)
    ));
}

#[test]
fn audio_props_and_extraction() {
    let mut f = fixture();
    let audio = AudioProps {
        gain_db: -6.0,
        pan: 0.5,
        fade_in: secs(1),
        noise_reduction: true,
        voice_effect: Some("robot".into()),
        ..AudioProps::default()
    };
    ok(
        &mut f.project,
        Operation::SetAudioProps {
            clip: f.a,
            audio: audio.clone(),
        },
    );
    assert_eq!(clip(&f.project, f.a).audio, audio);
    for bad in [
        AudioProps {
            gain_db: 99.0,
            ..AudioProps::default()
        },
        AudioProps {
            pan: 2.0,
            ..AudioProps::default()
        },
        AudioProps {
            fade_in: secs(11),
            ..AudioProps::default()
        },
    ] {
        assert!(matches!(
            fails(
                &mut f.project,
                Operation::SetAudioProps {
                    clip: f.a,
                    audio: bad
                }
            ),
            OpError::Project(_)
        ));
    }
    ok(
        &mut f.project,
        Operation::SetAudioProps {
            clip: f.a,
            audio: AudioProps::default(),
        },
    );

    let applied = ok(
        &mut f.project,
        Operation::ExtractAudio {
            clip: f.a,
            track: None,
        },
    );
    // A new audio track, the audio clip and the link that keeps both in sync.
    assert_eq!(applied.created.len(), 3);
    let extracted = clip(&f.project, applied.created[1]);
    assert_eq!(extracted.audio.extracted_from, Some(f.a));
    assert_eq!(
        (extracted.start, extracted.duration),
        (Ticks::ZERO, secs(10))
    );
    assert!(clip(&f.project, f.a).audio.mute, "the original is muted");
    // A second extraction from a clip elsewhere reuses the free audio track.
    let again = ok(
        &mut f.project,
        Operation::ExtractAudio {
            clip: f.b,
            track: None,
        },
    );
    assert_eq!(again.created.len(), 2);
    assert_eq!(f.project.timeline.audio.len(), 1);
    // Explicit track: must exist; overlap is refused.
    let track = f.project.timeline.audio[0].id;
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::ExtractAudio {
                clip: f.a,
                track: Some(track)
            }
        ),
        OpError::Overlap { .. }
    ));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::ExtractAudio {
                clip: f.a,
                track: Some(Id(9999))
            }
        ),
        OpError::MissingTrack(Id(9999))
    );
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let img = ok(
        &mut f.project,
        Operation::AddClip {
            track: overlay,
            kind: ClipKind::Media { asset: f.image },
            start: Ticks::ZERO,
            duration: secs(1),
            trim_in: Ticks::ZERO,
        },
    )
    .created[0];
    assert_eq!(
        fails(
            &mut f.project,
            Operation::ExtractAudio {
                clip: img,
                track: None
            }
        ),
        OpError::Invalid("clip kind")
    );
    let text = ok(
        &mut f.project,
        Operation::AddText {
            track: overlay,
            content: TextContent::new("x"),
            start: secs(3),
            duration: secs(1),
        },
    )
    .created[0];
    assert_eq!(
        fails(
            &mut f.project,
            Operation::ExtractAudio {
                clip: text,
                track: None
            }
        ),
        OpError::Invalid("clip kind")
    );
}

#[test]
fn audio_asset_clips_on_audio_tracks() {
    let mut f = fixture();
    let audio_track = add_track(&mut f.project, TrackKind::Audio);
    let song = add_media(&mut f.project, audio_track, f.audio, 0, 30);
    ok(
        &mut f.project,
        Operation::SetAudioProps {
            clip: song,
            audio: AudioProps {
                gain_db: -3.0,
                ..AudioProps::default()
            },
        },
    );
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: song,
            rate: r(3, 2),
        },
    );
    assert_eq!(clip(&f.project, song).duration, secs(20));
    ok(
        &mut f.project,
        Operation::SplitClip {
            clip: song,
            at: secs(5),
        },
    );
    assert_eq!(starts(&f.project, audio_track), vec![(0, 5), (5, 15)]);
}

#[test]
fn colour_is_one_undoable_step_that_changes_no_clip() {
    let mut f = fixture();
    let before = f.project.clone();
    let color = ColorSettings {
        range: ColorRange::Hdr,
        blending: ColorBlending::Light,
        ..ColorSettings::default()
    };
    let applied = ok(&mut f.project, Operation::SetColor { color });
    assert_eq!(f.project.canvas.color, color);
    assert_eq!(f.project.timeline, before.timeline);
    // Every frame looks different, so everything that was drawn is out of date.
    assert_eq!(
        applied.changes.kinds,
        vec![reframe_core::ChangeKind::Canvas]
    );
    assert_eq!(applied.changes.time_range, Some((Ticks::ZERO, secs(20))));
    let json = f.project.to_json().unwrap();
    assert_eq!(reframe_core::Project::from_json(&json).unwrap(), f.project);
    ok(&mut f.project, applied.inverse);
    assert_eq!(f.project.to_json().unwrap(), before.to_json().unwrap());
}
