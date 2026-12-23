//! Conversion of HDR (PQ, HLG) and wide-gamut frames to 8-bit sRGB. Every decode path that
//! produces pixels for the app, the render graph, exports, proxies and analysis uses this.

use rayon::prelude::*;
use reframe_frame::Frame;

use crate::error::{MediaError, Result};
use crate::ffi::sys;
use crate::types::{ColourInfo, ColourMatrix, ColourPrimaries, ColourRange, ColourTransfer};

/// Entries in the transfer and sRGB lookup tables.
const LUT_SIZE: usize = 4096;
/// Bytes per pixel of the `RGB48LE` frame the decoder hands over.
const RGB48_PIXEL: usize = 6;
/// SDR reference white in nits; output 1.0 is this luminance.
const SDR_WHITE_NITS: f32 = 100.0;
/// A PQ signal of 1.0 is this many nits.
const PQ_PEAK_NITS: f32 = 10_000.0;

const PQ_M1: f32 = 2610.0 / 16384.0;
const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f32 = 3424.0 / 4096.0;
const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;

const HLG_A: f32 = 0.178_832_77;
const HLG_B: f32 = 0.284_668_92;
const HLG_C: f32 = 0.559_910_7;

const LUMA_BT709: [f32; 3] = [0.2126, 0.7152, 0.0722];
const LUMA_BT2020: [f32; 3] = [0.2627, 0.6780, 0.0593];
const LUMA_DISPLAY_P3: [f32; 3] = [0.2290, 0.6917, 0.0793];

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const BT2020_TO_BT709: [[f32; 3]; 3] = [
    [1.6605, -0.5876, -0.0728],
    [-0.1246, 1.1329, -0.0083],
    [-0.0182, -0.1006, 1.1187],
];
pub(crate) const DISPLAY_P3_TO_BT709: [[f32; 3]; 3] = [
    [1.2249, -0.2247, 0.0],
    [-0.0420, 1.0419, 0.0],
    [-0.0197, -0.0786, 1.0979],
];

/// A decode conversion for one stream, built once when the decoder opens.
pub(crate) struct Conversion {
    decode: Box<[f32]>,
    encode: Box<[u8]>,
    tone: Tone,
    output_scale: f32,
    weights: [f32; 3],
    gamut: [[f32; 3]; 3],
    colorspace: i32,
    full_range: bool,
}

enum Tone {
    Sdr,
    Hlg { gamma: f32 },
    Pq(Option<RollOff>),
}

/// BT.2390-3 PQ roll-off to a 100-nit target, applied as a luminance ratio.
struct RollOff {
    max_pq: f32,
    ratio: f32,
    knee: f32,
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
            ColourTransfer::Srgb => (Tone::Sdr, srgb_eotf, 1.0),
            ColourTransfer::Bt709 => (Tone::Sdr, bt709_eotf, 1.0),
            ColourTransfer::Other => return None,
        };
        let colorspace = match colour.matrix {
            ColourMatrix::Bt709 => sys::AVCOL_SPC_BT709 as i32,
            ColourMatrix::Bt601 => sys::AVCOL_SPC_SMPTE170M as i32,
            ColourMatrix::Bt2020Ncl => sys::AVCOL_SPC_BT2020_NCL as i32,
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

    /// Converts `height` rows of `RGB48LE` pixels (`width` per row, `stride` bytes apart) to
    /// an 8-bit sRGB [`Frame`].
    pub(crate) fn convert(
        &self,
        src: &[u8],
        stride: usize,
        width: u32,
        height: u32,
    ) -> Result<Frame> {
        let (w, h) = (width as usize, height as usize);
        let row_in = w * RGB48_PIXEL;
        if w == 0 || h == 0 || stride < row_in || src.len() < stride * h {
            return Err(MediaError::InvalidArgument(
                "HDR frame has no pixels".to_owned(),
            ));
        }
        let mut out = vec![0u8; w * h * 4];
        out.par_chunks_mut(w * 4)
            .zip(src.par_chunks(stride))
            .for_each(|(dst, line)| self.convert_row(&line[..row_in], dst));
        Ok(Frame::from_rgba(width, height, out)?)
    }

    fn convert_row(&self, line: &[u8], out: &mut [u8]) {
        let (pixels, _) = line.as_chunks::<RGB48_PIXEL>();
        let (out_pixels, _) = out.as_chunks_mut::<4>();
        for (pixel, dst) in pixels.iter().zip(out_pixels.iter_mut()) {
            *dst = self.convert_pixel(pixel);
        }
    }

    fn convert_pixel(&self, pixel: &[u8]) -> [u8; 4] {
        let mut lin = [0.0f32; 3];
        for (value, sample) in lin.iter_mut().zip(pixel.as_chunks::<2>().0) {
            let code = u16::from_le_bytes(*sample);
            *value = self.decode[usize::from(code >> 4)];
        }
        self.tone_map(&mut lin);
        let mut linear = [0.0f32; 3];
        for (out, row) in linear.iter_mut().zip(self.gamut.iter()) {
            *out = dot(row, &lin).clamp(0.0, 1.0);
        }
        let mut rgba = [255u8; 4];
        for (dst, value) in rgba.iter_mut().zip(linear) {
            *dst = self.encode[(value * (LUT_SIZE - 1) as f32 + 0.5) as usize];
        }
        rgba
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

impl RollOff {
    /// `None` when the source peak is at or below the 100-nit target: nothing to roll off.
    fn new(peak_nits: f32) -> Option<RollOff> {
        if peak_nits <= SDR_WHITE_NITS {
            return None;
        }
        let max_pq = pq_oetf(peak_nits / PQ_PEAK_NITS);
        let ratio = pq_oetf(SDR_WHITE_NITS / PQ_PEAK_NITS) / max_pq;
        Some(RollOff {
            max_pq,
            ratio,
            knee: 1.5 * ratio - 0.5,
        })
    }

    /// The output-to-input luminance ratio for a normalised (1.0 = 10,000 nits) luminance `luma`.
    fn gain(&self, luma: f32) -> f32 {
        let relative = (pq_oetf(luma) / self.max_pq).min(1.0);
        let mapped = if relative < self.knee {
            relative
        } else {
            let t = (relative - self.knee) / (1.0 - self.knee);
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * self.knee
                + (t3 - 2.0 * t2 + t) * (1.0 - self.knee)
                + (3.0 * t2 - 2.0 * t3) * self.ratio
        };
        pq_eotf(mapped * self.max_pq) / luma
    }
}

fn primaries_terms(primaries: ColourPrimaries) -> Option<([f32; 3], [[f32; 3]; 3])> {
    match primaries {
        ColourPrimaries::Bt709 => Some((LUMA_BT709, IDENTITY)),
        ColourPrimaries::Bt2020 => Some((LUMA_BT2020, BT2020_TO_BT709)),
        ColourPrimaries::DisplayP3 => Some((LUMA_DISPLAY_P3, DISPLAY_P3_TO_BT709)),
        ColourPrimaries::Other => None,
    }
}

fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// BT.2100 HLG system gamma for a display of `white_nits` peak: 1.2 * 1.111^log2(white / 1000).
fn hlg_system_gamma(white_nits: f32) -> f32 {
    (1.2 * 1.111f64.powf(f64::from(white_nits / 1000.0).log2())) as f32
}

fn pq_eotf(value: f32) -> f32 {
    let p = value.max(0.0).powf(1.0 / PQ_M2);
    ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

fn pq_oetf(luminance: f32) -> f32 {
    let y = luminance.max(0.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

fn hlg_inverse_oetf(value: f32) -> f32 {
    if value <= 0.5 {
        value * value / 3.0
    } else {
        (((value - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

pub(crate) fn srgb_eotf(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn srgb_oetf(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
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
            (srgb_oetf(linear) * 255.0).round() as u8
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
            .convert(&row, row.len(), pixels.len() as u32, 1)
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
        let frame = conv.convert(&src, 8, 1, 2).unwrap();
        let data = frame.data();
        assert!((97..=99).contains(&data[0]));
        assert!(data[4] >= 254);
    }

    #[test]
    fn short_buffers_are_rejected() {
        let conv = Conversion::new(&hlg_bt2020()).unwrap();
        assert!(conv.convert(&[0u8; 5], 6, 1, 1).is_err());
        assert!(conv.convert(&[0u8; 6], 6, 0, 1).is_err());
    }
}
