//! Blur family: gaussian, box, motion, spin, zoom, sharpen, tilt-shift and blur vignette.

use reframe_frame::{Light, Raster, Sample};

use super::{
    CENTER_X, CENTER_Y, Category, Context, EffectDef, ParamSpec, Resolved, center, half_diagonal,
    mix,
};
use crate::adjust::unsharp;
use crate::color::smoothstep;
use crate::error::FxError;
use crate::pixels::{self, gather_average};

pub(super) static DEFS: &[EffectDef] = &[
    EffectDef::new(
        "gaussian_blur",
        "Gaussian blur",
        Category::Blur,
        Light::Linear,
        &[ParamSpec::float("radius", 0.0, 64.0, 4.0)],
        runs!(gaussian),
    ),
    EffectDef::new(
        "box_blur",
        "Box blur",
        Category::Blur,
        Light::Linear,
        &[ParamSpec::int("radius", 0, 64, 3)],
        runs!(boxed),
    ),
    EffectDef::new(
        "motion_blur",
        "Motion blur",
        Category::Blur,
        Light::Linear,
        &[
            ParamSpec::float("length", 0.0, 200.0, 20.0),
            ParamSpec::angle("angle", 0.0),
        ],
        runs!(motion),
    ),
    EffectDef::new(
        "radial_blur",
        "Spin blur",
        Category::Blur,
        Light::Linear,
        &[
            ParamSpec::float("amount", 0.0, 90.0, 10.0),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(spin),
    ),
    EffectDef::new(
        "zoom_blur",
        "Zoom blur",
        Category::Blur,
        Light::Linear,
        &[
            ParamSpec::float("amount", 0.0, 1.0, 0.2),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(zoom),
    ),
    EffectDef::new(
        "sharpen",
        "Sharpen",
        Category::Blur,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 4.0, 1.0),
            ParamSpec::float("radius", 0.5, 10.0, 1.0),
        ],
        runs!(sharpen),
    ),
    EffectDef::new(
        "tilt_shift",
        "Tilt shift",
        Category::Blur,
        Light::Linear,
        &[
            ParamSpec::float("radius", 0.0, 32.0, 6.0),
            ParamSpec::float("focus", 0.0, 1.0, 0.5),
            ParamSpec::float("band", 0.0, 1.0, 0.15),
            ParamSpec::float("softness", 0.01, 1.0, 0.25),
        ],
        runs!(tilt_shift),
    ),
    EffectDef::new(
        "blur_vignette",
        "Blur vignette",
        Category::Blur,
        Light::Linear,
        &[
            ParamSpec::float("radius", 0.0, 32.0, 6.0),
            ParamSpec::float("inner", 0.0, 1.0, 0.4),
            ParamSpec::float("softness", 0.01, 1.0, 0.4),
        ],
        runs!(blur_vignette),
    ),
];

fn gaussian<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    pixels::gaussian_blur(f, r.f("radius"))
}

fn boxed<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    pixels::box_blur(f, r.i("radius") as u32)
}

/// Number of taps for a blur that spans `extent` pixels.
fn taps(extent: f32) -> usize {
    if extent <= 0.0 {
        1
    } else {
        (extent.ceil() as usize + 1).clamp(2, 65)
    }
}

/// Position of tap `i` of `n` in `-0.5..=0.5` (0 when there is a single tap).
fn tap_offset(i: usize, n: usize) -> f32 {
    if n == 1 {
        0.0
    } else {
        i as f32 / (n - 1) as f32 - 0.5
    }
}

fn motion<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let length = r.f("length");
    let (sin, cos) = r.f("angle").to_radians().sin_cos();
    let n = taps(length);
    gather_average(f, n, |x, y, i| {
        let d = tap_offset(i, n) * length;
        (x + cos * d, y + sin * d)
    })
}

fn spin<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let amount = r.f("amount").to_radians();
    let (cx, cy) = center(f, r);
    let n = if amount == 0.0 { 1 } else { 24 };
    gather_average(f, n, |x, y, i| {
        let (s, c) = (tap_offset(i, n) * amount).sin_cos();
        let (dx, dy) = (x - cx, y - cy);
        (cx + dx * c - dy * s, cy + dx * s + dy * c)
    })
}

fn zoom<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let amount = r.f("amount");
    let (cx, cy) = center(f, r);
    let n = if amount == 0.0 { 1 } else { 24 };
    gather_average(f, n, |x, y, i| {
        let scale = 1.0 - amount * (tap_offset(i, n) + 0.5);
        (cx + (x - cx) * scale, cy + (y - cy) * scale)
    })
}

fn sharpen<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    unsharp(f, r.f("amount"), r.f("radius"))
}

fn tilt_shift<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let blurred = pixels::gaussian_blur(f, r.f("radius"))?;
    let (focus, band, soft) = (r.f("focus"), r.f("band"), r.f("softness"));
    let h = f.height() as f32;
    mix(f, &blurred, |_, y| {
        smoothstep(band, band + soft, ((y as f32 + 0.5) / h - focus).abs())
    })
}

fn blur_vignette<S: Sample>(
    f: &Raster<S>,
    r: &Resolved,
    _: &Context,
) -> Result<Raster<S>, FxError> {
    let blurred = pixels::gaussian_blur(f, r.f("radius"))?;
    let (inner, soft) = (r.f("inner"), r.f("softness"));
    let (cx, cy) = (
        (f.width() as f32 - 1.0) * 0.5,
        (f.height() as f32 - 1.0) * 0.5,
    );
    let diag = half_diagonal(f);
    mix(f, &blurred, |x, y| {
        let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / diag;
        smoothstep(inner, inner + soft, d)
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Params, apply, tests::test_frame};
    use super::*;
    use reframe_frame::Frame;

    fn ctx() -> Context {
        Context::at(0.0)
    }

    fn impulse() -> Frame {
        let mut f = Frame::filled(21, 21, [0, 0, 0, 255]).unwrap();
        f.set_pixel(10, 10, [255, 255, 255, 255]);
        f
    }

    #[test]
    fn gaussian_effect_matches_core_blur_and_radius_zero_is_identity() {
        let f = test_frame(20, 20);
        let out = apply(
            "gaussian_blur",
            &f,
            &Params::new().with("radius", 2.0),
            &ctx(),
        )
        .unwrap();
        assert_eq!(out, pixels::gaussian_blur(&f, 2.0).unwrap());
        assert_eq!(
            apply(
                "gaussian_blur",
                &f,
                &Params::new().with("radius", 0.0),
                &ctx()
            )
            .unwrap(),
            f
        );
    }

    #[test]
    fn box_blur_of_impulse_is_a_flat_square() {
        let out = apply(
            "box_blur",
            &impulse(),
            &Params::new().with("radius", 2.0),
            &ctx(),
        )
        .unwrap();
        let expect = (255.0f32 / 25.0).round() as u8;
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                assert_eq!(
                    out.pixel((10 + dx) as u32, (10 + dy) as u32).unwrap()[0],
                    expect
                );
            }
        }
        assert_eq!(out.pixel(13, 10).unwrap()[0], 0);
    }

    #[test]
    fn motion_blur_spreads_along_its_angle_only() {
        let p = Params::new().with("length", 8.0).with("angle", 0.0);
        let out = apply("motion_blur", &impulse(), &p, &ctx()).unwrap();
        assert!(out.pixel(7, 10).unwrap()[0] > 0 && out.pixel(13, 10).unwrap()[0] > 0);
        assert_eq!(out.pixel(10, 7).unwrap()[0], 0);
        let v = apply(
            "motion_blur",
            &impulse(),
            &p.clone().with("angle", 90.0),
            &ctx(),
        )
        .unwrap();
        assert!(v.pixel(10, 7).unwrap()[0] > 0);
        assert_eq!(v.pixel(7, 10).unwrap()[0], 0);
        assert_eq!(
            apply(
                "motion_blur",
                &impulse(),
                &Params::new().with("length", 0.0),
                &ctx()
            )
            .unwrap(),
            impulse()
        );
    }

    #[test]
    fn spin_and_zoom_leave_the_centre_and_zero_amount_is_identity() {
        let f = test_frame(33, 33);
        for id in ["radial_blur", "zoom_blur"] {
            let zero = apply(id, &f, &Params::new().with("amount", 0.0), &ctx()).unwrap();
            assert_eq!(zero, f, "{id}");
            let out = apply(id, &f, &Params::new(), &ctx()).unwrap();
            assert_eq!(out.pixel(16, 16), f.pixel(16, 16), "{id} centre");
            assert_ne!(out.pixel(2, 2), f.pixel(2, 2), "{id} corner");
        }
    }

    #[test]
    fn sharpen_effect_amount_zero_is_identity() {
        let f = test_frame(16, 16);
        assert_eq!(
            apply("sharpen", &f, &Params::new().with("amount", 0.0), &ctx()).unwrap(),
            f
        );
        assert_ne!(apply("sharpen", &f, &Params::new(), &ctx()).unwrap(), f);
    }

    #[test]
    fn tilt_shift_keeps_focus_band_sharp_and_blurs_edges() {
        let f = test_frame(32, 64);
        let out = apply("tilt_shift", &f, &Params::new(), &ctx()).unwrap();
        for x in 0..32 {
            assert_eq!(out.pixel(x, 32), f.pixel(x, 32));
        }
        assert_ne!(out.pixel(5, 0), f.pixel(5, 0));
    }

    #[test]
    fn blur_vignette_keeps_centre_and_blurs_corners() {
        let f = test_frame(48, 48);
        let out = apply("blur_vignette", &f, &Params::new(), &ctx()).unwrap();
        assert_eq!(out.pixel(24, 24), f.pixel(24, 24));
        assert_ne!(out.pixel(0, 1), f.pixel(0, 1));
    }
}
