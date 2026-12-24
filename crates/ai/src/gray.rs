//! A single-plane `f32` image (luma 0..255) and the small kernels every vision module shares.

use crate::error::AiError;
use reframe_frame::{Frame, Raster, Sample};

#[derive(Debug, Clone, PartialEq)]
pub struct Gray {
    w: usize,
    h: usize,
    data: Vec<f32>,
}

impl Gray {
    pub fn new(w: usize, h: usize, fill: f32) -> Result<Gray, AiError> {
        Gray::from_vec(w, h, vec![fill; w.saturating_mul(h)])
    }

    pub fn from_vec(w: usize, h: usize, data: Vec<f32>) -> Result<Gray, AiError> {
        if w == 0 || h == 0 || data.len() != w * h {
            return Err(AiError::BadBuffer {
                w,
                h,
                got: data.len(),
            });
        }
        Ok(Gray { w, h, data })
    }

    /// Rec. 709 luma of the sRGB-encoded values; alpha is ignored. Everything that measures
    /// pictures starts here, so it always sees normal ones.
    pub fn from_frame(frame: &Frame) -> Gray {
        Gray::edges_of(frame)
    }

    /// [`Gray::from_frame`] for a picture of any kind. Good enough to find edges, not to compare
    /// brightness: the weights are those of normal pictures.
    pub(crate) fn edges_of<S: Sample>(frame: &Raster<S>) -> Gray {
        let pixels = frame.data().as_chunks::<4>().0.iter();
        let luma =
            |p: &[S; 4]| 0.2126 * p[0].level() + 0.7152 * p[1].level() + 0.0722 * p[2].level();
        Gray {
            w: frame.width() as usize,
            h: frame.height() as usize,
            data: pixels.map(luma).collect(),
        }
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    pub fn data(&self) -> &[f32] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }

    /// The pixel at integer coordinates, clamped to the border.
    pub fn at(&self, x: isize, y: isize) -> f32 {
        let xc = x.clamp(0, self.w as isize - 1) as usize;
        let yc = y.clamp(0, self.h as isize - 1) as usize;
        self.data[yc * self.w + xc]
    }

    /// Bilinear sample with pixel centres at integer coordinates, clamped to the border.
    /// Non-finite coordinates sample the top-left pixel.
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        if !(x.is_finite() && y.is_finite()) {
            return self.data[0];
        }
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let (xi, yi) = (x0 as usize, y0 as usize);
        let xj = (xi + 1).min(self.w - 1);
        let yj = (yi + 1).min(self.h - 1);
        let r0 = self.data[yi * self.w + xi] * (1.0 - fx) + self.data[yi * self.w + xj] * fx;
        let r1 = self.data[yj * self.w + xi] * (1.0 - fx) + self.data[yj * self.w + xj] * fx;
        r0 * (1.0 - fy) + r1 * fy
    }

    pub fn mean(&self) -> f32 {
        (self.data.iter().map(|&v| f64::from(v)).sum::<f64>() / self.data.len() as f64) as f32
    }

    /// Halves each side by 2x2 box averaging (odd trailing row/column is averaged in too).
    pub fn downsample(&self) -> Gray {
        let nw = self.w.div_ceil(2);
        let nh = self.h.div_ceil(2);
        let mut data = Vec::with_capacity(nw * nh);
        for y in 0..nh {
            for x in 0..nw {
                let (x2, y2) = ((2 * x) as isize, (2 * y) as isize);
                data.push(
                    (self.at(x2, y2)
                        + self.at(x2 + 1, y2)
                        + self.at(x2, y2 + 1)
                        + self.at(x2 + 1, y2 + 1))
                        * 0.25,
                );
            }
        }
        Gray { w: nw, h: nh, data }
    }

    /// Resizes to `w` x `h`: repeated box halving while the source is at least twice the target,
    /// then bilinear sampling.
    pub fn resize(&self, w: usize, h: usize) -> Result<Gray, AiError> {
        if w == 0 || h == 0 {
            return Err(AiError::BadBuffer { w, h, got: 0 });
        }
        let mut src = self.clone();
        while src.w >= 2 * w && src.h >= 2 * h {
            src = src.downsample();
        }
        let sx = src.w as f32 / w as f32;
        let sy = src.h as f32 / h as f32;
        let mut data = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                data.push(src.sample((x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5));
            }
        }
        Gray::from_vec(w, h, data)
    }

    /// Separable Gaussian blur; `sigma <= 0` or non-finite returns a copy.
    pub fn blur(&self, sigma: f32) -> Gray {
        if !(sigma.is_finite() && sigma > 0.0) {
            return self.clone();
        }
        let kernel = gaussian_kernel(sigma);
        let r = (kernel.len() / 2) as isize;
        let mut tmp = vec![0.0f32; self.data.len()];
        for y in 0..self.h {
            for x in 0..self.w {
                let mut acc = 0.0;
                for (k, wgt) in kernel.iter().enumerate() {
                    acc += wgt * self.at(x as isize + k as isize - r, y as isize);
                }
                tmp[y * self.w + x] = acc;
            }
        }
        let horizontal = Gray {
            w: self.w,
            h: self.h,
            data: tmp,
        };
        let mut out = vec![0.0f32; self.data.len()];
        for y in 0..self.h {
            for x in 0..self.w {
                let mut acc = 0.0;
                for (k, wgt) in kernel.iter().enumerate() {
                    acc += wgt * horizontal.at(x as isize, y as isize + k as isize - r);
                }
                out[y * self.w + x] = acc;
            }
        }
        Gray {
            w: self.w,
            h: self.h,
            data: out,
        }
    }

    /// Central-difference gradients `(dI/dx, dI/dy)` per pixel (one-sided at the border).
    pub fn gradients(&self) -> (Gray, Gray) {
        let mut gx = vec![0.0f32; self.data.len()];
        let mut gy = vec![0.0f32; self.data.len()];
        for y in 0..self.h {
            for x in 0..self.w {
                let (xi, yi) = (x as isize, y as isize);
                gx[y * self.w + x] = 0.5 * (self.at(xi + 1, yi) - self.at(xi - 1, yi));
                gy[y * self.w + x] = 0.5 * (self.at(xi, yi + 1) - self.at(xi, yi - 1));
            }
        }
        (
            Gray {
                w: self.w,
                h: self.h,
                data: gx,
            },
            Gray {
                w: self.w,
                h: self.h,
                data: gy,
            },
        )
    }

    /// Warps by a per-pixel displacement: `out(x) = self(x + u(x), y + v(x))`.
    pub fn warp(&self, u: &[f32], v: &[f32]) -> Gray {
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..self.h {
            for x in 0..self.w {
                let i = y * self.w + x;
                data.push(self.sample(x as f32 + u[i], y as f32 + v[i]));
            }
        }
        Gray {
            w: self.w,
            h: self.h,
            data,
        }
    }
}

/// Bilinear RGBA sample with border clamping (pixel centres at integer coordinates).
pub(crate) fn sample_rgba<S: Sample>(frame: &Raster<S>, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    if !(x.is_finite() && y.is_finite()) {
        return [0.0; 4];
    }
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (xi, yi) = (x.floor() as usize, y.floor() as usize);
    let (xj, yj) = ((xi + 1).min(w - 1), (yi + 1).min(h - 1));
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let d = frame.data();
    let px = |xx: usize, yy: usize, c: usize| d[(yy * w + xx) * 4 + c].level();
    let mut out = [0.0; 4];
    for c in 0..4 {
        let top = px(xi, yi, c) * (1.0 - fx) + px(xj, yi, c) * fx;
        let bottom = px(xi, yj, c) * (1.0 - fx) + px(xj, yj, c) * fx;
        out[c] = top * (1.0 - fy) + bottom * fy;
    }
    out
}

pub(crate) fn to_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

pub(crate) fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let radius = ((3.0 * sigma).ceil() as usize).clamp(1, 64);
    let mut k: Vec<f32> = (0..=2 * radius)
        .map(|i| {
            let d = i as f32 - radius as f32;
            (-(d * d) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// Checks that every frame has the size of the first and returns that size.
pub(crate) fn common_size(frames: &[Frame]) -> Result<(u32, u32), AiError> {
    let first = frames.first().ok_or(AiError::Empty("frame sequence"))?;
    let (w, h) = (first.width(), first.height());
    for (index, f) in frames.iter().enumerate() {
        if f.width() != w || f.height() != h {
            return Err(AiError::SizeMismatch {
                index,
                want_w: w,
                want_h: h,
                got_w: f.width(),
                got_h: f.height(),
            });
        }
    }
    Ok((w, h))
}

/// Luma of `frame` reduced so its longest side is at most `max_side`.
pub(crate) fn analysis_gray(frame: &Frame, max_side: usize) -> Gray {
    let mut g = Gray::from_frame(frame);
    while g.w.max(g.h) > max_side && g.w >= 2 && g.h >= 2 {
        g = g.downsample();
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_frame::Frame;

    fn ramp(w: usize, h: usize) -> Gray {
        let data = (0..w * h).map(|i| (i % w) as f32 * 10.0).collect();
        Gray::from_vec(w, h, data).unwrap()
    }

    #[test]
    fn construction_validates() {
        assert!(Gray::new(0, 3, 0.0).is_err());
        assert!(Gray::from_vec(2, 2, vec![0.0; 3]).is_err());
        assert!(Gray::new(2, 2, 5.0).is_ok());
        assert_eq!(Gray::new(2, 2, 5.0).unwrap().mean(), 5.0);
    }

    #[test]
    fn from_frame_uses_rec709() {
        let f = Frame::filled(2, 1, [255, 0, 0, 255]).unwrap();
        let g = Gray::from_frame(&f);
        assert!((g.data()[0] - 0.2126 * 255.0).abs() < 1e-3);
        assert_eq!((g.width(), g.height()), (2, 1));
    }

    #[test]
    fn at_and_sample_clamp() {
        let g = ramp(4, 2);
        assert_eq!(g.at(-5, 0), 0.0);
        assert_eq!(g.at(99, 99), 30.0);
        assert!((g.sample(1.5, 0.0) - 15.0).abs() < 1e-5);
        assert_eq!(g.sample(-3.0, -3.0), 0.0);
        assert_eq!(g.sample(100.0, 0.0), 30.0);
        assert_eq!(g.sample(f32::NAN, 1.0), 0.0);
    }

    #[test]
    fn downsample_and_resize() {
        let g = Gray::new(5, 3, 7.0).unwrap();
        let d = g.downsample();
        assert_eq!((d.width(), d.height()), (3, 2));
        assert!(d.data().iter().all(|&v| (v - 7.0).abs() < 1e-6));
        let r = g.resize(10, 6).unwrap();
        assert_eq!((r.width(), r.height()), (10, 6));
        assert!(r.data().iter().all(|&v| (v - 7.0).abs() < 1e-5));
        let small = Gray::new(64, 64, 3.0).unwrap().resize(4, 4).unwrap();
        assert!(small.data().iter().all(|&v| (v - 3.0).abs() < 1e-5));
        assert!(g.resize(0, 4).is_err());
    }

    #[test]
    fn blur_preserves_constant_and_smooths_impulse() {
        let c = Gray::new(9, 9, 4.0).unwrap();
        assert!(c.blur(1.5).data().iter().all(|&v| (v - 4.0).abs() < 1e-4));
        let mut imp = Gray::new(9, 9, 0.0).unwrap();
        imp.data_mut()[4 * 9 + 4] = 100.0;
        let b = imp.blur(1.0);
        assert!(b.data()[4 * 9 + 4] < 100.0 && b.data()[4 * 9 + 4] > b.data()[4 * 9 + 5]);
        assert!((b.data().iter().sum::<f32>() - 100.0).abs() < 0.1);
        assert_eq!(imp.blur(0.0), imp);
        assert_eq!(imp.blur(f32::NAN), imp);
    }

    #[test]
    fn gradients_of_ramp() {
        let (gx, gy) = ramp(6, 4).gradients();
        assert!((gx.data()[6 + 2] - 10.0).abs() < 1e-5);
        assert!(gy.data().iter().all(|&v| v.abs() < 1e-5));
    }

    #[test]
    fn rgba_sampling() {
        let mut f = Frame::new(2, 1).unwrap();
        f.set_pixel(0, 0, [0, 100, 200, 255]);
        f.set_pixel(1, 0, [100, 200, 0, 255]);
        let mid = sample_rgba(&f, 0.5, 0.0);
        assert_eq!(mid, [50.0, 150.0, 100.0, 255.0]);
        assert_eq!(sample_rgba(&f, -4.0, 9.0), [0.0, 100.0, 200.0, 255.0]);
        assert_eq!(sample_rgba(&f, f32::NAN, 0.0), [0.0; 4]);
        assert_eq!(
            (to_u8(-3.0), to_u8(300.0), to_u8(1.4), to_u8(1.6)),
            (0, 255, 1, 2)
        );
    }

    #[test]
    fn warp_shifts() {
        let g = ramp(6, 1);
        let w = g.warp(&[1.0; 6], &[0.0; 6]);
        assert!((w.data()[2] - 30.0).abs() < 1e-5);
    }

    #[test]
    fn common_size_checks() {
        assert!(matches!(common_size(&[]), Err(AiError::Empty(_))));
        let a = Frame::new(2, 2).unwrap();
        let b = Frame::new(3, 2).unwrap();
        assert_eq!(common_size(&[a.clone(), a.clone()]).unwrap(), (2, 2));
        assert!(matches!(
            common_size(&[a, b]),
            Err(AiError::SizeMismatch { index: 1, .. })
        ));
    }

    #[test]
    fn analysis_gray_limits_side() {
        let f = Frame::filled(100, 40, [9, 9, 9, 255]).unwrap();
        let g = analysis_gray(&f, 30);
        assert!(g.width().max(g.height()) <= 30);
        let tiny = analysis_gray(&Frame::new(1, 1).unwrap(), 0);
        assert_eq!((tiny.width(), tiny.height()), (1, 1));
    }
}
