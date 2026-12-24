//! Two-input transitions. `transition(a, b, kind, progress, ease)` maps eased progress `p` in
//! 0..=1 to a frame; `p == 0` returns `a` exactly and `p == 1` returns `b` exactly for every
//! kind (short-circuited, and asserted by the tests for each kind).
//!
//! Direction names say where the incoming picture `b` comes from or moves toward: `SlideLeft`
//! pushes `b` in from the right edge moving left over a stationary `a`; `PushLeft` moves both
//! pictures left; `WipeLeft` reveals `b` from the right edge towards the left; `WipeRight` from
//! the left edge. Edges of wipes are anti-aliased by a one-pixel ramp. Mixing is premultiplied.

use reframe_frame::{Raster, Sample};

use crate::background::{BlurKind, blur};
use crate::blend::{BlendMode, composite};
use crate::color::{premultiply_pixel, unpremultiply_pixel};
use crate::error::EngineError;
use crate::generate::{solid, splitmix64};
use crate::transform::{FitMode, Sampling, Transform, transform_frame};
use crate::util::{build_frame, in_range, px, same_size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ease {
    Linear,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    InOutSine,
    /// CSS-style `cubic-bezier(x1, y1, x2, y2)`; `x1` and `x2` must be within 0..=1.
    CubicBezier {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
}

impl Ease {
    pub fn validate(&self) -> Result<(), EngineError> {
        if let Ease::CubicBezier { x1, y1, x2, y2 } = *self {
            in_range("ease x1", x1, 0.0, 1.0)?;
            in_range("ease x2", x2, 0.0, 1.0)?;
            in_range("ease y1", y1, -10.0, 10.0)?;
            in_range("ease y2", y2, -10.0, 10.0)?;
        }
        Ok(())
    }

    /// Maps `t` (clamped to 0..=1) through the curve. `apply(0) == 0` and `apply(1) == 1`
    /// exactly; the output is clamped to 0..=1.
    pub fn apply(&self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        if t == 0.0 || t == 1.0 {
            return t;
        }
        let v = match *self {
            Ease::Linear => t,
            Ease::InQuad => t * t,
            Ease::OutQuad => t * (2.0 - t),
            Ease::InOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    -1.0 + (4.0 - 2.0 * t) * t
                }
            }
            Ease::InCubic => t * t * t,
            Ease::OutCubic => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            Ease::InOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    let u = -2.0 * t + 2.0;
                    1.0 - u * u * u / 2.0
                }
            }
            Ease::InOutSine => -((std::f32::consts::PI * t).cos() - 1.0) / 2.0,
            Ease::CubicBezier { x1, y1, x2, y2 } => cubic_bezier(x1, y1, x2, y2, t),
        };
        v.clamp(0.0, 1.0)
    }
}

fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let (x1, x2) = (f64::from(x1.clamp(0.0, 1.0)), f64::from(x2.clamp(0.0, 1.0)));
    let (y1, y2) = (f64::from(y1), f64::from(y2));
    let bez = |a: f64, b: f64, s: f64| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < f64::from(x) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.0) as f32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionKind {
    Fade,
    DipToBlack,
    DipToWhite,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    PushLeft,
    PushRight,
    PushUp,
    PushDown,
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    WipeDiagonal,
    IrisOpen,
    IrisClose,
    ClockWipe,
    RadialWipe,
    ZoomIn,
    ZoomOut,
    CrossZoom,
    BlurDissolve,
    /// Horizontal bands switch at random moments and jitter sideways; fully determined by `seed`.
    GlitchSlice {
        seed: u64,
    },
    BarnDoorHorizontal,
    BarnDoorVertical,
    SplitHorizontal,
    SplitVertical,
    FlipHorizontal,
    Checkerboard,
    BlindsHorizontal,
    BlindsVertical,
    /// Dark areas of `a` switch to `b` first (see [`luma_wipe`] for a custom map).
    Luma,
}

impl TransitionKind {
    /// Every kind once (the glitch uses seed 0).
    pub fn catalog() -> Vec<TransitionKind> {
        use TransitionKind::*;
        vec![
            Fade,
            DipToBlack,
            DipToWhite,
            SlideLeft,
            SlideRight,
            SlideUp,
            SlideDown,
            PushLeft,
            PushRight,
            PushUp,
            PushDown,
            WipeLeft,
            WipeRight,
            WipeUp,
            WipeDown,
            WipeDiagonal,
            IrisOpen,
            IrisClose,
            ClockWipe,
            RadialWipe,
            ZoomIn,
            ZoomOut,
            CrossZoom,
            BlurDissolve,
            GlitchSlice { seed: 0 },
            BarnDoorHorizontal,
            BarnDoorVertical,
            SplitHorizontal,
            SplitVertical,
            FlipHorizontal,
            Checkerboard,
            BlindsHorizontal,
            BlindsVertical,
            Luma,
        ]
    }

    pub fn name(self) -> &'static str {
        use TransitionKind::*;
        match self {
            Fade => "fade",
            DipToBlack => "dip_to_black",
            DipToWhite => "dip_to_white",
            SlideLeft => "slide_left",
            SlideRight => "slide_right",
            SlideUp => "slide_up",
            SlideDown => "slide_down",
            PushLeft => "push_left",
            PushRight => "push_right",
            PushUp => "push_up",
            PushDown => "push_down",
            WipeLeft => "wipe_left",
            WipeRight => "wipe_right",
            WipeUp => "wipe_up",
            WipeDown => "wipe_down",
            WipeDiagonal => "wipe_diagonal",
            IrisOpen => "iris_open",
            IrisClose => "iris_close",
            ClockWipe => "clock_wipe",
            RadialWipe => "radial_wipe",
            ZoomIn => "zoom_in",
            ZoomOut => "zoom_out",
            CrossZoom => "cross_zoom",
            BlurDissolve => "blur_dissolve",
            GlitchSlice { .. } => "glitch_slice",
            BarnDoorHorizontal => "barn_door_horizontal",
            BarnDoorVertical => "barn_door_vertical",
            SplitHorizontal => "split_horizontal",
            SplitVertical => "split_vertical",
            FlipHorizontal => "flip_horizontal",
            Checkerboard => "checkerboard",
            BlindsHorizontal => "blinds_horizontal",
            BlindsVertical => "blinds_vertical",
            Luma => "luma",
        }
    }
}

/// Premultiplied mix of two straight pixels; `t <= 0` is exactly `a`, `t >= 1` exactly `b`.
fn mix<S: Sample>(a: [S; 4], b: [S; 4], t: f32) -> [S; 4] {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    if a[3] == S::FULL && b[3] == S::FULL {
        let m = |x: S, y: S| S::from_unit((x.level() + (y.level() - x.level()) * t) / 255.0);
        return [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), S::FULL];
    }
    let (pa, pb) = (premultiply_pixel(a), premultiply_pixel(b));
    let mut m = [0.0f32; 4];
    for i in 0..4 {
        m[i] = pa[i] + (pb[i] - pa[i]) * t;
    }
    unpremultiply_pixel(m)
}

fn ramp(edge: f64, coordinate: f64) -> f32 {
    (edge - coordinate).clamp(0.0, 1.0) as f32
}

struct Geo {
    w: f64,
    h: f64,
    p: f64,
}

/// Reveal weight (0 = `a`, 1 = `b`) for the mask-style kinds; `None` for the others.
fn reveal(kind: TransitionKind, g: &Geo, x: u32, y: u32) -> Option<f32> {
    use TransitionKind::*;
    let (xf, yf) = (f64::from(x), f64::from(y));
    let (cx, cy) = (xf + 0.5, yf + 0.5);
    let (dx, dy) = (cx - g.w / 2.0, cy - g.h / 2.0);
    let dist = dx.hypot(dy);
    Some(match kind {
        Fade => g.p as f32,
        WipeLeft => ramp(g.p * (g.w + 1.0), g.w - 1.0 - xf),
        WipeRight => ramp(g.p * (g.w + 1.0), xf),
        WipeUp => ramp(g.p * (g.h + 1.0), g.h - 1.0 - yf),
        WipeDown => ramp(g.p * (g.h + 1.0), yf),
        WipeDiagonal => ramp(g.p * (g.w + g.h + 1.0), xf + yf),
        IrisOpen => ramp(g.p * (g.w.hypot(g.h) / 2.0 + 1.0), dist),
        IrisClose => 1.0 - ramp((1.0 - g.p) * (g.w.hypot(g.h) / 2.0 + 1.0), dist),
        ClockWipe => {
            let theta = dx.atan2(-dy).rem_euclid(std::f64::consts::TAU);
            ((g.p * std::f64::consts::TAU - theta) * dist.max(1.0)).clamp(0.0, 1.0) as f32
        }
        RadialWipe => {
            let theta = dx.atan2(dy).abs();
            ((g.p * std::f64::consts::PI - theta) * dist.max(1.0)).clamp(0.0, 1.0) as f32
        }
        BarnDoorHorizontal => ramp(g.p * (g.w / 2.0 + 1.0), dx.abs()),
        BarnDoorVertical => ramp(g.p * (g.h / 2.0 + 1.0), dy.abs()),
        SplitHorizontal => ramp(g.p * (g.w / 2.0 + 1.0), g.w / 2.0 - dx.abs()),
        SplitVertical => ramp(g.p * (g.h / 2.0 + 1.0), g.h / 2.0 - dy.abs()),
        Checkerboard => {
            const CELLS: f64 = 8.0;
            let (cw, ch) = (g.w / CELLS, g.h / CELLS);
            let (ix, iy) = ((cx / cw).floor(), (cy / ch).floor());
            let parity = (ix + iy).rem_euclid(2.0);
            let local = (g.p * 2.0 - parity).clamp(0.0, 1.0);
            ramp(local * (cw + 1.0), cx - ix * cw - 0.5)
        }
        BlindsHorizontal => {
            const SLATS: f64 = 10.0;
            let slat = g.h / SLATS;
            ramp(g.p * (slat + 1.0), cy - (cy / slat).floor() * slat - 0.5)
        }
        BlindsVertical => {
            const SLATS: f64 = 10.0;
            let slat = g.w / SLATS;
            ramp(g.p * (slat + 1.0), cx - (cx / slat).floor() * slat - 0.5)
        }
        _ => return None,
    })
}

fn zoomed<S: Sample>(frame: &Raster<S>, factor: f32) -> Result<Raster<S>, EngineError> {
    let t = Transform {
        scale: [factor, factor],
        fit: FitMode::Stretch,
        sampling: Sampling::Bilinear,
        ..Transform::default()
    };
    transform_frame(frame, &t, frame.width(), frame.height())
}

fn mix_frames<S: Sample>(a: &Raster<S>, b: &Raster<S>, t: f32) -> Result<Raster<S>, EngineError> {
    let (da, db) = (a.data(), b.data());
    build_frame(a.width(), a.height(), |y, row| {
        let start = y as usize * a.row_len();
        for (i, out) in row.chunks_exact_mut(4).enumerate() {
            let o = start + i * 4;
            let pa = [da[o], da[o + 1], da[o + 2], da[o + 3]];
            let pb = [db[o], db[o + 1], db[o + 2], db[o + 3]];
            out.copy_from_slice(&mix(pa, pb, t));
        }
    })
}

fn shifted<S: Sample>(
    a: &Raster<S>,
    b: &Raster<S>,
    kind: TransitionKind,
    p: f64,
) -> Result<Raster<S>, EngineError> {
    use TransitionKind::*;
    let (w, h) = (i64::from(a.width()), i64::from(a.height()));
    let ox = (p * w as f64).round() as i64;
    let oy = (p * h as f64).round() as i64;
    build_frame(a.width(), a.height(), |y, row| {
        let y = i64::from(y);
        for (xi, out) in row.chunks_exact_mut(4).enumerate() {
            let x = xi as i64;
            let (frame, sx, sy) = match kind {
                SlideLeft => pick(x < w - ox, a, x, y, b, x - (w - ox), y),
                SlideRight => pick(x >= ox, a, x, y, b, x - ox + w, y),
                SlideUp => pick(y < h - oy, a, x, y, b, x, y - (h - oy)),
                SlideDown => pick(y >= oy, a, x, y, b, x, y - oy + h),
                PushLeft => pick(x + ox < w, a, x + ox, y, b, x + ox - w, y),
                PushRight => pick(x - ox >= 0, a, x - ox, y, b, x - ox + w, y),
                PushUp => pick(y + oy < h, a, x, y + oy, b, x, y + oy - h),
                _ => pick(y - oy >= 0, a, x, y - oy, b, x, y - oy + h),
            };
            out.copy_from_slice(&px(frame, sx as u32, sy as u32));
        }
    })
}

fn pick<'f, S>(
    first: bool,
    a: &'f Raster<S>,
    ax: i64,
    ay: i64,
    b: &'f Raster<S>,
    bx: i64,
    by: i64,
) -> (&'f Raster<S>, i64, i64) {
    if first { (a, ax, ay) } else { (b, bx, by) }
}

fn glitch<S: Sample>(
    a: &Raster<S>,
    b: &Raster<S>,
    seed: u64,
    p: f64,
) -> Result<Raster<S>, EngineError> {
    const BANDS: u32 = 16;
    let (w, h) = (i64::from(a.width()), a.height());
    let band_h = h.div_ceil(BANDS).max(1);
    let jitter_scale = (p * std::f64::consts::PI).sin() * 0.15 * w as f64;
    build_frame(a.width(), h, |y, row| {
        let band = u64::from(y / band_h);
        let r1 = splitmix64(seed ^ band.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let r2 = splitmix64(r1);
        let threshold = (r1 >> 11) as f64 / (1u64 << 53) as f64;
        let unit = (r2 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let shift = (unit * jitter_scale).round() as i64;
        let frame = if p > threshold { b } else { a };
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let sx = (x as i64 + shift).rem_euclid(w);
            out.copy_from_slice(&px(frame, sx as u32, y));
        }
    })
}

fn luma_of<S: Sample>(p: [S; 4]) -> f32 {
    (0.299 * p[0].level() + 0.587 * p[1].level() + 0.114 * p[2].level()) / 255.0
}

const LUMA_SOFTNESS: f32 = 0.1;

/// Reveals `b` where the luminance of `map` is low first: a pixel switches when progress passes
/// its luminance, with a `softness` (0..=1) wide blend.
pub fn luma_wipe<S: Sample>(
    a: &Raster<S>,
    b: &Raster<S>,
    map: &Raster<S>,
    progress: f32,
    softness: f32,
    ease: Ease,
) -> Result<Raster<S>, EngineError> {
    same_size(a, b)?;
    same_size(a, map)?;
    ease.validate()?;
    in_range("progress", progress, 0.0, 1.0)?;
    in_range("softness", softness, 0.0, 1.0)?;
    let p = ease.apply(progress);
    if p <= 0.0 {
        return Ok(a.clone());
    }
    if p >= 1.0 {
        return Ok(b.clone());
    }
    let soft = softness.max(1e-4);
    build_frame(a.width(), a.height(), |y, row| {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let l = luma_of(px(map, x as u32, y));
            let t = ((p * (1.0 + soft) - l) / soft).clamp(0.0, 1.0);
            out.copy_from_slice(&mix(px(a, x as u32, y), px(b, x as u32, y), t));
        }
    })
}

/// Blends `a` into `b` as `progress` runs 0 to 1, after shaping it with `ease`. Frames must be
/// the same size.
pub fn transition<S: Sample>(
    a: &Raster<S>,
    b: &Raster<S>,
    kind: TransitionKind,
    progress: f32,
    ease: Ease,
) -> Result<Raster<S>, EngineError> {
    use TransitionKind::*;
    same_size(a, b)?;
    ease.validate()?;
    in_range("progress", progress, 0.0, 1.0)?;
    let p = ease.apply(progress);
    if p <= 0.0 {
        return Ok(a.clone());
    }
    if p >= 1.0 {
        return Ok(b.clone());
    }
    let pd = f64::from(p);
    let (w, h) = (a.width(), a.height());
    let max_side = f64::from(w.max(h));
    match kind {
        SlideLeft | SlideRight | SlideUp | SlideDown | PushLeft | PushRight | PushUp | PushDown => {
            shifted(a, b, kind, pd)
        }
        DipToBlack | DipToWhite => {
            let level = if kind == DipToBlack {
                S::default()
            } else {
                S::FULL
            };
            let dip = solid(w, h, [level, level, level, S::FULL])?;
            if p < 0.5 {
                mix_frames(a, &dip, p * 2.0)
            } else {
                mix_frames(&dip, b, (p - 0.5) * 2.0)
            }
        }
        ZoomIn => mix_frames(&zoomed(a, 1.0 + 0.5 * p)?, b, p),
        ZoomOut => mix_frames(a, &zoomed(b, 1.0 + 0.5 * (1.0 - p))?, p),
        CrossZoom => mix_frames(
            &zoomed(a, 1.0 + 0.5 * p)?,
            &zoomed(b, 1.0 + 0.5 * (1.0 - p))?,
            p,
        ),
        BlurDissolve => {
            let max_sigma = (0.02 * max_side) as f32;
            let blurred_a = blur(a, max_sigma * p, BlurKind::Gaussian)?;
            let blurred_b = blur(b, max_sigma * (1.0 - p), BlurKind::Gaussian)?;
            mix_frames(&blurred_a, &blurred_b, p)
        }
        GlitchSlice { seed } => glitch(a, b, seed, pd),
        FlipHorizontal => {
            let factor = (pd * std::f64::consts::PI).cos().abs().max(1e-3) as f32;
            let face = if p < 0.5 { a } else { b };
            let t = Transform {
                scale: [factor, 1.0],
                fit: FitMode::Stretch,
                ..Transform::default()
            };
            let mut canvas = solid(w, h, [S::default(), S::default(), S::default(), S::FULL])?;
            composite(
                &mut canvas,
                &transform_frame(face, &t, w, h)?,
                BlendMode::Normal,
                1.0,
                None,
            )?;
            Ok(canvas)
        }
        Luma => luma_wipe(a, b, a, p, LUMA_SOFTNESS, Ease::Linear),
        _ => {
            let geo = Geo {
                w: f64::from(w),
                h: f64::from(h),
                p: pd,
            };
            let (da, db) = (a.data(), b.data());
            let row_len = a.row_len();
            build_frame(w, h, |y, row| {
                for (x, out) in row.chunks_exact_mut(4).enumerate() {
                    let o = y as usize * row_len + x * 4;
                    let pa = [da[o], da[o + 1], da[o + 2], da[o + 3]];
                    let pb = [db[o], db[o + 1], db[o + 2], db[o + 3]];
                    let t = reveal(kind, &geo, x as u32, y).unwrap_or(0.0);
                    out.copy_from_slice(&mix(pa, pb, t));
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::noise;
    use proptest::prelude::*;
    use reframe_frame::Frame;
    use std::collections::HashSet;

    fn pair(w: u32, h: u32) -> (Frame, Frame) {
        let a = Frame::filled(w, h, [255, 0, 0, 255]).unwrap();
        let b = Frame::filled(w, h, [0, 0, 255, 255]).unwrap();
        (a, b)
    }

    #[test]
    fn catalog_has_at_least_24_unique_kinds() {
        let catalog = TransitionKind::catalog();
        assert!(catalog.len() >= 24);
        let names: HashSet<_> = catalog.iter().map(|k| k.name()).collect();
        assert_eq!(names.len(), catalog.len());
    }

    #[test]
    fn endpoints_are_exact_for_every_kind_and_ease() {
        let a = noise(33, 21, 1).unwrap();
        let b = noise(33, 21, 2).unwrap();
        let eases = [
            Ease::Linear,
            Ease::InQuad,
            Ease::OutCubic,
            Ease::InOutSine,
            Ease::CubicBezier {
                x1: 0.42,
                y1: 0.0,
                x2: 0.58,
                y2: 1.0,
            },
        ];
        let mut kinds = TransitionKind::catalog();
        kinds.push(TransitionKind::GlitchSlice { seed: 99 });
        for kind in kinds {
            for ease in eases {
                assert_eq!(
                    transition(&a, &b, kind, 0.0, ease).unwrap(),
                    a,
                    "{kind:?} p=0"
                );
                assert_eq!(
                    transition(&a, &b, kind, 1.0, ease).unwrap(),
                    b,
                    "{kind:?} p=1"
                );
            }
        }
    }

    #[test]
    fn near_endpoints_are_close_to_the_endpoints() {
        // opaque, smooth inputs: just off 0 or 1 a transition must be visually the endpoint
        let (a, b) = pair(40, 30);
        for kind in TransitionKind::catalog() {
            if matches!(kind, TransitionKind::GlitchSlice { .. }) {
                continue;
            }
            let early = transition(&a, &b, kind, 1e-4, Ease::Linear).unwrap();
            let late = transition(&a, &b, kind, 1.0 - 1e-4, Ease::Linear).unwrap();
            let mae_a = crate::testing::mean_abs_error(&early, &a).unwrap();
            let mae_b = crate::testing::mean_abs_error(&late, &b).unwrap();
            assert!(mae_a < 8.0, "{kind:?} early mae {mae_a}");
            assert!(mae_b < 8.0, "{kind:?} late mae {mae_b}");
        }
    }

    #[test]
    fn midpoints_are_between_the_inputs_and_not_the_endpoints() {
        let (a, b) = pair(40, 30);
        for kind in TransitionKind::catalog() {
            // Luma on a flat `a` switches every pixel at once; it has its own test below.
            if kind == TransitionKind::Luma {
                continue;
            }
            let mid = transition(&a, &b, kind, 0.5, Ease::Linear).unwrap();
            assert_ne!(mid, a, "{kind:?}");
            assert_ne!(mid, b, "{kind:?}");
            assert_eq!(mid.width(), 40);
        }
    }

    #[test]
    fn fade_midpoint_is_the_average() {
        let (a, b) = pair(2, 2);
        let mid = transition(&a, &b, TransitionKind::Fade, 0.5, Ease::Linear).unwrap();
        assert_eq!(mid.pixel(0, 0).unwrap(), [128, 0, 128, 255]);
        let q = transition(&a, &b, TransitionKind::Fade, 0.25, Ease::Linear).unwrap();
        assert_eq!(q.pixel(1, 1).unwrap(), [191, 0, 64, 255]);
    }

    #[test]
    fn fade_handles_transparency_premultiplied() {
        let a = Frame::filled(1, 1, [255, 0, 0, 0]).unwrap();
        let b = Frame::filled(1, 1, [0, 0, 255, 255]).unwrap();
        let mid = transition(&a, &b, TransitionKind::Fade, 0.5, Ease::Linear).unwrap();
        assert_eq!(mid.pixel(0, 0).unwrap(), [0, 0, 255, 128]);
    }

    #[test]
    fn dip_goes_through_the_dip_colour_at_half() {
        let (a, b) = pair(2, 2);
        let black = transition(&a, &b, TransitionKind::DipToBlack, 0.5, Ease::Linear).unwrap();
        assert_eq!(black.pixel(0, 0).unwrap(), [0, 0, 0, 255]);
        let white = transition(&a, &b, TransitionKind::DipToWhite, 0.5, Ease::Linear).unwrap();
        assert_eq!(white.pixel(1, 1).unwrap(), [255, 255, 255, 255]);
        let quarter = transition(&a, &b, TransitionKind::DipToBlack, 0.25, Ease::Linear).unwrap();
        assert_eq!(quarter.pixel(0, 0).unwrap(), [128, 0, 0, 255]);
        let three = transition(&a, &b, TransitionKind::DipToBlack, 0.75, Ease::Linear).unwrap();
        assert_eq!(three.pixel(0, 0).unwrap(), [0, 0, 128, 255]);
    }

    #[test]
    fn slides_and_pushes_are_exact_pixel_shifts() {
        let a = noise(20, 10, 1).unwrap();
        let b = noise(20, 10, 2).unwrap();
        let p = 0.25; // 5 columns / 2.5 -> rounds to 3 rows
        let ox = 5u32;
        let oy = (0.25f64 * 10.0).round() as u32;
        let slide_l = transition(&a, &b, TransitionKind::SlideLeft, p, Ease::Linear).unwrap();
        let push_l = transition(&a, &b, TransitionKind::PushLeft, p, Ease::Linear).unwrap();
        let slide_r = transition(&a, &b, TransitionKind::SlideRight, p, Ease::Linear).unwrap();
        let push_r = transition(&a, &b, TransitionKind::PushRight, p, Ease::Linear).unwrap();
        let slide_u = transition(&a, &b, TransitionKind::SlideUp, p, Ease::Linear).unwrap();
        let push_u = transition(&a, &b, TransitionKind::PushUp, p, Ease::Linear).unwrap();
        let slide_d = transition(&a, &b, TransitionKind::SlideDown, p, Ease::Linear).unwrap();
        let push_d = transition(&a, &b, TransitionKind::PushDown, p, Ease::Linear).unwrap();
        for y in 0..10u32 {
            for x in 0..20u32 {
                let at = |f: &Frame| f.pixel(x, y).unwrap();
                // slide left: b enters from the right
                assert_eq!(
                    at(&slide_l),
                    if x < 20 - ox {
                        a.pixel(x, y).unwrap()
                    } else {
                        b.pixel(x - (20 - ox), y).unwrap()
                    }
                );
                assert_eq!(
                    at(&push_l),
                    if x + ox < 20 {
                        a.pixel(x + ox, y).unwrap()
                    } else {
                        b.pixel(x + ox - 20, y).unwrap()
                    }
                );
                assert_eq!(
                    at(&slide_r),
                    if x >= ox {
                        a.pixel(x, y).unwrap()
                    } else {
                        b.pixel(x + 20 - ox, y).unwrap()
                    }
                );
                assert_eq!(
                    at(&push_r),
                    if x >= ox {
                        a.pixel(x - ox, y).unwrap()
                    } else {
                        b.pixel(x + 20 - ox, y).unwrap()
                    }
                );
                assert_eq!(
                    at(&slide_u),
                    if y < 10 - oy {
                        a.pixel(x, y).unwrap()
                    } else {
                        b.pixel(x, y - (10 - oy)).unwrap()
                    }
                );
                assert_eq!(
                    at(&push_u),
                    if y + oy < 10 {
                        a.pixel(x, y + oy).unwrap()
                    } else {
                        b.pixel(x, y + oy - 10).unwrap()
                    }
                );
                assert_eq!(
                    at(&slide_d),
                    if y >= oy {
                        a.pixel(x, y).unwrap()
                    } else {
                        b.pixel(x, y + 10 - oy).unwrap()
                    }
                );
                assert_eq!(
                    at(&push_d),
                    if y >= oy {
                        a.pixel(x, y - oy).unwrap()
                    } else {
                        b.pixel(x, y + 10 - oy).unwrap()
                    }
                );
            }
        }
    }

    #[test]
    fn wipes_reveal_the_right_side_first() {
        let (a, b) = pair(20, 20);
        let blue = |f: &Frame, x, y| f.pixel(x, y).unwrap() == [0, 0, 255, 255];
        let red = |f: &Frame, x, y| f.pixel(x, y).unwrap() == [255, 0, 0, 255];
        let l = transition(&a, &b, TransitionKind::WipeLeft, 0.5, Ease::Linear).unwrap();
        assert!(blue(&l, 19, 5) && blue(&l, 12, 5) && red(&l, 0, 5) && red(&l, 7, 5));
        let r = transition(&a, &b, TransitionKind::WipeRight, 0.5, Ease::Linear).unwrap();
        assert!(blue(&r, 0, 5) && blue(&r, 7, 5) && red(&r, 19, 5) && red(&r, 12, 5));
        let u = transition(&a, &b, TransitionKind::WipeUp, 0.5, Ease::Linear).unwrap();
        assert!(blue(&u, 5, 19) && red(&u, 5, 0));
        let d = transition(&a, &b, TransitionKind::WipeDown, 0.5, Ease::Linear).unwrap();
        assert!(blue(&d, 5, 0) && red(&d, 5, 19));
        let diag = transition(&a, &b, TransitionKind::WipeDiagonal, 0.5, Ease::Linear).unwrap();
        assert!(blue(&diag, 0, 0) && red(&diag, 19, 19));
    }

    #[test]
    fn wipe_progress_is_monotone_per_pixel() {
        let (a, b) = pair(30, 20);
        for kind in [
            TransitionKind::WipeLeft,
            TransitionKind::WipeDiagonal,
            TransitionKind::IrisOpen,
            TransitionKind::IrisClose,
            TransitionKind::ClockWipe,
            TransitionKind::RadialWipe,
            TransitionKind::BarnDoorHorizontal,
            TransitionKind::SplitVertical,
            TransitionKind::Checkerboard,
            TransitionKind::BlindsHorizontal,
            TransitionKind::BlindsVertical,
            TransitionKind::Luma,
        ] {
            let mut last = transition(&a, &b, kind, 0.0, Ease::Linear).unwrap();
            for step in 1..=20 {
                let p = step as f32 / 20.0;
                let cur = transition(&a, &b, kind, p, Ease::Linear).unwrap();
                // red channel falls (a -> b) and blue rises, never reversing
                for (c, l) in cur.data().chunks_exact(4).zip(last.data().chunks_exact(4)) {
                    assert!(c[0] <= l[0] && c[2] >= l[2], "{kind:?} p={p}");
                }
                last = cur;
            }
        }
    }

    #[test]
    fn iris_open_grows_from_the_centre_and_close_shrinks_a() {
        let (a, b) = pair(41, 41);
        let open = transition(&a, &b, TransitionKind::IrisOpen, 0.3, Ease::Linear).unwrap();
        assert_eq!(open.pixel(20, 20).unwrap(), [0, 0, 255, 255]);
        assert_eq!(open.pixel(0, 0).unwrap(), [255, 0, 0, 255]);
        let close = transition(&a, &b, TransitionKind::IrisClose, 0.3, Ease::Linear).unwrap();
        assert_eq!(close.pixel(20, 20).unwrap(), [255, 0, 0, 255]);
        assert_eq!(close.pixel(0, 0).unwrap(), [0, 0, 255, 255]);
        // the one-pixel edge ramp is half covered at r - 0.5, so area ~ pi (r - 0.5)^2 with r = p * (half diagonal + 1)
        let r = 0.3 * (f64::from(41u32).hypot(41.0) / 2.0 + 1.0);
        let count: f64 = open
            .data()
            .chunks_exact(4)
            .map(|p| f64::from(255 - p[0]) / 255.0)
            .sum();
        let expected = std::f64::consts::PI * (r - 0.5) * (r - 0.5);
        assert!(
            (count - expected).abs() / expected < 0.08,
            "{count} vs {expected}"
        );
    }

    #[test]
    fn clock_wipe_sweeps_clockwise_from_twelve() {
        let (a, b) = pair(41, 41);
        let quarter = transition(&a, &b, TransitionKind::ClockWipe, 0.25, Ease::Linear).unwrap();
        // 3 o'clock is just inside the first quarter, 9 o'clock outside
        assert_eq!(quarter.pixel(30, 18).unwrap(), [0, 0, 255, 255]);
        assert_eq!(quarter.pixel(10, 20).unwrap(), [255, 0, 0, 255]);
        let half = transition(&a, &b, TransitionKind::ClockWipe, 0.5, Ease::Linear).unwrap();
        let blue = half
            .data()
            .chunks_exact(4)
            .filter(|p| p[2] == 255 && p[0] == 0)
            .count() as f64;
        assert!((blue / (41.0 * 41.0) - 0.5).abs() < 0.03, "{blue}");
    }

    #[test]
    fn radial_wipe_is_left_right_symmetric() {
        let (a, b) = pair(41, 41);
        let out = transition(&a, &b, TransitionKind::RadialWipe, 0.4, Ease::Linear).unwrap();
        for y in 0..41 {
            for x in 0..20 {
                assert_eq!(out.pixel(x, y), out.pixel(40 - x, y));
            }
        }
    }

    #[test]
    fn barn_doors_and_splits_are_symmetric() {
        let (a, b) = pair(40, 40);
        for kind in [
            TransitionKind::BarnDoorHorizontal,
            TransitionKind::SplitHorizontal,
        ] {
            let out = transition(&a, &b, kind, 0.4, Ease::Linear).unwrap();
            for x in 0..20 {
                assert_eq!(out.pixel(x, 5), out.pixel(39 - x, 5), "{kind:?}");
            }
        }
        for kind in [
            TransitionKind::BarnDoorVertical,
            TransitionKind::SplitVertical,
        ] {
            let out = transition(&a, &b, kind, 0.4, Ease::Linear).unwrap();
            for y in 0..20 {
                assert_eq!(out.pixel(5, y), out.pixel(5, 39 - y), "{kind:?}");
            }
        }
        // barn door opens from the middle, split closes from the edges
        let open = transition(
            &a,
            &b,
            TransitionKind::BarnDoorHorizontal,
            0.3,
            Ease::Linear,
        )
        .unwrap();
        assert_eq!(open.pixel(20, 5).unwrap(), [0, 0, 255, 255]);
        assert_eq!(open.pixel(0, 5).unwrap(), [255, 0, 0, 255]);
        let split = transition(&a, &b, TransitionKind::SplitHorizontal, 0.3, Ease::Linear).unwrap();
        assert_eq!(split.pixel(0, 5).unwrap(), [0, 0, 255, 255]);
        assert_eq!(split.pixel(20, 5).unwrap(), [255, 0, 0, 255]);
    }

    #[test]
    fn checkerboard_and_blinds_switch_in_cells() {
        let (a, b) = pair(40, 40);
        // 5-pixel cells: at p = 0.5 the even cells are fully switched, the odd ones not started
        let c = transition(&a, &b, TransitionKind::Checkerboard, 0.5, Ease::Linear).unwrap();
        assert_eq!(c.pixel(2, 2).unwrap(), [0, 0, 255, 255]);
        assert_eq!(c.pixel(7, 2).unwrap(), [255, 0, 0, 255]);
        assert_eq!(c.pixel(7, 7).unwrap(), [0, 0, 255, 255]);
        // 4-pixel slats: each slat is revealed from its top edge by 2.5 pixels
        let h = transition(&a, &b, TransitionKind::BlindsHorizontal, 0.5, Ease::Linear).unwrap();
        assert_eq!(h.pixel(5, 0).unwrap(), [0, 0, 255, 255]);
        assert_eq!(h.pixel(5, 1).unwrap(), [0, 0, 255, 255]);
        assert_eq!(h.pixel(5, 3).unwrap(), [255, 0, 0, 255]);
        assert_eq!(h.pixel(5, 4).unwrap(), [0, 0, 255, 255]);
        let v = transition(&a, &b, TransitionKind::BlindsVertical, 0.5, Ease::Linear).unwrap();
        assert_eq!(v.pixel(0, 5).unwrap(), [0, 0, 255, 255]);
        assert_eq!(v.pixel(3, 5).unwrap(), [255, 0, 0, 255]);
    }

    #[test]
    fn glitch_is_seeded_and_deterministic() {
        let a = noise(48, 32, 1).unwrap();
        let b = noise(48, 32, 2).unwrap();
        let g = |seed| {
            transition(
                &a,
                &b,
                TransitionKind::GlitchSlice { seed },
                0.5,
                Ease::Linear,
            )
            .unwrap()
        };
        assert_eq!(g(7), g(7));
        assert_ne!(g(7), g(8));
        // every row comes wholly from a or b up to a horizontal rotation
        let out = g(7);
        for y in 0..32u32 {
            let row: Vec<_> = (0..48).map(|x| out.pixel(x, y).unwrap()).collect();
            let from = |f: &Frame| -> bool {
                (0..48)
                    .any(|s| (0..48).all(|x| f.pixel((x + s) % 48, y).unwrap() == row[x as usize]))
            };
            assert!(from(&a) || from(&b), "row {y}");
        }
    }

    #[test]
    fn zoom_kinds_scale_around_the_centre() {
        let (a, b) = pair(40, 40);
        // zoom in: a's centre stays a's colour mixed with b; corners are a mix as well
        let z = transition(&a, &b, TransitionKind::ZoomIn, 0.5, Ease::Linear).unwrap();
        assert_eq!(z.pixel(20, 20).unwrap(), [128, 0, 128, 255]);
        let z = transition(&a, &b, TransitionKind::ZoomOut, 0.5, Ease::Linear).unwrap();
        assert_eq!(z.pixel(20, 20).unwrap(), [128, 0, 128, 255]);
        let z = transition(&a, &b, TransitionKind::CrossZoom, 0.5, Ease::Linear).unwrap();
        assert_eq!(z.pixel(20, 20).unwrap(), [128, 0, 128, 255]);
        // a checker pattern zoomed in leaves the centre pixel neighbourhood the same colour
        let checker =
            crate::generate::checkerboard(40, 40, 20, [255, 255, 255, 255], [0, 0, 0, 255])
                .unwrap();
        let z = transition(
            &checker,
            &checker,
            TransitionKind::ZoomIn,
            0.5,
            Ease::Linear,
        )
        .unwrap();
        assert_eq!(z.pixel(2, 2).unwrap()[0], 255);
        assert_eq!(z.pixel(37, 2).unwrap()[0], 0);
    }

    #[test]
    fn blur_dissolve_blurs_both_ends_of_the_dissolve() {
        let a =
            crate::generate::checkerboard(64, 64, 4, [255, 255, 255, 255], [0, 0, 0, 255]).unwrap();
        let b = Frame::filled(64, 64, [128, 128, 128, 255]).unwrap();
        let mid = transition(&a, &b, TransitionKind::BlurDissolve, 0.5, Ease::Linear).unwrap();
        // checker contrast is washed out: no pixel is pure white or black any more
        assert!(mid.data().chunks_exact(4).all(|p| p[0] > 20 && p[0] < 235));
    }

    #[test]
    fn flip_shows_a_narrowing_card_on_black() {
        let (a, b) = pair(40, 20);
        let early = transition(&a, &b, TransitionKind::FlipHorizontal, 0.25, Ease::Linear).unwrap();
        assert_eq!(early.pixel(20, 10).unwrap(), [255, 0, 0, 255]);
        assert_eq!(early.pixel(0, 10).unwrap(), [0, 0, 0, 255]);
        let late = transition(&a, &b, TransitionKind::FlipHorizontal, 0.75, Ease::Linear).unwrap();
        assert_eq!(late.pixel(20, 10).unwrap(), [0, 0, 255, 255]);
        // at exactly the half the card is edge-on (clamped width): mostly black
        let half = transition(&a, &b, TransitionKind::FlipHorizontal, 0.5, Ease::Linear).unwrap();
        assert_eq!(half.pixel(5, 10).unwrap(), [0, 0, 0, 255]);
    }

    #[test]
    fn luma_kind_uses_the_luminance_of_a() {
        let a = crate::generate::linear_gradient(64, 1, [0, 0, 0, 255], [255, 255, 255, 255], 0.0)
            .unwrap();
        let b = Frame::filled(64, 1, [255, 0, 0, 255]).unwrap();
        let mid = transition(&a, &b, TransitionKind::Luma, 0.5, Ease::Linear).unwrap();
        assert_eq!(mid.pixel(0, 0).unwrap(), [255, 0, 0, 255]);
        assert_eq!(mid.pixel(63, 0).unwrap(), a.pixel(63, 0).unwrap());
    }

    #[test]
    fn luma_wipe_switches_dark_pixels_first() {
        let mut map = Frame::filled(4, 1, [0, 0, 0, 255]).unwrap();
        for (x, v) in [0u8, 85, 170, 255].into_iter().enumerate() {
            map.set_pixel(x as u32, 0, [v, v, v, 255]);
        }
        let (a, b) = pair(4, 1);
        let out = luma_wipe(&a, &b, &map, 0.5, 0.05, Ease::Linear).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [0, 0, 255, 255]);
        assert_eq!(out.pixel(1, 0).unwrap(), [0, 0, 255, 255]);
        assert_eq!(out.pixel(3, 0).unwrap(), [255, 0, 0, 255]);
        assert_eq!(luma_wipe(&a, &b, &map, 0.0, 0.1, Ease::Linear).unwrap(), a);
        assert_eq!(luma_wipe(&a, &b, &map, 1.0, 0.1, Ease::Linear).unwrap(), b);
        let wrong = Frame::new(3, 1).unwrap();
        assert!(luma_wipe(&a, &b, &wrong, 0.5, 0.1, Ease::Linear).is_err());
        assert!(luma_wipe(&a, &b, &map, f32::NAN, 0.1, Ease::Linear).is_err());
        assert!(luma_wipe(&a, &b, &map, 0.5, 2.0, Ease::Linear).is_err());
        // hard threshold with zero softness still works
        luma_wipe(&a, &b, &map, 0.5, 0.0, Ease::Linear).unwrap();
    }

    #[test]
    fn eases_hit_endpoints_are_monotone_and_known_at_half() {
        let eases = [
            Ease::Linear,
            Ease::InQuad,
            Ease::OutQuad,
            Ease::InOutQuad,
            Ease::InCubic,
            Ease::OutCubic,
            Ease::InOutCubic,
            Ease::InOutSine,
            Ease::CubicBezier {
                x1: 0.25,
                y1: 0.1,
                x2: 0.25,
                y2: 1.0,
            },
        ];
        for e in eases {
            assert_eq!(e.apply(0.0), 0.0);
            assert_eq!(e.apply(1.0), 1.0);
            assert_eq!(e.apply(-3.0), 0.0);
            assert_eq!(e.apply(7.0), 1.0);
            assert_eq!(e.apply(f32::NAN), 0.0);
            let mut last = 0.0;
            for i in 1..=100 {
                let v = e.apply(i as f32 / 100.0);
                assert!(v >= last - 1e-6, "{e:?} at {i}");
                last = v;
            }
        }
        assert!((Ease::InQuad.apply(0.5) - 0.25).abs() < 1e-6);
        assert!((Ease::OutQuad.apply(0.5) - 0.75).abs() < 1e-6);
        assert!((Ease::InOutQuad.apply(0.25) - 0.125).abs() < 1e-6);
        assert!((Ease::InOutQuad.apply(0.75) - 0.875).abs() < 1e-6);
        assert!((Ease::InCubic.apply(0.5) - 0.125).abs() < 1e-6);
        assert!((Ease::OutCubic.apply(0.5) - 0.875).abs() < 1e-6);
        assert!((Ease::InOutCubic.apply(0.25) - 0.0625).abs() < 1e-6);
        assert!((Ease::InOutCubic.apply(0.75) - 0.9375).abs() < 1e-6);
        assert!((Ease::InOutSine.apply(0.5) - 0.5).abs() < 1e-6);
        // a bezier equal to the diagonal is the identity
        let lin = Ease::CubicBezier {
            x1: 1.0 / 3.0,
            y1: 1.0 / 3.0,
            x2: 2.0 / 3.0,
            y2: 2.0 / 3.0,
        };
        assert!((lin.apply(0.3) - 0.3).abs() < 1e-4);
        // overshoot control points stay clamped
        let over = Ease::CubicBezier {
            x1: 0.3,
            y1: -2.0,
            x2: 0.7,
            y2: 3.0,
        };
        for i in 0..=50 {
            let v = over.apply(i as f32 / 50.0);
            assert!((0.0..=1.0).contains(&v));
        }
    }

    #[test]
    fn invalid_arguments_are_typed_errors() {
        let (a, b) = pair(4, 4);
        let small = Frame::new(3, 4).unwrap();
        assert!(matches!(
            transition(&a, &small, TransitionKind::Fade, 0.5, Ease::Linear),
            Err(EngineError::SizeMismatch { .. })
        ));
        for p in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(transition(&a, &b, TransitionKind::Fade, p, Ease::Linear).is_err());
        }
        for e in [
            Ease::CubicBezier {
                x1: -0.1,
                y1: 0.0,
                x2: 0.5,
                y2: 1.0,
            },
            Ease::CubicBezier {
                x1: 0.1,
                y1: f32::NAN,
                x2: 0.5,
                y2: 1.0,
            },
            Ease::CubicBezier {
                x1: 0.1,
                y1: 0.0,
                x2: 1.5,
                y2: 1.0,
            },
            Ease::CubicBezier {
                x1: 0.1,
                y1: 99.0,
                x2: 0.5,
                y2: 1.0,
            },
        ] {
            assert!(transition(&a, &b, TransitionKind::Fade, 0.5, e).is_err());
        }
    }

    #[test]
    fn one_by_one_frames_work_for_every_kind() {
        let a = Frame::filled(1, 1, [255, 0, 0, 255]).unwrap();
        let b = Frame::filled(1, 1, [0, 0, 255, 255]).unwrap();
        for kind in TransitionKind::catalog() {
            for p in [0.0, 0.3, 0.5, 0.99, 1.0] {
                transition(&a, &b, kind, p, Ease::Linear).unwrap();
            }
        }
    }

    #[test]
    fn deterministic_across_thread_counts() {
        let a = noise(50, 30, 1).unwrap();
        let b = noise(50, 30, 2).unwrap();
        for kind in TransitionKind::catalog() {
            let run = |threads| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .build()
                    .unwrap()
                    .install(|| transition(&a, &b, kind, 0.37, Ease::InOutSine).unwrap())
            };
            assert_eq!(run(1), run(5), "{kind:?}");
        }
    }

    proptest! {
        #[test]
        fn any_progress_yields_valid_same_size_output(
            w in 1u32..24, h in 1u32..24, p in 0.0f32..=1.0, k in 0usize..34, seed in any::<u64>()
        ) {
            let a = noise(w, h, seed).unwrap();
            let b = noise(w, h, seed.wrapping_add(1)).unwrap();
            let kind = TransitionKind::catalog()[k];
            let out = transition(&a, &b, kind, p, Ease::Linear).unwrap();
            prop_assert_eq!((out.width(), out.height()), (w, h));
        }

        #[test]
        fn opaque_inputs_give_opaque_outputs(
            w in 1u32..16, h in 1u32..16, p in 0.0f32..=1.0, k in 0usize..34, c1 in any::<[u8; 3]>(), c2 in any::<[u8; 3]>()
        ) {
            let a = Frame::filled(w, h, [c1[0], c1[1], c1[2], 255]).unwrap();
            let b = Frame::filled(w, h, [c2[0], c2[1], c2[2], 255]).unwrap();
            let out = transition(&a, &b, TransitionKind::catalog()[k], p, Ease::Linear).unwrap();
            let kind = TransitionKind::catalog()[k];
            if !matches!(kind, TransitionKind::ZoomIn | TransitionKind::ZoomOut | TransitionKind::CrossZoom | TransitionKind::FlipHorizontal) {
                prop_assert!(out.data().chunks_exact(4).all(|px| px[3] == 255));
            }
        }
    }
}
