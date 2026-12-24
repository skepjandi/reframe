//! Stylising and colour effects: vignette, duotone, tritone, posterize, solarize, invert,
//! threshold, colour wash, edge detect, sketch, emboss, halftone, scanlines and film grain.

use reframe_frame::{Light, Raster, Sample};

use super::{Category, Context, EffectDef, ParamSpec, Resolved, SEED, half_diagonal, map_rgb};
use crate::color::{clamp01, lerp, luma, noise, smoothstep};
use crate::error::FxError;
use crate::pixels::{build_rows, fetch, map_pixels, sample, unpremultiply};

pub(super) static DEFS: &[EffectDef] = &[
    EffectDef::new(
        "vignette",
        "Vignette",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 1.0, 0.6),
            ParamSpec::float("radius", 0.0, 1.0, 0.35),
            ParamSpec::float("softness", 0.01, 1.0, 0.65),
        ],
        runs!(vignette),
    ),
    EffectDef::new(
        "duotone",
        "Duotone",
        Category::Colour,
        Light::Encoded,
        &[
            ParamSpec::int("shadow_r", 0, 255, 24),
            ParamSpec::int("shadow_g", 0, 255, 16),
            ParamSpec::int("shadow_b", 0, 255, 72),
            ParamSpec::int("highlight_r", 0, 255, 255),
            ParamSpec::int("highlight_g", 0, 255, 196),
            ParamSpec::int("highlight_b", 0, 255, 140),
            ParamSpec::float("amount", 0.0, 1.0, 1.0),
        ],
        runs!(duotone),
    ),
    EffectDef::new(
        "tritone",
        "Tritone",
        Category::Colour,
        Light::Encoded,
        &[
            ParamSpec::int("shadow_r", 0, 255, 10),
            ParamSpec::int("shadow_g", 0, 255, 20),
            ParamSpec::int("shadow_b", 0, 255, 60),
            ParamSpec::int("mid_r", 0, 255, 200),
            ParamSpec::int("mid_g", 0, 255, 60),
            ParamSpec::int("mid_b", 0, 255, 90),
            ParamSpec::int("highlight_r", 0, 255, 255),
            ParamSpec::int("highlight_g", 0, 255, 240),
            ParamSpec::int("highlight_b", 0, 255, 170),
            ParamSpec::float("amount", 0.0, 1.0, 1.0),
        ],
        runs!(tritone),
    ),
    EffectDef::new(
        "posterize",
        "Posterize",
        Category::Colour,
        Light::Encoded,
        &[ParamSpec::int("levels", 2, 32, 4)],
        runs!(posterize),
    ),
    EffectDef::new(
        "solarize",
        "Solarize",
        Category::Colour,
        Light::Encoded,
        &[ParamSpec::float("threshold", 0.0, 1.0, 0.5)],
        runs!(solarize),
    ),
    EffectDef::new(
        "invert",
        "Invert",
        Category::Colour,
        Light::Encoded,
        &[ParamSpec::float("amount", 0.0, 1.0, 1.0)],
        runs!(invert),
    ),
    EffectDef::new(
        "threshold",
        "Black and white threshold",
        Category::Colour,
        Light::Encoded,
        &[ParamSpec::float("level", 0.0, 1.0, 0.5)],
        runs!(threshold),
    ),
    EffectDef::new(
        "color_wash",
        "Colour wash",
        Category::Colour,
        Light::Encoded,
        &[
            ParamSpec::int("color_r", 0, 255, 255),
            ParamSpec::int("color_g", 0, 255, 140),
            ParamSpec::int("color_b", 0, 255, 60),
            ParamSpec::float("amount", 0.0, 1.0, 0.3),
        ],
        runs!(color_wash),
    ),
    EffectDef::new(
        "edge_detect",
        "Edge detect",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("strength", 0.0, 4.0, 1.0),
            ParamSpec::float("mix", 0.0, 1.0, 1.0),
        ],
        runs!(edge_detect),
    ),
    EffectDef::new(
        "sketch",
        "Pencil sketch",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("strength", 0.0, 4.0, 1.5),
            ParamSpec::float("color", 0.0, 1.0, 0.0),
        ],
        runs!(sketch),
    ),
    EffectDef::new(
        "emboss",
        "Emboss",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("strength", 0.0, 4.0, 1.0),
            ParamSpec::angle("angle", 135.0),
        ],
        runs!(emboss),
    ),
    EffectDef::new(
        "halftone",
        "Halftone",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::int("size", 2, 64, 8),
            ParamSpec::angle("angle", 45.0),
        ],
        runs!(halftone),
    ),
    EffectDef::new(
        "scanlines",
        "Scanlines",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("strength", 0.0, 1.0, 0.4),
            ParamSpec::int("spacing", 2, 16, 3),
        ],
        runs!(scanlines),
    ),
    EffectDef::new(
        "film_grain",
        "Film grain",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 1.0, 0.3),
            ParamSpec::int("size", 1, 8, 1),
            ParamSpec::boolean("animated", true),
            SEED,
        ],
        runs!(film_grain),
    ),
    EffectDef::new(
        "paper",
        "Paper",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 1.0, 0.5),
            ParamSpec::float("size", 0.5, 8.0, 1.0),
            ParamSpec::float("warmth", 0.0, 1.0, 0.4),
            SEED,
        ],
        runs!(paper),
    ),
    EffectDef::new(
        "print",
        "Print",
        Category::Stylize,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 1.0, 0.5),
            ParamSpec::float("shift", 0.0, 16.0, 2.0),
            SEED,
        ],
        runs!(print),
    ),
];

fn vignette<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (amount, radius, soft) = (r.f("amount"), r.f("radius"), r.f("softness"));
    let diag = half_diagonal(f);
    let (cx, cy) = (
        (f.width() as f32 - 1.0) * 0.5,
        (f.height() as f32 - 1.0) * 0.5,
    );
    map_rgb(f, |x, y, rgb| {
        let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / diag;
        let k = 1.0 - amount * smoothstep(radius, radius + soft, d);
        rgb.map(|v| v * k)
    })
}

fn colour(r: &Resolved, prefix: &str) -> [f32; 3] {
    ["r", "g", "b"].map(|c| r.f(&format!("{prefix}_{c}")) / 255.0)
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}

fn duotone<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (dark, light, amount) = (colour(r, "shadow"), colour(r, "highlight"), r.f("amount"));
    map_rgb(f, |_, _, rgb| {
        mix_rgb(rgb, mix_rgb(dark, light, luma(rgb).min(1.0)), amount)
    })
}

fn tritone<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (dark, mid, light, amount) = (
        colour(r, "shadow"),
        colour(r, "mid"),
        colour(r, "highlight"),
        r.f("amount"),
    );
    map_rgb(f, |_, _, rgb| {
        let l = luma(rgb).min(1.0);
        let toned = if l < 0.5 {
            mix_rgb(dark, mid, l * 2.0)
        } else {
            mix_rgb(mid, light, l * 2.0 - 1.0)
        };
        mix_rgb(rgb, toned, amount)
    })
}

fn posterize<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let steps = (r.i("levels") - 1) as f32;
    map_rgb(f, |_, _, rgb| rgb.map(|v| (v * steps).round() / steps))
}

fn solarize<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let t = r.f("threshold");
    map_rgb(f, |_, _, rgb| rgb.map(|v| if v > t { 1.0 - v } else { v }))
}

fn invert<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let amount = r.f("amount");
    map_rgb(f, |_, _, rgb| rgb.map(|v| lerp(v, 1.0 - v, amount)))
}

fn threshold<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let level = r.f("level");
    map_rgb(f, |_, _, rgb| {
        if luma(rgb) > level {
            [1.0; 3]
        } else {
            [0.0; 3]
        }
    })
}

fn color_wash<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (tint, amount) = (colour(r, "color"), r.f("amount"));
    map_rgb(f, |_, _, rgb| mix_rgb(rgb, tint, amount))
}

/// Luma of the pixel at `(x, y)`, clamped to the frame.
fn luma_at<S: Sample>(f: &Raster<S>, x: i64, y: i64) -> f32 {
    let p = fetch(f, x, y);
    let a = (p[3] / 255.0).max(f32::EPSILON);
    luma([p[0] / (255.0 * a), p[1] / (255.0 * a), p[2] / (255.0 * a)])
}

/// Sobel gradient magnitude of luma at `(x, y)`, normalised so a full black/white step is 1.
fn sobel<S: Sample>(f: &Raster<S>, x: i64, y: i64) -> f32 {
    let l = |dx: i64, dy: i64| luma_at(f, x + dx, y + dy);
    let gx = -l(-1, -1) - 2.0 * l(-1, 0) - l(-1, 1) + l(1, -1) + 2.0 * l(1, 0) + l(1, 1);
    let gy = -l(-1, -1) - 2.0 * l(0, -1) - l(1, -1) + l(-1, 1) + 2.0 * l(0, 1) + l(1, 1);
    (gx * gx + gy * gy).sqrt() * 0.25
}

fn edge_detect<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (strength, mix) = (r.f("strength"), r.f("mix"));
    map_rgb(f, |x, y, rgb| {
        let e = clamp01(sobel(f, i64::from(x), i64::from(y)) * strength);
        mix_rgb(rgb, [e; 3], mix)
    })
}

fn sketch<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (strength, colour_amount) = (r.f("strength"), r.f("color"));
    map_rgb(f, |x, y, rgb| {
        let ink = clamp01(1.0 - sobel(f, i64::from(x), i64::from(y)) * strength);
        mix_rgb([ink; 3], rgb.map(|v| v * ink), colour_amount)
    })
}

fn emboss<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let strength = r.f("strength");
    let (s, c) = r.f("angle").to_radians().sin_cos();
    map_rgb(f, |x, y, _| {
        let (px, py) = (x as f32, y as f32);
        let l1 = luma(unit_rgb::<S>(sample(f, px + c, py + s)));
        let l0 = luma(unit_rgb::<S>(sample(f, px - c, py - s)));
        [clamp01(0.5 + (l1 - l0) * strength); 3]
    })
}

fn unit_rgb<S: Sample>(p: [f32; 4]) -> [f32; 3] {
    let a: [S; 4] = unpremultiply(p);
    [a[0].unit(), a[1].unit(), a[2].unit()]
}

fn halftone<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let size = r.i("size") as f32;
    let (s, c) = r.f("angle").to_radians().sin_cos();
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (px, py) = (x as f32, y as f32);
            let (u, v) = (px * c + py * s, -px * s + py * c);
            let (cu, cv) = (
                ((u / size).floor() + 0.5) * size,
                ((v / size).floor() + 0.5) * size,
            );
            let (sx, sy) = (cu * c - cv * s, cu * s + cv * c);
            let cell: [S; 4] = unpremultiply(sample(f, sx, sy));
            let rgb = [cell[0].unit(), cell[1].unit(), cell[2].unit()];
            let radius = size * std::f32::consts::FRAC_1_SQRT_2 * luma(rgb).sqrt();
            let dist = ((u - cu).powi(2) + (v - cv).powi(2)).sqrt();
            let cover = clamp01(radius - dist + 0.5);
            let alpha = unpremultiply::<S>(sample(f, px, py))[3];
            out.copy_from_slice(&[
                S::from_unit(rgb[0] * cover),
                S::from_unit(rgb[1] * cover),
                S::from_unit(rgb[2] * cover),
                alpha,
            ]);
        }
    })
}

fn scanlines<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (strength, spacing) = (r.f("strength"), r.i("spacing") as u32);
    map_rgb(f, |_, y, rgb| {
        if y % spacing == 0 {
            rgb.map(|v| v * (1.0 - strength))
        } else {
            rgb
        }
    })
}

fn film_grain<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (amount, size, seed) = (r.f("amount"), r.i("size") as u32, r.seed("seed"));
    let frame_index = if r.b("animated") {
        (c.time * 24.0).floor() as i64 as u32
    } else {
        0
    };
    map_pixels(f, |x, y, p| {
        let n = noise(seed, x / size, y / size, frame_index) * amount * 0.3;
        let apply = |v: S| S::from_unit(v.unit() + n);
        [apply(p[0]), apply(p[1]), apply(p[2]), p[3]]
    })
}

/// Smooth noise from -1 to 1 with a feature about every `size` pixels.
fn cloth(seed: u64, x: f32, y: f32, size: f32, layer: u32) -> f32 {
    let (x, y) = (x / size, y / size);
    let (left, top) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (ease(x - left), ease(y - top));
    let at = |dx: u32, dy: u32| noise(seed, left as u32 + dx, top as u32 + dy, layer);
    let above = lerp(at(0, 0), at(1, 0), tx);
    let below = lerp(at(0, 1), at(1, 1), tx);
    lerp(above, below, ty)
}

/// A sheet under light from the side: fine tooth, fibres that lie across, and soft unevenness. It
/// stands still, because paper does.
fn paper<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (amount, size, warmth) = (r.f("amount"), r.f("size"), r.f("warmth"));
    let seed = r.seed("seed");
    // Half way to the colour of paper at most.
    let tint = [1.0, 0.965, 0.89].map(|c| lerp(1.0, c, warmth * amount));
    map_rgb(f, |x, y, rgb| {
        let (x, y) = (x as f32, y as f32);
        let height = |x: f32, y: f32| {
            cloth(seed, x, y, 1.6 * size, 1) * 0.5 + cloth(seed, x * 0.22, y, 2.4 * size, 2) * 0.5
        };
        let slope = height(x, y) - height(x + size, y + size);
        let clouds = cloth(seed, x, y, 90.0 * size, 3);
        let light = 1.0 + amount * (slope * 0.13 + clouds * 0.03);
        std::array::from_fn(|i| clamp01(rgb[i] * light * tint[i]))
    })
}

/// Two inks that do not quite meet, and that the paper takes unevenly.
fn print<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (amount, shift, seed) = (r.f("amount"), r.f("shift"), r.seed("seed"));
    map_pixels(f, |x, y, p| {
        if p[3] == S::default() {
            return p;
        }
        let (at_x, at_y) = (x as f32, y as f32);
        let moved = |by: f32| unpremultiply::<S>(sample(f, at_x + by, at_y + by * 0.4));
        let (one, other) = (moved(shift), moved(-shift));
        let speck = cloth(seed, at_x, at_y, 2.0, 1) * 0.6 + cloth(seed, at_x, at_y, 9.0, 2) * 0.4;
        // Where the ink is missing, the paper shows.
        let bare = smoothstep(0.45, 0.8, speck) * amount * 0.55;
        let ink = |v: S| S::from_unit(lerp(v.unit(), 0.96, bare));
        [ink(one[0]), ink(p[1]), ink(other[2]), p[3]]
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Params, apply, tests::test_frame};
    use super::*;
    use reframe_frame::Frame;

    fn run(id: &str, f: &Frame, p: Params) -> Frame {
        apply(id, f, &p, &Context::at(0.0)).unwrap()
    }

    fn solid(rgb: [u8; 3]) -> Frame {
        Frame::filled(9, 9, [rgb[0], rgb[1], rgb[2], 200]).unwrap()
    }

    #[test]
    fn invert_is_exact_and_involutive() {
        let f = test_frame(16, 16);
        let once = run("invert", &f, Params::new());
        for (a, b) in once
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(f.data().as_chunks::<4>().0.iter())
        {
            assert_eq!(
                [a[0], a[1], a[2], a[3]],
                [255 - b[0], 255 - b[1], 255 - b[2], b[3]]
            );
        }
        assert_eq!(run("invert", &once, Params::new()), f);
        assert_eq!(run("invert", &f, Params::new().with("amount", 0.0)), f);
        let half = run(
            "invert",
            &solid([0, 100, 255]),
            Params::new().with("amount", 0.5),
        );
        assert_eq!(half.pixel(0, 0), Some([128, 128, 128, 200]));
    }

    #[test]
    fn posterize_quantises_to_the_requested_levels() {
        let f = test_frame(32, 32);
        for levels in [2u32, 3, 5] {
            let out = run(
                "posterize",
                &f,
                Params::new().with("levels", f64::from(levels)),
            );
            let distinct: std::collections::BTreeSet<u8> = out
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            assert!(distinct.len() <= levels as usize, "{levels}: {distinct:?}");
        }
        let two = run(
            "posterize",
            &solid([100, 200, 130]),
            Params::new().with("levels", 2.0),
        );
        assert_eq!(two.pixel(0, 0), Some([0, 255, 255, 200]));
        let hi = run("posterize", &f, Params::new().with("levels", 32.0));
        assert_ne!(hi, f);
    }

    #[test]
    fn solarize_and_threshold_math() {
        let s = run("solarize", &solid([50, 200, 128]), Params::new());
        assert_eq!(s.pixel(0, 0), Some([50, 55, 127, 200]));
        assert_eq!(
            run(
                "solarize",
                &solid([50, 200, 128]),
                Params::new().with("threshold", 1.0)
            )
            .pixel(0, 0),
            Some([50, 200, 128, 200])
        );
        let t = run("threshold", &solid([200, 200, 200]), Params::new());
        assert_eq!(t.pixel(0, 0), Some([255, 255, 255, 200]));
        let t = run("threshold", &solid([20, 20, 20]), Params::new());
        assert_eq!(t.pixel(0, 0), Some([0, 0, 0, 200]));
        let green = run(
            "threshold",
            &solid([0, 255, 0]),
            Params::new().with("level", 0.7),
        );
        assert_eq!(
            green.pixel(0, 0).unwrap()[0],
            255,
            "green luma 0.7152 > 0.7"
        );
    }

    #[test]
    fn duotone_and_tritone_map_luma_onto_the_ramp() {
        let p = Params::new()
            .with("shadow_r", 0.0)
            .with("shadow_g", 0.0)
            .with("shadow_b", 100.0)
            .with("highlight_r", 255.0)
            .with("highlight_g", 255.0)
            .with("highlight_b", 0.0);
        assert_eq!(
            run("duotone", &solid([0, 0, 0]), p.clone()).pixel(0, 0),
            Some([0, 0, 100, 200])
        );
        assert_eq!(
            run("duotone", &solid([255, 255, 255]), p.clone()).pixel(0, 0),
            Some([255, 255, 0, 200])
        );
        let mid = run("duotone", &solid([128, 128, 128]), p.clone())
            .pixel(0, 0)
            .unwrap();
        assert!(mid[0].abs_diff(128) <= 1 && mid[2].abs_diff(50) <= 1);
        assert_eq!(
            run("duotone", &solid([10, 20, 30]), p.with("amount", 0.0)).pixel(0, 0),
            Some([10, 20, 30, 200])
        );
        let t = Params::new()
            .with("shadow_r", 0.0)
            .with("shadow_g", 0.0)
            .with("shadow_b", 0.0)
            .with("mid_r", 255.0)
            .with("mid_g", 0.0)
            .with("mid_b", 0.0)
            .with("highlight_r", 255.0)
            .with("highlight_g", 255.0)
            .with("highlight_b", 255.0);
        assert_eq!(
            run("tritone", &solid([0, 0, 0]), t.clone()).pixel(0, 0),
            Some([0, 0, 0, 200])
        );
        assert_eq!(
            run("tritone", &solid([255, 255, 255]), t.clone()).pixel(0, 0),
            Some([255, 255, 255, 200])
        );
        let m = run("tritone", &solid([128, 128, 128]), t)
            .pixel(0, 0)
            .unwrap();
        assert!(m[0] > 250 && m[1] < 6, "{m:?}");
    }

    #[test]
    fn color_wash_blends_towards_the_colour() {
        let p = Params::new()
            .with("color_r", 255.0)
            .with("color_g", 0.0)
            .with("color_b", 0.0);
        let out = run(
            "color_wash",
            &solid([0, 0, 0]),
            p.clone().with("amount", 1.0),
        );
        assert_eq!(out.pixel(0, 0), Some([255, 0, 0, 200]));
        assert_eq!(
            run("color_wash", &solid([9, 9, 9]), p.with("amount", 0.0)).pixel(0, 0),
            Some([9, 9, 9, 200])
        );
    }

    #[test]
    fn vignette_darkens_corners_only() {
        let f = Frame::filled(41, 41, [200, 200, 200, 255]).unwrap();
        let out = run("vignette", &f, Params::new());
        assert_eq!(out.pixel(20, 20), f.pixel(20, 20));
        assert!(out.pixel(0, 0).unwrap()[0] < 120);
        assert_eq!(run("vignette", &f, Params::new().with("amount", 0.0)), f);
        assert_eq!(out.pixel(0, 0).unwrap()[3], 255);
    }

    #[test]
    fn edge_detect_finds_a_step_and_ignores_flat_areas() {
        let mut f = Frame::filled(16, 16, [0, 0, 0, 255]).unwrap();
        for y in 0..16 {
            for x in 8..16 {
                f.set_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        let out = run("edge_detect", &f, Params::new());
        assert_eq!(out.pixel(7, 8).unwrap()[0], 255);
        assert_eq!(out.pixel(8, 8).unwrap()[0], 255);
        assert_eq!(out.pixel(2, 8).unwrap()[0], 0);
        assert_eq!(out.pixel(13, 8).unwrap()[0], 0);
        assert_eq!(
            run("edge_detect", &f, Params::new().with("strength", 0.0))
                .pixel(7, 8)
                .unwrap()[0],
            0
        );
        assert_eq!(run("edge_detect", &f, Params::new().with("mix", 0.0)), f);
        let flat = run(
            "edge_detect",
            &Frame::filled(8, 8, [90, 90, 90, 255]).unwrap(),
            Params::new(),
        );
        assert!(flat.data().as_chunks::<4>().0.iter().all(|p| p[0] == 0));
    }

    #[test]
    fn sketch_is_white_paper_with_dark_lines() {
        let mut f = Frame::filled(16, 16, [40, 80, 160, 255]).unwrap();
        for y in 0..16 {
            for x in 8..16 {
                f.set_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        let out = run("sketch", &f, Params::new());
        assert_eq!(out.pixel(2, 8), Some([255, 255, 255, 255]));
        assert!(out.pixel(8, 8).unwrap()[0] < 100);
        let col = run("sketch", &f, Params::new().with("color", 1.0));
        let p = col.pixel(2, 8).unwrap();
        assert!(p[2] > p[0], "coloured sketch keeps the blue: {p:?}");
    }

    #[test]
    fn emboss_is_grey_128_on_flat_and_responds_to_direction() {
        let flat = run("emboss", &solid([90, 10, 200]), Params::new());
        assert_eq!(flat.pixel(4, 4), Some([128, 128, 128, 200]));
        let mut ramp = Frame::new(16, 4).unwrap();
        for y in 0..4 {
            for x in 0..16 {
                ramp.set_pixel(
                    x,
                    y,
                    [(x * 16) as u8; 3]
                        .map(|v| v)
                        .iter()
                        .copied()
                        .chain([255])
                        .collect::<Vec<u8>>()
                        .try_into()
                        .unwrap(),
                );
            }
        }
        let right = run(
            "emboss",
            &ramp,
            Params::new().with("angle", 0.0).with("strength", 2.0),
        );
        let left = run(
            "emboss",
            &ramp,
            Params::new().with("angle", 180.0).with("strength", 2.0),
        );
        assert!(right.pixel(8, 1).unwrap()[0] > 128);
        assert!(left.pixel(8, 1).unwrap()[0] < 128);
    }

    #[test]
    fn halftone_dot_grows_with_brightness() {
        let dark = run(
            "halftone",
            &solid([10, 10, 10]),
            Params::new().with("angle", 0.0),
        );
        let light = run(
            "halftone",
            &solid([240, 240, 240]),
            Params::new().with("angle", 0.0),
        );
        let lit = |f: &Frame| {
            f.data()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 20)
                .count()
        };
        assert!(lit(&light) > lit(&dark) * 3);
        assert!(light.data().as_chunks::<4>().0.iter().all(|p| p[3] == 200));
        // Cell centre is fully covered when bright; the cell corner is black.
        assert!(light.pixel(4, 4).unwrap()[0] > 200);
        assert_eq!(dark.pixel(0, 0).unwrap()[0], 0);
    }

    #[test]
    fn paper_and_print_leave_a_picture_recognisable_and_stand_still() {
        let f = test_frame(64, 48);
        for id in ["paper", "print"] {
            let mut nothing = Params::new().with("amount", 0.0);
            if id == "print" {
                nothing = nothing.with("shift", 0.0);
            }
            let none = run(id, &f, nothing);
            let off = |a: &Frame, b: &Frame| {
                let pairs = a.data().iter().zip(b.data());
                let sum: u32 = pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
                f64::from(sum) / a.data().len() as f64
            };
            assert!(off(&none, &f) < 1.0, "{id} at zero");
            let usual = run(id, &f, Params::new());
            assert!(
                (0.3..25.0).contains(&off(&usual, &f)),
                "{id}: {}",
                off(&usual, &f)
            );
            let later = apply(id, &f, &Params::new(), &Context::at(3.0)).unwrap();
            assert_eq!(usual, later, "{id} does not flicker");
        }
    }

    #[test]
    fn scanlines_darken_every_nth_row() {
        let f = Frame::filled(4, 9, [200, 200, 200, 255]).unwrap();
        let out = run(
            "scanlines",
            &f,
            Params::new().with("strength", 0.5).with("spacing", 3.0),
        );
        for y in 0..9 {
            let expect = if y % 3 == 0 { 100 } else { 200 };
            assert_eq!(out.pixel(1, y).unwrap()[0], expect, "row {y}");
        }
    }

    #[test]
    fn film_grain_is_seeded_animated_and_zero_amount_is_identity() {
        let f = Frame::filled(32, 32, [128, 128, 128, 255]).unwrap();
        assert_eq!(run("film_grain", &f, Params::new().with("amount", 0.0)), f);
        let a = apply("film_grain", &f, &Params::new(), &Context::at(0.0)).unwrap();
        let b = apply("film_grain", &f, &Params::new(), &Context::at(0.5)).unwrap();
        assert_ne!(a, b);
        let still = Params::new().with("animated", 0.0);
        assert_eq!(
            apply("film_grain", &f, &still, &Context::at(0.0)).unwrap(),
            apply("film_grain", &f, &still, &Context::at(9.0)).unwrap()
        );
        let big = apply(
            "film_grain",
            &f,
            &Params::new().with("size", 4.0),
            &Context::at(0.0),
        )
        .unwrap();
        assert_eq!(big.pixel(0, 0), big.pixel(3, 3));
        let mean: f32 = a
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f32::from(p[0]))
            .sum::<f32>()
            / 1024.0;
        assert!((mean - 128.0).abs() < 3.0);
        assert!(
            a.data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255 && p[0] == p[1])
        );
    }
}
