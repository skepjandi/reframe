//! A line for text to stand on.

use std::sync::Arc;

/// Points joined by straight pieces, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    points: Vec<[f32; 2]>,
    /// How far along each point is.
    distances: Vec<f32>,
    closed: bool,
}

/// The line a text follows, and how far it is moved along it, in parts of its length.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPath {
    pub line: Arc<Line>,
    pub offset: f32,
}

impl Line {
    /// `None` without two different points.
    pub fn new(mut points: Vec<[f32; 2]>, closed: bool) -> Option<Line> {
        points.retain(|p| p.iter().all(|v| v.is_finite()));
        points.dedup();
        if closed && points.first() != points.last() {
            points.extend(points.first().copied());
        }
        if points.len() < 2 {
            return None;
        }
        let mut sum = 0.0;
        let mut distances = vec![0.0];
        for pair in points.windows(2) {
            sum += (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
            distances.push(sum);
        }
        Some(Line {
            points,
            distances,
            closed,
        })
    }

    pub fn length(&self) -> f32 {
        self.distances.last().copied().unwrap_or(0.0)
    }

    /// Left, top, right and bottom.
    pub fn bounds(&self) -> [f32; 4] {
        let first = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        self.points.iter().fold(first, |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        })
    }

    /// The point at this distance, and the direction there in clockwise degrees. A closed line goes
    /// round and round, an open one straight on past its ends.
    pub fn at(&self, distance: f32) -> ((f32, f32), f32) {
        let distance = match self.closed {
            true => distance.rem_euclid(self.length().max(f32::MIN_POSITIVE)),
            false => distance,
        };
        let after = self.distances.partition_point(|d| *d <= distance);
        let side = after.saturating_sub(1).min(self.points.len() - 2);
        let (a, b) = (self.points[side], self.points[side + 1]);
        let long = self.distances[side + 1] - self.distances[side];
        let part = (distance - self.distances[side]) / long.max(f32::MIN_POSITIVE);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        (
            (a[0] + dx * part, a[1] + dy * part),
            dy.atan2(dx).to_degrees(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_on_past_its_ends_and_a_ring_round() {
        let points = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let open = Line::new(points.clone(), false).unwrap();
        assert_eq!(open.length(), 30.0);
        assert_eq!(open.at(-5.0), ((-5.0, 0.0), 0.0));
        assert_eq!(open.at(15.0), ((10.0, 5.0), 90.0));
        assert_eq!(open.at(35.0).0, (-5.0, 10.0));
        let ring = Line::new(points, true).unwrap();
        assert_eq!(ring.length(), 40.0);
        assert_eq!(ring.at(45.0), ((5.0, 0.0), 0.0));
        assert_eq!(ring.at(-5.0).0, (0.0, 5.0));
        assert_eq!(Line::new(vec![[1.0, 1.0], [1.0, 1.0]], true), None);
    }
}
