//! The grading pipeline: a [`Look`] bundles adjustments, HSL qualifiers, curves, levels, colour
//! balance and an optional LUT, and applies them in one pass over the frame.
//!
//! Stage order: levels, exposure, white balance, colour balance, tone (highlights, shadows,
//! whites, blacks), brightness, contrast, HSL, hue, saturation, vibrance, curves, LUT, fade,
//! vignette, grain, then the sharpen pass. Neutral stages are skipped, so a neutral look returns
//! the input bit for bit.

use std::sync::Arc;

use reframe_frame::{Raster, Sample, hdr};

use crate::adjust::{Adjustments, unsharp};
use crate::color::{clamp01, linear_to_srgb, luma, noise, smoothstep, srgb_to_linear};
use crate::curves::{CompiledCurves, Curves};
use crate::error::{FxError, check_range};
use crate::hsl::Hsl;
use crate::lut::{Interpolation, Lut};
use crate::pixels::map_pixels;

/// Input/output levels with a mid-tone gamma. Neutral: 0, 1, 1, 0, 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Levels {
    /// Input black point, 0..1, below `in_white`.
    pub in_black: f32,
    pub in_white: f32,
    /// Mid-tone gamma, 0.1..=10; above 1 brightens.
    pub gamma: f32,
    pub out_black: f32,
    pub out_white: f32,
}

impl Default for Levels {
    fn default() -> Levels {
        Levels {
            in_black: 0.0,
            in_white: 1.0,
            gamma: 1.0,
            out_black: 0.0,
            out_white: 1.0,
        }
    }
}

impl Levels {
    pub fn is_neutral(&self) -> bool {
        *self == Levels::default()
    }

    pub fn validate(&self) -> Result<(), FxError> {
        check_range("levels.in_black", f64::from(self.in_black), 0.0, 1.0)?;
        check_range("levels.in_white", f64::from(self.in_white), 0.0, 1.0)?;
        check_range("levels.gamma", f64::from(self.gamma), 0.1, 10.0)?;
        check_range("levels.out_black", f64::from(self.out_black), 0.0, 1.0)?;
        check_range("levels.out_white", f64::from(self.out_white), 0.0, 1.0)?;
        if self.in_black >= self.in_white {
            return Err(FxError::bad_param(
                "levels.in_black",
                "must be below in_white",
            ));
        }
        Ok(())
    }

    fn map(&self, v: f32) -> f32 {
        let t = clamp01((v - self.in_black) / (self.in_white - self.in_black));
        let t = t.powf(1.0 / self.gamma);
        self.out_black + t * (self.out_white - self.out_black)
    }
}

/// Lift / gamma / gain colour wheels: per-channel offsets in -1..=1, neutral 0.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ColorBalance {
    /// Raises (+) or lowers (-) the shadows of each channel.
    pub lift: [f32; 3],
    /// Brightens (+) or darkens (-) the mid-tones of each channel.
    pub gamma: [f32; 3],
    /// Scales the highlights of each channel by `1 + gain / 2`.
    pub gain: [f32; 3],
}

impl ColorBalance {
    pub fn is_neutral(&self) -> bool {
        *self == ColorBalance::default()
    }

    pub fn validate(&self) -> Result<(), FxError> {
        for (wheel, values) in [
            ("lift", self.lift),
            ("gamma", self.gamma),
            ("gain", self.gain),
        ] {
            for (channel, v) in ["r", "g", "b"].iter().zip(values) {
                check_range(
                    &format!("balance.{wheel}.{channel}"),
                    f64::from(v),
                    -1.0,
                    1.0,
                )?;
            }
        }
        Ok(())
    }

    fn map(&self, rgb: [f32; 3]) -> [f32; 3] {
        let mut out = rgb;
        for (c, v) in out.iter_mut().enumerate() {
            let gained = *v * (1.0 + 0.5 * self.gain[c]);
            let lifted = gained + 0.5 * self.lift[c] * (1.0 - gained);
            *v = clamp01(lifted).powf((-self.gamma[c]).exp2());
        }
        out
    }
}

/// How the numbers in a table are meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableColors {
    /// The values of a normal video file. For log footage these are the camera's log values.
    Normal,
    Hlg,
    Pq,
}

/// What a table expects and what it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LutColors {
    pub input: TableColors,
    pub output: TableColors,
}

/// A LUT applied at `intensity` (0 leaves the image alone, 1 is the full LUT).
#[derive(Debug, Clone, PartialEq)]
pub struct LutLayer {
    pub lut: Arc<Lut>,
    pub intensity: f32,
    pub interpolation: Interpolation,
    /// `None` for a table made for the values of the picture itself, whichever kind it is.
    pub colors: Option<LutColors>,
}

impl LutLayer {
    pub fn new(lut: Lut, intensity: f32) -> LutLayer {
        LutLayer {
            lut: Arc::new(lut),
            intensity,
            interpolation: Interpolation::default(),
            colors: None,
        }
    }

    /// The conversions this table needs in a picture that is `wide` (HDR) or not.
    fn conversion(&self, wide: bool) -> Option<LutColors> {
        let normal = LutColors {
            input: TableColors::Normal,
            output: TableColors::Normal,
        };
        self.colors.filter(|colors| wide || *colors != normal)
    }

    fn mapped(&self, rgb: [f32; 3], wide: bool) -> [f32; 3] {
        let sample = |rgb| self.lut.sample(rgb, self.interpolation);
        let Some(colors) = self.conversion(wide) else {
            return below_white(rgb, sample);
        };
        // In between: the light of an HDR project.
        let light = rgb.map(srgb_to_linear);
        let light = if wide {
            light
        } else {
            hdr::convert(&hdr::BT709_TO_BT2020, light)
        };
        let signal = match colors.input {
            TableColors::Normal => {
                hdr::convert(&hdr::BT2020_TO_BT709, light).map(|v| linear_to_srgb(v.max(0.0)))
            }
            TableColors::Hlg => hdr::hlg_from_light(light),
            TableColors::Pq => hdr::pq_from_light(light),
        };
        let light = match colors.output {
            TableColors::Normal => {
                let out = if colors.input == TableColors::Normal {
                    below_white(signal, sample)
                } else {
                    sample(signal)
                };
                if !wide {
                    return out;
                }
                let light = out.map(|v| srgb_to_linear(v.max(0.0)));
                hdr::convert(&hdr::BT709_TO_BT2020, light)
            }
            TableColors::Hlg => hdr::light_from_hlg(sample(signal).map(clamp01)),
            TableColors::Pq => hdr::light_from_pq(sample(signal).map(clamp01)),
        };
        let light = if wide {
            light
        } else {
            hdr::light_to_normal(light)
        };
        light.map(|v| linear_to_srgb(v.max(0.0)))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub adjustments: Adjustments,
    pub hsl: Hsl,
    pub curves: Curves,
    pub levels: Levels,
    pub balance: ColorBalance,
    pub lut: Option<LutLayer>,
}

#[derive(Clone, Copy)]
struct Pos {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

enum Stage {
    Levels(Levels),
    Exposure(f32),
    WhiteBalance([f32; 3]),
    Balance(ColorBalance),
    Tone {
        highlights: f32,
        shadows: f32,
        whites: f32,
        blacks: f32,
    },
    Brightness(f32),
    Contrast(f32),
    Hsl(Hsl),
    Hue([[f32; 3]; 3]),
    Saturation(f32),
    Vibrance(f32),
    Curves(Box<CompiledCurves>),
    Lut {
        layer: LutLayer,
        wide: bool,
    },
    Fade(f32),
    Vignette(f32),
    Grain {
        amount: f32,
        seed: u64,
    },
}

impl Stage {
    /// Results are limited to `ceiling`, the brightest value the picture can hold.
    fn run(&self, rgb: [f32; 3], pos: Pos, ceiling: f32) -> [f32; 3] {
        let out = match self {
            Stage::Levels(l) => below_white(rgb, |rgb| rgb.map(|v| l.map(v))),
            Stage::Exposure(gain) => rgb.map(|v| linear_to_srgb(srgb_to_linear(v) * gain)),
            Stage::WhiteBalance(g) => {
                let mut o = rgb;
                for (v, gain) in o.iter_mut().zip(g) {
                    *v = linear_to_srgb(srgb_to_linear(*v) * gain);
                }
                o
            }
            Stage::Balance(b) => below_white(rgb, |rgb| b.map(rgb)),
            Stage::Tone {
                highlights,
                shadows,
                whites,
                blacks,
            } => below_white(rgb, |rgb| {
                let l = luma(rgb);
                let shift = 0.35 * (shadows * (1.0 - l) * (1.0 - l) + highlights * l * l);
                let white_gain = 1.0 + 0.25 * whites;
                let black_point = -0.2 * blacks;
                rgb.map(|v| ((v + shift) * white_gain - black_point) / (1.0 - black_point))
            }),
            Stage::Brightness(b) => rgb.map(|v| v + b),
            Stage::Contrast(k) => rgb.map(|v| (v - 0.5) * k + 0.5),
            Stage::Hsl(h) => below_white(rgb, |rgb| h.apply(rgb)),
            Stage::Hue(m) => [
                m[0][0] * rgb[0] + m[0][1] * rgb[1] + m[0][2] * rgb[2],
                m[1][0] * rgb[0] + m[1][1] * rgb[1] + m[1][2] * rgb[2],
                m[2][0] * rgb[0] + m[2][1] * rgb[1] + m[2][2] * rgb[2],
            ],
            Stage::Saturation(f) => scale_chroma(rgb, *f),
            Stage::Vibrance(v) => below_white(rgb, |rgb| {
                let chroma = rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]);
                scale_chroma(rgb, 1.0 + v * (1.0 - chroma))
            }),
            Stage::Curves(c) => below_white(rgb, |rgb| c.apply(rgb)),
            Stage::Lut { layer, wide } => {
                let mapped = layer.mapped(rgb, *wide);
                let k = layer.intensity;
                [
                    rgb[0] + (mapped[0] - rgb[0]) * k,
                    rgb[1] + (mapped[1] - rgb[1]) * k,
                    rgb[2] + (mapped[2] - rgb[2]) * k,
                ]
            }
            Stage::Fade(f) => rgb.map(|v| f * 0.25 + v * (1.0 - f * 0.25)),
            Stage::Vignette(a) => {
                let dx = (pos.x + 0.5 - pos.w * 0.5) / (pos.w * 0.5);
                let dy = (pos.y + 0.5 - pos.h * 0.5) / (pos.h * 0.5);
                let d = (dx * dx + dy * dy).sqrt() * std::f32::consts::FRAC_1_SQRT_2;
                let factor = 1.0 - a * smoothstep(0.3, 1.0, d);
                rgb.map(|v| v * factor)
            }
            Stage::Grain { amount, seed } => {
                let n = noise(*seed, pos.x as u32, pos.y as u32, 0) * amount * 0.25;
                rgb.map(|v| v + n)
            }
        };
        out.map(|v| v.clamp(0.0, ceiling))
    }
}

/// Runs a stage that is only defined up to white. Brighter colours are scaled into its range and
/// the result is scaled back, so highlights take the look of white instead of being cut off.
fn below_white(rgb: [f32; 3], stage: impl Fn([f32; 3]) -> [f32; 3]) -> [f32; 3] {
    let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
    if brightest <= 1.0 {
        return stage(rgb);
    }
    stage(rgb.map(|v| v / brightest)).map(|v| v * brightest)
}

fn scale_chroma(rgb: [f32; 3], factor: f32) -> [f32; 3] {
    let l = luma(rgb);
    rgb.map(|v| l + (v - l) * factor)
}

fn hue_matrix(degrees: f32) -> [[f32; 3]; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    [
        [
            0.213 + c * 0.787 - s * 0.213,
            0.715 - c * 0.715 - s * 0.715,
            0.072 - c * 0.072 + s * 0.928,
        ],
        [
            0.213 - c * 0.213 + s * 0.143,
            0.715 + c * 0.285 + s * 0.140,
            0.072 - c * 0.072 - s * 0.283,
        ],
        [
            0.213 - c * 0.213 - s * 0.787,
            0.715 - c * 0.715 + s * 0.715,
            0.072 + c * 0.928 + s * 0.072,
        ],
    ]
}

impl Look {
    pub fn is_neutral(&self) -> bool {
        self.adjustments.is_neutral()
            && self.hsl.is_neutral()
            && self.curves.is_identity()
            && self.levels.is_neutral()
            && self.balance.is_neutral()
            && self.lut.as_ref().is_none_or(|l| l.intensity == 0.0)
    }

    pub fn validate(&self) -> Result<(), FxError> {
        self.adjustments.validate()?;
        self.hsl.validate()?;
        self.levels.validate()?;
        self.balance.validate()?;
        if let Some(layer) = &self.lut {
            check_range("lut.intensity", f64::from(layer.intensity), 0.0, 1.0)?;
        }
        Ok(())
    }

    fn stages(&self, wide: bool) -> Vec<Stage> {
        let a = &self.adjustments;
        let mut s = Vec::new();
        if !self.levels.is_neutral() {
            s.push(Stage::Levels(self.levels));
        }
        if a.exposure != 0.0 {
            s.push(Stage::Exposure(a.exposure.exp2()));
        }
        if a.temperature != 0.0 || a.tint != 0.0 {
            let (t, g) = (a.temperature, a.tint);
            s.push(Stage::WhiteBalance([
                (0.5 * t + 0.125 * g).exp2(),
                (-0.25 * g).exp2(),
                (-0.5 * t + 0.125 * g).exp2(),
            ]));
        }
        if !self.balance.is_neutral() {
            s.push(Stage::Balance(self.balance));
        }
        if a.highlights != 0.0 || a.shadows != 0.0 || a.whites != 0.0 || a.blacks != 0.0 {
            s.push(Stage::Tone {
                highlights: a.highlights,
                shadows: a.shadows,
                whites: a.whites,
                blacks: a.blacks,
            });
        }
        if a.brightness != 0.0 {
            s.push(Stage::Brightness(a.brightness));
        }
        if a.contrast != 0.0 {
            let k = if a.contrast < 0.0 {
                1.0 + a.contrast
            } else {
                1.0 + 3.0 * a.contrast
            };
            s.push(Stage::Contrast(k));
        }
        if !self.hsl.is_neutral() {
            s.push(Stage::Hsl(self.hsl));
        }
        if a.hue != 0.0 {
            s.push(Stage::Hue(hue_matrix(a.hue)));
        }
        if a.saturation != 0.0 {
            s.push(Stage::Saturation(1.0 + a.saturation));
        }
        if a.vibrance != 0.0 {
            s.push(Stage::Vibrance(a.vibrance));
        }
        if !self.curves.is_identity() {
            s.push(Stage::Curves(Box::new(self.curves.compile())));
        }
        if let Some(layer) = self.lut.as_ref().filter(|l| l.intensity != 0.0) {
            s.push(Stage::Lut {
                layer: layer.clone(),
                wide,
            });
        }
        if a.fade != 0.0 {
            s.push(Stage::Fade(a.fade));
        }
        if a.vignette != 0.0 {
            s.push(Stage::Vignette(a.vignette));
        }
        if a.grain != 0.0 {
            s.push(Stage::Grain {
                amount: a.grain,
                seed: a.grain_seed,
            });
        }
        s
    }

    /// Validates, then grades `frame`; alpha is untouched.
    pub fn apply<S: Sample>(&self, frame: &Raster<S>) -> Result<Raster<S>, FxError> {
        self.validate()?;
        if self.is_neutral() {
            return Ok(frame.clone());
        }
        // Only the samples of HDR pictures go above white, and only their colours are BT.2020.
        let stages = self.stages(S::CEILING > 1.0);
        let (w, h) = (frame.width() as f32, frame.height() as f32);
        let graded = if stages.is_empty() {
            frame.clone()
        } else {
            map_pixels(frame, |x, y, px| {
                let pos = Pos {
                    x: x as f32,
                    y: y as f32,
                    w,
                    h,
                };
                let mut rgb = [px[0].unit(), px[1].unit(), px[2].unit()];
                for stage in &stages {
                    rgb = stage.run(rgb, pos, S::CEILING);
                }
                [
                    S::from_unit(rgb[0]),
                    S::from_unit(rgb[1]),
                    S::from_unit(rgb[2]),
                    px[3],
                ]
            })?
        };
        if self.adjustments.sharpen == 0.0 {
            Ok(graded)
        } else {
            unsharp(&graded, self.adjustments.sharpen * 2.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curves::Curve;
    use reframe_frame::Frame;

    fn test_image() -> Frame {
        let mut data = Vec::new();
        for i in 0..256u32 {
            let (x, y) = (i % 16, i / 16);
            data.extend_from_slice(&[
                (x * 17) as u8,
                (y * 17) as u8,
                ((x * 7 + y * 11) % 256) as u8,
                255 - (i / 2) as u8,
            ]);
        }
        Frame::from_rgba(16, 16, data).unwrap()
    }

    fn adj(f: impl FnOnce(&mut Adjustments)) -> Look {
        let mut a = Adjustments::default();
        f(&mut a);
        Look {
            adjustments: a,
            ..Look::default()
        }
    }

    fn px(look: &Look, rgb: [u8; 3]) -> [u8; 3] {
        let f = Frame::filled(1, 1, [rgb[0], rgb[1], rgb[2], 255]).unwrap();
        let p = look.apply(&f).unwrap().pixel(0, 0).unwrap();
        [p[0], p[1], p[2]]
    }

    #[test]
    fn neutral_look_is_bit_exact_identity() {
        let f = test_image();
        let look = Look::default();
        assert!(look.is_neutral());
        assert_eq!(look.apply(&f).unwrap(), f);
        let with_zero_lut = Look {
            lut: Some(LutLayer::new(Lut::identity_3d(2).unwrap(), 0.0)),
            ..Look::default()
        };
        assert!(with_zero_lut.is_neutral());
        assert_eq!(with_zero_lut.apply(&f).unwrap(), f);
        let seeded = adj(|a| a.grain_seed = 99);
        assert_eq!(seeded.apply(&f).unwrap(), f);
    }

    #[test]
    fn every_slider_changes_the_image_and_keeps_alpha() {
        let f = test_image();
        for p in &crate::adjust::ADJUSTMENT_PARAMS {
            for target in [p.min, p.max] {
                if target == p.neutral {
                    continue;
                }
                let look = adj(|a| a.set(p.name, target).unwrap());
                let out = look.apply(&f).unwrap();
                assert_ne!(out, f, "{} = {target}", p.name);
                assert!(
                    out.data()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(f.data().as_chunks::<4>().0.iter())
                        .all(|(a, b)| a[3] == b[3]),
                    "{} alters alpha",
                    p.name
                );
            }
        }
    }

    #[test]
    fn saturation_minus_one_is_rec709_luma() {
        let look = adj(|a| a.saturation = -1.0);
        for rgb in [
            [255u8, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [200, 100, 50],
            [10, 220, 130],
        ] {
            let out = px(&look, rgb);
            let l = (0.2126 * f32::from(rgb[0])
                + 0.7152 * f32::from(rgb[1])
                + 0.0722 * f32::from(rgb[2]))
            .round();
            for c in out {
                assert!(
                    (f32::from(c) - l).abs() <= 1.0,
                    "{rgb:?} -> {out:?}, luma {l}"
                );
            }
        }
    }

    #[test]
    fn saturation_plus_one_doubles_chroma() {
        let out = px(&adj(|a| a.saturation = 1.0), [150, 100, 100]);
        let l = 0.2126 * 150.0 + 0.7152 * 100.0 + 0.0722 * 100.0;
        assert!((f32::from(out[0]) - (l + (150.0 - l) * 2.0)).abs() <= 1.0);
    }

    #[test]
    fn exposure_plus_one_stop_doubles_linear_light() {
        let look = adj(|a| a.exposure = 1.0);
        for v in [10u8, 40, 90, 120] {
            let out = px(&look, [v, v, v])[0];
            let before = srgb_to_linear(v.unit());
            let after = srgb_to_linear(out.unit());
            assert!(
                (after - 2.0 * before).abs() < 0.004,
                "{v}: {before} -> {after}"
            );
        }
        assert_eq!(px(&look, [200, 200, 200]), [255, 255, 255]);
        let down = px(&adj(|a| a.exposure = -1.0), [200, 200, 200])[0];
        let (b, a) = (srgb_to_linear(200.unit()), srgb_to_linear(down.unit()));
        assert!((a - 0.5 * b).abs() < 0.004);
        assert_eq!(px(&look, [0, 0, 0]), [0, 0, 0]);
    }

    #[test]
    fn brightness_contrast_math() {
        assert_eq!(px(&adj(|a| a.brightness = 0.2), [100, 100, 100])[0], 151);
        assert_eq!(px(&adj(|a| a.brightness = -1.0), [100, 100, 100])[0], 0);
        assert_eq!(
            px(&adj(|a| a.contrast = -1.0), [10, 200, 90]),
            [128, 128, 128]
        );
        let up = px(&adj(|a| a.contrast = 0.2), [153, 51, 128]);
        assert_eq!(up[0], 168);
        assert_eq!(up[1], 5);
        assert_eq!(px(&adj(|a| a.contrast = 0.2), [128, 128, 128])[0], 128);
    }

    #[test]
    fn temperature_warms_and_tint_shifts_green_magenta() {
        let warm = px(&adj(|a| a.temperature = 1.0), [128, 128, 128]);
        assert!(warm[0] > 128 && warm[2] < 128);
        let cool = px(&adj(|a| a.temperature = -1.0), [128, 128, 128]);
        assert!(cool[0] < 128 && cool[2] > 128);
        let magenta = px(&adj(|a| a.tint = 1.0), [128, 128, 128]);
        assert!(magenta[1] < 128 && magenta[0] > 128);
        let green = px(&adj(|a| a.tint = -1.0), [128, 128, 128]);
        assert!(green[1] > 128);
    }

    #[test]
    fn tonal_sliders_target_their_range() {
        let sh = adj(|a| a.shadows = 1.0);
        assert!(px(&sh, [30, 30, 30])[0] > 60);
        assert!(px(&sh, [250, 250, 250])[0] >= 250);
        let hl = adj(|a| a.highlights = -1.0);
        assert!(px(&hl, [230, 230, 230])[0] < 200);
        assert!(px(&hl, [20, 20, 20])[0] >= 19);
        let wh = adj(|a| a.whites = 1.0);
        assert!(px(&wh, [200, 200, 200])[0] > 200);
        let bl = adj(|a| a.blacks = 1.0);
        assert!(px(&bl, [0, 0, 0])[0] > 30);
        assert_eq!(px(&bl, [255, 255, 255])[0], 255);
        let crush = adj(|a| a.blacks = -1.0);
        assert_eq!(px(&crush, [20, 20, 20])[0], 0);
    }

    #[test]
    fn hue_rotation_cycles_primaries() {
        let out = px(&adj(|a| a.hue = 120.0), [255, 0, 0]);
        assert!(out[1] > out[0] && out[1] > out[2], "{out:?}");
        let full = px(&adj(|a| a.hue = 180.0), [128, 128, 128]);
        assert!(full.iter().all(|&c| c.abs_diff(128) <= 1));
    }

    #[test]
    fn vibrance_boosts_muted_more_than_vivid() {
        let look = adj(|a| a.vibrance = 1.0);
        let muted_in = [140u8, 120, 120];
        let vivid_in = [255u8, 0, 0];
        let muted = px(&look, muted_in);
        let vivid = px(&look, vivid_in);
        let gain = |i: [u8; 3], o: [u8; 3]| {
            let c = |v: [u8; 3]| {
                i32::from(v.into_iter().max().unwrap()) - i32::from(v.into_iter().min().unwrap())
            };
            let before = c(i);
            let after = c(o);
            f64::from(after) / f64::from(before)
        };
        assert!(gain(muted_in, muted) > gain(vivid_in, vivid));
    }

    #[test]
    fn fade_lifts_black_vignette_darkens_corners_grain_is_seeded() {
        assert_eq!(px(&adj(|a| a.fade = 1.0), [0, 0, 0])[0], 64);
        let f = Frame::filled(33, 33, [200, 200, 200, 255]).unwrap();
        let v = adj(|a| a.vignette = 1.0).apply(&f).unwrap();
        assert_eq!(v.pixel(16, 16).unwrap()[0], 200);
        assert!(v.pixel(0, 0).unwrap()[0] < 100);
        let bright = adj(|a| a.vignette = -1.0)
            .apply(&Frame::filled(33, 33, [100, 100, 100, 255]).unwrap())
            .unwrap();
        assert!(bright.pixel(0, 0).unwrap()[0] > 100);
        let g = |seed| {
            adj(|a| {
                a.grain = 0.5;
                a.grain_seed = seed
            })
            .apply(&f)
            .unwrap()
        };
        assert_eq!(g(1), g(1));
        assert_ne!(g(1), g(2));
        let out = g(1);
        let vals: std::collections::BTreeSet<u8> =
            out.data().as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        assert!(vals.len() > 10);
        assert!(
            out.data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2])
        );
    }

    #[test]
    fn sharpen_slider_adds_local_contrast() {
        let mut f = Frame::filled(8, 8, [100, 100, 100, 255]).unwrap();
        for y in 0..8 {
            for x in 4..8 {
                f.set_pixel(x, y, [160, 160, 160, 255]);
            }
        }
        let out = adj(|a| a.sharpen = 1.0).apply(&f).unwrap();
        assert!(out.pixel(3, 4).unwrap()[0] < 100);
        assert!(out.pixel(4, 4).unwrap()[0] > 160);
    }

    #[test]
    fn levels_math() {
        let l = Levels {
            in_black: 0.2,
            in_white: 0.8,
            ..Levels::default()
        };
        let look = Look {
            levels: l,
            ..Look::default()
        };
        assert_eq!(px(&look, [51, 51, 51])[0], 0);
        assert_eq!(px(&look, [204, 204, 204])[0], 255);
        assert_eq!(px(&look, [128, 128, 128])[0], 128);
        let gamma = Look {
            levels: Levels {
                gamma: 2.0,
                ..Levels::default()
            },
            ..Look::default()
        };
        assert_eq!(
            px(&gamma, [64, 64, 64])[0],
            (255.0 * (64.0f32 / 255.0).sqrt()).round() as u8
        );
        let inverted = Look {
            levels: Levels {
                out_black: 1.0,
                out_white: 0.0,
                ..Levels::default()
            },
            ..Look::default()
        };
        assert_eq!(px(&inverted, [10, 10, 10])[0], 245);
        assert!(!l.is_neutral());
    }

    #[test]
    fn colour_balance_wheels() {
        let gain = Look {
            balance: ColorBalance {
                gain: [1.0, 0.0, -1.0],
                ..ColorBalance::default()
            },
            ..Look::default()
        };
        assert_eq!(px(&gain, [100, 100, 100]), [150, 100, 50]);
        let lift = Look {
            balance: ColorBalance {
                lift: [1.0, 0.0, 0.0],
                ..ColorBalance::default()
            },
            ..Look::default()
        };
        let o = px(&lift, [0, 0, 0]);
        assert_eq!(o, [128, 0, 0]);
        assert_eq!(px(&lift, [255, 255, 255]), [255, 255, 255]);
        let gamma = Look {
            balance: ColorBalance {
                gamma: [1.0, 0.0, -1.0],
                ..ColorBalance::default()
            },
            ..Look::default()
        };
        let o = px(&gamma, [128, 128, 128]);
        assert!(o[0] > 128 && o[1] == 128 && o[2] < 128);
        assert!(!gamma.balance.is_neutral());
    }

    fn table(input: TableColors, output: TableColors, f: fn([f32; 3]) -> [f32; 3]) -> Look {
        let mut layer = LutLayer::new(Lut::from_fn_3d(33, f).unwrap(), 1.0);
        layer.colors = Some(LutColors { input, output });
        Look {
            lut: Some(layer),
            ..Look::default()
        }
    }

    fn close(a: &[f32], b: &[f32], tolerance: f32) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= tolerance)
    }

    #[test]
    fn a_table_for_normal_video_gives_the_same_in_an_hdr_project() {
        // A curve and a mix of channels, as in the tables for camera log.
        let camera = |[r, g, b]: [f32; 3]| [r * r, 0.8 * g * g + 0.2 * r, b.sqrt()];
        let look = table(TableColors::Normal, TableColors::Normal, camera);
        let normal = test_image();
        let expected = look.apply(&normal).unwrap().to_hdr().unwrap();
        let hdr = look.apply(&normal.to_hdr().unwrap()).unwrap();
        let pixels = expected.data().as_chunks::<4>().0.iter();
        for (a, b) in pixels.zip(hdr.data().as_chunks::<4>().0) {
            let (a, b) = (a.map(Sample::unit), b.map(Sample::unit));
            assert!(close(&a, &b, 0.012), "{a:?} {b:?}");
        }
        let mut undeclared = look.clone();
        undeclared.lut.as_mut().unwrap().colors = None;
        assert_eq!(look.apply(&normal), undeclared.apply(&normal));
    }

    #[test]
    fn tables_get_and_give_the_signal_they_are_made_for() {
        let bright = |light: [f32; 3]| {
            let [r, g, b] = light.map(reframe_frame::Bright::from_linear);
            Raster::from_rgba(1, 1, vec![r, g, b, Sample::FULL]).unwrap()
        };
        let light_of = |picture: &Raster<reframe_frame::Bright>| {
            let px = picture.pixel(0, 0).unwrap();
            [px[0], px[1], px[2]].map(Sample::to_linear)
        };
        let same = |rgb| rgb;
        let light = [3.5, 1.0, 0.2];
        for colors in [TableColors::Hlg, TableColors::Pq] {
            let after = light_of(&table(colors, colors, same).apply(&bright(light)).unwrap());
            assert!(close(&after, &light, 0.05), "{colors:?}: {after:?}");
        }
        // 1,000 nits are the end of the HLG signal, and that becomes the white of normal video.
        let peak = [1000.0 / 203.0; 3];
        let look = table(TableColors::Hlg, TableColors::Normal, same);
        assert!(close(
            &light_of(&look.apply(&bright(peak)).unwrap()),
            &[1.0; 3],
            0.02
        ));
        // White of a normal project is 75% HLG.
        let white = Frame::from_rgba(1, 1, vec![255; 4]).unwrap();
        let [r, g, b, a] = look.apply(&white).unwrap().pixel(0, 0).unwrap();
        assert!(
            (190..=193).contains(&r) && r == g && g == b && a == 255,
            "{r} {g} {b}"
        );
    }

    #[test]
    fn curves_hsl_and_lut_stages_run() {
        let inv = Curve::new(&[(0.0, 1.0), (1.0, 0.0)]).unwrap();
        let look = Look {
            curves: Curves {
                master: inv,
                ..Curves::default()
            },
            ..Look::default()
        };
        let o = px(&look, [0, 100, 255]);
        assert_eq!(o[0], 255);
        assert_eq!(o[2], 0);
        assert!(o[1].abs_diff(155) <= 1);

        let mut hsl = Hsl::default();
        hsl.bands[0].saturation = -1.0;
        let g = px(
            &Look {
                hsl,
                ..Look::default()
            },
            [255, 0, 0],
        );
        assert!(g[0].abs_diff(g[1]) <= 1);

        let lut = Lut::from_fn_3d(2, |[r, g, b]| [1.0 - r, 1.0 - g, 1.0 - b]).unwrap();
        let full = Look {
            lut: Some(LutLayer::new(lut.clone(), 1.0)),
            ..Look::default()
        };
        assert_eq!(px(&full, [255, 0, 100]), [0, 255, 155]);
        let half = Look {
            lut: Some(LutLayer::new(lut, 0.5)),
            ..Look::default()
        };
        assert!(px(&half, [255, 0, 0]).iter().all(|&c| c.abs_diff(128) <= 1));
    }

    #[test]
    fn identity_lut_layer_is_near_identity_on_an_image() {
        let f = test_image();
        for mode in [Interpolation::Trilinear, Interpolation::Tetrahedral] {
            let mut layer = LutLayer::new(Lut::identity_3d(17).unwrap(), 1.0);
            layer.interpolation = mode;
            let out = Look {
                lut: Some(layer),
                ..Look::default()
            }
            .apply(&f)
            .unwrap();
            for (a, b) in out.data().iter().zip(f.data()) {
                assert!(a.abs_diff(*b) <= 1);
            }
        }
    }

    #[test]
    fn validation_rejects_bad_values() {
        let f = Frame::filled(1, 1, [0; 4]).unwrap();
        let mut looks = vec![
            adj(|a| a.exposure = 9.0),
            Look {
                levels: Levels {
                    in_black: 0.9,
                    in_white: 0.5,
                    ..Levels::default()
                },
                ..Look::default()
            },
            Look {
                levels: Levels {
                    gamma: 0.0,
                    ..Levels::default()
                },
                ..Look::default()
            },
            Look {
                balance: ColorBalance {
                    gain: [2.0, 0.0, 0.0],
                    ..ColorBalance::default()
                },
                ..Look::default()
            },
            Look {
                lut: Some(LutLayer::new(Lut::identity_3d(2).unwrap(), 1.5)),
                ..Look::default()
            },
        ];
        let mut hsl = Hsl::default();
        hsl.bands[0].hue = 999.0;
        looks.push(Look {
            hsl,
            ..Look::default()
        });
        for look in looks {
            assert!(look.apply(&f).is_err());
        }
    }

    #[test]
    fn output_is_independent_of_thread_count() {
        let f = test_image();
        let look = Look {
            adjustments: Adjustments {
                contrast: 0.3,
                grain: 0.4,
                grain_seed: 5,
                vignette: 0.5,
                sharpen: 0.5,
                ..Adjustments::default()
            },
            ..Look::default()
        };
        let run = |n| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .unwrap()
                .install(|| look.apply(&f).unwrap())
        };
        assert_eq!(run(1), run(3));
    }

    proptest::proptest! {
        #[test]
        fn any_in_range_adjustments_never_panic(
            vals in proptest::collection::vec(-1.0f32..=1.0, 16),
            rgb in proptest::array::uniform4(0u8..=255),
        ) {
            let mut a = Adjustments::default();
            for (p, v) in crate::adjust::ADJUSTMENT_PARAMS.iter().zip(&vals) {
                let scaled = if p.min < 0.0 { v * p.max } else { v.abs() * p.max };
                a.set(p.name, scaled).unwrap();
            }
            let f = Frame::from_rgba(1, 1, rgb.to_vec()).unwrap();
            let out = Look { adjustments: a, ..Look::default() }.apply(&f).unwrap();
            proptest::prop_assert_eq!(out.pixel(0, 0).unwrap()[3], rgb[3]);
        }
    }
}
