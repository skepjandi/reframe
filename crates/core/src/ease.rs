//! The curves behind [`Interpolation`](crate::keyframe::Interpolation), ported from OpenDesigner.
//!
//! Every curve takes the linear progress `t` in `[0, 1]` and is exactly 0 at 0 and 1 at 1. Some go
//! past 1 or below 0 on the way.

use std::f64::consts::{FRAC_PI_2, TAU};

use serde::{Deserialize, Serialize};

/// Where a curve shows its character: at its start, at its end, or at both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CurveEnd {
    In,
    Out,
    InOut,
}

/// Bends a curve that starts slowly so that it has its character at `end`.
pub(crate) fn at_end(end: CurveEnd, t: f64, starts: impl Fn(f64) -> f64) -> f64 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    match end {
        CurveEnd::In => starts(t),
        CurveEnd::Out => 1.0 - starts(1.0 - t),
        CurveEnd::InOut if t < 0.5 => starts(2.0 * t) / 2.0,
        CurveEnd::InOut => 1.0 - starts(2.0 - 2.0 * t) / 2.0,
    }
}

pub(crate) fn expo(t: f64) -> f64 {
    if t <= 0.0 {
        0.0
    } else {
        2f64.powf(10.0 * t - 10.0)
    }
}

pub(crate) fn circ(t: f64) -> f64 {
    1.0 - (1.0 - t * t).max(0.0).sqrt()
}

pub(crate) fn sine(t: f64) -> f64 {
    1.0 - (t * FRAC_PI_2).cos()
}

/// Pulls back by about `overshoot` twentieths before it goes.
pub(crate) fn back(t: f64, overshoot: f64) -> f64 {
    (overshoot + 1.0) * t.powi(3) - overshoot * t.powi(2)
}

/// Swings with a growing amplitude until it goes.
pub(crate) fn elastic(t: f64, amplitude: f64, period: f64) -> f64 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    let left = 1.0 - t;
    let shift = period / TAU * (1.0 / amplitude).asin();
    -amplitude * 2f64.powf(-10.0 * left) * ((left - shift) * TAU / period).sin()
}

/// A dropped ball seen backwards.
pub(crate) fn bounce(t: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    let left = 1.0 - t;
    let landed = if left < 1.0 / D {
        N * left * left
    } else if left < 2.0 / D {
        N * (left - 1.5 / D).powi(2) + 0.75
    } else if left < 2.5 / D {
        N * (left - 2.25 / D).powi(2) + 0.9375
    } else {
        N * (left - 2.625 / D).powi(2) + 0.984_375
    };
    1.0 - landed
}

/// `count` poses from 0 to 1, each held for the same time.
pub(crate) fn steps(t: f64, count: u8) -> f64 {
    let count = f64::from(count);
    (t * count).floor().min(count - 1.0) / (count - 1.0)
}

/// Pulls back a little, like the wind-up of a throw, then arrives.
pub(crate) fn anticipate(t: f64) -> f64 {
    let p = 2.0 * t;
    if t >= 1.0 {
        1.0
    } else if p < 1.0 {
        0.5 * (1.0 - super::keyframe::cubic_bezier(0.33, 1.53, 0.69, 0.99, 1.0 - p))
    } else {
        0.5 * (2.0 - 2f64.powf(-10.0 * (p - 1.0)))
    }
}

/// Where a damped spring is, `secs` after it was let go at 0 and pulled to 1. About 97 percent of
/// the way is done after `duration` seconds. A `bounce` of 0 settles without passing 1, 0.5 passes
/// it by about 16 percent, below 0 is slow and heavy.
fn spring_at(duration: f64, bounce: f64, secs: f64) -> f64 {
    let damping = if bounce < 0.0 {
        1.0 / (1.0 + bounce).max(0.05)
    } else {
        (1.0 - bounce).max(0.05)
    };
    let speed = TAU / (duration * 1.2);
    if (damping - 1.0).abs() < 1e-6 {
        1.0 - (-speed * secs).exp() * (1.0 + speed * secs)
    } else if damping < 1.0 {
        let swing = speed * (1.0 - damping * damping).sqrt();
        let decay = (-damping * speed * secs).exp();
        1.0 - decay * ((swing * secs).cos() + damping * speed / swing * (swing * secs).sin())
    } else {
        let root = speed * (damping * damping - 1.0).sqrt();
        let slow = -damping * speed + root;
        let fast = -damping * speed - root;
        1.0 - (fast * (slow * secs).exp() - slow * (fast * secs).exp()) / (fast - slow)
    }
}

/// A spring over a stretch of `span` seconds. What it has left at the end of the stretch is spread
/// over all of it, so it always ends exactly on its key.
pub(crate) fn spring(t: f64, span: f64, duration: f64, bounce: f64) -> f64 {
    spring_at(duration, bounce, t * span) + t * (1.0 - spring_at(duration, bounce, span))
}

/// How long a spring needs to stay within 0.1 percent of its end, in seconds.
pub(crate) fn settles(duration: f64, bounce: f64) -> f64 {
    let steps = 1..=2000u32;
    let away = |step: &u32| {
        let secs = f64::from(*step) * duration / 100.0;
        (1.0 - spring_at(duration, bounce, secs)).abs() > 0.001
    };
    f64::from(steps.rev().find(away).unwrap_or(0) + 1) * duration / 100.0
}
