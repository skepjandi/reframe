//! Colour matching: Reinhard statistics transfer in CIE L*a*b* and per-channel histogram matching.
//!
//! Reinhard, Ashikhmin, Gooch, Shirley (2001) match the mean and standard deviation of each Lab
//! channel of the source to the reference. Histogram matching builds a monotone 256-entry lookup
//! table per RGB channel so the source's cumulative distribution follows the reference's. Both
//! return parameters or a LUT; applying them is a separate cheap pass.

use crate::error::{AiError, check_range};
use reframe_frame::Frame;

const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];

fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn lab_f(t: f64) -> f64 {
    const D: f64 = 6.0 / 29.0;
    if t > D * D * D {
        t.cbrt()
    } else {
        t / (3.0 * D * D) + 4.0 / 29.0
    }
}

fn lab_f_inv(t: f64) -> f64 {
    const D: f64 = 6.0 / 29.0;
    if t > D {
        t * t * t
    } else {
        3.0 * D * D * (t - 4.0 / 29.0)
    }
}

/// sRGB bytes to CIE L*a*b* (D65).
pub fn rgb_to_lab(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|c| srgb_to_linear(f64::from(c) / 255.0));
    let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
    let z = 0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b;
    let (fx, fy, fz) = (
        lab_f(x / WHITE[0]),
        lab_f(y / WHITE[1]),
        lab_f(z / WHITE[2]),
    );
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIE L*a*b* (D65) to sRGB bytes, clipped to the gamut.
pub fn lab_to_rgb(lab: [f64; 3]) -> [u8; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let (x, y, z) = (
        WHITE[0] * lab_f_inv(fx),
        WHITE[1] * lab_f_inv(fy),
        WHITE[2] * lab_f_inv(fz),
    );
    let r = 3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z;
    let g = -0.969_266_0 * x + 1.876_010_8 * y + 0.041_556_0 * z;
    let b = 0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z;
    [r, g, b].map(|c| {
        (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

/// Mean and standard deviation of each Lab channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabStats {
    pub mean: [f64; 3],
    pub std: [f64; 3],
}

/// Lab statistics over the pixels with non-zero alpha.
pub fn lab_stats(frame: &Frame) -> Result<LabStats, AiError> {
    let (mut sum, mut sq, mut n) = ([0.0f64; 3], [0.0f64; 3], 0.0f64);
    for p in frame.data().chunks_exact(4).filter(|p| p[3] > 0) {
        let lab = rgb_to_lab([p[0], p[1], p[2]]);
        for c in 0..3 {
            sum[c] += lab[c];
            sq[c] += lab[c] * lab[c];
        }
        n += 1.0;
    }
    if n == 0.0 {
        return Err(AiError::Empty("opaque pixels"));
    }
    let mean = sum.map(|s| s / n);
    let std = [0, 1, 2].map(|c| (sq[c] / n - mean[c] * mean[c]).max(0.0).sqrt());
    Ok(LabStats { mean, std })
}

/// Per-channel affine map `out = (in - src.mean) * scale + dst.mean` in Lab.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReinhardParams {
    pub src_mean: [f64; 3],
    pub dst_mean: [f64; 3],
    pub scale: [f64; 3],
}

impl ReinhardParams {
    pub fn identity() -> ReinhardParams {
        ReinhardParams {
            src_mean: [0.0; 3],
            dst_mean: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

/// Parameters that move the colour statistics of `source` onto those of `reference`.
/// `max_scale` limits the contrast change (flat channels would otherwise explode).
pub fn reinhard_params(
    source: &Frame,
    reference: &Frame,
    max_scale: f64,
) -> Result<ReinhardParams, AiError> {
    check_range("max_scale", max_scale, 1.0, 1000.0)?;
    let (s, r) = (lab_stats(source)?, lab_stats(reference)?);
    let scale = [0, 1, 2].map(|c| {
        if s.std[c] < 1e-3 {
            1.0
        } else {
            (r.std[c] / s.std[c]).clamp(1.0 / max_scale, max_scale)
        }
    });
    Ok(ReinhardParams {
        src_mean: s.mean,
        dst_mean: r.mean,
        scale,
    })
}

/// Applies the parameters blended with the original by `strength` (0 = unchanged, 1 = full).
pub fn apply_reinhard(
    frame: &Frame,
    params: &ReinhardParams,
    strength: f64,
) -> Result<Frame, AiError> {
    check_range("strength", strength, 0.0, 1.0)?;
    let mut out = frame.clone();
    for p in out.data_mut().chunks_exact_mut(4) {
        let lab = rgb_to_lab([p[0], p[1], p[2]]);
        let mapped = [0, 1, 2].map(|c| {
            let full = (lab[c] - params.src_mean[c]) * params.scale[c] + params.dst_mean[c];
            lab[c] + (full - lab[c]) * strength
        });
        let rgb = lab_to_rgb(mapped);
        p[..3].copy_from_slice(&rgb);
    }
    Ok(out)
}

/// One lookup table per RGB channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistogramLut {
    pub tables: [[u8; 256]; 3],
}

impl HistogramLut {
    pub fn identity() -> HistogramLut {
        let mut t = [0u8; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = i as u8;
        }
        HistogramLut { tables: [t; 3] }
    }
}

fn cdf(frame: &Frame, channel: usize) -> Result<[f64; 256], AiError> {
    let mut hist = [0.0f64; 256];
    let mut n = 0.0;
    for p in frame.data().chunks_exact(4).filter(|p| p[3] > 0) {
        hist[usize::from(p[channel])] += 1.0;
        n += 1.0;
    }
    if n == 0.0 {
        return Err(AiError::Empty("opaque pixels"));
    }
    let mut acc = 0.0;
    for h in &mut hist {
        acc += *h / n;
        *h = acc;
    }
    Ok(hist)
}

/// Monotone lookup tables mapping the histogram of `source` onto that of `reference`.
pub fn histogram_match(source: &Frame, reference: &Frame) -> Result<HistogramLut, AiError> {
    let mut lut = HistogramLut::identity();
    for c in 0..3 {
        let (cs, cr) = (cdf(source, c)?, cdf(reference, c)?);
        let mut j = 0usize;
        for i in 0..256 {
            while j < 255 && cr[j] < cs[i] - 1e-12 {
                j += 1;
            }
            lut.tables[c][i] = j as u8;
        }
    }
    Ok(lut)
}

pub fn apply_lut(frame: &Frame, lut: &HistogramLut) -> Frame {
    let mut out = frame.clone();
    for p in out.data_mut().chunks_exact_mut(4) {
        for c in 0..3 {
            p[c] = lut.tables[c][usize::from(p[c])];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Rng, texture};
    use proptest::prelude::*;

    fn photo(seed: u64) -> Frame {
        let r = texture(48, 36, seed, 2.0);
        let g = texture(48, 36, seed + 1, 2.0);
        let b = texture(48, 36, seed + 2, 2.0);
        let mut data = Vec::new();
        for i in 0..48 * 36 {
            data.extend_from_slice(&[
                (40.0 + r.data()[i] * 0.6) as u8,
                (40.0 + g.data()[i] * 0.6) as u8,
                (40.0 + b.data()[i] * 0.6) as u8,
                255,
            ]);
        }
        Frame::from_rgba(48, 36, data).unwrap()
    }

    fn tinted(f: &Frame, mul: [f32; 3], add: [f32; 3]) -> Frame {
        let mut out = f.clone();
        for p in out.data_mut().chunks_exact_mut(4) {
            for c in 0..3 {
                p[c] = (f32::from(p[c]) * mul[c] + add[c])
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    fn stats_distance(a: &LabStats, b: &LabStats) -> f64 {
        (0..3)
            .map(|c| (a.mean[c] - b.mean[c]).abs() + (a.std[c] - b.std[c]).abs())
            .sum()
    }

    #[test]
    fn lab_known_values() {
        let white = rgb_to_lab([255, 255, 255]);
        assert!((white[0] - 100.0).abs() < 0.05 && white[1].abs() < 0.05 && white[2].abs() < 0.05);
        let black = rgb_to_lab([0, 0, 0]);
        assert!(black[0].abs() < 1e-9);
        let red = rgb_to_lab([255, 0, 0]);
        assert!(
            (red[0] - 53.24).abs() < 0.1
                && (red[1] - 80.09).abs() < 0.2
                && (red[2] - 67.2).abs() < 0.2,
            "{red:?}"
        );
        let grey = rgb_to_lab([119, 119, 119]);
        assert!((grey[0] - 50.0).abs() < 0.3 && grey[1].abs() < 0.05);
    }

    #[test]
    fn lab_round_trip_every_grey_and_corners() {
        for v in 0..=255u8 {
            assert_eq!(lab_to_rgb(rgb_to_lab([v, v, v])), [v, v, v]);
        }
        for r in [0u8, 255] {
            for g in [0u8, 255] {
                for b in [0u8, 255] {
                    assert_eq!(lab_to_rgb(rgb_to_lab([r, g, b])), [r, g, b]);
                }
            }
        }
        // out-of-gamut Lab clips instead of wrapping
        let _ = lab_to_rgb([100.0, 120.0, -120.0]);
        let _ = lab_to_rgb([f64::NAN, 0.0, 0.0]);
    }

    #[test]
    fn reinhard_pulls_statistics_to_the_reference() {
        let reference = photo(1);
        let source = tinted(&photo(1), [1.0, 0.7, 0.5], [10.0, 0.0, 0.0]);
        let before = stats_distance(
            &lab_stats(&source).unwrap(),
            &lab_stats(&reference).unwrap(),
        );
        let params = reinhard_params(&source, &reference, 10.0).unwrap();
        let out = apply_reinhard(&source, &params, 1.0).unwrap();
        let after = stats_distance(&lab_stats(&out).unwrap(), &lab_stats(&reference).unwrap());
        assert!(after < before * 0.1, "{before} -> {after}");
        assert!(after < 3.0, "residual {after}");
    }

    #[test]
    fn reinhard_identity_cases() {
        let f = photo(3);
        let p = reinhard_params(&f, &f, 10.0).unwrap();
        assert!(p.scale.iter().all(|s| (s - 1.0).abs() < 1e-9));
        let same = apply_reinhard(&f, &p, 1.0).unwrap();
        let worst = f
            .data()
            .iter()
            .zip(same.data())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 1, "worst channel diff {worst}");
        let none = apply_reinhard(&f, &reinhard_params(&f, &photo(9), 10.0).unwrap(), 0.0).unwrap();
        let worst = f
            .data()
            .iter()
            .zip(none.data())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 1);
        assert_eq!(ReinhardParams::identity().scale, [1.0; 3]);
        let id = apply_reinhard(&f, &ReinhardParams::identity(), 1.0).unwrap();
        assert!(
            f.data()
                .iter()
                .zip(id.data())
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );
    }

    #[test]
    fn reinhard_flat_source_and_scale_clamp() {
        let flat = Frame::filled(8, 8, [90, 90, 90, 255]).unwrap();
        let params = reinhard_params(&flat, &photo(2), 4.0).unwrap();
        assert_eq!(params.scale, [1.0; 3]);
        let low = tinted(&photo(2), [0.1, 0.1, 0.1], [20.0; 3]);
        let params = reinhard_params(&low, &photo(2), 2.0).unwrap();
        assert!(params.scale.iter().all(|&s| s <= 2.0 + 1e-12));
    }

    #[test]
    fn reinhard_errors() {
        let f = photo(1);
        let clear = Frame::filled(2, 2, [1, 2, 3, 0]).unwrap();
        assert!(matches!(lab_stats(&clear), Err(AiError::Empty(_))));
        assert!(matches!(
            reinhard_params(&clear, &f, 5.0),
            Err(AiError::Empty(_))
        ));
        assert!(matches!(
            reinhard_params(&f, &clear, 5.0),
            Err(AiError::Empty(_))
        ));
        assert!(matches!(
            reinhard_params(&f, &f, 0.5),
            Err(AiError::InvalidParameter(_))
        ));
        assert!(matches!(
            reinhard_params(&f, &f, f64::NAN),
            Err(AiError::InvalidParameter(_))
        ));
        let p = ReinhardParams::identity();
        assert!(matches!(
            apply_reinhard(&f, &p, 1.5),
            Err(AiError::InvalidParameter(_))
        ));
        assert!(matches!(
            apply_reinhard(&f, &p, f64::NAN),
            Err(AiError::InvalidParameter(_))
        ));
    }

    #[test]
    fn histogram_match_follows_reference_cdf() {
        let reference = photo(5);
        let source = tinted(&photo(6), [0.5, 0.8, 0.6], [30.0, 0.0, 60.0]);
        let lut = histogram_match(&source, &reference).unwrap();
        for c in 0..3 {
            assert!(lut.tables[c].windows(2).all(|w| w[0] <= w[1]), "monotone");
        }
        let out = apply_lut(&source, &lut);
        for c in 0..3 {
            let (co, cr) = (cdf(&out, c).unwrap(), cdf(&reference, c).unwrap());
            let ks = co
                .iter()
                .zip(&cr)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(ks < 0.05, "channel {c}: KS distance {ks}");
        }
    }

    #[test]
    fn histogram_match_identity_and_errors() {
        let f = photo(4);
        let lut = histogram_match(&f, &f).unwrap();
        let out = apply_lut(&f, &lut);
        assert_eq!(out, f);
        assert_eq!(apply_lut(&f, &HistogramLut::identity()), f);
        let clear = Frame::filled(2, 2, [1, 2, 3, 0]).unwrap();
        assert!(matches!(
            histogram_match(&clear, &f),
            Err(AiError::Empty(_))
        ));
        assert!(matches!(
            histogram_match(&f, &clear),
            Err(AiError::Empty(_))
        ));
    }

    #[test]
    fn histogram_match_extremes() {
        let black = Frame::filled(4, 4, [0, 0, 0, 255]).unwrap();
        let white = Frame::filled(4, 4, [255, 255, 255, 255]).unwrap();
        let lut = histogram_match(&black, &white).unwrap();
        assert_eq!(apply_lut(&black, &lut).data()[..3], [255, 255, 255]);
        let lut = histogram_match(&white, &black).unwrap();
        assert_eq!(apply_lut(&white, &lut).data()[..3], [0, 0, 0]);
    }

    #[test]
    fn alpha_is_preserved() {
        let mut f = photo(1);
        f.data_mut()[3] = 17;
        let p = reinhard_params(&f, &photo(2), 5.0).unwrap();
        assert_eq!(apply_reinhard(&f, &p, 1.0).unwrap().data()[3], 17);
        assert_eq!(
            apply_lut(&f, &histogram_match(&f, &photo(2)).unwrap()).data()[3],
            17
        );
    }

    proptest! {
        #[test]
        fn random_frames_never_panic(seed in 0u64..1000, w in 1u32..12, h in 1u32..12) {
            let mut rng = Rng::new(seed);
            let make = |rng: &mut Rng| {
                let data: Vec<u8> = (0..(w * h * 4) as usize).map(|i| if i % 4 == 3 { 255 } else { (rng.unit() * 255.0) as u8 }).collect();
                Frame::from_rgba(w, h, data).unwrap()
            };
            let (a, b) = (make(&mut rng), make(&mut rng));
            let p = reinhard_params(&a, &b, 8.0).unwrap();
            prop_assert!(p.scale.iter().all(|s| s.is_finite()));
            prop_assert_eq!(apply_reinhard(&a, &p, 1.0).unwrap().data().len(), a.data().len());
            let lut = histogram_match(&a, &b).unwrap();
            prop_assert!(lut.tables.iter().all(|t| t.windows(2).all(|w| w[0] <= w[1])));
        }

        #[test]
        fn lab_round_trip(r in 0u8..=255, g in 0u8..=255, b in 0u8..=255) {
            let back = lab_to_rgb(rgb_to_lab([r, g, b]));
            prop_assert!(back.iter().zip([r, g, b]).all(|(x, y)| x.abs_diff(y) <= 1));
        }
    }
}
