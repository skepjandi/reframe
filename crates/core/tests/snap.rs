#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use reframe_core::Ticks;
use reframe_core::snap::{edge_targets, snap, snap_span};

#[test]
fn edge_targets_are_sorted_unique_and_skip_excluded_clips() {
    let f = fixture();
    let edges = edge_targets(&f.project.timeline, &[]);
    assert_eq!(edges, vec![secs(0), secs(10), secs(20)]);
    let without_b = edge_targets(&f.project.timeline, &[f.b]);
    assert_eq!(without_b, vec![secs(0), secs(10)]);
    let none = edge_targets(&reframe_core::Project::untitled().timeline, &[]);
    assert_eq!(none, vec![Ticks::ZERO]);
}

#[test]
fn snap_picks_the_nearest_target_within_tolerance() {
    let f = fixture();
    let tl = &f.project.timeline;
    let tol = Ticks(SEC / 10);
    assert_eq!(snap(tl, Ticks(10 * SEC + 5), tol, &[], &[]), Some(secs(10)));
    assert_eq!(
        snap(tl, Ticks(10 * SEC - SEC / 10), tol, &[], &[]),
        Some(secs(10)),
        "boundary is inclusive"
    );
    assert_eq!(
        snap(tl, Ticks(10 * SEC - SEC / 10 - 1), tol, &[], &[]),
        None
    );
    assert_eq!(snap(tl, secs(5), tol, &[], &[]), None);
    // Extra targets (markers, playhead) take part; the closest wins, ties go earlier.
    let extra = [
        Ticks(5 * SEC + 3),
        Ticks(5 * SEC - 3),
        Ticks(5 * SEC + 1000),
    ];
    assert_eq!(
        snap(tl, secs(5), tol, &extra, &[]),
        Some(Ticks(5 * SEC - 3))
    );
    assert_eq!(
        snap(tl, Ticks(5 * SEC + 1), tol, &extra, &[]),
        Some(Ticks(5 * SEC + 3))
    );
    // Excluded clips' own edges are ignored (a dragged clip does not snap to itself).
    assert_eq!(snap(tl, Ticks(20 * SEC + 1), tol, &[], &[f.b]), None);
    // Zero and negative tolerance snap only exact hits.
    assert_eq!(snap(tl, secs(10), Ticks::ZERO, &[], &[]), Some(secs(10)));
    assert_eq!(snap(tl, Ticks(10 * SEC + 1), Ticks::ZERO, &[], &[]), None);
    assert_eq!(snap(tl, secs(10), Ticks(-5), &[], &[]), None);
    // Extreme times do not overflow.
    assert_eq!(
        snap(
            tl,
            Ticks(i64::MIN),
            Ticks(i64::MAX),
            &[Ticks(i64::MAX)],
            &[]
        ),
        None
    );
    assert_eq!(
        snap(
            tl,
            Ticks(i64::MAX),
            Ticks(i64::MAX),
            &[Ticks(i64::MAX)],
            &[]
        ),
        Some(Ticks(i64::MAX))
    );
    assert_eq!(snap(tl, Ticks(i64::MAX), Ticks(5), &[], &[]), None);
}

#[test]
fn snap_span_aligns_either_edge() {
    let f = fixture();
    let tl = &f.project.timeline;
    let tol = Ticks(SEC / 2);
    // Dragged clip [20.2, 23.2) snaps its start to 20.
    assert_eq!(
        snap_span(tl, Ticks(20 * SEC + SEC / 5), secs(3), tol, &[], &[]),
        Some(Ticks(-(SEC / 5)))
    );
    // Its end snaps to a marker at 25 (the start has nothing nearby).
    assert_eq!(
        snap_span(tl, Ticks(22 * SEC + 10), secs(3), tol, &[secs(25)], &[]),
        Some(Ticks(-10))
    );
    // Both edges near a target: the smaller shift wins (start -3 beats end -5; end -2 beats start -5).
    assert_eq!(
        snap_span(tl, Ticks(10 * SEC + 3), Ticks(10 * SEC + 2), tol, &[], &[]),
        Some(Ticks(-3))
    );
    assert_eq!(
        snap_span(tl, Ticks(10 * SEC + 5), Ticks(10 * SEC - 3), tol, &[], &[]),
        Some(Ticks(-2))
    );
    // Equal shifts prefer the start edge (and are equal anyway).
    assert_eq!(
        snap_span(tl, Ticks(10 * SEC + 3), secs(10), tol, &[], &[]),
        Some(Ticks(-3))
    );
    assert_eq!(snap_span(tl, secs(40), secs(1), Ticks(10), &[], &[]), None);
    assert_eq!(
        snap_span(tl, Ticks(i64::MAX), Ticks(5), Ticks(10), &[], &[]),
        None,
        "overflowing span"
    );
}
