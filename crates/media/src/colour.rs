//! Colours of decoded video, from the labels of its stream to the colours of a project. Every decode
//! path that produces pixels for the app, the render graph, exports, proxies and analysis uses this.

use rayon::prelude::*;
use reframe_frame::hdr::{
    BT709_TO_BT2020, BT2020_TO_BT709, DISPLAY_P3_TO_BT709, DISPLAY_P3_TO_BT2020, HDR_WHITE_NITS,
    HLG_PEAK_NITS, IDENTITY, LUMA_BT709, LUMA_BT2020, LUMA_DISPLAY_P3, Matrix, PQ_PEAK_NITS,
    RollOff, SDR_WHITE_NITS, dot, hlg_inverse_oetf, hlg_system_gamma, pq_eotf,
};
use reframe_frame::{
    Bright, DeepFrame, Fine, HdrFrame, Raster, Sample, linear_to_srgb, srgb_to_linear,
};

use crate::error::{MediaError, Result};
use crate::ffi::sys;
use crate::types::{ColourInfo, ColourMatrix, ColourPrimaries, ColourRange, ColourTransfer};

/// Entries in the transfer and sRGB lookup tables.
const LUT_SIZE: usize = 4096;
/// Bytes per pixel of the `RGB48LE` frame the decoder hands over.
const RGB48_PIXEL: usize = 6;

/// A conversion of one stream to normal pictures, built once when the decoder opens.
pub(crate) struct Conversion {
    decode: Box<[f32]>,
    encode: Box<[u8]>,
    tone: Tone,
    output_scale: f32,
    weights: [f32; 3],
    gamut: Matrix,
    colorspace: i32,
    full_range: bool,
}

enum Tone {
    Sdr,
    Hlg { gamma: f32 },
    Pq(Option<RollOff>),
}

impl Conversion {
    /// The conversion for a stream, or `None` when the stream is plain SDR (BT.709 primaries
    /// and transfer) and keeps the legacy YUV-to-RGBA path. Also `None` when a tag is
    /// unknown or the matrix is not resolved, since the matrix cannot be chosen then.
    pub(crate) fn new(colour: &ColourInfo) -> Option<Conversion> {
        if !colour.needs_conversion() {
            return None;
        }
        let (weights, gamut) = primaries_terms(colour.primaries)?;
        let (tone, eotf, output_scale): (Tone, fn(f32) -> f32, f32) = match colour.transfer {
            ColourTransfer::Pq => (
                Tone::Pq(RollOff::new(colour.peak_nits() as f32)),
                pq_eotf,
                PQ_PEAK_NITS / SDR_WHITE_NITS,
            ),
            ColourTransfer::Hlg => (
                Tone::Hlg {
                    gamma: hlg_system_gamma(SDR_WHITE_NITS),
                },
                hlg_inverse_oetf,
                1.0,
            ),
            ColourTransfer::Srgb => (Tone::Sdr, srgb_to_linear, 1.0),
            ColourTransfer::Bt709 => (Tone::Sdr, bt709_eotf, 1.0),
            ColourTransfer::Other => return None,
        };
        let colorspace = match colour.matrix {
            ColourMatrix::Bt709 => sys::AVCOL_SPC_BT709 as i32,
            ColourMatrix::Bt601 => sys::AVCOL_SPC_SMPTE170M as i32,
            ColourMatrix::Bt2020Ncl => sys::AVCOL_SPC_BT2020_NCL as i32,
            ColourMatrix::Rgb => sys::AVCOL_SPC_RGB as i32,
            ColourMatrix::Unspecified | ColourMatrix::Other => return None,
        };
        Some(Conversion {
            decode: decode_table(eotf),
            encode: encode_table(),
            tone,
            output_scale,
            weights,
            gamut,
            colorspace,
            full_range: colour.range == ColourRange::Full,
        })
    }

    /// The `AVColorSpace` the decoder tags the source frame with, so `libswscale` uses this matrix.
    pub(crate) fn colorspace(&self) -> i32 {
        self.colorspace
    }

    pub(crate) fn full_range(&self) -> bool {
        self.full_range
    }

    /// Converts `height` rows of `RGB48LE` pixels (`width` per row, `stride` bytes apart).
    pub(crate) fn convert<S: Sample>(
        &self,
        src: &[u8],
        stride: usize,
        width: u32,
        height: u32,
        store: impl Fn(&Conversion, f32) -> S + Sync,
    ) -> Result<Raster<S>> {
        map_rgb48(src, stride, width, height, |code| {
            let light = self.light(code);
            [
                store(self, light[0]),
                store(self, light[1]),
                store(self, light[2]),
            ]
        })
    }

    /// Linear light, 0 to 1, as a byte.
    pub(crate) fn byte(&self, light: f32) -> u8 {
        self.encode[(light * (LUT_SIZE - 1) as f32 + 0.5) as usize]
    }

    /// The linear BT.709 light of a decoded pixel, within what a normal screen shows.
    fn light(&self, code: [u16; 3]) -> [f32; 3] {
        let mut lin = code.map(|code| self.decode[usize::from(code >> 4)]);
        self.tone_map(&mut lin);
        reframe_frame::hdr::convert(&self.gamut, lin).map(|value| value.clamp(0.0, 1.0))
    }

    fn tone_map(&self, lin: &mut [f32; 3]) {
        let luma = dot(&self.weights, lin);
        let gain = match &self.tone {
            Tone::Sdr => 1.0,
            Tone::Hlg { gamma } if luma > 0.0 => luma.powf(gamma - 1.0),
            Tone::Hlg { .. } => 1.0,
            Tone::Pq(Some(roll_off)) if luma > 0.0 => roll_off.gain(luma),
            Tone::Pq(_) => 1.0,
        };
        let scale = gain * self.output_scale;
        for value in lin.iter_mut() {
            *value *= scale;
        }
    }
}

/// A conversion of one stream to the pictures of an HDR project: BT.2020 light with the white of text
/// at 1.0. Nothing is rolled off.
pub(crate) struct HdrConversion {
    /// Light for every code.
    decode: Box<[f32]>,
    /// HLG stores the light of the scene. Its look on a screen depends on the brightness.
    scene_gamma: Option<f32>,
    scale: f32,
    weights: [f32; 3],
    gamut: Matrix,
}

impl HdrConversion {
    pub(crate) fn new(colour: &ColourInfo, white: f32) -> HdrConversion {
        // A stream without usable labels is shown like a normal one, as in a normal project.
        let (primaries, transfer) = if colour.needs_conversion() {
            (colour.primaries, colour.transfer)
        } else {
            (ColourPrimaries::Bt709, ColourTransfer::Srgb)
        };
        let (weights, gamut) = match primaries {
            ColourPrimaries::Bt2020 => (LUMA_BT2020, IDENTITY),
            ColourPrimaries::DisplayP3 => (LUMA_DISPLAY_P3, DISPLAY_P3_TO_BT2020),
            ColourPrimaries::Bt709 | ColourPrimaries::Other => (LUMA_BT709, BT709_TO_BT2020),
        };
        let (eotf, scene_gamma, scale): (fn(f32) -> f32, _, _) = match transfer {
            ColourTransfer::Pq => (pq_eotf, None, PQ_PEAK_NITS / HDR_WHITE_NITS),
            ColourTransfer::Hlg => (
                hlg_inverse_oetf,
                Some(hlg_system_gamma(HLG_PEAK_NITS)),
                HLG_PEAK_NITS / HDR_WHITE_NITS,
            ),
            ColourTransfer::Bt709 => (bt709_eotf, None, 1.0),
            ColourTransfer::Srgb | ColourTransfer::Other => (srgb_to_linear, None, 1.0),
        };
        HdrConversion {
            decode: (0..=u16::MAX)
                .map(|code| eotf((f32::from(code) / white).min(1.0)))
                .collect(),
            scene_gamma,
            scale,
            weights,
            gamut,
        }
    }

    pub(crate) fn convert(
        &self,
        src: &[u8],
        stride: usize,
        width: u32,
        height: u32,
    ) -> Result<HdrFrame> {
        map_rgb48(src, stride, width, height, |code| {
            let light = code.map(|code| self.decode[usize::from(code)]);
            let gain = match self.scene_gamma {
                Some(gamma) => dot(&self.weights, &light).max(1e-6).powf(gamma - 1.0),
                None => 1.0,
            } * self.scale;
            let light = light.map(|value| value * gain);
            reframe_frame::hdr::convert(&self.gamut, light).map(Bright::from_linear)
        })
    }
}

/// The code `libswscale` writes for white in `RGB48LE`. It puts the bits of a sample at the top and
/// leaves the rest empty, so white is a little under 65,535, by an amount that depends on the video.
pub(crate) fn white_code(range: ColourRange, bit_depth: u8) -> f32 {
    let depth = match range {
        // Stretched to the full range on the scale of 8 bits, whatever the depth.
        ColourRange::Limited => 8,
        ColourRange::Full => u32::from(bit_depth).clamp(8, 16),
    };
    (((1u32 << depth) - 1) << (16 - depth)) as f32
}

/// A plain normal stream in fine samples: its signal is used as it is, like bytes are.
pub(crate) fn fine_signal(
    src: &[u8],
    stride: usize,
    width: u32,
    height: u32,
    white: f32,
) -> Result<DeepFrame> {
    map_rgb48(src, stride, width, height, |code| {
        code.map(|code| Fine::from_unit(f32::from(code) / white))
    })
}

/// Opaque pixels from rows of `RGB48LE` that lie `stride` bytes apart.
fn map_rgb48<S: Sample>(
    src: &[u8],
    stride: usize,
    width: u32,
    height: u32,
    pixel: impl Fn([u16; 3]) -> [S; 3] + Sync,
) -> Result<Raster<S>> {
    let (w, h) = (width as usize, height as usize);
    let row = w * RGB48_PIXEL;
    if w == 0 || h == 0 || stride < row || src.len() < stride * h {
        return Err(MediaError::InvalidArgument(
            "the decoded picture has no pixels".to_owned(),
        ));
    }
    let mut out = vec![S::default(); w * h * 4];
    out.par_chunks_mut(w * 4)
        .zip(src.par_chunks(stride))
        .for_each(|(out, line)| {
            let pixels = line[..row].as_chunks::<RGB48_PIXEL>().0;
            for (out, from) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                let code = |at: usize| u16::from_le_bytes([from[at], from[at + 1]]);
                let [r, g, b] = pixel([code(0), code(2), code(4)]);
                *out = [r, g, b, S::FULL];
            }
        });
    Ok(Raster::from_rgba(width, height, out)?)
}

fn primaries_terms(primaries: ColourPrimaries) -> Option<([f32; 3], Matrix)> {
    match primaries {
        ColourPrimaries::Bt709 => Some((LUMA_BT709, IDENTITY)),
        ColourPrimaries::Bt2020 => Some((LUMA_BT2020, BT2020_TO_BT709)),
        ColourPrimaries::DisplayP3 => Some((LUMA_DISPLAY_P3, DISPLAY_P3_TO_BT709)),
        ColourPrimaries::Other => None,
    }
}

fn bt709_eotf(value: f32) -> f32 {
    if value < 0.081 {
        value / 4.5
    } else {
        ((value + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

/// Signal to linear light for each 4096th of the 16-bit code range (bucket centres).
fn decode_table(eotf: fn(f32) -> f32) -> Box<[f32]> {
    (0..LUT_SIZE)
        .map(|index| eotf((16.0 * index as f32 + 7.5) / 65535.0))
        .collect()
}

/// Linear light (0..=1, index / 4095) to 8-bit sRGB.
fn encode_table() -> Box<[u8]> {
    (0..LUT_SIZE)
        .map(|index| {
            let linear = index as f32 / (LUT_SIZE - 1) as f32;
            (linear_to_srgb(linear) * 255.0).round() as u8
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colour(
        transfer: ColourTransfer,
        primaries: ColourPrimaries,
        matrix: ColourMatrix,
        range: ColourRange,
    ) -> ColourInfo {
        ColourInfo {
            primaries,
            transfer,
            matrix,
            range,
            dolby_vision: None,
            max_cll_nits: None,
            mastering_max_nits: None,
        }
    }

    fn hlg_bt2020() -> ColourInfo {
        colour(
            ColourTransfer::Hlg,
            ColourPrimaries::Bt2020,
            ColourMatrix::Bt2020Ncl,
            ColourRange::Limited,
        )
    }

    fn grey(value: f32) -> [u16; 3] {
        [(value * 65535.0).round() as u16; 3]
    }

    fn pixel_bytes(pixel: [u16; 3]) -> [u8; 6] {
        let [r, g, b] = pixel.map(u16::to_le_bytes);
        [r[0], r[1], g[0], g[1], b[0], b[1]]
    }

    fn convert_pixels(conv: &Conversion, pixels: &[[u16; 3]]) -> Vec<[u8; 4]> {
        let row: Vec<u8> = pixels.iter().flat_map(|p| pixel_bytes(*p)).collect();
        let frame = conv
            .convert(&row, row.len(), pixels.len() as u32, 1, Conversion::byte)
            .unwrap();
        frame.data().as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn hlg_greys_match_apple_within_one_level() {
        let conv = Conversion::new(&hlg_bt2020()).unwrap();
        let out = convert_pixels(&conv, &[grey(0.5), grey(0.75), grey(1.0)]);
        assert!((97..=99).contains(&out[0][0]), "50% grey: {}", out[0][0]);
        assert!((153..=155).contains(&out[1][0]), "75% grey: {}", out[1][0]);
        assert!(out[2][0] >= 254, "white: {}", out[2][0]);
        for px in &out {
            assert_eq!(px[0], px[1]);
            assert_eq!(px[1], px[2]);
            assert_eq!(px[3], 255);
        }
    }

    #[test]
    fn pq_roll_off_is_monotonic_and_reaches_white() {
        let mut info = colour(
            ColourTransfer::Pq,
            ColourPrimaries::Bt2020,
            ColourMatrix::Bt2020Ncl,
            ColourRange::Limited,
        );
        info.max_cll_nits = Some(1000);
        let conv = Conversion::new(&info).unwrap();
        let pixels: Vec<[u16; 3]> = (0..=32).map(|i| grey(i as f32 / 32.0)).collect();
        let out = convert_pixels(&conv, &pixels);
        assert_eq!(out[0][0], 0);
        assert!(out.windows(2).all(|w| w[0][0] <= w[1][0]));
        assert_eq!(out[32][0], 255);
    }

    #[test]
    fn gamut_rows_sum_to_one() {
        for matrix in [BT2020_TO_BT709, DISPLAY_P3_TO_BT709] {
            for row in matrix {
                let sum: f32 = row.iter().sum();
                assert!((sum - 1.0).abs() < 1e-3, "row sums to {sum}");
            }
        }
    }

    #[test]
    fn srgb_table_is_within_one_level_of_the_exact_curve() {
        let table = encode_table();
        for step in 0..=10_000u32 {
            let x = f64::from(step) / 10_000.0;
            let exact = if x <= 0.003_130_8 {
                12.92 * x
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            };
            let exact = (exact * 255.0).round() as i32;
            let index = (x * (LUT_SIZE - 1) as f64).round() as usize;
            let got = i32::from(table[index]);
            assert!(
                (got - exact).abs() <= 1,
                "x={x}: table {got}, exact {exact}"
            );
        }
    }

    #[test]
    fn routes_only_hdr_and_wide_gamut_streams() {
        let bt709 = |transfer| {
            colour(
                transfer,
                ColourPrimaries::Bt709,
                ColourMatrix::Bt709,
                ColourRange::Limited,
            )
        };
        assert!(Conversion::new(&bt709(ColourTransfer::Bt709)).is_none());
        assert!(Conversion::new(&bt709(ColourTransfer::Srgb)).is_none());
        assert!(Conversion::new(&hlg_bt2020()).is_some());
        assert!(
            Conversion::new(&colour(
                ColourTransfer::Bt709,
                ColourPrimaries::Bt2020,
                ColourMatrix::Bt2020Ncl,
                ColourRange::Limited,
            ))
            .is_some()
        );
        assert!(
            Conversion::new(&colour(
                ColourTransfer::Srgb,
                ColourPrimaries::DisplayP3,
                ColourMatrix::Bt709,
                ColourRange::Full,
            ))
            .is_some()
        );
        assert!(
            Conversion::new(&colour(
                ColourTransfer::Hlg,
                ColourPrimaries::Bt2020,
                ColourMatrix::Unspecified,
                ColourRange::Limited,
            ))
            .is_none()
        );
        assert!(
            Conversion::new(&colour(
                ColourTransfer::Other,
                ColourPrimaries::Bt2020,
                ColourMatrix::Bt2020Ncl,
                ColourRange::Limited,
            ))
            .is_none()
        );
    }

    #[test]
    fn padded_rows_are_read_from_their_own_offset() {
        let conv = Conversion::new(&hlg_bt2020()).unwrap();
        let mut src = vec![0xFFu8; 16];
        src[..6].copy_from_slice(&pixel_bytes(grey(0.5)));
        src[8..14].copy_from_slice(&pixel_bytes(grey(1.0)));
        let frame = conv.convert(&src, 8, 1, 2, Conversion::byte).unwrap();
        let data = frame.data();
        assert!((97..=99).contains(&data[0]));
        assert!(data[4] >= 254);
    }

    #[test]
    fn short_buffers_are_rejected() {
        let conv = Conversion::new(&hlg_bt2020()).unwrap();
        assert!(conv.convert(&[0u8; 5], 6, 1, 1, Conversion::byte).is_err());
        assert!(conv.convert(&[0u8; 6], 6, 0, 1, Conversion::byte).is_err());
    }
}
