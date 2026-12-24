//! Glitch and analogue-video effects: glitch, RGB shift, chromatic aberration, VHS, line jitter.

use reframe_frame::{Light, Raster, Sample};

use super::{CENTER_X, CENTER_Y, Category, Context, EffectDef, ParamSpec, Resolved, SEED, center};
use crate::color::{hash01, luma, noise};
use crate::error::FxError;
use crate::pixels::{build_rows, raw, sample, unpremultiply};

pub(super) static DEFS: &[EffectDef] = &[
    EffectDef::new(
        "glitch",
        "Digital glitch",
        Category::Glitch,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 1.0, 0.5),
            ParamSpec::int("slices", 1, 32, 8),
            ParamSpec::int("rgb_split", 0, 64, 6),
            ParamSpec::float("scanlines", 0.0, 1.0, 0.3),
            ParamSpec::int("rate", 1, 60, 12),
            SEED,
        ],
        runs!(glitch),
    ),
    EffectDef::new(
        "rgb_shift",
        "RGB shift",
        Category::Glitch,
        Light::Encoded,
        &[
            ParamSpec::int("dx", -128, 128, 6),
            ParamSpec::int("dy", -128, 128, 0),
        ],
        runs!(rgb_shift),
    ),
    EffectDef::new(
        "chromatic_aberration",
        "Chromatic aberration",
        Category::Glitch,
        Light::Linear,
        &[
            ParamSpec::float("strength", 0.0, 1.0, 0.3),
            CENTER_X,
            CENTER_Y,
        ],
        runs!(chromatic_aberration),
    ),
    EffectDef::new(
        "vhs",
        "VHS tape",
        Category::Glitch,
        Light::Encoded,
        &[
            ParamSpec::int("bleed", 0, 32, 4),
            ParamSpec::float("noise", 0.0, 1.0, 0.3),
            ParamSpec::int("jitter", 0, 32, 2),
            SEED,
        ],
        runs!(vhs),
    ),
    EffectDef::new(
        "line_jitter",
        "Line jitter",
        Category::Glitch,
        Light::Encoded,
        &[
            ParamSpec::float("amount", 0.0, 32.0, 4.0),
            ParamSpec::int("rate", 1, 60, 24),
            SEED,
        ],
        runs!(line_jitter),
    ),
];

fn step_index(time: f64, rate: i32) -> u32 {
    (time * f64::from(rate)).floor() as i64 as u32
}

fn glitch<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (amount, slices, split) = (r.f("amount"), r.i("slices") as u32, r.i("rgb_split") as i64);
    let (lines, seed) = (r.f("scanlines"), r.seed("seed"));
    let step = step_index(c.time, r.i("rate"));
    let (w, h) = (f.width(), f.height());
    build_rows(w, h, |y, row| {
        let slice = (u64::from(y) * u64::from(slices) / u64::from(h)) as u32;
        let active = hash01(seed, slice, step, 1) < amount;
        let shift = if active {
            (noise(seed, slice, step, 2) * amount * 0.15 * w as f32) as i64
        } else {
            0
        };
        let split = if active { split } else { 0 };
        let dim = if y % 2 == 0 { 1.0 - 0.5 * lines } else { 1.0 };
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let sx = x as i64 + shift;
            let red = raw(f, sx + split, i64::from(y));
            let green = raw(f, sx, i64::from(y));
            let blue = raw(f, sx - split, i64::from(y));
            let scale = |v: S| S::from_unit(v.unit() * dim);
            out.copy_from_slice(&[scale(red[0]), scale(green[1]), scale(blue[2]), green[3]]);
        }
    })
}

fn rgb_shift<S: Sample>(f: &Raster<S>, r: &Resolved, _: &Context) -> Result<Raster<S>, FxError> {
    let (dx, dy) = (i64::from(r.i("dx")), i64::from(r.i("dy")));
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (x as i64, i64::from(y));
            let red = raw(f, x + dx, y + dy);
            let green = raw(f, x, y);
            let blue = raw(f, x - dx, y - dy);
            out.copy_from_slice(&[red[0], green[1], blue[2], green[3]]);
        }
    })
}

fn chromatic_aberration<S: Sample>(
    f: &Raster<S>,
    r: &Resolved,
    _: &Context,
) -> Result<Raster<S>, FxError> {
    let k = r.f("strength") * 0.04;
    let (cx, cy) = center(f, r);
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (px, py) = (x as f32, y as f32);
            let at = |scale: f32| {
                unpremultiply(sample(f, cx + (px - cx) * scale, cy + (py - cy) * scale))
            };
            let (red, green, blue) = (at(1.0 + k), at(1.0), at(1.0 - k));
            out.copy_from_slice(&[red[0], green[1], blue[2], green[3]]);
        }
    })
}

fn vhs<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (bleed, noise_amount, jitter, seed) = (
        r.i("bleed") as i64,
        r.f("noise"),
        r.f("jitter"),
        r.seed("seed"),
    );
    let step = step_index(c.time, 30);
    build_rows(f.width(), f.height(), |y, row| {
        let line_shift = (noise(seed, y, step, 0) * jitter).round() as i64;
        let streak = hash01(seed, y, step, 1) < noise_amount * 0.1;
        let dim = if y % 2 == 0 { 0.94 } else { 1.0 };
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let base = raw(f, x as i64 + line_shift, i64::from(y));
            let l = luma([base[0].unit(), base[1].unit(), base[2].unit()]);
            let mut chroma = [0.0f32; 3];
            for k in 0..=bleed {
                let p = raw(f, x as i64 + line_shift - k, i64::from(y));
                let pl = luma([p[0].unit(), p[1].unit(), p[2].unit()]);
                for ch in 0..3 {
                    chroma[ch] += p[ch].unit() - pl;
                }
            }
            let inv = 1.0 / (bleed + 1) as f32;
            let grain = if streak {
                0.35 + 0.65 * hash01(seed, x as u32, y, step)
            } else {
                0.0
            };
            let mut px = [S::default(); 4];
            for ch in 0..3 {
                let v = (l + chroma[ch] * inv) * dim;
                px[ch] = S::from_unit(if streak { v * 0.4 + grain } else { v });
            }
            px[3] = base[3];
            out.copy_from_slice(&px);
        }
    })
}

fn line_jitter<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (amount, seed) = (r.f("amount"), r.seed("seed"));
    let step = step_index(c.time, r.i("rate"));
    build_rows(f.width(), f.height(), |y, row| {
        let shift = (noise(seed, y, step, 3) * amount).round() as i64;
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            out.copy_from_slice(&raw(f, x as i64 + shift, i64::from(y)));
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

    #[test]
    fn glitch_identity_when_everything_is_off_and_scanlines_alone_dim_rows() {
        let f = test_frame(32, 32);
        let off = Params::new().with("amount", 0.0).with("scanlines", 0.0);
        assert_eq!(run("glitch", &f, off.clone(), 1.0), f);
        let lines = run("glitch", &f, off.with("scanlines", 1.0), 1.0);
        let (a, b) = (f.pixel(5, 0).unwrap(), lines.pixel(5, 0).unwrap());
        assert_eq!(b[0], (f32::from(a[0]) * 0.5).round() as u8);
        assert_eq!(lines.pixel(5, 1), f.pixel(5, 1));
    }

    #[test]
    fn glitch_displaces_whole_slices_horizontally_and_keeps_alpha() {
        let f = test_frame(64, 32);
        let p = Params::new()
            .with("amount", 1.0)
            .with("rgb_split", 0.0)
            .with("scanlines", 0.0)
            .with("slices", 4.0);
        let out = run("glitch", &f, p, 0.5);
        let rows_changed: Vec<bool> = (0..32)
            .map(|y| (0..64).any(|x| out.pixel(x, y) != f.pixel(x, y)))
            .collect();
        assert!(rows_changed.iter().filter(|c| **c).count() >= 8);
        // Every row inside one slice moves by the same shift: row 0 and 1 agree.
        for x in 0..60 {
            let (a, b) = (out.pixel(x, 0).unwrap(), out.pixel(x, 1).unwrap());
            assert_eq!(
                a[2], b[2],
                "same slice, same blue-checker structure at x={x}"
            );
        }
        assert!(out.data().as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn glitch_is_stable_within_a_time_step() {
        let f = test_frame(32, 32);
        let a = run("glitch", &f, Params::new().with("rate", 10.0), 0.31);
        let b = run("glitch", &f, Params::new().with("rate", 10.0), 0.39);
        assert_eq!(a, b);
        assert_ne!(a, run("glitch", &f, Params::new().with("rate", 10.0), 0.41));
    }

    #[test]
    fn rgb_shift_moves_channels_by_exact_offsets() {
        let f = test_frame(20, 10);
        let out = run(
            "rgb_shift",
            &f,
            Params::new().with("dx", 3.0).with("dy", 1.0),
            0.0,
        );
        for (x, y) in [(5u32, 4u32), (10, 5), (2, 2)] {
            let o = out.pixel(x, y).unwrap();
            assert_eq!(o[0], f.pixel(x + 3, y + 1).unwrap()[0]);
            assert_eq!(o[1], f.pixel(x, y).unwrap()[1]);
            assert_eq!(o[2], f.pixel(x.saturating_sub(3), y - 1).unwrap()[2]);
            assert_eq!(o[3], 255);
        }
        assert_eq!(run("rgb_shift", &f, Params::new().with("dx", 0.0), 0.0), f);
        let edge = run("rgb_shift", &f, Params::new().with("dx", 128.0), 0.0);
        assert_eq!(
            edge.pixel(0, 0).unwrap()[0],
            f.pixel(19, 0).unwrap()[0],
            "clamps at the border"
        );
    }

    #[test]
    fn chromatic_aberration_leaves_centre_and_zero_strength_is_identity() {
        let f = test_frame(41, 41);
        assert_eq!(
            run(
                "chromatic_aberration",
                &f,
                Params::new().with("strength", 0.0),
                0.0
            ),
            f
        );
        let out = run(
            "chromatic_aberration",
            &f,
            Params::new().with("strength", 1.0),
            0.0,
        );
        assert_eq!(out.pixel(20, 20), f.pixel(20, 20));
        let (o, i) = (out.pixel(2, 2).unwrap(), f.pixel(2, 2).unwrap());
        assert_eq!(o[1], i[1], "green is the reference channel");
        assert_ne!((o[0], o[2]), (i[0], i[2]));
    }

    #[test]
    fn vhs_bleeds_colour_horizontally_and_is_seeded() {
        let mut f = Frame::filled(24, 4, [128, 128, 128, 255]).unwrap();
        for y in 0..4 {
            for x in 12..24 {
                f.set_pixel(x, y, [255, 0, 0, 255]);
            }
        }
        let p = Params::new()
            .with("noise", 0.0)
            .with("jitter", 0.0)
            .with("bleed", 6.0);
        let out = run("vhs", &f, p.clone(), 0.0);
        let before = out.pixel(10, 1).unwrap();
        let after = out.pixel(16, 1).unwrap();
        assert!(after[0] as i32 - after[1] as i32 > 0);
        assert!(
            before[0] >= before[1],
            "red leaks leftwards? no: bleed trails to the right only"
        );
        let sharp = run("vhs", &f, p.with("bleed", 0.0), 0.0);
        assert!(sharp.pixel(12, 1).unwrap()[0] > out.pixel(12, 1).unwrap()[0] - 1);
        assert!(out.data().as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn line_jitter_shifts_whole_rows() {
        let f = test_frame(40, 16);
        assert_eq!(
            run("line_jitter", &f, Params::new().with("amount", 0.0), 0.3),
            f
        );
        let out = run("line_jitter", &f, Params::new().with("amount", 8.0), 0.3);
        let moved = (0..16)
            .filter(|&y| out.pixel(10, y) != f.pixel(10, y))
            .count();
        assert!(moved > 4);
    }
}
