//! Affine layer transform with crop, fit modes and three samplers.
//!
//! The forward mapping from a source pixel `p` (relative to the crop rectangle) to the canvas is
//!
//! ```text
//! dest = A + R(rotation) * diag(Sx, Sy) * (p - anchor)
//! A    = canvas_center + (anchor - crop_size / 2) * fit_scale + position
//! S    = fit_scale * scale * (flip ? -1 : 1)
//! ```
//!
//! and rendering walks destination pixel centres through the inverse. Rotation is clockwise on
//! screen. Multiples of 90 degrees use exact sine/cosine, so they are pure pixel permutations;
//! a destination pixel whose centre lands exactly on a source pixel centre copies that pixel's
//! bytes (the identity transform is bit-exact for every sampler).
//!
//! Colour is interpolated premultiplied, so transparent texels never bleed colour. Outside the
//! crop rectangle the layer is transparent: `Bilinear` and `Bicubic` clamp colour to the crop
//! edge and fade the edge with an analytic one-pixel coverage ramp (anti-aliased borders);
//! `Nearest` keeps hard edges. The crop rectangle is rounded to whole source pixels.

use reframe_frame::{Raster, Sample};

use crate::color::{premultiply_pixel, unpremultiply_pixel};
use crate::error::EngineError;
use crate::util::{build_frame, check_dims, finite, in_range};

/// How a (cropped) source is sized to the canvas before the user scale applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FitMode {
    /// Uniform scale so the whole source is visible (letterbox/pillarbox).
    #[default]
    Fit,
    /// Uniform scale so the canvas is covered (edges cropped).
    Fill,
    /// Independent x/y scale to exactly the canvas size.
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sampling {
    Nearest,
    #[default]
    Bilinear,
    /// Catmull-Rom.
    Bicubic,
}

/// Fraction of the source removed from each side, each in 0..=1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Crop {
    pub const NONE: Crop = Crop {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Pivot for scale, rotation and flip, as a fraction of the cropped source (0.5, 0.5 = centre).
    pub anchor: [f32; 2],
    /// Offset in canvas pixels from the fitted, centred placement.
    pub position: [f32; 2],
    /// User scale on top of the fit scale; magnitude 1e-6 to 1e6.
    pub scale: [f32; 2],
    /// Clockwise rotation in degrees.
    pub rotation_deg: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub crop: Crop,
    pub fit: FitMode,
    pub sampling: Sampling,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            anchor: [0.5, 0.5],
            position: [0.0, 0.0],
            scale: [1.0, 1.0],
            rotation_deg: 0.0,
            flip_h: false,
            flip_v: false,
            crop: Crop::NONE,
            fit: FitMode::Fit,
            sampling: Sampling::Bilinear,
        }
    }
}

const MAX_SCALE: f32 = 1e6;
const MIN_SCALE: f32 = 1e-6;
const MAX_POSITION: f32 = 1e7;
const MAX_ANCHOR: f32 = 1e3;
const MAX_ROTATION: f32 = 1e7;

impl Transform {
    /// Checks every parameter; the renderer only ever sees validated transforms.
    pub fn validate(&self) -> Result<(), EngineError> {
        for v in self.anchor {
            in_range("anchor", v, -MAX_ANCHOR, MAX_ANCHOR)?;
        }
        for v in self.position {
            in_range("position", v, -MAX_POSITION, MAX_POSITION)?;
        }
        for v in self.scale {
            finite("scale", v)?;
            if !(MIN_SCALE..=MAX_SCALE).contains(&v.abs()) {
                return Err(EngineError::OutOfRange {
                    field: "scale magnitude",
                    min: f64::from(MIN_SCALE),
                    max: f64::from(MAX_SCALE),
                });
            }
        }
        in_range(
            "rotation_deg",
            self.rotation_deg,
            -MAX_ROTATION,
            MAX_ROTATION,
        )?;
        let c = self.crop;
        for v in [c.left, c.top, c.right, c.bottom] {
            in_range("crop", v, 0.0, 1.0)?;
        }
        Ok(())
    }
}

/// Exact sine and cosine for multiples of 90 degrees.
fn sin_cos_deg(deg: f64) -> (f64, f64) {
    let d = deg.rem_euclid(360.0);
    if d == 0.0 {
        (0.0, 1.0)
    } else if d == 90.0 {
        (1.0, 0.0)
    } else if d == 180.0 {
        (0.0, -1.0)
    } else if d == 270.0 {
        (-1.0, 0.0)
    } else {
        d.to_radians().sin_cos()
    }
}

/// A validated transform for one size of source and canvas. The compositor for the graphics card
/// (`reframe-gpu`) calculates with the same numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// The crop rectangle in source pixels.
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    /// The fixed point, in the crop rectangle and on the canvas.
    pub anchor: [f64; 2],
    pub origin: [f64; 2],
    pub sin: f64,
    pub cos: f64,
    pub inv_scale: [f64; 2],
    pub abs_scale: [f64; 2],
    pub sampling: Sampling,
    /// `Some((dx, dy))` when canvas pixel `(x, y)` maps exactly onto source texel
    /// `(x + dx, y + dy)` (no rotation, unit scale, whole-pixel offset): every sampler then
    /// returns that texel unchanged, so the per-pixel maths is skipped.
    pub shift: Option<(i64, i64)>,
}

impl Transform {
    /// Where a source of `size` lies on a canvas.
    pub fn place(
        &self,
        size: (u32, u32),
        canvas_w: u32,
        canvas_h: u32,
    ) -> Result<Placement, EngineError> {
        let t = self;
        t.validate()?;
        check_dims(canvas_w, canvas_h)?;
        let (sw, sh) = (i64::from(size.0), i64::from(size.1));
        let round = |frac: f32, len: i64| (f64::from(frac) * len as f64).round() as i64;
        let x0 = round(t.crop.left, sw);
        let x1 = sw - round(t.crop.right, sw);
        let y0 = round(t.crop.top, sh);
        let y1 = sh - round(t.crop.bottom, sh);
        if x1 <= x0 || y1 <= y0 {
            return Err(EngineError::Degenerate { what: "crop" });
        }
        let (cw, ch) = (f64::from(canvas_w), f64::from(canvas_h));
        let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
        let (fit_x, fit_y) = match t.fit {
            FitMode::Fit => {
                let s = (cw / w).min(ch / h);
                (s, s)
            }
            FitMode::Fill => {
                let s = (cw / w).max(ch / h);
                (s, s)
            }
            FitMode::Stretch => (cw / w, ch / h),
        };
        let sx = fit_x * f64::from(t.scale[0]) * if t.flip_h { -1.0 } else { 1.0 };
        let sy = fit_y * f64::from(t.scale[1]) * if t.flip_v { -1.0 } else { 1.0 };
        let anchor = [f64::from(t.anchor[0]) * w, f64::from(t.anchor[1]) * h];
        let origin = [
            cw / 2.0 + (anchor[0] - w / 2.0) * fit_x + f64::from(t.position[0]),
            ch / 2.0 + (anchor[1] - h / 2.0) * fit_y + f64::from(t.position[1]),
        ];
        let (sin, cos) = sin_cos_deg(f64::from(t.rotation_deg));
        let (inv_scale, abs_scale) = ([1.0 / sx, 1.0 / sy], [sx.abs(), sy.abs()]);
        let shift_x = x0 as f64 + anchor[0] - origin[0];
        let shift_y = y0 as f64 + anchor[1] - origin[1];
        let shift = (sin == 0.0
            && cos == 1.0
            && inv_scale == [1.0, 1.0]
            && shift_x.fract() == 0.0
            && shift_y.fract() == 0.0
            && shift_x.abs() < 1e9
            && shift_y.abs() < 1e9)
            .then_some((shift_x as i64, shift_y as i64));
        Ok(Placement {
            x0,
            y0,
            x1,
            y1,
            anchor,
            origin,
            sin,
            cos,
            inv_scale,
            abs_scale,
            sampling: t.sampling,
            shift,
        })
    }
}

/// A placed source, ready to evaluate per pixel.
pub(crate) struct Sampler<'a, S> {
    src: &'a Raster<S>,
    at: Placement,
}

impl<'a, S: Sample> Sampler<'a, S> {
    pub(crate) fn new(
        src: &'a Raster<S>,
        t: &Transform,
        canvas_w: u32,
        canvas_h: u32,
    ) -> Result<Self, EngineError> {
        let at = t.place((src.width(), src.height()), canvas_w, canvas_h)?;
        Ok(Sampler { src, at })
    }

    /// The straight pixel the transformed layer has at canvas pixel `(x, y)`.
    pub(crate) fn pixel(&self, x: u32, y: u32) -> [S; 4] {
        if let Some((dx, dy)) = self.at.shift {
            let (ix, iy) = (i64::from(x) + dx, i64::from(y) + dy);
            return if ix >= self.at.x0 && ix < self.at.x1 && iy >= self.at.y0 && iy < self.at.y1 {
                self.texel(ix, iy)
            } else {
                [S::default(); 4]
            };
        }
        let qx = f64::from(x) + 0.5 - self.at.origin[0];
        let qy = f64::from(y) + 0.5 - self.at.origin[1];
        let rx = self.at.cos * qx + self.at.sin * qy;
        let ry = -self.at.sin * qx + self.at.cos * qy;
        let u = self.at.x0 as f64 + self.at.anchor[0] + rx * self.at.inv_scale[0];
        let v = self.at.y0 as f64 + self.at.anchor[1] + ry * self.at.inv_scale[1];
        self.sample(u, v)
    }

    fn texel(&self, ix: i64, iy: i64) -> [S; 4] {
        let ix = ix.clamp(self.at.x0, self.at.x1 - 1) as usize;
        let iy = iy.clamp(self.at.y0, self.at.y1 - 1) as usize;
        let i = (iy * self.src.width() as usize + ix) * 4;
        let d = self.src.data();
        [d[i], d[i + 1], d[i + 2], d[i + 3]]
    }

    fn sample(&self, u: f64, v: f64) -> [S; 4] {
        let clear = [S::default(); 4];
        let inside = u >= self.at.x0 as f64
            && u < self.at.x1 as f64
            && v >= self.at.y0 as f64
            && v < self.at.y1 as f64;
        if self.at.sampling == Sampling::Nearest {
            return if inside {
                self.texel(u.floor() as i64, v.floor() as i64)
            } else {
                clear
            };
        }
        let cov_x = ((u - self.at.x0 as f64).min(self.at.x1 as f64 - u) * self.at.abs_scale[0]
            + 0.5)
            .clamp(0.0, 1.0);
        let cov_y = ((v - self.at.y0 as f64).min(self.at.y1 as f64 - v) * self.at.abs_scale[1]
            + 0.5)
            .clamp(0.0, 1.0);
        let coverage = cov_x * cov_y;
        if coverage <= 0.0 {
            return clear;
        }
        let (fu, fv) = (u - 0.5, v - 0.5);
        let (iu, iv) = (fu.floor(), fv.floor());
        let (tx, ty) = (fu - iu, fv - iv);
        let (ix, iy) = (iu as i64, iv as i64);
        if tx == 0.0 && ty == 0.0 && coverage >= 1.0 {
            return self.texel(ix, iy);
        }
        let premul = match self.at.sampling {
            Sampling::Bilinear => self.bilinear(ix, iy, tx as f32, ty as f32),
            _ => self.bicubic(ix, iy, tx as f32, ty as f32),
        };
        let c = coverage as f32;
        unpremultiply_pixel([premul[0] * c, premul[1] * c, premul[2] * c, premul[3] * c])
    }

    fn bilinear(&self, ix: i64, iy: i64, tx: f32, ty: f32) -> [f32; 4] {
        let p00 = premultiply_pixel(self.texel(ix, iy));
        let p10 = premultiply_pixel(self.texel(ix + 1, iy));
        let p01 = premultiply_pixel(self.texel(ix, iy + 1));
        let p11 = premultiply_pixel(self.texel(ix + 1, iy + 1));
        let mut out = [0.0f32; 4];
        for (c, slot) in out.iter_mut().enumerate() {
            let top = p00[c] + (p10[c] - p00[c]) * tx;
            let bottom = p01[c] + (p11[c] - p01[c]) * tx;
            *slot = top + (bottom - top) * ty;
        }
        out
    }

    fn bicubic(&self, ix: i64, iy: i64, tx: f32, ty: f32) -> [f32; 4] {
        let wx = catmull_rom(tx);
        let wy = catmull_rom(ty);
        let mut out = [0.0f32; 4];
        for (j, wyj) in wy.iter().enumerate() {
            for (i, wxi) in wx.iter().enumerate() {
                let p = premultiply_pixel(self.texel(ix - 1 + i as i64, iy - 1 + j as i64));
                let w = wxi * wyj;
                for c in 0..4 {
                    out[c] += p[c] * w;
                }
            }
        }
        let a = out[3].clamp(0.0, 1.0);
        let brightest = a * S::CEILING;
        [
            out[0].clamp(0.0, brightest),
            out[1].clamp(0.0, brightest),
            out[2].clamp(0.0, brightest),
            a,
        ]
    }
}

fn catmull_rom(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    ]
}

impl Transform {
    /// Whether a picture of `size` comes out on a `canvas` just as it is.
    pub fn keeps(&self, size: (u32, u32), canvas: (u32, u32)) -> bool {
        let unmoved = Transform {
            anchor: self.anchor,
            fit: self.fit,
            sampling: self.sampling,
            ..Transform::default()
        };
        size == canvas && *self == unmoved
    }
}

/// Renders `src` through `transform` onto a transparent `canvas_w` x `canvas_h` frame.
pub fn transform_frame<S: Sample>(
    src: &Raster<S>,
    transform: &Transform,
    canvas_w: u32,
    canvas_h: u32,
) -> Result<Raster<S>, EngineError> {
    let sampler = Sampler::new(src, transform, canvas_w, canvas_h)?;
    build_frame(canvas_w, canvas_h, |y, row| {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            out.copy_from_slice(&sampler.pixel(x as u32, y));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::noise;
    use crate::testing::max_abs_diff;
    use reframe_frame::Frame;

    fn tf(f: impl FnOnce(&mut Transform)) -> Transform {
        let mut t = Transform::default();
        f(&mut t);
        t
    }

    #[test]
    fn identity_is_bit_exact_for_every_sampler_and_fit() {
        let src = noise(37, 23, 5).unwrap();
        for sampling in [Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic] {
            for fit in [FitMode::Fit, FitMode::Fill, FitMode::Stretch] {
                let t = tf(|t| {
                    t.sampling = sampling;
                    t.fit = fit;
                });
                let out = transform_frame(&src, &t, 37, 23).unwrap();
                assert_eq!(out, src, "{sampling:?} {fit:?}");
            }
        }
    }

    #[test]
    fn identity_preserves_transparent_pixel_colour() {
        let src = Frame::from_rgba(2, 1, vec![9, 8, 7, 0, 1, 2, 3, 1]).unwrap();
        let out = transform_frame(&src, &Transform::default(), 2, 1).unwrap();
        assert_eq!(out, src);
    }

    fn rot90(src: &Frame, quarter_turns: u32) -> Frame {
        let n = src.width();
        let mut out = Frame::new(n, n).unwrap();
        for y in 0..n {
            for x in 0..n {
                let (dx, dy) = match quarter_turns % 4 {
                    0 => (x, y),
                    1 => (n - 1 - y, x),
                    2 => (n - 1 - x, n - 1 - y),
                    _ => (y, n - 1 - x),
                };
                out.set_pixel(dx, dy, src.pixel(x, y).unwrap());
            }
        }
        out
    }

    #[test]
    fn right_angle_rotations_are_exact_permutations() {
        for n in [1u32, 2, 5, 8, 31] {
            let src = noise(n, n, u64::from(n)).unwrap();
            for turns in 0..4 {
                for sampling in [Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic] {
                    let t = tf(|t| {
                        t.rotation_deg = 90.0 * turns as f32;
                        t.sampling = sampling;
                    });
                    let out = transform_frame(&src, &t, n, n).unwrap();
                    assert_eq!(out, rot90(&src, turns), "n={n} turns={turns} {sampling:?}");
                }
            }
        }
    }

    #[test]
    fn negative_and_large_angles_wrap() {
        let src = noise(6, 6, 2).unwrap();
        let a = transform_frame(&src, &tf(|t| t.rotation_deg = -90.0), 6, 6).unwrap();
        let b = transform_frame(&src, &tf(|t| t.rotation_deg = 270.0), 6, 6).unwrap();
        let c = transform_frame(&src, &tf(|t| t.rotation_deg = 630.0), 6, 6).unwrap();
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    #[test]
    fn flips_mirror_and_twice_is_identity() {
        let src = noise(9, 7, 3).unwrap();
        let h = transform_frame(&src, &tf(|t| t.flip_h = true), 9, 7).unwrap();
        let v = transform_frame(&src, &tf(|t| t.flip_v = true), 9, 7).unwrap();
        for y in 0..7 {
            for x in 0..9 {
                assert_eq!(h.pixel(x, y), src.pixel(8 - x, y));
                assert_eq!(v.pixel(x, y), src.pixel(x, 6 - y));
            }
        }
        let hh = transform_frame(&h, &tf(|t| t.flip_h = true), 9, 7).unwrap();
        assert_eq!(hh, src);
        let both = tf(|t| {
            t.flip_h = true;
            t.flip_v = true;
        });
        let once = transform_frame(&src, &both, 9, 7).unwrap();
        assert_eq!(transform_frame(&once, &both, 9, 7).unwrap(), src);
    }

    #[test]
    fn integer_translation_shifts_pixels() {
        let src = noise(8, 8, 4).unwrap();
        let t = tf(|t| t.position = [3.0, -2.0]);
        let out = transform_frame(&src, &t, 8, 8).unwrap();
        for y in 0..8u32 {
            for x in 0..8u32 {
                let expected = if (3..8).contains(&x) && y + 2 < 8 {
                    src.pixel(x - 3, y + 2).unwrap()
                } else {
                    [0, 0, 0, 0]
                };
                assert_eq!(out.pixel(x, y).unwrap(), expected, "({x},{y})");
            }
        }
    }

    #[test]
    fn integer_upscale_with_nearest_replicates_pixels() {
        let src = noise(4, 4, 9).unwrap();
        let t = tf(|t| t.sampling = Sampling::Nearest);
        let out = transform_frame(&src, &t, 12, 12).unwrap();
        for y in 0..12 {
            for x in 0..12 {
                assert_eq!(out.pixel(x, y), src.pixel(x / 3, y / 3));
            }
        }
    }

    #[test]
    fn bilinear_half_pixel_shift_is_the_average() {
        let src = Frame::from_rgba(2, 1, vec![0, 0, 0, 255, 100, 200, 250, 255]).unwrap();
        let t = tf(|t| t.position = [-0.5, 0.0]);
        let out = transform_frame(&src, &t, 2, 1).unwrap();
        // destination pixel 0 samples source u = 1.0 -> average of both texels, fully covered
        assert_eq!(out.pixel(0, 0).unwrap(), [50, 100, 125, 255]);
    }

    #[test]
    fn bicubic_on_flat_and_linear_ramps() {
        let flat = Frame::filled(8, 8, [10, 90, 200, 255]).unwrap();
        let t = tf(|t| {
            t.sampling = Sampling::Bicubic;
            t.position = [0.3, 0.7];
            t.scale = [1.7, 1.7];
        });
        let out = transform_frame(&flat, &t, 20, 20).unwrap();
        assert_eq!(out.pixel(10, 10).unwrap(), [10, 90, 200, 255]);

        // Catmull-Rom reproduces linear ramps exactly (away from edges).
        let mut ramp = Frame::new(16, 1).unwrap();
        for x in 0..16u32 {
            ramp.set_pixel(x, 0, [(x * 10) as u8, 0, 0, 255]);
        }
        let t = tf(|t| {
            t.sampling = Sampling::Bicubic;
            t.position = [-0.5, 0.0];
        });
        let out = transform_frame(&ramp, &t, 16, 1).unwrap();
        for x in 2..13u32 {
            // sample at source u = x + 0.5 + 0.5 -> value (x + 0.5) * 10 at texel centre offset
            let expected = ((x as f32 + 0.5) * 10.0).round() as u8;
            let got = out.pixel(x, 0).unwrap()[0];
            assert!(
                got.abs_diff(expected) <= 1,
                "x={x} got {got} want {expected}"
            );
        }
    }

    #[test]
    fn crop_selects_exact_subrectangle() {
        let src = noise(10, 10, 1).unwrap();
        let t = tf(|t| {
            t.crop = Crop {
                left: 0.2,
                top: 0.3,
                right: 0.3,
                bottom: 0.1,
            };
            t.fit = FitMode::Stretch;
            t.sampling = Sampling::Nearest;
        });
        // crop rect is x 2..7 (5 wide), y 3..9 (6 tall); stretch to the same size is identity
        let out = transform_frame(&src, &t, 5, 6).unwrap();
        for y in 0..6 {
            for x in 0..5 {
                assert_eq!(out.pixel(x, y), src.pixel(x + 2, y + 3));
            }
        }
    }

    #[test]
    fn zero_size_crop_is_rejected() {
        let src = noise(4, 4, 1).unwrap();
        let t = tf(|t| {
            t.crop = Crop {
                left: 0.5,
                right: 0.5,
                ..Crop::NONE
            }
        });
        assert_eq!(
            transform_frame(&src, &t, 4, 4),
            Err(EngineError::Degenerate { what: "crop" })
        );
        let tiny = tf(|t| t.crop.left = 0.1);
        let one = noise(1, 1, 1).unwrap();
        assert!(transform_frame(&one, &tiny, 4, 4).is_ok());
        let t = tf(|t| {
            t.crop = Crop {
                top: 0.5,
                bottom: 0.5,
                ..Crop::NONE
            }
        });
        assert!(transform_frame(&src, &t, 4, 4).is_err());
    }

    #[test]
    fn fit_modes_place_source_correctly() {
        let src = Frame::filled(4, 2, [255, 0, 0, 255]).unwrap();
        let fit = tf(|t| t.sampling = Sampling::Nearest);
        let out = transform_frame(&src, &fit, 8, 8).unwrap();
        // 4x2 into 8x8 fit: scale 2 -> 8x4 band, rows 2..6
        assert_eq!(out.pixel(0, 1).unwrap()[3], 0);
        assert_eq!(out.pixel(0, 2).unwrap(), [255, 0, 0, 255]);
        assert_eq!(out.pixel(7, 5).unwrap(), [255, 0, 0, 255]);
        assert_eq!(out.pixel(7, 6).unwrap()[3], 0);

        let fill = tf(|t| {
            t.fit = FitMode::Fill;
            t.sampling = Sampling::Nearest;
        });
        let out = transform_frame(&src, &fill, 8, 8).unwrap();
        assert!(out.data().chunks_exact(4).all(|p| p == [255, 0, 0, 255]));

        let stretch = tf(|t| t.fit = FitMode::Stretch);
        let out = transform_frame(&src, &stretch, 8, 8).unwrap();
        assert!(out.data().chunks_exact(4).all(|p| p == [255, 0, 0, 255]));
    }

    #[test]
    fn edges_are_antialiased_for_bilinear_but_hard_for_nearest() {
        let src = Frame::filled(4, 4, [255, 255, 255, 255]).unwrap();
        // shift by half a pixel: left column is half covered
        let shifted = tf(|t| t.position = [0.5, 0.0]);
        let canvas = transform_frame(&src, &shifted, 4, 4).unwrap();
        let edge = canvas.pixel(0, 1).unwrap();
        assert_eq!(&edge[..3], &[255, 255, 255]);
        assert!((i32::from(edge[3]) - 128).abs() <= 1, "alpha {}", edge[3]);
        let hard = tf(|t| {
            t.position = [0.5, 0.0];
            t.sampling = Sampling::Nearest;
        });
        let canvas = transform_frame(&src, &hard, 4, 4).unwrap();
        assert!(canvas.pixel(0, 1).unwrap()[3] == 255 || canvas.pixel(0, 1).unwrap()[3] == 0);
    }

    #[test]
    fn transparent_texels_do_not_bleed_colour() {
        let src = Frame::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
        let t = tf(|t| t.position = [-0.5, 0.0]);
        let out = transform_frame(&src, &t, 2, 1).unwrap();
        let p = out.pixel(0, 0).unwrap();
        assert_eq!(&p[..3], &[255, 0, 0], "colour stays red: {p:?}");
        assert!((i32::from(p[3]) - 128).abs() <= 1);
    }

    #[test]
    fn arbitrary_rotation_keeps_centre_and_clears_corners() {
        let src = Frame::filled(32, 32, [200, 100, 50, 255]).unwrap();
        let t = tf(|t| t.rotation_deg = 45.0);
        let out = transform_frame(&src, &t, 32, 32).unwrap();
        assert_eq!(out.pixel(16, 16).unwrap(), [200, 100, 50, 255]);
        assert_eq!(out.pixel(0, 0).unwrap()[3], 0);
        assert_eq!(out.pixel(31, 0).unwrap()[3], 0);
    }

    #[test]
    fn anchor_moves_the_pivot() {
        let src = Frame::filled(8, 8, [255, 255, 255, 255]).unwrap();
        let t = tf(|t| {
            t.anchor = [0.0, 0.0];
            t.scale = [0.5, 0.5];
            t.sampling = Sampling::Nearest;
        });
        let out = transform_frame(&src, &t, 8, 8).unwrap();
        // pivot at top-left of the source (canvas 0,0), shrunk to a 4x4 square from there
        assert_eq!(out.pixel(0, 0).unwrap()[3], 255);
        assert_eq!(out.pixel(3, 3).unwrap()[3], 255);
        assert_eq!(out.pixel(4, 4).unwrap()[3], 0);
    }

    #[test]
    fn hostile_parameters_are_typed_errors() {
        let src = noise(4, 4, 1).unwrap();
        let bad = [
            tf(|t| t.scale = [f32::NAN, 1.0]),
            tf(|t| t.scale = [1.0, f32::INFINITY]),
            tf(|t| t.scale = [0.0, 1.0]),
            tf(|t| t.scale = [1e-9, 1.0]),
            tf(|t| t.scale = [1e9, 1.0]),
            tf(|t| t.rotation_deg = f32::NAN),
            tf(|t| t.rotation_deg = f32::INFINITY),
            tf(|t| t.rotation_deg = 1e12),
            tf(|t| t.position = [f32::NAN, 0.0]),
            tf(|t| t.position = [0.0, 1e12]),
            tf(|t| t.anchor = [f32::NEG_INFINITY, 0.0]),
            tf(|t| t.anchor = [5000.0, 0.0]),
            tf(|t| t.crop.left = -0.1),
            tf(|t| t.crop.top = f32::NAN),
            tf(|t| t.crop.right = 1.5),
        ];
        for (i, t) in bad.iter().enumerate() {
            assert!(transform_frame(&src, t, 4, 4).is_err(), "case {i}");
        }
        assert!(transform_frame(&src, &Transform::default(), 0, 4).is_err());
        assert!(transform_frame(&src, &Transform::default(), 4, 20000).is_err());
    }

    #[test]
    fn extreme_but_valid_parameters_do_not_panic() {
        let one = Frame::filled(1, 1, [1, 2, 3, 255]).unwrap();
        let src = noise(5, 5, 8).unwrap();
        for sampling in [Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic] {
            for (scale, rot, pos) in [
                (1e6, 33.0, 0.0),
                (-1e6, 1e7, 1e7),
                (1e-6, -1e7, -1e7),
                (1.0, 12345.678, 9.9e6),
            ] {
                let t = tf(|t| {
                    t.scale = [scale, scale];
                    t.rotation_deg = rot;
                    t.position = [pos, -pos];
                    t.sampling = sampling;
                });
                transform_frame(&one, &t, 3, 3).unwrap();
                transform_frame(&src, &t, 9, 4).unwrap();
            }
        }
    }

    #[test]
    fn one_by_one_frames() {
        let one = Frame::filled(1, 1, [9, 8, 7, 255]).unwrap();
        let out = transform_frame(&one, &Transform::default(), 1, 1).unwrap();
        assert_eq!(out, one);
        let big = transform_frame(&one, &Transform::default(), 5, 5).unwrap();
        assert_eq!(big.pixel(2, 2).unwrap(), [9, 8, 7, 255]);
    }

    #[test]
    fn huge_scale_samples_a_single_texel() {
        let src = Frame::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let t = tf(|t| {
            t.scale = [1e6, 1e6];
            t.sampling = Sampling::Nearest;
        });
        let out = transform_frame(&src, &t, 4, 4).unwrap();
        assert!(
            out.data()
                .chunks_exact(4)
                .all(|p| p == [255, 0, 0, 255] || p == [0, 0, 255, 255])
        );
    }

    #[test]
    fn sampling_modes_agree_on_smooth_content_within_tolerance() {
        let src =
            crate::generate::linear_gradient(32, 32, [0, 0, 0, 255], [255, 255, 255, 255], 30.0)
                .unwrap();
        let mk = |s| {
            tf(|t| {
                t.sampling = s;
                t.rotation_deg = 17.0;
                t.scale = [0.8, 0.8];
            })
        };
        let b = transform_frame(&src, &mk(Sampling::Bilinear), 32, 32).unwrap();
        let c = transform_frame(&src, &mk(Sampling::Bicubic), 32, 32).unwrap();
        let center_a = b.pixel(16, 16).unwrap();
        let center_b = c.pixel(16, 16).unwrap();
        assert!(center_a[0].abs_diff(center_b[0]) <= 3);
        assert!(max_abs_diff(&b, &c).unwrap() <= 40);
    }

    #[test]
    fn catmull_rom_weights_sum_to_one_and_are_interpolating() {
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let w = catmull_rom(t);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        assert_eq!(catmull_rom(0.0), [0.0, 1.0, 0.0, 0.0]);
    }
}
