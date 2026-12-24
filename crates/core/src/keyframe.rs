//! Keyframe tracks: exact tick times, a value and an interpolation per key.
//!
//! A track holds keys sorted by strictly increasing time. [`KeyframeTrack::sample`] is pure: it
//! holds the first value before the first key and the last value after the last key, returns a
//! key's value exactly at the key (continuity), and between two keys applies the *earlier* key's
//! [`Interpolation`] to the exact time fraction.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::ease;
pub use crate::ease::CurveEnd;
use crate::time::{TICKS_PER_SECOND, Ticks};

pub const MAX_KEYFRAMES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyframeError {
    #[error("keyframe times must be strictly increasing")]
    NotIncreasing,
    #[error("more than {MAX_KEYFRAMES} keyframes")]
    TooMany,
    #[error("keyframe value is not finite or out of range")]
    BadValue,
    #[error("keyframe value is of the wrong kind for this property")]
    WrongKind,
    #[error("the numbers of the ease are out of range")]
    BadEase,
    #[error("keyframe time is negative")]
    NegativeTime,
}

/// How the value moves from this key to the next.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Interpolation {
    Linear,
    /// Keep this key's value until the next key.
    Hold,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// CSS-style cubic bezier through (0,0) and (1,1); `x1` and `x2` are in `[0, 1]`.
    Cubic {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    /// `t` raised to `exponent`, 1 to 8.
    Power {
        exponent: f64,
        end: CurveEnd,
    },
    Sine {
        end: CurveEnd,
    },
    Expo {
        end: CurveEnd,
    },
    Circ {
        end: CurveEnd,
    },
    /// Passes its end and comes back; `overshoot` is 0 to 5, 1.7 is the usual one.
    Back {
        overshoot: f64,
        end: CurveEnd,
    },
    /// Rings like a plucked string; `amplitude` 1 to 5, `period` 0.05 to 2.
    Elastic {
        amplitude: f64,
        period: f64,
        end: CurveEnd,
    },
    /// Like a dropped ball.
    Bounce {
        end: CurveEnd,
    },
    /// That many poses, 2 to 64, each held for the same time.
    Steps {
        count: u8,
    },
    /// A spring that is mostly there after `duration`, 0.05 to 5 seconds. `bounce` is -0.9 (heavy)
    /// to 0.95 (very bouncy); 0 does not pass the end.
    Spring {
        duration: Ticks,
        bounce: f64,
    },
    /// Pulls back a little before it goes.
    Anticipate,
}

impl Interpolation {
    pub fn validate(self) -> Result<(), KeyframeError> {
        let ok = match self {
            Interpolation::Cubic { x1, y1, x2, y2 } => {
                (0.0..=1.0).contains(&x1)
                    && (0.0..=1.0).contains(&x2)
                    && y1.abs() <= 4.0
                    && y2.abs() <= 4.0
            }
            Interpolation::Power { exponent, .. } => (1.0..=8.0).contains(&exponent),
            Interpolation::Back { overshoot, .. } => (0.0..=5.0).contains(&overshoot),
            Interpolation::Elastic {
                amplitude, period, ..
            } => (1.0..=5.0).contains(&amplitude) && (0.05..=2.0).contains(&period),
            Interpolation::Steps { count } => (2..=64).contains(&count),
            Interpolation::Spring { duration, bounce } => {
                (TICKS_PER_SECOND / 20..=TICKS_PER_SECOND * 5).contains(&duration.0)
                    && (-0.9..=0.95).contains(&bounce)
            }
            _ => true,
        };
        if ok {
            Ok(())
        } else {
            Err(KeyframeError::BadEase)
        }
    }

    /// Eased progress for a linear time fraction in `[0, 1]` of a stretch as long as the ease
    /// itself. Only a spring has a length.
    pub fn progress(self, fraction: f64) -> f64 {
        self.progress_over(fraction, self.length().unwrap_or(Ticks::ZERO))
    }

    /// Eased progress for a linear time fraction in `[0, 1]` of a stretch that lasts `span`.
    pub fn progress_over(self, fraction: f64, span: Ticks) -> f64 {
        let f = fraction.clamp(0.0, 1.0);
        match self {
            Interpolation::Linear => f,
            Interpolation::Hold => 0.0,
            Interpolation::EaseIn => cubic_bezier(0.42, 0.0, 1.0, 1.0, f),
            Interpolation::EaseOut => cubic_bezier(0.0, 0.0, 0.58, 1.0, f),
            Interpolation::EaseInOut => cubic_bezier(0.42, 0.0, 0.58, 1.0, f),
            Interpolation::Cubic { x1, y1, x2, y2 } => cubic_bezier(x1, y1, x2, y2, f),
            Interpolation::Power { exponent, end } => ease::at_end(end, f, |t| t.powf(exponent)),
            Interpolation::Sine { end } => ease::at_end(end, f, ease::sine),
            Interpolation::Expo { end } => ease::at_end(end, f, ease::expo),
            Interpolation::Circ { end } => ease::at_end(end, f, ease::circ),
            Interpolation::Back { overshoot, end } => {
                ease::at_end(end, f, |t| ease::back(t, overshoot))
            }
            Interpolation::Elastic {
                amplitude,
                period,
                end,
            } => ease::at_end(end, f, |t| ease::elastic(t, amplitude, period)),
            Interpolation::Bounce { end } => ease::at_end(end, f, ease::bounce),
            Interpolation::Steps { count } => ease::steps(f, count),
            Interpolation::Spring { duration, bounce } => {
                ease::spring(f, seconds(span), seconds(duration), bounce)
            }
            Interpolation::Anticipate => ease::anticipate(f),
        }
    }

    /// How long the ease takes by itself, for those that have a length.
    pub fn length(self) -> Option<Ticks> {
        match self {
            Interpolation::Spring { duration, bounce } => {
                let secs = ease::settles(seconds(duration), bounce);
                Some(Ticks((secs * TICKS_PER_SECOND as f64) as i64))
            }
            _ => None,
        }
    }

    /// The ones with a name of their own, for menus and for people who write files by hand.
    pub const NAMED: [(&'static str, Interpolation); 14] = [
        ("linear", Interpolation::Linear),
        ("hold", Interpolation::Hold),
        ("ease_in", Interpolation::EaseIn),
        ("ease_out", Interpolation::EaseOut),
        ("ease_in_out", Interpolation::EaseInOut),
        ("anticipate", Interpolation::Anticipate),
        (
            "back",
            Interpolation::Back {
                overshoot: 1.70158,
                end: CurveEnd::Out,
            },
        ),
        (
            "elastic",
            Interpolation::Elastic {
                amplitude: 1.0,
                period: 0.3,
                end: CurveEnd::Out,
            },
        ),
        ("bounce", Interpolation::Bounce { end: CurveEnd::Out }),
        ("steps", Interpolation::Steps { count: 4 }),
        ("spring_snappy", spring(250, 0.0)),
        ("spring_smooth", spring(400, 0.0)),
        ("spring_playful", spring(450, 0.3)),
        ("spring_bouncy", spring(500, 0.5)),
    ];

    pub fn named(name: &str) -> Option<Interpolation> {
        let named = Interpolation::NAMED.iter();
        named
            .copied()
            .find(|(n, _)| *n == name)
            .map(|(_, ease)| ease)
    }
}

const fn spring(milliseconds: i64, bounce: f64) -> Interpolation {
    Interpolation::Spring {
        duration: Ticks(TICKS_PER_SECOND / 1000 * milliseconds),
        bounce,
    }
}

fn seconds(ticks: Ticks) -> f64 {
    ticks.0 as f64 / TICKS_PER_SECOND as f64
}

fn bezier_axis(a: f64, b: f64, s: f64) -> f64 {
    let inv = 1.0 - s;
    3.0 * inv * inv * s * a + 3.0 * inv * s * s * b + s * s * s
}

/// Solve `x(s) = fraction` by bisection (monotone for `x1, x2` in `[0, 1]`), then return `y(s)`.
pub(crate) fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, fraction: f64) -> f64 {
    if fraction <= 0.0 {
        return 0.0;
    }
    if fraction >= 1.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if bezier_axis(x1, x2, mid) < fraction {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier_axis(y1, y2, (lo + hi) / 2.0)
}

/// A value that can be blended between two keys.
pub trait Lerp: Clone {
    fn lerp(&self, other: &Self, progress: f64) -> Self;
}

impl Lerp for f64 {
    fn lerp(&self, other: &Self, progress: f64) -> Self {
        self + (other - self) * progress
    }
}

/// What a key holds. A number is written as before, a colour as `{"color": "#RRGGBBAA"}`, a point
/// as `{"point": [x, y]}`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum KeyValue {
    Number(f64),
    /// On or off: keeps its value until the next key.
    Switch(bool),
    Color {
        color: Rgba,
    },
    Point {
        point: [f64; 2],
    },
}

/// Which [`KeyValue`] a property takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    Switch,
    Color,
    Point,
}

impl KeyValue {
    pub fn kind(self) -> ValueKind {
        match self {
            KeyValue::Number(_) => ValueKind::Number,
            KeyValue::Switch(_) => ValueKind::Switch,
            KeyValue::Color { .. } => ValueKind::Color,
            KeyValue::Point { .. } => ValueKind::Point,
        }
    }

    pub fn number(self) -> Option<f64> {
        match self {
            KeyValue::Number(value) => Some(value),
            _ => None,
        }
    }

    pub fn switch(self) -> Option<bool> {
        match self {
            KeyValue::Switch(on) => Some(on),
            _ => None,
        }
    }

    pub fn color(self) -> Option<Rgba> {
        match self {
            KeyValue::Color { color } => Some(color),
            _ => None,
        }
    }
}

impl From<f64> for KeyValue {
    fn from(value: f64) -> KeyValue {
        KeyValue::Number(value)
    }
}

impl From<bool> for KeyValue {
    fn from(on: bool) -> KeyValue {
        KeyValue::Switch(on)
    }
}

impl From<Rgba> for KeyValue {
    fn from(color: Rgba) -> KeyValue {
        KeyValue::Color { color }
    }
}

impl Lerp for KeyValue {
    fn lerp(&self, other: &Self, progress: f64) -> Self {
        match (*self, *other) {
            (KeyValue::Number(a), KeyValue::Number(b)) => a.lerp(&b, progress).into(),
            (KeyValue::Color { color: a }, KeyValue::Color { color: b }) => {
                a.blend(b, progress).into()
            }
            (KeyValue::Point { point: a }, KeyValue::Point { point: b }) => KeyValue::Point {
                point: [a[0].lerp(&b[0], progress), a[1].lerp(&b[1], progress)],
            },
            _ => *self,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Keyframe<T> {
    pub time: Ticks,
    pub value: T,
    pub interpolation: Interpolation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(try_from = "Vec<Keyframe<T>>", into = "Vec<Keyframe<T>>")]
pub struct KeyframeTrack<T: Clone> {
    keys: Vec<Keyframe<T>>,
}

impl<T: Clone> From<KeyframeTrack<T>> for Vec<Keyframe<T>> {
    fn from(track: KeyframeTrack<T>) -> Self {
        track.keys
    }
}

impl<T: Clone> TryFrom<Vec<Keyframe<T>>> for KeyframeTrack<T> {
    type Error = KeyframeError;
    fn try_from(keys: Vec<Keyframe<T>>) -> Result<Self, KeyframeError> {
        KeyframeTrack::new(keys)
    }
}

impl<T: Clone> Default for KeyframeTrack<T> {
    fn default() -> Self {
        KeyframeTrack { keys: Vec::new() }
    }
}

impl<T: Clone> KeyframeTrack<T> {
    pub fn new(keys: Vec<Keyframe<T>>) -> Result<Self, KeyframeError> {
        if keys.len() > MAX_KEYFRAMES {
            return Err(KeyframeError::TooMany);
        }
        if keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
            return Err(KeyframeError::NotIncreasing);
        }
        for key in &keys {
            key.interpolation.validate()?;
        }
        Ok(KeyframeTrack { keys })
    }

    pub fn keys(&self) -> &[Keyframe<T>] {
        &self.keys
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Insert a key, replacing any key at the same time.
    pub fn insert(&mut self, key: Keyframe<T>) -> Result<(), KeyframeError> {
        key.interpolation.validate()?;
        match self.keys.binary_search_by_key(&key.time, |k| k.time) {
            Ok(index) => self.keys[index] = key,
            Err(index) => {
                if self.keys.len() >= MAX_KEYFRAMES {
                    return Err(KeyframeError::TooMany);
                }
                self.keys.insert(index, key);
            }
        }
        Ok(())
    }

    pub fn remove(&mut self, time: Ticks) -> Option<Keyframe<T>> {
        let index = self.keys.binary_search_by_key(&time, |k| k.time).ok()?;
        Some(self.keys.remove(index))
    }

    pub fn first_time(&self) -> Option<Ticks> {
        self.keys.first().map(|k| k.time)
    }

    pub fn last_time(&self) -> Option<Ticks> {
        self.keys.last().map(|k| k.time)
    }

    /// The value at `time`; `None` when the track has no keys.
    pub fn sample(&self, time: Ticks) -> Option<T>
    where
        T: Lerp,
    {
        let first = self.keys.first()?;
        let last = self.keys.last()?;
        if time <= first.time {
            return Some(first.value.clone());
        }
        if time >= last.time {
            return Some(last.value.clone());
        }
        let after = self.keys.partition_point(|k| k.time <= time);
        let (a, b) = (&self.keys[after - 1], &self.keys[after]);
        if a.time == time {
            return Some(a.value.clone());
        }
        if matches!(a.interpolation, Interpolation::Hold) {
            return Some(a.value.clone());
        }
        let span = (i128::from(b.time.0) - i128::from(a.time.0)) as f64;
        let elapsed = (i128::from(time.0) - i128::from(a.time.0)) as f64;
        let stretch = Ticks(b.time.0.saturating_sub(a.time.0));
        let progress = a.interpolation.progress_over(elapsed / span, stretch);
        Some(a.value.lerp(&b.value, progress))
    }

    /// Changes every value, with the times and eases left as they are.
    pub fn map(&mut self, change: impl Fn(&mut T)) {
        for key in &mut self.keys {
            change(&mut key.value);
        }
    }

    /// Move every key by `delta` ticks.
    pub fn shifted(&self, delta: Ticks) -> Result<Self, crate::time::TimeError> {
        let mut keys = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            keys.push(Keyframe {
                time: key.time.checked_add(delta)?,
                ..key.clone()
            });
        }
        Ok(KeyframeTrack { keys })
    }

    /// The part of the track in `[from, to]`, re-based so `from` becomes zero. Boundary keys are
    /// inserted at the cut so sampling inside the window is unchanged (for eased segments the cut
    /// segment keeps its easing over the shorter span).
    pub fn slice(&self, from: Ticks, to: Ticks) -> Self
    where
        T: Lerp,
    {
        let mut keys = Vec::new();
        let before = self.keys.iter().rev().find(|k| k.time < from);
        let has_key_at_from = self.keys.iter().any(|k| k.time == from);
        if let (Some(prev), false) = (before, has_key_at_from)
            && let Some(value) = self.sample(from)
        {
            keys.push(Keyframe {
                time: Ticks::ZERO,
                value,
                interpolation: prev.interpolation,
            });
        }
        for key in self.keys.iter().filter(|k| k.time >= from && k.time <= to) {
            keys.push(Keyframe {
                time: Ticks(key.time.0.saturating_sub(from.0)),
                ..key.clone()
            });
        }
        let has_key_at_to = self.keys.iter().any(|k| k.time == to);
        let after = self.keys.iter().any(|k| k.time > to);
        if after
            && !has_key_at_to
            && let Some(value) = self.sample(to)
            && to > from
        {
            keys.push(Keyframe {
                time: Ticks(to.0.saturating_sub(from.0)),
                value,
                interpolation: Interpolation::Linear,
            });
        }
        KeyframeTrack { keys }
    }
}

impl KeyframeTrack<KeyValue> {
    pub(crate) fn colors_mut(&mut self) -> impl Iterator<Item = &mut Rgba> {
        self.keys.iter_mut().filter_map(|key| match &mut key.value {
            KeyValue::Color { color } => Some(color),
            _ => None,
        })
    }

    /// Every key time is non-negative, every value is of `kind`, and every number is finite and
    /// inside `[min, max]`.
    pub fn validate(&self, kind: ValueKind, min: f64, max: f64) -> Result<(), KeyframeError> {
        for key in &self.keys {
            if key.time < Ticks::ZERO {
                return Err(KeyframeError::NegativeTime);
            }
            if key.value.kind() != kind {
                return Err(KeyframeError::WrongKind);
            }
            let inside = match key.value {
                KeyValue::Number(value) => (min..=max).contains(&value),
                KeyValue::Point { point } => point.iter().all(|v| (min..=max).contains(v)),
                KeyValue::Switch(_) | KeyValue::Color { .. } => true,
            };
            if !inside {
                return Err(KeyframeError::BadValue);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn key(time: i64, value: f64, interpolation: Interpolation) -> Keyframe<f64> {
        Keyframe {
            time: Ticks(time),
            value,
            interpolation,
        }
    }

    fn two_keys(interp: Interpolation) -> KeyframeTrack<f64> {
        KeyframeTrack::new(vec![
            key(100, 10.0, interp),
            key(200, 20.0, Interpolation::Linear),
        ])
        .unwrap()
    }

    #[test]
    fn empty_track_samples_nothing() {
        let track = KeyframeTrack::<f64>::default();
        assert!(track.is_empty());
        assert_eq!(track.sample(Ticks(5)), None);
        assert_eq!(track.first_time(), None);
        assert_eq!(track.last_time(), None);
    }

    #[test]
    fn holds_outside_and_is_exact_at_keys() {
        let track = two_keys(Interpolation::Linear);
        assert_eq!(track.sample(Ticks(-50)), Some(10.0));
        assert_eq!(track.sample(Ticks(100)), Some(10.0));
        assert_eq!(track.sample(Ticks(200)), Some(20.0));
        assert_eq!(track.sample(Ticks(10_000)), Some(20.0));
        assert_eq!(track.sample(Ticks(150)), Some(15.0));
        assert_eq!(track.len(), 2);
        assert_eq!(track.first_time(), Some(Ticks(100)));
        assert_eq!(track.last_time(), Some(Ticks(200)));
    }

    #[test]
    fn hold_keeps_value_until_next_key() {
        let track = two_keys(Interpolation::Hold);
        assert_eq!(track.sample(Ticks(199)), Some(10.0));
        assert_eq!(track.sample(Ticks(200)), Some(20.0));
    }

    #[test]
    fn eases_are_monotone_and_hit_the_ends() {
        for interp in [
            Interpolation::EaseIn,
            Interpolation::EaseOut,
            Interpolation::EaseInOut,
            Interpolation::Cubic {
                x1: 0.2,
                y1: 0.1,
                x2: 0.8,
                y2: 0.9,
            },
        ] {
            let mut last = -1.0;
            for i in 0..=100 {
                let p = interp.progress(f64::from(i) / 100.0);
                assert!(p >= last - 1e-12, "{interp:?} at {i}");
                last = p;
            }
            assert_eq!(interp.progress(0.0), 0.0);
            assert_eq!(interp.progress(1.0), 1.0);
            assert_eq!(interp.progress(-3.0), 0.0);
            assert_eq!(interp.progress(7.0), 1.0);
        }
        assert!(Interpolation::EaseIn.progress(0.5) < 0.5);
        assert!(Interpolation::EaseOut.progress(0.5) > 0.5);
        assert!((Interpolation::EaseInOut.progress(0.5) - 0.5).abs() < 1e-9);
        assert_eq!(Interpolation::Hold.progress(0.9), 0.0);
    }

    #[test]
    fn construction_rejects_bad_tracks() {
        assert_eq!(
            KeyframeTrack::new(vec![
                key(5, 0.0, Interpolation::Linear),
                key(5, 1.0, Interpolation::Linear)
            ]),
            Err(KeyframeError::NotIncreasing)
        );
        assert_eq!(
            KeyframeTrack::new(vec![key(
                5,
                0.0,
                Interpolation::Cubic {
                    x1: 2.0,
                    y1: 0.0,
                    x2: 0.5,
                    y2: 1.0
                }
            )]),
            Err(KeyframeError::BadEase)
        );
        let many: Vec<_> = (0..=MAX_KEYFRAMES as i64)
            .map(|i| key(i, 0.0, Interpolation::Linear))
            .collect();
        assert_eq!(KeyframeTrack::new(many), Err(KeyframeError::TooMany));
        assert!(
            serde_json::from_str::<KeyframeTrack<f64>>(
                r#"[{"time":5,"value":1.0,"interpolation":"linear"},{"time":1,"value":1.0,"interpolation":"linear"}]"#
            )
            .is_err()
        );
    }

    #[test]
    fn insert_replaces_and_remove_returns() {
        let mut track = KeyframeTrack::default();
        track.insert(key(10, 1.0, Interpolation::Linear)).unwrap();
        track.insert(key(5, 0.0, Interpolation::Linear)).unwrap();
        track.insert(key(10, 2.0, Interpolation::Hold)).unwrap();
        assert_eq!(track.len(), 2);
        assert_eq!(track.keys()[1].value, 2.0);
        assert!(
            track
                .insert(key(
                    1,
                    0.0,
                    Interpolation::Cubic {
                        x1: -1.0,
                        y1: 0.0,
                        x2: 0.0,
                        y2: 0.0
                    }
                ))
                .is_err()
        );
        assert_eq!(track.remove(Ticks(5)).map(|k| k.value), Some(0.0));
        assert_eq!(track.remove(Ticks(5)), None);
        let mut full = KeyframeTrack::new(
            (0..MAX_KEYFRAMES as i64)
                .map(|i| key(i, 0.0, Interpolation::Linear))
                .collect(),
        )
        .unwrap();
        assert_eq!(
            full.insert(key(-1, 0.0, Interpolation::Linear)),
            Err(KeyframeError::TooMany)
        );
        assert!(full.insert(key(3, 1.0, Interpolation::Linear)).is_ok());
    }

    fn typed(keys: Vec<(i64, KeyValue)>) -> KeyframeTrack<KeyValue> {
        let keys = keys.into_iter().map(|(time, value)| Keyframe {
            time: Ticks(time),
            value,
            interpolation: Interpolation::Linear,
        });
        KeyframeTrack::new(keys.collect()).unwrap()
    }

    #[test]
    fn value_validation_covers_time_range_nan_and_kind() {
        use ValueKind::{Color, Number, Switch};
        let ok = typed(vec![(100, 10.0.into()), (200, 20.0.into())]);
        assert!(ok.validate(Number, 0.0, 100.0).is_ok());
        assert_eq!(ok.validate(Number, 0.0, 15.0), Err(KeyframeError::BadValue));
        let nan = typed(vec![(1, f64::NAN.into())]);
        assert_eq!(
            nan.validate(Number, -1.0, 1.0),
            Err(KeyframeError::BadValue)
        );
        let early = typed(vec![(-1, 0.0.into())]);
        assert_eq!(
            early.validate(Number, -1.0, 1.0),
            Err(KeyframeError::NegativeTime)
        );
        let mixed = typed(vec![(0, 1.0.into()), (1, true.into())]);
        for kind in [Number, Switch, Color] {
            assert_eq!(
                mixed.validate(kind, 0.0, 1.0),
                Err(KeyframeError::WrongKind)
            );
        }
    }

    #[test]
    fn numbers_are_written_as_before_and_other_kinds_are_told_apart() {
        for (value, json) in [
            (KeyValue::Number(0.5), "0.5"),
            (KeyValue::Switch(true), "true"),
            (Rgba::new(1, 2, 3, 4).into(), r##"{"color":"#01020304"}"##),
            (
                KeyValue::Point { point: [0.5, -2.0] },
                r#"{"point":[0.5,-2.0]}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&value).unwrap(), json);
            assert_eq!(serde_json::from_str::<KeyValue>(json).unwrap(), value);
        }
        assert_eq!(serde_json::from_str::<KeyValue>("2").unwrap(), 2.0.into());
        for bad in [
            "null",
            "\"1\"",
            "[1]",
            "{}",
            r##"{"color":"red"}"##,
            r#"{"point":[1]}"#,
            r##"{"color":"#01020304","x":1}"##,
        ] {
            assert!(serde_json::from_str::<KeyValue>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn colours_and_points_blend_and_switches_hold() {
        let point = |x, y| KeyValue::Point { point: [x, y] };
        let path = typed(vec![(0, point(0.0, 10.0)), (100, point(1.0, 20.0))]);
        assert_eq!(path.sample(Ticks(50)), Some(point(0.5, 15.0)));
        assert!(path.validate(ValueKind::Point, 0.0, 20.0).is_ok());
        assert_eq!(
            path.validate(ValueKind::Point, 0.0, 19.0),
            Err(KeyframeError::BadValue)
        );
        let fade = typed(vec![(0, Rgba::BLACK.into()), (100, Rgba::WHITE.into())]);
        let grey = fade.sample(Ticks(50)).unwrap().color().unwrap();
        // Half way to the eye, not half the sRGB number (128).
        assert_eq!(grey, Rgba::new(99, 99, 99, 255));
        let flip = typed(vec![(0, false.into()), (100, true.into())]);
        assert_eq!(flip.sample(Ticks(99)), Some(false.into()));
        assert_eq!(flip.sample(Ticks(100)), Some(true.into()));
    }

    #[test]
    fn shift_and_slice_preserve_sampling() {
        let track = KeyframeTrack::new(vec![
            key(0, 0.0, Interpolation::Linear),
            key(100, 100.0, Interpolation::Linear),
            key(300, 0.0, Interpolation::Hold),
            key(400, 50.0, Interpolation::Linear),
        ])
        .unwrap();
        let shifted = track.shifted(Ticks(7)).unwrap();
        assert_eq!(shifted.sample(Ticks(57)), track.sample(Ticks(50)));
        assert!(track.shifted(Ticks(i64::MAX)).is_err());
        let cut = track.slice(Ticks(50), Ticks(350));
        for t in 0..=300 {
            let (a, b) = (
                cut.sample(Ticks(t)).unwrap(),
                track.sample(Ticks(t + 50)).unwrap(),
            );
            assert!((a - b).abs() < 1e-9, "t={t}: {a} vs {b}");
        }
        assert_eq!(cut.first_time(), Some(Ticks::ZERO));
        let on_key = track.slice(Ticks(100), Ticks(300));
        assert_eq!(on_key.len(), 2);
        let before_first = track.slice(Ticks(-20), Ticks(500));
        assert_eq!(before_first.sample(Ticks(20)), track.sample(Ticks(0)));
        let degenerate = track.slice(Ticks(350), Ticks(350));
        assert_eq!(degenerate.sample(Ticks(0)), track.sample(Ticks(350)));
    }

    #[test]
    fn serde_round_trip() {
        let track = two_keys(Interpolation::Cubic {
            x1: 0.1,
            y1: 0.2,
            x2: 0.3,
            y2: 0.4,
        });
        let json = serde_json::to_string(&track).unwrap();
        assert_eq!(
            serde_json::from_str::<KeyframeTrack<f64>>(&json).unwrap(),
            track
        );
    }

    proptest! {
        #[test]
        fn sampling_at_every_key_returns_its_value(times in proptest::collection::btree_set(0i64..1_000_000, 1..20), values in proptest::collection::vec(-100.0f64..100.0, 20)) {
            let keys: Vec<_> = times.iter().zip(values.iter()).map(|(t, v)| key(*t, *v, Interpolation::EaseInOut)).collect();
            let track = KeyframeTrack::new(keys.clone()).unwrap();
            for k in &keys {
                prop_assert_eq!(track.sample(k.time), Some(k.value));
            }
        }

        #[test]
        fn linear_samples_stay_between_neighbours(a in -100.0f64..100.0, b in -100.0f64..100.0, t in 0i64..1000) {
            let track = KeyframeTrack::new(vec![key(0, a, Interpolation::Linear), key(1000, b, Interpolation::Linear)]).unwrap();
            let v = track.sample(Ticks(t)).unwrap();
            prop_assert!(v >= a.min(b) - 1e-9 && v <= a.max(b) + 1e-9);
        }

        #[test]
        fn ease_progress_is_monotone(x1 in 0.0f64..=1.0, x2 in 0.0f64..=1.0, y1 in 0.0f64..=1.0, y2 in 0.0f64..=1.0, f1 in 0.0f64..=1.0, f2 in 0.0f64..=1.0) {
            let interp = Interpolation::Cubic { x1, y1, x2, y2 };
            let (lo, hi) = if f1 < f2 { (f1, f2) } else { (f2, f1) };
            prop_assert!(interp.progress(lo) <= interp.progress(hi) + 1e-6);
        }

        #[test]
        fn hold_never_leaves_key_values(times in proptest::collection::btree_set(0i64..10_000, 2..10), t in -100i64..11_000) {
            let keys: Vec<_> = times.iter().enumerate().map(|(i, t)| key(*t, i as f64, Interpolation::Hold)).collect();
            let track = KeyframeTrack::new(keys.clone()).unwrap();
            let v = track.sample(Ticks(t)).unwrap();
            prop_assert!(keys.iter().any(|k| k.value == v));
        }

        #[test]
        fn never_panics_on_extreme_times(t in proptest::num::i64::ANY) {
            let track = two_keys(Interpolation::Linear);
            let _ = track.sample(Ticks(t));
            let _ = track.slice(Ticks(t), Ticks(t.saturating_add(10)));
        }
    }
}
