use reframe_core::{TICKS_PER_SECOND, Ticks};

/// A half-open span `[start, end)` on the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRange {
    pub start: Ticks,
    pub end: Ticks,
}

impl TimeRange {
    pub fn new(start: Ticks, end: Ticks) -> TimeRange {
        TimeRange { start, end }
    }

    pub fn duration(self) -> Ticks {
        Ticks((self.end.0 - self.start.0).max(0))
    }

    pub fn contains(self, t: Ticks) -> bool {
        t >= self.start && t < self.end
    }

    pub fn overlaps(self, other: TimeRange) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Length of the overlap with `other`.
    pub fn overlap(self, other: TimeRange) -> Ticks {
        Ticks((self.end.min(other.end).0 - self.start.max(other.start).0).max(0))
    }
}

/// Seconds to ticks, rounded to the nearest tick and saturating; NaN maps to zero.
pub fn secs_to_ticks(secs: f64) -> Ticks {
    if secs.is_nan() {
        return Ticks::ZERO;
    }
    Ticks((secs * TICKS_PER_SECOND as f64).round() as i64)
}

pub fn ticks_to_secs(t: Ticks) -> f64 {
    t.as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_arithmetic() {
        let a = TimeRange::new(Ticks(10), Ticks(20));
        let b = TimeRange::new(Ticks(15), Ticks(30));
        let c = TimeRange::new(Ticks(20), Ticks(30));
        assert_eq!(a.duration(), Ticks(10));
        assert_eq!(TimeRange::new(Ticks(5), Ticks(1)).duration(), Ticks(0));
        assert!(a.contains(Ticks(10)) && !a.contains(Ticks(20)));
        assert!(a.overlaps(b) && !a.overlaps(c));
        assert_eq!(a.overlap(b), Ticks(5));
        assert_eq!(a.overlap(c), Ticks(0));
    }

    #[test]
    fn seconds_round_trip_and_edges() {
        assert_eq!(secs_to_ticks(1.0), Ticks(TICKS_PER_SECOND));
        assert_eq!(secs_to_ticks(f64::NAN), Ticks::ZERO);
        assert_eq!(secs_to_ticks(f64::INFINITY), Ticks(i64::MAX));
        assert_eq!(secs_to_ticks(f64::NEG_INFINITY), Ticks(i64::MIN));
        assert!((ticks_to_secs(secs_to_ticks(0.123456)) - 0.123456).abs() < 1e-9);
    }
}
