//! Filter presets: original looks expressed as [`Look`] parameter sets.
//!
//! Every preset is a pure parameter set (adjustments, curves, colour balance, HSL, optionally a
//! generated 3D LUT); none is derived from any other product's filters.

use std::sync::OnceLock;

use reframe_frame::{Raster, Sample};

use crate::adjust::Adjustments;
use crate::curves::Curve;
use crate::error::FxError;
use crate::grade::{Look, LutLayer};
use crate::hsl::HslBand;
use crate::lut::Lut;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterCategory {
    BlackWhite,
    Film,
    Warm,
    Cool,
    Cinematic,
    Vivid,
    Mood,
    Retro,
}

impl FilterCategory {
    pub fn label(self) -> &'static str {
        match self {
            FilterCategory::BlackWhite => "Black & white",
            FilterCategory::Film => "Film",
            FilterCategory::Warm => "Warm",
            FilterCategory::Cool => "Cool",
            FilterCategory::Cinematic => "Cinematic",
            FilterCategory::Vivid => "Vivid",
            FilterCategory::Mood => "Mood",
            FilterCategory::Retro => "Retro",
        }
    }
}

/// A named, categorised look.
#[derive(Debug, Clone)]
pub struct Filter {
    pub id: &'static str,
    pub name: &'static str,
    pub category: FilterCategory,
    pub look: Look,
}

impl Filter {
    /// Applies the look at full strength.
    pub fn apply<S: Sample>(&self, frame: &Raster<S>) -> Result<Raster<S>, FxError> {
        self.look.apply(frame)
    }

    /// Applies the look mixed with the original: `strength` 0 returns the input, 1 the full
    /// look. Rejects NaN and values outside 0..=1.
    pub fn apply_with_strength<S: Sample>(
        &self,
        frame: &Raster<S>,
        strength: f32,
    ) -> Result<Raster<S>, FxError> {
        crate::error::check_range("strength", f64::from(strength), 0.0, 1.0)?;
        let graded = self.look.apply(frame)?;
        if strength >= 1.0 {
            return Ok(graded);
        }
        if strength <= 0.0 {
            return Ok(frame.clone());
        }
        let data: Vec<S> = frame
            .data()
            .iter()
            .zip(graded.data())
            .map(|(&a, &b)| S::from_level(a.level() + (b.level() - a.level()) * strength))
            .collect();
        Ok(Raster::from_rgba(frame.width(), frame.height(), data)?)
    }
}

/// Every preset, in display order.
pub fn all() -> &'static [Filter] {
    static ALL: OnceLock<Vec<Filter>> = OnceLock::new();
    ALL.get_or_init(|| {
        SPECS
            .iter()
            .map(|s| Filter {
                id: s.0,
                name: s.1,
                category: s.2,
                look: build(s.3),
            })
            .collect()
    })
}

pub fn get(id: &str) -> Option<&'static Filter> {
    all().iter().find(|f| f.id == id)
}

pub fn get_or_err(id: &str) -> Result<&'static Filter, FxError> {
    get(id).ok_or_else(|| FxError::UnknownId(id.to_owned()))
}

type Spec = (&'static str, &'static str, FilterCategory, fn(&mut Look));

fn build(f: fn(&mut Look)) -> Look {
    let mut look = Look::default();
    f(&mut look);
    look
}

/// A curve through `points`; the presets only pass valid points (checked by the test suite).
fn curve(points: &[(f32, f32)]) -> Curve {
    Curve::new(points).unwrap_or_default()
}

fn band(hue: f32, saturation: f32, lightness: f32) -> HslBand {
    HslBand {
        hue,
        saturation,
        lightness,
    }
}

fn lut(f: impl Fn([f32; 3]) -> [f32; 3]) -> Option<LutLayer> {
    Lut::from_fn_3d(17, f).ok().map(|l| LutLayer::new(l, 1.0))
}

fn adj(l: &mut Look) -> &mut Adjustments {
    &mut l.adjustments
}

use FilterCategory as C;

const SPECS: &[Spec] = &[
    ("mono", "Mono", C::BlackWhite, |l| {
        adj(l).saturation = -1.0;
    }),
    ("noir", "Noir", C::BlackWhite, |l| {
        let a = adj(l);
        a.saturation = -1.0;
        a.contrast = 0.35;
        a.vignette = 0.5;
        a.blacks = -0.3;
    }),
    ("silver", "Silver", C::BlackWhite, |l| {
        let a = adj(l);
        a.saturation = -1.0;
        a.contrast = -0.1;
        a.highlights = 0.15;
        l.curves.luma = curve(&[(0.0, 0.04), (0.5, 0.52), (1.0, 0.97)]);
    }),
    ("graphite", "Graphite", C::BlackWhite, |l| {
        let a = adj(l);
        a.saturation = -1.0;
        a.exposure = -0.3;
        a.contrast = 0.2;
        a.grain = 0.35;
        a.grain_seed = 11;
    }),
    ("faded_film", "Faded Film", C::Film, |l| {
        let a = adj(l);
        a.fade = 0.55;
        a.saturation = -0.2;
        a.contrast = -0.1;
        a.temperature = 0.1;
    }),
    ("film_400", "Film 400", C::Film, |l| {
        let a = adj(l);
        a.contrast = 0.15;
        a.saturation = 0.1;
        a.grain = 0.4;
        a.grain_seed = 400;
        l.curves.master = curve(&[(0.0, 0.02), (0.25, 0.22), (0.75, 0.8), (1.0, 0.98)]);
    }),
    ("slide", "Slide", C::Film, |l| {
        let a = adj(l);
        a.contrast = 0.3;
        a.saturation = 0.3;
        a.vignette = 0.2;
    }),
    ("kodak_dusk", "Dusk Roll", C::Film, |l| {
        let a = adj(l);
        a.temperature = 0.25;
        a.shadows = 0.2;
        a.saturation = 0.1;
        a.fade = 0.15;
        l.balance.lift = [0.04, 0.0, 0.06];
    }),
    ("sunlit", "Sunlit", C::Warm, |l| {
        let a = adj(l);
        a.temperature = 0.4;
        a.exposure = 0.2;
        a.highlights = -0.1;
    }),
    ("golden_hour", "Golden Hour", C::Warm, |l| {
        let a = adj(l);
        a.temperature = 0.55;
        a.tint = 0.05;
        a.saturation = 0.2;
        a.vignette = 0.25;
        l.balance.gain = [0.2, 0.05, -0.15];
    }),
    ("amber", "Amber", C::Warm, |l| {
        let a = adj(l);
        a.temperature = 0.7;
        a.contrast = 0.1;
        a.fade = 0.1;
    }),
    ("ember", "Ember", C::Warm, |l| {
        let a = adj(l);
        a.temperature = 0.35;
        a.contrast = 0.2;
        a.exposure = -0.2;
        l.hsl.bands[0] = band(0.0, 0.3, -0.05);
        l.hsl.bands[1] = band(-5.0, 0.4, 0.0);
    }),
    ("frost", "Frost", C::Cool, |l| {
        let a = adj(l);
        a.temperature = -0.5;
        a.exposure = 0.15;
        a.saturation = -0.1;
    }),
    ("glacier", "Glacier", C::Cool, |l| {
        let a = adj(l);
        a.temperature = -0.4;
        a.tint = -0.1;
        a.contrast = 0.15;
        a.highlights = 0.1;
    }),
    ("deep_sea", "Deep Sea", C::Cool, |l| {
        let a = adj(l);
        a.temperature = -0.3;
        a.exposure = -0.3;
        a.saturation = 0.1;
        l.balance.lift = [-0.05, 0.02, 0.08];
        l.hsl.bands[4] = band(0.0, 0.3, 0.0);
    }),
    ("moonlight", "Moonlight", C::Cool, |l| {
        let a = adj(l);
        a.temperature = -0.35;
        a.exposure = -0.4;
        a.saturation = -0.25;
        a.vignette = 0.3;
    }),
    ("teal_orange", "Teal & Orange", C::Cinematic, |l| {
        let a = adj(l);
        a.contrast = 0.15;
        a.saturation = 0.1;
        l.balance.lift = [-0.08, 0.02, 0.1];
        l.balance.gain = [0.2, 0.05, -0.2];
    }),
    ("blockbuster", "Blockbuster", C::Cinematic, |l| {
        let a = adj(l);
        a.contrast = 0.3;
        a.saturation = -0.05;
        a.vignette = 0.35;
        l.balance.lift = [-0.04, 0.0, 0.05];
        l.balance.gain = [0.1, 0.0, -0.1];
    }),
    ("matte", "Matte", C::Cinematic, |l| {
        let a = adj(l);
        a.fade = 0.4;
        a.contrast = 0.1;
        a.saturation = -0.1;
        a.blacks = 0.2;
    }),
    ("bleach_bypass", "Bleach Bypass", C::Cinematic, |l| {
        let a = adj(l);
        a.saturation = -0.5;
        a.contrast = 0.4;
        a.highlights = 0.1;
    }),
    ("neon_night", "Neon Night", C::Mood, |l| {
        let a = adj(l);
        a.exposure = -0.4;
        a.contrast = 0.3;
        a.saturation = 0.4;
        a.vignette = 0.4;
        l.balance.lift = [0.03, -0.03, 0.1];
        l.balance.gain = [0.15, -0.1, 0.15];
    }),
    ("night_vision", "Night Vision", C::Mood, |l| {
        let a = adj(l);
        a.exposure = 0.4;
        a.contrast = 0.2;
        a.grain = 0.5;
        a.grain_seed = 77;
        l.lut = lut(|[r, g, b]| {
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            [y * 0.15, y.powf(0.8), y * 0.2]
        });
    }),
    ("cyberpunk", "Cyberpunk", C::Mood, |l| {
        let a = adj(l);
        a.contrast = 0.25;
        a.saturation = 0.35;
        a.vignette = 0.3;
        l.balance.lift = [0.08, -0.04, 0.12];
        l.balance.gain = [0.1, -0.05, 0.2];
        l.hsl.bands[7] = band(0.0, 0.4, 0.0);
        l.hsl.bands[4] = band(0.0, 0.4, 0.0);
    }),
    ("dream", "Dream", C::Mood, |l| {
        let a = adj(l);
        a.exposure = 0.25;
        a.contrast = -0.2;
        a.saturation = 0.1;
        a.fade = 0.2;
        a.tint = 0.15;
    }),
    ("gloom", "Gloom", C::Mood, |l| {
        let a = adj(l);
        a.exposure = -0.5;
        a.saturation = -0.35;
        a.contrast = 0.2;
        a.vignette = 0.5;
    }),
    ("vivid", "Vivid", C::Vivid, |l| {
        let a = adj(l);
        a.saturation = 0.35;
        a.vibrance = 0.3;
        a.contrast = 0.15;
    }),
    ("pop", "Pop", C::Vivid, |l| {
        let a = adj(l);
        a.saturation = 0.5;
        a.contrast = 0.25;
        a.exposure = 0.1;
        a.sharpen = 0.3;
    }),
    ("food", "Tasty", C::Vivid, |l| {
        let a = adj(l);
        a.temperature = 0.2;
        a.saturation = 0.25;
        a.contrast = 0.15;
        a.shadows = 0.15;
        l.hsl.bands[1] = band(0.0, 0.3, 0.05);
        l.hsl.bands[2] = band(0.0, 0.2, 0.0);
    }),
    ("fresh_green", "Fresh Green", C::Vivid, |l| {
        let a = adj(l);
        a.vibrance = 0.3;
        a.exposure = 0.1;
        l.hsl.bands[3] = band(-8.0, 0.4, 0.05);
        l.hsl.bands[2] = band(-10.0, 0.2, 0.0);
    }),
    ("vintage", "Vintage", C::Retro, |l| {
        let a = adj(l);
        a.temperature = 0.3;
        a.fade = 0.35;
        a.saturation = -0.25;
        a.vignette = 0.35;
        a.grain = 0.25;
        a.grain_seed = 1975;
    }),
    ("sepia", "Sepia", C::Retro, |l| {
        l.lut = lut(|[r, g, b]| {
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            [y * 1.07, y * 0.92, y * 0.68]
        });
    }),
    ("polaroid", "Instant", C::Retro, |l| {
        let a = adj(l);
        a.fade = 0.3;
        a.contrast = -0.05;
        a.temperature = 0.15;
        a.tint = 0.1;
        a.vignette = 0.2;
        l.balance.lift = [0.03, 0.02, -0.02];
    }),
    ("cross_process", "Cross Process", C::Retro, |l| {
        l.lut = lut(|[r, g, b]| {
            let s = |v: f32| v * v * (3.0 - 2.0 * v);
            [s(r) * 1.05, g * 0.95 + 0.04, 0.15 + b * 0.7]
        });
        adj(l).saturation = 0.1;
    }),
    ("sunset_wash", "Sunset Wash", C::Retro, |l| {
        let a = adj(l);
        a.temperature = 0.4;
        a.fade = 0.25;
        a.saturation = 0.15;
        l.balance.lift = [0.08, 0.0, 0.05];
    }),
    ("pastel", "Pastel", C::Mood, |l| {
        let a = adj(l);
        a.exposure = 0.3;
        a.contrast = -0.3;
        a.saturation = -0.15;
        a.fade = 0.25;
    }),
];

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_frame::Frame;
    use std::collections::BTreeSet;

    fn image() -> Frame {
        let mut data = Vec::new();
        for i in 0..400u32 {
            let (x, y) = (i % 20, i / 20);
            data.extend_from_slice(&[
                (x * 12) as u8,
                (y * 12) as u8,
                ((x * 5 + y * 9) % 256) as u8,
                100 + (i % 150) as u8,
            ]);
        }
        Frame::from_rgba(20, 20, data).unwrap()
    }

    #[test]
    fn at_least_thirty_unique_ids_and_names() {
        let ids: BTreeSet<_> = all().iter().map(|f| f.id).collect();
        let names: BTreeSet<_> = all().iter().map(|f| f.name).collect();
        assert!(all().len() >= 30);
        assert_eq!(ids.len(), all().len());
        assert_eq!(names.len(), all().len());
        assert!(all().iter().all(|f| {
            !f.id.is_empty()
                && f.id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }));
    }

    #[test]
    fn every_look_is_valid_and_non_neutral() {
        for f in all() {
            f.look
                .validate()
                .unwrap_or_else(|e| panic!("{}: {e}", f.id));
            assert!(!f.look.is_neutral(), "{}", f.id);
        }
    }

    #[test]
    fn every_preset_differs_keeps_alpha_and_is_deterministic() {
        let src = image();
        for f in all() {
            let a = f.apply(&src).unwrap();
            assert_ne!(a, src, "{} equals identity", f.id);
            assert_eq!(a, f.apply(&src).unwrap(), "{}", f.id);
            let alphas = |fr: &Frame| {
                fr.data()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| p[3])
                    .collect::<Vec<_>>()
            };
            assert_eq!(alphas(&a), alphas(&src), "{}", f.id);
            assert_eq!((a.width(), a.height()), (20, 20));
        }
    }

    #[test]
    fn mono_and_sepia_do_what_they_say() {
        let src = image();
        let mono = get("mono").unwrap().apply(&src).unwrap();
        assert!(
            mono.data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0].abs_diff(p[1]) <= 1 && p[1].abs_diff(p[2]) <= 1)
        );
        let sepia = get("sepia").unwrap().apply(&src).unwrap();
        assert!(sepia.data().as_chunks::<4>().0.iter().all(|p| p[0] >= p[2]));
        let warm = get("amber").unwrap().apply(&src).unwrap();
        let sum = |f: &Frame, c: usize| {
            f.data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u64::from(p[c]))
                .sum::<u64>()
        };
        assert!(sum(&warm, 0) > sum(&src, 0) && sum(&warm, 2) < sum(&src, 2));
    }

    #[test]
    fn registry_lookup() {
        assert_eq!(get("noir").unwrap().name, "Noir");
        assert!(get("nope").is_none());
        assert!(matches!(get_or_err("nope"), Err(FxError::UnknownId(id)) if id == "nope"));
        assert_eq!(get_or_err("pop").unwrap().category, FilterCategory::Vivid);
        for f in all() {
            assert!(!f.category.label().is_empty());
        }
    }

    #[test]
    fn strength_blends_between_original_and_look() {
        let src = image();
        let f = get("vivid").unwrap();
        assert_eq!(f.apply_with_strength(&src, 0.0).unwrap(), src);
        assert_eq!(
            f.apply_with_strength(&src, 1.0).unwrap(),
            f.apply(&src).unwrap()
        );
        let half = f.apply_with_strength(&src, 0.5).unwrap();
        let full = f.apply(&src).unwrap();
        for ((h, s), g) in half.data().iter().zip(src.data()).zip(full.data()) {
            let lo = (*s).min(*g);
            let hi = (*s).max(*g);
            assert!((lo..=hi).contains(h));
        }
        assert!(f.apply_with_strength(&src, f32::NAN).is_err());
        assert!(f.apply_with_strength(&src, 1.5).is_err());
        assert!(f.apply_with_strength(&src, -0.1).is_err());
    }
}
