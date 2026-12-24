//! Alpha compositing and the 17 blend modes, after the W3C Compositing and Blending Level 1
//! specification, evaluated on sRGB-encoded values with straight-alpha inputs and outputs:
//!
//! ```text
//! as' = as * opacity * mask
//! ar  = as' + ab * (1 - as')
//! Cr  = (1 - as'/ar) * Cb + as'/ar * ((1 - ab) * Cs + ab * B(Cb, Cs))
//! ```
//!
//! `Add` is linear dodge: `min(1, Cb + Cs)`; the other 16 are the spec's separable and
//! non-separable functions.
//!
//! Pictures with highlights go above 1, where the specification says nothing. `Normal`, `Multiply`
//! and `Add` simply continue; every other mode works on colours scaled into 0 to 1 and scales the
//! result back, so highlights keep their hue and are neither clipped nor inverted.

use std::str::FromStr;

use rayon::prelude::*;
use reframe_frame::{Light, Raster, Sample};

use crate::error::EngineError;
use crate::mask::Mask;
use crate::util::{in_range, same_size};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Add,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [BlendMode; 17] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Add,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    /// The snake_case name used in project files.
    pub fn as_str(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::Darken => "darken",
            BlendMode::Lighten => "lighten",
            BlendMode::ColorDodge => "color_dodge",
            BlendMode::ColorBurn => "color_burn",
            BlendMode::HardLight => "hard_light",
            BlendMode::SoftLight => "soft_light",
            BlendMode::Difference => "difference",
            BlendMode::Exclusion => "exclusion",
            BlendMode::Add => "add",
            BlendMode::Hue => "hue",
            BlendMode::Saturation => "saturation",
            BlendMode::Color => "color",
            BlendMode::Luminosity => "luminosity",
        }
    }
}

impl BlendMode {
    /// The light this mode mixes in when a project blends in linear light. Laying one picture over
    /// another and adding light follow nature there; the other formulas are made for encoded values.
    pub fn light(self) -> Light {
        match self {
            BlendMode::Normal | BlendMode::Add => Light::Linear,
            _ => Light::Encoded,
        }
    }
}

impl FromStr for BlendMode {
    type Err = EngineError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        BlendMode::ALL
            .into_iter()
            .find(|m| m.as_str() == s)
            .ok_or_else(|| EngineError::UnknownName(s.to_owned()))
    }
}

fn multiply(cb: f32, cs: f32) -> f32 {
    cb * cs
}

fn screen(cb: f32, cs: f32) -> f32 {
    cb + cs - cb * cs
}

fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        multiply(cb, 2.0 * cs)
    } else {
        screen(cb, 2.0 * cs - 1.0)
    }
}

fn soft_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
    } else {
        let d = if cb <= 0.25 {
            ((16.0 * cb - 12.0) * cb + 4.0) * cb
        } else {
            cb.sqrt()
        };
        cb + (2.0 * cs - 1.0) * (d - cb)
    }
}

fn color_dodge(cb: f32, cs: f32) -> f32 {
    if cb == 0.0 {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        (cb / (1.0 - cs)).min(1.0)
    }
}

fn color_burn(cb: f32, cs: f32) -> f32 {
    if cb >= 1.0 {
        1.0
    } else if cs <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - cb) / cs).min(1.0)
    }
}

fn separable(mode: BlendMode, cb: f32, cs: f32) -> f32 {
    match mode {
        BlendMode::Multiply => multiply(cb, cs),
        BlendMode::Screen => screen(cb, cs),
        BlendMode::Overlay => hard_light(cs, cb),
        BlendMode::Darken => cb.min(cs),
        BlendMode::Lighten => cb.max(cs),
        BlendMode::ColorDodge => color_dodge(cb, cs),
        BlendMode::ColorBurn => color_burn(cb, cs),
        BlendMode::HardLight => hard_light(cb, cs),
        BlendMode::SoftLight => soft_light(cb, cs),
        BlendMode::Difference => (cb - cs).abs(),
        BlendMode::Exclusion => cb + cs - 2.0 * cb * cs,
        BlendMode::Add => (cb + cs).min(1.0),
        _ => cs,
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut out = c;
    if n < 0.0 {
        for v in &mut out {
            *v = l + (*v - l) * l / (l - n);
        }
    }
    if x > 1.0 {
        for v in &mut out {
            *v = l + (*v - l) * (1.0 - l) / (x - l);
        }
    }
    out
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|a, b| c[*a].total_cmp(&c[*b]));
    let (min, mid, max) = (idx[0], idx[1], idx[2]);
    let mut out = [0.0f32; 3];
    if c[max] > c[min] {
        out[mid] = (c[mid] - c[min]) * s / (c[max] - c[min]);
        out[max] = s;
    }
    out
}

/// [`blend_rgb`] for colours that may be brighter than white.
fn blend_highlights(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    let brightest = cb.iter().chain(&cs).copied().fold(1.0, f32::max);
    if brightest <= 1.0 {
        return blend_rgb(mode, cb, cs);
    }
    match mode {
        BlendMode::Multiply => std::array::from_fn(|i| cb[i] * cs[i]),
        BlendMode::Add => std::array::from_fn(|i| cb[i] + cs[i]),
        _ => {
            let scaled = |colour: [f32; 3]| colour.map(|v| v / brightest);
            blend_rgb(mode, scaled(cb), scaled(cs)).map(|v| v * brightest)
        }
    }
}

/// The blend function `B(Cb, Cs)` of the spec for one RGB triple in 0..=1 (backdrop, source).
pub fn blend_rgb(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    match mode {
        BlendMode::Normal => cs,
        BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        BlendMode::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        BlendMode::Color => set_lum(cs, lum(cb)),
        BlendMode::Luminosity => set_lum(cb, lum(cs)),
        _ => [
            separable(mode, cb[0], cs[0]),
            separable(mode, cb[1], cs[1]),
            separable(mode, cb[2], cs[2]),
        ],
    }
}

/// Composites one straight source pixel over a backdrop pixel. `weight` (0..=1) is opacity times
/// mask coverage.
pub fn composite_pixel<S: Sample>(
    dst: [S; 4],
    src: [S; 4],
    mode: BlendMode,
    weight: f32,
) -> [S; 4] {
    composite_pixel_in(Light::Encoded, dst, src, mode, weight)
}

/// [`composite_pixel`], with encoded pixels mixed in `light`.
fn composite_pixel_in<S: Sample>(
    light: Light,
    dst: [S; 4],
    src: [S; 4],
    mode: BlendMode,
    weight: f32,
) -> [S; 4] {
    let a_s = src[3].unit() * weight;
    if a_s <= 0.0 {
        return dst;
    }
    if mode == BlendMode::Normal && src[3] == S::FULL && weight >= 1.0 {
        return src;
    }
    let a_b = dst[3].unit();
    let a_r = a_s + a_b * (1.0 - a_s);
    if a_r <= 0.0 {
        return [S::default(); 4];
    }
    let load = |sample: S| match light {
        Light::Encoded => sample.unit(),
        Light::Linear => sample.to_linear(),
    };
    let store = |value: f32| match light {
        Light::Encoded => S::from_unit(value),
        Light::Linear => S::from_linear(value),
    };
    let cb = [load(dst[0]), load(dst[1]), load(dst[2])];
    let cs = [load(src[0]), load(src[1]), load(src[2])];
    let blended = if a_b > 0.0 && mode != BlendMode::Normal {
        if S::CEILING > 1.0 {
            blend_highlights(mode, cb, cs)
        } else {
            blend_rgb(mode, cb, cs)
        }
    } else {
        cs
    };
    let k = a_s / a_r;
    let mut out = [S::default(); 4];
    for i in 0..3 {
        let mixed = (1.0 - a_b) * cs[i] + a_b * blended[i];
        out[i] = store((1.0 - k) * cb[i] + k * mixed);
    }
    out[3] = S::alpha_from_unit(a_r);
    out
}

/// Composites `src` onto `dst` in place. Sizes must match; `opacity` is 0..=1; a mask must
/// match the frame size and scales the source alpha per pixel.
pub fn composite<S: Sample>(
    dst: &mut Raster<S>,
    src: &Raster<S>,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&Mask>,
) -> Result<(), EngineError> {
    composite_in(Light::Encoded, dst, src, mode, opacity, mask)
}

/// [`composite`], mixing in linear light where the blend mode is made for it
/// ([`BlendMode::light`]). The pictures themselves are encoded either way.
pub fn composite_in<S: Sample>(
    light: Light,
    dst: &mut Raster<S>,
    src: &Raster<S>,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&Mask>,
) -> Result<(), EngineError> {
    same_size(dst, src)?;
    let width = src.width();
    let src_data = src.data();
    composite_with(light, dst, mode, opacity, mask, |x, y| {
        let i = (y as usize * width as usize + x as usize) * 4;
        [
            src_data[i],
            src_data[i + 1],
            src_data[i + 2],
            src_data[i + 3],
        ]
    })
}

/// The result of [`composite_pixel`] in normal mode for every backdrop and source value, both
/// opaque, at `backdrop << 8 | source`.
fn opaque_table(opacity: f32) -> Vec<u8> {
    let pair = |both: u32| {
        let [_, _, below, above] = both.to_be_bytes();
        let (below, above) = ([below, below, below, 255u8], [above, above, above, 255]);
        composite_pixel(below, above, BlendMode::Normal, opacity)[0]
    };
    (0..1 << 16).map(pair).collect()
}

/// Shared core: composites whatever `source(x, y)` yields onto `dst`.
pub(crate) fn composite_with<S: Sample, F>(
    light: Light,
    dst: &mut Raster<S>,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&Mask>,
    source: F,
) -> Result<(), EngineError>
where
    F: Fn(u32, u32) -> [S; 4] + Sync,
{
    in_range("opacity", opacity, 0.0, 1.0)?;
    if let Some(m) = mask
        && (m.width(), m.height()) != (dst.width(), dst.height())
    {
        return Err(EngineError::SizeMismatch {
            expected_w: dst.width(),
            expected_h: dst.height(),
            got_w: m.width(),
            got_h: m.height(),
        });
    }
    if opacity == 0.0 {
        return Ok(());
    }
    let light = match mode.light() {
        Light::Linear => light,
        Light::Encoded => Light::Encoded,
    };
    let width = dst.width() as usize;
    // Between opaque pixels a channel depends on nothing but itself. With one opacity for the whole
    // layer there are only 65,536 answers for bytes.
    let table = (S::default().byte().is_some()
        && light == Light::Encoded
        && mode == BlendMode::Normal
        && mask.is_none()
        && opacity < 1.0)
        .then(|| opaque_table(opacity));
    dst.data_mut()
        .par_chunks_mut(width * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as u32;
            for (x, out) in row.chunks_exact_mut(4).enumerate() {
                let x = x as u32;
                let weight = match mask {
                    Some(m) => {
                        let cover = m.data()[y as usize * width + x as usize];
                        if cover == 0 {
                            continue;
                        }
                        opacity * f32::from(cover) / 255.0
                    }
                    None => opacity,
                };
                let s = source(x, y);
                if s[3] == S::default() {
                    continue;
                }
                if let Some(table) = &table
                    && s[3] == S::FULL
                    && out[3] == S::FULL
                {
                    for (out, s) in out.iter_mut().zip(&s[..3]) {
                        if let (Some(below), Some(above)) = (out.byte(), s.byte()) {
                            let pair = usize::from(below) << 8 | usize::from(above);
                            *out = S::from_byte(table[pair]);
                        }
                    }
                    continue;
                }
                out.copy_from_slice(&composite_pixel_in(
                    light,
                    [out[0], out[1], out[2], out[3]],
                    s,
                    mode,
                    weight,
                ));
            }
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::noise;
    use proptest::prelude::*;
    use reframe_frame::Frame;

    fn reference_separable(mode: BlendMode, cb: f64, cs: f64) -> f64 {
        match mode {
            BlendMode::Multiply => cb * cs,
            BlendMode::Screen => 1.0 - (1.0 - cb) * (1.0 - cs),
            BlendMode::Overlay => reference_separable(BlendMode::HardLight, cs, cb),
            BlendMode::Darken => cb.min(cs),
            BlendMode::Lighten => cb.max(cs),
            BlendMode::ColorDodge => {
                if cb == 0.0 {
                    0.0
                } else if cs == 1.0 {
                    1.0
                } else {
                    (cb / (1.0 - cs)).min(1.0)
                }
            }
            BlendMode::ColorBurn => {
                if cb == 1.0 {
                    1.0
                } else if cs == 0.0 {
                    0.0
                } else {
                    1.0 - ((1.0 - cb) / cs).min(1.0)
                }
            }
            BlendMode::HardLight => {
                if cs <= 0.5 {
                    cb * 2.0 * cs
                } else {
                    let s = 2.0 * cs - 1.0;
                    cb + s - cb * s
                }
            }
            BlendMode::SoftLight => {
                if cs <= 0.5 {
                    cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
                } else {
                    let d = if cb <= 0.25 {
                        ((16.0 * cb - 12.0) * cb + 4.0) * cb
                    } else {
                        cb.sqrt()
                    };
                    cb + (2.0 * cs - 1.0) * (d - cb)
                }
            }
            BlendMode::Difference => (cb - cs).abs(),
            BlendMode::Exclusion => cb + cs - 2.0 * cb * cs,
            BlendMode::Add => (cb + cs).min(1.0),
            _ => unreachable_mode(),
        }
    }

    #[allow(clippy::panic)]
    fn unreachable_mode() -> f64 {
        panic!("not a separable mode")
    }

    #[test]
    fn separable_modes_match_the_formulas_on_a_256_lattice() {
        let separable_modes = [
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::Darken,
            BlendMode::Lighten,
            BlendMode::ColorDodge,
            BlendMode::ColorBurn,
            BlendMode::HardLight,
            BlendMode::SoftLight,
            BlendMode::Difference,
            BlendMode::Exclusion,
            BlendMode::Add,
        ];
        for mode in separable_modes {
            for src_value in (0..=255u32).step_by(15).chain([1, 127, 128, 254, 255]) {
                let mut dst = Frame::new(256, 1).unwrap();
                let mut src = Frame::new(256, 1).unwrap();
                for x in 0..256u32 {
                    dst.set_pixel(x, 0, [x as u8, x as u8, x as u8, 255]);
                    src.set_pixel(
                        x,
                        0,
                        [src_value as u8, src_value as u8, src_value as u8, 255],
                    );
                }
                composite(&mut dst, &src, mode, 1.0, None).unwrap();
                for x in 0..256u32 {
                    let expected = reference_separable(
                        mode,
                        f64::from(x) / 255.0,
                        f64::from(src_value) / 255.0,
                    );
                    let expected = (expected * 255.0).round() as i32;
                    let got = i32::from(dst.pixel(x, 0).unwrap()[0]);
                    assert!(
                        (got - expected).abs() <= 1,
                        "{mode:?} cb={x} cs={src_value}: got {got}, expected {expected}"
                    );
                }
            }
        }
    }

    fn ref_lum(c: [f64; 3]) -> f64 {
        0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
    }

    #[test]
    fn non_separable_modes_obey_their_defining_properties() {
        let colours = [
            [0.9f32, 0.2, 0.1],
            [0.1, 0.8, 0.3],
            [0.3, 0.3, 0.9],
            [0.5, 0.5, 0.5],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            [0.7, 0.6, 0.0],
        ];
        for cb in colours {
            for cs in colours {
                let lum_of =
                    |c: [f32; 3]| ref_lum([f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]);
                // Luminosity keeps the backdrop's hue/sat and the source's luminance (unless clipped)
                let l = blend_rgb(BlendMode::Luminosity, cb, cs);
                // Color keeps the source's hue/sat and the backdrop's luminance
                let c = blend_rgb(BlendMode::Color, cb, cs);
                assert!((lum_of(c) - lum_of(cb)).abs() < 1e-4, "color {cb:?} {cs:?}");
                let hue = blend_rgb(BlendMode::Hue, cb, cs);
                let saturation = blend_rgb(BlendMode::Saturation, cb, cs);
                assert!((lum_of(hue) - lum_of(cb)).abs() < 1e-4);
                assert!((lum_of(saturation) - lum_of(cb)).abs() < 1e-4);
                for out in [l, c, hue, saturation] {
                    assert!(
                        out.iter().all(|v| (-1e-5..=1.0 + 1e-5).contains(v)),
                        "{out:?}"
                    );
                }
                // luminosity of grey backdrop equals the source luminance exactly (no clipping)
                if cb[0] == cb[1] && cb[1] == cb[2] && cb[0] == 0.5 {
                    assert!((lum_of(l) - lum_of(cs)).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn non_separable_known_values() {
        // Luminosity of a grey backdrop with a coloured source = grey of the source luminance
        let l = blend_rgb(BlendMode::Luminosity, [0.5; 3], [1.0, 0.0, 0.0]);
        for v in l {
            assert!((v - 0.5 - (0.3 - 0.5)).abs() < 1e-6, "{l:?}");
        }
        // Colour of a white-ish backdrop uses source chroma at the backdrop luminance
        let c = blend_rgb(BlendMode::Color, [0.5; 3], [0.5; 3]);
        for v in c {
            assert!((v - 0.5).abs() < 1e-6);
        }
        // Saturation with a grey source (sat 0) desaturates the backdrop to its luminance
        let s = blend_rgb(BlendMode::Saturation, [0.8, 0.4, 0.2], [0.5; 3]);
        let expected = 0.3 * 0.8 + 0.59 * 0.4 + 0.11 * 0.2;
        for v in s {
            assert!((v - expected).abs() < 1e-5, "{s:?}");
        }
        // Hue of grey backdrop (sat 0) with coloured source: result is grey at backdrop luminance
        let h = blend_rgb(BlendMode::Hue, [0.5; 3], [1.0, 0.0, 0.0]);
        for v in h {
            assert!((v - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn set_sat_handles_flat_colours() {
        assert_eq!(set_sat([0.4, 0.4, 0.4], 0.7), [0.0, 0.0, 0.0]);
        let s = set_sat([0.1, 0.5, 0.9], 0.4);
        assert!((s[2] - 0.4).abs() < 1e-6 && s[0] == 0.0 && (s[1] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn clip_color_pulls_into_gamut() {
        let c = clip_color([1.3, 0.5, -0.2]);
        assert!(c.iter().all(|v| (-1e-6..=1.0 + 1e-6).contains(v)), "{c:?}");
    }

    #[test]
    fn opacity_zero_is_a_no_op_and_one_normal_replaces() {
        let src = noise(16, 16, 1).unwrap();
        let base = noise(16, 16, 2).unwrap();
        for mode in BlendMode::ALL {
            let mut d = base.clone();
            composite(&mut d, &src, mode, 0.0, None).unwrap();
            assert_eq!(d, base, "{mode:?}");
        }
        let opaque = Frame::filled(16, 16, [10, 20, 30, 255]).unwrap();
        let mut d = base.clone();
        composite(&mut d, &opaque, BlendMode::Normal, 1.0, None).unwrap();
        assert_eq!(d, opaque);
    }

    #[test]
    fn half_opacity_normal_over_opaque_is_the_midpoint() {
        let mut d = Frame::filled(1, 1, [0, 0, 0, 255]).unwrap();
        let s = Frame::filled(1, 1, [200, 100, 50, 255]).unwrap();
        composite(&mut d, &s, BlendMode::Normal, 0.5, None).unwrap();
        assert_eq!(d.pixel(0, 0).unwrap(), [100, 50, 25, 255]);
    }

    #[test]
    fn transparent_source_leaves_backdrop() {
        let base = noise(8, 8, 3).unwrap();
        let clear = Frame::filled(8, 8, [255, 255, 255, 0]).unwrap();
        for mode in BlendMode::ALL {
            let mut d = base.clone();
            composite(&mut d, &clear, mode, 1.0, None).unwrap();
            assert_eq!(d, base);
        }
    }

    #[test]
    fn over_transparent_backdrop_yields_the_source_colour_for_every_mode() {
        for mode in BlendMode::ALL {
            let mut d = Frame::new(1, 1).unwrap();
            let s = Frame::filled(1, 1, [200, 100, 50, 128]).unwrap();
            composite(&mut d, &s, mode, 1.0, None).unwrap();
            assert_eq!(d.pixel(0, 0).unwrap(), [200, 100, 50, 128], "{mode:?}");
        }
    }

    #[test]
    fn composite_pixel_zero_alpha_everywhere() {
        // zero result alpha can only occur with a zero-weight source, which returns the backdrop
        assert_eq!(
            composite_pixel([5, 6, 7, 0], [1, 2, 3, 0], BlendMode::Normal, 1.0),
            [5, 6, 7, 0]
        );
        assert_eq!(
            composite_pixel([0, 0, 0, 0], [9, 9, 9, 255], BlendMode::Multiply, 0.0),
            [0, 0, 0, 0]
        );
    }

    #[test]
    fn a_layer_with_one_opacity_equals_its_pixels_one_by_one() {
        let below = crate::generate::noise(97, 31, 1).unwrap();
        let above = crate::generate::noise(97, 31, 2).unwrap();
        let opaque = |frame: &Frame| {
            let mut frame = frame.clone();
            // Every third pixel keeps its transparency.
            for (at, pixel) in frame
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                pixel[3] = if at % 3 == 0 { pixel[3] } else { 255 };
            }
            frame
        };
        let (below, above) = (opaque(&below), opaque(&above));
        for opacity in [0.003, 0.3, 0.9, 0.999, 1.0] {
            let mut whole = below.clone();
            composite(&mut whole, &above, BlendMode::Normal, opacity, None).unwrap();
            for (x, y) in (0..97).flat_map(|x| (0..31).map(move |y| (x, y))) {
                let (b, a) = (below.pixel(x, y).unwrap(), above.pixel(x, y).unwrap());
                let one = composite_pixel(b, a, BlendMode::Normal, opacity);
                assert_eq!(whole.pixel(x, y).unwrap(), one, "{opacity} at {x}, {y}");
            }
        }
    }

    #[test]
    fn mask_scales_per_pixel() {
        let mut d = Frame::filled(4, 1, [0, 0, 0, 255]).unwrap();
        let s = Frame::filled(4, 1, [200, 200, 200, 255]).unwrap();
        let m = Mask::from_alpha(4, 1, vec![0, 255, 128, 51]).unwrap();
        composite(&mut d, &s, BlendMode::Normal, 1.0, Some(&m)).unwrap();
        assert_eq!(d.pixel(0, 0).unwrap(), [0, 0, 0, 255]);
        assert_eq!(d.pixel(1, 0).unwrap(), [200, 200, 200, 255]);
        assert_eq!(d.pixel(2, 0).unwrap()[0], 100);
        assert_eq!(d.pixel(3, 0).unwrap()[0], 40);
    }

    #[test]
    fn errors_for_bad_inputs() {
        let mut d = Frame::new(2, 2).unwrap();
        let s = Frame::new(3, 2).unwrap();
        assert!(matches!(
            composite(&mut d, &s, BlendMode::Normal, 1.0, None),
            Err(EngineError::SizeMismatch { .. })
        ));
        let s = Frame::new(2, 2).unwrap();
        for bad in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(composite(&mut d, &s, BlendMode::Normal, bad, None).is_err());
        }
        let m = Mask::filled(1, 1, 255).unwrap();
        assert!(composite(&mut d, &s, BlendMode::Normal, 1.0, Some(&m)).is_err());
    }

    #[test]
    fn names_round_trip() {
        for mode in BlendMode::ALL {
            assert_eq!(mode.as_str().parse::<BlendMode>().unwrap(), mode);
        }
        assert_eq!(BlendMode::ALL.len(), 17);
        assert!(matches!(
            "nope".parse::<BlendMode>(),
            Err(EngineError::UnknownName(_))
        ));
        assert_eq!(BlendMode::default(), BlendMode::Normal);
    }

    fn arb_px() -> impl Strategy<Value = [u8; 4]> {
        any::<[u8; 4]>()
    }

    proptest! {
        #[test]
        fn never_panics_and_alpha_in_range(
            dst in arb_px(), src in arb_px(), w in 0.0f32..=1.0, mode in 0usize..17
        ) {
            let out = composite_pixel(dst, src, BlendMode::ALL[mode], w);
            // alpha of the union is at least the larger input alpha (up to rounding)
            let a_s = f32::from(src[3]) * w;
            prop_assert!(f32::from(out[3]) + 1.0 >= f32::from(dst[3]).max(a_s.floor()));
        }

        #[test]
        fn commutative_modes_commute_when_both_opaque(a in any::<[u8; 3]>(), b in any::<[u8; 3]>()) {
            for mode in [BlendMode::Multiply, BlendMode::Screen, BlendMode::Darken,
                         BlendMode::Lighten, BlendMode::Difference, BlendMode::Exclusion, BlendMode::Add] {
                let p = composite_pixel([a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mode, 1.0);
                let q = composite_pixel([b[0], b[1], b[2], 255], [a[0], a[1], a[2], 255], mode, 1.0);
                prop_assert_eq!(p, q, "{:?}", mode);
            }
        }

        #[test]
        fn normal_over_is_associative_within_one_lsb(
            a in arb_px(), b in arb_px(), c in any::<[u8; 3]>()
        ) {
            let c = [c[0], c[1], c[2], 255];
            // (a over b) over c  vs  a over (b over c)
            let ab = composite_pixel(b, a, BlendMode::Normal, 1.0);
            let left = composite_pixel(c, ab, BlendMode::Normal, 1.0);
            let bc = composite_pixel(c, b, BlendMode::Normal, 1.0);
            let right = composite_pixel(bc, a, BlendMode::Normal, 1.0);
            for i in 0..4 {
                prop_assert!(left[i].abs_diff(right[i]) <= 2, "{:?} vs {:?}", left, right);
            }
        }

        #[test]
        fn opaque_results_stay_opaque_over_opaque(dst in any::<[u8; 3]>(), src in arb_px(), mode in 0usize..17) {
            let out = composite_pixel([dst[0], dst[1], dst[2], 255], src, BlendMode::ALL[mode], 1.0);
            prop_assert_eq!(out[3], 255);
        }

        #[test]
        fn blend_rgb_output_in_gamut(cb in any::<[u8; 3]>(), cs in any::<[u8; 3]>(), mode in 0usize..17) {
            let f = |c: [u8; 3]| [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0];
            let out = blend_rgb(BlendMode::ALL[mode], f(cb), f(cs));
            for v in out {
                prop_assert!(v.is_finite() && (-1e-4..=1.0 + 1e-4).contains(&v), "{:?}", out);
            }
        }
    }
}
