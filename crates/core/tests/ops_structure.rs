#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use reframe_core::history::History;
use reframe_core::op::{ChangeKind, Edge, TrackSwitch};
use reframe_core::project::{AssetKind, Id, ProjectError, TrackKind};
use reframe_core::{ClipKind, OpError, Operation, Ticks, apply};

#[test]
fn import_and_remove_assets() {
    let mut p = reframe_core::Project::untitled();
    let id = import(&mut p, AssetKind::Image, "media/x.png");
    assert_eq!(p.assets.len(), 1);
    assert!(matches!(
        fails(
            &mut p,
            Operation::ImportAsset {
                kind: AssetKind::Image,
                path: "media/x.png".into(),
                made: None,
            }
        ),
        OpError::DuplicateAsset(_)
    ));
    for bad in [
        "x.png",
        "media/../x.png",
        "/media/x.png",
        "media/",
        "media//x",
        "media/a\\b",
    ] {
        assert!(
            matches!(
                fails(
                    &mut p,
                    Operation::ImportAsset {
                        kind: AssetKind::Image,
                        path: bad.into(),
                        made: None,
                    }
                ),
                OpError::Project(ProjectError::BadAssetPath(_))
            ),
            "{bad}"
        );
    }
    let applied = ok(&mut p, Operation::RemoveAsset { asset: id });
    assert!(p.assets.is_empty());
    assert!(applied.changes.kinds.contains(&ChangeKind::Assets));
    assert_eq!(
        fails(&mut p, Operation::RemoveAsset { asset: id }),
        OpError::MissingAsset(id)
    );
}

#[test]
fn a_used_asset_cannot_be_removed() {
    let mut f = fixture();
    let err = fails(&mut f.project, Operation::RemoveAsset { asset: f.video });
    assert!(matches!(
        err,
        OpError::Project(ProjectError::MissingAsset { .. })
    ));
    // Also LUTs and backgrounds.
    ok(
        &mut f.project,
        Operation::SetLut {
            clip: f.a,
            lut: Some(f.lut),
        },
    );
    assert!(matches!(
        fails(&mut f.project, Operation::RemoveAsset { asset: f.lut }),
        OpError::Project(ProjectError::MissingAsset { .. })
    ));
    ok(
        &mut f.project,
        Operation::SetBackground {
            background: reframe_core::Background::Image { asset: f.image },
        },
    );
    assert!(matches!(
        fails(&mut f.project, Operation::RemoveAsset { asset: f.image }),
        OpError::Project(ProjectError::MissingAsset { .. })
    ));
}

#[test]
fn tracks_add_remove_reorder() {
    let mut p = reframe_core::Project::untitled();
    let o1 = add_track(&mut p, TrackKind::Overlay);
    let o2 = add_track(&mut p, TrackKind::Overlay);
    let a1 = add_track(&mut p, TrackKind::Audio);
    let a2 = add_track(&mut p, TrackKind::Audio);
    let overlay: Vec<_> = p.timeline.overlay.iter().map(|t| t.id).collect();
    assert_eq!(overlay, vec![o2, o1], "new overlays go on top");
    let audio: Vec<_> = p.timeline.audio.iter().map(|t| t.id).collect();
    assert_eq!(audio, vec![a1, a2], "new audio tracks go last");
    let o3 = ok(
        &mut p,
        Operation::AddTrack {
            kind: TrackKind::Overlay,
            index: Some(2),
        },
    )
    .created[0];
    assert_eq!(p.timeline.overlay[2].id, o3);
    assert!(matches!(
        fails(
            &mut p,
            Operation::AddTrack {
                kind: TrackKind::Overlay,
                index: Some(9)
            }
        ),
        OpError::Invalid("track index")
    ));
    assert_eq!(
        fails(
            &mut p,
            Operation::AddTrack {
                kind: TrackKind::Main,
                index: None
            }
        ),
        OpError::MainTrack
    );

    ok(
        &mut p,
        Operation::ReorderTrack {
            track: o3,
            index: 0,
        },
    );
    assert_eq!(p.timeline.overlay[0].id, o3);
    ok(
        &mut p,
        Operation::ReorderTrack {
            track: a2,
            index: 0,
        },
    );
    assert_eq!(p.timeline.audio[0].id, a2);
    let main = p.timeline.main.id;
    assert_eq!(
        fails(
            &mut p,
            Operation::ReorderTrack {
                track: main,
                index: 0
            }
        ),
        OpError::MainTrack
    );
    assert!(matches!(
        fails(
            &mut p,
            Operation::ReorderTrack {
                track: a1,
                index: 5
            }
        ),
        OpError::Invalid(_)
    ));
    assert_eq!(
        fails(
            &mut p,
            Operation::ReorderTrack {
                track: Id(999),
                index: 0
            }
        ),
        OpError::MissingTrack(Id(999))
    );

    let applied = ok(&mut p, Operation::RemoveTrack { track: o1 });
    assert!(applied.changes.kinds.contains(&ChangeKind::TrackStructure));
    ok(&mut p, Operation::RemoveTrack { track: a1 });
    assert_eq!(
        fails(&mut p, Operation::RemoveTrack { track: main }),
        OpError::MainTrack
    );
    assert_eq!(
        fails(&mut p, Operation::RemoveTrack { track: Id(999) }),
        OpError::MissingTrack(Id(999))
    );
}

#[test]
fn track_limit_is_enforced() {
    let mut p = reframe_core::Project::untitled();
    for _ in 0..63 {
        add_track(&mut p, TrackKind::Overlay);
    }
    assert!(matches!(
        fails(
            &mut p,
            Operation::AddTrack {
                kind: TrackKind::Audio,
                index: None
            }
        ),
        OpError::Project(ProjectError::TooManyTracks)
    ));
}

#[test]
fn add_clip_on_the_magnetic_main_track_ripples() {
    let mut f = fixture();
    assert_eq!(starts(&f.project, f.main), vec![(0, 10), (10, 10)]);
    // Insert between the two clips: the second ripples right.
    let c = add_media(&mut f.project, f.main, f.video, 10, 5);
    assert_eq!(starts(&f.project, f.main), vec![(0, 10), (10, 5), (15, 10)]);
    assert_eq!(f.project.timeline.main.clips[1].id, c);
    // Inside a clip is refused.
    let err = fails(
        &mut f.project,
        Operation::AddClip {
            track: f.main,
            kind: ClipKind::Media { asset: f.video },
            start: secs(3),
            duration: secs(1),
            trim_in: Ticks::ZERO,
        },
    );
    assert!(matches!(err, OpError::Overlap { .. }));
    // Past the end snaps to the end (magnet closes the gap).
    add_media(&mut f.project, f.main, f.video, 100, 2);
    assert_eq!(starts(&f.project, f.main).last(), Some(&(25, 2)));
}

#[test]
fn add_clip_validation() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let audio = add_track(&mut f.project, TrackKind::Audio);
    let add = |track, kind, start: i64, dur: i64| Operation::AddClip {
        track,
        kind,
        start: secs(start),
        duration: secs(dur),
        trim_in: Ticks::ZERO,
    };
    let media = ClipKind::Media { asset: f.video };
    assert!(matches!(
        fails(&mut f.project, add(overlay, media.clone(), 0, 0)),
        OpError::Project(ProjectError::EmptyClip(_))
    ));
    assert!(matches!(
        fails(&mut f.project, add(overlay, media.clone(), -1, 1)),
        OpError::Project(ProjectError::NegativeTime(_))
    ));
    assert!(matches!(
        fails(&mut f.project, add(audio, media.clone(), 0, 1)),
        OpError::Project(ProjectError::WrongTrackKind(_))
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            add(overlay, ClipKind::Media { asset: Id(77) }, 0, 1)
        ),
        OpError::Project(ProjectError::MissingAsset { .. })
    ));
    assert_eq!(
        fails(&mut f.project, add(Id(404), media.clone(), 0, 1)),
        OpError::MissingTrack(Id(404))
    );
    assert!(matches!(
        fails(
            &mut f.project,
            add(overlay, ClipKind::Media { asset: f.audio }, 0, 1)
        ),
        OpError::Project(ProjectError::WrongTrackKind(_))
    ));
    ok(
        &mut f.project,
        add(audio, ClipKind::Media { asset: f.audio }, 2, 3),
    );
    ok(&mut f.project, add(overlay, media.clone(), 1, 4));
    assert!(matches!(
        fails(&mut f.project, add(overlay, media.clone(), 4, 4)),
        OpError::Overlap { .. }
    ));
    // Adjacent is fine on a non-main track (edge touching).
    ok(&mut f.project, add(overlay, media, 5, 1));
    assert!(matches!(
        fails(
            &mut f.project,
            add(overlay, ClipKind::Effect, i64::MAX / SEC, 1)
        ),
        OpError::Project(_) | OpError::Time(_)
    ));
}

#[test]
fn without_the_magnet_main_behaves_like_overlays() {
    let mut f = fixture();
    ok(&mut f.project, Operation::SetMagnet { on: false });
    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: f.a,
            ripple: false,
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(10, 10)], "gap stays");
    let add = |start: i64| Operation::AddClip {
        track: f.main,
        kind: ClipKind::Media { asset: f.video },
        start: secs(start),
        duration: secs(4),
        trim_in: Ticks::ZERO,
    };
    assert!(matches!(
        fails(&mut f.project, add(8)),
        OpError::Overlap { .. }
    ));
    ok(&mut f.project, add(2));
    assert_eq!(starts(&f.project, f.main), vec![(2, 4), (10, 10)]);
    // Turning the magnet back on closes the gaps.
    ok(&mut f.project, Operation::SetMagnet { on: true });
    assert_eq!(starts(&f.project, f.main), vec![(0, 4), (4, 10)]);
}

#[test]
fn move_clip_across_tracks_and_within_main() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    ok(
        &mut f.project,
        Operation::MoveClip {
            clip: f.a,
            track: overlay,
            start: secs(3),
        },
    );
    assert_eq!(
        starts(&f.project, f.main),
        vec![(0, 10)],
        "main closes the gap"
    );
    assert_eq!(starts(&f.project, overlay), vec![(3, 10)]);
    // Back to main, before the other clip.
    ok(
        &mut f.project,
        Operation::MoveClip {
            clip: f.a,
            track: f.main,
            start: Ticks::ZERO,
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(0, 10), (10, 10)]);
    assert_eq!(f.project.timeline.main.clips[0].id, f.a);
    // Reorder inside main: put a after b.
    ok(
        &mut f.project,
        Operation::MoveClip {
            clip: f.a,
            track: f.main,
            start: secs(20),
        },
    );
    let ids: Vec<_> = f.project.timeline.main.clips.iter().map(|c| c.id).collect();
    assert_eq!(ids, vec![f.b, f.a]);
    assert_eq!(starts(&f.project, f.main), vec![(0, 10), (10, 10)]);
    // Errors.
    assert_eq!(
        fails(
            &mut f.project,
            Operation::MoveClip {
                clip: Id(9999),
                track: overlay,
                start: Ticks::ZERO
            }
        ),
        OpError::MissingClip(Id(9999))
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::MoveClip {
                clip: f.a,
                track: Id(9999),
                start: Ticks::ZERO
            }
        ),
        OpError::MissingTrack(Id(9999))
    );
    let audio = add_track(&mut f.project, TrackKind::Audio);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::MoveClip {
                clip: f.a,
                track: audio,
                start: Ticks::ZERO
            }
        ),
        OpError::Project(ProjectError::WrongTrackKind(_))
    ));
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::MoveClip {
                clip: f.a,
                track: overlay,
                start: Ticks(-1)
            }
        ),
        OpError::Project(ProjectError::NegativeTime(_))
    ));
}

#[test]
fn moving_on_an_overlay_track_respects_neighbours() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 0, 4);
    let y = add_media(&mut f.project, overlay, f.video, 6, 4);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::MoveClip {
                clip: x,
                track: overlay,
                start: secs(4)
            }
        ),
        OpError::Overlap { .. }
    ));
    ok(
        &mut f.project,
        Operation::MoveClip {
            clip: x,
            track: overlay,
            start: secs(1),
        },
    );
    ok(
        &mut f.project,
        Operation::MoveClip {
            clip: y,
            track: overlay,
            start: secs(5),
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(1, 4), (5, 4)]);
}

#[test]
fn trim_tail_and_head_with_ripple() {
    let mut f = fixture();
    // Shorten a by 2s at the tail: b follows (magnet).
    let applied = ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Tail,
            delta: secs(-2),
            ripple: false,
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(0, 8), (8, 10)]);
    assert!(applied.changes.clips.contains(&f.a) && applied.changes.clips.contains(&f.b));
    // Lengthen it back.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Tail,
            delta: secs(2),
            ripple: false,
        },
    );
    assert_eq!(starts(&f.project, f.main), vec![(0, 10), (10, 10)]);
    // Head trim of b by 3s: trim_in advances, start stays after closing.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(3),
            ripple: false,
        },
    );
    let b = clip(&f.project, f.b);
    assert_eq!(
        (b.start, b.duration, b.trim_in),
        (secs(10), secs(7), secs(3))
    );
    // Extending the head restores the source range; trim_in cannot go below zero.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(-3),
            ripple: false,
        },
    );
    assert_eq!(clip(&f.project, f.b).trim_in, Ticks::ZERO);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::TrimClip {
                clip: f.b,
                edge: Edge::Head,
                delta: secs(-1),
                ripple: false
            }
        ),
        OpError::Invalid("trim_in")
    ));
}

#[test]
fn trim_rejects_empty_and_missing() {
    let mut f = fixture();
    for edge in [Edge::Head, Edge::Tail] {
        let delta = if edge == Edge::Head {
            secs(10)
        } else {
            secs(-10)
        };
        assert_eq!(
            fails(
                &mut f.project,
                Operation::TrimClip {
                    clip: f.a,
                    edge,
                    delta,
                    ripple: false
                }
            ),
            OpError::Invalid("duration")
        );
        assert!(
            !fails(
                &mut f.project,
                Operation::TrimClip {
                    clip: f.a,
                    edge,
                    delta: Ticks(i64::MIN),
                    ripple: false
                }
            )
            .to_string()
            .is_empty()
        );
    }
    assert_eq!(
        fails(
            &mut f.project,
            Operation::TrimClip {
                clip: Id(9999),
                edge: Edge::Head,
                delta: Ticks(1),
                ripple: false
            }
        ),
        OpError::MissingClip(Id(9999))
    );
}

#[test]
fn trim_on_overlay_tracks_ripple_flag_and_collisions() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 0, 4);
    let y = add_media(&mut f.project, overlay, f.video, 6, 4);
    // Extending x into y collides.
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::TrimClip {
                clip: x,
                edge: Edge::Tail,
                delta: secs(3),
                ripple: false
            }
        ),
        OpError::Project(ProjectError::Overlap { .. })
    ));
    // With ripple, y moves out of the way.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: x,
            edge: Edge::Tail,
            delta: secs(3),
            ripple: true,
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(0, 7), (9, 4)]);
    // Head trim without ripple moves the start; with ripple the start stays.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: y,
            edge: Edge::Head,
            delta: secs(1),
            ripple: false,
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(0, 7), (10, 3)]);
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: x,
            edge: Edge::Head,
            delta: secs(2),
            ripple: true,
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(0, 5), (8, 3)]);
}

#[test]
fn deleting_with_ripple_closes_the_gap_on_a_loose_main_track() {
    let mut f = fixture();
    ok(&mut f.project, Operation::SetMagnet { on: false });
    let main = f.project.timeline.main.id;
    let before = starts(&f.project, main);
    let first = f.project.timeline.main.clips[0].id;
    let mut loose = f.project.clone();
    let delete = |ripple| Operation::DeleteClip {
        clip: first,
        ripple,
    };
    ok(&mut loose, delete(false));
    assert_eq!(starts(&loose, main), before[1..], "the others stay");
    ok(&mut f.project, delete(true));
    let moved: Vec<_> = before[1..]
        .iter()
        .map(|(start, length)| (start - before[0].1, *length))
        .collect();
    assert_eq!(starts(&f.project, main), moved);
}

#[test]
fn trim_keeps_source_alignment_with_speed_and_reverse() {
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: f.b,
            rate: r(2, 1),
        },
    );
    assert_eq!(clip(&f.project, f.b).duration, secs(5));
    let before = clip(&f.project, f.b);
    let map = before.time_map().unwrap();
    // Head trim 1s at 2x consumes 2s of source and leaves the same picture at the same time.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: secs(1),
            ripple: false,
        },
    );
    let after = clip(&f.project, f.b);
    assert_eq!(after.trim_in, secs(2));
    let amap = after.time_map().unwrap();
    for t in [0, SEC / 3, SEC, 2 * SEC] {
        assert_eq!(
            amap.source_time(Ticks(t)).unwrap(),
            map.source_time(Ticks(t + SEC)).unwrap()
        );
    }
    // Reversed: head trim leaves trim_in alone, tail trim moves it.
    ok(
        &mut f.project,
        Operation::Reverse {
            clip: f.a,
            reverse: true,
        },
    );
    let before = clip(&f.project, f.a);
    let bmap = before.time_map().unwrap();
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Head,
            delta: secs(2),
            ripple: false,
        },
    );
    let mid = clip(&f.project, f.a);
    assert_eq!(mid.trim_in, before.trim_in);
    let mmap = mid.time_map().unwrap();
    for t in [0, SEC, 5 * SEC] {
        assert_eq!(
            mmap.source_time(Ticks(t)).unwrap(),
            bmap.source_time(Ticks(t + 2 * SEC)).unwrap()
        );
    }
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Tail,
            delta: secs(-3),
            ripple: false,
        },
    );
    let end = clip(&f.project, f.a);
    assert_eq!(end.trim_in, secs(3));
    let emap = end.time_map().unwrap();
    for t in [0, SEC, 4 * SEC] {
        assert_eq!(
            emap.source_time(Ticks(t)).unwrap(),
            bmap.source_time(Ticks(t + 2 * SEC)).unwrap()
        );
    }
}

#[test]
fn trim_clamps_decorations_and_rebases_keyframes() {
    use reframe_core::keyframe::Interpolation;
    use reframe_core::property::PropertyPath;
    use reframe_core::visual::Transition;
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::SetTransition {
            clip: f.a,
            edge: Edge::Tail,
            transition: Some(Transition {
                kind: "fade".into(),
                duration: secs(4),
                ease: Interpolation::Linear,
            }),
        },
    );
    let mut audio = clip(&f.project, f.a).audio;
    audio.fade_out = secs(6);
    ok(
        &mut f.project,
        Operation::SetAudioProps { clip: f.a, audio },
    );
    for (t, v) in [(0, 0.0), (4, 1.0), (8, 0.5)] {
        ok(
            &mut f.project,
            Operation::SetKeyframe {
                clip: f.a,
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
            clip: f.a,
            edge: Edge::Tail,
            delta: secs(-8),
            ripple: false,
        },
    );
    let a = clip(&f.project, f.a);
    assert_eq!(a.duration, secs(2));
    assert_eq!(a.transition_out.as_ref().unwrap().duration, secs(2));
    assert_eq!(a.audio.fade_out, secs(2));
    // Head trim shifts keyframes by the trimmed amount.
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.b,
            edge: Edge::Head,
            delta: Ticks(0),
            ripple: false,
        },
    );
    ok(
        &mut f.project,
        Operation::TrimClip {
            clip: f.a,
            edge: Edge::Head,
            delta: secs(1),
            ripple: false,
        },
    );
    let a = clip(&f.project, f.a);
    let track = &a.keyframes[&PropertyPath::Opacity];
    assert_eq!(track.sample(Ticks::ZERO), Some(0.25.into()));
}

#[test]
fn split_and_delete() {
    let mut f = fixture();
    let applied = ok(
        &mut f.project,
        Operation::SplitClip {
            clip: f.a,
            at: secs(4),
        },
    );
    assert_eq!(applied.created.len(), 1);
    let right = applied.created[0];
    assert_eq!(starts(&f.project, f.main), vec![(0, 4), (4, 6), (10, 10)]);
    let (l, rr) = (clip(&f.project, f.a), clip(&f.project, right));
    assert_eq!((l.trim_in, rr.trim_in), (Ticks::ZERO, secs(4)));
    assert_eq!(l.asset(), rr.asset());
    assert!(applied.changes.clips.contains(&right));
    for bad in [0, 10, -1, 99] {
        assert!(matches!(
            fails(
                &mut f.project,
                Operation::SplitClip {
                    clip: f.b,
                    at: secs(bad)
                }
            ),
            OpError::Invalid("split point")
        ));
    }
    assert_eq!(
        fails(
            &mut f.project,
            Operation::SplitClip {
                clip: Id(404),
                at: secs(1)
            }
        ),
        OpError::MissingClip(Id(404))
    );

    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: right,
            ripple: false,
        },
    );
    assert_eq!(
        starts(&f.project, f.main),
        vec![(0, 4), (4, 10)],
        "magnet closes the gap"
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::DeleteClip {
                clip: right,
                ripple: false
            }
        ),
        OpError::MissingClip(right)
    );
}

#[test]
fn delete_on_overlay_with_and_without_ripple() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 0, 4);
    add_media(&mut f.project, overlay, f.video, 4, 4);
    add_media(&mut f.project, overlay, f.video, 10, 2);
    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: x,
            ripple: false,
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(4, 4), (10, 2)]);
    let first = f.project.timeline.overlay[0].clips[0].id;
    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: first,
            ripple: true,
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(6, 2)]);
}

#[test]
fn duplicate_places_after_the_original_or_where_asked() {
    let mut f = fixture();
    let applied = ok(
        &mut f.project,
        Operation::DuplicateClip {
            clip: f.a,
            track: None,
            start: None,
        },
    );
    let copy = applied.created[0];
    assert_eq!(
        starts(&f.project, f.main),
        vec![(0, 10), (10, 10), (20, 10)]
    );
    assert_ne!(copy, f.a);
    assert_eq!(f.project.timeline.main.clips[1].id, copy);
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    ok(
        &mut f.project,
        Operation::DuplicateClip {
            clip: f.a,
            track: Some(overlay),
            start: Some(secs(2)),
        },
    );
    assert_eq!(starts(&f.project, overlay), vec![(2, 10)]);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::DuplicateClip {
                clip: f.a,
                track: Some(overlay),
                start: Some(secs(5))
            }
        ),
        OpError::Overlap { .. }
    ));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::DuplicateClip {
                clip: Id(9999),
                track: None,
                start: None
            }
        ),
        OpError::MissingClip(Id(9999))
    );
}

#[test]
fn duplicating_a_clip_with_effects_gives_fresh_uids() {
    use reframe_core::effects::ParamValue;
    use reframe_core::keyframe::Interpolation;
    use reframe_core::property::PropertyPath;
    let mut f = fixture();
    let uid = ok(
        &mut f.project,
        Operation::AddEffect {
            clip: f.a,
            id: "blur".into(),
            params: [("radius".to_owned(), ParamValue::Float(2.0))].into(),
            index: None,
        },
    )
    .created[0];
    ok(
        &mut f.project,
        Operation::SetKeyframe {
            clip: f.a,
            path: PropertyPath::Effect {
                uid,
                param: "radius".into(),
            },
            time: Ticks::ZERO,
            value: 1.0.into(),
            interpolation: Interpolation::Linear,
        },
    );
    let copy = ok(
        &mut f.project,
        Operation::DuplicateClip {
            clip: f.a,
            track: None,
            start: None,
        },
    )
    .created;
    let dup = clip(&f.project, copy[0]);
    assert_ne!(dup.effects[0].uid, uid);
    assert!(
        dup.keyframes
            .keys()
            .any(|k| matches!(k, PropertyPath::Effect { uid: u, .. } if *u == dup.effects[0].uid))
    );
}

#[test]
fn changeset_reports_time_range_and_tracks() {
    let mut f = fixture();
    let applied = ok(
        &mut f.project,
        Operation::SetOpacity {
            clip: f.b,
            opacity: 0.5,
        },
    );
    assert_eq!(applied.changes.clips, vec![f.b]);
    assert_eq!(applied.changes.tracks, vec![f.main]);
    assert_eq!(applied.changes.time_range, Some((secs(10), secs(20))));
    assert_eq!(applied.changes.kinds, vec![ChangeKind::Clips]);
    let noop = ok(
        &mut f.project,
        Operation::SetOpacity {
            clip: f.b,
            opacity: 0.5,
        },
    );
    assert!(noop.changes.is_empty());
    assert_eq!(noop.changes.time_range, None);
    let marker = ok(
        &mut f.project,
        Operation::AddMarker {
            time: secs(3),
            label: "m".into(),
            color: reframe_core::Rgba::GREEN,
            follow: false,
        },
    );
    assert_eq!(marker.changes.kinds, vec![ChangeKind::Markers]);
    assert!(marker.changes.clips.is_empty());
    let canvas = ok(
        &mut f.project,
        Operation::RenameProject { name: "New".into() },
    );
    assert_eq!(canvas.changes.kinds, vec![ChangeKind::Meta]);
    let moved = ok(
        &mut f.project,
        Operation::MoveClip {
            clip: f.a,
            track: f.main,
            start: secs(20),
        },
    );
    assert_eq!(moved.changes.time_range, Some((Ticks::ZERO, secs(20))));
    let _ = apply;
}

#[test]
fn every_track_switch_is_a_change_that_can_be_undone() {
    let mut f = fixture();
    let audio = add_track(&mut f.project, TrackKind::Audio);
    let everything = Some((Ticks::ZERO, secs(20)));
    for (track, switch, range) in [
        (f.main, TrackSwitch::Locked, None),
        (f.main, TrackSwitch::Muted, everything),
        (f.main, TrackSwitch::Hidden, everything),
        (audio, TrackSwitch::Locked, None),
        (audio, TrackSwitch::Muted, everything),
        (audio, TrackSwitch::Solo, everything),
    ] {
        let before = f.project.clone();
        let set = Operation::SetTrackSwitch {
            track,
            switch,
            on: true,
        };
        let mut history = History::default();
        let applied = history.apply(&mut f.project, set.clone(), None).unwrap();
        assert_eq!(applied.changes.kinds, [ChangeKind::TrackSwitches]);
        assert_eq!(applied.changes.tracks, [track]);
        assert_eq!(applied.changes.time_range, range, "{switch:?}");
        assert_ne!(f.project, before);
        let again = history.apply(&mut f.project, set, None).unwrap();
        assert!(again.changes.is_empty());
        assert!(history.undo(&mut f.project).unwrap().is_some());
        assert_eq!(f.project, before, "{switch:?}");
    }
}

#[test]
fn clip_kind_is_part_of_the_clip() {
    let f = fixture();
    assert!(matches!(clip(&f.project, f.a).kind, ClipKind::Media { .. }));
}
