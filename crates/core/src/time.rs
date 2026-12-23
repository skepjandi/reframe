//! Integer time.
//!
//! A timeline position is a count of **ticks**, one tick being 1/705,600,000 of a second, in an
//! `i64` (about 414,000 years of range). The tick is chosen so that every common frame rate and
//! both common audio sample rates are a whole number of ticks:
//!
//! | rate | ticks |
//! |------|-------|
//! | 23.976 (24000/1001) fps | 29,429,400 per frame |
//! | 24 fps | 29,400,000 |
//! | 25 fps | 28,224,000 |
//! | 29.97 (30000/1001) fps | 23,543,520 |
//! | 30 fps | 23,520,000 |
//! | 59.94 (60000/1001) fps | 11,771,760 |
//! | 60 fps | 11,760,000 |
//! | 48 kHz audio | 14,700 per sample |
//! | 44.1 kHz audio | 16,000 per sample |
//!
//! Floating-point seconds cannot name an NTSC frame boundary exactly, so two clips that should
//! abut drift apart or overlap. Integers cannot.

use serde::{Deserialize, Serialize};

pub const TICKS_PER_SECOND: i64 = 705_600_000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TimeError {
    #[error("frame rate {num}/{den} is not a whole number of ticks per frame")]
    InexactFrameRate { num: u32, den: u32 },
    #[error("frame rate numerator and denominator must be non-zero")]
    ZeroFrameRate,
    #[error("sample rate {0} Hz is not a whole number of ticks per sample")]
    InexactSampleRate(u32),
    #[error("time value out of range")]
    Overflow,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Ticks(pub i64);

impl Ticks {
    pub const ZERO: Ticks = Ticks(0);

    pub fn from_secs(secs: i64) -> Result<Ticks, TimeError> {
        secs.checked_mul(TICKS_PER_SECOND)
            .map(Ticks)
            .ok_or(TimeError::Overflow)
    }

    pub fn checked_add(self, other: Ticks) -> Result<Ticks, TimeError> {
        self.0
            .checked_add(other.0)
            .map(Ticks)
            .ok_or(TimeError::Overflow)
    }

    pub fn checked_sub(self, other: Ticks) -> Result<Ticks, TimeError> {
        self.0
            .checked_sub(other.0)
            .map(Ticks)
            .ok_or(TimeError::Overflow)
    }

    /// For display and non-critical math only; never feed this back into the timeline.
    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / TICKS_PER_SECOND as f64
    }

    /// The position of sample `index` of audio at `sample_rate` Hz, exact or an error.
    pub fn from_samples(sample_rate: u32, index: i64) -> Result<Ticks, TimeError> {
        let per_sample = ticks_per_sample(sample_rate)?;
        index
            .checked_mul(per_sample)
            .map(Ticks)
            .ok_or(TimeError::Overflow)
    }

    /// The index of the sample that contains this position (rounding toward negative infinity).
    pub fn to_samples_floor(self, sample_rate: u32) -> Result<i64, TimeError> {
        Ok(self.0.div_euclid(ticks_per_sample(sample_rate)?))
    }
}

fn ticks_per_sample(sample_rate: u32) -> Result<i64, TimeError> {
    let rate = i64::from(sample_rate);
    if rate == 0 || TICKS_PER_SECOND % rate != 0 {
        return Err(TimeError::InexactSampleRate(sample_rate));
    }
    Ok(TICKS_PER_SECOND / rate)
}

/// A frame rate as the exact fraction `num/den` frames per second whose frame is a whole number
/// of ticks. Constructing or deserializing one that is not exact is an error, so every
/// `FrameRate` in the program has an exact [`FrameRate::ticks_per_frame`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(try_from = "RawFrameRate", into = "RawFrameRate")]
pub struct FrameRate {
    num: u32,
    den: u32,
    ticks_per_frame: i64,
}

#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct RawFrameRate {
    num: u32,
    den: u32,
}

impl TryFrom<RawFrameRate> for FrameRate {
    type Error = TimeError;
    fn try_from(raw: RawFrameRate) -> Result<Self, TimeError> {
        FrameRate::new(raw.num, raw.den)
    }
}

impl From<FrameRate> for RawFrameRate {
    fn from(rate: FrameRate) -> Self {
        RawFrameRate {
            num: rate.num,
            den: rate.den,
        }
    }
}

impl FrameRate {
    pub const FPS_24: FrameRate = FrameRate::exact(24, 1, 29_400_000);
    pub const FPS_25: FrameRate = FrameRate::exact(25, 1, 28_224_000);
    pub const FPS_30: FrameRate = FrameRate::exact(30, 1, 23_520_000);
    pub const FPS_60: FrameRate = FrameRate::exact(60, 1, 11_760_000);

    const fn exact(num: u32, den: u32, ticks_per_frame: i64) -> FrameRate {
        FrameRate {
            num,
            den,
            ticks_per_frame,
        }
    }

    pub fn new(num: u32, den: u32) -> Result<FrameRate, TimeError> {
        if num == 0 || den == 0 {
            return Err(TimeError::ZeroFrameRate);
        }
        let scaled = TICKS_PER_SECOND
            .checked_mul(i64::from(den))
            .ok_or(TimeError::Overflow)?;
        let num_wide = i64::from(num);
        if scaled % num_wide != 0 {
            return Err(TimeError::InexactFrameRate { num, den });
        }
        Ok(FrameRate {
            num,
            den,
            ticks_per_frame: scaled / num_wide,
        })
    }

    pub fn num(self) -> u32 {
        self.num
    }

    pub fn den(self) -> u32 {
        self.den
    }

    pub fn ticks_per_frame(self) -> Ticks {
        Ticks(self.ticks_per_frame)
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// The frame that is on screen at `time` (rounding toward negative infinity).
    pub fn frame_index(self, time: Ticks) -> i64 {
        time.0.div_euclid(self.ticks_per_frame)
    }

    pub fn frame_start(self, index: i64) -> Result<Ticks, TimeError> {
        index
            .checked_mul(self.ticks_per_frame)
            .map(Ticks)
            .ok_or(TimeError::Overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_frame_rates_are_whole_ticks() {
        let cases: [(u32, u32, i64); 10] = [
            (24_000, 1001, 29_429_400),
            (24, 1, 29_400_000),
            (25, 1, 28_224_000),
            (30_000, 1001, 23_543_520),
            (30, 1, 23_520_000),
            (48, 1, 14_700_000),
            (50, 1, 14_112_000),
            (60_000, 1001, 11_771_760),
            (60, 1, 11_760_000),
            (120, 1, 5_880_000),
        ];
        for (num, den, ticks) in cases {
            let rate = FrameRate::new(num, den).unwrap();
            assert_eq!(rate.ticks_per_frame(), Ticks(ticks), "{num}/{den}");
        }
    }

    #[test]
    fn named_constants_match_the_constructor() {
        for rate in [
            FrameRate::FPS_24,
            FrameRate::FPS_25,
            FrameRate::FPS_30,
            FrameRate::FPS_60,
        ] {
            assert_eq!(FrameRate::new(rate.num(), rate.den()).unwrap(), rate);
        }
    }

    #[test]
    fn rates_that_do_not_divide_a_second_are_refused() {
        assert_eq!(
            FrameRate::new(11, 1),
            Err(TimeError::InexactFrameRate { num: 11, den: 1 })
        );
        assert_eq!(FrameRate::new(0, 1), Err(TimeError::ZeroFrameRate));
        assert_eq!(FrameRate::new(30, 0), Err(TimeError::ZeroFrameRate));
    }

    #[test]
    fn deserializing_an_inexact_rate_fails() {
        assert!(serde_json::from_str::<FrameRate>(r#"{"num":11,"den":1}"#).is_err());
        let rate: FrameRate = serde_json::from_str(r#"{"num":30000,"den":1001}"#).unwrap();
        assert_eq!(rate.ticks_per_frame(), Ticks(23_543_520));
        assert_eq!(
            serde_json::to_string(&rate).unwrap(),
            r#"{"num":30000,"den":1001}"#
        );
    }

    #[test]
    fn ntsc_frame_boundaries_never_drift() {
        let rate = FrameRate::new(30_000, 1001).unwrap();
        // 30000 frames at 29.97 fps last exactly 1001 seconds.
        assert_eq!(
            rate.frame_start(30_000).unwrap(),
            Ticks::from_secs(1001).unwrap()
        );
        assert_eq!(rate.frame_index(Ticks::from_secs(1001).unwrap()), 30_000);
        let boundary = rate.frame_start(12_345).unwrap();
        assert_eq!(rate.frame_index(boundary), 12_345);
        assert_eq!(rate.frame_index(Ticks(boundary.0 - 1)), 12_344);
    }

    #[test]
    fn frame_index_floors_negative_times() {
        let rate = FrameRate::FPS_30;
        assert_eq!(rate.frame_index(Ticks(-1)), -1);
    }

    #[test]
    fn audio_samples_are_whole_ticks() {
        assert_eq!(Ticks::from_samples(48_000, 1).unwrap(), Ticks(14_700));
        assert_eq!(Ticks::from_samples(44_100, 1).unwrap(), Ticks(16_000));
        assert_eq!(
            Ticks::from_samples(48_000, 48_000).unwrap(),
            Ticks::from_secs(1).unwrap()
        );
        assert_eq!(Ticks(14_700 * 5 + 7).to_samples_floor(48_000).unwrap(), 5);
        assert_eq!(
            Ticks::from_samples(11_025 * 7 + 1, 1),
            Err(TimeError::InexactSampleRate(11_025 * 7 + 1))
        );
    }

    #[test]
    fn arithmetic_reports_overflow() {
        assert_eq!(
            Ticks(i64::MAX).checked_add(Ticks(1)),
            Err(TimeError::Overflow)
        );
        assert_eq!(
            Ticks(i64::MIN).checked_sub(Ticks(1)),
            Err(TimeError::Overflow)
        );
        assert_eq!(Ticks::from_secs(i64::MAX), Err(TimeError::Overflow));
    }
}
