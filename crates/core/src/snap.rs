//! Snapping: pull a time (or a dragged clip's edges) to nearby clip edges, markers and the
//! playhead. Pure and tolerance-bounded, so the timeline UI and tests share one rule.

use crate::project::{Id, Timeline};
use crate::time::Ticks;

/// Every clip edge on every track, plus zero, skipping clips in `exclude`; sorted, deduplicated.
pub fn edge_targets(timeline: &Timeline, exclude: &[Id]) -> Vec<Ticks> {
    let mut edges = vec![Ticks::ZERO];
    for (track, _) in timeline.tracks() {
        for clip in track.clips.iter().filter(|c| !exclude.contains(&c.id)) {
            edges.push(clip.start);
            if let Ok(end) = clip.end() {
                edges.push(end);
            }
        }
    }
    edges.sort();
    edges.dedup();
    edges
}

/// The nearest target within `tolerance` of `t` (ties go to the earlier one; a negative tolerance snaps nothing). Targets are the
/// timeline's clip edges (except those of clips in `exclude`) plus `extra` (markers, playhead).
pub fn snap(
    timeline: &Timeline,
    t: Ticks,
    tolerance: Ticks,
    extra: &[Ticks],
    exclude: &[Id],
) -> Option<Ticks> {
    let edges = edge_targets(timeline, exclude);
    nearest(edges.iter().chain(extra).copied(), t, tolerance)
}

/// The signed shift that snaps either edge of a span `[start, start + duration)` to a target
/// within `tolerance`; the smaller shift wins, ties prefer the start edge then the earlier shift.
pub fn snap_span(
    timeline: &Timeline,
    start: Ticks,
    duration: Ticks,
    tolerance: Ticks,
    extra: &[Ticks],
    exclude: &[Id],
) -> Option<Ticks> {
    let end = start.checked_add(duration).ok()?;
    let head = snap(timeline, start, tolerance, extra, exclude).map(|t| t.0 - start.0);
    let tail = snap(timeline, end, tolerance, extra, exclude).map(|t| t.0 - end.0);
    match (head, tail) {
        (Some(a), Some(b)) => Some(Ticks(if b.abs() < a.abs() { b } else { a })),
        (a, b) => a.or(b).map(Ticks),
    }
}

fn nearest(targets: impl Iterator<Item = Ticks>, t: Ticks, tolerance: Ticks) -> Option<Ticks> {
    if tolerance < Ticks::ZERO {
        return None;
    }
    let mut best: Option<(i64, Ticks)> = None;
    for target in targets {
        let distance = (i128::from(target.0) - i128::from(t.0)).unsigned_abs();
        if distance > u128::from(tolerance.0.unsigned_abs()) {
            continue;
        }
        let distance = distance as i64;
        let better = match best {
            None => true,
            Some((d, b)) => distance < d || (distance == d && target < b),
        };
        if better {
            best = Some((distance, target));
        }
    }
    best.map(|(_, target)| target)
}
