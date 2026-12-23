//! Similarity transforms and global (camera) motion estimation between frames.

use crate::error::{AiError, check_range};
use crate::gray::{Gray, common_size};
use crate::lk::{LkConfig, Pyramid, Region, good_features, track_checked};
use rayon::prelude::*;
use reframe_frame::Frame;

/// `x' = a x - b y + tx`, `y' = b x + a y + ty`: rotation by `atan2(b, a)`, uniform scale
/// `hypot(a, b)` and translation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Similarity {
    pub a: f64,
    pub b: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Similarity {
    pub const IDENTITY: Similarity = Similarity {
        a: 1.0,
        b: 0.0,
        tx: 0.0,
        ty: 0.0,
    };

    pub fn from_params(tx: f64, ty: f64, angle: f64, scale: f64) -> Similarity {
        Similarity {
            a: scale * angle.cos(),
            b: scale * angle.sin(),
            tx,
            ty,
        }
    }

    /// Rotation/scale/translation applied about `(cx, cy)` instead of the origin.
    pub fn about(cx: f64, cy: f64, tx: f64, ty: f64, angle: f64, scale: f64) -> Similarity {
        let lin = Similarity::from_params(0.0, 0.0, angle, scale);
        let (rx, ry) = lin.apply(cx, cy);
        Similarity {
            tx: cx - rx + tx,
            ty: cy - ry + ty,
            ..lin
        }
    }

    pub fn scale(self) -> f64 {
        self.a.hypot(self.b)
    }

    pub fn angle(self) -> f64 {
        self.b.atan2(self.a)
    }

    pub fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x - self.b * y + self.tx,
            self.b * x + self.a * y + self.ty,
        )
    }

    /// How far the transform moves the point `(x, y)`: its translation when it is described about
    /// that point.
    pub fn offset_at(self, x: f64, y: f64) -> (f64, f64) {
        let (mx, my) = self.apply(x, y);
        (mx - x, my - y)
    }

    /// `self` after `first`: `(self ∘ first)(p) = self(first(p))`.
    pub fn compose(self, first: Similarity) -> Similarity {
        Similarity {
            a: self.a * first.a - self.b * first.b,
            b: self.a * first.b + self.b * first.a,
            tx: self.a * first.tx - self.b * first.ty + self.tx,
            ty: self.b * first.tx + self.a * first.ty + self.ty,
        }
    }

    /// `None` for a degenerate (zero-scale or non-finite) transform.
    pub fn inverse(self) -> Option<Similarity> {
        let d = self.a * self.a + self.b * self.b;
        if !(d.is_finite() && d > 1e-18) {
            return None;
        }
        let (a, b) = (self.a / d, -self.b / d);
        Some(Similarity {
            a,
            b,
            tx: -(a * self.tx - b * self.ty),
            ty: -(b * self.tx + a * self.ty),
        })
    }

    pub fn is_finite(self) -> bool {
        self.a.is_finite() && self.b.is_finite() && self.tx.is_finite() && self.ty.is_finite()
    }
}

/// Least-squares similarity mapping `src[i]` to `dst[i]`; `None` for fewer than two points or a
/// degenerate (coincident) source set.
pub fn fit_similarity(src: &[(f64, f64)], dst: &[(f64, f64)]) -> Option<Similarity> {
    let n = src.len().min(dst.len());
    if n < 2 {
        return None;
    }
    let inv = 1.0 / n as f64;
    let (mut sx, mut sy, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        sx += src[i].0;
        sy += src[i].1;
        dx += dst[i].0;
        dy += dst[i].1;
    }
    let (sx, sy, dx, dy) = (sx * inv, sy * inv, dx * inv, dy * inv);
    let (mut num_a, mut num_b, mut den) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (px, py) = (src[i].0 - sx, src[i].1 - sy);
        let (qx, qy) = (dst[i].0 - dx, dst[i].1 - dy);
        num_a += px * qx + py * qy;
        num_b += px * qy - py * qx;
        den += px * px + py * py;
    }
    if den < 1e-12 {
        return None;
    }
    let (a, b) = (num_a / den, num_b / den);
    let t = Similarity {
        a,
        b,
        tx: dx - (a * sx - b * sy),
        ty: dy - (b * sx + a * sy),
    };
    t.is_finite().then_some(t)
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % bound.max(1)
    }
}

/// Robust similarity fit: deterministic RANSAC over point pairs, then a refit on the inliers.
/// Returns the transform and the inlier mask.
pub fn ransac_similarity(
    src: &[(f64, f64)],
    dst: &[(f64, f64)],
    threshold: f64,
    iterations: usize,
) -> Option<(Similarity, Vec<bool>)> {
    let n = src.len().min(dst.len());
    if n < 2 {
        return None;
    }
    let residual = |t: &Similarity, i: usize| {
        let p = t.apply(src[i].0, src[i].1);
        (p.0 - dst[i].0).hypot(p.1 - dst[i].1)
    };
    let mut rng = Lcg(0x5DEE_CE66_D1CE_5EED);
    let mut best: Option<(usize, Similarity)> = None;
    let mut tries = iterations.max(1);
    if n == 2 {
        tries = 1;
    }
    for _ in 0..tries {
        let i = rng.next(n);
        let mut j = rng.next(n);
        if j == i {
            j = (i + 1) % n;
        }
        let Some(t) = fit_similarity(&[src[i], src[j]], &[dst[i], dst[j]]) else {
            continue;
        };
        let count = (0..n).filter(|&k| residual(&t, k) <= threshold).count();
        if best.is_none_or(|(c, _)| count > c) {
            best = Some((count, t));
        }
    }
    let (_, seed) = best?;
    let mut model = seed;
    let mut mask: Vec<bool> = (0..n).map(|k| residual(&model, k) <= threshold).collect();
    for _ in 0..2 {
        let (s, d): (Vec<_>, Vec<_>) = (0..n)
            .filter(|&k| mask[k])
            .map(|k| (src[k], dst[k]))
            .unzip();
        let Some(refit) = fit_similarity(&s, &d) else {
            break;
        };
        model = refit;
        mask = (0..n).map(|k| residual(&model, k) <= threshold).collect();
    }
    Some((model, mask))
}

#[derive(Debug, Clone, PartialEq)]
pub struct MotionConfig {
    /// Longest side of the analysis image.
    pub analysis_side: usize,
    pub pyramid_levels: usize,
    pub grid_x: usize,
    pub grid_y: usize,
    pub features_per_cell: usize,
    /// RANSAC inlier distance, in analysis pixels.
    pub inlier_threshold: f64,
    pub ransac_iterations: usize,
    pub lk: LkConfig,
}

impl Default for MotionConfig {
    fn default() -> MotionConfig {
        MotionConfig {
            analysis_side: 320,
            pyramid_levels: 4,
            grid_x: 6,
            grid_y: 4,
            features_per_cell: 3,
            inlier_threshold: 0.8,
            ransac_iterations: 120,
            lk: LkConfig::default(),
        }
    }
}

impl MotionConfig {
    pub(crate) fn validate(&self) -> Result<(), AiError> {
        if self.analysis_side < 16 {
            return Err(AiError::InvalidParameter("analysis_side"));
        }
        if self.pyramid_levels == 0
            || self.grid_x == 0
            || self.grid_y == 0
            || self.features_per_cell == 0
        {
            return Err(AiError::InvalidParameter("grid"));
        }
        check_range("inlier_threshold", self.inlier_threshold, 1e-6, 1e3)
    }
}

/// Motion of the camera content from one frame to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionEstimate {
    /// Maps pixel coordinates of the previous frame to the next, in full-resolution pixels.
    pub transform: Similarity,
    pub tracked: usize,
    pub inliers: usize,
    /// Inlier share of the tracked points; 0 when no motion could be estimated (identity).
    pub confidence: f32,
}

pub(crate) struct Prepared {
    pyramid: Pyramid,
    /// Full-resolution pixels per analysis pixel.
    factor: f64,
}

pub(crate) fn prepare(frame: &Frame, cfg: &MotionConfig) -> Result<Prepared, AiError> {
    let full = Gray::from_frame(frame);
    let longest = full.width().max(full.height());
    let (gray, factor) = if longest > cfg.analysis_side {
        let f = cfg.analysis_side as f64 / longest as f64;
        let w = ((full.width() as f64 * f).round() as usize).max(1);
        let h = ((full.height() as f64 * f).round() as usize).max(1);
        (
            full.resize(w, h)?,
            longest as f64 / cfg.analysis_side as f64,
        )
    } else {
        (full, 1.0)
    };
    Ok(Prepared {
        pyramid: Pyramid::build(&gray, cfg.pyramid_levels),
        factor,
    })
}

pub(crate) fn estimate_prepared(
    prev: &Prepared,
    next: &Prepared,
    cfg: &MotionConfig,
) -> MotionEstimate {
    let base = prev.pyramid.base();
    let (w, h) = (base.width(), base.height());
    let border = cfg.lk.radius + 2;
    let mut src = Vec::new();
    let mut dst = Vec::new();
    for gy in 0..cfg.grid_y {
        for gx in 0..cfg.grid_x {
            let region = Region {
                x0: gx * w / cfg.grid_x,
                y0: gy * h / cfg.grid_y,
                x1: (gx + 1) * w / cfg.grid_x,
                y1: (gy + 1) * h / cfg.grid_y,
            };
            for p in good_features(base, region, cfg.features_per_cell, 4, 0.05, border) {
                if let Some(q) = track_checked(&prev.pyramid, &next.pyramid, p, 0.6, &cfg.lk) {
                    src.push((f64::from(p.0), f64::from(p.1)));
                    dst.push((f64::from(q.0), f64::from(q.1)));
                }
            }
        }
    }
    let none = MotionEstimate {
        transform: Similarity::IDENTITY,
        tracked: src.len(),
        inliers: 0,
        confidence: 0.0,
    };
    let Some((model, mask)) =
        ransac_similarity(&src, &dst, cfg.inlier_threshold, cfg.ransac_iterations)
    else {
        return none;
    };
    let inliers = mask.iter().filter(|&&m| m).count();
    if inliers < 3 {
        return none;
    }
    // Analysis pixel centres relate to full-resolution ones by x = f * x_a + (f - 1) / 2.
    let f = prev.factor;
    let to_full = Similarity {
        a: f,
        b: 0.0,
        tx: (f - 1.0) / 2.0,
        ty: (f - 1.0) / 2.0,
    };
    let transform = match to_full.inverse() {
        Some(inv) => to_full.compose(model.compose(inv)),
        None => Similarity::IDENTITY,
    };
    MotionEstimate {
        transform,
        tracked: src.len(),
        inliers,
        confidence: inliers as f32 / src.len() as f32,
    }
}

/// Motion between two same-sized frames.
pub fn estimate_motion(
    prev: &Frame,
    next: &Frame,
    cfg: &MotionConfig,
) -> Result<MotionEstimate, AiError> {
    cfg.validate()?;
    common_size(&[prev.clone(), next.clone()])?;
    let (a, b) = (prepare(prev, cfg)?, prepare(next, cfg)?);
    Ok(estimate_prepared(&a, &b, cfg))
}

/// Motion of every frame relative to its predecessor (`result[0]` is the identity).
pub fn estimate_path(frames: &[Frame], cfg: &MotionConfig) -> Result<Vec<MotionEstimate>, AiError> {
    cfg.validate()?;
    common_size(frames)?;
    let prepared: Vec<Prepared> = frames
        .par_iter()
        .map(|f| prepare(f, cfg))
        .collect::<Result<_, _>>()?;
    let mut out = vec![MotionEstimate {
        transform: Similarity::IDENTITY,
        tracked: 0,
        inliers: 0,
        confidence: 1.0,
    }];
    let rest: Vec<MotionEstimate> = (1..prepared.len())
        .into_par_iter()
        .map(|i| estimate_prepared(&prepared[i - 1], &prepared[i], cfg))
        .collect();
    out.extend(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{render, texture};

    fn close(a: Similarity, b: Similarity, tol: f64) -> bool {
        (a.a - b.a).abs() < tol
            && (a.b - b.b).abs() < tol
            && (a.tx - b.tx).abs() < 20.0 * tol
            && (a.ty - b.ty).abs() < 20.0 * tol
    }

    #[test]
    fn similarity_algebra() {
        let t = Similarity::from_params(3.0, -2.0, 0.4, 1.3);
        assert!((t.scale() - 1.3).abs() < 1e-12 && (t.angle() - 0.4).abs() < 1e-12);
        let inv = t.inverse().unwrap();
        let p = t.apply(5.0, 7.0);
        let q = inv.apply(p.0, p.1);
        assert!((q.0 - 5.0).abs() < 1e-9 && (q.1 - 7.0).abs() < 1e-9);
        assert!(close(t.compose(inv), Similarity::IDENTITY, 1e-9));
        assert!(
            Similarity {
                a: 0.0,
                b: 0.0,
                tx: 1.0,
                ty: 1.0
            }
            .inverse()
            .is_none()
        );
        assert!(
            Similarity {
                a: f64::NAN,
                b: 0.0,
                tx: 0.0,
                ty: 0.0
            }
            .inverse()
            .is_none()
        );
        let about = Similarity::about(10.0, 10.0, 1.0, 2.0, 0.3, 1.1);
        let c = about.apply(10.0, 10.0);
        assert!((c.0 - 11.0).abs() < 1e-9 && (c.1 - 12.0).abs() < 1e-9);
        assert!(
            !Similarity {
                a: f64::INFINITY,
                ..Similarity::IDENTITY
            }
            .is_finite()
        );
    }

    #[test]
    fn fit_recovers_exact_transform() {
        let t = Similarity::from_params(4.0, -3.0, -0.2, 0.9);
        let src: Vec<(f64, f64)> = (0..8)
            .map(|i| (f64::from(i) * 7.0, f64::from(i * i % 5) * 9.0))
            .collect();
        let dst: Vec<(f64, f64)> = src.iter().map(|p| t.apply(p.0, p.1)).collect();
        assert!(close(fit_similarity(&src, &dst).unwrap(), t, 1e-9));
        assert!(fit_similarity(&src[..1], &dst[..1]).is_none());
        assert!(fit_similarity(&[(1.0, 1.0), (1.0, 1.0)], &[(0.0, 0.0), (5.0, 5.0)]).is_none());
    }

    #[test]
    fn ransac_rejects_outliers() {
        let t = Similarity::from_params(2.0, 5.0, 0.05, 1.02);
        let src: Vec<(f64, f64)> = (0..40)
            .map(|i| (f64::from(i % 8) * 11.0, f64::from(i / 8) * 13.0))
            .collect();
        let mut dst: Vec<(f64, f64)> = src.iter().map(|p| t.apply(p.0, p.1)).collect();
        for i in (0..40).step_by(5) {
            dst[i].0 += 40.0;
            dst[i].1 -= 25.0;
        }
        let (m, mask) = ransac_similarity(&src, &dst, 0.5, 100).unwrap();
        assert!(close(m, t, 1e-6));
        assert_eq!(mask.iter().filter(|&&b| !b).count(), 8);
        assert!(ransac_similarity(&src[..1], &dst[..1], 1.0, 10).is_none());
        let two = ransac_similarity(&src[..2], &dst[..2], 1.0, 10);
        assert!(two.is_some());
        assert!(
            ransac_similarity(&[(1.0, 1.0), (1.0, 1.0)], &[(1.0, 1.0), (2.0, 2.0)], 1.0, 5)
                .is_none()
        );
    }

    #[test]
    fn estimates_translation_rotation_and_scale() {
        let big = texture(420, 320, 21, 2.0);
        let (w, h) = (160usize, 120usize);
        let base = Similarity::about(210.0, 160.0, 0.0, 0.0, 0.0, 1.0);
        let center = |p: Similarity| {
            // frame coords -> big coords: translate frame centre (80, 60) to big centre
            let shift = Similarity::from_params(210.0 - 80.0, 160.0 - 60.0, 0.0, 1.0);
            shift.compose(p)
        };
        let _ = base;
        let ref_pose = center(Similarity::IDENTITY);
        let cfg = MotionConfig::default();
        let a = render(&big, ref_pose, w, h);
        // Frame b sees the scene through pose_b; points move from a to b by pose_b^-1 ∘ pose_a.
        for (tx, ty, ang, sc) in [
            (3.2, -1.7, 0.0, 1.0),
            (0.0, 0.0, 0.03, 1.0),
            (1.0, 2.0, 0.0, 1.04),
            (-4.0, 2.5, -0.02, 0.97),
        ] {
            let delta = Similarity::about(80.0, 60.0, tx, ty, ang, sc);
            let pose_b = ref_pose.compose(delta);
            let b = render(&big, pose_b, w, h);
            let est = estimate_motion(&a, &b, &cfg).unwrap();
            let truth = pose_b.inverse().unwrap().compose(ref_pose);
            let (ex, ey) = est.transform.apply(80.0, 60.0);
            let (gx, gy) = truth.apply(80.0, 60.0);
            assert!(
                (ex - gx).abs() < 0.15 && (ey - gy).abs() < 0.15,
                "centre {ex},{ey} vs {gx},{gy}"
            );
            assert!((est.transform.angle() - truth.angle()).abs() < 2e-3);
            assert!((est.transform.scale() - truth.scale()).abs() < 2e-3);
            assert!(est.confidence > 0.7 && est.inliers >= 20);
        }
    }

    #[test]
    fn path_and_degenerate_inputs() {
        let cfg = MotionConfig::default();
        let flat = Frame::filled(64, 48, [100, 100, 100, 255]).unwrap();
        let est = estimate_motion(&flat, &flat, &cfg).unwrap();
        assert_eq!(est.transform, Similarity::IDENTITY);
        assert_eq!(est.confidence, 0.0);
        let path = estimate_path(&[flat.clone(), flat.clone(), flat], &cfg).unwrap();
        assert_eq!(path.len(), 3);
        assert!(estimate_path(&[], &cfg).is_err());
        let tiny = Frame::filled(1, 1, [1, 2, 3, 255]).unwrap();
        assert_eq!(estimate_path(&[tiny.clone(), tiny], &cfg).unwrap().len(), 2);
        let other = Frame::filled(8, 8, [0, 0, 0, 255]).unwrap();
        assert!(estimate_motion(&other, &Frame::new(9, 8).unwrap(), &cfg).is_err());
        let bad = MotionConfig {
            analysis_side: 4,
            ..MotionConfig::default()
        };
        assert!(estimate_path(&[], &bad).is_err());
        assert!(
            MotionConfig {
                grid_x: 0,
                ..MotionConfig::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            MotionConfig {
                inlier_threshold: f64::NAN,
                ..MotionConfig::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn large_frames_are_analysed_at_reduced_size() {
        let big = texture(900, 700, 31, 3.0);
        let pose = Similarity::from_params(100.0, 100.0, 0.0, 1.0);
        let a = render(&big, pose, 640, 480);
        let b = render(
            &big,
            pose.compose(Similarity::from_params(7.0, -5.0, 0.0, 1.0)),
            640,
            480,
        );
        let est = estimate_motion(&a, &b, &MotionConfig::default()).unwrap();
        assert!(
            (est.transform.tx + 7.0).abs() < 0.3 && (est.transform.ty - 5.0).abs() < 0.3,
            "{est:?}"
        );
    }
}
