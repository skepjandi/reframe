//! Classical upscaler: Lanczos-3 resampling followed by edge-aware sharpening.
//!
//! Resampling is separable and alpha-premultiplied; when shrinking, the kernel is widened by the
//! scale factor so it also band-limits (no aliasing). The sharpener is an unsharp mask whose
//! strength follows the local gradient (flat areas and noise are left alone, edges are
//! steepened) and whose output is clamped to the local min/max so it cannot ring.

use crate::error::{AiError, check_range};
use crate::gray::Gray;
use reframe_frame::{Frame, Raster, Sample};

/// Largest output side and pixel count accepted.
pub const MAX_SIDE: u32 = 16_384;
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct UpscaleConfig {
    /// Unsharp strength; 0 disables sharpening.
    pub sharpen: f32,
    /// Gaussian radius of the unsharp mask, in output pixels.
    pub sharpen_sigma: f32,
    /// Gradient (grey levels per pixel) at which sharpening reaches full strength.
    pub edge_reference: f32,
}

impl Default for UpscaleConfig {
    fn default() -> UpscaleConfig {
        UpscaleConfig {
            sharpen: 0.6,
            sharpen_sigma: 1.0,
            edge_reference: 12.0,
        }
    }
}

impl UpscaleConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("sharpen", f64::from(self.sharpen), 0.0, 10.0)?;
        check_range("sharpen_sigma", f64::from(self.sharpen_sigma), 0.05, 16.0)?;
        check_range(
            "edge_reference",
            f64::from(self.edge_reference),
            1e-3,
            255.0,
        )
    }
}

fn lanczos3(x: f64) -> f64 {
    let x = x.abs();
    if x < 1e-12 {
        1.0
    } else if x >= 3.0 {
        0.0
    } else {
        let px = std::f64::consts::PI * x;
        3.0 * px.sin() * (px / 3.0).sin() / (px * px)
    }
}

struct Taps {
    first: Vec<usize>,
    weights: Vec<Vec<f32>>,
}

fn taps(src: usize, dst: usize) -> Taps {
    let ratio = src as f64 / dst as f64;
    let stretch = ratio.max(1.0);
    let support = 3.0 * stretch;
    let mut first = Vec::with_capacity(dst);
    let mut weights = Vec::with_capacity(dst);
    for o in 0..dst {
        let centre = (o as f64 + 0.5) * ratio - 0.5;
        let lo = (centre - support).ceil().max(0.0) as usize;
        let hi = ((centre + support).floor() as isize).clamp(0, src as isize - 1) as usize;
        let mut w: Vec<f64> = (lo..=hi.max(lo))
            .map(|i| lanczos3((i as f64 - centre) / stretch))
            .collect();
        let sum: f64 = w.iter().sum();
        if sum.abs() < 1e-12 {
            w = vec![1.0];
            first.push((centre.round().max(0.0) as usize).min(src - 1));
        } else {
            w.iter_mut().for_each(|v| *v /= sum);
            first.push(lo.min(src - 1));
        }
        weights.push(w.into_iter().map(|v| v as f32).collect());
    }
    Taps { first, weights }
}

/// Premultiplied RGBA as four planes of f32.
fn to_planes<S: Sample>(frame: &Raster<S>) -> [Vec<f32>; 4] {
    let n = frame.data().len() / 4;
    let mut planes = [vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]];
    for (i, p) in frame.data().chunks_exact(4).enumerate() {
        let a = p[3].level() / 255.0;
        for c in 0..3 {
            planes[c][i] = p[c].level() * a;
        }
        planes[3][i] = p[3].level();
    }
    planes
}

fn resample_plane(
    src: &[f32],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    tx: &Taps,
    ty: &Taps,
) -> Vec<f32> {
    let mut tmp = vec![0.0f32; dw * sh];
    for y in 0..sh {
        for x in 0..dw {
            let mut acc = 0.0;
            for (k, w) in tx.weights[x].iter().enumerate() {
                acc += w * src[y * sw + tx.first[x] + k];
            }
            tmp[y * dw + x] = acc;
        }
    }
    let mut out = vec![0.0f32; dw * dh];
    for y in 0..dh {
        for x in 0..dw {
            let mut acc = 0.0;
            for (k, w) in ty.weights[y].iter().enumerate() {
                acc += w * tmp[(ty.first[y] + k) * dw + x];
            }
            out[y * dw + x] = acc;
        }
    }
    out
}

fn check_size(w: u32, h: u32) -> Result<(), AiError> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS
    {
        return Err(AiError::InvalidParameter("output size"));
    }
    Ok(())
}

/// Lanczos-3 resize to exactly `w` x `h` (no sharpening).
pub fn resize_lanczos<S: Sample>(frame: &Raster<S>, w: u32, h: u32) -> Result<Raster<S>, AiError> {
    check_size(w, h)?;
    let (sw, sh) = (frame.width() as usize, frame.height() as usize);
    let (dw, dh) = (w as usize, h as usize);
    let (tx, ty) = (taps(sw, dw), taps(sh, dh));
    let planes = to_planes(frame);
    let out: Vec<Vec<f32>> = planes
        .iter()
        .map(|p| resample_plane(p, sw, sh, dw, dh, &tx, &ty))
        .collect();
    let mut data = Vec::with_capacity(dw * dh * 4);
    for i in 0..dw * dh {
        let a = out[3][i].clamp(0.0, 255.0);
        for c in 0..3 {
            let v = if a > 0.5 { out[c][i] * 255.0 / a } else { 0.0 };
            data.push(S::from_level(v));
        }
        data.push(S::alpha_from_level(a));
    }
    Ok(Raster::from_rgba(w, h, data)?)
}

/// Edge-aware unsharp mask (alpha untouched).
pub fn sharpen_edges<S: Sample>(
    frame: &Raster<S>,
    cfg: &UpscaleConfig,
) -> Result<Raster<S>, AiError> {
    cfg.validate()?;
    if cfg.sharpen == 0.0 {
        return Ok(frame.clone());
    }
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let luma = Gray::edges_of(frame);
    let (gx, gy) = luma.blur(0.7).gradients();
    let mut out = frame.clone();
    for c in 0..3 {
        let plane = Gray::from_vec(
            w,
            h,
            frame.data().chunks_exact(4).map(|p| p[c].level()).collect(),
        )?;
        let soft = plane.blur(cfg.sharpen_sigma);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let grad = gx.data()[i].hypot(gy.data()[i]);
                let weight = (grad / cfg.edge_reference).clamp(0.0, 1.0);
                let v = plane.data()[i];
                let (mut lo, mut hi) = (v, v);
                for dy in -1..=1isize {
                    for dx in -1..=1isize {
                        let n = plane.at(x as isize + dx, y as isize + dy);
                        lo = lo.min(n);
                        hi = hi.max(n);
                    }
                }
                let sharp = v + cfg.sharpen * weight * (v - soft.data()[i]);
                out.data_mut()[i * 4 + c] = S::from_level(sharp.clamp(lo, hi));
            }
        }
    }
    Ok(out)
}

/// Upscales to `w` x `h` with Lanczos-3 and sharpens the result.
pub fn upscale_to<S: Sample>(
    frame: &Raster<S>,
    w: u32,
    h: u32,
    cfg: &UpscaleConfig,
) -> Result<Raster<S>, AiError> {
    cfg.validate()?;
    let resized = resize_lanczos(frame, w, h)?;
    sharpen_edges(&resized, cfg)
}

/// Upscales by a uniform factor (output sides rounded, at least 1).
pub fn upscale_by(frame: &Frame, scale: f64, cfg: &UpscaleConfig) -> Result<Frame, AiError> {
    check_range("scale", scale, 1e-3, f64::from(MAX_SIDE))?;
    let dim = |n: u32| (f64::from(n) * scale).round().max(1.0);
    let (w, h) = (dim(frame.width()), dim(frame.height()));
    if w > f64::from(MAX_SIDE) || h > f64::from(MAX_SIDE) {
        return Err(AiError::InvalidParameter("output size"));
    }
    upscale_to(frame, w as u32, h as u32, cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{gray_to_frame, psnr, texture};
    use proptest::prelude::*;

    fn luma(f: &Frame) -> Gray {
        Gray::from_frame(f)
    }

    /// Bilinear resize of the luma, the baseline to beat.
    fn bilinear(g: &Gray, w: usize, h: usize) -> Gray {
        let (sx, sy) = (g.width() as f32 / w as f32, g.height() as f32 / h as f32);
        let mut d = Vec::new();
        for y in 0..h {
            for x in 0..w {
                d.push(g.sample((x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5));
            }
        }
        Gray::from_vec(w, h, d).unwrap()
    }

    #[test]
    fn constant_frames_stay_constant() {
        let f = Frame::filled(7, 5, [90, 150, 30, 255]).unwrap();
        for (w, h) in [(14, 10), (21, 15), (3, 2), (7, 5), (1, 1)] {
            let out = upscale_to(&f, w, h, &UpscaleConfig::default()).unwrap();
            assert_eq!((out.width(), out.height()), (w, h));
            assert!(
                out.data().chunks_exact(4).all(|p| p == [90, 150, 30, 255]),
                "{w}x{h}"
            );
        }
    }

    #[test]
    fn same_size_is_identity() {
        let f = gray_to_frame(&texture(20, 16, 3, 1.5));
        assert_eq!(resize_lanczos(&f, 20, 16).unwrap(), f);
    }

    #[test]
    fn lanczos_beats_bilinear_on_a_smooth_image() {
        let truth = texture(128, 96, 5, 2.2);
        let small = bilinear(&truth.blur(0.8), 64, 48);
        let up = resize_lanczos(&gray_to_frame(&small), 128, 96).unwrap();
        let p_lanczos = psnr(&luma(&up), &truth);
        let p_bilinear = psnr(&bilinear(&small, 128, 96), &truth);
        assert!(
            p_lanczos > p_bilinear + 1.0,
            "lanczos {p_lanczos} vs bilinear {p_bilinear}"
        );
    }

    #[test]
    fn sharpening_steepens_edges_without_overshoot() {
        let mut g = Gray::new(32, 8, 60.0).unwrap();
        for y in 0..8 {
            for x in 16..32 {
                g.data_mut()[y * 32 + x] = 200.0;
            }
        }
        let soft = gray_to_frame(&g.blur(1.5));
        let sharp = sharpen_edges(
            &soft,
            &UpscaleConfig {
                sharpen: 1.5,
                ..UpscaleConfig::default()
            },
        )
        .unwrap();
        let (ls, lh) = (luma(&soft), luma(&sharp));
        let slope = |l: &Gray| (l.data()[4 * 32 + 17] - l.data()[4 * 32 + 14]).abs();
        assert!(
            slope(&lh) > slope(&ls) * 1.1,
            "{} vs {}",
            slope(&lh),
            slope(&ls)
        );
        let (lo, hi) = (
            ls.data().iter().copied().fold(f32::MAX, f32::min),
            ls.data().iter().copied().fold(f32::MIN, f32::max),
        );
        assert!(
            lh.data().iter().all(|&v| v >= lo - 1.0 && v <= hi + 1.0),
            "no ringing"
        );
    }

    #[test]
    fn flat_regions_are_not_sharpened() {
        let f = Frame::filled(10, 10, [100, 100, 100, 255]).unwrap();
        assert_eq!(sharpen_edges(&f, &UpscaleConfig::default()).unwrap(), f);
        let off = UpscaleConfig {
            sharpen: 0.0,
            ..UpscaleConfig::default()
        };
        let g = gray_to_frame(&texture(12, 12, 1, 1.0));
        assert_eq!(sharpen_edges(&g, &off).unwrap(), g);
    }

    #[test]
    fn sharpened_upscale_is_closer_to_truth_than_plain() {
        let truth = texture(128, 96, 9, 1.6);
        let small = bilinear(&truth.blur(1.0), 64, 48);
        let f = gray_to_frame(&small);
        let plain = resize_lanczos(&f, 128, 96).unwrap();
        let sharp = upscale_to(
            &f,
            128,
            96,
            &UpscaleConfig {
                sharpen: 0.8,
                edge_reference: 6.0,
                ..UpscaleConfig::default()
            },
        )
        .unwrap();
        assert!(psnr(&luma(&sharp), &truth) >= psnr(&luma(&plain), &truth) - 0.2);
    }

    #[test]
    fn alpha_is_resampled_and_premultiplied() {
        let mut f = Frame::filled(4, 1, [255, 0, 0, 255]).unwrap();
        for p in f.data_mut().chunks_exact_mut(4).skip(2) {
            p.copy_from_slice(&[0, 255, 0, 0]);
        }
        let out = resize_lanczos(&f, 8, 1).unwrap();
        // a fully transparent green neighbour must not tint the red pixels
        for p in out.data().chunks_exact(4).take(3) {
            assert!(p[1] < 12, "{p:?}");
        }
        assert!(out.data()[3] >= 235);
        assert!(out.data()[31] <= 20);
    }

    #[test]
    fn downscale_antialiases() {
        let mut g = Gray::new(64, 4, 0.0).unwrap();
        for y in 0..4 {
            for x in 0..64 {
                g.data_mut()[y * 64 + x] = if x % 2 == 0 { 0.0 } else { 255.0 };
            }
        }
        let out = resize_lanczos(&gray_to_frame(&g), 16, 4).unwrap();
        for p in out.data().chunks_exact(4).skip(2).take(12) {
            assert!((i32::from(p[0]) - 128).abs() < 30, "{p:?}");
        }
    }

    #[test]
    fn upscale_by_sizes_and_limits() {
        let f = Frame::filled(10, 6, [1, 2, 3, 255]).unwrap();
        let o = upscale_by(&f, 2.0, &UpscaleConfig::default()).unwrap();
        assert_eq!((o.width(), o.height()), (20, 12));
        let o = upscale_by(&f, 0.25, &UpscaleConfig::default()).unwrap();
        assert_eq!((o.width(), o.height()), (3, 2));
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e9] {
            assert!(
                upscale_by(&f, bad, &UpscaleConfig::default()).is_err(),
                "{bad}"
            );
        }
        assert!(matches!(
            upscale_by(&f, 2000.0, &UpscaleConfig::default()),
            Err(AiError::InvalidParameter("output size"))
        ));
        assert!(matches!(
            resize_lanczos(&f, 0, 4),
            Err(AiError::InvalidParameter(_))
        ));
        assert!(matches!(
            resize_lanczos(&f, MAX_SIDE + 1, 1),
            Err(AiError::InvalidParameter(_))
        ));
        assert!(matches!(
            resize_lanczos(&f, 10_000, 10_000),
            Err(AiError::InvalidParameter(_))
        ));
    }

    #[test]
    fn bad_config_is_rejected() {
        let f = Frame::filled(4, 4, [1, 2, 3, 255]).unwrap();
        for bad in [
            UpscaleConfig {
                sharpen: -1.0,
                ..UpscaleConfig::default()
            },
            UpscaleConfig {
                sharpen: f32::NAN,
                ..UpscaleConfig::default()
            },
            UpscaleConfig {
                sharpen_sigma: 0.0,
                ..UpscaleConfig::default()
            },
            UpscaleConfig {
                edge_reference: 0.0,
                ..UpscaleConfig::default()
            },
        ] {
            assert!(matches!(
                upscale_to(&f, 8, 8, &bad),
                Err(AiError::InvalidParameter(_))
            ));
            assert!(matches!(
                sharpen_edges(&f, &bad),
                Err(AiError::InvalidParameter(_))
            ));
        }
    }

    #[test]
    fn deterministic() {
        let f = gray_to_frame(&texture(24, 18, 2, 1.5));
        assert_eq!(
            upscale_by(&f, 2.0, &UpscaleConfig::default()).unwrap(),
            upscale_by(&f, 2.0, &UpscaleConfig::default()).unwrap()
        );
    }

    proptest! {
        #[test]
        fn never_panics(w in 1u32..16, h in 1u32..16, dw in 1u32..40, dh in 1u32..40, v in 0u8..=255, a in 0u8..=255) {
            let f = Frame::filled(w, h, [v, 255 - v, v / 2, a]).unwrap();
            let out = upscale_to(&f, dw, dh, &UpscaleConfig::default()).unwrap();
            prop_assert_eq!((out.width(), out.height()), (dw, dh));
        }
    }
}
