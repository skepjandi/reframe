#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::collections::BTreeMap;

use common::*;
use reframe_core::effects::ParamValue;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{AnimationPreset, AnimationSlot};
use reframe_core::op::{ChangeKind, ChangeSet, Edge};
use reframe_core::project::{Asset, AssetKind, Id, Project, Track, TrackKind};
use reframe_core::property::{MaskParam, PropertyPath};
use reframe_core::template::{Slot, SlotFill, SlotKind, Template};
use reframe_core::text::TextContent;
use reframe_core::visual::{Mask, MaskShape, Transition};
use reframe_core::{Background, Canvas, Clip, ClipKind, FrameRate, Operation, Rgba, Ticks, apply};

#[test]
fn clip_asset_and_property_accessors_cover_every_kind() {
    let a = Id(2);
    let mk = |kind| Clip::new(Id(9), kind, Ticks::ZERO, Ticks(1), Ticks::ZERO);
    assert_eq!(mk(ClipKind::Media { asset: a }).asset(), Some(a));
    assert_eq!(mk(ClipKind::Sticker { asset: a }).asset(), Some(a));
    assert_eq!(
        mk(ClipKind::Freeze {
            asset: a,
            source_time: Ticks::ZERO
        })
        .asset(),
        Some(a)
    );
    assert_eq!(mk(ClipKind::Effect).asset(), None);
    assert_eq!(
        mk(ClipKind::Text(Box::new(TextContent::new("x")))).asset(),
        None
    );

    let mut c = mk(ClipKind::Effect);
    c.mask = Some(Mask::new(MaskShape::Circle));
    for (path, expected) in [
        (PropertyPath::Opacity, 1.0),
        (PropertyPath::ScaleX, 1.0),
        (PropertyPath::ScaleY, 1.0),
        (PropertyPath::PositionX, 0.0),
        (PropertyPath::PositionY, 0.0),
        (PropertyPath::Rotation, 0.0),
        (PropertyPath::Volume, 0.0),
        (PropertyPath::Pan, 0.0),
    ] {
        assert_eq!(c.base_value(&path), Some(expected), "{path}");
        assert!(c.has_property(&path));
    }
    for param in [
        MaskParam::CenterX,
        MaskParam::CenterY,
        MaskParam::Width,
        MaskParam::Height,
        MaskParam::Rotation,
        MaskParam::Feather,
        MaskParam::Expansion,
    ] {
        assert!(c.base_value(&PropertyPath::Mask(param)).is_some());
    }
    c.mask = None;
    assert_eq!(c.base_value(&PropertyPath::Mask(MaskParam::Feather)), None);
    assert!(!c.has_property(&PropertyPath::Mask(MaskParam::Feather)));
    assert!(!c.has_property(&PropertyPath::Effect {
        uid: Id(3),
        param: "x".into()
    }));
    assert_eq!(c.value_at(&PropertyPath::Opacity, Ticks(5)), Some(1.0));
    assert!(c.effect(Id(3)).is_none());
    assert!(c.end().is_ok());
    assert!(c.time_map().is_ok());
}

#[test]
fn changesets_merge() {
    let mut a = ChangeSet {
        tracks: vec![Id(1)],
        clips: vec![Id(5)],
        time_range: None,
        kinds: vec![ChangeKind::Clips],
    };
    let b = ChangeSet {
        tracks: vec![Id(1), Id(2)],
        clips: vec![Id(5), Id(6)],
        time_range: Some((Ticks(3), Ticks(9))),
        kinds: vec![ChangeKind::Markers, ChangeKind::Clips],
    };
    a.merge(&b);
    assert_eq!(a.tracks, vec![Id(1), Id(2)]);
    assert_eq!(a.clips, vec![Id(5), Id(6)]);
    assert_eq!(a.time_range, Some((Ticks(3), Ticks(9))));
    assert_eq!(a.kinds, vec![ChangeKind::Clips, ChangeKind::Markers]);
    a.merge(&ChangeSet {
        time_range: Some((Ticks(1), Ticks(4))),
        ..ChangeSet::default()
    });
    assert_eq!(a.time_range, Some((Ticks(1), Ticks(9))));
    a.merge(&ChangeSet::default());
    assert_eq!(a.time_range, Some((Ticks(1), Ticks(9))));
    assert!(ChangeSet::default().is_empty());
    assert!(!a.is_empty());
}

#[test]
fn json_defaults_for_optional_operation_fields() {
    let marker: Operation =
        serde_json::from_str(r#"{"op":"add_marker","time":0,"label":"x"}"#).unwrap();
    assert_eq!(
        marker,
        Operation::AddMarker {
            time: Ticks::ZERO,
            label: "x".into(),
            color: Rgba::GREEN,
            follow: false
        }
    );
    let key: Operation = serde_json::from_str(
        r#"{"op":"set_keyframe","clip":1,"path":"opacity","time":0,"value":0.5}"#,
    )
    .unwrap();
    assert!(matches!(
        key,
        Operation::SetKeyframe {
            interpolation: Interpolation::Linear,
            ..
        }
    ));
    let clip: Operation = serde_json::from_str(
        r#"{"op":"add_clip","track":1,"kind":{"type":"effect"},"start":0,"duration":5}"#,
    )
    .unwrap();
    assert!(matches!(
        clip,
        Operation::AddClip {
            trim_in: Ticks(0),
            ..
        }
    ));
}

#[test]
fn every_operation_is_undone_by_its_inverse() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let text = ok(
        &mut f.project,
        Operation::AddText {
            track: overlay,
            content: TextContent::new("t"),
            start: Ticks::ZERO,
            duration: secs(4),
        },
    )
    .created[0];
    let canvas = Canvas::new(1280, 720, FrameRate::FPS_25);
    let ops = vec![
        Operation::SetCanvas { canvas },
        Operation::SetBackground {
            background: Background::BlurMain { radius: 10.0 },
        },
        Operation::RenameProject {
            name: "Other".into(),
        },
        Operation::AddMarker {
            time: secs(1),
            label: "m".into(),
            color: Rgba::WHITE,
            follow: false,
        },
        Operation::SetMagnet { on: false },
        Operation::ImportAsset {
            kind: AssetKind::Image,
            path: "media/new.png".into(),
            made: None,
        },
        Operation::SetAudioProps {
            clip: f.a,
            audio: reframe_core::audio::AudioProps {
                gain_db: -2.0,
                ..Default::default()
            },
        },
        Operation::SetBlend {
            clip: f.a,
            blend: reframe_core::visual::BlendMode::Screen,
        },
        Operation::SetFilter {
            clip: f.a,
            filter: Some(reframe_core::visual::Filter {
                id: "f".into(),
                intensity: 0.5,
            }),
        },
        Operation::SetMask {
            clip: f.a,
            mask: Some(Mask::new(MaskShape::Heart)),
        },
        Operation::SetLut {
            clip: f.a,
            lut: Some(f.lut),
        },
        Operation::AddCue {
            cue: reframe_core::caption::Cue::new(secs(0), secs(1), "c"),
        },
        Operation::UpdateText {
            clip: text,
            content: TextContent::new("new text"),
        },
        Operation::ExtractAudio {
            clip: f.a,
            track: None,
        },
        Operation::Freeze {
            clip: f.b,
            at: secs(12),
            duration: secs(1),
        },
        Operation::DuplicateClip {
            clip: f.a,
            track: None,
            start: None,
        },
        Operation::RemoveTrack { track: overlay },
        Operation::CreateCompound {
            clips: vec![f.a, f.b],
        },
    ];
    for op in ops {
        let before = f.project.to_json().unwrap();
        let applied = ok(&mut f.project, op.clone());
        assert_ne!(
            f.project.to_json().unwrap(),
            before,
            "{op:?} changed nothing"
        );
        ok(&mut f.project, applied.inverse);
        assert_eq!(
            f.project.to_json().unwrap(),
            before,
            "{op:?} is not undone exactly"
        );
    }
}

#[test]
fn trimming_clamps_every_kind_of_timed_decoration() {
    let mut f = fixture();
    let fade = |d| Transition {
        kind: "fade".into(),
        duration: secs(d),
        ease: Interpolation::Linear,
    };
    ok(
        &mut f.project,
        Operation::SetTransition {
            clip: f.a,
            edge: Edge::Head,
            transition: Some(fade(6)),
        },
    );
    ok(
        &mut f.project,
        Operation::SetTransition {
            clip: f.a,
            edge: Edge::Tail,
            transition: Some(fade(4)),
        },
    );
    let anim = |d| AnimationPreset {
        id: "pop".into(),
        duration: secs(d),
    };
    for (slot, d) in [
        (AnimationSlot::In, 5),
        (AnimationSlot::Out, 5),
        (AnimationSlot::Loop, 9),
    ] {
        ok(
            &mut f.project,
            Operation::SetAnimation {
                clip: f.a,
                slot,
                animation: Some(anim(d)),
            },
        );
    }
    let mut audio = clip(&f.project, f.a).audio;
    audio.fade_in = secs(7);
    audio.fade_out = secs(3);
    ok(
        &mut f.project,
        Operation::SetAudioProps { clip: f.a, audio },
    );
    // Shrink to 6 s: out-edges give way first, in-edges are capped to the length.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Tail,
            delta: secs(-4),
            ripple: false,
        },
    );
    let a = clip(&f.project, f.a);
    assert_eq!(a.transition_in.as_ref().unwrap().duration, secs(6));
    assert!(a.transition_out.is_none(), "squeezed to zero and dropped");
    // Animations get shorter when a frame is computed, not in the project.
    for (slot, d) in [
        (AnimationSlot::In, 5),
        (AnimationSlot::Out, 5),
        (AnimationSlot::Loop, 9),
    ] {
        assert_eq!(a.animation(slot).unwrap().duration, secs(d));
    }
    assert_eq!((a.audio.fade_in, a.audio.fade_out), (secs(6), Ticks::ZERO));
    f.project.validate().unwrap();
    // A far smaller clip: even the in-edges are capped.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Tail,
            delta: Ticks(-5 * SEC - SEC / 2),
            ripple: false,
        },
    );
    let a = clip(&f.project, f.a);
    assert_eq!(a.duration, Ticks(SEC / 2));
    assert_eq!(a.transition_in.as_ref().unwrap().duration, a.duration);
    assert_eq!(a.audio.fade_in, a.duration);
    f.project.validate().unwrap();
}

#[test]
fn head_trim_extension_rebases_keyframes() {
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(4),
            ripple: false,
        },
    );
    for (t, v) in [(0, 0.2), (3, 0.8)] {
        ok(
            &mut f.project,
            Operation::SetKeyframe {
                clip: f.b,
                path: PropertyPath::Opacity,
                time: secs(t),
                value: v.into(),
                interpolation: Interpolation::Linear,
            },
        );
    }
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(-2),
            ripple: false,
        },
    );
    let b = clip(&f.project, f.b);
    assert_eq!(b.trim_in, secs(2));
    let keys: Vec<_> = b.keyframes[&PropertyPath::Opacity]
        .keys()
        .iter()
        .map(|k| k.time)
        .collect();
    assert_eq!(keys, vec![secs(2), secs(5)]);
}

#[test]
fn head_trim_with_a_speed_curve_moves_the_curve_offset() {
    use reframe_core::speed::{SpeedCurve, SpeedPoint};
    let mut f = fixture();
    let curve = SpeedCurve {
        points: vec![
            SpeedPoint::new(Ticks::ZERO, r(1, 1)),
            SpeedPoint::new(secs(10), r(2, 1)),
        ],
    };
    ok(
        &mut f.project,
        Operation::SetSpeedCurve {
            clip: f.b,
            curve: Some(curve),
        },
    );
    let before = clip(&f.project, f.b);
    let map = before.time_map().unwrap();
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(2),
            ripple: false,
        },
    );
    let after = clip(&f.project, f.b);
    assert_eq!(after.speed.curve_offset, secs(2));
    let amap = after.time_map().unwrap();
    for t in [0, SEC, 3 * SEC] {
        assert_eq!(
            amap.source_time(Ticks(t)).unwrap(),
            map.source_time(Ticks(t + 2 * SEC)).unwrap()
        );
    }
    // And back out again, extending the head into negative curve time is refused or exact.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(-2),
            ripple: false,
        },
    );
    assert_eq!(clip(&f.project, f.b).speed.curve_offset, Ticks::ZERO);
}

#[test]
fn templates_reach_slots_inside_compounds_and_remap_stickers() {
    let mut p = Project::untitled();
    let img = p.alloc_id();
    let vid = p.alloc_id();
    p.assets
        .push(Asset::new(img, AssetKind::Image, "media/i.png".into()));
    p.assets
        .push(Asset::new(vid, AssetKind::Video, "media/v.mp4".into()));
    let inner_main = p.alloc_id();
    let inner_clip = p.alloc_id();
    let mut inner = reframe_core::project::Timeline::new(inner_main);
    inner.main.clips.push(Clip::media(
        inner_clip,
        vid,
        Ticks::ZERO,
        secs(2),
        Ticks::ZERO,
    ));
    let compound = p.alloc_id();
    p.timeline.main.clips.push(Clip::new(
        compound,
        ClipKind::Compound {
            timeline: Box::new(inner),
        },
        Ticks::ZERO,
        secs(2),
        Ticks::ZERO,
    ));
    let sticker = p.alloc_id();
    let freeze = p.alloc_id();
    let track = p.alloc_id();
    p.timeline.overlay.push(Track {
        id: track,
        clips: vec![
            Clip::new(
                sticker,
                ClipKind::Sticker { asset: img },
                Ticks::ZERO,
                secs(1),
                Ticks::ZERO,
            ),
            Clip::new(
                freeze,
                ClipKind::Freeze {
                    asset: vid,
                    source_time: Ticks::ZERO,
                },
                secs(1),
                secs(1),
                Ticks::ZERO,
            ),
        ],
        ..Track::new(track)
    });
    p.validate().unwrap();
    let template = Template {
        name: "Nested".into(),
        project: p,
        slots: vec![
            Slot {
                name: "inner".into(),
                clip: inner_clip,
                kind: SlotKind::Media,
            },
            Slot {
                name: "sticker".into(),
                clip: sticker,
                kind: SlotKind::Media,
            },
            Slot {
                name: "freeze".into(),
                clip: freeze,
                kind: SlotKind::Media,
            },
        ],
    };
    template.validate().unwrap();
    let mut target = fixture().project;
    let fixture_ids = fixture();
    let fills: BTreeMap<_, _> = [
        (
            "inner".to_owned(),
            SlotFill::Asset {
                asset: fixture_ids.video2,
            },
        ),
        (
            "sticker".to_owned(),
            SlotFill::Asset {
                asset: fixture_ids.image,
            },
        ),
    ]
    .into();
    apply(
        &mut target,
        Operation::ApplyTemplate {
            template: Box::new(template),
            fills,
        },
    )
    .unwrap();
    let ClipKind::Compound { timeline } = &target.timeline.main.clips[0].kind else {
        panic!()
    };
    assert_eq!(timeline.main.clips[0].asset(), Some(fixture_ids.video2));
    assert_eq!(
        target.timeline.overlay[0].clips[0].asset(),
        Some(fixture_ids.image)
    );
    let freeze_asset = target.timeline.overlay[0].clips[1].asset().unwrap();
    assert_eq!(
        target.asset(freeze_asset).unwrap().path,
        "media/v.mp4",
        "unfilled slots keep the template's own asset"
    );
    target.validate().unwrap();
}

#[test]
fn time_and_frame_rate_edges() {
    assert_eq!(secs(2).as_secs_f64(), 2.0);
    assert_eq!(FrameRate::FPS_30.as_f64(), 30.0);
    assert_eq!(FrameRate::FPS_30.ticks_per_frame(), Ticks(23_520_000));
    let rate: FrameRate = serde_json::from_str(r#"{"num":30000,"den":1001}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&rate).unwrap(),
        r#"{"num":30000,"den":1001}"#
    );
    for bad in [
        r#"{"num":0,"den":1}"#,
        r#"{"num":11,"den":1}"#,
        r#"{"num":1,"den":0}"#,
        r#"{"num":-1,"den":1}"#,
        "[]",
        "5",
    ] {
        assert!(serde_json::from_str::<FrameRate>(bad).is_err(), "{bad}");
    }
    let key = Operation::SetKeyframe {
        clip: Id(1),
        path: PropertyPath::Opacity,
        time: Ticks::ZERO,
        value: 0.0.into(),
        interpolation: Interpolation::Linear,
    };
    assert_eq!(key.name(), "set_keyframe");
    let _ = ParamValue::Bool(true);
}
