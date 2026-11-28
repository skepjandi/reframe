//! Separable resize for previews and proxies, filtered in **linear light** on premultiplied
//! values (so averaging is physically correct and transparent pixels carry no colour).

use rayon::prelude::*;
use reframe_frame::Frame;

use crate::color::{linear_to_srgb_u8, srgb_to_linear};
use crate::error::EngineError;
use crate::util::{build_frame, check_dims};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeFilter {
    /// Box filter over the exact source area each destination pixel covers.
    Area,
    Lanczos3,
}

struct Taps {
    start: usize,
    weights: Vec<f32>,
}

fn lanczos3(x: f64) -> f64 {
    let x = x.abs();
    if x >= 3.0 {
        0.0
    } else if x < 1e-9 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        3.0 * px.sin() * (px / 3.0).sin() / (px * px)
    }
}

fn axis_taps(src_len: u32, dst_len: u32, filter: ResizeFilter) -> Vec<Taps> {
    let scale = f64::from(src_len) / f64::from(dst_len);
    let last = src_len as usize - 1;
    (0..dst_len)
        .map(|i| {
            let center = (f64::from(i) + 0.5) * scale;
            let (lo, hi) = match filter {
                ResizeFilter::Area => (f64::from(i) * scale, (f64::from(i) + 1.0) * scale),
                ResizeFilter::Lanczos3 => {
                    let support = 3.0 * scale.max(1.0);
                    (center - support, center + support)
                }
            };
            let first = (lo.floor().max(0.0) as usize).min(last);
            let end = (hi.ceil().max(1.0) as usize).min(src_len as usize);
            let mut weights: Vec<f32> = (first..end)
                .map(|j| {
                    let w = match filter {
                        ResizeFilter::Area => {
                            let a = (j as f64).max(lo);
                            let b = ((j + 1) as f64).min(hi);
                            (b - a).max(0.0)
                        }
                        ResizeFilter::Lanczos3 => {
                            lanczos3((j as f64 + 0.5 - center) / scale.max(1.0))
                        }
                    };
                    w as f32
                })
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum.abs() > 1e-12 {
                for w in &mut weights {
                    *w /= sum;
                }
            } else {
                weights = vec![1.0];
            }
            Taps {
                start: first,
                weights,
            }
        })
        .collect()
}

/// Resizes to `width` x `height`. Equal size returns a copy.
pub fn resize(
    src: &Frame,
    width: u32,
    height: u32,
    filter: ResizeFilter,
) -> Result<Frame, EngineError> {
    check_dims(width, height)?;
    if src.width() == width && src.height() == height {
        return Ok(src.clone());
    }
    let h_taps = axis_taps(src.width(), width, filter);
    let v_taps = axis_taps(src.height(), height, filter);
    let (sw, sh, dw) = (src.width() as usize, src.height() as usize, width as usize);
    let src_data = src.data();

    let mut mid = vec![0.0f32; dw * sh * 4];
    mid.par_chunks_mut(dw * 4).enumerate().for_each(|(y, row)| {
        let line = &src_data[y * sw * 4..(y + 1) * sw * 4];
        for (x, taps) in h_taps.iter().enumerate() {
            let mut acc = [0.0f32; 4];
            for (k, w) in taps.weights.iter().enumerate() {
                let i = (taps.start + k) * 4;
                let a = f32::from(line[i + 3]) / 255.0;
                acc[0] += w * srgb_to_linear(line[i]) * a;
                acc[1] += w * srgb_to_linear(line[i + 1]) * a;
                acc[2] += w * srgb_to_linear(line[i + 2]) * a;
                acc[3] += w * a;
            }
            row[x * 4..x * 4 + 4].copy_from_slice(&acc);
        }
    });

    build_frame(width, height, |y, out_row| {
        let taps = &v_taps[y as usize];
        for x in 0..dw {
            let mut acc = [0.0f32; 4];
            for (k, w) in taps.weights.iter().enumerate() {
                let i = ((taps.start + k) * dw + x) * 4;
                for c in 0..4 {
                    acc[c] += w * mid[i + c];
                }
            }
            let a = acc[3].clamp(0.0, 1.0);
            let px = if a <= 0.0 {
                [0, 0, 0, 0]
            } else {
                let enc = |v: f32| linear_to_srgb_u8((v / a).clamp(0.0, 1.0));
                [
                    enc(acc[0]),
                    enc(acc[1]),
                    enc(acc[2]),
                    crate::color::to_u8(a),
                ]
            };
            out_row[x * 4..x * 4 + 4].copy_from_slice(&px);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{linear_gradient, noise};
    use proptest::prelude::*;

    #[test]
    fn same_size_is_a_copy() {
        let f = noise(5, 4, 1).unwrap();
        for filter in [ResizeFilter::Area, ResizeFilter::Lanczos3] {
            assert_eq!(resize(&f, 5, 4, filter).unwrap(), f);
        }
    }

    #[test]
    fn constant_colour_is_preserved_exactly() {
        let f = Frame::filled(17, 13, [12, 200, 99, 255]).unwrap();
        for filter in [ResizeFilter::Area, ResizeFilter::Lanczos3] {
            for (w, h) in [(5, 3), (1, 1), (40, 30), (17, 1), (9, 26)] {
                let out = resize(&f, w, h, filter).unwrap();
                assert!(
                    out.data().chunks_exact(4).all(|p| p == [12, 200, 99, 255]),
                    "{filter:?} {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn area_downscale_by_two_averages_in_linear_light() {
        let f = Frame::from_rgba(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        let out = resize(&f, 1, 1, ResizeFilter::Area).unwrap();
        // average of linear 0 and 1 is 0.5 linear -> sRGB 188
        assert_eq!(out.pixel(0, 0).unwrap(), [188, 188, 188, 255]);
    }

    #[test]
    fn area_downscale_by_integer_factor_matches_block_average() {
        let f = noise(8, 8, 7).unwrap();
        let out = resize(&f, 2, 2, ResizeFilter::Area).unwrap();
        // alpha averages linearly regardless of colour handling
        for oy in 0..2u32 {
            for ox in 0..2u32 {
                let mut sum = 0u32;
                for dy in 0..4 {
                    for dx in 0..4 {
                        sum += u32::from(f.pixel(ox * 4 + dx, oy * 4 + dy).unwrap()[3]);
                    }
                }
                let expected = (sum as f64 / 16.0).round() as u8;
                assert!(out.pixel(ox, oy).unwrap()[3].abs_diff(expected) <= 1);
            }
        }
    }

    #[test]
    fn transparent_pixels_carry_no_colour_into_the_average() {
        let f = Frame::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
        let out = resize(&f, 1, 1, ResizeFilter::Lanczos3).unwrap();
        let p = out.pixel(0, 0).unwrap();
        assert_eq!(&p[..3], &[255, 0, 0]);
        assert!(p[3] > 100 && p[3] < 160);
        let out = resize(&f, 1, 1, ResizeFilter::Area).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [255, 0, 0, 128]);
    }

    #[test]
    fn fully_transparent_stays_transparent() {
        let f = Frame::new(6, 6).unwrap();
        let out = resize(&f, 3, 9, ResizeFilter::Lanczos3).unwrap();
        assert!(out.data().iter().all(|v| *v == 0));
    }

    #[test]
    fn lanczos_up_then_down_of_smooth_content_is_close() {
        let f = linear_gradient(32, 32, [0, 0, 0, 255], [255, 255, 255, 255], 20.0).unwrap();
        let up = resize(&f, 96, 96, ResizeFilter::Lanczos3).unwrap();
        let down = resize(&up, 32, 32, ResizeFilter::Lanczos3).unwrap();
        assert!(crate::testing::mean_abs_error(&f, &down).unwrap() < 2.0);
    }

    #[test]
    fn upscale_dimensions_and_corner_values() {
        let f = Frame::from_rgba(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
        .unwrap();
        let out = resize(&f, 8, 8, ResizeFilter::Area).unwrap();
        assert_eq!((out.width(), out.height()), (8, 8));
        assert_eq!(out.pixel(0, 0).unwrap(), [255, 0, 0, 255]);
        assert_eq!(out.pixel(7, 0).unwrap(), [0, 255, 0, 255]);
        assert_eq!(out.pixel(0, 7).unwrap(), [0, 0, 255, 255]);
        assert_eq!(out.pixel(7, 7).unwrap(), [255, 255, 255, 255]);
    }

    #[test]
    fn invalid_target_sizes() {
        let f = noise(4, 4, 1).unwrap();
        assert!(resize(&f, 0, 4, ResizeFilter::Area).is_err());
        assert!(resize(&f, 4, 0, ResizeFilter::Lanczos3).is_err());
        assert!(resize(&f, 20000, 4, ResizeFilter::Area).is_err());
    }

    #[test]
    fn extreme_aspect_ratios_do_not_panic() {
        let f = noise(1, 1, 1).unwrap();
        resize(&f, 64, 1, ResizeFilter::Lanczos3).unwrap();
        let g = noise(64, 48, 1).unwrap();
        resize(&g, 1, 1, ResizeFilter::Lanczos3).unwrap();
        resize(&g, 1, 100, ResizeFilter::Area).unwrap();
    }

    proptest! {
        #[test]
        fn output_has_requested_size_and_valid_alpha(
            sw in 1u32..24, sh in 1u32..24, dw in 1u32..24, dh in 1u32..24, seed in any::<u64>(), lanczos in any::<bool>()
        ) {
            let f = noise(sw, sh, seed).unwrap();
            let filter = if lanczos { ResizeFilter::Lanczos3 } else { ResizeFilter::Area };
            let out = resize(&f, dw, dh, filter).unwrap();
            prop_assert_eq!((out.width(), out.height()), (dw, dh));
        }

        #[test]
        fn opaque_input_stays_opaque(sw in 1u32..16, sh in 1u32..16, dw in 1u32..16, dh in 1u32..16, c in any::<[u8;3]>()) {
            let f = Frame::filled(sw, sh, [c[0], c[1], c[2], 255]).unwrap();
            let out = resize(&f, dw, dh, ResizeFilter::Lanczos3).unwrap();
            prop_assert!(out.data().chunks_exact(4).all(|p| p == [c[0], c[1], c[2], 255]));
        }
    }
}
