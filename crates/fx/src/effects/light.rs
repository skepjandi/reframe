//! Light effects: bloom, glow, flash, strobe and a procedural light leak.

use reframe_frame::{Light, Raster, Sample};

use super::{
    Category, Context, EffectDef, ParamSpec, Resolved, SEED, map_rgb, screen, screen_float,
};
use crate::color::{hash01, hsl_to_rgb, lerp, luma};
use crate::error::FxError;
use crate::pixels::{FloatImage, build_rows, gaussian_kernel};

pub(super) static DEFS: &[EffectDef] = &[
    EffectDef::new(
        "bloom",
        "Bloom",
        Category::Light,
        Light::Encoded,
        &[
            ParamSpec::float("threshold", 0.0, 1.0, 0.7),
            ParamSpec::float("radius", 0.0, 64.0, 12.0),
            ParamSpec::float("intensity", 0.0, 2.0, 0.8),
        ],
        runs!(bloom),
    ),
    EffectDef::new(
        "glow",
        "Soft glow",
        Category::Light,
        Light::Encoded,
        &[
            ParamSpec::float("radius", 0.0, 64.0, 8.0),
            ParamSpec::float("intensity", 0.0, 2.0, 0.6),
        ],
        runs!(glow),
    ),
    EffectDef::new(
        "flash",
        "Flash",
        Category::Light,
        Light::Encoded,
        &[
            ParamSpec::float("start", 0.0, 3600.0, 0.0),
            ParamSpec::float("duration", 0.01, 60.0, 0.5),
            ParamSpec::float("intensity", 0.0, 1.0, 0.8),
            ParamSpec::int("color_r", 0, 255, 255),
            ParamSpec::int("color_g", 0, 255, 255),
            ParamSpec::int("color_b", 0, 255, 255),
        ],
        runs!(flash),
    ),
    EffectDef::new(
        "strobe",
        "Strobe",
        Category::Light,
        Light::Encoded,
        &[
            ParamSpec::float("rate", 0.1, 30.0, 4.0),
            ParamSpec::float("duty", 0.05, 0.95, 0.5),
            ParamSpec::float("intensity", 0.0, 1.0, 0.6),
        ],
        runs!(strobe),
    ),
    EffectDef::new(
        "light_leak",
        "Light leak",
        Category::Light,
        Light::Encoded,
        &[
            ParamSpec::float("intensity", 0.0, 1.0, 0.6),
            ParamSpec::float("hue", 0.0, 360.0, 25.0),
            ParamSpec::float("speed", 0.0, 2.0, 0.2),
            SEED,
        ],
        runs!(light_leak),
    ),
];

fn blurred(img: &FloatImage, sigma: f32) -> FloatImage {
    match gaussian_kernel(sigma) {
        Some(k) => img.convolve_horizontal(&k).convolve_vertical(&k),
        None => img.clone(),
    }
}

fn bloom<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let thr = r.f("threshold");
    let mut bright = FloatImage::from_frame(f);
    for px in bright.data.as_chunks_mut::<4>().0.iter_mut() {
        let a = px[3].max(f32::EPSILON) / 255.0;
        let l = luma([px[0] / 255.0 / a, px[1] / 255.0 / a, px[2] / 255.0 / a]);
        let k = ((l - thr) / (1.0 - thr).max(1e-3)).clamp(0.0, 1.0);
        px[..3].iter_mut().for_each(|v| *v *= k);
    }
    screen_float(f, &blurred(&bright, r.f("radius")), r.f("intensity"))
}

fn glow<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    screen_float(
        f,
        &blurred(&FloatImage::from_frame(f), r.f("radius")),
        r.f("intensity"),
    )
}

fn mix_toward<S: Sample>(
    f: &Raster<S>,
    colour: [f32; 3],
    amount: f32,
) -> Result<Raster<S>, FxError> {
    map_rgb(f, |_, _, rgb| {
        [
            lerp(rgb[0], colour[0], amount),
            lerp(rgb[1], colour[1], amount),
            lerp(rgb[2], colour[2], amount),
        ]
    })
}

fn flash<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let elapsed = (c.time as f32 - r.f("start")) / r.f("duration");
    let envelope = if (0.0..1.0).contains(&elapsed) {
        (1.0 - elapsed).powi(2)
    } else {
        0.0
    };
    let colour = [r.f("color_r"), r.f("color_g"), r.f("color_b")].map(|v| v / 255.0);
    mix_toward(f, colour, r.f("intensity") * envelope)
}

fn strobe<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let phase = (c.time * f64::from(r.f("rate"))).rem_euclid(1.0);
    let on = phase < f64::from(r.f("duty"));
    mix_toward(f, [1.0; 3], if on { r.f("intensity") } else { 0.0 })
}

fn light_leak<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (intensity, hue, seed) = (r.f("intensity"), r.f("hue"), r.seed("seed"));
    let t = r.f("speed") * c.time as f32;
    let (w, h) = (f.width() as f32, f.height() as f32);
    struct Blob {
        x: f32,
        y: f32,
        sigma: f32,
        colour: [f32; 3],
    }
    let blobs: Vec<Blob> = (0..3u32)
        .map(|i| {
            let phase = hash01(seed, i, 0, 0) * std::f32::consts::TAU;
            let rate = 0.6 + 0.4 * i as f32;
            Blob {
                x: (0.5 + 0.5 * (phase + t * rate * std::f32::consts::TAU).sin()) * w,
                y: (0.5 + 0.5 * (phase * 1.7 + t * rate * 0.8 * std::f32::consts::TAU).cos()) * h,
                sigma: (0.25 + 0.15 * hash01(seed, i, 1, 0)) * w.max(h),
                colour: hsl_to_rgb([hue + 22.0 * i as f32, 1.0, 0.55]),
            }
        })
        .collect();
    let (src, row_bytes) = (f.data(), f.row_len());
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let mut light = [0.0f32; 3];
            for b in &blobs {
                let d2 = (x as f32 - b.x).powi(2) + (y as f32 - b.y).powi(2);
                let k = (-d2 / (2.0 * b.sigma * b.sigma)).exp();
                for (l, c) in light.iter_mut().zip(b.colour) {
                    *l += c * k;
                }
            }
            let i = y as usize * row_bytes + x * 4;
            for ch in 0..3 {
                let s = src[i + ch].unit();
                let l = (light[ch] * intensity).clamp(0.0, 1.0);
                out[ch] = S::from_unit(screen(s, l));
            }
            out[3] = src[i + 3];
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Params, apply, tests::test_frame};
    use super::*;
    use reframe_frame::Frame;

    fn run(id: &str, f: &Frame, p: Params, t: f64) -> Frame {
        apply(id, f, &p, &Context::at(t)).unwrap()
    }

    fn dark_with_dot() -> Frame {
        let mut f = Frame::filled(31, 31, [10, 10, 10, 255]).unwrap();
        f.set_pixel(15, 15, [255, 255, 255, 255]);
        f
    }

    #[test]
    fn bloom_spreads_light_from_bright_pixels_only() {
        let f = dark_with_dot();
        let out = run(
            "bloom",
            &f,
            Params::new().with("radius", 3.0).with("intensity", 2.0),
            0.0,
        );
        assert!(
            out.pixel(16, 15).unwrap()[0] > 14,
            "light spilled onto neighbours"
        );
        assert_eq!(out.pixel(0, 0), f.pixel(0, 0), "far pixels untouched");
        assert_eq!(out.pixel(15, 15).unwrap()[0], 255);
        assert_eq!(
            run("bloom", &f, Params::new().with("intensity", 0.0), 0.0),
            f
        );
        let none = run(
            "bloom",
            &f,
            Params::new().with("threshold", 1.0).with("radius", 3.0),
            0.0,
        );
        assert!(
            none.pixel(17, 15).unwrap()[0] <= 12,
            "nothing above threshold 1 except pure white"
        );
    }

    #[test]
    fn bloom_output_never_darker_and_alpha_kept() {
        let f = test_frame(24, 24);
        let out = run("bloom", &f, Params::new(), 0.0);
        for (a, b) in out
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(f.data().as_chunks::<4>().0.iter())
        {
            assert!(a[0] >= b[0] && a[1] >= b[1] && a[2] >= b[2]);
            assert_eq!(a[3], b[3]);
        }
    }

    #[test]
    fn glow_brightens_and_zero_intensity_is_identity() {
        let f = test_frame(24, 24);
        assert_eq!(
            run("glow", &f, Params::new().with("intensity", 0.0), 0.0),
            f
        );
        let out = run("glow", &f, Params::new(), 0.0);
        let sum = |fr: &Frame| fr.data().iter().map(|&v| u64::from(v)).sum::<u64>();
        assert!(sum(&out) > sum(&f));
        let sharp = run(
            "glow",
            &f,
            Params::new().with("radius", 0.0).with("intensity", 1.0),
            0.0,
        );
        assert!(sharp.pixel(3, 3).unwrap()[0] >= f.pixel(3, 3).unwrap()[0]);
    }

    #[test]
    fn flash_envelope_in_time() {
        let f = Frame::filled(4, 4, [0, 0, 0, 255]).unwrap();
        let p = Params::new()
            .with("start", 1.0)
            .with("duration", 1.0)
            .with("intensity", 1.0);
        assert_eq!(run("flash", &f, p.clone(), 0.5), f, "before the flash");
        assert_eq!(
            run("flash", &f, p.clone(), 1.0).pixel(0, 0),
            Some([255, 255, 255, 255])
        );
        let mid = run("flash", &f, p.clone(), 1.5).pixel(0, 0).unwrap()[0];
        assert!(mid.abs_diff(64) <= 1, "(1-0.5)^2 = 0.25 of white");
        assert_eq!(run("flash", &f, p, 2.0), f, "after the flash");
        let red = Params::new()
            .with("color_g", 0.0)
            .with("color_b", 0.0)
            .with("intensity", 1.0);
        assert_eq!(
            run("flash", &f, red, 0.0).pixel(0, 0),
            Some([255, 0, 0, 255])
        );
    }

    #[test]
    fn strobe_toggles_with_duty_cycle() {
        let f = Frame::filled(2, 2, [0, 0, 0, 255]).unwrap();
        let p = Params::new()
            .with("rate", 2.0)
            .with("duty", 0.5)
            .with("intensity", 1.0);
        assert_eq!(
            run("strobe", &f, p.clone(), 0.1).pixel(0, 0),
            Some([255, 255, 255, 255])
        );
        assert_eq!(run("strobe", &f, p.clone(), 0.3), f);
        assert_eq!(
            run("strobe", &f, p.clone(), 0.6).pixel(0, 0),
            Some([255, 255, 255, 255])
        );
        assert_eq!(run("strobe", &f, p, -0.1), f, "negative time wraps");
    }

    #[test]
    fn light_leak_only_adds_light_and_keeps_alpha() {
        let f = test_frame(32, 32);
        let out = run("light_leak", &f, Params::new(), 0.4);
        for (a, b) in out
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(f.data().as_chunks::<4>().0.iter())
        {
            assert!(a[0] >= b[0] && a[1] >= b[1] && a[2] >= b[2]);
            assert_eq!(a[3], b[3]);
        }
        assert_eq!(
            run("light_leak", &f, Params::new().with("intensity", 0.0), 0.4),
            f
        );
        let warm = run(
            "light_leak",
            &Frame::filled(16, 16, [0, 0, 0, 255]).unwrap(),
            Params::new().with("intensity", 1.0),
            0.0,
        );
        let mean = |c: usize| {
            warm.data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from(p[c]))
                .sum::<u32>()
        };
        assert!(mean(0) > mean(2), "hue 25 is warm");
    }
}
