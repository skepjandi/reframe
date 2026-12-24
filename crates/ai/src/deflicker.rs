//! Temporal deflicker: removes frame-to-frame brightness pumping while keeping real fades.
//!
//! Each frame's mean luma is compared with a Gaussian-smoothed version of the whole sequence's
//! mean luma; the ratio is the gain that pulls the frame onto the smooth trend. Fast flicker
//! (shorter than a few `sigma_frames`) is removed; slow changes (a fade, a sunset) stay because
//! they are part of the trend. Gains apply to the sRGB-encoded values.

use crate::error::{AiError, check_range};
use crate::stabilize::gaussian_smooth;
use reframe_frame::Frame;

#[derive(Debug, Clone, PartialEq)]
pub struct DeflickerConfig {
    /// Std-dev, in frames, of the trend the sequence is pulled towards.
    pub sigma_frames: f64,
    /// Gains are limited to `1/max_gain ..= max_gain`.
    pub max_gain: f64,
}

impl Default for DeflickerConfig {
    fn default() -> DeflickerConfig {
        DeflickerConfig {
            sigma_frames: 12.0,
            max_gain: 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeflickerPlan {
    /// Mean luma (0..255) of every input frame.
    pub measured: Vec<f64>,
    /// The smooth trend each frame is pulled towards.
    pub target: Vec<f64>,
    /// Multiplicative gain per frame.
    pub gains: Vec<f32>,
}

/// Mean Rec. 709 luma of the frame (0..255), alpha ignored.
pub fn frame_luma(frame: &Frame) -> f64 {
    let px = frame.data().chunks_exact(4);
    let n = px.len().max(1) as f64;
    px.map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
        .sum::<f64>()
        / n
}

pub fn plan_deflicker(frames: &[Frame], cfg: &DeflickerConfig) -> Result<DeflickerPlan, AiError> {
    let measured: Vec<f64> = frames.iter().map(frame_luma).collect();
    plan_from_lumas(&measured, cfg)
}

/// The plan for pictures whose [`frame_luma`] is known, so that a long video need not be held.
pub fn plan_from_lumas(measured: &[f64], cfg: &DeflickerConfig) -> Result<DeflickerPlan, AiError> {
    check_range("sigma_frames", cfg.sigma_frames, 0.0, 10_000.0)?;
    check_range("max_gain", cfg.max_gain, 1.0, 100.0)?;
    if measured.is_empty() {
        return Err(AiError::Empty("frame sequence"));
    }
    Ok(plan_from_levels(measured, cfg))
}

/// The plan for precomputed per-frame levels (parameters assumed valid).
fn plan_from_levels(measured: &[f64], cfg: &DeflickerConfig) -> DeflickerPlan {
    let target = gaussian_smooth(measured, cfg.sigma_frames);
    let gains = measured
        .iter()
        .zip(&target)
        .map(|(&m, &t)| {
            if m < 1e-3 {
                1.0
            } else {
                (t / m).clamp(1.0 / cfg.max_gain, cfg.max_gain) as f32
            }
        })
        .collect();
    DeflickerPlan {
        measured: measured.to_vec(),
        target,
        gains,
    }
}

/// Multiplies the colour channels by `gain` (alpha untouched).
pub fn apply_gain(frame: &Frame, gain: f32) -> Frame {
    let mut out = frame.clone();
    let g = if gain.is_finite() { gain.max(0.0) } else { 1.0 };
    for p in out.data_mut().chunks_exact_mut(4) {
        for c in &mut p[..3] {
            *c = (f32::from(*c) * g).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

pub fn apply_deflicker(frames: &[Frame], plan: &DeflickerPlan) -> Result<Vec<Frame>, AiError> {
    if frames.len() != plan.gains.len() {
        return Err(AiError::InvalidParameter("plan length"));
    }
    Ok(frames
        .iter()
        .zip(&plan.gains)
        .map(|(f, &g)| apply_gain(f, g))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Rng, gray_to_frame, texture};
    use proptest::prelude::*;

    fn std_dev(x: &[f64]) -> f64 {
        let m = x.iter().sum::<f64>() / x.len() as f64;
        (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn flickering(n: usize, gain_of: impl Fn(usize) -> f32) -> (Vec<Frame>, Vec<Frame>) {
        let base = texture(32, 24, 4, 1.5);
        let clean = gray_to_frame(
            &crate::gray::Gray::from_vec(
                32,
                24,
                base.data().iter().map(|v| 40.0 + v * 0.4).collect(),
            )
            .unwrap(),
        );
        let frames = (0..n).map(|i| apply_gain(&clean, gain_of(i))).collect();
        (vec![clean; n], frames)
    }

    #[test]
    fn removes_random_flicker() {
        let mut rng = Rng::new(7);
        let gains: Vec<f32> = (0..60).map(|_| 1.0 + 0.25 * rng.signed()).collect();
        let (_, frames) = flickering(60, |i| gains[i]);
        let before: Vec<f64> = frames.iter().map(frame_luma).collect();
        let plan = plan_deflicker(&frames, &DeflickerConfig::default()).unwrap();
        let fixed = apply_deflicker(&frames, &plan).unwrap();
        let after: Vec<f64> = fixed.iter().map(frame_luma).collect();
        let reduction = 1.0 - std_dev(&after) / std_dev(&before);
        assert!(reduction > 0.8, "flicker reduced by {reduction}");
    }

    #[test]
    fn removes_sinusoidal_flicker() {
        let (_, frames) = flickering(80, |i| 1.0 + 0.2 * (i as f32 * 1.7).sin());
        let before: Vec<f64> = frames.iter().map(frame_luma).collect();
        let plan = plan_deflicker(&frames, &DeflickerConfig::default()).unwrap();
        let after: Vec<f64> = apply_deflicker(&frames, &plan)
            .unwrap()
            .iter()
            .map(frame_luma)
            .collect();
        assert!(1.0 - std_dev(&after) / std_dev(&before) > 0.85);
    }

    #[test]
    fn keeps_a_slow_fade() {
        let (_, frames) = flickering(100, |i| 1.0 - 0.6 * i as f32 / 99.0);
        let before: Vec<f64> = frames.iter().map(frame_luma).collect();
        let plan = plan_deflicker(&frames, &DeflickerConfig::default()).unwrap();
        let after: Vec<f64> = apply_deflicker(&frames, &plan)
            .unwrap()
            .iter()
            .map(frame_luma)
            .collect();
        for i in 40..60 {
            assert!((after[i] - before[i]).abs() / before[i] < 0.02, "frame {i}");
        }
    }

    #[test]
    fn steady_sequence_is_untouched() {
        let (clean, _) = flickering(10, |_| 1.0);
        let plan = plan_deflicker(&clean, &DeflickerConfig::default()).unwrap();
        assert!(plan.gains.iter().all(|g| (g - 1.0).abs() < 1e-3));
        assert_eq!(apply_deflicker(&clean, &plan).unwrap(), clean);
    }

    #[test]
    fn gain_limit_and_black_frames() {
        let dark = Frame::filled(4, 4, [0, 0, 0, 255]).unwrap();
        let bright = Frame::filled(4, 4, [200, 200, 200, 255]).unwrap();
        let frames = vec![dark.clone(), bright.clone(), bright.clone(), bright];
        let cfg = DeflickerConfig {
            sigma_frames: 3.0,
            max_gain: 1.5,
        };
        let plan = plan_deflicker(&frames, &cfg).unwrap();
        assert_eq!(plan.gains[0], 1.0, "black frame cannot be scaled");
        assert!(
            plan.gains
                .iter()
                .all(|&g| (1.0 / 1.5 - 1e-6..=1.5 + 1e-6).contains(&f64::from(g)))
        );
        assert_eq!(plan.measured.len(), 4);
        assert_eq!(plan.target.len(), 4);
    }

    #[test]
    fn apply_gain_edges() {
        let f = Frame::filled(2, 2, [100, 200, 50, 77]).unwrap();
        assert_eq!(apply_gain(&f, 2.0).data()[..4], [200, 255, 100, 77]);
        assert_eq!(apply_gain(&f, f32::NAN), f);
        assert_eq!(apply_gain(&f, -3.0).data()[..4], [0, 0, 0, 77]);
        assert!(frame_luma(&Frame::filled(1, 1, [255, 255, 255, 0]).unwrap()) > 254.9);
    }

    #[test]
    fn errors() {
        assert!(matches!(
            plan_deflicker(&[], &DeflickerConfig::default()),
            Err(AiError::Empty(_))
        ));
        let f = [Frame::filled(2, 2, [1, 1, 1, 255]).unwrap()];
        for bad in [
            DeflickerConfig {
                sigma_frames: -1.0,
                ..DeflickerConfig::default()
            },
            DeflickerConfig {
                sigma_frames: f64::NAN,
                ..DeflickerConfig::default()
            },
            DeflickerConfig {
                max_gain: 0.5,
                ..DeflickerConfig::default()
            },
        ] {
            assert!(matches!(
                plan_deflicker(&f, &bad),
                Err(AiError::InvalidParameter(_))
            ));
        }
        let plan = plan_deflicker(&f, &DeflickerConfig::default()).unwrap();
        assert!(matches!(
            apply_deflicker(&[], &plan),
            Err(AiError::InvalidParameter(_))
        ));
    }

    proptest! {
        #[test]
        fn never_panics_and_gains_bounded(levels in proptest::collection::vec(0u8..=255, 1..40), sigma in 0.0f64..20.0, max_gain in 1.0f64..5.0) {
            let frames: Vec<Frame> = levels.iter().map(|&l| Frame::filled(2, 2, [l, l, l, 255]).unwrap()).collect();
            let plan = plan_deflicker(&frames, &DeflickerConfig { sigma_frames: sigma, max_gain }).unwrap();
            prop_assert_eq!(plan.gains.len(), frames.len());
            for g in &plan.gains {
                prop_assert!(g.is_finite() && f64::from(*g) <= max_gain + 1e-4 && f64::from(*g) >= 1.0 / max_gain - 1e-4);
            }
            prop_assert_eq!(apply_deflicker(&frames, &plan).unwrap().len(), frames.len());
        }
    }
}
