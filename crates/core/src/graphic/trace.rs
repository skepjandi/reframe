//! Outlines as rows of points: to move something along a path, and to turn one shape into another.

use super::path::{Point, Seg};

/// Straight pieces per curve.
const PIECES: u32 = 16;
/// Starting points tried when two closed outlines are matched, and the points compared for each.
const STARTS: usize = 64;
const PROBES: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Without the first point repeated at the end when it is closed.
    pub points: Vec<Point>,
    pub closed: bool,
}

impl Line {
    pub(super) fn closed(points: Vec<Point>) -> Line {
        Line {
            points,
            closed: true,
        }
    }

    fn corner(&self, index: usize) -> Point {
        self.points[index % self.points.len()]
    }

    fn sides(&self) -> usize {
        match self.closed {
            true => self.points.len(),
            false => self.points.len() - 1,
        }
    }

    /// How far along each corner is, ending with the whole length.
    fn distances(&self) -> Vec<f64> {
        let mut sum = 0.0;
        let mut distances = vec![0.0];
        for i in 0..self.sides() {
            let (a, b) = (self.corner(i), self.corner(i + 1));
            sum += (b[0] - a[0]).hypot(b[1] - a[1]);
            distances.push(sum);
        }
        distances
    }

    fn center(&self) -> Point {
        let count = self.points.len() as f64;
        [0, 1].map(|i| self.points.iter().map(|p| p[i]).sum::<f64>() / count)
    }

    /// Twice the area, positive when the points go clockwise on screen.
    fn turn(&self) -> f64 {
        let cross = |i| {
            let (a, b) = (self.corner(i), self.corner(i + 1));
            a[0] * b[1] - b[0] * a[1]
        };
        (0..self.points.len()).map(cross).sum()
    }
}

/// A line with its distances, to look up points on it.
struct Walk<'a> {
    line: &'a Line,
    distances: Vec<f64>,
}

impl<'a> Walk<'a> {
    fn new(line: &'a Line) -> Walk<'a> {
        Walk {
            line,
            distances: line.distances(),
        }
    }

    fn length(&self) -> f64 {
        self.distances.last().copied().unwrap_or_default()
    }

    /// The side at this distance, and how much of it lies before.
    fn side(&self, distance: f64) -> (usize, f64) {
        let sides = self.line.sides();
        let after = self.distances.partition_point(|d| *d <= distance);
        let side = after.saturating_sub(1).min(sides.saturating_sub(1));
        let Some(&[from, to]) = self.distances.get(side..side + 2) else {
            return (0, 0.0);
        };
        let part = if to > from {
            ((distance - from) / (to - from)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (side, part)
    }

    fn at(&self, distance: f64) -> Point {
        let (side, part) = self.side(distance);
        mix(self.line.corner(side), self.line.corner(side + 1), part)
    }

    /// The point `fraction` of the way round, from 0 to 1 and on from there for closed lines.
    fn part(&self, fraction: f64) -> Point {
        let fraction = match self.line.closed && fraction > 1.0 {
            true => fraction - 1.0,
            false => fraction,
        };
        self.at(fraction * self.length())
    }
}

fn mix(a: Point, b: Point, part: f64) -> Point {
    [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]
}

/// The outline with its curves as short straight pieces. Lines of a single point are left out.
pub fn flatten(outline: impl IntoIterator<Item = Seg>) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut open: Vec<Point> = Vec::new();
    let mut finish = |points: &mut Vec<Point>, closed: bool| {
        let mut points = std::mem::take(points);
        points.dedup();
        if closed && points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() > 1 {
            lines.push(Line { points, closed });
        }
    };
    for seg in outline {
        let at = open.last().copied().unwrap_or_default();
        let parts = (1..=PIECES).map(|i| f64::from(i) / f64::from(PIECES));
        match seg {
            Seg::MoveTo(p) => {
                finish(&mut open, false);
                open.push(p);
            }
            Seg::LineTo(p) => open.push(p),
            Seg::QuadTo(c, p) => open.extend(parts.map(|t| super::path::quad_at(at, c, p, t))),
            Seg::CubicTo(c1, c2, p) => {
                open.extend(parts.map(|t| super::path::cubic_at(at, c1, c2, p, t)));
            }
            Seg::Close => {
                let start = open.first().copied();
                finish(&mut open, true);
                open.extend(start);
            }
        }
    }
    finish(&mut open, false);
    lines
}

/// The point `fraction` of the way along all lines one after the other, and the direction there in
/// clockwise degrees from the right.
pub fn along(lines: &[Line], fraction: f64) -> Option<(Point, f64)> {
    let walks: Vec<Walk<'_>> = lines.iter().map(Walk::new).collect();
    let whole: f64 = walks.iter().map(Walk::length).sum();
    let mut left = fraction.clamp(0.0, 1.0) * whole;
    let last = walks.len().checked_sub(1)?;
    for (i, walk) in walks.iter().enumerate() {
        if left <= walk.length() || i == last {
            let (side, part) = walk.side(left);
            let (a, b) = (walk.line.corner(side), walk.line.corner(side + 1));
            let direction = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
            return Some((mix(a, b, part), direction));
        }
        left -= walk.length();
    }
    None
}

/// The shape `amount` of the way from one outline to another. Every corner of both stays a corner.
/// Longer lines are matched first; what has no partner shrinks to its middle or grows from it.
pub fn between(from: &[Line], to: &[Line], amount: f64) -> Vec<Line> {
    if amount <= 0.0 {
        return from.to_vec();
    }
    if amount >= 1.0 {
        return to.to_vec();
    }
    let sorted = |lines: &[Line]| {
        let mut lines: Vec<(Line, f64)> = lines
            .iter()
            .map(|line| (line.clone(), Walk::new(line).length()))
            .collect();
        lines.sort_by(|a, b| b.1.total_cmp(&a.1));
        lines
    };
    let (from, to) = (sorted(from), sorted(to));
    let lone = |line: &Line, size: f64| {
        let center = line.center();
        Line {
            points: line.points.iter().map(|p| mix(center, *p, size)).collect(),
            closed: line.closed,
        }
    };
    (0..from.len().max(to.len()))
        .filter_map(|i| match (from.get(i), to.get(i)) {
            (Some((a, _)), Some((b, _))) => Some(meet(a, b, amount)),
            (Some((a, _)), None) => Some(lone(a, 1.0 - amount)),
            (None, Some((b, _))) => Some(lone(b, amount)),
            (None, None) => None,
        })
        .collect()
}

fn meet(a: &Line, b: &Line, amount: f64) -> Line {
    let mut b = b.clone();
    let closed = a.closed && b.closed;
    if closed && a.turn() * b.turn() < 0.0 {
        b.points.reverse();
    }
    let (from, to) = (Walk::new(a), Walk::new(&b));
    let fractions = |walk: &Walk<'_>| -> Vec<f64> {
        let length = walk.length();
        let count = walk.line.points.len();
        let corners = walk.distances.iter().take(count);
        corners.map(|d| d / length.max(f64::MIN_POSITIVE)).collect()
    };
    let corners = fractions(&to);
    let shift = if closed {
        best_start(&from, &to, &corners)
    } else {
        0.0
    };
    let mut marks = fractions(&from);
    marks.extend(corners.iter().map(|c| match *c < shift {
        true => c - shift + 1.0,
        false => c - shift,
    }));
    marks.sort_by(f64::total_cmp);
    marks.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    Line {
        points: marks
            .into_iter()
            .map(|mark| mix(from.part(mark), to.part(mark + shift), amount))
            .collect(),
        closed,
    }
}

/// Where to start on `to` so that its points have the shortest way from those of `from`, both
/// moved to one middle first.
fn best_start(from: &Walk<'_>, to: &Walk<'_>, corners: &[f64]) -> f64 {
    let (a, b) = (from.line.center(), to.line.center());
    let probes: Vec<(f64, Point)> = (0..PROBES)
        .map(|i| i as f64 / PROBES as f64)
        .map(|at| (at, from.part(at)))
        .collect();
    let way = |shift: f64| -> f64 {
        let apart = |(at, p): &(f64, Point)| {
            let q = to.part(at + shift);
            (p[0] - a[0] - q[0] + b[0]).powi(2) + (p[1] - a[1] - q[1] + b[1]).powi(2)
        };
        probes.iter().map(apart).sum()
    };
    let every = corners.len().div_ceil(STARTS).max(1);
    let starts = corners
        .iter()
        .step_by(every)
        .map(|start| (*start, way(*start)));
    starts
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .map_or(0.0, |(start, _)| start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphic::path::Path;

    fn lines(data: &str) -> Vec<Line> {
        flatten(Path::parse(data).unwrap().segments().iter().copied())
    }

    fn near(a: Point, b: Point) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
    }

    #[test]
    fn a_path_is_walked_by_its_length() {
        let path = lines("M0 0 H30 V10 M100 100 H140");
        assert_eq!(along(&path, 0.0).unwrap(), ([0.0, 0.0], 0.0));
        let (point, direction) = along(&path, 35.0 / 80.0).unwrap();
        assert!(near(point, [30.0, 5.0]) && (direction - 90.0).abs() < 1e-9);
        assert!(near(along(&path, 0.75).unwrap().0, [120.0, 100.0]));
        assert!(near(along(&path, 1.0).unwrap().0, [140.0, 100.0]));
        assert!(near(along(&path, 9.0).unwrap().0, [140.0, 100.0]));
        assert_eq!(along(&[], 0.5), None);
        let round = lines("M0 0 H10 V10 H0 Z");
        assert!(near(along(&round, 1.0).unwrap().0, [0.0, 0.0]));
    }

    #[test]
    fn a_line_without_a_way_has_no_outline() {
        assert!(lines("M5 5").is_empty());
        assert!(lines("M5 5 Z").is_empty());
        assert!(lines("M5 5 L5 5 Z").is_empty());
    }

    #[test]
    fn halfway_between_two_squares_is_a_square() {
        // The second starts at another corner and goes the other way round.
        let small = lines("M0 0 H10 V10 H0 Z");
        let large = lines("M30 30 V0 H0 V30 Z");
        let half = between(&small, &large, 0.5);
        assert_eq!(half.len(), 1);
        assert_eq!(half[0].points.len(), 4);
        for corner in [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]] {
            assert!(
                half[0].points.iter().any(|p| near(*p, corner)),
                "{corner:?} {half:?}"
            );
        }
        assert_eq!(between(&small, &large, 0.0), small);
        assert_eq!(between(&small, &large, 1.0), large);
    }

    #[test]
    fn corners_of_both_shapes_stay_corners() {
        let square = lines("M0 0 H10 V10 H0 Z");
        let triangle = lines("M5 0 L10 10 L0 10 Z");
        let almost = between(&square, &triangle, 1.0 - 1e-9);
        for corner in [[5.0, 0.0], [10.0, 10.0], [0.0, 10.0]] {
            assert!(
                almost[0].points.iter().any(|p| near(*p, corner)),
                "{corner:?}"
            );
        }
    }

    #[test]
    fn what_has_no_partner_grows_from_its_middle() {
        let one = lines("M0 0 H10 V10 H0 Z");
        let two = lines("M0 0 H10 V10 H0 Z M20 0 H24 V4 H20 Z");
        let half = between(&one, &two, 0.5);
        assert_eq!(half.len(), 2);
        assert!(half[1].points.iter().any(|p| near(*p, [21.0, 1.0])));
        assert!(half[1].points.iter().any(|p| near(*p, [23.0, 3.0])));
    }
}
