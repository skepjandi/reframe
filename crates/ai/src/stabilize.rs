//! Video stabilization: camera path from global motion, path smoothing, compensating transforms
//! and the crop/zoom that hides the borders.
//!
//! The cumulative camera path `C_i` (frame 0 coordinates to frame `i` coordinates) is split into
//! translation, rotation and log-scale about the image centre, expressed in pixels at the
//! half-diagonal so one smoothing strength fits all channels. Each channel is smoothed with a
//! Gaussian or by an L1 trend filter (piecewise-linear "cinematic" path, solved by iteratively
//! reweighted least squares). The correction for frame `i` is `S_i ∘ C_i⁻¹`.

use crate::error::{AiError, check_range};
use crate::gray::{common_size, sample_rgba, to_u8};
use crate::motion::{MotionConfig, MotionEstimate, Similarity, estimate_path};
use reframe_frame::Frame;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Smoothing {
    /// Gaussian low-pass of the path; `sigma_frames` is the standard deviation in frames.
    Gaussian { sigma_frames: f64 },
    /// L1 trend filter: minimizes `|P - C|² + lambda1 |D1 P|₁ + lambda2 |D2 P|₁` (pixels).
    L1Trend { lambda1: f64, lambda2: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct StabilizeConfig {
    pub motion: MotionConfig,
    pub smoothing: Smoothing,
    /// Zoom is clamped to this; `StabilizationPlan::zoom_limited` reports when it bites.
    pub max_zoom: f64,
}

impl Default for StabilizeConfig {
    fn default() -> StabilizeConfig {
        StabilizeConfig {
            motion: MotionConfig::default(),
            smoothing: Smoothing::Gaussian { sigma_frames: 8.0 },
            max_zoom: 1.5,
        }
    }
}

impl StabilizeConfig {
    fn validate(&self) -> Result<(), AiError> {
        self.motion.validate()?;
        check_range("max_zoom", self.max_zoom, 1.0, 10.0)?;
        match self.smoothing {
            Smoothing::Gaussian { sigma_frames } => {
                check_range("sigma_frames", sigma_frames, 0.0, 1000.0)
            }
            Smoothing::L1Trend { lambda1, lambda2 } => {
                check_range("lambda1", lambda1, 0.0, 1e9)?;
                check_range("lambda2", lambda2, 0.0, 1e9)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StabilizationPlan {
    pub width: u32,
    pub height: u32,
    /// Per frame: source coordinates to stabilized output coordinates (before the zoom).
    pub corrections: Vec<Similarity>,
    /// Estimated (unsmoothed) camera path, frame 0 coordinates to frame `i` coordinates.
    pub camera_path: Vec<Similarity>,
    /// Uniform zoom about the image centre that keeps every output pixel inside the source.
    pub zoom: f64,
    pub zoom_limited: bool,
}

/// Estimates motion, smooths the path and plans the correction for `frames`.
pub fn plan_stabilization(
    frames: &[Frame],
    cfg: &StabilizeConfig,
) -> Result<StabilizationPlan, AiError> {
    cfg.validate()?;
    let (w, h) = common_size(frames)?;
    let estimates = estimate_path(frames, &cfg.motion)?;
    plan_from_motion(&estimates, w, h, cfg)
}

/// Plans from precomputed inter-frame motion (`estimates[i]` maps frame `i-1` to frame `i`).
pub fn plan_from_motion(
    estimates: &[MotionEstimate],
    width: u32,
    height: u32,
    cfg: &StabilizeConfig,
) -> Result<StabilizationPlan, AiError> {
    cfg.validate()?;
    if estimates.is_empty() {
        return Err(AiError::Empty("motion estimates"));
    }
    if width == 0 || height == 0 {
        return Err(AiError::InvalidParameter("frame size"));
    }
    let camera_path = camera_path(estimates);
    let (cx, cy) = (
        (f64::from(width) - 1.0) / 2.0,
        (f64::from(height) - 1.0) / 2.0,
    );
    let radius = cx.hypot(cy).max(1.0);
    let mut channels = decompose(&camera_path, cx, cy, radius);
    for ch in &mut channels {
        *ch = match cfg.smoothing {
            Smoothing::Gaussian { sigma_frames } => gaussian_smooth(ch, sigma_frames),
            Smoothing::L1Trend { lambda1, lambda2 } => l1_trend(ch, lambda1, lambda2),
        };
    }
    let corrections: Vec<Similarity> = (0..camera_path.len())
        .map(|i| {
            let smooth = Similarity::about(
                cx,
                cy,
                channels[0][i],
                channels[1][i],
                channels[2][i] / radius,
                (channels[3][i] / radius).exp(),
            );
            camera_path[i]
                .inverse()
                .map_or(Similarity::IDENTITY, |inv| smooth.compose(inv))
        })
        .collect();
    let (zoom, zoom_limited) = required_zoom(&corrections, width, height, cfg.max_zoom);
    Ok(StabilizationPlan {
        width,
        height,
        corrections,
        camera_path,
        zoom,
        zoom_limited,
    })
}

/// Composes inter-frame motion into the cumulative path; non-finite or degenerate steps count
/// as "no motion".
pub fn camera_path(estimates: &[MotionEstimate]) -> Vec<Similarity> {
    let mut path = Vec::with_capacity(estimates.len());
    let mut cumulative = Similarity::IDENTITY;
    for (i, e) in estimates.iter().enumerate() {
        if i > 0 {
            let step = if e.transform.is_finite() && e.transform.scale() > 1e-3 {
                e.transform
            } else {
                Similarity::IDENTITY
            };
            cumulative = step.compose(cumulative);
        }
        path.push(cumulative);
    }
    path
}

/// `[tx, ty, angle * r, ln(scale) * r]` per frame about `(cx, cy)`, with the angle unwrapped.
fn decompose(path: &[Similarity], cx: f64, cy: f64, radius: f64) -> [Vec<f64>; 4] {
    let mut out: [Vec<f64>; 4] = Default::default();
    let mut previous_angle = 0.0;
    for c in path {
        let (px, py) = c.apply(cx, cy);
        let mut angle = c.angle();
        while angle - previous_angle > std::f64::consts::PI {
            angle -= 2.0 * std::f64::consts::PI;
        }
        while angle - previous_angle < -std::f64::consts::PI {
            angle += 2.0 * std::f64::consts::PI;
        }
        previous_angle = angle;
        out[0].push(px - cx);
        out[1].push(py - cy);
        out[2].push(angle * radius);
        out[3].push(c.scale().max(1e-6).ln() * radius);
    }
    out
}

/// Gaussian smoothing with the kernel renormalized at the ends. `sigma <= 0` is a copy.
pub fn gaussian_smooth(x: &[f64], sigma: f64) -> Vec<f64> {
    if !(sigma.is_finite() && sigma > 1e-6) || x.len() < 2 {
        return x.to_vec();
    }
    let radius = (3.0 * sigma).ceil() as isize;
    let kernel: Vec<f64> = (-radius..=radius)
        .map(|d| (-(d * d) as f64 / (2.0 * sigma * sigma)).exp())
        .collect();
    (0..x.len() as isize)
        .map(|i| {
            let (mut acc, mut norm) = (0.0, 0.0);
            for (k, w) in kernel.iter().enumerate() {
                let j = i + k as isize - radius;
                if j >= 0 && (j as usize) < x.len() {
                    acc += w * x[j as usize];
                    norm += w;
                }
            }
            acc / norm
        })
        .collect()
}

fn diff1(x: &[f64]) -> Vec<f64> {
    x.windows(2).map(|w| w[1] - w[0]).collect()
}

fn diff2(x: &[f64]) -> Vec<f64> {
    x.windows(3).map(|w| w[0] - 2.0 * w[1] + w[2]).collect()
}

fn diff1_t(d: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![0.0; n];
    for (i, v) in d.iter().enumerate() {
        out[i] -= v;
        out[i + 1] += v;
    }
    out
}

fn diff2_t(d: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![0.0; n];
    for (i, v) in d.iter().enumerate() {
        out[i] += v;
        out[i + 1] -= 2.0 * v;
        out[i + 2] += v;
    }
    out
}

/// `(I + l1 D1ᵀ W1 D1 + l2 D2ᵀ W2 D2) x`.
fn normal_apply(x: &[f64], l1: f64, l2: f64, w1: &[f64], w2: &[f64]) -> Vec<f64> {
    let n = x.len();
    let d1: Vec<f64> = diff1(x).iter().zip(w1).map(|(d, w)| l1 * w * d).collect();
    let d2: Vec<f64> = diff2(x).iter().zip(w2).map(|(d, w)| l2 * w * d).collect();
    let (a, b) = (diff1_t(&d1, n), diff2_t(&d2, n));
    (0..n).map(|i| x[i] + a[i] + b[i]).collect()
}

fn conjugate_gradient(
    b: &[f64],
    start: &[f64],
    l1: f64,
    l2: f64,
    w1: &[f64],
    w2: &[f64],
) -> Vec<f64> {
    let mut x = start.to_vec();
    let ax = normal_apply(&x, l1, l2, w1, w2);
    let mut r: Vec<f64> = b.iter().zip(&ax).map(|(p, q)| p - q).collect();
    let mut p = r.clone();
    let mut rs = r.iter().map(|v| v * v).sum::<f64>();
    let tolerance = 1e-14 * b.iter().map(|v| v * v).sum::<f64>().max(1e-30);
    for _ in 0..500 {
        if rs <= tolerance {
            break;
        }
        let ap = normal_apply(&p, l1, l2, w1, w2);
        let denom = p.iter().zip(&ap).map(|(a, b)| a * b).sum::<f64>();
        if denom.abs() < 1e-30 {
            break;
        }
        let alpha = rs / denom;
        for i in 0..x.len() {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let rs_new = r.iter().map(|v| v * v).sum::<f64>();
        let beta = rs_new / rs;
        for i in 0..x.len() {
            p[i] = r[i] + beta * p[i];
        }
        rs = rs_new;
    }
    x
}

/// L1 trend filtering by iteratively reweighted least squares.
pub fn l1_trend(c: &[f64], lambda1: f64, lambda2: f64) -> Vec<f64> {
    let n = c.len();
    if n < 3 || (lambda1 <= 0.0 && lambda2 <= 0.0) {
        return c.to_vec();
    }
    let mut x = c.to_vec();
    for _ in 0..25 {
        let w1: Vec<f64> = diff1(&x).iter().map(|d| 1.0 / d.abs().max(1e-3)).collect();
        let w2: Vec<f64> = diff2(&x).iter().map(|d| 1.0 / d.abs().max(1e-3)).collect();
        let next = conjugate_gradient(c, &x, lambda1, lambda2, &w1, &w2);
        let change: f64 = next
            .iter()
            .zip(&x)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        x = next;
        if change < 1e-4 {
            break;
        }
    }
    x
}

/// Smallest zoom about the centre so that every output pixel of every frame samples inside the
/// source, clamped to `max_zoom`; the flag says whether the clamp was needed.
pub fn required_zoom(
    corrections: &[Similarity],
    width: u32,
    height: u32,
    max_zoom: f64,
) -> (f64, bool) {
    let (w, h) = (f64::from(width) - 1.0, f64::from(height) - 1.0);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let mut u_min: f64 = 1.0;
    for b in corrections {
        let Some(inv) = b.inverse() else { continue };
        let (sx, sy) = inv.apply(cx, cy);
        for (qx, qy) in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)] {
            let (dx, dy) = (
                inv.a * (qx - cx) - inv.b * (qy - cy),
                inv.b * (qx - cx) + inv.a * (qy - cy),
            );
            for (s, d, limit) in [(sx, dx, w), (sy, dy, h)] {
                if d > 1e-12 {
                    u_min = u_min.min((limit - s) / d);
                } else if d < -1e-12 {
                    u_min = u_min.min((0.0 - s) / d);
                }
            }
        }
    }
    let wanted = 1.0 / u_min.max(1e-6);
    (wanted.clamp(1.0, max_zoom), wanted > max_zoom)
}

/// Warps `frame` by `correction` followed by a zoom about the image centre. Output pixels that
/// fall outside the source replicate its border.
pub fn apply_correction(frame: &Frame, correction: &Similarity, zoom: f64) -> Frame {
    let (w, h) = (frame.width(), frame.height());
    let (cx, cy) = ((f64::from(w) - 1.0) / 2.0, (f64::from(h) - 1.0) / 2.0);
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let total = Similarity::about(cx, cy, 0.0, 0.0, 0.0, zoom).compose(*correction);
    let Some(inverse) = total.inverse() else {
        return frame.clone();
    };
    let mut data = Vec::with_capacity(frame.data().len());
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = inverse.apply(f64::from(x), f64::from(y));
            let px = sample_rgba(frame, sx as f32, sy as f32);
            data.extend_from_slice(&[to_u8(px[0]), to_u8(px[1]), to_u8(px[2]), to_u8(px[3])]);
        }
    }
    Frame::from_rgba(w, h, data).unwrap_or_else(|_| frame.clone())
}

/// Applies a whole plan to its frames.
pub fn apply_plan(frames: &[Frame], plan: &StabilizationPlan) -> Result<Vec<Frame>, AiError> {
    let (w, h) = common_size(frames)?;
    if (w, h) != (plan.width, plan.height) || frames.len() != plan.corrections.len() {
        return Err(AiError::InvalidParameter("plan"));
    }
    Ok(frames
        .iter()
        .zip(&plan.corrections)
        .map(|(f, c)| apply_correction(f, c, plan.zoom))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gray::Gray;
    use crate::testutil::{Rng, render, texture};

    const W: usize = 160;
    const H: usize = 120;

    struct Shake {
        frames: Vec<Frame>,
        poses: Vec<Similarity>,
    }

    fn shaky(n: usize, jitter_px: f32, jitter_rad: f32) -> (Gray, Shake) {
        let big = texture(460, 360, 77, 2.5);
        let mut rng = Rng::new(9);
        let base = Similarity::from_params(150.0, 120.0, 0.0, 1.0);
        let mut frames = Vec::new();
        let mut poses = Vec::new();
        for i in 0..n {
            let tx = 0.35 * i as f64 + f64::from(rng.signed() * jitter_px);
            let ty = 0.1 * i as f64 + f64::from(rng.signed() * jitter_px);
            let ang = f64::from(rng.signed() * jitter_rad);
            let pose = base.compose(Similarity::about(80.0, 60.0, tx, ty, ang, 1.0));
            frames.push(render(&big, pose, W, H));
            poses.push(pose);
        }
        (big, Shake { frames, poses })
    }

    fn high_pass_rms(x: &[f64]) -> f64 {
        let smooth: Vec<f64> = (0..x.len())
            .map(|i| {
                let lo = i.saturating_sub(7);
                let hi = (i + 8).min(x.len());
                x[lo..hi].iter().sum::<f64>() / (hi - lo) as f64
            })
            .collect();
        let core = 7..x.len() - 7;
        (core
            .clone()
            .map(|i| (x[i] - smooth[i]).powi(2))
            .sum::<f64>()
            / core.len() as f64)
            .sqrt()
    }

    /// Output camera pose series (x, y, angle*r) after applying `plan`.
    fn residual_series(shake: &Shake, plan: &StabilizationPlan) -> [Vec<f64>; 3] {
        let r = 100.0;
        let mut out: [Vec<f64>; 3] = Default::default();
        for (pose, corr) in shake.poses.iter().zip(&plan.corrections) {
            let out_pose = pose.compose(corr.inverse().unwrap());
            let (x, y) = out_pose.apply(79.5, 59.5);
            out[0].push(x);
            out[1].push(y);
            out[2].push(out_pose.angle() * r);
        }
        out
    }

    fn before_series(shake: &Shake) -> [Vec<f64>; 3] {
        let mut out: [Vec<f64>; 3] = Default::default();
        for p in &shake.poses {
            let (x, y) = p.apply(79.5, 59.5);
            out[0].push(x);
            out[1].push(y);
            out[2].push(p.angle() * 100.0);
        }
        out
    }

    fn assert_reduced(shake: &Shake, plan: &StabilizationPlan, min_reduction: f64) {
        let before = before_series(shake);
        let after = residual_series(shake, plan);
        for c in 0..3 {
            let (b, a) = (high_pass_rms(&before[c]), high_pass_rms(&after[c]));
            assert!(
                a <= (1.0 - min_reduction) * b,
                "channel {c}: before {b:.3} after {a:.3}"
            );
        }
    }

    #[test]
    fn gaussian_removes_at_least_80_percent_of_shake() {
        let (_, shake) = shaky(60, 4.0, 0.012);
        let plan = plan_stabilization(&shake.frames, &StabilizeConfig::default()).unwrap();
        assert_reduced(&shake, &plan, 0.8);
        assert!(plan.zoom >= 1.0 && plan.zoom < 1.5, "zoom {}", plan.zoom);
    }

    #[test]
    fn l1_trend_removes_at_least_80_percent_of_shake() {
        let (_, shake) = shaky(60, 4.0, 0.012);
        let cfg = StabilizeConfig {
            smoothing: Smoothing::L1Trend {
                lambda1: 1.0,
                lambda2: 30.0,
            },
            ..StabilizeConfig::default()
        };
        let plan = plan_stabilization(&shake.frames, &cfg).unwrap();
        assert_reduced(&shake, &plan, 0.8);
    }

    #[test]
    fn stabilized_pixels_move_less_between_frames() {
        let (_, shake) = shaky(40, 4.0, 0.0);
        let plan = plan_stabilization(&shake.frames, &StabilizeConfig::default()).unwrap();
        let out = apply_plan(&shake.frames, &plan).unwrap();
        let interior_diff = |frames: &[Frame]| -> f64 {
            let mut acc = 0.0;
            let mut n = 0.0;
            for pair in frames.windows(2).skip(5).take(30) {
                let (a, b) = (Gray::from_frame(&pair[0]), Gray::from_frame(&pair[1]));
                for y in 25..H - 25 {
                    for x in 25..W - 25 {
                        acc += f64::from((a.data()[y * W + x] - b.data()[y * W + x]).abs());
                        n += 1.0;
                    }
                }
            }
            acc / n
        };
        let (before, after) = (interior_diff(&shake.frames), interior_diff(&out));
        assert!(after < 0.4 * before, "before {before:.2} after {after:.2}");
    }

    #[test]
    fn steady_camera_needs_no_correction() {
        let big = texture(300, 240, 5, 2.5);
        let pose = Similarity::from_params(60.0, 60.0, 0.0, 1.0);
        let frames: Vec<Frame> = (0..8).map(|_| render(&big, pose, W, H)).collect();
        let plan = plan_stabilization(&frames, &StabilizeConfig::default()).unwrap();
        for c in &plan.corrections {
            assert!((c.tx.abs() + c.ty.abs() + (c.a - 1.0).abs() + c.b.abs()) < 0.05);
        }
        assert!((plan.zoom - 1.0).abs() < 0.01 && !plan.zoom_limited);
    }

    #[test]
    fn smoothers_behave() {
        assert_eq!(gaussian_smooth(&[1.0, 2.0], 0.0), vec![1.0, 2.0]);
        assert_eq!(gaussian_smooth(&[1.0], 3.0), vec![1.0]);
        assert_eq!(
            gaussian_smooth(&[1.0, 5.0, 3.0], f64::NAN),
            vec![1.0, 5.0, 3.0]
        );
        let line: Vec<f64> = (0..30).map(|i| f64::from(i) * 2.0).collect();
        let g = gaussian_smooth(&line, 3.0);
        assert!((g[15] - 30.0).abs() < 1e-6);
        let l1 = l1_trend(&line, 1.0, 20.0);
        for (a, b) in l1.iter().zip(&line) {
            assert!((a - b).abs() < 0.2, "{a} vs {b}");
        }
        assert_eq!(l1_trend(&[1.0, 2.0], 5.0, 5.0), vec![1.0, 2.0]);
        assert_eq!(l1_trend(&line, 0.0, 0.0), line);
        let mut rng = Rng::new(4);
        let noisy: Vec<f64> = (0..80).map(|_| f64::from(rng.signed()) * 3.0).collect();
        let smooth = l1_trend(&noisy, 1.0, 30.0);
        assert!(high_pass_rms(&smooth) < 0.2 * high_pass_rms(&noisy));
    }

    #[test]
    fn zoom_covers_borders_and_clamps() {
        let shift = Similarity::from_params(10.0, 0.0, 0.0, 1.0);
        let (z, limited) = required_zoom(&[shift], 101, 101, 2.0);
        assert!(!limited && (z - 1.25).abs() < 1e-6, "{z}");
        let (z, limited) = required_zoom(
            &[Similarity::from_params(60.0, 0.0, 0.0, 1.0)],
            101,
            101,
            1.5,
        );
        assert!(limited && z == 1.5);
        let (z, _) = required_zoom(&[Similarity::IDENTITY], 50, 50, 2.0);
        assert_eq!(z, 1.0);
        let rot = Similarity::about(50.0, 50.0, 0.0, 0.0, 0.1, 1.0);
        assert!(required_zoom(&[rot], 101, 101, 3.0).0 > 1.05);
        let degenerate = Similarity {
            a: 0.0,
            b: 0.0,
            tx: 0.0,
            ty: 0.0,
        };
        assert_eq!(required_zoom(&[degenerate], 10, 10, 2.0).0, 1.0);
    }

    #[test]
    fn apply_correction_shifts_and_guards() {
        let big = texture(100, 80, 2, 2.0);
        let f = render(&big, Similarity::IDENTITY, 64, 48);
        let same = apply_correction(&f, &Similarity::IDENTITY, 1.0);
        assert_eq!(same, f);
        let moved = apply_correction(&f, &Similarity::from_params(3.0, 0.0, 0.0, 1.0), 1.0);
        assert_eq!(moved.pixel(13, 10).unwrap(), f.pixel(10, 10).unwrap());
        let degenerate = Similarity {
            a: 0.0,
            b: 0.0,
            tx: 0.0,
            ty: 0.0,
        };
        assert_eq!(apply_correction(&f, &degenerate, 1.0), f);
        assert_eq!(apply_correction(&f, &Similarity::IDENTITY, f64::NAN), f);
        let zoomed = apply_correction(&f, &Similarity::IDENTITY, 2.0);
        assert_ne!(zoomed, f);
    }

    #[test]
    fn plan_validation_and_degenerate_motion() {
        let cfg = StabilizeConfig::default();
        let est = |t: Similarity| MotionEstimate {
            transform: t,
            tracked: 0,
            inliers: 0,
            confidence: 0.0,
        };
        assert!(plan_from_motion(&[], 10, 10, &cfg).is_err());
        assert!(plan_from_motion(&[est(Similarity::IDENTITY)], 0, 10, &cfg).is_err());
        let nan = Similarity {
            a: f64::NAN,
            ..Similarity::IDENTITY
        };
        let tiny = Similarity {
            a: 0.0,
            b: 0.0,
            tx: 0.0,
            ty: 0.0,
        };
        let plan = plan_from_motion(
            &[est(Similarity::IDENTITY), est(nan), est(tiny)],
            32,
            32,
            &cfg,
        )
        .unwrap();
        assert!(plan.corrections.iter().all(|c| c.is_finite()));
        let single = plan_from_motion(&[est(Similarity::IDENTITY)], 32, 32, &cfg).unwrap();
        assert_eq!(single.corrections.len(), 1);
        for bad in [
            StabilizeConfig {
                max_zoom: 0.5,
                ..StabilizeConfig::default()
            },
            StabilizeConfig {
                smoothing: Smoothing::Gaussian { sigma_frames: -1.0 },
                ..StabilizeConfig::default()
            },
            StabilizeConfig {
                smoothing: Smoothing::L1Trend {
                    lambda1: f64::NAN,
                    lambda2: 1.0,
                },
                ..StabilizeConfig::default()
            },
            StabilizeConfig {
                smoothing: Smoothing::L1Trend {
                    lambda1: 1.0,
                    lambda2: -1.0,
                },
                ..StabilizeConfig::default()
            },
        ] {
            assert!(plan_stabilization(&[], &bad).is_err());
        }
        assert!(apply_plan(&[Frame::new(4, 4).unwrap()], &plan).is_err());
        let ok = plan_from_motion(&[est(Similarity::IDENTITY)], 4, 4, &cfg).unwrap();
        assert_eq!(
            apply_plan(&[Frame::new(4, 4).unwrap()], &ok).unwrap().len(),
            1
        );
    }

    #[test]
    fn rotation_unwrap_in_decompose() {
        let a = Similarity::from_params(0.0, 0.0, 3.0, 1.0);
        let b = Similarity::from_params(0.0, 0.0, -3.0, 1.0);
        let ch = decompose(&[a, b], 0.0, 0.0, 1.0);
        assert!((ch[2][1] - (2.0 * std::f64::consts::PI - 3.0)).abs() < 1e-9);
    }
}
