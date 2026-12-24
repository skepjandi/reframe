//! Canvas backgrounds and blur.

use rayon::prelude::*;
use reframe_frame::{Raster, Sample};

use crate::error::EngineError;
use crate::generate::{linear_gradient, solid};
use crate::layers::{Layer, render_layers};
use crate::transform::{FitMode, Sampling, Transform, transform_frame};
use crate::util::{check_dims, in_range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlurKind {
    /// One box pass of radius `round(sigma)`.
    Box,
    /// Three box passes sized to approximate a Gaussian of the given sigma.
    Gaussian,
}

#[derive(Debug, Clone, Copy)]
pub enum Background<'a, S> {
    Solid([S; 4]),
    /// Linear gradient, see [`linear_gradient`].
    Gradient {
        from: [S; 4],
        to: [S; 4],
        angle_deg: f32,
    },
    /// The source scaled to cover the canvas, then blurred (the "blurred copy" letterbox fill).
    Blurred {
        source: &'a Raster<S>,
        sigma: f32,
        kind: BlurKind,
    },
    /// An image placed on the canvas with the given fit mode (uncovered area transparent).
    Image {
        image: &'a Raster<S>,
        fit: FitMode,
    },
}

impl<S: Sample> Background<'_, S> {
    pub fn render(&self, width: u32, height: u32) -> Result<Raster<S>, EngineError> {
        check_dims(width, height)?;
        match *self {
            Background::Solid(rgba) => solid(width, height, rgba),
            Background::Gradient {
                from,
                to,
                angle_deg,
            } => linear_gradient(width, height, from, to, angle_deg),
            Background::Blurred {
                source,
                sigma,
                kind,
            } => {
                let t = Transform {
                    fit: FitMode::Fill,
                    ..Transform::default()
                };
                blur(&transform_frame(source, &t, width, height)?, sigma, kind)
            }
            Background::Image { image, fit } => {
                let t = Transform {
                    fit,
                    ..Transform::default()
                };
                transform_frame(image, &t, width, height)
            }
        }
    }
}

/// Places `source` on a `width` x `height` canvas with the whole picture visible (fit), filling
/// the letterbox or pillarbox bars with `background`.
pub fn letterbox<S: Sample>(
    source: &Raster<S>,
    width: u32,
    height: u32,
    background: &Background<'_, S>,
) -> Result<Raster<S>, EngineError> {
    let layer = Layer::new(
        source,
        Transform {
            sampling: Sampling::Bilinear,
            ..Transform::default()
        },
    );
    render_layers(width, height, background, &[layer])
}

fn box_sizes(sigma: f64) -> [usize; 3] {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as usize;
    if wl.is_multiple_of(2) {
        wl = wl.saturating_sub(1);
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let wlf = wl as f64;
    let m = ((12.0 * sigma * sigma - n * wlf * wlf - 4.0 * n * wlf - 3.0 * n) / (-4.0 * wlf - 4.0))
        .round()
        .clamp(0.0, 3.0) as usize;
    let mut sizes = [wu; 3];
    for s in sizes.iter_mut().take(m) {
        *s = wl;
    }
    sizes
}

/// One horizontal box pass of the given radius with edge replication.
fn box_pass(buf: &mut [f32], width: usize, radius: usize) {
    if radius == 0 {
        return;
    }
    let norm = 1.0 / (2 * radius + 1) as f32;
    buf.par_chunks_mut(width * 4).for_each(|row| {
        let src = row.to_vec();
        let at = |i: isize| -> usize { i.clamp(0, width as isize - 1) as usize * 4 };
        let mut acc = [0.0f32; 4];
        for k in -(radius as isize)..=radius as isize {
            let i = at(k);
            for c in 0..4 {
                acc[c] += src[i + c];
            }
        }
        for x in 0..width {
            for c in 0..4 {
                row[x * 4 + c] = acc[c] * norm;
            }
            let add = at(x as isize + radius as isize + 1);
            let sub = at(x as isize - radius as isize);
            for c in 0..4 {
                acc[c] += src[add + c] - src[sub + c];
            }
        }
    });
}

fn transpose(src: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; src.len()];
    out.par_chunks_mut(height * 4)
        .enumerate()
        .for_each(|(x, row)| {
            for y in 0..height {
                let s = (y * width + x) * 4;
                row[y * 4..y * 4 + 4].copy_from_slice(&src[s..s + 4]);
            }
        });
    out
}

/// Blurs on premultiplied values with edge replication. `sigma` 0 to 1000 pixels.
pub fn blur<S: Sample>(
    frame: &Raster<S>,
    sigma: f32,
    kind: BlurKind,
) -> Result<Raster<S>, EngineError> {
    in_range("sigma", sigma, 0.0, 1000.0)?;
    let radii: Vec<usize> = match kind {
        BlurKind::Box => vec![sigma.round() as usize],
        BlurKind::Gaussian => box_sizes(f64::from(sigma))
            .iter()
            .map(|w| (w - 1) / 2)
            .collect(),
    };
    let radii: Vec<usize> = if sigma < 0.5 && kind == BlurKind::Gaussian {
        Vec::new()
    } else {
        radii
    };
    if radii.iter().all(|r| *r == 0) {
        return Ok(frame.clone());
    }
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let mut buf = vec![0.0f32; w * h * 4];
    buf.par_chunks_mut(4)
        .zip(frame.data().par_chunks(4))
        .for_each(|(o, p)| {
            o.copy_from_slice(&crate::color::premultiply_pixel([p[0], p[1], p[2], p[3]]));
        });
    for r in &radii {
        box_pass(&mut buf, w, *r);
    }
    let mut buf = transpose(&buf, w, h);
    for r in &radii {
        box_pass(&mut buf, h, *r);
    }
    let buf = transpose(&buf, h, w);
    let mut data = vec![S::default(); w * h * 4];
    data.par_chunks_mut(4)
        .zip(buf.par_chunks(4))
        .for_each(|(o, p)| {
            o.copy_from_slice(&crate::color::unpremultiply_pixel([p[0], p[1], p[2], p[3]]));
        });
    Ok(Raster::from_rgba(frame.width(), frame.height(), data)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::noise;
    use crate::testing::max_abs_diff;
    use reframe_frame::Frame;

    fn impulse(n: u32) -> Frame {
        let mut f = Frame::filled(n, n, [0, 0, 0, 255]).unwrap();
        f.set_pixel(n / 2, n / 2, [255, 255, 255, 255]);
        f
    }

    #[test]
    fn zero_sigma_is_identity() {
        let f = noise(9, 7, 1).unwrap();
        assert_eq!(blur(&f, 0.0, BlurKind::Gaussian).unwrap(), f);
        assert_eq!(blur(&f, 0.0, BlurKind::Box).unwrap(), f);
        assert_eq!(blur(&f, 0.2, BlurKind::Gaussian).unwrap(), f);
    }

    #[test]
    fn flat_colour_unchanged_by_any_blur() {
        let f = Frame::filled(20, 11, [30, 60, 90, 255]).unwrap();
        for kind in [BlurKind::Box, BlurKind::Gaussian] {
            for sigma in [1.0, 4.5, 50.0] {
                let out = blur(&f, sigma, kind).unwrap();
                assert!(max_abs_diff(&out, &f).unwrap() <= 1, "{kind:?} {sigma}");
            }
        }
    }

    #[test]
    fn box_blur_of_impulse_is_a_uniform_square() {
        let out = blur(&impulse(15), 1.0, BlurKind::Box).unwrap();
        // radius 1: 3x3 block each at 1/9 of 255 in sRGB-premultiplied space
        let v = (255.0f32 / 9.0).round() as u8;
        for y in 6..=8 {
            for x in 6..=8 {
                assert!(out.pixel(x, y).unwrap()[0].abs_diff(v) <= 1, "({x},{y})");
            }
        }
        assert_eq!(out.pixel(5, 7).unwrap()[0], 0);
        assert_eq!(out.pixel(7, 9).unwrap()[0], 0);
    }

    #[test]
    fn gaussian_blur_is_symmetric_and_conserves_energy() {
        let out = blur(&impulse(41), 3.0, BlurKind::Gaussian).unwrap();
        for d in 1..10 {
            let l = out.pixel(20 - d, 20).unwrap()[0];
            let r = out.pixel(20 + d, 20).unwrap()[0];
            let u = out.pixel(20, 20 - d).unwrap()[0];
            assert_eq!(l, r);
            assert_eq!(l, u);
        }
        let total: u32 = out.data().chunks_exact(4).map(|p| u32::from(p[0])).sum();
        assert!(total.abs_diff(255) <= 20, "total {total}");
        // monotone falloff from the centre
        let mut last = 255;
        for d in 0..15 {
            let v = out.pixel(20 + d, 20).unwrap()[0];
            assert!(v <= last);
            last = v;
        }
    }

    #[test]
    fn gaussian_matches_a_reference_gaussian_within_box_approximation_error() {
        let sigma = 3.0f64;
        let n = 61usize;
        let mut f = Frame::filled(n as u32, n as u32, [0, 0, 0, 255]).unwrap();
        for y in 26..35 {
            for x in 26..35 {
                f.set_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        let out = blur(&f, sigma as f32, BlurKind::Gaussian).unwrap();
        let radius = 12i64;
        let kernel: Vec<f64> = (-radius..=radius)
            .map(|i| (-(i * i) as f64 / (2.0 * sigma * sigma)).exp())
            .collect();
        let norm: f64 = kernel.iter().sum();
        let value = |x: i64, y: i64| -> f64 {
            if (26..35).contains(&x) && (26..35).contains(&y) {
                255.0
            } else {
                0.0
            }
        };
        let mut worst = 0.0f64;
        for y in 20..41i64 {
            for x in 20..41i64 {
                let mut acc = 0.0;
                for (j, ky) in kernel.iter().enumerate() {
                    for (i, kx) in kernel.iter().enumerate() {
                        acc += ky * kx * value(x + i as i64 - radius, y + j as i64 - radius);
                    }
                }
                let reference = acc / (norm * norm);
                let got = f64::from(out.pixel(x as u32, y as u32).unwrap()[0]);
                worst = worst.max((got - reference).abs());
            }
        }
        assert!(worst <= 8.0, "worst deviation {worst}");
    }

    #[test]
    fn blur_respects_alpha_premultiplication() {
        let mut f = Frame::new(9, 1).unwrap();
        f.set_pixel(4, 0, [255, 0, 0, 255]);
        let out = blur(&f, 1.0, BlurKind::Box).unwrap();
        let p = out.pixel(3, 0).unwrap();
        assert_eq!(
            &p[..3],
            &[255, 0, 0],
            "colour of transparent neighbours stays red: {p:?}"
        );
        assert!(p[3] > 80 && p[3] < 90);
    }

    #[test]
    fn blur_rejects_bad_sigma() {
        let f = Frame::new(2, 2).unwrap();
        for s in [-1.0, f32::NAN, f32::INFINITY, 5000.0] {
            assert!(blur(&f, s, BlurKind::Box).is_err());
        }
    }

    #[test]
    fn huge_radius_on_tiny_frame_does_not_panic() {
        let f = noise(3, 2, 1).unwrap();
        blur(&f, 1000.0, BlurKind::Gaussian).unwrap();
        blur(&f, 1000.0, BlurKind::Box).unwrap();
        blur(&noise(1, 1, 1).unwrap(), 20.0, BlurKind::Gaussian).unwrap();
    }

    #[test]
    fn box_sizes_are_odd_and_close_to_requested_variance() {
        for sigma in [1.0f64, 2.5, 7.0, 40.0] {
            let sizes = box_sizes(sigma);
            assert!(sizes.iter().all(|s| s % 2 == 1));
            let var: f64 = sizes.iter().map(|s| ((s * s) as f64 - 1.0) / 12.0).sum();
            assert!(
                (var.sqrt() - sigma).abs() / sigma < 0.25,
                "{sigma}: {}",
                var.sqrt()
            );
        }
    }

    #[test]
    fn solid_gradient_and_image_backgrounds() {
        let s = Background::Solid([1, 2, 3, 255]).render(3, 2).unwrap();
        assert_eq!(s.pixel(2, 1).unwrap(), [1, 2, 3, 255]);
        let g = Background::Gradient {
            from: [0, 0, 0, 255],
            to: [255, 255, 255, 255],
            angle_deg: 0.0,
        }
        .render(100, 1)
        .unwrap();
        assert!(g.pixel(0, 0).unwrap()[0] < 5 && g.pixel(99, 0).unwrap()[0] > 250);
        let img = Frame::filled(2, 1, [9, 9, 9, 255]).unwrap();
        let i = Background::Image {
            image: &img,
            fit: FitMode::Fit,
        }
        .render(4, 4)
        .unwrap();
        assert_eq!(i.pixel(0, 0).unwrap()[3], 0);
        assert_eq!(i.pixel(0, 1).unwrap(), [9, 9, 9, 255]);
        let i = Background::Image {
            image: &img,
            fit: FitMode::Stretch,
        }
        .render(4, 4)
        .unwrap();
        assert_eq!(i.pixel(0, 0).unwrap(), [9, 9, 9, 255]);
        assert!(Background::Solid([0; 4]).render(0, 3).is_err());
    }

    #[test]
    fn blurred_background_covers_the_canvas_with_the_source_colours() {
        let mut src = Frame::filled(8, 8, [255, 0, 0, 255]).unwrap();
        for y in 0..8 {
            for x in 4..8 {
                src.set_pixel(x, y, [0, 0, 255, 255]);
            }
        }
        for kind in [BlurKind::Box, BlurKind::Gaussian] {
            let bg = Background::Blurred {
                source: &src,
                sigma: 2.0,
                kind,
            }
            .render(32, 16)
            .unwrap();
            assert!(bg.data().chunks_exact(4).all(|p| p[3] == 255));
            // far left is red, far right is blue, middle is a blend
            assert!(bg.pixel(0, 8).unwrap()[0] > 200);
            assert!(bg.pixel(31, 8).unwrap()[2] > 200);
            let mid = bg.pixel(16, 8).unwrap();
            assert!(mid[0] > 20 && mid[2] > 20, "{mid:?}");
        }
        assert!(
            Background::Blurred {
                source: &src,
                sigma: f32::NAN,
                kind: BlurKind::Box
            }
            .render(4, 4)
            .is_err()
        );
    }

    #[test]
    fn letterbox_fills_bars_and_keeps_picture_exact() {
        let pic = noise(4, 2, 5).unwrap();
        let bg = Background::Solid([7, 7, 7, 255]);
        let out = letterbox(&pic, 4, 6, &bg).unwrap();
        for x in 0..4 {
            assert_eq!(out.pixel(x, 0).unwrap(), [7, 7, 7, 255]);
            assert_eq!(out.pixel(x, 5).unwrap(), [7, 7, 7, 255]);
        }
        // opaque pixels of the picture land at rows 2..4 untouched (noise has random alpha, so
        // compare only where the source is opaque)
        let opaque = Frame::filled(4, 2, [1, 2, 3, 255]).unwrap();
        let out = letterbox(&opaque, 4, 6, &bg).unwrap();
        assert_eq!(out.pixel(1, 2).unwrap(), [1, 2, 3, 255]);
        assert_eq!(out.pixel(1, 3).unwrap(), [1, 2, 3, 255]);
        assert_eq!(out.pixel(1, 1).unwrap(), [7, 7, 7, 255]);
    }
}
