//! Clip speed: a constant exact rate or a speed curve, and the [`TimeMap`] that integrates it.
//!
//! A [`SpeedCurve`] gives the playback speed as a function of **clip-relative timeline time**.
//! Between two points the speed follows a cubic Hermite segment whose end tangents are the points'
//! bezier handles (a point without a handle uses the segment's secant, so two handle-less points
//! make a straight ramp). Source time consumed is the integral of speed:
//!
//! * a constant rate is exact (`floor(rate * t)` in `i128` arithmetic);
//! * a linear ramp is exact: `floor((2*d*n0*d1*x + (n1*d0 - n0*d1)*x^2) / (2*d*d0*d1))`;
//! * a segment with handles has an exact total (`d * (v0 + (v1-v0)/2 + (m0-m1)/12)`, floored), and
//!   its interior is evaluated deterministically in `f64` (IEEE operations only) and clamped to
//!   that exact total, so segment boundaries, and therefore clip totals, never drift.
//!
//! Each segment contributes a whole number of ticks, so the integral is monotone and integer.

use serde::{Deserialize, Serialize};

use crate::rational::Rational;
use crate::time::{Ticks, TimeError};

pub const MAX_SPEED_POINTS: usize = 64;
const MAX_DEN: i64 = 10_000;
const MAX_NUM: i64 = 1_000_000;
const MIN_SPEED: f64 = 0.01;
const MAX_SPEED: f64 = 100.0;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpeedError {
    #[error("speed {0} is outside 1/100 to 100 or too precise")]
    BadRate(String),
    #[error("speed curve needs 1 to {MAX_SPEED_POINTS} points")]
    BadPointCount,
    #[error("speed curve point times must be non-negative and strictly increasing")]
    BadPointTimes,
    #[error("speed curve handle {0} is too large or too precise")]
    BadHandle(String),
    #[error("speed curve leaves the 1/100 to 100 range between points")]
    CurveOutOfRange,
    #[error("a speed curve replaces the constant rate; the rate must be 1")]
    RateWithCurve,
    #[error(transparent)]
    Time(#[from] TimeError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SpeedPoint {
    /// Offset on the timeline from the curve origin (clip start plus the clip's curve offset).
    pub time: Ticks,
    pub speed: Rational,
    /// Tangent entering this point, in speed units per whole segment; `None` = secant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_in: Option<Rational>,
    /// Tangent leaving this point, in speed units per whole segment; `None` = secant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_out: Option<Rational>,
}

impl SpeedPoint {
    pub fn new(time: Ticks, speed: Rational) -> SpeedPoint {
        SpeedPoint {
            time,
            speed,
            handle_in: None,
            handle_out: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct SpeedCurve {
    pub points: Vec<SpeedPoint>,
}

fn rate_in_range(rate: Rational) -> bool {
    rate.den() <= MAX_DEN
        && rate.num() <= MAX_NUM
        && rate.to_f64() >= MIN_SPEED - 1e-12
        && rate.to_f64() <= MAX_SPEED + 1e-12
}

fn handle_ok(handle: Rational) -> bool {
    handle.den() <= MAX_DEN && handle.num().abs() <= MAX_NUM
}

#[derive(Debug, Clone)]
struct Hermite {
    a: [f64; 4],
}

impl Hermite {
    fn new(v0: Rational, v1: Rational, m0: Rational, m1: Rational) -> Hermite {
        let (v0, v1, m0, m1) = (v0.to_f64(), v1.to_f64(), m0.to_f64(), m1.to_f64());
        Hermite {
            a: [
                v0,
                m0,
                3.0 * (v1 - v0) - 2.0 * m0 - m1,
                -2.0 * (v1 - v0) + m0 + m1,
            ],
        }
    }

    fn integral(&self, u: f64) -> f64 {
        let [a0, a1, a2, a3] = self.a;
        u * (a0 + u * (a1 / 2.0 + u * (a2 / 3.0 + u * a3 / 4.0)))
    }

    fn speed_range_ok(&self) -> bool {
        let [a0, a1, a2, a3] = self.a;
        let value = |u: f64| a0 + u * (a1 + u * (a2 + u * a3));
        let mut candidates = vec![0.0, 1.0];
        let (qa, qb, qc) = (3.0 * a3, 2.0 * a2, a1);
        if qa.abs() > 1e-12 {
            let disc = qb * qb - 4.0 * qa * qc;
            if disc >= 0.0 {
                let root = disc.sqrt();
                candidates.push((-qb + root) / (2.0 * qa));
                candidates.push((-qb - root) / (2.0 * qa));
            }
        } else if qb.abs() > 1e-12 {
            candidates.push(-qc / qb);
        }
        candidates
            .into_iter()
            .filter(|u| (0.0..=1.0).contains(u))
            .map(value)
            .all(|v| (MIN_SPEED - 1e-9..=MAX_SPEED + 1e-9).contains(&v))
    }
}

impl SpeedCurve {
    pub fn constant(speed: Rational, duration: Ticks) -> SpeedCurve {
        SpeedCurve {
            points: vec![
                SpeedPoint::new(Ticks::ZERO, speed),
                SpeedPoint::new(duration, speed),
            ],
        }
    }

    pub fn validate(&self) -> Result<(), SpeedError> {
        if self.points.is_empty() || self.points.len() > MAX_SPEED_POINTS {
            return Err(SpeedError::BadPointCount);
        }
        if self.points[0].time < Ticks::ZERO
            || self.points.windows(2).any(|w| w[0].time >= w[1].time)
        {
            return Err(SpeedError::BadPointTimes);
        }
        for point in &self.points {
            if !rate_in_range(point.speed) {
                return Err(SpeedError::BadRate(point.speed.to_string()));
            }
            for handle in [point.handle_in, point.handle_out].into_iter().flatten() {
                if !handle_ok(handle) {
                    return Err(SpeedError::BadHandle(handle.to_string()));
                }
            }
        }
        for index in 0..self.points.len() - 1 {
            let (v0, v1, m0, m1) = self.segment_params(index)?;
            if !Hermite::new(v0, v1, m0, m1).speed_range_ok() {
                return Err(SpeedError::CurveOutOfRange);
            }
        }
        Ok(())
    }

    fn segment_params(
        &self,
        index: usize,
    ) -> Result<(Rational, Rational, Rational, Rational), SpeedError> {
        let (a, b) = (&self.points[index], &self.points[index + 1]);
        let secant = b
            .speed
            .checked_sub(a.speed)
            .map_err(|_| SpeedError::CurveOutOfRange)?;
        Ok((
            a.speed,
            b.speed,
            a.handle_out.unwrap_or(secant),
            b.handle_in.unwrap_or(secant),
        ))
    }

    /// The speed at curve time `time`, for display; the integral in [`TimeMap`] is authoritative.
    pub fn speed_at(&self, time: Ticks) -> f64 {
        let first = &self.points[0];
        let Some(last) = self.points.last() else {
            return 1.0;
        };
        if time <= first.time {
            return first.speed.to_f64();
        }
        if time >= last.time {
            return last.speed.to_f64();
        }
        let index = self.points.partition_point(|p| p.time <= time) - 1;
        let Ok((v0, v1, m0, m1)) = self.segment_params(index) else {
            return first.speed.to_f64();
        };
        let (a, b) = (&self.points[index], &self.points[index + 1]);
        let u = (time.0 - a.time.0) as f64 / (b.time.0 - a.time.0) as f64;
        let [a0, a1, a2, a3] = Hermite::new(v0, v1, m0, m1).a;
        a0 + u * (a1 + u * (a2 + u * a3))
    }
}

/// A constant rate or a curve, plus the reverse flag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Speed {
    #[serde(
        default = "Rational::default_one",
        skip_serializing_if = "Rational::is_one"
    )]
    pub rate: Rational,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<SpeedCurve>,
    /// Where the clip's first tick sits on the curve; head trims move this instead of the points.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub curve_offset: Ticks,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero(v: &Ticks) -> bool {
    *v == Ticks::ZERO
}

impl Rational {
    fn default_one() -> Rational {
        Rational::ONE
    }

    fn is_one(&self) -> bool {
        *self == Rational::ONE
    }
}

impl Default for Speed {
    fn default() -> Self {
        Speed {
            rate: Rational::ONE,
            reverse: false,
            curve: None,
            curve_offset: Ticks::ZERO,
        }
    }
}

impl Speed {
    pub fn constant(rate: Rational) -> Speed {
        Speed {
            rate,
            ..Speed::default()
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Speed::default()
    }

    pub fn validate(&self) -> Result<(), SpeedError> {
        if !rate_in_range(self.rate) {
            return Err(SpeedError::BadRate(self.rate.to_string()));
        }
        if let Some(curve) = &self.curve {
            curve.validate()?;
            if self.rate != Rational::ONE {
                return Err(SpeedError::RateWithCurve);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct Segment {
    start: Ticks,
    end: Ticks,
    /// Source ticks consumed from the curve origin to `start`.
    prefix: i64,
    full: i64,
    shape: Shape,
}

#[derive(Debug, Clone)]
enum Shape {
    Linear { v0: Rational, v1: Rational },
    Hermite(Hermite),
}

/// Maps clip-relative timeline time to source time.
#[derive(Debug, Clone)]
pub struct TimeMap {
    rate: Rational,
    reverse: bool,
    trim_in: Ticks,
    curve_offset: Ticks,
    curve: Option<CurveTable>,
    span: Ticks,
}

#[derive(Debug, Clone)]
struct CurveTable {
    first_time: Ticks,
    first_speed: Rational,
    last_speed: Rational,
    last_time: Ticks,
    last_prefix: i64,
    first_prefix: i64,
    segments: Vec<Segment>,
}

fn overflow() -> TimeError {
    TimeError::Overflow
}

fn linear_integral(v0: Rational, v1: Rational, delta: i64, x: i64) -> Result<i64, TimeError> {
    let (n0, d0) = (i128::from(v0.num()), i128::from(v0.den()));
    let (n1, d1) = (i128::from(v1.num()), i128::from(v1.den()));
    let (delta, x) = (i128::from(delta), i128::from(x));
    let first = delta
        .checked_mul(2)
        .and_then(|v| v.checked_mul(n0 * d1))
        .and_then(|v| v.checked_mul(x))
        .ok_or_else(overflow)?;
    let second = (n1 * d0 - n0 * d1)
        .checked_mul(x)
        .and_then(|v| v.checked_mul(x))
        .ok_or_else(overflow)?;
    let numerator = first.checked_add(second).ok_or_else(overflow)?;
    let denominator = delta
        .checked_mul(2)
        .and_then(|v| v.checked_mul(d0 * d1))
        .ok_or_else(overflow)?;
    i64::try_from(numerator.div_euclid(denominator)).map_err(|_| overflow())
}

impl TimeMap {
    /// Build the map for a clip with `trim_in` source offset and `duration` on the timeline.
    pub fn new(speed: &Speed, trim_in: Ticks, duration: Ticks) -> Result<TimeMap, SpeedError> {
        speed.validate()?;
        let curve = match &speed.curve {
            Some(curve) => Some(CurveTable::build(curve)?),
            None => None,
        };
        let mut map = TimeMap {
            rate: speed.rate,
            reverse: speed.reverse,
            trim_in,
            curve_offset: speed.curve_offset,
            curve,
            span: Ticks::ZERO,
        };
        map.span = map.consumed(duration)?;
        trim_in.checked_add(map.span)?;
        Ok(map)
    }

    /// Source ticks the whole clip consumes.
    pub fn source_span(&self) -> Ticks {
        self.span
    }

    /// Source ticks consumed between clip start and clip-relative time `t` (never negative).
    pub fn consumed(&self, t: Ticks) -> Result<Ticks, TimeError> {
        let t = Ticks(t.0.max(0));
        match &self.curve {
            None => self.rate.mul_ticks_floor(t),
            Some(table) => {
                let at = table.integral(self.curve_offset.checked_add(t)?)?;
                let origin = table.integral(self.curve_offset)?;
                Ok(Ticks(at.checked_sub(origin).ok_or_else(overflow)?))
            }
        }
    }

    /// The absolute source time shown at clip-relative time `t`. For a reversed clip `t = 0`
    /// is the end of the consumed region; the frame displayed is the one just before it.
    pub fn source_time(&self, t: Ticks) -> Result<Ticks, TimeError> {
        let consumed = self.consumed(t)?;
        if self.reverse {
            self.trim_in.checked_add(self.span.checked_sub(consumed)?)
        } else {
            self.trim_in.checked_add(consumed)
        }
    }

    /// The smallest clip-relative time that consumes at least `source_span` source ticks: how
    /// long the timeline clip must be to play that much source.
    pub fn timeline_duration(&self, source_span: Ticks) -> Result<Ticks, TimeError> {
        if source_span <= Ticks::ZERO {
            return Ok(Ticks::ZERO);
        }
        if self.curve.is_none() {
            let numerator = i128::from(source_span.0) * i128::from(self.rate.den());
            let denominator = i128::from(self.rate.num());
            let ceil = (numerator + denominator - 1).div_euclid(denominator);
            return i64::try_from(ceil).map(Ticks).map_err(|_| overflow());
        }
        let mut hi = source_span.0.checked_mul(100).ok_or_else(overflow)?.max(1);
        while self.consumed(Ticks(hi))? < source_span {
            hi = hi.checked_mul(2).ok_or_else(overflow)?;
        }
        let mut lo = 0i64;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.consumed(Ticks(mid))? >= source_span {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Ok(Ticks(lo))
    }
}

impl CurveTable {
    fn build(curve: &SpeedCurve) -> Result<CurveTable, SpeedError> {
        let first = &curve.points[0];
        let last = &curve.points[curve.points.len() - 1];
        let first_prefix = first.speed.mul_ticks_floor(first.time)?.0;
        let mut prefix = first_prefix;
        let mut segments = Vec::new();
        for index in 0..curve.points.len() - 1 {
            let (a, b) = (&curve.points[index], &curve.points[index + 1]);
            let (v0, v1, m0, m1) = curve.segment_params(index)?;
            let delta = b.time.0 - a.time.0;
            let secant = v1
                .checked_sub(v0)
                .map_err(|_| SpeedError::CurveOutOfRange)?;
            let linear = m0 == secant && m1 == secant;
            let (shape, full) = if linear {
                (
                    Shape::Linear { v0, v1 },
                    linear_integral(v0, v1, delta, delta)?,
                )
            } else {
                let bad = |_| SpeedError::CurveOutOfRange;
                let one_half = Rational::new(1, 2).map_err(bad)?;
                let one_twelfth = Rational::new(1, 12).map_err(bad)?;
                let twelfth = m0
                    .checked_sub(m1)
                    .and_then(|d| d.checked_mul(one_twelfth))
                    .map_err(bad)?;
                let half = secant
                    .checked_mul(one_half)
                    .and_then(|v| v.checked_add(v0))
                    .and_then(|v| v.checked_add(twelfth))
                    .map_err(bad)?;
                let full = half.mul_ticks_floor(Ticks(delta))?.0;
                let h = Hermite::new(v0, v1, m0, m1);
                (Shape::Hermite(h), full)
            };
            segments.push(Segment {
                start: a.time,
                end: b.time,
                prefix,
                full,
                shape,
            });
            prefix = prefix.checked_add(full).ok_or_else(overflow)?;
        }
        Ok(CurveTable {
            first_time: first.time,
            first_speed: first.speed,
            last_speed: last.speed,
            last_time: last.time,
            last_prefix: prefix,
            first_prefix,
            segments,
        })
    }

    /// Source ticks from curve time zero to curve time `tau` (negative `tau` runs backwards).
    fn integral(&self, tau: Ticks) -> Result<i64, TimeError> {
        if tau <= self.first_time {
            let back = self.first_time.0.checked_sub(tau.0).ok_or_else(overflow)?;
            let ahead = self.first_speed.mul_ticks_floor(Ticks(back))?.0;
            // `first_prefix` is floor(v0 * first_time); stepping back by `back` is symmetric.
            return self.first_prefix.checked_sub(ahead).ok_or_else(overflow);
        }
        if tau >= self.last_time {
            let extra = self
                .last_speed
                .mul_ticks_floor(Ticks(tau.0 - self.last_time.0))?;
            return self.last_prefix.checked_add(extra.0).ok_or_else(overflow);
        }
        let index = self.segments.partition_point(|s| s.end <= tau);
        let segment = &self.segments[index];
        let x = tau.0 - segment.start.0;
        let delta = segment.end.0 - segment.start.0;
        let inside = match &segment.shape {
            Shape::Linear { v0, v1 } => linear_integral(*v0, *v1, delta, x)?,
            Shape::Hermite(h) => {
                let u = x as f64 / delta as f64;
                let value = delta as f64 * h.integral(u);
                (value.floor() as i64).clamp(0, segment.full)
            }
        };
        segment.prefix.checked_add(inside).ok_or_else(overflow)
    }
}

/// Our own speed-curve presets (named after the effects people expect; the data is original).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SpeedPreset {
    Montage,
    Hero,
    Bullet,
    JumpCut,
    FlashIn,
    FlashOut,
}

impl SpeedPreset {
    pub const ALL: [SpeedPreset; 6] = [
        SpeedPreset::Montage,
        SpeedPreset::Hero,
        SpeedPreset::Bullet,
        SpeedPreset::JumpCut,
        SpeedPreset::FlashIn,
        SpeedPreset::FlashOut,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SpeedPreset::Montage => "montage",
            SpeedPreset::Hero => "hero",
            SpeedPreset::Bullet => "bullet",
            SpeedPreset::JumpCut => "jump_cut",
            SpeedPreset::FlashIn => "flash_in",
            SpeedPreset::FlashOut => "flash_out",
        }
    }

    pub fn from_name(name: &str) -> Option<SpeedPreset> {
        SpeedPreset::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The curve stretched so that playing `source` ticks runs through the whole shape once.
    pub fn curve_for_source(self, source: Ticks) -> Result<SpeedCurve, SpeedError> {
        let shape = Speed {
            curve: Some(self.curve(source)?),
            ..Speed::default()
        };
        // Stretching a curve in time scales what it consumes by the same factor.
        let consumed = TimeMap::new(&shape, Ticks::ZERO, source)?.source_span();
        let wide = i128::from(source.0) * i128::from(source.0) / i128::from(consumed.0.max(1));
        self.curve(Ticks(i64::try_from(wide).map_err(|_| overflow())?))
    }

    /// The curve spread over `duration` ticks of timeline.
    pub fn curve(self, duration: Ticks) -> Result<SpeedCurve, SpeedError> {
        let at = |numerator: i64| -> Result<Ticks, TimeError> {
            let wide = i128::from(duration.0) * i128::from(numerator) / 100;
            i64::try_from(wide).map(Ticks).map_err(|_| overflow())
        };
        let speed = |n: i64, d: i64| Rational::new(n, d).map_err(|_| SpeedError::CurveOutOfRange);
        let shape: &[(i64, (i64, i64))] = match self {
            SpeedPreset::Montage => &[(0, (1, 4)), (50, (4, 1)), (100, (1, 4))],
            SpeedPreset::Hero => &[(0, (1, 1)), (40, (1, 2)), (60, (1, 2)), (100, (2, 1))],
            SpeedPreset::Bullet => &[(0, (3, 1)), (40, (1, 10)), (60, (1, 10)), (100, (3, 1))],
            SpeedPreset::JumpCut => &[(0, (1, 1)), (50, (1, 1)), (51, (5, 1)), (100, (5, 1))],
            SpeedPreset::FlashIn => &[(0, (5, 1)), (30, (1, 1)), (100, (1, 1))],
            SpeedPreset::FlashOut => &[(0, (1, 1)), (70, (1, 1)), (100, (5, 1))],
        };
        let mut points = Vec::new();
        for (percent, (n, d)) in shape {
            points.push(SpeedPoint::new(at(*percent)?, speed(*n, *d)?));
        }
        let curve = SpeedCurve { points };
        curve.validate()?;
        Ok(curve)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SEC: i64 = crate::time::TICKS_PER_SECOND;

    fn r(n: i64, d: i64) -> Rational {
        Rational::new(n, d).unwrap()
    }

    fn ramp(from: i64, to: i64, secs: i64) -> Speed {
        Speed {
            curve: Some(SpeedCurve {
                points: vec![
                    SpeedPoint::new(Ticks::ZERO, r(from, 1)),
                    SpeedPoint::new(Ticks(secs * SEC), r(to, 1)),
                ],
            }),
            ..Speed::default()
        }
    }

    #[test]
    fn default_speed_is_identity() {
        let map = TimeMap::new(&Speed::default(), Ticks(1000), Ticks(500)).unwrap();
        assert_eq!(map.source_time(Ticks(0)).unwrap(), Ticks(1000));
        assert_eq!(map.source_time(Ticks(500)).unwrap(), Ticks(1500));
        assert_eq!(map.source_span(), Ticks(500));
        assert!(Speed::default().is_default());
    }

    #[test]
    fn double_speed_halves_the_timeline() {
        let speed = Speed::constant(r(2, 1));
        let map = TimeMap::new(&speed, Ticks::ZERO, Ticks(5 * SEC)).unwrap();
        assert_eq!(map.source_span(), Ticks(10 * SEC));
        assert_eq!(map.source_time(Ticks(SEC)).unwrap(), Ticks(2 * SEC));
        assert_eq!(
            map.timeline_duration(Ticks(10 * SEC)).unwrap(),
            Ticks(5 * SEC)
        );
        assert_eq!(map.timeline_duration(Ticks(0)).unwrap(), Ticks::ZERO);
        assert_eq!(map.timeline_duration(Ticks(7)).unwrap(), Ticks(4));
    }

    #[test]
    fn slow_motion_stretches_the_timeline() {
        let speed = Speed::constant(r(1, 4));
        let map = TimeMap::new(&speed, Ticks::ZERO, Ticks(8 * SEC)).unwrap();
        assert_eq!(map.source_span(), Ticks(2 * SEC));
        assert_eq!(
            map.timeline_duration(Ticks(2 * SEC)).unwrap(),
            Ticks(8 * SEC)
        );
    }

    #[test]
    fn linear_ramp_integrates_exactly() {
        // 1x to 3x over 2 s averages 2x: 4 s of source.
        let map = TimeMap::new(&ramp(1, 3, 2), Ticks::ZERO, Ticks(2 * SEC)).unwrap();
        assert_eq!(map.source_span(), Ticks(4 * SEC));
        // After 1 s the speed is 2x: 1 + 0.5 = 1.5 s consumed.
        assert_eq!(map.consumed(Ticks(SEC)).unwrap(), Ticks(SEC + SEC / 2));
        assert_eq!(
            map.timeline_duration(Ticks(4 * SEC)).unwrap(),
            Ticks(2 * SEC)
        );
        // Past the last point the last speed (3x) holds.
        assert_eq!(map.consumed(Ticks(3 * SEC)).unwrap(), Ticks(7 * SEC));
        // Bisection returns the smallest sufficient time.
        let t = map.timeline_duration(Ticks(SEC)).unwrap();
        assert!(map.consumed(t).unwrap() >= Ticks(SEC));
        assert!(map.consumed(Ticks(t.0 - 1)).unwrap() < Ticks(SEC));
    }

    #[test]
    fn ramp_down_and_holds_before_first_point() {
        let speed = Speed {
            curve: Some(SpeedCurve {
                points: vec![
                    SpeedPoint::new(Ticks(SEC), r(4, 1)),
                    SpeedPoint::new(Ticks(3 * SEC), r(2, 1)),
                ],
            }),
            ..Speed::default()
        };
        let map = TimeMap::new(&speed, Ticks::ZERO, Ticks(4 * SEC)).unwrap();
        // 0..1 s at 4x = 4 s; 1..3 s ramp 4x->2x averages 3x = 6 s; 3..4 s at 2x = 2 s.
        assert_eq!(map.source_span(), Ticks(12 * SEC));
        let shifted = Speed {
            curve_offset: Ticks(SEC),
            ..speed.clone()
        };
        let map = TimeMap::new(&shifted, Ticks::ZERO, Ticks(2 * SEC)).unwrap();
        assert_eq!(map.source_span(), Ticks(6 * SEC));
        let negative = Speed {
            curve_offset: Ticks(-SEC),
            ..speed
        };
        let map = TimeMap::new(&negative, Ticks::ZERO, Ticks(SEC)).unwrap();
        assert_eq!(map.source_span(), Ticks(4 * SEC));
    }

    #[test]
    fn reverse_plays_the_region_backwards() {
        let speed = Speed {
            rate: r(2, 1),
            reverse: true,
            ..Speed::default()
        };
        let map = TimeMap::new(&speed, Ticks(100), Ticks(50)).unwrap();
        assert_eq!(map.source_span(), Ticks(100));
        assert_eq!(map.source_time(Ticks(0)).unwrap(), Ticks(200));
        assert_eq!(map.source_time(Ticks(50)).unwrap(), Ticks(100));
        assert_eq!(map.source_time(Ticks(10)).unwrap(), Ticks(180));
    }

    #[test]
    fn hermite_segment_matches_closed_form_total() {
        // Speed 1 -> 3 with zero tangents (smoothstep): average (v0+v1)/2 = 2.
        let mut curve = SpeedCurve {
            points: vec![
                SpeedPoint::new(Ticks::ZERO, r(1, 1)),
                SpeedPoint::new(Ticks(4 * SEC), r(3, 1)),
            ],
        };
        curve.points[0].handle_out = Some(Rational::ZERO);
        curve.points[1].handle_in = Some(Rational::ZERO);
        let speed = Speed {
            curve: Some(curve.clone()),
            ..Speed::default()
        };
        let map = TimeMap::new(&speed, Ticks::ZERO, Ticks(4 * SEC)).unwrap();
        assert_eq!(map.source_span(), Ticks(8 * SEC));
        // Smoothstep speed: integral to u = 1/2 is 1/2 + 2 * (1/8 - 1/32) = 11/16 of 4 s.
        let mid = map.consumed(Ticks(2 * SEC)).unwrap().0 as f64;
        assert!((mid - 2.75 * SEC as f64).abs() < 4.0);
        assert!((curve.speed_at(Ticks(2 * SEC)) - 2.0).abs() < 1e-9);
        assert_eq!(curve.speed_at(Ticks(-5)), 1.0);
        assert_eq!(curve.speed_at(Ticks(99 * SEC)), 3.0);
        let mut last = Ticks(-1);
        for i in 0..=400 {
            let t = map.consumed(Ticks(i * SEC / 100)).unwrap();
            assert!(t >= last);
            last = t;
        }
        assert_eq!(
            map.timeline_duration(Ticks(8 * SEC)).unwrap(),
            Ticks(4 * SEC)
        );
    }

    #[test]
    fn validation_rejects_bad_speeds() {
        for rate in [
            r(0, 1),
            r(1, 1000),
            r(1000, 1),
            r(1, 20_000),
            r(2_000_000, 1),
        ] {
            assert!(matches!(
                Speed::constant(rate).validate(),
                Err(SpeedError::BadRate(_))
            ));
        }
        let mut curved = ramp(1, 2, 1);
        curved.rate = r(2, 1);
        assert_eq!(curved.validate(), Err(SpeedError::RateWithCurve));

        let bad_curves = [
            (SpeedCurve { points: vec![] }, SpeedError::BadPointCount),
            (
                SpeedCurve {
                    points: (0..=MAX_SPEED_POINTS as i64)
                        .map(|i| SpeedPoint::new(Ticks(i), r(1, 1)))
                        .collect(),
                },
                SpeedError::BadPointCount,
            ),
            (
                SpeedCurve {
                    points: vec![SpeedPoint::new(Ticks(-1), r(1, 1))],
                },
                SpeedError::BadPointTimes,
            ),
            (
                SpeedCurve {
                    points: vec![
                        SpeedPoint::new(Ticks(5), r(1, 1)),
                        SpeedPoint::new(Ticks(5), r(1, 1)),
                    ],
                },
                SpeedError::BadPointTimes,
            ),
        ];
        for (curve, expected) in bad_curves {
            assert_eq!(curve.validate(), Err(expected));
        }
        let mut huge_handle = ramp(1, 2, 1).curve.unwrap();
        huge_handle.points[0].handle_out = Some(r(5_000_000, 1));
        assert!(matches!(
            huge_handle.validate(),
            Err(SpeedError::BadHandle(_))
        ));
        let mut bad_speed = ramp(1, 2, 1).curve.unwrap();
        bad_speed.points[1].speed = r(500, 1);
        assert!(matches!(bad_speed.validate(), Err(SpeedError::BadRate(_))));
        let mut dips = ramp(1, 1, 1).curve.unwrap();
        dips.points[0].handle_out = Some(r(-100_000, 1));
        dips.points[1].handle_in = Some(r(-100_000, 1));
        assert_eq!(dips.validate(), Err(SpeedError::CurveOutOfRange));
        let mut ok = ramp(1, 2, 1).curve.unwrap();
        ok.points[0].handle_out = Some(r(1, 2));
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn overflow_is_a_typed_error() {
        let speed = Speed::constant(r(100, 1));
        assert!(TimeMap::new(&speed, Ticks(i64::MAX - 5), Ticks(1000)).is_err());
        assert!(TimeMap::new(&speed, Ticks::ZERO, Ticks(i64::MAX)).is_err());
        let map = TimeMap::new(&Speed::constant(r(1, 100)), Ticks::ZERO, Ticks(10)).unwrap();
        assert!(map.timeline_duration(Ticks(i64::MAX)).is_err());
        let curved = TimeMap::new(&ramp(1, 2, 1), Ticks::ZERO, Ticks(10)).unwrap();
        assert!(curved.timeline_duration(Ticks(i64::MAX / 2)).is_err());
        assert!(curved.consumed(Ticks(i64::MAX)).is_err());
    }

    #[test]
    fn presets_are_valid_and_scale_with_duration() {
        for preset in [
            SpeedPreset::Montage,
            SpeedPreset::Hero,
            SpeedPreset::Bullet,
            SpeedPreset::JumpCut,
            SpeedPreset::FlashIn,
            SpeedPreset::FlashOut,
        ] {
            let curve = preset.curve(Ticks(10 * SEC)).unwrap();
            assert!(curve.validate().is_ok(), "{preset:?}");
            let last = curve.points.last().unwrap().time;
            assert_eq!(last, Ticks(10 * SEC));
        }
        assert!(SpeedPreset::Hero.curve(Ticks(i64::MAX)).is_ok());
        let constant = SpeedCurve::constant(r(2, 1), Ticks(SEC));
        assert!(constant.validate().is_ok());
    }

    #[test]
    fn json_round_trip_and_unknown_fields() {
        let speed = Speed::default();
        assert_eq!(serde_json::to_string(&speed).unwrap(), "{}");
        let curved = ramp(1, 2, 3);
        let json = serde_json::to_string(&curved).unwrap();
        assert_eq!(serde_json::from_str::<Speed>(&json).unwrap(), curved);
        assert!(serde_json::from_str::<Speed>(r#"{"bogus":1}"#).is_err());
    }

    proptest! {
        #[test]
        fn constant_rate_source_time_is_monotone_and_inverts(n in 1i64..400, d in 1i64..400, t in 0i64..1_000_000_000i64, u in 0i64..1_000_000_000i64) {
            let rate = Rational::new(n, d).unwrap();
            prop_assume!(rate_in_range(rate));
            let map = TimeMap::new(&Speed::constant(rate), Ticks::ZERO, Ticks(2_000_000_000)).unwrap();
            let (lo, hi) = (t.min(u), t.max(u));
            prop_assert!(map.consumed(Ticks(lo)).unwrap() <= map.consumed(Ticks(hi)).unwrap());
            let source = map.consumed(Ticks(hi)).unwrap();
            let back = map.timeline_duration(source).unwrap();
            prop_assert!(back <= Ticks(hi));
            prop_assert!(map.consumed(back).unwrap() >= source);
        }

        #[test]
        fn ramp_total_matches_trapezoid(a in 1i64..50, b in 1i64..50, secs in 1i64..100) {
            let map = TimeMap::new(&ramp(a, b, secs), Ticks::ZERO, Ticks(secs * SEC)).unwrap();
            let expected = (a + b) * secs * SEC / 2;
            prop_assert_eq!(map.source_span(), Ticks(expected));
        }

        #[test]
        fn curve_consumption_never_decreases(speeds in proptest::collection::vec((1i64..30, 1i64..10), 2..6), probes in proptest::collection::vec(0i64..10_000_000_000, 2..20)) {
            let points: Vec<_> = speeds.iter().enumerate().map(|(i, (n, d))| SpeedPoint::new(Ticks(i as i64 * 2 * SEC), r(*n, *d))).collect();
            let speed = Speed { curve: Some(SpeedCurve { points }), ..Speed::default() };
            let map = TimeMap::new(&speed, Ticks::ZERO, Ticks(20 * SEC)).unwrap();
            let mut sorted = probes.clone();
            sorted.sort_unstable();
            let mut last = Ticks::ZERO;
            for t in sorted {
                let c = map.consumed(Ticks(t)).unwrap();
                prop_assert!(c >= last);
                last = c;
            }
        }
    }
}
