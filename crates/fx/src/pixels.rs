//! Row-parallel pixel plumbing: per-pixel maps, bilinear gathers and float buffers.
//!
//! Every output pixel is a pure function of its coordinates and the input, so results are
//! bit-identical for any rayon thread count.

use rayon::prelude::*;
use reframe_frame::Frame;

use crate::error::FxError;

/// Builds a frame whose row `y` is produced by `f(y, row)`.
pub fn build_rows(
    width: u32,
    height: u32,
    f: impl Fn(u32, &mut [u8]) + Sync,
) -> Result<Frame, FxError> {
    let row_bytes = width as usize * 4;
    let mut data = vec![0u8; row_bytes * height as usize];
    data.par_chunks_mut(row_bytes)
        .enumerate()
        .for_each(|(y, row)| f(y as u32, row));
    Ok(Frame::from_rgba(width, height, data)?)
}

/// Maps every pixel through `f(x, y, rgba)`.
pub fn map_pixels(
    frame: &Frame,
    f: impl Fn(u32, u32, [u8; 4]) -> [u8; 4] + Sync,
) -> Result<Frame, FxError> {
    let w = frame.row_bytes();
    let src = frame.data();
    build_rows(frame.width(), frame.height(), |y, row| {
        let line = &src[y as usize * w..(y as usize + 1) * w];
        for (x, (px, out)) in line
            .as_chunks::<4>()
            .0
            .iter()
            .zip(row.as_chunks_mut::<4>().0.iter_mut())
            .enumerate()
        {
            out.copy_from_slice(&f(x as u32, y, [px[0], px[1], px[2], px[3]]));
        }
    })
}

/// Straight-alpha pixel to premultiplied floats on the 0..255 scale.
pub fn premultiply(px: [u8; 4]) -> [f32; 4] {
    let a = f32::from(px[3]) / 255.0;
    [
        f32::from(px[0]) * a,
        f32::from(px[1]) * a,
        f32::from(px[2]) * a,
        f32::from(px[3]),
    ]
}

/// Premultiplied floats back to a straight-alpha byte pixel.
pub fn unpremultiply(p: [f32; 4]) -> [u8; 4] {
    let a = p[3];
    if a <= 0.0 {
        return [0, 0, 0, 0];
    }
    let k = 255.0 / a;
    [to_u8(p[0] * k), to_u8(p[1] * k), to_u8(p[2] * k), to_u8(a)]
}

pub fn to_u8(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

/// The straight-alpha pixel at integer coordinates, clamped to the frame edge.
pub fn raw(frame: &Frame, x: i64, y: i64) -> [u8; 4] {
    let cx = x.clamp(0, i64::from(frame.width()) - 1) as usize;
    let cy = y.clamp(0, i64::from(frame.height()) - 1) as usize;
    let i = (cy * frame.width() as usize + cx) * 4;
    let d = frame.data();
    [d[i], d[i + 1], d[i + 2], d[i + 3]]
}

/// Premultiplied pixel at integer coordinates, clamped to the frame edge.
pub fn fetch(frame: &Frame, x: i64, y: i64) -> [f32; 4] {
    let cx = x.clamp(0, i64::from(frame.width()) - 1) as u32;
    let cy = y.clamp(0, i64::from(frame.height()) - 1) as u32;
    let i = (cy as usize * frame.width() as usize + cx as usize) * 4;
    let d = frame.data();
    premultiply([d[i], d[i + 1], d[i + 2], d[i + 3]])
}

/// Bilinear sample at continuous coordinates where pixel centres sit on integers; edges clamp.
/// Returns premultiplied floats. Non-finite coordinates sample pixel (0, 0).
pub fn sample(frame: &Frame, x: f32, y: f32) -> [f32; 4] {
    let (x, y) = if x.is_finite() && y.is_finite() {
        (x.clamp(-1.0e6, 1.0e6), y.clamp(-1.0e6, 1.0e6))
    } else {
        (0.0, 0.0)
    };
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let (xi, yi) = (x0 as i64, y0 as i64);
    let p00 = fetch(frame, xi, yi);
    let p10 = fetch(frame, xi + 1, yi);
    let p01 = fetch(frame, xi, yi + 1);
    let p11 = fetch(frame, xi + 1, yi + 1);
    let mut out = [0.0; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * fx;
        let bottom = p01[c] + (p11[c] - p01[c]) * fx;
        out[c] = top + (bottom - top) * fy;
    }
    out
}

/// Output pixel `(x, y)` takes the bilinear sample of the input at `map(x, y)`.
pub fn gather(
    frame: &Frame,
    map: impl Fn(f32, f32) -> (f32, f32) + Sync,
) -> Result<Frame, FxError> {
    build_rows(frame.width(), frame.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (sx, sy) = map(x as f32, y as f32);
            out.copy_from_slice(&unpremultiply(sample(frame, sx, sy)));
        }
    })
}

/// Output pixel is the mean of the bilinear samples at `map(x, y, i)` for `i in 0..samples`.
pub fn gather_average(
    frame: &Frame,
    samples: usize,
    map: impl Fn(f32, f32, usize) -> (f32, f32) + Sync,
) -> Result<Frame, FxError> {
    let inv = 1.0 / samples.max(1) as f32;
    build_rows(frame.width(), frame.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let mut acc = [0.0f32; 4];
            for i in 0..samples {
                let (sx, sy) = map(x as f32, y as f32, i);
                let p = sample(frame, sx, sy);
                for c in 0..4 {
                    acc[c] += p[c];
                }
            }
            out.copy_from_slice(&unpremultiply(acc.map(|v| v * inv)));
        }
    })
}

/// Premultiplied float image on the 0..255 scale, used by the blur family.
#[derive(Debug, Clone)]
pub struct FloatImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<f32>,
}

impl FloatImage {
    pub fn from_frame(frame: &Frame) -> FloatImage {
        let data = frame
            .data()
            .par_chunks_exact(4)
            .flat_map_iter(|p| premultiply([p[0], p[1], p[2], p[3]]))
            .collect();
        FloatImage {
            width: frame.width(),
            height: frame.height(),
            data,
        }
    }

    pub fn to_frame(&self) -> Result<Frame, FxError> {
        let row = self.width as usize * 4;
        build_rows(self.width, self.height, |y, out| {
            let line = &self.data[y as usize * row..(y as usize + 1) * row];
            for (src, dst) in line
                .as_chunks::<4>()
                .0
                .iter()
                .zip(out.as_chunks_mut::<4>().0.iter_mut())
            {
                dst.copy_from_slice(&unpremultiply([src[0], src[1], src[2], src[3]]));
            }
        })
    }

    /// Convolves rows with a symmetric kernel of `2 * radius + 1` taps (edges clamp).
    pub fn convolve_horizontal(&self, kernel: &[f32]) -> FloatImage {
        let radius = (kernel.len() / 2) as i64;
        let w = self.width as usize;
        let mut out = vec![0.0f32; self.data.len()];
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            let src = &self.data[y * w * 4..(y + 1) * w * 4];
            for x in 0..w {
                let mut acc = [0.0f32; 4];
                for (k, weight) in kernel.iter().enumerate() {
                    let sx = (x as i64 + k as i64 - radius).clamp(0, w as i64 - 1) as usize;
                    for c in 0..4 {
                        acc[c] += src[sx * 4 + c] * weight;
                    }
                }
                row[x * 4..x * 4 + 4].copy_from_slice(&acc);
            }
        });
        FloatImage {
            width: self.width,
            height: self.height,
            data: out,
        }
    }

    /// Convolves columns with a symmetric kernel (edges clamp).
    pub fn convolve_vertical(&self, kernel: &[f32]) -> FloatImage {
        let radius = (kernel.len() / 2) as i64;
        let w = self.width as usize;
        let h = self.height as i64;
        let mut out = vec![0.0f32; self.data.len()];
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let mut acc = [0.0f32; 4];
                for (k, weight) in kernel.iter().enumerate() {
                    let sy = (y as i64 + k as i64 - radius).clamp(0, h - 1) as usize;
                    let i = (sy * w + x) * 4;
                    for (a, v) in acc.iter_mut().zip(&self.data[i..i + 4]) {
                        *a += v * weight;
                    }
                }
                row[x * 4..x * 4 + 4].copy_from_slice(&acc);
            }
        });
        FloatImage {
            width: self.width,
            height: self.height,
            data: out,
        }
    }
}

/// Normalised 1D gaussian taps for `sigma`, truncated at 3 sigma. `None` when the blur is a no-op.
pub fn gaussian_kernel(sigma: f32) -> Option<Vec<f32>> {
    if !sigma.is_finite() || sigma < 0.05 {
        return None;
    }
    let radius = (sigma * 3.0).ceil() as i32;
    let mut taps: Vec<f32> = (-radius..=radius)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = taps.iter().sum();
    taps.iter_mut().for_each(|t| *t /= sum);
    Some(taps)
}

/// Separable gaussian blur with standard deviation `sigma` pixels. Colour is weighted by alpha so
/// transparent pixels do not bleed black. `sigma` below 0.05 returns the input unchanged.
pub fn gaussian_blur(frame: &Frame, sigma: f32) -> Result<Frame, FxError> {
    match gaussian_kernel(sigma) {
        None => Ok(frame.clone()),
        Some(k) => blur_with(frame, &k),
    }
}

/// Separable box blur of the given integer radius (`2 * radius + 1` taps).
pub fn box_blur(frame: &Frame, radius: u32) -> Result<Frame, FxError> {
    if radius == 0 {
        return Ok(frame.clone());
    }
    let n = radius as usize * 2 + 1;
    blur_with(frame, &vec![1.0 / n as f32; n])
}

fn blur_with(frame: &Frame, kernel: &[f32]) -> Result<Frame, FxError> {
    FloatImage::from_frame(frame)
        .convolve_horizontal(kernel)
        .convolve_vertical(kernel)
        .to_frame()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Frame {
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&[(x * 20) as u8, (y * 20) as u8, 77, 255]);
            }
        }
        Frame::from_rgba(w, h, data).unwrap()
    }

    #[test]
    fn map_pixels_sees_coordinates() {
        let f = Frame::filled(3, 2, [1, 2, 3, 4]).unwrap();
        let out = map_pixels(&f, |x, y, p| [x as u8, y as u8, p[2], p[3]]).unwrap();
        assert_eq!(out.pixel(2, 1), Some([2, 1, 3, 4]));
    }

    #[test]
    fn premultiply_round_trip() {
        assert_eq!(
            unpremultiply(premultiply([200, 100, 50, 255])),
            [200, 100, 50, 255]
        );
        assert_eq!(unpremultiply([0.0; 4]), [0, 0, 0, 0]);
        let half = unpremultiply(premultiply([200, 100, 50, 128]));
        assert!(half[0].abs_diff(200) <= 1 && half[3] == 128);
    }

    #[test]
    fn gather_identity_is_bit_exact() {
        let f = gradient(7, 5);
        assert_eq!(gather(&f, |x, y| (x, y)).unwrap(), f);
        assert_eq!(gather_average(&f, 3, |x, y, _| (x, y)).unwrap(), f);
    }

    #[test]
    fn gather_clamps_and_interpolates() {
        let f = gradient(4, 4);
        let out = gather(&f, |_, _| (-50.0, 99.0)).unwrap();
        assert_eq!(out.pixel(1, 1), f.pixel(0, 3));
        let mid = gather(&f, |_, _| (0.5, 0.0)).unwrap();
        assert_eq!(mid.pixel(0, 0).unwrap()[0], 10);
        let nan = gather(&f, |_, _| (f32::NAN, f32::INFINITY)).unwrap();
        assert_eq!(nan.pixel(2, 2), f.pixel(0, 0));
    }

    #[test]
    fn gaussian_of_impulse_is_the_analytic_kernel() {
        let mut f = Frame::filled(21, 21, [0, 0, 0, 255]).unwrap();
        f.set_pixel(10, 10, [255, 255, 255, 255]);
        let sigma = 1.5;
        let out = gaussian_blur(&f, sigma).unwrap();
        let k = gaussian_kernel(sigma).unwrap();
        let r = (k.len() / 2) as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let expect = 255.0 * k[(dx + r) as usize] * k[(dy + r) as usize];
                let got = f32::from(out.pixel((10 + dx) as u32, (10 + dy) as u32).unwrap()[0]);
                assert!(
                    (got - expect).abs() <= 0.51,
                    "({dx},{dy}) {got} vs {expect}"
                );
            }
        }
        assert_eq!(out.pixel(0, 0).unwrap()[3], 255);
    }

    #[test]
    fn kernel_sums_to_one_and_noop_cases() {
        let k = gaussian_kernel(2.0).unwrap();
        assert!((k.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(k.len() % 2, 1);
        assert!(gaussian_kernel(0.0).is_none());
        assert!(gaussian_kernel(f32::NAN).is_none());
        let f = gradient(5, 5);
        assert_eq!(gaussian_blur(&f, 0.0).unwrap(), f);
        assert_eq!(box_blur(&f, 0).unwrap(), f);
    }

    #[test]
    fn blur_keeps_flat_colour_and_transparent_edges_do_not_bleed() {
        let flat = Frame::filled(9, 9, [10, 200, 30, 255]).unwrap();
        assert_eq!(gaussian_blur(&flat, 3.0).unwrap(), flat);
        assert_eq!(box_blur(&flat, 2).unwrap(), flat);
        let mut f = Frame::new(9, 1).unwrap();
        f.set_pixel(4, 0, [255, 0, 0, 255]);
        let out = box_blur(&f, 1).unwrap();
        let p = out.pixel(3, 0).unwrap();
        assert_eq!((p[0], p[1], p[2]), (255, 0, 0));
        assert!(p[3] > 0 && p[3] < 255);
    }

    #[test]
    fn box_blur_averages() {
        let mut f = Frame::filled(5, 1, [0, 0, 0, 255]).unwrap();
        f.set_pixel(2, 0, [90, 90, 90, 255]);
        let out = box_blur(&f, 1).unwrap();
        assert_eq!(out.pixel(1, 0).unwrap()[0], 30);
        assert_eq!(out.pixel(2, 0).unwrap()[0], 30);
        assert_eq!(out.pixel(4, 0).unwrap()[0], 0);
    }

    #[test]
    fn thread_count_does_not_change_output() {
        let f = gradient(33, 29);
        let run = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| gaussian_blur(&f, 2.5).unwrap())
        };
        assert_eq!(run(1), run(4));
    }
}
