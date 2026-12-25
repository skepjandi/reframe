#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use proptest::prelude::*;
use reframe_core::caption::Cue;
use reframe_core::effects::ParamValue;
use reframe_core::graphic::{Graphic, Node, NodeKind, NodeProperty};
use reframe_core::history::{History, TurnSteps};
use reframe_core::keyframe::Interpolation;
use reframe_core::merge::merge;
use reframe_core::motion::{AnimationPreset, AnimationSlot};
use reframe_core::op::Edge;
use reframe_core::origin::Origin;
use reframe_core::project::{Id, Project, TrackKind};
use reframe_core::property::PropertyPath;
use reframe_core::text::TextContent;
use reframe_core::visual::{BlendMode, Transition};
use reframe_core::{ClipKind, Operation, Rgba, Ticks, apply};

#[derive(Debug, Clone)]
struct Step {
    kind: u8,
    a: usize,
    b: usize,
    x: i64,
    y: i64,
    f: f64,
}

fn step() -> impl Strategy<Value = Step> {
    (
        0u8..62,
        any::<usize>(),
        any::<usize>(),
        -3i64..40,
        0i64..12,
        0.0f64..1.0,
    )
        .prop_map(|(kind, a, b, x, y, f)| Step {
            kind,
            a,
            b,
            x,
            y,
            f,
        })
}

fn clip_ids(p: &Project) -> Vec<Id> {
    p.timeline
        .tracks()
        .flat_map(|(t, _)| t.clips.iter().map(|c| c.id))
        .collect()
}

fn track_ids(p: &Project) -> Vec<(Id, TrackKind)> {
    p.timeline.tracks().map(|(t, k)| (t.id, k)).collect()
}

fn pick<T: Clone>(items: &[T], i: usize) -> Option<T> {
    if items.is_empty() {
        None
    } else {
        Some(items[i % items.len()].clone())
    }
}

fn materialize(p: &Project, s: &Step) -> Option<Operation> {
    let clips = clip_ids(p);
    let tracks = track_ids(p);
    let clip = pick(&clips, s.a)?;
    let assets: Vec<_> = p.assets.iter().map(|a| (a.id, a.kind)).collect();
    let video = assets
        .iter()
        .find(|(_, k)| *k == reframe_core::project::AssetKind::Video)
        .map(|(i, _)| *i);
    let other_track = pick(&tracks, s.b)?.0;
    let (start, dur) = (secs(s.x.max(0)), secs(s.y.max(1)));
    Some(match s.kind {
        0 => Operation::AddTrack {
            kind: if s.a.is_multiple_of(2) {
                TrackKind::Overlay
            } else {
                TrackKind::Audio
            },
            index: None,
        },
        1 => Operation::AddClip {
            track: other_track,
            kind: ClipKind::Media { asset: video? },
            start,
            duration: dur,
            trim_in: Ticks::ZERO,
        },
        2 => Operation::MoveClip {
            clip,
            track: other_track,
            start,
        },
        3 => Operation::TrimClip {
            clip,
            edge: Edge::Tail,
            delta: Ticks((s.x - 8) * SEC / 3),
            ripple: s.b.is_multiple_of(2),
        },
        4 => Operation::TrimClip {
            clip,
            edge: Edge::Head,
            delta: Ticks((s.x - 8) * SEC / 3),
            ripple: s.b.is_multiple_of(2),
        },
        5 | 6 => Operation::SplitClip {
            clip,
            at: Ticks(s.x * SEC + s.y * SEC / 7),
        },
        7 => Operation::DeleteClip {
            clip,
            ripple: s.b.is_multiple_of(2),
        },
        8 => Operation::DuplicateClip {
            clip,
            track: None,
            start: None,
        },
        9 => Operation::SetOpacity { clip, opacity: s.f },
        10 => Operation::SetBlend {
            clip,
            blend: BlendMode::ALL[s.b % BlendMode::ALL.len()],
        },
        11 => Operation::SetSpeed {
            clip,
            rate: r(1 + (s.x.rem_euclid(7)), 1 + s.y.rem_euclid(5)),
        },
        12 => Operation::Reverse {
            clip,
            reverse: s.b.is_multiple_of(2),
        },
        13 => Operation::Freeze {
            clip,
            at: start,
            duration: dur,
        },
        14 => Operation::AddEffect {
            clip,
            id: "blur".into(),
            params: [("radius".to_owned(), ParamValue::Float(s.f))].into(),
            index: None,
        },
        15 => {
            let effect = p.clip(clip)?.effects.first()?.uid;
            Operation::RemoveEffect { clip, uid: effect }
        }
        16 => Operation::SetKeyframe {
            clip,
            path: PropertyPath::Opacity,
            time: start,
            value: s.f.into(),
            interpolation: Interpolation::EaseInOut,
        },
        17 => Operation::RemoveKeyframe {
            clip,
            path: PropertyPath::Opacity,
            time: start,
        },
        18 => Operation::AddText {
            track: other_track,
            content: TextContent::new("hi"),
            start,
            duration: dur,
        },
        19 => Operation::AddMarker {
            time: start,
            label: "m".into(),
            color: Rgba::GREEN,
            follow: false,
        },
        20 => Operation::RemoveMarker {
            marker: p.markers.first()?.id,
        },
        21 => Operation::SetTransition {
            clip,
            edge: Edge::Head,
            transition: Some(Transition {
                kind: "fade".into(),
                duration: Ticks((s.f * SEC as f64) as i64 + 1),
                ease: Interpolation::Linear,
            }),
        },
        22 => Operation::SetAnimation {
            clip,
            slot: AnimationSlot::Loop,
            animation: Some(AnimationPreset {
                id: "pulse".into(),
                duration: Ticks(SEC / 2),
            }),
        },
        23 => Operation::ExtractAudio { clip, track: None },
        24 => Operation::CreateCompound { clips: vec![clip] },
        25 => Operation::Ungroup { clip },
        26 => Operation::AddCue {
            cue: Cue::new(start, Ticks(start.0 + dur.0), "cue"),
        },
        27 => Operation::SetMagnet {
            on: s.b.is_multiple_of(2),
        },
        28 => Operation::RemoveTrack { track: other_track },
        29 => Operation::ReorderTrack {
            track: other_track,
            index: s.a % 3,
        },
        30 => Operation::RenameProject {
            name: format!("n{}", s.x),
        },
        31 => Operation::SplitCue {
            cue: p.captions.cues.first()?.id,
            at: Ticks(s.x * SEC),
        },
        32 => Operation::RemoveAsset {
            asset: pick(&assets, s.a)?.0,
        },
        33 => Operation::SetCrop {
            clip,
            crop: reframe_core::visual::CropRect {
                left: s.f / 3.0,
                ..Default::default()
            },
        },
        34 => Operation::Batch {
            ops: vec![
                Operation::SetOpacity { clip, opacity: s.f },
                Operation::SplitClip {
                    clip,
                    at: Ticks(s.x * SEC + s.y * SEC / 7),
                },
            ],
        },
        35 => Operation::ImportAsset {
            kind: reframe_core::project::AssetKind::Video,
            path: format!("media/gen{}.mp4", s.x),
            made: None,
        },
        36 => Operation::SetSpeedCurve {
            clip,
            curve: Some(reframe_core::speed::SpeedCurve {
                points: vec![
                    reframe_core::speed::SpeedPoint::new(Ticks::ZERO, r(1, 1)),
                    reframe_core::speed::SpeedPoint::new(secs(s.y.max(1)), r(2, 1)),
                ],
            }),
        },
        37 => Operation::MoveMarker {
            marker: p.markers.first()?.id,
            time: start,
        },
        38 => Operation::AddSticker {
            track: other_track,
            asset: assets
                .iter()
                .find(|(_, k)| *k == reframe_core::project::AssetKind::Image)?
                .0,
            start,
            duration: dur,
        },
        39 => Operation::CaptionClips {
            clips: vec![clip],
            cues: spoken(1),
        },
        40 => Operation::AttachCues {
            clip,
            cues: vec![p.captions.cues.first()?.id],
        },
        41 => Operation::ReleaseCaptions { clip },
        42 => Operation::RemoveCue {
            cue: p.captions.sets.first()?.cues.first()?.id,
        },
        // Separated sound is linked, so it stands for most links.
        43 | 44 => Operation::ExtractAudio { clip, track: None },
        45 => {
            let other = pick(&clips, s.b)?;
            // Two pieces of one recording are linked by what they play, and may start out of sync.
            if p.clip(clip)?.kind == p.clip(other)?.kind {
                return None;
            }
            Operation::LinkClips {
                clips: vec![clip, other],
            }
        }
        46 => Operation::UnlinkClips { clips: vec![clip] },
        47 => Operation::GroupClips {
            clips: vec![clip, pick(&clips, s.b)?],
            name: None,
        },
        48 => Operation::ReleaseGroup {
            group: pick(&p.groups, s.b).map(|g| g.id)?,
        },
        49 | 50 => Operation::SetFollow {
            item: p.markers.first().map_or(clip, |marker| {
                if s.b.is_multiple_of(3) {
                    marker.id
                } else {
                    clip
                }
            }),
            on: !s.b.is_multiple_of(4),
        },
        51 => Operation::Alone {
            ops: vec![Operation::TrimClip {
                clip,
                edge: if s.b.is_multiple_of(2) {
                    Edge::Head
                } else {
                    Edge::Tail
                },
                delta: Ticks((s.x - 8) * SEC / 3),
                ripple: false,
            }],
        },
        52 => Operation::Alone {
            ops: vec![Operation::SplitClip {
                clip,
                at: Ticks(s.x * SEC + s.y * SEC / 7),
            }],
        },
        53 | 54 => Operation::AddClip {
            track: other_track,
            kind: ClipKind::Graphic(Box::new(Graphic {
                nodes: vec![
                    ellipse(s.f),
                    Node::group(vec![ellipse(1.0), Node::text(TextContent::new("hi"))]),
                ],
                ..Graphic::new(1080.0, 1920.0)
            })),
            start,
            duration: dur,
            trim_in: Ticks::ZERO,
        },
        55..=60 => {
            let mut graphics = p.timeline.tracks().flat_map(|(t, _)| &t.clips);
            let (clip, nodes) = graphics.find_map(|c| match &c.kind {
                ClipKind::Graphic(graphic) => {
                    let mut nodes = Vec::new();
                    graphic.visit(&mut |node| nodes.push(node.id));
                    Some((c.id, nodes))
                }
                _ => None,
            })?;
            let (node, other) = (pick(&nodes, s.a)?, pick(&nodes, s.b));
            let index = (s.x > 10).then_some(s.b % 3);
            match s.kind {
                55 => Operation::AddNode {
                    clip,
                    parent: other.filter(|_| s.x > 5),
                    index,
                    node: Box::new(ellipse(s.f)),
                },
                56 if s.x % 2 == 0 => Operation::MoveNodes {
                    clip,
                    nodes: vec![node, *nodes.last()?],
                    parent: other.filter(|_| s.x > 5),
                    index,
                },
                56 => Operation::MoveNode {
                    clip,
                    node,
                    parent: other.filter(|_| s.x > 5),
                    index,
                },
                57 => Operation::DeleteNode { clip, node },
                58 => Operation::SetKeyframe {
                    clip,
                    path: PropertyPath::Node {
                        node,
                        property: NodeProperty::Opacity,
                    },
                    time: start,
                    value: s.f.into(),
                    interpolation: Interpolation::Linear,
                },
                _ => {
                    let mut changes = serde_json::Map::new();
                    let matte = other.map(|id| serde_json::json!({ "node": id }));
                    changes.insert("x".into(), s.x.into());
                    changes.insert("matte".into(), matte.into());
                    Operation::UpdateNode {
                        clip,
                        node,
                        changes,
                    }
                }
            }
        }
        _ => Operation::AddClip {
            track: other_track,
            kind: ClipKind::Effect,
            start,
            duration: dur,
            trim_in: Ticks::ZERO,
        },
    })
}

fn ellipse(opacity: f64) -> Node {
    Node {
        opacity,
        ..Node::new(NodeKind::Ellipse {}).at(0.0, 0.0, 50.0, 50.0)
    }
}

fn base() -> Fixture {
    let mut f = fixture();
    for _ in 0..2 {
        add_track(&mut f.project, TrackKind::Overlay);
    }
    add_track(&mut f.project, TrackKind::Audio);
    for clip in [f.a, f.b] {
        let cues = spoken(0);
        let clips = vec![clip];
        ok(&mut f.project, Operation::CaptionClips { clips, cues });
    }
    f
}

/// Twelve seconds of speech in source time: cues of three words, and every fourth without words.
fn spoken(lane: u8) -> Vec<Cue> {
    let word = |n: i64| {
        let start = n * SEC / 3 + 1000 * n;
        let end = start + SEC / 4;
        reframe_core::caption::Word {
            start: Ticks(start),
            end: Ticks(end),
            text: format!("w{n}"),
        }
    };
    let cue = |k: i64| {
        let words = vec![word(3 * k), word(3 * k + 1), word(3 * k + 2)];
        let text = format!("w{}, w{} w{}.", 3 * k, 3 * k + 1, 3 * k + 2);
        let mut cue = Cue::new(words[0].start, words[2].end, &text);
        cue.lane = lane;
        cue.words = if k % 4 == 3 { Vec::new() } else { words };
        cue
    };
    (0..12).map(cue).collect()
}

/// Every word of a clip's captions is shown exactly while the clip plays it.
fn captions_follow_the_sound(p: &Project) {
    for clip in p.timeline.tracks().flat_map(|(t, _)| &t.clips) {
        let Some(set) = clip.captions.and_then(|id| p.captions.set(id)) else {
            continue;
        };
        let map = clip.time_map().unwrap();
        let end = clip.end().unwrap();
        let source = |t: Ticks| map.source_time(Ticks(t.0 - clip.start.0)).unwrap();
        let to = clip.trim_in.0 + map.source_span().0;
        let plays_middle = |s: Ticks, e: Ticks| {
            let middle = s.0 + (e.0 - s.0) / 2;
            clip.trim_in.0 <= middle && middle < to
        };
        // Whether the span is heard at the timeline time `t`. Backwards, a moment is heard after it.
        let heard = |t: Ticks, s: Ticks, e: Ticks| {
            let at = source(t);
            if clip.speed.reverse {
                s < at && at <= e
            } else {
                s <= at && at < e
            }
        };
        let exact = |shown: (Ticks, Ticks), s: Ticks, e: Ticks| {
            assert!(clip.start <= shown.0 && shown.0 < shown.1 && shown.1 <= end);
            assert!(heard(shown.0, s, e) && heard(Ticks(shown.1.0 - 1), s, e));
            assert!(shown.0 == clip.start || !heard(Ticks(shown.0.0 - 1), s, e));
            assert!(shown.1 == end || !heard(shown.1, s, e));
        };
        for cue in &set.cues {
            let kept: Vec<_> = cue
                .words
                .iter()
                .filter(|w| plays_middle(w.start, w.end))
                .collect();
            let shown = clip.place_cue(cue);
            let expected = if cue.words.is_empty() {
                plays_middle(cue.start, cue.end)
            } else {
                !kept.is_empty()
            };
            assert_eq!(shown.is_some(), expected);
            let Some(shown) = shown else { continue };
            assert_eq!(shown.id, cue.id);
            shown.validate().unwrap();
            exact((shown.start, shown.end), cue.start, cue.end);
            let names = |text: &str| -> Vec<String> {
                let words = text.split_whitespace();
                words
                    .map(|w| w.trim_end_matches([',', '.']).to_owned())
                    .collect()
            };
            if !cue.words.is_empty() {
                let kept: Vec<_> = kept.iter().map(|w| w.text.clone()).collect();
                assert_eq!(names(&shown.text), kept);
            }
            if !clip.speed.reverse {
                assert_eq!(shown.words.len(), kept.len());
                for (word, source) in shown.words.iter().zip(&kept) {
                    exact((word.start, word.end), source.start, source.end);
                }
            }
        }
    }
    // What is on screen at a moment is what the whole list says.
    let placed = p.placed_captions();
    placed.validate().unwrap();
    for cue in &placed.cues {
        for t in [cue.start, Ticks(cue.end.0 - 1), cue.end] {
            let on = placed.cues.iter().filter(|c| c.start <= t && t < c.end);
            let on: Vec<Cue> = on.cloned().collect();
            assert_eq!(p.captions_at(t), on);
        }
    }
}

/// Linked clips play their material at the same moment, whatever was done to one of them.
fn linked_clips_are_in_sync(p: &Project) {
    let clips: Vec<_> = p.timeline.tracks().flat_map(|(t, _)| &t.clips).collect();
    for a in &clips {
        let Some(link) = a.link else { continue };
        let partners = clips
            .iter()
            .filter(|b| b.link.is_some_and(|l| l.id == link.id));
        assert!(partners.clone().count() > 1, "a link of one");
        assert_eq!(p.out_of_sync(a.id), None);
        for b in partners {
            let from = a.start.max(b.start);
            let to = a.end().unwrap().min(b.end().unwrap());
            for at in [from, Ticks(from.0 + (to.0 - from.0) / 2), Ticks(to.0 - 1)] {
                if from >= to {
                    continue;
                }
                let plays = |clip: &reframe_core::Clip| {
                    let map = clip.time_map().unwrap();
                    let source = map.source_time(Ticks(at.0 - clip.start.0)).unwrap();
                    source.0 - clip.link.unwrap().sync.0
                };
                // A millisecond at the highest speed the steps use.
                let apart = (plays(a) - plays(b)).abs();
                assert!(apart <= 8 * SEC / 1000, "{apart} ticks apart at {at:?}");
            }
        }
    }
}

fn first_diff(a: &serde_json::Value, b: &serde_json::Value, path: String) -> String {
    use serde_json::Value::{Array, Object};
    match (a, b) {
        (Object(x), Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) if w != v => return first_diff(v, w, format!("{path}/{k}")),
                    None => return format!("{path}/{k} missing"),
                    _ => {}
                }
            }
            format!("{path} extra keys")
        }
        (Array(x), Array(y)) => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                if v != w {
                    return first_diff(v, w, format!("{path}/{i}"));
                }
            }
            format!("{path} length")
        }
        _ => format!("{path}: {a} vs {b}"),
    }
}

fn invariants(p: &Project) {
    p.validate()
        .unwrap_or_else(|e| panic!("invalid project after op: {e}"));
    let json = p.to_json().unwrap();
    let back = Project::from_json(&json).unwrap();
    if &back != p {
        let (a, b) = (
            serde_json::to_value(p).unwrap(),
            serde_json::to_value(&back).unwrap(),
        );
        panic!(
            "JSON round trip differs at {}",
            first_diff(&a, &b, String::new())
        );
    }
    captions_follow_the_sound(p);
    linked_clips_are_in_sync(p);
    for (track, _) in p.timeline.tracks() {
        assert!(
            track
                .clips
                .windows(2)
                .all(|w| w[0].end().unwrap() <= w[1].start),
            "sorted, no overlap"
        );
    }
    let main = &p.timeline.main.clips;
    if p.timeline.magnet {
        let mut t = Ticks::ZERO;
        for c in main {
            assert_eq!(c.start, t, "the magnet leaves no gap");
            t = c.end().unwrap();
        }
    }
}

/// Without the counter for new ids, which nobody sees.
fn content(project: &Project) -> serde_json::Value {
    let mut content = serde_json::to_value(project).unwrap();
    content["next_id"] = 0.into();
    content
}

fn changed(from: &Project, steps: &[Step]) -> Project {
    let (mut project, mut history) = (from.clone(), History::default());
    for step in steps {
        if let Some(op) = materialize(&project, step) {
            let _ = history.apply(&mut project, op, None);
        }
    }
    project
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn a_draft_comes_back_exactly_or_not_at_all(
        mine in proptest::collection::vec(step(), 0..8),
        theirs in proptest::collection::vec(step(), 1..12),
    ) {
        let base = base().project;
        let mut draft = base.clone();
        prop_assert!(draft.set_apart(0));
        let draft = changed(&draft, &theirs);
        // Nobody touched the project meanwhile: it becomes the draft, and one undo restores it.
        let merged = merge(&base, &base, &draft).unwrap();
        prop_assert_eq!(content(&merged), content(&draft));
        let (mut project, mut history) = (base.clone(), History::default());
        history.apply(&mut project, base.change_into(&merged), None).unwrap();
        prop_assert_eq!(content(&project), content(&draft));
        history.undo(&mut project).unwrap();
        prop_assert_eq!(project.to_json().unwrap(), base.to_json().unwrap());

        // Both sides changed: the result is valid and holds both, or there is a reason.
        let current = changed(&base, &mine);
        match merge(&base, &current, &draft) {
            Ok(merged) => {
                invariants(&merged);
                let (theirs, ours) = (base.changes_to(&draft), base.changes_to(&current));
                for id in theirs.clips.iter().filter(|id| !ours.clips.contains(id)) {
                    prop_assert_eq!(merged.clip(*id), draft.clip(*id));
                }
                for id in ours.clips.iter().filter(|id| !theirs.clips.contains(id)) {
                    prop_assert_eq!(merged.clip(*id), current.clip(*id));
                }
            }
            Err(conflicts) => prop_assert!(!conflicts.is_empty()),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn random_sequences_keep_invariants_and_undo_exactly(steps in proptest::collection::vec(step(), 1..40)) {
        let f = base();
        let mut project = f.project.clone();
        let original = project.to_json().unwrap();
        let mut history = History::default();
        let mut applied_ops = 0usize;
        let mut snapshots = vec![original.clone()];
        for s in &steps {
            let Some(op) = materialize(&project, s) else { continue };
            let before = project.to_json().unwrap();
            let next = project.next_id();
            match history.apply(&mut project, op.clone(), None) {
                Ok(applied) => {
                    invariants(&project);
                    // The inverse really undoes it, byte for byte.
                    let mut probe = project.clone();
                    apply(&mut probe, applied.inverse.clone()).unwrap();
                    prop_assert_eq!(&probe.to_json().unwrap(), &before);
                    for id in &applied.created {
                        prop_assert!(id.0 >= next && id.0 < project.next_id());
                    }
                    if !applied.changes.is_empty() {
                        applied_ops += 1;
                        snapshots.push(project.to_json().unwrap());
                    } else {
                        prop_assert_eq!(&project.to_json().unwrap(), &before);
                    }
                }
                Err(_) => {
                    prop_assert_eq!(&project.to_json().unwrap(), &before, "failed op {:?} changed the project", op);
                    prop_assert_eq!(project.next_id(), next);
                }
            }
        }
        prop_assert_eq!(history.undo_len(), applied_ops);
        // Undo all: the original, byte-identical at every step on the way.
        for expected in snapshots.iter().rev().skip(1) {
            history.undo(&mut project).unwrap().unwrap();
            prop_assert_eq!(&project.to_json().unwrap(), expected);
        }
        prop_assert_eq!(&project.to_json().unwrap(), &original);
        for expected in snapshots.iter().skip(1) {
            history.redo(&mut project).unwrap().unwrap();
            prop_assert_eq!(&project.to_json().unwrap(), expected);
        }
    }

    #[test]
    fn a_turn_taken_back_leaves_the_project_as_it_was(
        by_hand in proptest::collection::vec(step(), 0..10),
        by_agent in proptest::collection::vec(step(), 1..30),
    ) {
        let mut project = base().project;
        let mut history = History::default();
        for s in &by_hand {
            if let Some(op) = materialize(&project, s) {
                let _ = history.apply(&mut project, op, None);
            }
        }
        let (before, steps) = (project.clone(), history.undo_len());
        for s in &by_agent {
            if let Some(op) = materialize(&project, s) {
                let _ = history.apply(&mut project, op, Origin::agent("t", "a", None));
            }
        }
        // The kept version leads to the same project as undoing the turn.
        let mut restored = project.clone();
        apply(&mut restored, project.change_into(&before)).unwrap();
        prop_assert_eq!(&restored, &before);
        if let TurnSteps::OnTop(count) = history.turn_steps("t") {
            for _ in 0..count {
                history.undo(&mut project).unwrap();
            }
        }
        prop_assert_eq!(&project, &before);
        prop_assert_eq!(history.undo_len(), steps);
    }

    #[test]
    fn any_sequence_under_one_gesture_undoes_to_the_start(steps in proptest::collection::vec(step(), 1..40)) {
        let mut project = base().project;
        let original = project.to_json().unwrap();
        let mut history = History::default();
        for s in &steps {
            if let Some(op) = materialize(&project, s) {
                let _ = history.apply(&mut project, op, Some(1));
            }
        }
        let edited = project.to_json().unwrap();
        prop_assert!(history.undo_len() <= 1);
        if history.can_undo() {
            history.undo(&mut project).unwrap();
            prop_assert_eq!(&project.to_json().unwrap(), &original);
            history.redo(&mut project).unwrap();
            prop_assert_eq!(&project.to_json().unwrap(), &edited);
        }
    }

    #[test]
    fn operations_never_panic_on_arbitrary_numbers(
        kind in 0u8..6, a in any::<i64>(), b in any::<i64>(), c in any::<f64>(),
    ) {
        let mut f = base();
        let before = f.project.to_json().unwrap();
        let op = match kind {
            0 => Operation::TrimClip { clip: f.a, edge: Edge::Head, delta: Ticks(a), ripple: b.rem_euclid(2) == 0 },
            1 => Operation::TrimClip { clip: f.b, edge: Edge::Tail, delta: Ticks(a), ripple: true },
            2 => Operation::SplitClip { clip: f.a, at: Ticks(a) },
            3 => Operation::SetOpacity { clip: f.a, opacity: c },
            4 => Operation::Freeze { clip: f.a, at: Ticks(a), duration: Ticks(b) },
            _ => Operation::AddClip { track: f.main, kind: ClipKind::Effect, start: Ticks(a), duration: Ticks(b), trim_in: Ticks(a ^ b) },
        };
        match apply(&mut f.project, op) {
            Ok(_) => invariants(&f.project),
            Err(_) => prop_assert_eq!(f.project.to_json().unwrap(), before),
        }
    }

    #[test]
    fn split_preserves_the_picture_at_every_time(
        rate_n in 1i64..8, rate_d in 1i64..8, reverse in any::<bool>(), cut in 1i64..9999, probe in 0i64..10_000,
    ) {
        let mut f = fixture();
        ok(&mut f.project, Operation::SetSpeed { clip: f.a, rate: r(rate_n, rate_d) });
        ok(&mut f.project, Operation::Reverse { clip: f.a, reverse });
        let original = clip(&f.project, f.a);
        let dur = original.duration.0;
        let at = Ticks(original.start.0 + (dur * cut / 10_000).max(1));
        prop_assume!(at > original.start && at < original.end().unwrap());
        let right = ok(&mut f.project, Operation::SplitClip { clip: f.a, at }).created[0];
        let (left, right) = (clip(&f.project, f.a), clip(&f.project, right));
        let omap = original.time_map().unwrap();
        let t = Ticks(probe * dur / 10_000);
        let source = omap.source_time(t).unwrap();
        // The right half starts exactly where the left ends, and together they cover the clip.
        prop_assert_eq!(left.end().unwrap(), right.start);
        prop_assert_eq!(left.duration.0 + right.duration.0, dur);
        let (half, local) = if t < left.duration { (&left, t) } else { (&right, Ticks(t.0 - left.duration.0)) };
        let got = half.time_map().unwrap().source_time(local).unwrap();
        // Integer flooring at the cut can move a frame by at most a couple of ticks.
        prop_assert!((got.0 - source.0).abs() <= 2 + rate_n / rate_d.max(1), "{} vs {}", got.0, source.0);
    }
}
