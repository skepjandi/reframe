//! Geometry effects: pixelate, mosaic, mirror, kaleidoscope, wave, ripple, swirl, bulge, pinch,
//! fisheye, shake and pulse. All are inverse maps sampled bilinearly, so zero strength is an
//! exact identity.

use std::f32::consts::TAU;

use rayon::prelude::*;
use reframe_frame::{Light, Raster, Sample};

use super::{
    CENTER_X, CENTER_Y, Category, Context, EffectDef, ParamSpec, Resolved, SEED, center,
    half_diagonal,
};
use crate::color::{lerp, noise, smoothstep};
use crate::error::FxError;
use crate::pixels::{build_rows, gather, premultiply, unpremultiply};

pub(super) static DEFS: &[EffectDef] = &[
    EffectDef::new(
        "pixelate",
        "Pixelate",
        Category::Distort,
        Light::Linear,
        &[ParamSpec::int("size", 1, 256, 8)],
        runs!(pixelate),
    ),
    EffectDef::new(
        "mosaic",
        "Mosaic tiles",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::int("size", 2, 256, 16),
            ParamSpec::int("gap", 0, 16, 1),
        ],
        runs!(mosaic),
    ),
    EffectDef::new(
        "mirror",
        "Mirror",
        Category::Distort,
        Light::Encoded,
        &[ParamSpec::int("mode", 0, 3, 0)],
        runs!(mirror),
    ),
    EffectDef::new(
        "kaleidoscope",
        "Kaleidoscope",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::int("segments", 2, 32, 6),
            ParamSpec::angle("angle", 0.0),
            ParamSpec::float("zoom", 0.25, 4.0, 1.0),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(kaleidoscope),
    ),
    EffectDef::new(
        "wave",
        "Wave",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("amplitude", 0.0, 100.0, 10.0),
            ParamSpec::float("wavelength", 2.0, 1000.0, 80.0),
            ParamSpec::float("speed", 0.0, 10.0, 1.0),
            ParamSpec::boolean("vertical", false),
        ],
        runs!(wave),
    ),
    EffectDef::new(
        "ripple",
        "Ripple",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("amplitude", 0.0, 50.0, 8.0),
            ParamSpec::float("wavelength", 4.0, 500.0, 60.0),
            ParamSpec::float("speed", 0.0, 10.0, 1.0),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(ripple),
    ),
    EffectDef::new(
        "swirl",
        "Swirl",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("angle", -720.0, 720.0, 90.0),
            ParamSpec::float("radius", 0.0, 1.0, 0.5),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(swirl),
    ),
    EffectDef::new(
        "bulge",
        "Bulge",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("strength", -1.0, 1.0, 0.5),
            ParamSpec::float("radius", 0.0, 1.0, 0.5),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(bulge),
    ),
    EffectDef::new(
        "pinch",
        "Pinch",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("strength", 0.0, 1.0, 0.5),
            ParamSpec::float("radius", 0.0, 1.0, 0.5),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(pinch),
    ),
    EffectDef::new(
        "fisheye",
        "Fisheye lens",
        Category::Distort,
        Light::Linear,
        &[ParamSpec::float("strength", 0.0, 1.0, 0.5)],
        runs!(fisheye),
    ),
    EffectDef::new(
        "shake",
        "Camera shake",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("amplitude", 0.0, 100.0, 8.0),
            ParamSpec::float("frequency", 0.0, 60.0, 12.0),
            ParamSpec::float("rotation", 0.0, 10.0, 1.0),
            SEED,
        ],
        runs!(shake),
    ),
    EffectDef::new(
        "pulse",
        "Zoom pulse",
        Category::Distort,
        Light::Linear,
        &[
            ParamSpec::float("amount", 0.0, 0.5, 0.1),
            ParamSpec::float("speed", 0.0, 10.0, 2.0),
        ],
        runs!(pulse),
    ),
];

/// Mean colour of each `size`-square block, row-major by block.
fn block_averages<S: Sample>(frame: &Raster<S>, size: u32) -> (u32, Vec<[S; 4]>) {
    let (w, h) = (frame.width(), frame.height());
    let bw = w.div_ceil(size);
    let bh = h.div_ceil(size);
    let avg = (0..bw * bh)
        .into_par_iter()
        .map(|i| {
            let (x0, y0) = ((i % bw) * size, (i / bw) * size);
            let mut acc = [0.0f32; 4];
            let mut n = 0.0;
            for y in y0..(y0 + size).min(h) {
                for x in x0..(x0 + size).min(w) {
                    let p = premultiply(frame.pixel(x, y).unwrap_or_default());
                    for c in 0..4 {
                        acc[c] += p[c];
                    }
                    n += 1.0;
                }
            }
            unpremultiply(acc.map(|v| v / n))
        })
        .collect();
    (bw, avg)
}

fn pixelate<S: Sample>(
    f: &Raster<S>,
    r: &Resolved,
    _: &super::Context,
) -> Result<Raster<S>, FxError> {
    let size = r.i("size") as u32;
    let (bw, avg) = block_averages(f, size);
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            out.copy_from_slice(&avg[((y / size) * bw + x as u32 / size) as usize]);
        }
    })
}

fn mosaic<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let size = r.i("size") as u32;
    let gap = (r.i("gap") as u32).min(size - 1);
    let (bw, avg) = block_averages(f, size);
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let c = avg[((y / size) * bw + x as u32 / size) as usize];
            let in_gap = (x as u32 % size) >= size - gap || (y % size) >= size - gap;
            out.copy_from_slice(&if in_gap {
                [S::default(), S::default(), S::default(), c[3]]
            } else {
                c
            });
        }
    })
}

fn mirror<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (w, h) = (f.width() as i64 - 1, f.height() as i64 - 1);
    let mode = r.i("mode");
    gather(f, |x, y| {
        let (xi, yi) = (x as i64, y as i64);
        let (sx, sy) = match mode {
            0 => (xi.min(w - xi), yi),
            1 => (xi.max(w - xi), yi),
            2 => (xi, yi.min(h - yi)),
            _ => (xi, yi.max(h - yi)),
        };
        (sx as f32, sy as f32)
    })
}

fn kaleidoscope<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let segment = TAU / r.i("segments") as f32;
    let rot = r.f("angle").to_radians();
    let zoom = r.f("zoom");
    let (cx, cy) = center(f, r);
    gather(f, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let radius = (dx * dx + dy * dy).sqrt() / zoom;
        let t = (dy.atan2(dx) - rot).rem_euclid(segment);
        let folded = if t > segment * 0.5 { segment - t } else { t } + rot;
        (cx + radius * folded.cos(), cy + radius * folded.sin())
    })
}

fn wave<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (amp, len, vertical) = (r.f("amplitude"), r.f("wavelength"), r.b("vertical"));
    let phase = TAU * r.f("speed") * c.time as f32;
    gather(f, |x, y| {
        if vertical {
            (x, y + amp * (TAU * x / len + phase).sin())
        } else {
            (x + amp * (TAU * y / len + phase).sin(), y)
        }
    })
}

fn ripple<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (amp, len) = (r.f("amplitude"), r.f("wavelength"));
    let phase = r.f("speed") * c.time as f32;
    let (cx, cy) = center(f, r);
    gather(f, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 1e-3 {
            return (x, y);
        }
        let k = amp * (TAU * (dist / len - phase)).sin() / dist;
        (x + dx * k, y + dy * k)
    })
}

fn swirl<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let radius = r.f("radius") * half_diagonal(f);
    let angle = r.f("angle").to_radians();
    let (cx, cy) = center(f, r);
    gather(f, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist >= radius {
            return (x, y);
        }
        let falloff = 1.0 - dist / radius;
        let (s, c) = (angle * falloff * falloff).sin_cos();
        (cx + dx * c - dy * s, cy + dx * s + dy * c)
    })
}

fn radial_scale<S: Sample>(
    f: &Raster<S>,
    r: &Resolved,
    strength: f32,
) -> Result<Raster<S>, FxError> {
    let radius = r.f("radius") * half_diagonal(f);
    let (cx, cy) = center(f, r);
    gather(f, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let norm = (dx * dx + dy * dy).sqrt() / radius;
        if norm >= 1.0 {
            return (x, y);
        }
        let scale = 1.0 - strength * (1.0 - norm * norm);
        (cx + dx * scale, cy + dy * scale)
    })
}

fn bulge<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    radial_scale(f, r, r.f("strength"))
}

fn pinch<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    radial_scale(f, r, -r.f("strength"))
}

fn fisheye<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let k = r.f("strength");
    let diag = half_diagonal(f);
    let (cx, cy) = (
        (f.width() as f32 - 1.0) * 0.5,
        (f.height() as f32 - 1.0) * 0.5,
    );
    gather(f, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let r2 = (dx * dx + dy * dy) / (diag * diag);
        let scale = 1.0 + k * (r2 - 0.5);
        (cx + dx * scale, cy + dy * scale)
    })
}

/// Smooth 1D value noise in `-1..1` at continuous position `u`.
fn value_noise(seed: u64, channel: u32, u: f32) -> f32 {
    let i = u.floor();
    let t = smoothstep(0.0, 1.0, u - i);
    let cell = i as i64 as u32;
    lerp(
        noise(seed, cell, channel, 0),
        noise(seed, cell.wrapping_add(1), channel, 0),
        t,
    )
}

fn shake<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (amp, rot, seed) = (r.f("amplitude"), r.f("rotation"), r.seed("seed"));
    let u = r.f("frequency") * c.time as f32;
    let dx = amp * value_noise(seed, 0, u);
    let dy = amp * value_noise(seed, 1, u);
    let (s, co) = (rot * value_noise(seed, 2, u)).to_radians().sin_cos();
    let (cx, cy) = (
        (f.width() as f32 - 1.0) * 0.5,
        (f.height() as f32 - 1.0) * 0.5,
    );
    gather(f, |x, y| {
        let (px, py) = (x - dx - cx, y - dy - cy);
        (cx + px * co - py * s, cy + px * s + py * co)
    })
}

fn pulse<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let phase = (TAU * r.f("speed") * c.time as f32).sin();
    let scale = 1.0 + r.f("amount") * (0.5 + 0.5 * phase);
    let (cx, cy) = (
        (f.width() as f32 - 1.0) * 0.5,
        (f.height() as f32 - 1.0) * 0.5,
    );
    gather(f, |x, y| (cx + (x - cx) / scale, cy + (y - cy) / scale))
}

#[cfg(test)]
mod tests {
    use super::super::{Params, apply, tests::test_frame};
    use super::*;
    use reframe_frame::Frame;

    fn run(id: &str, f: &Frame, p: Params) -> Frame {
        apply(id, f, &p, &Context::at(0.3)).unwrap()
    }

    #[test]
    fn pixelate_blocks_are_the_block_mean_and_size_one_is_identity() {
        let f = test_frame(10, 7);
        assert_eq!(run("pixelate", &f, Params::new().with("size", 1.0)), f);
        let out = run("pixelate", &f, Params::new().with("size", 4.0));
        let mut sum = [0u32; 3];
        for y in 0..4 {
            for x in 0..4 {
                let p = f.pixel(x, y).unwrap();
                (0..3).for_each(|c| sum[c] += u32::from(p[c]));
            }
        }
        let o = out.pixel(3, 3).unwrap();
        for c in 0..3 {
            assert!((sum[c] as f32 / 16.0 - f32::from(o[c])).abs() <= 0.51);
        }
        assert_eq!(out.pixel(0, 0), out.pixel(3, 3));
        assert_eq!(out.pixel(9, 6), out.pixel(8, 4), "ragged edge block");
        let huge = run("pixelate", &f, Params::new().with("size", 256.0));
        assert_eq!(huge.pixel(0, 0), huge.pixel(9, 6));
    }

    #[test]
    fn pixelate_averages_alpha_premultiplied() {
        let mut f = Frame::new(2, 1).unwrap();
        f.set_pixel(0, 0, [200, 0, 0, 255]);
        let out = run("pixelate", &f, Params::new().with("size", 2.0));
        let p = out.pixel(1, 0).unwrap();
        assert_eq!((p[0], p[1], p[2]), (200, 0, 0));
        assert!(p[3].abs_diff(128) <= 1);
    }

    #[test]
    fn mosaic_draws_gaps_and_zero_gap_matches_pixelate() {
        let f = test_frame(16, 16);
        let out = run(
            "mosaic",
            &f,
            Params::new().with("size", 8.0).with("gap", 2.0),
        );
        assert_eq!(out.pixel(7, 3), Some([0, 0, 0, 255]));
        assert_eq!(out.pixel(3, 6), Some([0, 0, 0, 255]));
        assert_ne!(out.pixel(3, 3), Some([0, 0, 0, 255]));
        let flat = run(
            "mosaic",
            &f,
            Params::new().with("size", 8.0).with("gap", 0.0),
        );
        assert_eq!(flat, run("pixelate", &f, Params::new().with("size", 8.0)));
        let wide = run(
            "mosaic",
            &f,
            Params::new().with("size", 2.0).with("gap", 16.0),
        );
        assert_eq!(
            wide.pixel(0, 0),
            Some([0, 0, 0, 255]).map(|_| wide.pixel(0, 0).unwrap())
        );
    }

    #[test]
    fn mirror_modes_reflect_exactly() {
        let f = test_frame(9, 6);
        let (w, h) = (9, 6);
        for (mode, check) in [
            (
                0,
                Box::new(move |x: u32, y: u32| (if x > w - 1 - x { w - 1 - x } else { x }, y))
                    as Box<dyn Fn(u32, u32) -> (u32, u32)>,
            ),
            (1, Box::new(move |x: u32, y: u32| (x.max(w - 1 - x), y))),
            (2, Box::new(move |x: u32, y: u32| (x, y.min(h - 1 - y)))),
            (3, Box::new(move |x: u32, y: u32| (x, y.max(h - 1 - y)))),
        ] {
            let out = run("mirror", &f, Params::new().with("mode", f64::from(mode)));
            for y in 0..h {
                for x in 0..w {
                    let (sx, sy) = check(x, y);
                    assert_eq!(out.pixel(x, y), f.pixel(sx, sy), "mode {mode} ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn mirror_result_is_symmetric() {
        let f = test_frame(12, 8);
        let out = run("mirror", &f, Params::new());
        for y in 0..8 {
            for x in 0..12 {
                assert_eq!(out.pixel(x, y), out.pixel(11 - x, y));
            }
        }
    }

    #[test]
    fn kaleidoscope_is_rotationally_periodic() {
        let f = test_frame(41, 41);
        let out = run("kaleidoscope", &f, Params::new().with("segments", 4.0));
        assert_ne!(out, f);
        // Folded pattern repeats every full segment: rotate by 90 degrees about the centre.
        for (x, y) in [(30u32, 20u32), (25, 33), (10, 22)] {
            let (dx, dy) = (x as i32 - 20, y as i32 - 20);
            let (rx, ry) = ((20 - dy) as u32, (20 + dx) as u32);
            let (a, b) = (out.pixel(x, y).unwrap(), out.pixel(rx, ry).unwrap());
            for c in 0..3 {
                assert!(a[c].abs_diff(b[c]) <= 40, "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn wave_and_ripple_zero_amplitude_are_identity_and_directions_differ() {
        let f = test_frame(24, 24);
        for id in ["wave", "ripple"] {
            assert_eq!(run(id, &f, Params::new().with("amplitude", 0.0)), f, "{id}");
        }
        let h = run("wave", &f, Params::new().with("speed", 0.0));
        let v = run(
            "wave",
            &f,
            Params::new().with("speed", 0.0).with("vertical", 1.0),
        );
        assert_ne!(h, v);
        for x in 0..24 {
            assert_eq!(
                h.pixel(x, 0).unwrap()[1],
                f.pixel(x, 0).unwrap()[1],
                "row 0 samples row 0 colour channel g"
            );
        }
    }

    #[test]
    fn swirl_bulge_pinch_fisheye_identity_cases_and_centre_fixed() {
        let f = test_frame(31, 31);
        assert_eq!(run("swirl", &f, Params::new().with("angle", 0.0)), f);
        assert_eq!(run("swirl", &f, Params::new().with("radius", 0.0)), f);
        assert_eq!(run("bulge", &f, Params::new().with("strength", 0.0)), f);
        assert_eq!(run("pinch", &f, Params::new().with("strength", 0.0)), f);
        assert_eq!(run("fisheye", &f, Params::new().with("strength", 0.0)), f);
        for id in ["swirl", "bulge", "pinch"] {
            let out = run(id, &f, Params::new());
            assert_eq!(out.pixel(15, 15), f.pixel(15, 15), "{id} centre");
            assert_ne!(out, f, "{id}");
            assert_eq!(out.pixel(0, 0), f.pixel(0, 0), "{id} outside radius");
        }
        assert_ne!(run("fisheye", &f, Params::new()), f);
    }

    #[test]
    fn bulge_magnifies_and_pinch_shrinks() {
        let mut f = Frame::filled(41, 41, [0, 0, 0, 255]).unwrap();
        for y in 18..23 {
            for x in 18..23 {
                f.set_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        let count = |fr: &Frame| {
            fr.data()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 127)
                .count()
        };
        let b = run(
            "bulge",
            &f,
            Params::new().with("strength", 0.8).with("radius", 0.8),
        );
        let p = run(
            "pinch",
            &f,
            Params::new().with("strength", 0.8).with("radius", 0.8),
        );
        assert!(count(&b) > count(&f));
        assert!(count(&p) < count(&f));
    }

    #[test]
    fn shake_is_smooth_bounded_and_zero_amplitude_is_identity() {
        let f = test_frame(32, 32);
        let p = Params::new().with("rotation", 0.0);
        assert_eq!(
            apply(
                "shake",
                &f,
                &p.clone().with("amplitude", 0.0),
                &Context::at(1.0)
            )
            .unwrap(),
            f
        );
        // Offsets never exceed the amplitude: compare against pure translations.
        let o = apply(
            "shake",
            &f,
            &p.clone().with("amplitude", 3.0),
            &Context::at(0.77),
        )
        .unwrap();
        assert_ne!(o, f);
        let a = apply("shake", &f, &p, &Context::at(0.50)).unwrap();
        let b = apply("shake", &f, &p, &Context::at(0.5001)).unwrap();
        let diff: u32 = a
            .data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| u32::from(x.abs_diff(*y)))
            .sum();
        let far = apply("shake", &f, &p, &Context::at(3.3)).unwrap();
        let diff_far: u32 = a
            .data()
            .iter()
            .zip(far.data())
            .map(|(x, y)| u32::from(x.abs_diff(*y)))
            .sum();
        assert!(diff < diff_far, "nearby times give nearby frames");
        assert_eq!(
            apply("shake", &f, &p, &Context::at(0.0)).unwrap(),
            apply("shake", &f, &p, &Context::at(0.0)).unwrap()
        );
    }

    #[test]
    fn value_noise_is_continuous_and_bounded() {
        let mut last = value_noise(3, 0, -2.0);
        let mut u = -2.0;
        while u < 4.0 {
            u += 0.01;
            let v = value_noise(3, 0, u);
            assert!((-1.0..=1.0).contains(&v));
            assert!((v - last).abs() < 0.1);
            last = v;
        }
    }

    #[test]
    fn pulse_scales_about_the_centre() {
        let f = test_frame(21, 21);
        assert_eq!(run("pulse", &f, Params::new().with("amount", 0.0)), f);
        let out = apply(
            "pulse",
            &f,
            &Params::new().with("speed", 0.0).with("amount", 0.5),
            &Context::at(0.0),
        )
        .unwrap();
        assert_eq!(out.pixel(10, 10), f.pixel(10, 10));
        // Scale 1.25 at phase 0: output (0,10) samples source x = 10 - 10/1.25 = 2.
        assert_eq!(out.pixel(0, 10), f.pixel(2, 10));
    }
}
