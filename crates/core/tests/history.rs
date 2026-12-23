#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use reframe_core::history::{History, HistoryLimits};
use reframe_core::{OpError, Operation};

fn opacity(clip: reframe_core::project::Id, v: f64) -> Operation {
    Operation::SetOpacity { clip, opacity: v }
}

#[test]
fn undo_redo_walk_the_states_exactly() {
    let mut f = fixture();
    let mut h = History::default();
    let mut snapshots = vec![f.project.to_json().unwrap()];
    for v in [0.9, 0.8, 0.7] {
        h.apply(&mut f.project, opacity(f.a, v), None).unwrap();
        snapshots.push(f.project.to_json().unwrap());
    }
    assert_eq!((h.undo_len(), h.redo_len()), (3, 0));
    assert_eq!(h.undo_label().as_deref(), Some("set_opacity"));
    for expected in snapshots.iter().rev().skip(1) {
        let step = h.undo(&mut f.project).unwrap().unwrap();
        assert!(matches!(step.op, Operation::Restore { .. }));
        assert!(!step.applied.changes.is_empty());
        assert_eq!(&f.project.to_json().unwrap(), expected);
    }
    assert!(!h.can_undo() && h.can_redo());
    assert!(h.undo(&mut f.project).unwrap().is_none());
    for expected in snapshots.iter().skip(1) {
        h.redo(&mut f.project).unwrap().unwrap();
        assert_eq!(&f.project.to_json().unwrap(), expected);
    }
    assert!(h.redo(&mut f.project).unwrap().is_none());
    assert_eq!(h.undo_changes().unwrap().clips, vec![f.a]);
}

#[test]
fn a_new_operation_clears_redo() {
    let mut f = fixture();
    let mut h = History::default();
    h.apply(&mut f.project, opacity(f.a, 0.5), None).unwrap();
    h.undo(&mut f.project).unwrap();
    assert_eq!(h.redo_label().as_deref(), Some("set_opacity"));
    h.apply(&mut f.project, opacity(f.b, 0.5), None).unwrap();
    assert!(!h.can_redo());
}

#[test]
fn no_op_edits_and_failures_are_not_recorded() {
    let mut f = fixture();
    let mut h = History::default();
    h.apply(&mut f.project, opacity(f.a, 1.0), None).unwrap();
    assert_eq!(h.undo_len(), 0);
    assert!(
        h.apply(
            &mut f.project,
            opacity(reframe_core::project::Id(9999), 0.5),
            None
        )
        .is_err()
    );
    assert_eq!(h.undo_len(), 0);
    h.apply(&mut f.project, opacity(f.a, 0.5), None).unwrap();
    h.undo(&mut f.project).unwrap();
    h.apply(&mut f.project, opacity(f.a, 1.0), None).unwrap();
    assert!(h.can_redo(), "a no-op does not clear redo");
}

#[test]
fn gestures_coalesce_by_id_not_by_time() {
    let mut f = fixture();
    let original = f.project.to_json().unwrap();
    let mut h = History::default();
    for i in 1..=50 {
        h.apply(
            &mut f.project,
            opacity(f.a, 1.0 - f64::from(i) / 100.0),
            Some(7),
        )
        .unwrap();
    }
    assert_eq!(h.undo_len(), 1);
    let after = f.project.to_json().unwrap();
    // Same gesture id on a different clip still merges; the changeset covers both.
    h.apply(&mut f.project, opacity(f.b, 0.3), Some(7)).unwrap();
    assert_eq!(h.undo_len(), 1);
    assert_eq!(h.undo_changes().unwrap().clips.len(), 2);
    // A different id starts a new step.
    h.apply(&mut f.project, opacity(f.b, 0.2), Some(8)).unwrap();
    assert_eq!(h.undo_len(), 2);
    // Sealing stops merging even for the same id.
    h.seal();
    h.apply(&mut f.project, opacity(f.b, 0.1), Some(8)).unwrap();
    assert_eq!(h.undo_len(), 3);
    // Ungestured operations never merge.
    h.apply(&mut f.project, opacity(f.b, 0.05), None).unwrap();
    h.apply(&mut f.project, opacity(f.b, 0.06), None).unwrap();
    assert_eq!(h.undo_len(), 5);
    h.undo(&mut f.project).unwrap();
    h.undo(&mut f.project).unwrap();
    h.undo(&mut f.project).unwrap();
    h.undo(&mut f.project).unwrap();
    assert_ne!(f.project.to_json().unwrap(), original);
    h.undo(&mut f.project).unwrap();
    assert_eq!(
        f.project.to_json().unwrap(),
        original,
        "one undo reverts the whole gesture"
    );
    h.redo(&mut f.project).unwrap();
    assert!(f.project.to_json().unwrap().contains("0.5"));
    let _ = after;
}

fn assert_one_gesture_round_trips(project: &mut reframe_core::Project, ops: Vec<Operation>) {
    let original = project.to_json().unwrap();
    let mut h = History::default();
    for op in ops {
        h.apply(project, op, Some(1)).unwrap();
    }
    let edited = project.to_json().unwrap();
    assert_eq!(h.undo_len(), 1);
    h.undo(project).unwrap().unwrap();
    assert_eq!(project.to_json().unwrap(), original);
    h.redo(project).unwrap().unwrap();
    assert_eq!(project.to_json().unwrap(), edited);
    h.undo(project).unwrap().unwrap();
    assert_eq!(project.to_json().unwrap(), original);
}

#[test]
fn a_gesture_across_project_fields_undoes_as_a_whole() {
    let mut f = fixture();
    let mut canvas = f.project.canvas.clone();
    canvas.width = 1080;
    canvas.height = 1080;
    assert_ne!(canvas, f.project.canvas);
    assert_one_gesture_round_trips(
        &mut f.project,
        vec![
            Operation::RenameProject {
                name: "renamed".into(),
            },
            Operation::SetCanvas { canvas },
            Operation::RenameProject {
                name: "renamed again".into(),
            },
        ],
    );
}

#[test]
fn a_gesture_that_creates_ids_undoes_as_a_whole() {
    let mut f = fixture();
    assert_one_gesture_round_trips(
        &mut f.project,
        vec![
            Operation::RenameProject {
                name: "renamed".into(),
            },
            Operation::AddMarker {
                time: secs(1),
                label: "m".into(),
                color: reframe_core::Rgba::GREEN,
                follow: false,
            },
        ],
    );
}

#[test]
fn a_gesture_across_tracks_undoes_as_a_whole() {
    use reframe_core::project::{Id, TrackKind};
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let title = add_media(&mut f.project, overlay, f.image, 0, 5);
    let added = Id(f.project.next_id());
    assert_one_gesture_round_trips(
        &mut f.project,
        vec![
            opacity(f.a, 0.5),
            opacity(title, 0.5),
            Operation::AddTrack {
                kind: TrackKind::Overlay,
                index: None,
            },
            Operation::MoveClip {
                clip: title,
                track: added,
                start: secs(2),
            },
            Operation::RemoveTrack { track: overlay },
            Operation::DeleteClip {
                clip: f.a,
                ripple: false,
            },
        ],
    );
}

#[test]
fn a_growing_gesture_counts_toward_the_weight_limit() {
    use reframe_core::project::TrackKind;
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let title = add_media(&mut f.project, overlay, f.image, 0, 5);
    let mut h = History::new(HistoryLimits {
        max_entries: 100,
        max_weight: 6,
    });
    h.apply(&mut f.project, opacity(f.a, 0.9), None).unwrap();
    for i in 1..=50 {
        let value = 0.9 - f64::from(i) / 100.0;
        h.apply(&mut f.project, opacity(f.b, value), Some(1))
            .unwrap();
    }
    assert_eq!(h.undo_len(), 2, "a drag on one track does not grow");
    h.apply(&mut f.project, opacity(title, 0.5), Some(1))
        .unwrap();
    assert_eq!(h.undo_len(), 1, "a second track does");
}

#[test]
fn coalescing_works_for_relative_operations_too() {
    use reframe_core::op::Edge;
    let mut f = fixture();
    let original = f.project.to_json().unwrap();
    let mut h = History::default();
    for _ in 0..4 {
        h.apply(
            &mut f.project,
            Operation::TrimClip {
                clip: f.a,
                edge: Edge::Tail,
                delta: secs(-1),
                ripple: false,
            },
            Some(1),
        )
        .unwrap();
    }
    assert_eq!(clip(&f.project, f.a).duration, secs(6));
    let trimmed = f.project.to_json().unwrap();
    h.undo(&mut f.project).unwrap();
    assert_eq!(f.project.to_json().unwrap(), original);
    h.redo(&mut f.project).unwrap();
    assert_eq!(f.project.to_json().unwrap(), trimmed);
}

#[test]
fn the_history_is_bounded() {
    let mut f = fixture();
    let mut h = History::new(HistoryLimits {
        max_entries: 3,
        max_weight: usize::MAX,
    });
    for i in 0..10 {
        h.apply(&mut f.project, opacity(f.a, f64::from(i) / 20.0), None)
            .unwrap();
    }
    assert_eq!(h.undo_len(), 3);
    // Weight bound: each entry here weighs 1 + clips of the changed track (2), the newest entry
    // always stays.
    let mut h = History::new(HistoryLimits {
        max_entries: 100,
        max_weight: 7,
    });
    for i in 0..10 {
        h.apply(
            &mut f.project,
            opacity(f.b, 0.5 + f64::from(i) / 40.0),
            None,
        )
        .unwrap();
    }
    assert!(h.undo_len() >= 1 && h.undo_len() <= 3, "{}", h.undo_len());
    let mut tiny = History::new(HistoryLimits {
        max_entries: 100,
        max_weight: 0,
    });
    tiny.apply(&mut f.project, opacity(f.a, 0.11), None)
        .unwrap();
    assert_eq!(tiny.undo_len(), 1);
    h.clear();
    assert!(!h.can_undo() && !h.can_redo());
}

#[test]
fn undo_failure_keeps_the_entry() {
    let mut f = fixture();
    let mut h = History::default();
    h.apply(
        &mut f.project,
        Operation::DeleteClip {
            clip: f.a,
            ripple: false,
        },
        None,
    )
    .unwrap();
    // Undo against a project that lacks the media the restored clip needs.
    let mut elsewhere = f.project.clone();
    elsewhere.assets.clear();
    elsewhere.timeline.main.clips.clear();
    let err = h.undo(&mut elsewhere).unwrap_err();
    assert!(matches!(err, OpError::Project(_)), "{err:?}");
    assert_eq!(h.undo_len(), 1, "the entry is kept");
    h.undo(&mut f.project).unwrap();
    // Redo failure keeps its entry as well.
    let mut h2 = History::default();
    let mut p = fixture().project;
    let a = fixture().a;
    h2.apply(&mut p, opacity(a, 0.5), None).unwrap();
    h2.undo(&mut p).unwrap();
    let mut other = fixture().project;
    other.timeline.main.clips.clear();
    other.assets.clear();
    assert!(h2.redo(&mut other).is_err());
    assert_eq!(h2.redo_len(), 1);
}
