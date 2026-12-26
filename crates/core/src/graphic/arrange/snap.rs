//! Catching on edges, middles, equal gaps and the safe area while something is dragged.

use serde::Serialize;

use super::{Area, Arranger};
use crate::graphic::layout::SAFE_MARGIN;
use crate::project::Id;

/// A line that shows what something caught on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Guide {
    pub from: [f64; 2],
    pub to: [f64; 2],
}

/// A place on one axis to catch on, and how far the line for it goes on the other.
struct Catch {
    at: f64,
    from: f64,
    to: f64,
}

/// One way to catch: how far to go, and what to show for it.
struct Found {
    by: f64,
    guides: Vec<Guide>,
}

fn point(axis: usize, along: f64, across: f64) -> [f64; 2] {
    match axis {
        0 => [along, across],
        _ => [across, along],
    }
}

impl Arranger<'_> {
    /// How far to move an area so that it catches on something within `reach`, with the lines to
    /// show. `sides` says which of its lines count on each axis: the first edge, the middle, the
    /// last edge. `moving` do not count as something to catch on.
    pub fn snap(
        &self,
        area: Area,
        sides: [[bool; 3]; 2],
        moving: &[Id],
        reach: f64,
    ) -> ([f64; 2], Vec<Guide>) {
        let parents: Vec<Option<Id>> = moving
            .iter()
            .filter_map(|id| self.spot(*id))
            .map(|spot| spot.parent)
            .collect();
        let others: Vec<Area> = self
            .spots
            .iter()
            .filter(|spot| parents.contains(&spot.parent) && !moving.contains(&spot.node.id))
            .map(|spot| spot.area())
            .collect();
        let found = [0, 1].map(|axis| {
            let line = self.catch_line(area, sides[axis], &others, axis, reach);
            // Gaps are for whole things that move.
            let whole = sides[axis].iter().all(|side| *side);
            let gap = whole
                .then(|| catch_gap(area, &others, axis, reach))
                .flatten();
            match (line, gap) {
                (Some(line), Some(gap)) if gap.by.abs() < line.by.abs() - 1e-6 => Some(gap),
                (Some(line), _) => Some(line),
                (None, gap) => gap,
            }
        });
        let by = [0, 1].map(|axis| found[axis].as_ref().map_or(0.0, |found| found.by));
        let mut guides = Vec::new();
        for (axis, found) in found.into_iter().enumerate() {
            for mut guide in found.into_iter().flat_map(|found| found.guides) {
                // The other axis may have caught as well, and the lines go with it.
                let across = 1 - axis;
                let moved = area.moved(by);
                let whole = guide.from[axis] == guide.to[axis];
                if whole {
                    guide.from[across] = guide.from[across].min(moved.from[across]);
                    guide.to[across] = guide.to[across].max(moved.to[across]);
                }
                guides.push(guide);
            }
        }
        (by, guides)
    }

    fn catch_line(
        &self,
        area: Area,
        sides: [bool; 3],
        others: &[Area],
        axis: usize,
        reach: f64,
    ) -> Option<Found> {
        let across = 1 - axis;
        let (long, wide) = (self.frame[axis], self.frame[across]);
        let margin = long * SAFE_MARGIN;
        let frame = [0.0, margin, long / 2.0, long - margin, long];
        let frame = frame.into_iter().map(|at| Catch {
            at,
            from: 0.0,
            to: wide,
        });
        let others = others.iter().flat_map(|other| {
            let lines = [other.from[axis], other.middle()[axis], other.to[axis]];
            lines.map(|at| Catch {
                at,
                from: other.from[across],
                to: other.to[across],
            })
        });
        let ruled = self.ruled.lines[axis].iter().map(|at| Catch {
            at: *at,
            from: 0.0,
            to: wide,
        });
        let own = [area.from[axis], area.middle()[axis], area.to[axis]];
        let own: Vec<f64> = (0..3).filter(|i| sides[*i]).map(|i| own[i]).collect();
        let near = others.chain(frame).chain(ruled).filter_map(|catch| {
            let ways = own.iter().map(|line| catch.at - line);
            let by = ways.min_by(|a, b| a.abs().total_cmp(&b.abs()))?;
            (by.abs() <= reach).then_some((by, catch))
        });
        let nearest = near.min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        let Some((by, catch)) = nearest else {
            // The grid can be seen already.
            let grid = self.ruled.grid;
            let ways = own.iter().map(|line| (line / grid).round() * grid - line);
            let by = ways.filter(|_| grid > 0.0);
            let by = by.min_by(|a, b| a.abs().total_cmp(&b.abs()))?;
            let guides = Vec::new();
            return (by.abs() <= reach).then_some(Found { by, guides });
        };
        let guide = Guide {
            from: point(axis, catch.at, catch.from),
            to: point(axis, catch.at, catch.to),
        };
        Some(Found {
            by,
            guides: vec![guide],
        })
    }
}

/// The same gap as between two neighbours, before or after them, or the same on both sides.
fn catch_gap(area: Area, others: &[Area], axis: usize, reach: f64) -> Option<Found> {
    let across = 1 - axis;
    let beside = |other: &&Area| {
        other.from[across] < area.to[across] && other.to[across] > area.from[across]
    };
    let mut row: Vec<&Area> = others.iter().filter(beside).collect();
    row.sort_by(|a, b| a.from[axis].total_cmp(&b.from[axis]));
    let (from, to) = (area.from[axis], area.to[axis]);
    let middle = area.middle()[across];
    let show = |a: f64, b: f64| Guide {
        from: point(axis, a, middle),
        to: point(axis, b, middle),
    };
    let mut best: Option<Found> = None;
    let mut offer = |by: f64, guides: [Guide; 2]| {
        let better = best.as_ref().is_none_or(|best| by.abs() < best.by.abs());
        if by.abs() <= reach && better {
            best = Some(Found {
                by,
                guides: guides.to_vec(),
            });
        }
    };
    for pair in row.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let gap = b.from[axis] - a.to[axis];
        if gap <= 0.0 {
            continue;
        }
        let known = show(a.to[axis], b.from[axis]);
        let after = b.to[axis] + gap;
        offer(after - from, [known, show(b.to[axis], after)]);
        let before = a.from[axis] - gap;
        offer(before - to, [known, show(before, a.from[axis])]);
        let left = (gap - (to - from)) / 2.0;
        if left >= 0.0 {
            let start = a.to[axis] + left;
            offer(
                start - from,
                [
                    show(a.to[axis], start),
                    show(b.from[axis] - left, b.from[axis]),
                ],
            );
        }
    }
    best
}
