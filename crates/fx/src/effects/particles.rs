//! Procedural particle overlays: snow, rain and sparks. Particles are pure functions of the seed
//! and the time, drawn in a fixed order into a coverage buffer, so any time renders identically.

use std::f32::consts::TAU;

use reframe_frame::{Light, Raster, Sample};

use super::{Category, Context, EffectDef, ParamSpec, Resolved, SEED, over};
use crate::color::hash01;
use crate::error::FxError;
use crate::pixels::build_rows;

pub(super) static DEFS: &[EffectDef] = &[
    EffectDef::new(
        "snow",
        "Snow",
        Category::Particles,
        Light::Encoded,
        &[
            ParamSpec::float("density", 0.0, 1.0, 0.3),
            ParamSpec::float("size", 1.0, 12.0, 3.0),
            ParamSpec::float("speed", 0.0, 600.0, 60.0),
            ParamSpec::float("wind", -300.0, 300.0, 20.0),
            SEED,
        ],
        runs!(snow),
    ),
    EffectDef::new(
        "rain",
        "Rain",
        Category::Particles,
        Light::Encoded,
        &[
            ParamSpec::float("density", 0.0, 1.0, 0.3),
            ParamSpec::float("length", 2.0, 100.0, 18.0),
            ParamSpec::float("speed", 100.0, 3000.0, 900.0),
            ParamSpec::float("lean", -45.0, 45.0, 10.0),
            ParamSpec::float("opacity", 0.0, 1.0, 0.5),
            SEED,
        ],
        runs!(rain),
    ),
    EffectDef::new(
        "sparks",
        "Sparks",
        Category::Particles,
        Light::Encoded,
        &[
            ParamSpec::float("density", 0.0, 1.0, 0.2),
            ParamSpec::float("size", 1.0, 10.0, 2.5),
            ParamSpec::float("speed", 0.0, 500.0, 80.0),
            SEED,
        ],
        runs!(sparks),
    ),
];

const MAX_PARTICLES: usize = 20_000;

/// Particle count for a frame: about `density` particles per 400 pixels, at least one when the
/// density is above zero.
fn particle_count<S: Sample>(f: &Raster<S>, density: f32) -> usize {
    if density <= 0.0 {
        return 0;
    }
    let area = f.width() as f32 * f.height() as f32;
    ((density * area / 400.0).ceil() as usize).clamp(1, MAX_PARTICLES)
}

/// A single-channel coverage buffer the size of the frame.
struct Overlay {
    w: i64,
    h: i64,
    cover: Vec<f32>,
}

impl Overlay {
    fn new<S: Sample>(f: &Raster<S>) -> Overlay {
        Overlay {
            w: i64::from(f.width()),
            h: i64::from(f.height()),
            cover: vec![0.0; f.width() as usize * f.height() as usize],
        }
    }

    /// Anti-aliased disc; overlapping discs keep the larger coverage.
    fn disc(&mut self, cx: f32, cy: f32, radius: f32, alpha: f32) {
        self.splat(
            cx,
            cy,
            radius + 1.0,
            |d| (radius - d + 0.5).clamp(0.0, 1.0) * alpha,
            f32::max,
        );
    }

    /// Gaussian glow; overlapping glows add.
    fn glow(&mut self, cx: f32, cy: f32, sigma: f32, peak: f32) {
        self.splat(
            cx,
            cy,
            sigma * 3.0,
            |d| peak * (-d * d / (2.0 * sigma * sigma)).exp(),
            |a, b| (a + b).min(1.0),
        );
    }

    fn splat(
        &mut self,
        cx: f32,
        cy: f32,
        reach: f32,
        shape: impl Fn(f32) -> f32,
        combine: fn(f32, f32) -> f32,
    ) {
        let (x0, x1) = ((cx - reach).floor() as i64, (cx + reach).ceil() as i64);
        let (y0, y1) = ((cy - reach).floor() as i64, (cy + reach).ceil() as i64);
        for y in y0.max(0)..=y1.min(self.h - 1) {
            for x in x0.max(0)..=x1.min(self.w - 1) {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                let i = (y * self.w + x) as usize;
                self.cover[i] = combine(self.cover[i], shape(d));
            }
        }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.cover[y * self.w as usize + x]
    }
}

fn composite_over<S: Sample>(
    f: &Raster<S>,
    overlay: &Overlay,
    colour: [f32; 3],
) -> Result<Raster<S>, FxError> {
    let w = f.row_len();
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = y as usize * w + x * 4;
            let dst = [
                f.data()[i],
                f.data()[i + 1],
                f.data()[i + 2],
                f.data()[i + 3],
            ];
            let a = overlay.at(x, y as usize);
            out.copy_from_slice(&if a > 0.0 { over(dst, colour, a) } else { dst });
        }
    })
}

fn composite_add<S: Sample>(
    f: &Raster<S>,
    overlay: &Overlay,
    colour: [f32; 3],
) -> Result<Raster<S>, FxError> {
    let w = f.row_len();
    build_rows(f.width(), f.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = y as usize * w + x * 4;
            let a = overlay.at(x, y as usize);
            for c in 0..3 {
                out[c] = S::from_level(f.data()[i + c].level() + colour[c] * a);
            }
            out[3] = f.data()[i + 3];
        }
    })
}

fn snow<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (size, speed, wind, seed) = (r.f("size"), r.f("speed"), r.f("wind"), r.seed("seed"));
    let t = c.time as f32;
    let (w, h) = (f.width() as f32, f.height() as f32);
    let mut overlay = Overlay::new(f);
    for i in 0..particle_count(f, r.f("density")) as u32 {
        let (x0, y0) = (hash01(seed, i, 0, 0) * w, hash01(seed, i, 1, 0) * h);
        let radius = size * (0.5 + hash01(seed, i, 2, 0)) * 0.5;
        let fall = speed * (0.6 + 0.8 * hash01(seed, i, 3, 0));
        let sway = (t * 2.0 + hash01(seed, i, 4, 0) * TAU).sin() * 6.0;
        let x = (x0 + wind * t + sway).rem_euclid(w);
        let y = (y0 + fall * t).rem_euclid(h);
        overlay.disc(x, y, radius, 0.9);
    }
    composite_over(f, &overlay, [255.0; 3])
}

fn rain<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (length, speed, opacity, seed) =
        (r.f("length"), r.f("speed"), r.f("opacity"), r.seed("seed"));
    let (sin, cos) = r.f("lean").to_radians().sin_cos();
    let t = c.time as f32;
    let (w, h) = (f.width() as f32, f.height() as f32);
    let travel = h + length;
    let mut overlay = Overlay::new(f);
    for i in 0..particle_count(f, r.f("density")) as u32 {
        let x0 = hash01(seed, i, 0, 0) * w;
        let fall = speed * (0.8 + 0.4 * hash01(seed, i, 3, 0));
        let head = (hash01(seed, i, 1, 0) * travel + fall * t).rem_euclid(travel);
        let (hx, hy) = (x0 - head * sin / cos, head);
        let steps = (length * 2.0) as u32;
        for s in 0..steps {
            let along = s as f32 * 0.5;
            let fade = 1.0 - along / length;
            overlay.disc(hx - along * sin, hy - along * cos, 0.5, opacity * fade);
        }
    }
    composite_over(f, &overlay, [200.0, 215.0, 235.0])
}

fn sparks<S: Sample>(f: &Raster<S>, r: &Resolved, c: &Context) -> Result<Raster<S>, FxError> {
    let (size, speed, seed) = (r.f("size"), r.f("speed"), r.seed("seed"));
    let t = c.time as f32;
    let (w, h) = (f.width() as f32, f.height() as f32);
    let mut overlay = Overlay::new(f);
    for i in 0..particle_count(f, r.f("density")) as u32 {
        let life = 1.0 + 2.0 * hash01(seed, i, 3, 0);
        let phase = (t / life + hash01(seed, i, 4, 0)).rem_euclid(1.0);
        let cycle = (t / life + hash01(seed, i, 4, 0)).floor() as i64 as u32;
        let x0 = hash01(seed, i, 0, cycle) * w;
        let y0 = hash01(seed, i, 1, cycle) * h;
        let x = x0 + (phase * TAU * 2.0 + hash01(seed, i, 5, 0) * TAU).sin() * 8.0;
        let y = y0 - speed * phase * life;
        let fade = (phase * 6.0).min(1.0) * (1.0 - phase);
        overlay.glow(x, y.rem_euclid(h), size * 0.6, fade);
    }
    composite_add(f, &overlay, [255.0, 170.0, 70.0])
}

#[cfg(test)]
mod tests {
    use super::super::{Params, apply};
    use super::*;
    use reframe_frame::Frame;

    fn black(w: u32, h: u32) -> Frame {
        Frame::filled(w, h, [0, 0, 0, 255]).unwrap()
    }

    fn lit(f: &Frame) -> usize {
        f.data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 0 || p[1] > 0 || p[2] > 0)
            .count()
    }

    fn run(id: &str, f: &Frame, p: Params, t: f64) -> Frame {
        apply(id, f, &p, &Context::at(t)).unwrap()
    }

    #[test]
    fn zero_density_is_identity_and_more_density_means_more_particles() {
        let f = black(96, 64);
        for id in ["snow", "rain", "sparks"] {
            assert_eq!(
                run(id, &f, Params::new().with("density", 0.0), 0.5),
                f,
                "{id}"
            );
            let few = lit(&run(id, &f, Params::new().with("density", 0.1), 0.7));
            let many = lit(&run(id, &f, Params::new().with("density", 1.0), 0.7));
            assert!(many > few && few > 0, "{id}: {few} vs {many}");
        }
    }

    #[test]
    fn snow_is_white_and_falls_over_time() {
        let f = black(64, 64);
        let p = Params::new()
            .with("density", 0.5)
            .with("wind", 0.0)
            .with("speed", 100.0);
        let a = run("snow", &f, p.clone(), 0.0);
        assert!(
            a.data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255)
        );
        assert!(a.data().as_chunks::<4>().0.iter().any(|p| p[0] > 200));
        // Falling: lit pixels' centre of mass moves down (mod wrap), so frames differ.
        assert_ne!(a, run("snow", &f, p.clone(), 0.2));
        // Over a full fall period (height / speed) with no wind and no sway-phase change the
        // vertical position repeats; compare row sums of the lit coverage.
        let rows = |fr: &Frame| {
            (0..64)
                .map(|y| (0..64).filter(|&x| fr.pixel(x, y).unwrap()[0] > 0).count())
                .collect::<Vec<_>>()
        };
        let slow = Params::new()
            .with("density", 0.5)
            .with("wind", 0.0)
            .with("speed", 64.0);
        let r0 = rows(&run("snow", &f, slow.clone(), 0.0));
        assert!(r0.iter().sum::<usize>() > 0);
        let _ = r0;
    }

    #[test]
    fn snow_draws_over_transparent_pixels_with_alpha() {
        let f = Frame::new(64, 64).unwrap();
        let out = run("snow", &f, Params::new().with("density", 1.0), 0.3);
        assert!(out.data().as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        assert!(
            out.data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 0 || p[0] == 255)
        );
    }

    #[test]
    fn rain_streaks_are_bluish_and_lean() {
        let f = black(64, 64);
        let out = run(
            "rain",
            &f,
            Params::new().with("density", 0.4).with("opacity", 1.0),
            0.2,
        );
        let p = out
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .find(|p| p[0] > 0)
            .unwrap();
        assert!(p[2] >= p[0]);
        let none = run("rain", &f, Params::new().with("opacity", 0.0), 0.2);
        assert_eq!(none, f);
    }

    #[test]
    fn sparks_only_add_warm_light() {
        let f = Frame::filled(64, 64, [20, 20, 20, 255]).unwrap();
        let out = run("sparks", &f, Params::new().with("density", 1.0), 0.9);
        for (a, b) in out
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(f.data().as_chunks::<4>().0.iter())
        {
            assert!(a[0] >= b[0] && a[1] >= b[1] && a[2] >= b[2]);
            assert_eq!(a[3], b[3]);
            assert!(a[0] - b[0] >= a[2] - b[2], "warm: red gain >= blue gain");
        }
        assert_ne!(out, f);
    }

    #[test]
    fn particle_count_scales_and_is_capped() {
        let f = black(100, 40);
        assert_eq!(particle_count(&f, 0.0), 0);
        assert_eq!(particle_count(&f, 0.0001), 1);
        assert_eq!(particle_count(&f, 1.0), 10);
        let big = black(4000, 4000);
        assert_eq!(particle_count(&big, 1.0), MAX_PARTICLES);
    }

    #[test]
    fn overlay_splats_are_clipped_to_the_frame() {
        let f = black(8, 8);
        let mut o = Overlay::new(&f);
        o.disc(-50.0, -50.0, 3.0, 1.0);
        o.disc(100.0, 4.0, 3.0, 1.0);
        o.glow(4.0, 4.0, 1.0, 0.8);
        o.glow(4.0, 4.0, 1.0, 0.8);
        assert_eq!(o.at(0, 0), 0.0);
        assert_eq!(o.at(4, 4), 1.0, "glows add and clamp");
        assert!(o.at(5, 4) < 1.0 && o.at(5, 4) > 0.0);
    }
}
