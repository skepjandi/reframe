//! Fade curves and keyframe interpolation.

use reframe_core::Ticks;

/// Shape of a fade. All curves map `x` in `0..=1` to a gain in `0..=1`, reaching exactly 0 at 0
/// and exactly 1 at 1 (fade-out uses the mirror image, `curve(1 - x)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FadeCurve {
    /// `g = x`: amplitude-linear; a crossfade of two linear fades dips 3 dB in the middle.
    #[default]
    Linear,
    /// `g = sin(x pi/2)`: constant power; two crossfaded equal-power fades keep `g1^2+g2^2 = 1`.
    EqualPower,
    /// `g = (e^{5x} - 1)/(e^5 - 1)`: slow start, close to a perceptually even ramp in dB.
    Exponential,
}

impl FadeCurve {
    /// Gain of a fade-in at progress `x`. `x` outside `0..=1` (or NaN) is clamped.
    pub fn gain(self, x: f32) -> f32 {
        let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
        match self {
            FadeCurve::Linear => x,
            FadeCurve::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
            FadeCurve::Exponential => (5.0 * x).exp_m1() / 5f32.exp_m1(),
        }
    }
}

/// A fade of an exact length in [`Ticks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Fade {
    pub duration: Ticks,
    pub curve: FadeCurve,
}

impl Fade {
    pub const NONE: Fade = Fade {
        duration: Ticks::ZERO,
        curve: FadeCurve::Linear,
    };

    pub fn new(duration: Ticks, curve: FadeCurve) -> Fade {
        Fade { duration, curve }
    }
}

/// How gain is interpolated between volume keyframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interp {
    /// Hold the previous keyframe's value until the next one.
    Hold,
    /// Straight line in linear gain.
    #[default]
    Linear,
    /// Smoothstep `3t^2 - 2t^3`: zero slope at both keyframes.
    Smooth,
    /// Straight line in decibels (geometric in gain); falls back to linear if either end is 0.
    Db,
}

impl Interp {
    /// Value between `a` and `b` at `t` in `0..=1`.
    pub fn apply(self, a: f32, b: f32, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        match self {
            Interp::Hold => a,
            Interp::Linear => a + (b - a) * t,
            Interp::Smooth => a + (b - a) * (t * t * (3.0 - 2.0 * t)),
            Interp::Db => {
                if a > 0.0 && b > 0.0 {
                    a * (b / a).powf(t)
                } else {
                    a + (b - a) * t
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_hit_endpoints_and_are_monotonic() {
        for c in [
            FadeCurve::Linear,
            FadeCurve::EqualPower,
            FadeCurve::Exponential,
        ] {
            assert_eq!(c.gain(0.0), 0.0);
            assert!((c.gain(1.0) - 1.0).abs() < 1e-6);
            let mut last = -1.0;
            for i in 0..=100 {
                let g = c.gain(i as f32 / 100.0);
                assert!(g >= last);
                last = g;
            }
        }
    }

    #[test]
    fn equal_power_is_constant_power() {
        for i in 0..=50 {
            let x = i as f32 / 50.0;
            let p =
                FadeCurve::EqualPower.gain(x).powi(2) + FadeCurve::EqualPower.gain(1.0 - x).powi(2);
            assert!((p - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn known_values_and_clamping() {
        assert_eq!(FadeCurve::Linear.gain(0.25), 0.25);
        assert!((FadeCurve::EqualPower.gain(0.5) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!(FadeCurve::Exponential.gain(0.5) < 0.1);
        assert_eq!(FadeCurve::Linear.gain(2.0), 1.0);
        assert_eq!(FadeCurve::Linear.gain(-1.0), 0.0);
        assert_eq!(FadeCurve::Linear.gain(f32::NAN), 0.0);
        assert_eq!(Fade::NONE, Fade::default());
        assert_eq!(Fade::new(Ticks(5), FadeCurve::Linear).duration, Ticks(5));
    }

    #[test]
    fn interpolation_modes() {
        assert_eq!(Interp::Hold.apply(1.0, 3.0, 0.9), 1.0);
        assert_eq!(Interp::Linear.apply(1.0, 3.0, 0.5), 2.0);
        assert_eq!(Interp::Smooth.apply(0.0, 1.0, 0.5), 0.5);
        assert_eq!(Interp::Smooth.apply(0.0, 1.0, 0.0), 0.0);
        assert!((Interp::Db.apply(1.0, 4.0, 0.5) - 2.0).abs() < 1e-6);
        assert_eq!(Interp::Db.apply(0.0, 1.0, 0.5), 0.5);
        assert_eq!(Interp::Linear.apply(0.0, 1.0, f32::NAN), 0.0);
        assert_eq!(Interp::Linear.apply(0.0, 1.0, 5.0), 1.0);
    }
}
