//! Coverage-mask operations behind text rendering: distance-based outlines, gaussian blur,
//! rounded rectangles and glyph blitting. Everything is deterministic and row-parallel.

use rayon::prelude::*;

use crate::pixels::gaussian_kernel;

/// A single-channel coverage plane in `0.0..=1.0`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<f32>,
}

/// An 8-bit coverage bitmap positioned in layout space (`left`/`top` are its top-left corner).
#[derive(Debug, Clone)]
pub(crate) struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
    /// The colours of a letter that has its own, such as an emoji.
    pub picture: Option<Vec<[u8; 3]>>,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Mask {
        Mask {
            w,
            h,
            a: vec![0.0; w * h],
        }
    }

    /// Coverage of everything within `radius` pixels of the mask's ink (alpha >= 0.5), with an
    /// anti-aliased edge; never below the mask itself.
    pub fn outline(&self, radius: f32) -> Mask {
        let inf = 1.0e10_f32;
        let mut grid: Vec<f32> = self
            .a
            .iter()
            .map(|&v| if v >= 0.5 { 0.0 } else { inf })
            .collect();
        // Columns then rows of the squared Euclidean distance transform.
        let (w, h) = (self.w, self.h);
        let mut cols = vec![0.0_f32; w * h];
        let col_results: Vec<Vec<f32>> = (0..w)
            .into_par_iter()
            .map(|x| {
                let f: Vec<f32> = (0..h).map(|y| grid[y * w + x]).collect();
                edt_1d(&f)
            })
            .collect();
        for (x, col) in col_results.iter().enumerate() {
            for (y, v) in col.iter().enumerate() {
                cols[y * w + x] = *v;
            }
        }
        grid.par_chunks_mut(w.max(1))
            .zip(cols.par_chunks(w.max(1)))
            .for_each(|(out, row)| {
                out.copy_from_slice(&edt_1d(row));
            });
        let a = grid
            .iter()
            .zip(&self.a)
            .map(|(&d2, &m)| {
                let cov = (radius + 0.5 - d2.sqrt()).clamp(0.0, 1.0);
                m.max(cov)
            })
            .collect();
        Mask { w, h, a }
    }

    /// The mask moved by whole pixels, with anything shifted off the canvas dropped.
    pub fn shifted(&self, dx: i64, dy: i64) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        for y in 0..self.h as i64 {
            for x in 0..self.w as i64 {
                let (sx, sy) = (x - dx, y - dy);
                if sx >= 0 && sy >= 0 && sx < self.w as i64 && sy < self.h as i64 {
                    out.a[y as usize * self.w + x as usize] =
                        self.a[sy as usize * self.w + sx as usize];
                }
            }
        }
        out
    }

    /// Separable gaussian blur (zero outside the canvas). `sigma` below 0.05 is a no-op.
    pub fn blurred(&self, sigma: f32) -> Mask {
        let Some(kernel) = gaussian_kernel(sigma) else {
            return self.clone();
        };
        let r = kernel.len() / 2;
        let (w, h) = (self.w, self.h);
        let mut tmp = vec![0.0_f32; w * h];
        tmp.par_chunks_mut(w.max(1))
            .enumerate()
            .for_each(|(y, row)| {
                let src = &self.a[y * w..(y + 1) * w];
                for (x, out) in row.iter_mut().enumerate() {
                    let mut acc = 0.0;
                    for (k, tap) in kernel.iter().enumerate() {
                        let sx = x as i64 + k as i64 - r as i64;
                        if sx >= 0 && sx < w as i64 {
                            acc += tap * src[sx as usize];
                        }
                    }
                    *out = acc;
                }
            });
        let mut out = vec![0.0_f32; w * h];
        out.par_chunks_mut(w.max(1))
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    let mut acc = 0.0;
                    for (k, tap) in kernel.iter().enumerate() {
                        let sy = y as i64 + k as i64 - r as i64;
                        if sy >= 0 && sy < h as i64 {
                            acc += tap * tmp[sy as usize * w + x];
                        }
                    }
                    *v = acc;
                }
            });
        Mask { w, h, a: out }
    }

    /// Anti-aliased rounded rectangle covering `x0..x1`, `y0..y1` (pixel edges).
    pub fn rounded_rect(w: usize, h: usize, rect: (f32, f32, f32, f32), radius: f32) -> Mask {
        let (x0, y0, x1, y1) = rect;
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        let (hx, hy) = ((x1 - x0) * 0.5, (y1 - y0) * 0.5);
        let r = radius.clamp(0.0, hx.min(hy).max(0.0));
        let mut m = Mask::new(w, h);
        m.a.par_chunks_mut(w.max(1))
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    let qx = (x as f32 + 0.5 - cx).abs() - (hx - r);
                    let qy = (y as f32 + 0.5 - cy).abs() - (hy - r);
                    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                    *v = (0.5 - d).clamp(0.0, 1.0);
                }
            });
        m
    }

    /// Bounding box `(x0, y0, x1, y1)` (exclusive end) of pixels with coverage above `cut`.
    pub fn bounds(&self, cut: f32) -> Option<(usize, usize, usize, usize)> {
        let mut b: Option<(usize, usize, usize, usize)> = None;
        for y in 0..self.h {
            for x in 0..self.w {
                if self.a[y * self.w + x] > cut {
                    b = Some(match b {
                        None => (x, y, x + 1, y + 1),
                        Some((x0, y0, x1, y1)) => {
                            (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1))
                        }
                    });
                }
            }
        }
        b
    }
}

impl Bitmap {
    /// A fully covered rectangle.
    pub fn solid(left: i32, top: i32, w: usize, h: usize) -> Bitmap {
        Bitmap {
            left,
            top,
            w,
            h,
            data: vec![255; w * h],
            picture: None,
        }
    }

    /// Bilinear coverage at continuous bitmap coordinates (pixel centres at +0.5).
    pub(super) fn sample(&self, x: f32, y: f32) -> f32 {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let at = |ix: f32, iy: f32| -> f32 {
            if ix < 0.0 || iy < 0.0 || ix >= self.w as f32 || iy >= self.h as f32 {
                0.0
            } else {
                f32::from(self.data[iy as usize * self.w + ix as usize]) / 255.0
            }
        };
        let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1.0, y0) * tx;
        let bottom = at(x0, y0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0) * tx;
        top * (1.0 - ty) + bottom * ty
    }
}

/// Felzenszwalb squared Euclidean distance transform of one line (`f` is 0 on seeds, huge
/// elsewhere).
fn edt_1d(f: &[f32]) -> Vec<f32> {
    let n = f.len();
    let mut d = vec![0.0_f32; n];
    if n == 0 {
        return d;
    }
    let mut v = vec![0usize; n];
    let mut z = vec![0.0_f32; n + 1];
    let mut k = 0usize;
    z[0] = f32::MIN;
    z[1] = f32::MAX;
    for q in 1..n {
        let mut s;
        loop {
            let p = v[k];
            s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
            // `z[0]` is -inf, so `k` never underflows.
            if s <= z[k] {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f32::MAX;
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate() {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        let diff = q as f32 - p as f32;
        *out = diff * diff + f[p];
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(w: usize, h: usize, x: usize, y: usize) -> Mask {
        let mut m = Mask::new(w, h);
        m.a[y * w + x] = 1.0;
        m
    }

    #[test]
    fn edt_matches_brute_force() {
        let f = [1.0e10, 1.0e10, 0.0, 1.0e10, 1.0e10, 1.0e10, 0.0, 1.0e10];
        let d = edt_1d(&f);
        let expect = [4.0, 1.0, 0.0, 1.0, 4.0, 1.0, 0.0, 1.0];
        assert_eq!(d, expect);
        assert!(edt_1d(&[]).is_empty());
    }

    #[test]
    fn outline_is_a_disc_of_the_requested_radius() {
        let m = dot(21, 21, 10, 10);
        let o = m.outline(4.0);
        assert_eq!(o.a[10 * 21 + 10], 1.0);
        assert_eq!(
            o.a[10 * 21 + 13],
            1.0,
            "inside radius - 0.5 is fully covered"
        );
        assert_eq!(
            o.a[10 * 21 + 14],
            0.5,
            "exactly radius away is half covered"
        );
        assert_eq!(o.a[10 * 21 + 15], 0.0, "beyond radius + 0.5 is clear");
        let diag = o.a[(10 + 3) * 21 + 13];
        assert!(
            diag > 0.2 && diag < 0.3,
            "3,3 is 4.24 away: 0.26 coverage, got {diag}"
        );
        assert_eq!(m.outline(0.0).a.iter().filter(|&&v| v > 0.9).count(), 1);
    }

    #[test]
    fn blur_conserves_mass_and_spreads_symmetrically() {
        let b = dot(41, 41, 20, 20).blurred(2.0);
        let total: f32 = b.a.iter().sum();
        assert!((total - 1.0).abs() < 1e-3, "{total}");
        assert!((b.a[20 * 41 + 18] - b.a[20 * 41 + 22]).abs() < 1e-6);
        assert!((b.a[18 * 41 + 20] - b.a[20 * 41 + 20 - 2]).abs() < 1e-6);
        assert_eq!(dot(5, 5, 2, 2).blurred(0.0), dot(5, 5, 2, 2));
    }

    #[test]
    fn shift_moves_and_drops() {
        let m = dot(5, 5, 1, 1).shifted(2, 3);
        assert_eq!(m.a[4 * 5 + 3], 1.0);
        assert_eq!(m.a.iter().sum::<f32>(), 1.0);
        assert_eq!(dot(5, 5, 4, 4).shifted(1, 0).a.iter().sum::<f32>(), 0.0);
        assert_eq!(dot(5, 5, 0, 0).shifted(-1, 0).a.iter().sum::<f32>(), 0.0);
    }

    #[test]
    fn rounded_rect_corners_are_cut() {
        let m = Mask::rounded_rect(20, 20, (2.0, 2.0, 18.0, 18.0), 6.0);
        assert_eq!(m.a[10 * 20 + 10], 1.0);
        assert_eq!(m.a[2 * 20 + 2], 0.0, "corner pixel outside the arc");
        assert_eq!(m.a[2 * 20 + 10], 1.0, "straight edge is covered");
        assert_eq!(m.a[0], 0.0);
        let square = Mask::rounded_rect(20, 20, (2.0, 2.0, 18.0, 18.0), 0.0);
        assert_eq!(square.a[2 * 20 + 2], 1.0);
        assert_eq!(square.bounds(0.0), Some((2, 2, 18, 18)));
    }

    #[test]
    fn bounds_of_empty_mask_is_none() {
        assert_eq!(Mask::new(3, 3).bounds(0.0), None);
    }
}
