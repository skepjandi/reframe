//! Effects: parameterised, deterministic image operations behind a registry.
//!
//! Each [`EffectDef`] has an id, a display name, a [`Category`] and typed [`ParamSpec`]s so the
//! core and UI can enumerate and validate parameters. Applying an effect is pure: the output is
//! a function of the frame, the parameters and the [`Context`] time only.

/// One effect function for every kind of picture.
macro_rules! runs {
    ($run:ident) => {
        $crate::effects::Runs {
            bytes: $run,
            fine: $run,
            bright: $run,
        }
    };
}

mod blurs;
mod distort;
mod glitch;
mod light;
mod particles;
mod stylize;

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use reframe_frame::{Bright, Fine, HalfSample, Light, Raster, Sample};

use crate::error::{FxError, check_range};
use crate::pixels::{FloatImage, build_rows};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Blur,
    Distort,
    Stylize,
    Colour,
    Glitch,
    Light,
    Particles,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Blur => "Blur",
            Category::Distort => "Distort",
            Category::Stylize => "Stylize",
            Category::Colour => "Colour",
            Category::Glitch => "Glitch",
            Category::Light => "Light",
            Category::Particles => "Particles",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// Any real number in `min..=max`.
    Float,
    /// A whole number in `min..=max`.
    Int,
    /// 0 or 1.
    Bool,
    /// Degrees in `0..=360`.
    Angle,
    /// A whole number selecting a deterministic random pattern.
    Seed,
}

impl ParamKind {
    pub fn label(self) -> &'static str {
        match self {
            ParamKind::Float => "float",
            ParamKind::Int => "int",
            ParamKind::Bool => "bool",
            ParamKind::Angle => "angle",
            ParamKind::Seed => "seed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub kind: ParamKind,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

impl ParamSpec {
    pub const fn float(name: &'static str, min: f64, max: f64, default: f64) -> ParamSpec {
        ParamSpec {
            name,
            kind: ParamKind::Float,
            min,
            max,
            default,
        }
    }

    pub const fn int(name: &'static str, min: i32, max: i32, default: i32) -> ParamSpec {
        ParamSpec {
            name,
            kind: ParamKind::Int,
            min: min as f64,
            max: max as f64,
            default: default as f64,
        }
    }

    pub const fn boolean(name: &'static str, default: bool) -> ParamSpec {
        ParamSpec {
            name,
            kind: ParamKind::Bool,
            min: 0.0,
            max: 1.0,
            default: default as u8 as f64,
        }
    }

    pub const fn angle(name: &'static str, default: f64) -> ParamSpec {
        ParamSpec {
            name,
            kind: ParamKind::Angle,
            min: 0.0,
            max: 360.0,
            default,
        }
    }

    pub const fn seed(name: &'static str) -> ParamSpec {
        ParamSpec {
            name,
            kind: ParamKind::Seed,
            min: 0.0,
            max: 1_000_000.0,
            default: 1.0,
        }
    }

    pub fn validate(&self, value: f64) -> Result<(), FxError> {
        check_range(self.name, value, self.min, self.max)?;
        if matches!(
            self.kind,
            ParamKind::Int | ParamKind::Bool | ParamKind::Seed
        ) && value.fract() != 0.0
        {
            return Err(FxError::bad_param(
                self.name,
                format!("must be a whole number, got {value}"),
            ));
        }
        Ok(())
    }
}

/// Parameter values by name; anything not set takes the effect's default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params(BTreeMap<String, f64>);

impl Params {
    pub fn new() -> Params {
        Params::default()
    }

    pub fn with(mut self, name: &str, value: f64) -> Params {
        self.0.insert(name.to_owned(), value);
        self
    }

    pub fn set(&mut self, name: &str, value: f64) {
        self.0.insert(name.to_owned(), value);
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        self.0.get(name).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, f64)> {
        self.0.iter().map(|(k, v)| (k.as_str(), *v))
    }
}

/// When the effect is applied. Time-driven effects (shake, particles, flash, glitch...) are pure
/// functions of `time`, so a given timeline instant always renders the same.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Context {
    /// Seconds from the start of the clip.
    pub time: f64,
    /// The light effects made for linear light work in. 8-bit pictures are always calculated
    /// encoded, as they have too few dark levels for anything else.
    pub light: Light,
}

impl Context {
    pub fn at(time: f64) -> Context {
        Context {
            time,
            light: Light::Encoded,
        }
    }

    pub fn in_light(self, light: Light) -> Context {
        Context { light, ..self }
    }
}

/// Validated parameter values for one effect, in the order of its [`ParamSpec`]s.
pub struct Resolved<'a> {
    specs: &'a [ParamSpec],
    values: Vec<f64>,
    misses: AtomicU32,
}

impl Resolved<'_> {
    fn value(&self, name: &str) -> f64 {
        match self.specs.iter().position(|s| s.name == name) {
            Some(i) => self.values[i],
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                0.0
            }
        }
    }

    pub fn f(&self, name: &str) -> f32 {
        self.value(name) as f32
    }

    pub fn i(&self, name: &str) -> i32 {
        self.value(name) as i32
    }

    pub fn b(&self, name: &str) -> bool {
        self.value(name) != 0.0
    }

    pub fn seed(&self, name: &str) -> u64 {
        self.value(name) as u64
    }

    /// Number of reads of names the effect never declared (always 0 for a correct effect).
    pub fn undeclared_reads(&self) -> u32 {
        self.misses.load(Ordering::Relaxed)
    }
}

type RunFn<S> = fn(&Raster<S>, &Resolved, &Context) -> Result<Raster<S>, FxError>;

/// The function of an effect, compiled for each kind of picture. Made by `runs!`.
pub(crate) struct Runs {
    bytes: RunFn<u8>,
    fine: RunFn<Fine>,
    bright: RunFn<Bright>,
}

pub struct EffectDef {
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    /// The light the effect is made for.
    pub light: Light,
    pub params: &'static [ParamSpec],
    runs: Runs,
}

impl EffectDef {
    pub(crate) const fn new(
        id: &'static str,
        name: &'static str,
        category: Category,
        light: Light,
        params: &'static [ParamSpec],
        runs: Runs,
    ) -> EffectDef {
        EffectDef {
            id,
            name,
            category,
            light,
            params,
            runs,
        }
    }

    pub fn default_params(&self) -> Params {
        let mut p = Params::new();
        for s in self.params {
            p.set(s.name, s.default);
        }
        p
    }

    /// Checks `params` against the schema and fills in defaults.
    pub fn resolve(&self, params: &Params) -> Result<Resolved<'_>, FxError> {
        for (name, _) in params.iter() {
            if !self.params.iter().any(|s| s.name == name) {
                return Err(FxError::UnknownParam(name.to_owned()));
            }
        }
        let mut values = Vec::with_capacity(self.params.len());
        for spec in self.params {
            let v = params.get(spec.name).unwrap_or(spec.default);
            spec.validate(v)?;
            values.push(v);
        }
        Ok(Resolved {
            specs: self.params,
            values,
            misses: AtomicU32::new(0),
        })
    }

    pub fn apply<S: EffectSample>(
        &self,
        frame: &Raster<S>,
        params: &Params,
        ctx: &Context,
    ) -> Result<Raster<S>, FxError> {
        if !ctx.time.is_finite() {
            return Err(FxError::BadTime(ctx.time));
        }
        let resolved = self.resolve(params)?;
        S::run_effect(self, frame, &resolved, ctx)
    }

    pub fn apply_default<S: EffectSample>(
        &self,
        frame: &Raster<S>,
        ctx: &Context,
    ) -> Result<Raster<S>, FxError> {
        self.apply(frame, &self.default_params(), ctx)
    }
}

/// The samples effects run on: bytes and both half floats.
pub trait EffectSample: Sample {
    #[doc(hidden)]
    fn run_effect(
        def: &EffectDef,
        frame: &Raster<Self>,
        params: &Resolved,
        ctx: &Context,
    ) -> Result<Raster<Self>, FxError>;
}

impl EffectSample for u8 {
    fn run_effect(
        def: &EffectDef,
        frame: &Raster<u8>,
        params: &Resolved,
        ctx: &Context,
    ) -> Result<Raster<u8>, FxError> {
        (def.runs.bytes)(frame, params, ctx)
    }
}

fn run_half<S: HalfSample>(
    run: RunFn<S>,
    light: Light,
    frame: &Raster<S>,
    params: &Resolved,
    ctx: &Context,
) -> Result<Raster<S>, FxError> {
    if ctx.light == Light::Linear && light == Light::Linear {
        let linear = frame.clone().to_linear();
        return Ok(run(&linear, params, ctx)?.to_encoded());
    }
    run(frame, params, ctx)
}

impl EffectSample for Fine {
    fn run_effect(
        def: &EffectDef,
        frame: &Raster<Fine>,
        params: &Resolved,
        ctx: &Context,
    ) -> Result<Raster<Fine>, FxError> {
        run_half(def.runs.fine, def.light, frame, params, ctx)
    }
}

impl EffectSample for Bright {
    fn run_effect(
        def: &EffectDef,
        frame: &Raster<Bright>,
        params: &Resolved,
        ctx: &Context,
    ) -> Result<Raster<Bright>, FxError> {
        run_half(def.runs.bright, def.light, frame, params, ctx)
    }
}

impl std::fmt::Debug for EffectDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EffectDef").field("id", &self.id).finish()
    }
}

/// Every effect, grouped by module order (blur, distort, stylize, glitch, light, particles).
pub fn all() -> &'static [&'static EffectDef] {
    static ALL: OnceLock<Vec<&'static EffectDef>> = OnceLock::new();
    ALL.get_or_init(|| {
        [
            blurs::DEFS,
            distort::DEFS,
            stylize::DEFS,
            glitch::DEFS,
            light::DEFS,
            particles::DEFS,
        ]
        .into_iter()
        .flat_map(|defs| defs.iter())
        .collect()
    })
}

pub fn get(id: &str) -> Option<&'static EffectDef> {
    all().iter().copied().find(|d| d.id == id)
}

pub fn get_or_err(id: &str) -> Result<&'static EffectDef, FxError> {
    get(id).ok_or_else(|| FxError::UnknownId(id.to_owned()))
}

/// Applies the effect `id` with `params`.
pub fn apply<S: EffectSample>(
    id: &str,
    frame: &Raster<S>,
    params: &Params,
    ctx: &Context,
) -> Result<Raster<S>, FxError> {
    get_or_err(id)?.apply(frame, params, ctx)
}

// ---- helpers shared by the effect modules -------------------------------------------------

pub(crate) const CENTER_X: ParamSpec = ParamSpec::float("center_x", 0.0, 1.0, 0.5);
pub(crate) const CENTER_Y: ParamSpec = ParamSpec::float("center_y", 0.0, 1.0, 0.5);
pub(crate) const SEED: ParamSpec = ParamSpec::seed("seed");

/// Pixel coordinates of the normalised centre parameters.
pub(crate) fn center<S: Sample>(frame: &Raster<S>, r: &Resolved) -> (f32, f32) {
    (
        r.f("center_x") * (frame.width() - 1) as f32,
        r.f("center_y") * (frame.height() - 1) as f32,
    )
}

/// Half the frame diagonal in pixels, the unit for radial effects.
pub(crate) fn half_diagonal<S: Sample>(frame: &Raster<S>) -> f32 {
    let (w, h) = (frame.width() as f32, frame.height() as f32);
    (w * w + h * h).sqrt() * 0.5
}

/// `a * (1 - t) + b * t` per channel, with `t(x, y)` in 0..=1. Alpha is mixed too.
pub(crate) fn mix<S: Sample>(
    a: &Raster<S>,
    b: &Raster<S>,
    t: impl Fn(u32, u32) -> f32 + Sync,
) -> Result<Raster<S>, FxError> {
    let (da, db) = (a.data(), b.data());
    let w = a.row_len();
    build_rows(a.width(), a.height(), |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let k = t(x as u32, y).clamp(0.0, 1.0);
            let i = y as usize * w + x * 4;
            for c in 0..4 {
                let (p, q) = (da[i + c].level(), db[i + c].level());
                out[c] = S::from_level(p + (q - p) * k);
            }
        }
    })
}

/// Maps colour channels while keeping alpha: `f(x, y, [r, g, b] in 0..1) -> [r, g, b]`.
pub(crate) fn map_rgb<S: Sample>(
    frame: &Raster<S>,
    f: impl Fn(u32, u32, [f32; 3]) -> [f32; 3] + Sync,
) -> Result<Raster<S>, FxError> {
    crate::pixels::map_pixels(frame, |x, y, p| {
        let rgb = f(x, y, [p[0].unit(), p[1].unit(), p[2].unit()]);
        [
            S::from_unit(rgb[0]),
            S::from_unit(rgb[1]),
            S::from_unit(rgb[2]),
            p[3],
        ]
    })
}

/// Source-over of a straight-alpha colour (`src_rgb` on 0..255, `src_a` in 0..1) onto `dst`.
pub(crate) fn over<S: Sample>(dst: [S; 4], src_rgb: [f32; 3], src_a: f32) -> [S; 4] {
    let a = src_a.clamp(0.0, 1.0);
    let da = dst[3].level() / 255.0;
    let out_a = a + da * (1.0 - a);
    if out_a <= 0.0 {
        return [S::default(); 4];
    }
    let mut out = [S::default(); 4];
    for c in 0..3 {
        let d = dst[c].level();
        out[c] = S::from_level((src_rgb[c] * a + d * da * (1.0 - a)) / out_a);
    }
    out[3] = S::alpha_from_level(out_a * 255.0);
    out
}

/// The screen blend of a channel with light in 0..=1. Highlights are brighter than any screen and stay.
pub(crate) fn screen(value: f32, light: f32) -> f32 {
    if value >= 1.0 {
        value
    } else {
        1.0 - (1.0 - value) * (1.0 - light)
    }
}

/// Screen-blends `light` (RGB 0..1 per pixel) onto the frame, scaled by `strength`.
pub(crate) fn screen_float<S: Sample>(
    frame: &Raster<S>,
    light: &FloatImage,
    strength: f32,
) -> Result<Raster<S>, FxError> {
    let w = frame.row_len();
    let src = frame.data();
    build_rows(frame.width(), frame.height(), |y, row| {
        let base = y as usize * w;
        for (i, out) in row.iter_mut().enumerate().take(w) {
            let k = base + i;
            *out = if i % 4 == 3 {
                src[k]
            } else {
                let s = src[k].level() / 255.0;
                let l = (light.data[k] / 255.0 * strength).clamp(0.0, 1.0);
                S::from_unit(screen(s, l))
            };
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_frame::Frame;

    pub(crate) fn test_frame(w: u32, h: u32) -> Frame {
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let checker = if (x / 4 + y / 4) % 2 == 0 { 60 } else { 190 };
                data.extend_from_slice(&[
                    ((x * 255) / w.max(1)) as u8,
                    ((y * 255) / h.max(1)) as u8,
                    checker,
                    255,
                ]);
            }
        }
        Frame::from_rgba(w, h, data).unwrap()
    }

    #[test]
    fn registry_has_many_unique_well_formed_effects() {
        assert!(all().len() >= 40, "{} effects", all().len());
        let mut ids = std::collections::BTreeSet::new();
        for d in all() {
            assert!(ids.insert(d.id), "duplicate id {}", d.id);
            assert!(
                d.id.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
            );
            assert!(!d.name.is_empty());
            assert!(!d.category.label().is_empty());
            let mut names = std::collections::BTreeSet::new();
            for p in d.params {
                assert!(names.insert(p.name), "{}: duplicate param {}", d.id, p.name);
                assert!(
                    p.min <= p.default && p.default <= p.max,
                    "{}.{}",
                    d.id,
                    p.name
                );
                p.validate(p.default).unwrap();
                assert!(!p.kind.label().is_empty());
            }
            assert_eq!(get(d.id).map(|g| g.id), Some(d.id));
        }
        assert!(get("no_such_effect").is_none());
        assert!(matches!(get_or_err("nope"), Err(FxError::UnknownId(_))));
        for cat in [
            Category::Blur,
            Category::Distort,
            Category::Stylize,
            Category::Colour,
            Category::Glitch,
            Category::Light,
            Category::Particles,
        ] {
            assert!(all().iter().any(|d| d.category == cat), "{cat:?} is empty");
        }
    }

    #[test]
    fn defaults_apply_purely_keep_dimensions_and_read_only_declared_params() {
        let f = test_frame(37, 23);
        for d in all() {
            for t in [0.0, 0.37, 2.5] {
                let ctx = Context::at(t);
                let a = d.apply_default(&f, &ctx).unwrap();
                let b = d.apply_default(&f, &ctx).unwrap();
                assert_eq!(a, b, "{} is not pure", d.id);
                assert_eq!((a.width(), a.height()), (37, 23), "{}", d.id);
            }
            let resolved = d.resolve(&d.default_params()).unwrap();
            let _ = (d.runs.bytes)(&f, &resolved, &Context::at(0.3)).unwrap();
            assert_eq!(
                resolved.undeclared_reads(),
                0,
                "{} reads an undeclared param",
                d.id
            );
            let visible = [0.0, 0.37, 1.1]
                .iter()
                .any(|&t| d.apply_default(&f, &Context::at(t)).unwrap() != f);
            assert!(visible, "{} with defaults changes nothing", d.id);
        }
    }

    #[test]
    fn every_parameter_extreme_is_safe_on_odd_frame_sizes() {
        let frames = [test_frame(1, 1), test_frame(2, 9), test_frame(21, 14)];
        for d in all() {
            for f in &frames {
                for spec in d.params {
                    for v in [spec.min, spec.max] {
                        let p = d.default_params().with(spec.name, v);
                        let out = d.apply(f, &p, &Context::at(1.7)).unwrap();
                        assert_eq!(
                            (out.width(), out.height()),
                            (f.width(), f.height()),
                            "{}.{}",
                            d.id,
                            spec.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn transparent_frames_do_not_panic_and_keep_dimensions() {
        let f = Frame::new(16, 16).unwrap();
        for d in all() {
            let out = d.apply_default(&f, &Context::at(0.5)).unwrap();
            assert_eq!((out.width(), out.height()), (16, 16));
        }
    }

    #[test]
    fn thread_count_never_changes_output() {
        let f = test_frame(41, 27);
        let run = |n: usize, d: &EffectDef| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .unwrap()
                .install(|| d.apply_default(&f, &Context::at(0.8)).unwrap())
        };
        for d in all() {
            assert_eq!(run(1, d), run(4, d), "{}", d.id);
        }
    }

    #[test]
    fn time_driven_effects_change_over_time() {
        let f = test_frame(48, 32);
        for id in [
            "shake",
            "wave",
            "ripple",
            "glitch",
            "vhs",
            "film_grain",
            "snow",
            "rain",
            "sparks",
            "light_leak",
            "strobe",
            "pulse",
            "line_jitter",
        ] {
            let d = get(id).unwrap();
            let a = d.apply_default(&f, &Context::at(0.1)).unwrap();
            let b = d.apply_default(&f, &Context::at(0.9)).unwrap();
            assert_ne!(a, b, "{id} ignores time");
        }
    }

    #[test]
    fn seeds_change_seeded_effects() {
        let f = test_frame(48, 32);
        for d in all()
            .iter()
            .filter(|d| d.params.iter().any(|p| p.name == "seed"))
        {
            let a = d
                .apply(&f, &d.default_params().with("seed", 1.0), &Context::at(0.4))
                .unwrap();
            let b = d
                .apply(&f, &d.default_params().with("seed", 2.0), &Context::at(0.4))
                .unwrap();
            assert_ne!(a, b, "{} ignores its seed", d.id);
        }
    }

    #[test]
    fn parameter_validation_errors() {
        let f = test_frame(8, 8);
        let ctx = Context::at(0.0);
        let blur = get("box_blur").unwrap();
        for (name, v) in [
            ("radius", 1000.0),
            ("radius", -1.0),
            ("radius", f64::NAN),
            ("radius", f64::INFINITY),
            ("radius", 2.5),
        ] {
            let err = blur
                .apply(&f, &Params::new().with(name, v), &ctx)
                .unwrap_err();
            assert!(matches!(err, FxError::BadParam { .. }), "{v}: {err:?}");
        }
        assert!(matches!(
            blur.apply(&f, &Params::new().with("bogus", 1.0), &ctx),
            Err(FxError::UnknownParam(_))
        ));
        assert!(matches!(
            blur.apply(&f, &Params::new(), &Context::at(f64::NAN)),
            Err(FxError::BadTime(_))
        ));
        assert!(matches!(
            blur.apply(&f, &Params::new(), &Context::at(f64::INFINITY)),
            Err(FxError::BadTime(_))
        ));
        assert!(matches!(
            apply("nope", &f, &Params::new(), &ctx),
            Err(FxError::UnknownId(_))
        ));
        let flip = get("mirror").unwrap();
        assert!(
            flip.apply(&f, &Params::new().with("mode", 9.0), &ctx)
                .is_err()
        );
        let ok = apply("invert", &f, &Params::new(), &ctx).unwrap();
        assert_eq!(ok.pixel(0, 0).unwrap()[0], 255);
    }

    #[test]
    fn param_spec_constructors_and_validation() {
        let b = ParamSpec::boolean("x", true);
        assert_eq!(b.default, 1.0);
        assert!(b.validate(0.0).is_ok() && b.validate(0.5).is_err() && b.validate(2.0).is_err());
        let a = ParamSpec::angle("a", 90.0);
        assert!(a.validate(360.0).is_ok() && a.validate(361.0).is_err());
        let s = ParamSpec::seed("seed");
        assert!(s.validate(3.0).is_ok() && s.validate(3.5).is_err());
        let i = ParamSpec::int("i", 1, 4, 2);
        assert!(i.validate(4.0).is_ok() && i.validate(0.0).is_err());
        let p = Params::new().with("a", 1.0);
        assert_eq!(p.get("a"), Some(1.0));
        assert_eq!(p.get("b"), None);
        assert_eq!(p.iter().count(), 1);
    }

    #[test]
    fn resolved_counts_undeclared_reads() {
        let d = get("invert").unwrap();
        let r = d.resolve(&Params::new()).unwrap();
        assert_eq!(r.f("amount"), 1.0);
        assert_eq!(r.undeclared_reads(), 0);
        assert_eq!(r.f("typo"), 0.0);
        assert_eq!(r.undeclared_reads(), 1);
        let _ = (r.i("amount"), r.b("amount"), r.seed("amount"));
    }

    #[test]
    fn helpers_behave() {
        let a = Frame::filled(2, 1, [0, 0, 0, 255]).unwrap();
        let b = Frame::filled(2, 1, [200, 100, 50, 255]).unwrap();
        let m = mix(&a, &b, |x, _| x as f32).unwrap();
        assert_eq!(m.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(m.pixel(1, 0), Some([200, 100, 50, 255]));
        assert_eq!(
            over([10, 20, 30, 255], [255.0, 0.0, 0.0], 0.0),
            [10, 20, 30, 255]
        );
        assert_eq!(
            over([10, 20, 30, 255], [255.0, 0.0, 0.0], 1.0),
            [255, 0, 0, 255]
        );
        assert_eq!(over([0, 0, 0, 0], [255.0, 0.0, 0.0], 0.0), [0, 0, 0, 0]);
        assert_eq!(
            over([0, 0, 0, 0], [255.0, 128.0, 0.0], 0.5),
            [255, 128, 0, 128]
        );
        assert!((half_diagonal(&Frame::new(3, 4).unwrap()) - 2.5).abs() < 1e-6);
    }
}
