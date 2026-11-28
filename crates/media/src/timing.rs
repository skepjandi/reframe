//! Stream timestamps (`pts` in a rational time base) to and from [`Ticks`], and frame-index
//! math. All integer; `i128` intermediates so nothing overflows.

use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};

use crate::error::{MediaError, Result};

/// A stream's rational time base, `num/den` seconds per unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeBase {
    pub num: i32,
    pub den: i32,
}

impl TimeBase {
    pub fn new(num: i32, den: i32) -> Result<TimeBase> {
        if num <= 0 || den <= 0 {
            return Err(MediaError::InvalidArgument(format!(
                "time base {num}/{den} must be positive"
            )));
        }
        Ok(TimeBase { num, den })
    }

    /// `pts` in this base as the nearest tick.
    pub fn to_ticks(self, pts: i64) -> Result<Ticks> {
        let numerator = i128::from(pts) * i128::from(self.num) * i128::from(TICKS_PER_SECOND);
        let den = i128::from(self.den);
        let rounded = round_div(numerator, den);
        i64::try_from(rounded)
            .map(Ticks)
            .map_err(|_| MediaError::Time(reframe_core::time::TimeError::Overflow))
    }

    /// The `pts` nearest to `ticks`: frame boundaries that fall between two units of a coarse
    /// time base (1/1000 for Matroska) land on the unit the muxer rounded them to.
    pub fn round_pts(self, ticks: Ticks) -> Result<i64> {
        let numerator = i128::from(ticks.0) * i128::from(self.den);
        let den = i128::from(self.num) * i128::from(TICKS_PER_SECOND);
        let rounded = numerator.div_euclid(den) + i128::from(numerator.rem_euclid(den) * 2 >= den);
        i64::try_from(rounded)
            .map_err(|_| MediaError::Time(reframe_core::time::TimeError::Overflow))
    }

    /// The last `pts` at or before `ticks`.
    pub fn floor_pts(self, ticks: Ticks) -> Result<i64> {
        let numerator = i128::from(ticks.0) * i128::from(self.den);
        let den = i128::from(self.num) * i128::from(TICKS_PER_SECOND);
        i64::try_from(numerator.div_euclid(den))
            .map_err(|_| MediaError::Time(reframe_core::time::TimeError::Overflow))
    }
}

/// Division rounding half away from zero.
fn round_div(numerator: i128, den: i128) -> i128 {
    let half = den / 2;
    if numerator >= 0 {
        (numerator + half) / den
    } else {
        (numerator - half) / den
    }
}

/// The index of the frame at `time`.
pub fn frame_index_at(rate: FrameRate, time: Ticks) -> i64 {
    rate.frame_index(time)
}

/// Number of whole frames needed to cover `duration` (the export's `N`).
pub fn frames_covering(rate: FrameRate, duration: Ticks) -> i64 {
    let per = rate.ticks_per_frame().0;
    if duration.0 <= 0 {
        return 0;
    }
    (duration.0 + per - 1) / per
}

/// A frame rate from FFmpeg's rational, `None` when it is zero, negative or not a whole number
/// of ticks (variable-rate streams report 0/0).
pub fn frame_rate_from(num: i32, den: i32) -> Option<FrameRate> {
    let (num, den) = (u32::try_from(num).ok()?, u32::try_from(den).ok()?);
    FrameRate::new(num, den).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn exact_bases_convert_exactly() {
        let ms = TimeBase::new(1, 1000).unwrap();
        assert_eq!(ms.to_ticks(1).unwrap(), Ticks(705_600));
        let ntsc = TimeBase::new(1001, 30_000).unwrap();
        assert_eq!(ntsc.to_ticks(1).unwrap(), Ticks(23_543_520));
        assert_eq!(
            TimeBase::new(1, 90_000).unwrap().to_ticks(90_000).unwrap(),
            Ticks(TICKS_PER_SECOND)
        );
        assert_eq!(ms.to_ticks(-1).unwrap(), Ticks(-705_600));
    }

    #[test]
    fn inexact_bases_round_to_nearest() {
        let tb = TimeBase::new(1, 15_360).unwrap();
        assert_eq!(tb.to_ticks(1).unwrap(), Ticks(45_938));
        assert_eq!(tb.to_ticks(-1).unwrap(), Ticks(-45_938));
    }

    #[test]
    fn floor_pts_rounds_down() {
        let ms = TimeBase::new(1, 1000).unwrap();
        assert_eq!(ms.floor_pts(Ticks(705_600 * 3 + 5)).unwrap(), 3);
        assert_eq!(ms.floor_pts(Ticks(-1)).unwrap(), -1);
        assert_eq!(ms.floor_pts(Ticks::ZERO).unwrap(), 0);
    }

    #[test]
    fn bad_bases_and_overflow_are_errors() {
        assert!(TimeBase::new(0, 1).is_err());
        assert!(TimeBase::new(1, 0).is_err());
        assert!(TimeBase::new(-1, 1).is_err());
        let huge = TimeBase::new(i32::MAX, 1).unwrap();
        assert!(matches!(huge.to_ticks(i64::MAX), Err(MediaError::Time(_))));
        assert!(matches!(
            TimeBase::new(1, i32::MAX)
                .unwrap()
                .floor_pts(Ticks(i64::MAX)),
            Err(MediaError::Time(_))
        ));
    }

    #[test]
    fn frames_covering_rounds_up() {
        let r = FrameRate::FPS_30;
        let per = r.ticks_per_frame().0;
        assert_eq!(frames_covering(r, Ticks(0)), 0);
        assert_eq!(frames_covering(r, Ticks(-5)), 0);
        assert_eq!(frames_covering(r, Ticks(1)), 1);
        assert_eq!(frames_covering(r, Ticks(per)), 1);
        assert_eq!(frames_covering(r, Ticks(per + 1)), 2);
        assert_eq!(frame_index_at(r, Ticks(per * 7 + 3)), 7);
    }

    #[test]
    fn frame_rates_from_rationals() {
        assert_eq!(
            frame_rate_from(30_000, 1001),
            Some(FrameRate::new(30_000, 1001).unwrap())
        );
        assert_eq!(frame_rate_from(0, 0), None);
        assert_eq!(frame_rate_from(-30, 1), None);
        assert_eq!(frame_rate_from(30, -1), None);
        assert_eq!(frame_rate_from(11, 1), None);
    }

    proptest! {
        #[test]
        fn pts_ticks_round_trip_for_exact_bases(pts in -1_000_000_000i64..1_000_000_000, which in 0usize..6) {
            let bases = [(1, 1000), (1, 90_000), (1001, 30_000), (1, 48_000), (1, 44_100), (1, 12_800)];
            let (n, d) = bases[which];
            let tb = TimeBase::new(n, d).unwrap();
            let ticks = tb.to_ticks(pts).unwrap();
            prop_assert_eq!(tb.floor_pts(ticks).unwrap(), pts);
        }

        #[test]
        fn to_ticks_is_monotonic(a in -1_000_000i64..1_000_000, b in -1_000_000i64..1_000_000, n in 1i32..5000, d in 1i32..200_000) {
            let tb = TimeBase::new(n, d).unwrap();
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(tb.to_ticks(lo).unwrap() <= tb.to_ticks(hi).unwrap());
        }

        #[test]
        fn floor_pts_never_exceeds_the_time(t in -1_000_000_000_000i64..1_000_000_000_000, n in 1i32..5000, d in 1i32..200_000) {
            let tb = TimeBase::new(n, d).unwrap();
            let pts = tb.floor_pts(Ticks(t)).unwrap();
            let back = i128::from(pts) * i128::from(n) * i128::from(TICKS_PER_SECOND);
            let at = i128::from(t) * i128::from(d);
            prop_assert!(back <= at);
            prop_assert!(at - back < i128::from(n) * i128::from(TICKS_PER_SECOND));
        }

        #[test]
        fn frame_index_and_start_agree(idx in 0i64..10_000_000, which in 0usize..4) {
            let rates = [FrameRate::FPS_24, FrameRate::FPS_25, FrameRate::FPS_30, FrameRate::new(30_000, 1001).unwrap()];
            let r = rates[which];
            let start = r.frame_start(idx).unwrap();
            prop_assert_eq!(frame_index_at(r, start), idx);
            prop_assert_eq!(frame_index_at(r, Ticks(start.0 + r.ticks_per_frame().0 - 1)), idx);
            prop_assert_eq!(frames_covering(r, start), idx);
        }
    }
}
