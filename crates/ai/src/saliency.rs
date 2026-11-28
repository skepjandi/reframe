//! Bottom-up saliency without a model: where would a viewer look?
//!
//! Three cues are combined into one 0..1 map at a reduced analysis size:
//! * spectral residual (Hou and Zhang, 2007): what is left of the log amplitude spectrum after
//!   subtracting its local average, transformed back; unusual structure on a regular background;
//! * colour contrast (Achanta et al., 2009): Lab distance of each pixel from the image mean after
//!   a small blur;
//! * motion energy: absolute luma change from the previous frame, blurred.

use crate::colormatch::rgb_to_lab;
use crate::error::{AiError, check_range};
use crate::fft::{Complex, fft2d};
use crate::gray::Gray;
use reframe_frame::Frame;

const SPECTRAL_SIDE: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct SaliencyConfig {
    /// Longest side of the returned map.
    pub analysis_side: usize,
    pub spectral_weight: f32,
    pub color_weight: f32,
    pub motion_weight: f32,
}

impl Default for SaliencyConfig {
    fn default() -> SaliencyConfig {
        SaliencyConfig {
            analysis_side: 96,
            spectral_weight: 1.0,
            color_weight: 1.0,
            motion_weight: 1.0,
        }
    }
}

impl SaliencyConfig {
    pub(crate) fn validate(&self) -> Result<(), AiError> {
        if !(8..=2048).contains(&self.analysis_side) {
            return Err(AiError::InvalidParameter("analysis_side"));
        }
        for (name, w) in [
            ("spectral_weight", self.spectral_weight),
            ("color_weight", self.color_weight),
            ("motion_weight", self.motion_weight),
        ] {
            check_range(name, f64::from(w), 0.0, 1000.0)?;
        }
        Ok(())
    }
}

fn analysis_size(w: usize, h: usize, side: usize) -> (usize, usize) {
    let scale = (side as f64 / w.max(h) as f64).min(1.0);
    (
        ((w as f64 * scale).round() as usize).max(1),
        ((h as f64 * scale).round() as usize).max(1),
    )
}

fn plane(frame: &Frame, c: usize) -> Result<Gray, AiError> {
    Gray::from_vec(
        frame.width() as usize,
        frame.height() as usize,
        frame
            .data()
            .chunks_exact(4)
            .map(|p| f32::from(p[c]))
            .collect(),
    )
}

/// Scales to 0..1 by the maximum; an all-zero (or non-finite) map stays zero.
fn normalize(g: &Gray) -> Gray {
    let max = g
        .data()
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0f32, f32::max);
    let data = g
        .data()
        .iter()
        .map(|&v| {
            if max > 1e-9 && v.is_finite() {
                (v / max).clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect();
    Gray::from_vec(g.width(), g.height(), data).unwrap_or_else(|_| g.clone())
}

/// Spectral residual saliency of a luma image, same size as the input, 0..1.
pub fn spectral_residual(g: &Gray) -> Result<Gray, AiError> {
    let (lo, hi) = g
        .data()
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    if (hi - lo).partial_cmp(&0.5) != Some(std::cmp::Ordering::Greater) {
        return Gray::new(g.width(), g.height(), 0.0);
    }
    let small = g.resize(SPECTRAL_SIDE, SPECTRAL_SIDE)?;
    let n = SPECTRAL_SIDE;
    let mut spec: Vec<Complex> = small
        .data()
        .iter()
        .map(|&v| Complex::new(f64::from(v), 0.0))
        .collect();
    fft2d(&mut spec, n, n, false)?;
    let log_amp: Vec<f64> = spec.iter().map(|c| (c.norm() + 1e-9).ln()).collect();
    let mut recon = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let mut avg = 0.0;
            for dy in [n - 1, 0, 1] {
                for dx in [n - 1, 0, 1] {
                    avg += log_amp[((y + dy) % n) * n + (x + dx) % n];
                }
            }
            let residual = log_amp[y * n + x] - avg / 9.0;
            let phase = spec[y * n + x].arg();
            let m = residual.exp();
            recon.push(Complex::new(m * phase.cos(), m * phase.sin()));
        }
    }
    fft2d(&mut recon, n, n, true)?;
    let energy = Gray::from_vec(
        n,
        n,
        recon
            .iter()
            .map(|c| (c.re * c.re + c.im * c.im) as f32)
            .collect(),
    )?
    .blur(2.0);
    Ok(normalize(&energy.resize(g.width(), g.height())?))
}

/// Lab distance from the mean colour of a slightly blurred copy, 0..1.
pub fn color_contrast(frame: &Frame, w: usize, h: usize) -> Result<Gray, AiError> {
    let planes = [plane(frame, 0)?, plane(frame, 1)?, plane(frame, 2)?];
    let small: Vec<Gray> = planes
        .iter()
        .map(|p| p.resize(w, h).map(|g| g.blur(1.0)))
        .collect::<Result<_, _>>()?;
    let labs: Vec<[f64; 3]> = (0..w * h)
        .map(|i| rgb_to_lab([0, 1, 2].map(|c| small[c].data()[i].round().clamp(0.0, 255.0) as u8)))
        .collect();
    let mean = [0, 1, 2].map(|c| labs.iter().map(|l| l[c]).sum::<f64>() / labs.len() as f64);
    let dist = labs
        .iter()
        .map(|l| {
            ((l[0] - mean[0]).powi(2) + (l[1] - mean[1]).powi(2) + (l[2] - mean[2]).powi(2)).sqrt()
                as f32
        })
        .collect();
    Ok(normalize(&Gray::from_vec(w, h, dist)?))
}

/// Blurred absolute luma difference between two same-size frames at `w` x `h`, 0..1.
pub fn motion_energy(prev: &Frame, next: &Frame, w: usize, h: usize) -> Result<Gray, AiError> {
    if prev.width() != next.width() || prev.height() != next.height() {
        return Err(AiError::SizeMismatch {
            index: 1,
            want_w: prev.width(),
            want_h: prev.height(),
            got_w: next.width(),
            got_h: next.height(),
        });
    }
    let a = Gray::from_frame(prev).resize(w, h)?;
    let b = Gray::from_frame(next).resize(w, h)?;
    let diff = a
        .data()
        .iter()
        .zip(b.data())
        .map(|(x, y)| (x - y).abs())
        .collect();
    Ok(normalize(&Gray::from_vec(w, h, diff)?.blur(1.5)))
}

/// Combined saliency of `frame` at the analysis size; `prev` adds the motion cue.
pub fn saliency_map(
    frame: &Frame,
    prev: Option<&Frame>,
    cfg: &SaliencyConfig,
) -> Result<Gray, AiError> {
    cfg.validate()?;
    let (w, h) = analysis_size(
        frame.width() as usize,
        frame.height() as usize,
        cfg.analysis_side,
    );
    let luma = Gray::from_frame(frame).resize(w, h)?;
    let mut acc = vec![0.0f32; w * h];
    let mut total = 0.0f32;
    if cfg.spectral_weight > 0.0 {
        let s = spectral_residual(&luma)?;
        acc.iter_mut()
            .zip(s.data())
            .for_each(|(a, v)| *a += cfg.spectral_weight * v);
        total += cfg.spectral_weight;
    }
    if cfg.color_weight > 0.0 {
        let c = color_contrast(frame, w, h)?;
        acc.iter_mut()
            .zip(c.data())
            .for_each(|(a, v)| *a += cfg.color_weight * v);
        total += cfg.color_weight;
    }
    if let (Some(p), true) = (prev, cfg.motion_weight > 0.0) {
        let m = motion_energy(p, frame, w, h)?;
        acc.iter_mut()
            .zip(m.data())
            .for_each(|(a, v)| *a += cfg.motion_weight * v);
        total += cfg.motion_weight;
    }
    if total > 0.0 {
        acc.iter_mut().for_each(|a| *a /= total);
    }
    Ok(normalize(&Gray::from_vec(w, h, acc)?))
}

/// Saliency-weighted centroid of `map` in map pixels, using weights `v^power` (power sharpens the
/// pull of the peaks). `None` for a map with no saliency at all.
pub fn weighted_centroid(map: &Gray, power: f32) -> Option<(f32, f32)> {
    let (mut sx, mut sy, mut sw) = (0.0f64, 0.0f64, 0.0f64);
    for y in 0..map.height() {
        for x in 0..map.width() {
            let w = f64::from(map.data()[y * map.width() + x].max(0.0).powf(power));
            sx += w * x as f64;
            sy += w * y as f64;
            sw += w;
        }
    }
    (sw > 1e-12).then(|| ((sx / sw) as f32, (sy / sw) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{gray_to_frame, texture};
    use proptest::prelude::*;

    /// Dark smooth background with one bright textured square at `(x0, y0)`.
    pub(crate) fn scene(w: usize, h: usize, x0: usize, y0: usize, side: usize) -> Frame {
        let bg = texture(w, h, 77, 6.0);
        let obj = texture(side, side, 5, 1.2);
        let mut g =
            Gray::from_vec(w, h, bg.data().iter().map(|v| 30.0 + v * 0.1).collect()).unwrap();
        for y in 0..side {
            for x in 0..side {
                if x0 + x < w && y0 + y < h {
                    g.data_mut()[(y0 + y) * w + x0 + x] = 120.0 + obj.data()[y * side + x] * 0.5;
                }
            }
        }
        gray_to_frame(&g)
    }

    #[test]
    fn spectral_residual_finds_the_odd_object() {
        let f = scene(128, 96, 80, 20, 16);
        let s = spectral_residual(&Gray::from_frame(&f)).unwrap();
        assert_eq!((s.width(), s.height()), (128, 96));
        let (cx, cy) = weighted_centroid(&s, 4.0).unwrap();
        assert!(
            (cx - 88.0).abs() < 22.0 && (cy - 28.0).abs() < 22.0,
            "centroid {cx},{cy}"
        );
    }

    #[test]
    fn color_contrast_marks_the_odd_colour() {
        let mut f = Frame::filled(64, 48, [20, 40, 160, 255]).unwrap();
        for y in 10..20 {
            for x in 40..52 {
                let i = (y * 64 + x) * 4;
                f.data_mut()[i..i + 4].copy_from_slice(&[240, 200, 20, 255]);
            }
        }
        let s = color_contrast(&f, 64, 48).unwrap();
        assert!(s.data()[15 * 64 + 46] > 0.9);
        assert!(s.data()[40 * 64 + 5] < 0.3);
    }

    #[test]
    fn motion_energy_marks_change() {
        let a = scene(64, 48, 10, 10, 10);
        let b = scene(64, 48, 30, 10, 10);
        let m = motion_energy(&a, &b, 64, 48).unwrap();
        assert!(m.data()[15 * 64 + 35] > 0.5 || m.data()[15 * 64 + 15] > 0.5);
        assert!(m.data()[40 * 64 + 50] < 0.05);
        let still = motion_energy(&a, &a, 64, 48).unwrap();
        assert!(still.data().iter().all(|&v| v == 0.0));
        let other = Frame::filled(8, 8, [0; 4]).unwrap();
        assert!(matches!(
            motion_energy(&a, &other, 8, 8),
            Err(AiError::SizeMismatch { .. })
        ));
    }

    #[test]
    fn combined_map_is_normalized_and_peaks_on_object() {
        let prev = scene(160, 90, 30, 30, 18);
        let cur = scene(160, 90, 40, 30, 18);
        let cfg = SaliencyConfig::default();
        let s = saliency_map(&cur, Some(&prev), &cfg).unwrap();
        assert_eq!((s.width(), s.height()), (96, 54));
        let max = s.data().iter().copied().fold(0.0, f32::max);
        assert!((max - 1.0).abs() < 1e-6);
        let (cx, cy) = weighted_centroid(&s, 4.0).unwrap();
        // object centre in map pixels: (49, 39) * 0.6
        assert!(
            (cx - 29.4).abs() < 12.0 && (cy - 23.4).abs() < 10.0,
            "centroid {cx},{cy}"
        );
        let no_prev = saliency_map(&cur, None, &cfg).unwrap();
        assert_eq!((no_prev.width(), no_prev.height()), (96, 54));
    }

    #[test]
    fn flat_frame_has_no_saliency() {
        let f = Frame::filled(40, 30, [90, 90, 90, 255]).unwrap();
        let s = saliency_map(&f, Some(&f), &SaliencyConfig::default()).unwrap();
        assert!(s.data().iter().all(|&v| v == 0.0));
        assert_eq!(weighted_centroid(&s, 2.0), None);
    }

    #[test]
    fn weights_select_cues_and_validate() {
        let f = scene(64, 48, 20, 10, 12);
        let none = SaliencyConfig {
            spectral_weight: 0.0,
            color_weight: 0.0,
            motion_weight: 0.0,
            ..SaliencyConfig::default()
        };
        assert!(
            saliency_map(&f, Some(&f), &none)
                .unwrap()
                .data()
                .iter()
                .all(|&v| v == 0.0)
        );
        let only_color = SaliencyConfig {
            spectral_weight: 0.0,
            motion_weight: 0.0,
            ..SaliencyConfig::default()
        };
        assert!(
            saliency_map(&f, None, &only_color)
                .unwrap()
                .data()
                .iter()
                .any(|&v| v > 0.5)
        );
        for bad in [
            SaliencyConfig {
                analysis_side: 4,
                ..SaliencyConfig::default()
            },
            SaliencyConfig {
                analysis_side: 5000,
                ..SaliencyConfig::default()
            },
            SaliencyConfig {
                spectral_weight: -1.0,
                ..SaliencyConfig::default()
            },
            SaliencyConfig {
                color_weight: f32::NAN,
                ..SaliencyConfig::default()
            },
        ] {
            assert!(matches!(
                saliency_map(&f, None, &bad),
                Err(AiError::InvalidParameter(_))
            ));
        }
    }

    #[test]
    fn tiny_frames_work() {
        for (w, h) in [(1, 1), (2, 3), (9, 1)] {
            let f = Frame::filled(w, h, [10, 20, 30, 255]).unwrap();
            let s = saliency_map(&f, Some(&f), &SaliencyConfig::default()).unwrap();
            assert_eq!(s.width() * s.height(), (w * h) as usize);
        }
    }

    #[test]
    fn normalize_handles_non_finite() {
        let g = Gray::from_vec(2, 1, vec![f32::NAN, 4.0]).unwrap();
        assert_eq!(normalize(&g).data(), &[0.0, 1.0]);
    }

    proptest! {
        #[test]
        fn never_panics(w in 1u32..40, h in 1u32..40, seed in 0u8..=255) {
            let data: Vec<u8> = (0..(w * h * 4) as usize).map(|i| (i as u8).wrapping_mul(seed).wrapping_add(i as u8 >> 2)).collect();
            let f = Frame::from_rgba(w, h, data).unwrap();
            let s = saliency_map(&f, Some(&f), &SaliencyConfig::default()).unwrap();
            prop_assert!(s.data().iter().all(|v| (0.0..=1.0).contains(v)));
        }
    }
}
