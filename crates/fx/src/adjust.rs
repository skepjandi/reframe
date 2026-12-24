//! The basic adjustment sliders. Every parameter has a documented range and a neutral value; the
//! neutral set is a bit-exact identity.

use reframe_frame::{Raster, Sample};

use crate::error::{FxError, check_range};
use crate::grade::Look;
use crate::pixels::{self, gaussian_blur};

/// Range and neutral value of one adjustment slider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdjustmentParam {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub neutral: f32,
    pub doc: &'static str,
}

const fn p(
    name: &'static str,
    min: f32,
    max: f32,
    neutral: f32,
    doc: &'static str,
) -> AdjustmentParam {
    AdjustmentParam {
        name,
        min,
        max,
        neutral,
        doc,
    }
}

/// Every slider of [`Adjustments`], in application order.
pub const ADJUSTMENT_PARAMS: [AdjustmentParam; 16] = [
    p(
        "exposure",
        -5.0,
        5.0,
        0.0,
        "Stops of exposure applied in linear light (+1 doubles light)",
    ),
    p(
        "temperature",
        -1.0,
        1.0,
        0.0,
        "Cool (-) to warm (+) white balance in linear light",
    ),
    p(
        "tint",
        -1.0,
        1.0,
        0.0,
        "Green (-) to magenta (+) white balance in linear light",
    ),
    p(
        "highlights",
        -1.0,
        1.0,
        0.0,
        "Darken (-) or brighten (+) the bright tones",
    ),
    p(
        "shadows",
        -1.0,
        1.0,
        0.0,
        "Deepen (-) or lift (+) the dark tones",
    ),
    p(
        "whites",
        -1.0,
        1.0,
        0.0,
        "Pull in (-) or push out (+) the white point",
    ),
    p(
        "blacks",
        -1.0,
        1.0,
        0.0,
        "Crush (-) or lift (+) the black point",
    ),
    p(
        "brightness",
        -1.0,
        1.0,
        0.0,
        "Offset added to every channel (sRGB encoded)",
    ),
    p(
        "contrast",
        -1.0,
        1.0,
        0.0,
        "Scale around mid grey; -1 is flat grey",
    ),
    p("hue", -180.0, 180.0, 0.0, "Hue rotation in degrees"),
    p(
        "saturation",
        -1.0,
        1.0,
        0.0,
        "-1 is Rec. 709 luma grey, +1 doubles chroma",
    ),
    p(
        "vibrance",
        -1.0,
        1.0,
        0.0,
        "Saturation that favours muted colours",
    ),
    p(
        "fade",
        0.0,
        1.0,
        0.0,
        "Lift the blacks towards grey for a faded print",
    ),
    p(
        "sharpen",
        0.0,
        1.0,
        0.0,
        "Unsharp mask strength (radius 1 px)",
    ),
    p(
        "vignette",
        -1.0,
        1.0,
        0.0,
        "Darken (+) or lighten (-) the corners",
    ),
    p("grain", 0.0, 1.0, 0.0, "Seeded luminance grain"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adjustments {
    pub exposure: f32,
    pub temperature: f32,
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub hue: f32,
    pub saturation: f32,
    pub vibrance: f32,
    pub fade: f32,
    pub sharpen: f32,
    pub vignette: f32,
    pub grain: f32,
    /// Seed of the grain pattern; irrelevant when `grain` is 0.
    pub grain_seed: u64,
}

impl Default for Adjustments {
    fn default() -> Adjustments {
        Adjustments {
            exposure: 0.0,
            temperature: 0.0,
            tint: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            hue: 0.0,
            saturation: 0.0,
            vibrance: 0.0,
            fade: 0.0,
            sharpen: 0.0,
            vignette: 0.0,
            grain: 0.0,
            grain_seed: 0,
        }
    }
}

impl Adjustments {
    pub fn is_neutral(&self) -> bool {
        ADJUSTMENT_PARAMS
            .iter()
            .all(|p| self.get(p.name) == Some(p.neutral))
    }

    pub fn get(&self, name: &str) -> Option<f32> {
        Some(match name {
            "exposure" => self.exposure,
            "temperature" => self.temperature,
            "tint" => self.tint,
            "highlights" => self.highlights,
            "shadows" => self.shadows,
            "whites" => self.whites,
            "blacks" => self.blacks,
            "brightness" => self.brightness,
            "contrast" => self.contrast,
            "hue" => self.hue,
            "saturation" => self.saturation,
            "vibrance" => self.vibrance,
            "fade" => self.fade,
            "sharpen" => self.sharpen,
            "vignette" => self.vignette,
            "grain" => self.grain,
            _ => return None,
        })
    }

    /// Sets a slider by name after checking its range.
    pub fn set(&mut self, name: &str, value: f32) -> Result<(), FxError> {
        let param = ADJUSTMENT_PARAMS
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| FxError::UnknownParam(name.to_owned()))?;
        check_range(
            name,
            f64::from(value),
            f64::from(param.min),
            f64::from(param.max),
        )?;
        let slot = match name {
            "exposure" => &mut self.exposure,
            "temperature" => &mut self.temperature,
            "tint" => &mut self.tint,
            "highlights" => &mut self.highlights,
            "shadows" => &mut self.shadows,
            "whites" => &mut self.whites,
            "blacks" => &mut self.blacks,
            "brightness" => &mut self.brightness,
            "contrast" => &mut self.contrast,
            "hue" => &mut self.hue,
            "saturation" => &mut self.saturation,
            "vibrance" => &mut self.vibrance,
            "fade" => &mut self.fade,
            "sharpen" => &mut self.sharpen,
            "vignette" => &mut self.vignette,
            _ => &mut self.grain,
        };
        *slot = value;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), FxError> {
        for p in &ADJUSTMENT_PARAMS {
            let v = self.get(p.name).unwrap_or(p.neutral);
            check_range(p.name, f64::from(v), f64::from(p.min), f64::from(p.max))?;
        }
        Ok(())
    }

    /// Applies only these sliders (a [`Look`] with everything else neutral).
    pub fn apply<S: Sample>(&self, frame: &Raster<S>) -> Result<Raster<S>, FxError> {
        Look {
            adjustments: *self,
            ..Look::default()
        }
        .apply(frame)
    }
}

/// Unsharp mask: `out = in + amount * (in - gaussian(in, sigma))` on colour; alpha is kept.
pub(crate) fn unsharp<S: Sample>(
    frame: &Raster<S>,
    amount: f32,
    sigma: f32,
) -> Result<Raster<S>, FxError> {
    let blurred = gaussian_blur(frame, sigma)?;
    let src = frame.data();
    let blur = blurred.data();
    let w = frame.row_len();
    pixels::build_rows(frame.width(), frame.height(), |y, row| {
        let base = y as usize * w;
        for (i, out) in row.iter_mut().enumerate().take(w) {
            let k = base + i;
            *out = if i % 4 == 3 {
                src[k]
            } else {
                let s = src[k].level();
                S::from_level(s + amount * (s - blur[k].level()))
            };
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_frame::Frame;

    #[test]
    fn default_is_neutral_and_matches_table() {
        let a = Adjustments::default();
        assert!(a.is_neutral());
        a.validate().unwrap();
        for p in &ADJUSTMENT_PARAMS {
            assert_eq!(a.get(p.name), Some(p.neutral), "{}", p.name);
            assert!(p.min <= p.neutral && p.neutral <= p.max);
            assert!(!p.doc.is_empty());
        }
        assert_eq!(a.get("nope"), None);
    }

    #[test]
    fn set_checks_names_and_ranges() {
        let mut a = Adjustments::default();
        for p in &ADJUSTMENT_PARAMS {
            a.set(p.name, p.max).unwrap();
            assert_eq!(a.get(p.name), Some(p.max));
            a.set(p.name, p.min).unwrap();
            assert_eq!(a.get(p.name), Some(p.min));
            assert!(matches!(
                a.set(p.name, p.max + 0.01),
                Err(FxError::BadParam { .. })
            ));
            assert!(a.set(p.name, f32::NAN).is_err());
            assert!(a.set(p.name, f32::INFINITY).is_err());
            a.set(p.name, p.neutral).unwrap();
        }
        assert!(a.is_neutral());
        assert!(matches!(a.set("nope", 0.0), Err(FxError::UnknownParam(_))));
    }

    #[test]
    fn validate_catches_out_of_range_fields() {
        let a = Adjustments {
            contrast: 2.0,
            ..Adjustments::default()
        };
        assert!(a.validate().is_err());
        assert!(a.apply(&Frame::filled(1, 1, [0; 4]).unwrap()).is_err());
        let n = Adjustments {
            hue: f32::NAN,
            ..Adjustments::default()
        };
        assert!(n.validate().is_err());
        assert!(!n.is_neutral());
    }

    #[test]
    fn unsharp_amplifies_an_edge_and_keeps_alpha() {
        let mut f = Frame::filled(8, 1, [100, 100, 100, 200]).unwrap();
        for x in 4..8 {
            f.set_pixel(x, 0, [150, 150, 150, 200]);
        }
        let out = unsharp(&f, 1.0, 1.0).unwrap();
        assert!(out.pixel(3, 0).unwrap()[0] < 100);
        assert!(out.pixel(4, 0).unwrap()[0] > 150);
        assert_eq!(out.pixel(0, 0).unwrap(), [100, 100, 100, 200]);
        assert!(out.data().as_chunks::<4>().0.iter().all(|p| p[3] == 200));
    }
}
