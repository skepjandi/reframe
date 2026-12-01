//! Dense optical flow: coarse-to-fine Horn-Schunck with image warping.
//!
//! The flow `f` from `a` to `b` satisfies `a(x) ~= b(x + f(x))`, so `b.warp(f.u, f.v)` rebuilds `a`.
//! Each pyramid level starts from the upsampled coarse flow, warps `b` with it and solves for the
//! remaining increment with Jacobi iterations of the Horn-Schunck energy, which handles motion
//! many times larger than the smoothness window of a single level.

use crate::error::{AiError, check_range};
use crate::gray::Gray;
use rayon::prelude::*;

/// Per-pixel displacement field.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowField {
    w: usize,
    h: usize,
    u: Vec<f32>,
    v: Vec<f32>,
}

impl FlowField {
    pub fn zero(w: usize, h: usize) -> Result<FlowField, AiError> {
        if w == 0 || h == 0 {
            return Err(AiError::BadBuffer { w, h, got: 0 });
        }
        Ok(FlowField {
            w,
            h,
            u: vec![0.0; w * h],
            v: vec![0.0; w * h],
        })
    }

    pub fn from_parts(w: usize, h: usize, u: Vec<f32>, v: Vec<f32>) -> Result<FlowField, AiError> {
        if w == 0 || h == 0 || u.len() != w * h || v.len() != w * h {
            return Err(AiError::BadBuffer {
                w,
                h,
                got: u.len().min(v.len()),
            });
        }
        Ok(FlowField { w, h, u, v })
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    pub fn u(&self) -> &[f32] {
        &self.u
    }

    pub fn v(&self) -> &[f32] {
        &self.v
    }

    /// Displacement at integer coordinates, clamped to the border.
    pub fn at(&self, x: isize, y: isize) -> (f32, f32) {
        let xc = x.clamp(0, self.w as isize - 1) as usize;
        let yc = y.clamp(0, self.h as isize - 1) as usize;
        let i = yc * self.w + xc;
        (self.u[i], self.v[i])
    }

    /// Bilinear displacement at continuous coordinates (clamped; non-finite gives zero).
    pub fn sample(&self, x: f32, y: f32) -> (f32, f32) {
        if !(x.is_finite() && y.is_finite()) {
            return (0.0, 0.0);
        }
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let (xi, yi) = (x.floor() as isize, y.floor() as isize);
        let (fx, fy) = (x - xi as f32, y - yi as f32);
        let a = self.at(xi, yi);
        let b = self.at(xi + 1, yi);
        let c = self.at(xi, yi + 1);
        let d = self.at(xi + 1, yi + 1);
        let mix = |p: f32, q: f32, r: f32, s: f32| {
            (p * (1.0 - fx) + q * fx) * (1.0 - fy) + (r * (1.0 - fx) + s * fx) * fy
        };
        (mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1))
    }

    /// Mean displacement over the whole field.
    pub fn mean(&self) -> (f32, f32) {
        let n = self.u.len() as f64;
        (
            (self.u.iter().map(|&v| f64::from(v)).sum::<f64>() / n) as f32,
            (self.v.iter().map(|&v| f64::from(v)).sum::<f64>() / n) as f32,
        )
    }

    /// Largest displacement magnitude.
    pub fn max_magnitude(&self) -> f32 {
        self.u
            .iter()
            .zip(&self.v)
            .map(|(u, v)| u.hypot(*v))
            .fold(0.0, f32::max)
    }

    /// 3x3 median of each component: removes the outliers that weakly textured pixels produce.
    fn median3(&mut self) {
        let med = |src: &[f32], w: usize, h: usize| -> Vec<f32> {
            let mut out = Vec::with_capacity(src.len());
            for y in 0..h as isize {
                for x in 0..w as isize {
                    let mut win = [0.0f32; 9];
                    let mut k = 0;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let xc = (x + dx).clamp(0, w as isize - 1) as usize;
                            let yc = (y + dy).clamp(0, h as isize - 1) as usize;
                            win[k] = src[yc * w + xc];
                            k += 1;
                        }
                    }
                    win.sort_by(f32::total_cmp);
                    out.push(win[4]);
                }
            }
            out
        };
        self.u = med(&self.u, self.w, self.h);
        self.v = med(&self.v, self.w, self.h);
    }

    /// Resizes to `w` x `h`, scaling the vectors by the size ratio.
    pub(crate) fn resized(&self, w: usize, h: usize) -> Result<FlowField, AiError> {
        let u = Gray::from_vec(self.w, self.h, self.u.clone())?.resize(w, h)?;
        let v = Gray::from_vec(self.w, self.h, self.v.clone())?.resize(w, h)?;
        let (sx, sy) = (w as f32 / self.w as f32, h as f32 / self.h as f32);
        FlowField::from_parts(
            w,
            h,
            u.data().iter().map(|x| x * sx).collect(),
            v.data().iter().map(|y| y * sy).collect(),
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlowConfig {
    /// Maximum pyramid depth; levels stop earlier once a side would drop below 16 pixels.
    pub levels: usize,
    /// Warps (re-linearizations) per level.
    pub warps: usize,
    /// Jacobi iterations per warp.
    pub iterations: usize,
    /// Smoothness weight (Horn-Schunck alpha, in grey levels).
    pub alpha: f32,
    /// Gaussian pre-blur sigma applied to both images.
    pub blur_sigma: f32,
}

impl Default for FlowConfig {
    fn default() -> FlowConfig {
        FlowConfig {
            levels: 6,
            warps: 5,
            iterations: 40,
            alpha: 8.0,
            blur_sigma: 1.0,
        }
    }
}

impl FlowConfig {
    fn validate(&self) -> Result<(), AiError> {
        if self.levels == 0 || self.levels > 12 {
            return Err(AiError::InvalidParameter("levels"));
        }
        if self.warps == 0 || self.warps > 20 {
            return Err(AiError::InvalidParameter("warps"));
        }
        if self.iterations == 0 || self.iterations > 1000 {
            return Err(AiError::InvalidParameter("iterations"));
        }
        check_range("alpha", f64::from(self.alpha), 1e-3, 1e4)?;
        check_range("blur_sigma", f64::from(self.blur_sigma), 0.0, 16.0)
    }
}

fn pyramid(g: &Gray, levels: usize) -> Vec<Gray> {
    let mut out = vec![g.clone()];
    while out.len() < levels {
        let last = &out[out.len() - 1];
        if last.width() < 32 || last.height() < 32 {
            break;
        }
        let next = last.downsample();
        out.push(next);
    }
    out
}

/// Dense flow from `a` to `b` (`a(x) ~= b(x + flow(x))`).
pub fn dense_flow(a: &Gray, b: &Gray, cfg: &FlowConfig) -> Result<FlowField, AiError> {
    cfg.validate()?;
    if a.width() != b.width() || a.height() != b.height() {
        return Err(AiError::SizeMismatch {
            index: 1,
            want_w: a.width() as u32,
            want_h: a.height() as u32,
            got_w: b.width() as u32,
            got_h: b.height() as u32,
        });
    }
    if a.width() < 3 || a.height() < 3 {
        return FlowField::zero(a.width(), a.height());
    }
    let pa = pyramid(&a.blur(cfg.blur_sigma), cfg.levels);
    let pb = pyramid(&b.blur(cfg.blur_sigma), cfg.levels);
    let mut flow: Option<FlowField> = None;
    for level in (0..pa.len()).rev() {
        let (la, lb) = (&pa[level], &pb[level]);
        let mut cur = match flow {
            Some(f) => f.resized(la.width(), la.height())?,
            None => FlowField::zero(la.width(), la.height())?,
        };
        if la.width() >= 3 && la.height() >= 3 {
            for _ in 0..cfg.warps {
                refine(la, lb, &mut cur, cfg);
                cur.median3();
            }
        }
        flow = Some(cur);
    }
    flow.ok_or(AiError::Empty("pyramid"))
}

/// One Horn-Schunck linearization around the current flow.
fn refine(a: &Gray, b: &Gray, flow: &mut FlowField, cfg: &FlowConfig) {
    let (w, h) = (a.width(), a.height());
    let warped = b.warp(&flow.u, &flow.v);
    let (ax, ay) = a.gradients();
    let (bx, by) = warped.gradients();
    let n = w * h;
    let mut ix = vec![0.0f32; n];
    let mut iy = vec![0.0f32; n];
    let mut it = vec![0.0f32; n];
    let mut denom = vec![0.0f32; n];
    let a2 = cfg.alpha * cfg.alpha;
    for i in 0..n {
        ix[i] = 0.5 * (ax.data()[i] + bx.data()[i]);
        iy[i] = 0.5 * (ay.data()[i] + by.data()[i]);
        it[i] = warped.data()[i] - a.data()[i];
        denom[i] = a2 + ix[i] * ix[i] + iy[i] * iy[i];
    }
    let mut du = vec![0.0f32; n];
    let mut dv = vec![0.0f32; n];
    let mut nu = vec![0.0f32; n];
    let mut nv = vec![0.0f32; n];
    // Smoothness acts on the total flow, so neighbours are averaged on `flow + d`.
    for _ in 0..cfg.iterations {
        let (fu, fv, cu, cv) = (&flow.u, &flow.v, &du, &dv);
        let (ix, iy, it, denom) = (&ix, &iy, &it, &denom);
        nu.par_chunks_mut(w)
            .zip(nv.par_chunks_mut(w))
            .enumerate()
            .for_each(|(y, (row_u, row_v))| {
                for x in 0..w {
                    let i = y * w + x;
                    let (xi, yi) = (x as isize, y as isize);
                    let mut su = 0.0;
                    let mut sv = 0.0;
                    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        let xc = (xi + dx).clamp(0, w as isize - 1) as usize;
                        let yc = (yi + dy).clamp(0, h as isize - 1) as usize;
                        let j = yc * w + xc;
                        su += fu[j] + cu[j];
                        sv += fv[j] + cv[j];
                    }
                    let ub = 0.25 * su - fu[i];
                    let vb = 0.25 * sv - fv[i];
                    let common = (ix[i] * ub + iy[i] * vb + it[i]) / denom[i];
                    row_u[x] = ub - ix[i] * common;
                    row_v[x] = vb - iy[i] * common;
                }
            });
        std::mem::swap(&mut du, &mut nu);
        std::mem::swap(&mut dv, &mut nv);
    }
    for i in 0..n {
        flow.u[i] += du[i];
        flow.v[i] += dv[i];
    }
}

/// Mean end-point error between two fields of equal size.
pub fn endpoint_error(a: &FlowField, b: &FlowField) -> Result<f32, AiError> {
    if a.w != b.w || a.h != b.h {
        return Err(AiError::BadBuffer {
            w: b.w,
            h: b.h,
            got: a.u.len(),
        });
    }
    let sum: f64 = (0..a.u.len())
        .map(|i| f64::from((a.u[i] - b.u[i]).hypot(a.v[i] - b.v[i])))
        .sum();
    Ok((sum / a.u.len() as f64) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{psnr, texture, view};

    fn cfg() -> FlowConfig {
        FlowConfig::default()
    }

    #[test]
    fn recovers_translation() {
        let big = texture(160, 140, 3, 2.5);
        let a = view(&big, 20.0, 20.0, 96, 80);
        for (dx, dy) in [
            (3.0f32, 0.0f32),
            (0.0, -4.0),
            (5.5, 2.5),
            (-6.0, 4.0),
            (8.0, 4.0),
        ] {
            let b = view(&big, 20.0 + dx, 20.0 + dy, 96, 80);
            let f = dense_flow(&a, &b, &cfg()).unwrap();
            // a(x) = big(x + 20) ; b(x + f) = big(x + f + 20 + d) => f = -d
            let (mut mu, mut mv, mut n) = (0.0f64, 0.0f64, 0.0f64);
            let mut errs = Vec::new();
            for y in 12..68 {
                for x in 12..84 {
                    let (fu, fv) = f.at(x, y);
                    mu += f64::from(fu);
                    mv += f64::from(fv);
                    n += 1.0;
                    errs.push((fu + dx).hypot(fv + dy));
                }
            }
            let (mu, mv) = (mu / n, mv / n);
            assert!(
                (mu + f64::from(dx)).abs() < 0.15 && (mv + f64::from(dy)).abs() < 0.15,
                "({dx},{dy}) -> ({mu},{mv})"
            );
            errs.sort_by(f32::total_cmp);
            let p95 = errs[errs.len() * 95 / 100];
            assert!(
                p95 < 0.8,
                "95th percentile interior error {p95} for ({dx},{dy})"
            );
        }
    }

    #[test]
    fn warping_reduces_error() {
        let big = texture(140, 120, 8, 2.5);
        let a = view(&big, 20.0, 20.0, 96, 80);
        let b = view(&big, 24.0, 23.0, 96, 80);
        let f = dense_flow(&a, &b, &cfg()).unwrap();
        let rebuilt = b.warp(f.u(), f.v());
        assert!(psnr(&rebuilt, &a) > psnr(&b, &a) + 10.0);
    }

    #[test]
    fn identical_images_have_zero_flow() {
        let a = texture(64, 48, 1, 2.0);
        let f = dense_flow(&a, &a, &cfg()).unwrap();
        assert!(f.max_magnitude() < 1e-3);
    }

    #[test]
    fn constant_images_stay_finite() {
        let a = Gray::new(40, 30, 100.0).unwrap();
        let f = dense_flow(&a, &a, &cfg()).unwrap();
        assert!(
            f.u()
                .iter()
                .chain(f.v())
                .all(|v| v.is_finite() && *v == 0.0)
        );
    }

    #[test]
    fn tiny_images_give_zero_flow() {
        let a = Gray::new(2, 2, 5.0).unwrap();
        let f = dense_flow(&a, &a, &cfg()).unwrap();
        assert_eq!((f.width(), f.height()), (2, 2));
        assert_eq!(f.max_magnitude(), 0.0);
        let one = Gray::new(1, 1, 5.0).unwrap();
        assert_eq!(dense_flow(&one, &one, &cfg()).unwrap().max_magnitude(), 0.0);
    }

    #[test]
    fn size_mismatch_and_bad_config() {
        let a = Gray::new(10, 10, 0.0).unwrap();
        let b = Gray::new(11, 10, 0.0).unwrap();
        assert!(matches!(
            dense_flow(&a, &b, &cfg()),
            Err(AiError::SizeMismatch { .. })
        ));
        for bad in [
            FlowConfig { levels: 0, ..cfg() },
            FlowConfig {
                levels: 13,
                ..cfg()
            },
            FlowConfig { warps: 0, ..cfg() },
            FlowConfig {
                iterations: 0,
                ..cfg()
            },
            FlowConfig {
                alpha: 0.0,
                ..cfg()
            },
            FlowConfig {
                alpha: f32::NAN,
                ..cfg()
            },
            FlowConfig {
                blur_sigma: -1.0,
                ..cfg()
            },
        ] {
            assert!(matches!(
                dense_flow(&a, &a, &bad),
                Err(AiError::InvalidParameter(_))
            ));
        }
    }

    #[test]
    fn field_accessors() {
        assert!(FlowField::zero(0, 3).is_err());
        assert!(FlowField::from_parts(2, 2, vec![0.0; 3], vec![0.0; 4]).is_err());
        let f = FlowField::from_parts(2, 1, vec![0.0, 2.0], vec![0.0, -4.0]).unwrap();
        assert_eq!(f.at(-5, 9), (0.0, 0.0));
        assert_eq!(f.at(1, 0), (2.0, -4.0));
        assert_eq!(f.sample(0.5, 0.0), (1.0, -2.0));
        assert_eq!(f.sample(f32::NAN, 0.0), (0.0, 0.0));
        assert_eq!(f.mean(), (1.0, -2.0));
        assert!((f.max_magnitude() - 20.0f32.sqrt()).abs() < 1e-6);
        let g = FlowField::zero(3, 1).unwrap();
        assert!(endpoint_error(&f, &g).is_err());
        assert_eq!(endpoint_error(&f, &f).unwrap(), 0.0);
    }

    #[test]
    fn deterministic() {
        let big = texture(100, 90, 4, 2.0);
        let a = view(&big, 5.0, 5.0, 64, 64);
        let b = view(&big, 8.0, 6.0, 64, 64);
        assert_eq!(
            dense_flow(&a, &b, &cfg()).unwrap(),
            dense_flow(&a, &b, &cfg()).unwrap()
        );
    }
}
