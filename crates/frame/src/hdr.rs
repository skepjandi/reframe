//! HDR light: the PQ and HLG curves of ITU-R BT.2100, colour gamuts, and the conversions between
//! the kinds of picture. Everything that enters or leaves an HDR project goes through here.

use std::sync::LazyLock;

use rayon::prelude::*;

use crate::sample::HalfSample;
use crate::{Bright, DeepFrame, Fine, Frame, FrameError, HdrFrame, Sample};

/// White of text and graphics in an HDR project, in nits (ITU-R BT.2408). The 1.0 of [`HdrFrame`].
pub const HDR_WHITE_NITS: f32 = 203.0;
/// White of a normal picture, in nits.
pub const SDR_WHITE_NITS: f32 = 100.0;
/// A PQ signal of 1.0.
pub const PQ_PEAK_NITS: f32 = 10_000.0;
/// The screen that HLG's reference look is defined on.
pub const HLG_PEAK_NITS: f32 = 1_000.0;

const PQ_M1: f32 = 2610.0 / 16384.0;
const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f32 = 3424.0 / 4096.0;
const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;

const HLG_A: f32 = 0.178_832_77;
const HLG_B: f32 = 0.284_668_92;
const HLG_C: f32 = 0.559_910_7;

pub type Matrix = [[f32; 3]; 3];

pub const LUMA_BT709: [f32; 3] = [0.2126, 0.7152, 0.0722];
pub const LUMA_BT2020: [f32; 3] = [0.2627, 0.6780, 0.0593];
pub const LUMA_DISPLAY_P3: [f32; 3] = [0.2290, 0.6917, 0.0793];

pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
pub const BT2020_TO_BT709: Matrix = [
    [1.6605, -0.5876, -0.0728],
    [-0.1246, 1.1329, -0.0083],
    [-0.0182, -0.1006, 1.1187],
];
pub const DISPLAY_P3_TO_BT709: Matrix = [
    [1.2249, -0.2247, 0.0],
    [-0.0420, 1.0419, 0.0],
    [-0.0197, -0.0786, 1.0979],
];
pub const BT709_TO_BT2020: Matrix = [
    [0.6274, 0.3293, 0.0433],
    [0.0691, 0.9195, 0.0114],
    [0.0164, 0.0880, 0.8956],
];
pub const DISPLAY_P3_TO_BT2020: Matrix = [
    [0.7538, 0.1986, 0.0476],
    [0.0457, 0.9418, 0.0125],
    [-0.0012, 0.0176, 0.9836],
];

pub fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn convert(matrix: &Matrix, colour: [f32; 3]) -> [f32; 3] {
    [
        dot(&matrix[0], &colour),
        dot(&matrix[1], &colour),
        dot(&matrix[2], &colour),
    ]
}

/// A PQ signal to luminance, where 1.0 is 10,000 nits.
pub fn pq_eotf(signal: f32) -> f32 {
    let p = signal.max(0.0).powf(1.0 / PQ_M2);
    ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

/// Undoes [`pq_eotf`].
pub fn pq_oetf(luminance: f32) -> f32 {
    let y = luminance.max(0.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

/// An HLG signal to the light of the scene, 0 to 1.
pub fn hlg_inverse_oetf(signal: f32) -> f32 {
    if signal <= 0.5 {
        signal * signal / 3.0
    } else {
        (((signal - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// Undoes [`hlg_inverse_oetf`].
pub fn hlg_oetf(scene: f32) -> f32 {
    if scene <= 1.0 / 12.0 {
        (3.0 * scene.max(0.0)).sqrt()
    } else {
        HLG_A * (12.0 * scene - HLG_B).ln() + HLG_C
    }
}

/// The BT.2100 system gamma of HLG for a screen that reaches `peak_nits`.
pub fn hlg_system_gamma(peak_nits: f32) -> f32 {
    (1.2 * 1.111f64.powf(f64::from(peak_nits / 1000.0).log2())) as f32
}

/// The BT.2390-3 roll-off in PQ to a 100-nit target, applied as a luminance ratio.
#[derive(Debug, Clone, Copy)]
pub struct RollOff {
    max_pq: f32,
    ratio: f32,
    knee: f32,
}

impl RollOff {
    /// `None` when the source is no brighter than the target: there is nothing to roll off.
    pub fn new(peak_nits: f32) -> Option<RollOff> {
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

    /// Output over input for the luminance `luma`, where 1.0 is 10,000 nits.
    pub fn gain(&self, luma: f32) -> f32 {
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

/// How the light above white of an HDR project becomes a normal picture: a table over luminance,
/// so that a picture costs no powers.
struct ToNormal {
    gain: Box<[f32]>,
}

const GAIN_STEPS: usize = 4096;

impl ToNormal {
    /// The gain for the linear luminance `luma` of an [`HdrFrame`], up to [`HLG_PEAK_NITS`].
    fn gain(&self, luma: f32) -> f32 {
        let peak = HLG_PEAK_NITS / HDR_WHITE_NITS;
        let at = (luma / peak).clamp(0.0, 1.0).sqrt() * (GAIN_STEPS - 1) as f32;
        let below = (at as usize).min(GAIN_STEPS - 2);
        let part = at - below as f32;
        self.gain[below] + (self.gain[below + 1] - self.gain[below]) * part
    }
}

static TO_NORMAL: LazyLock<ToNormal> = LazyLock::new(|| {
    let peak = HLG_PEAK_NITS / HDR_WHITE_NITS;
    let roll_off = RollOff::new(HLG_PEAK_NITS);
    let nits_to_normal = HDR_WHITE_NITS / SDR_WHITE_NITS;
    let gain = (0..GAIN_STEPS)
        .map(|step| {
            let part = step.max(1) as f32 / (GAIN_STEPS - 1) as f32;
            let luma = part * part * peak * HDR_WHITE_NITS / PQ_PEAK_NITS;
            roll_off.map_or(1.0, |roll_off| roll_off.gain(luma)) * nits_to_normal
        })
        .collect();
    ToNormal { gain }
});

fn map<A: Sample, B: Sample>(
    from: &crate::Raster<A>,
    pixel: impl Fn([A; 4]) -> [B; 4] + Sync,
) -> Result<crate::Raster<B>, FrameError> {
    let mut data = vec![B::default(); from.data().len()];
    data.par_chunks_mut(from.row_len())
        .zip(from.data().par_chunks(from.row_len()))
        .for_each(|(to, from)| {
            for (to, from) in to
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<4>().0)
            {
                *to = pixel(*from);
            }
        });
    crate::Raster::from_rgba(from.width(), from.height(), data)
}

/// `scale` per channel for luminance `luma`, without a division by zero for black.
fn by_luma(colour: [f32; 3], luma: f32, exponent: f32) -> [f32; 3] {
    let scale = if luma > 0.0 { luma.powf(exponent) } else { 0.0 };
    colour.map(|v| v * scale)
}

const HLG_GAMMA: f32 = 1.2;

/// The light of an HDR project (linear BT.2020, 1.0 is [`HDR_WHITE_NITS`]) as the HLG signal that
/// a screen of [`HLG_PEAK_NITS`] shows this way.
pub fn hlg_from_light(light: [f32; 3]) -> [f32; 3] {
    let display = light.map(|v| v.max(0.0) * HDR_WHITE_NITS / HLG_PEAK_NITS);
    let luma = dot(&LUMA_BT2020, &display);
    by_luma(display, luma, 1.0 / HLG_GAMMA - 1.0).map(hlg_oetf)
}

/// Undoes [`hlg_from_light`].
pub fn light_from_hlg(signal: [f32; 3]) -> [f32; 3] {
    let scene = signal.map(hlg_inverse_oetf);
    let luma = dot(&LUMA_BT2020, &scene);
    by_luma(scene, luma, HLG_GAMMA - 1.0).map(|v| v * HLG_PEAK_NITS / HDR_WHITE_NITS)
}

/// The light of an HDR project as a PQ signal.
pub fn pq_from_light(light: [f32; 3]) -> [f32; 3] {
    light.map(|v| pq_oetf(v * HDR_WHITE_NITS / PQ_PEAK_NITS))
}

/// Undoes [`pq_from_light`].
pub fn light_from_pq(signal: [f32; 3]) -> [f32; 3] {
    signal.map(|v| pq_eotf(v) * PQ_PEAK_NITS / HDR_WHITE_NITS)
}

/// The light of an HDR project as a normal screen shows it (linear BT.709). Highlights up to
/// [`HLG_PEAK_NITS`] are rolled off.
pub fn light_to_normal(light: [f32; 3]) -> [f32; 3] {
    let gain = TO_NORMAL.gain(dot(&LUMA_BT2020, &light));
    convert(&BT2020_TO_BT709, light.map(|v| v * gain))
}

/// A pixel of a normal picture in an HDR project, where its white is [`HDR_WHITE_NITS`].
pub fn pixel_to_hdr([r, g, b, a]: [u8; 4]) -> [Bright; 4] {
    let light = [r.to_linear(), g.to_linear(), b.to_linear()];
    let [r, g, b] = convert(&BT709_TO_BT2020, light).map(Bright::from_linear);
    [r, g, b, Bright::from_byte(a)]
}

impl Frame {
    /// The same picture with finer samples.
    pub fn to_deep(&self) -> Result<DeepFrame, FrameError> {
        map(self, |pixel| pixel.map(Fine::from_byte))
    }

    /// The picture in an HDR project: its white is [`HDR_WHITE_NITS`].
    pub fn to_hdr(&self) -> Result<HdrFrame, FrameError> {
        map(self, pixel_to_hdr)
    }
}

impl DeepFrame {
    /// The picture rounded to bytes.
    pub fn to_normal(&self) -> Result<Frame, FrameError> {
        map(self, |pixel| {
            pixel.map(|sample| u8::from_unit(sample.unit()))
        })
    }

    /// See [`Frame::to_hdr`].
    pub fn to_hdr(&self) -> Result<HdrFrame, FrameError> {
        map(self, |[r, g, b, a]| {
            let light = [r.to_linear(), g.to_linear(), b.to_linear()];
            let [r, g, b] = convert(&BT709_TO_BT2020, light).map(Bright::from_linear);
            [r, g, b, Bright::from_half(a.half())]
        })
    }
}

impl HdrFrame {
    /// The PQ signal in 16 bits, for a program that only passes on pictures of bytes: the high bytes
    /// in the left half of a picture twice as wide, the low bytes in the right half.
    pub fn to_signal_bytes(&self) -> Result<Frame, FrameError> {
        let mut out = Frame::filled(
            self.width().saturating_mul(2),
            self.height(),
            [0, 0, 0, 255],
        )?;
        let row = out.row_len();
        out.data_mut()
            .par_chunks_mut(row)
            .zip(self.data().par_chunks(self.row_len()))
            .for_each(|(to, from)| {
                let (high, low) = to.split_at_mut(row / 2);
                let to = high.as_chunks_mut::<4>().0.iter_mut();
                let to = to.zip(low.as_chunks_mut::<4>().0);
                for ((high, low), [r, g, b, _]) in to.zip(from.as_chunks::<4>().0) {
                    let light = [r.to_linear(), g.to_linear(), b.to_linear()];
                    for (c, signal) in pq_from_light(light).into_iter().enumerate() {
                        let code = (signal.clamp(0.0, 1.0) * 65_535.0 + 0.5) as u16;
                        [high[c], low[c]] = code.to_be_bytes();
                    }
                }
            });
        Ok(out)
    }

    /// Draws stripes into `normal`, the same picture for a normal screen, wherever this one is
    /// brighter than the white of text: a normal screen cannot show how bright it is there.
    pub fn mark_highlights(&self, normal: &mut Frame) {
        if (self.width(), self.height()) != (normal.width(), normal.height()) {
            return;
        }
        let (row, stripe) = (normal.row_len(), (self.height() / 90).max(3) as usize);
        let rows = normal.data_mut().par_chunks_mut(row);
        let rows = rows.zip(self.data().par_chunks(self.row_len()));
        rows.enumerate().for_each(|(y, (to, from))| {
            let to = to.as_chunks_mut::<4>().0.iter_mut();
            for (x, (to, [r, g, b, _])) in to.zip(from.as_chunks::<4>().0).enumerate() {
                let light = [r.to_linear(), g.to_linear(), b.to_linear()];
                // A little above white, so that white titles stay clean.
                if dot(&LUMA_BT2020, &light) > 1.02 && ((x + y) / stripe).is_multiple_of(2) {
                    *to = [0, 0, 0, 255];
                }
            }
        });
    }

    /// The picture as a normal screen shows it. Highlights up to [`HLG_PEAK_NITS`] are rolled off.
    pub fn to_normal(&self) -> Result<Frame, FrameError> {
        map(self, |[r, g, b, a]| {
            let light = [r.to_linear(), g.to_linear(), b.to_linear()];
            let [r, g, b] = light_to_normal(light).map(u8::from_linear);
            [r, g, b, u8::alpha_from_unit(a.unit())]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdr(nits: f32) -> HdrFrame {
        let value = Bright::from_linear(nits / HDR_WHITE_NITS);
        HdrFrame::filled(1, 1, [value, value, value, Bright::FULL]).unwrap()
    }

    #[test]
    fn signal_bytes_keep_sixteen_bits() {
        for nits in [0.0, 1.0, 203.0, 600.0, 4000.0] {
            let bytes = hdr(nits).to_signal_bytes().unwrap();
            assert_eq!((bytes.width(), bytes.height()), (2, 1));
            let (high, low) = (bytes.pixel(0, 0).unwrap(), bytes.pixel(1, 0).unwrap());
            assert_eq!((high[3], low[3]), (255, 255));
            let signal = f32::from(u16::from_be_bytes([high[1], low[1]])) / 65_535.0;
            let back = pq_eotf(signal) * PQ_PEAK_NITS;
            assert!((back - nits).abs() <= nits * 0.005 + 0.01, "{nits}: {back}");
        }
    }

    #[test]
    fn only_light_above_white_is_marked() {
        let stripes = |nits: f32| {
            let value = Bright::from_linear(nits / HDR_WHITE_NITS);
            let light = HdrFrame::filled(16, 16, [value, value, value, Bright::FULL]).unwrap();
            let mut normal = light.to_normal().unwrap();
            let before = normal.clone();
            light.mark_highlights(&mut normal);
            let changed = normal
                .data()
                .iter()
                .zip(before.data())
                .filter(|(a, b)| a != b);
            changed.count()
        };
        assert_eq!((stripes(100.0), stripes(203.0)), (0, 0));
        assert!(stripes(300.0) > 16 * 16);
    }

    #[test]
    fn curves_undo_each_other() {
        for step in 0..=100 {
            let signal = step as f32 / 100.0;
            assert!(
                (pq_oetf(pq_eotf(signal)) - signal).abs() < 2e-3,
                "PQ {signal}"
            );
            assert!(
                (hlg_oetf(hlg_inverse_oetf(signal)) - signal).abs() < 1e-4,
                "HLG {signal}"
            );
        }
    }

    #[test]
    fn curves_match_the_values_of_the_standard() {
        // BT.2408, table 1: HDR reference white is 58% PQ and 75% HLG on a 1,000-nit screen.
        assert!((pq_oetf(HDR_WHITE_NITS / PQ_PEAK_NITS) - 0.58).abs() < 0.005);
        let scene = hlg_inverse_oetf(0.75);
        let nits = HLG_PEAK_NITS * scene.powf(hlg_system_gamma(HLG_PEAK_NITS));
        assert!((nits - HDR_WHITE_NITS).abs() < 1.0, "{nits}");
    }

    #[test]
    fn matrices_keep_white_and_undo_each_other() {
        for matrix in [
            BT2020_TO_BT709,
            DISPLAY_P3_TO_BT709,
            BT709_TO_BT2020,
            DISPLAY_P3_TO_BT2020,
        ] {
            for value in convert(&matrix, [1.0; 3]) {
                assert!((value - 1.0).abs() < 1e-3, "{value}");
            }
        }
        for colour in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.2, 0.3, 0.9]] {
            let back = convert(&BT2020_TO_BT709, convert(&BT709_TO_BT2020, colour));
            for (got, expected) in back.iter().zip(colour) {
                assert!((got - expected).abs() < 1e-3, "{back:?}");
            }
        }
    }

    #[test]
    fn signals_come_back_as_the_same_light() {
        for light in [
            [0.0, 0.0, 0.0],
            [0.18, 0.18, 0.18],
            [1.0, 1.0, 1.0],
            [4.9, 0.2, 1.5],
        ] {
            for back in [
                light_from_hlg(hlg_from_light(light)),
                light_from_pq(pq_from_light(light)),
            ] {
                for (a, b) in light.iter().zip(back) {
                    assert!((a - b).abs() <= 0.002 * a.max(0.01), "{light:?} {back:?}");
                }
            }
        }
        // BT.2408: white of graphics is 75% HLG and 58% PQ.
        let [hlg, ..] = hlg_from_light([1.0; 3]);
        let [pq, ..] = pq_from_light([1.0; 3]);
        assert!((hlg - 0.75).abs() < 0.002, "{hlg}");
        assert!((pq - 0.58).abs() < 0.002, "{pq}");
    }

    #[test]
    fn bytes_come_back_from_finer_samples() {
        let data = (0..=255u8).flat_map(|v| [v, 255 - v, v / 2, v]).collect();
        let frame = Frame::from_rgba(256, 1, data).unwrap();
        assert_eq!(frame.to_deep().unwrap().to_normal().unwrap(), frame);
    }

    #[test]
    fn normal_white_is_reference_white_in_hdr() {
        let white = Frame::filled(1, 1, [255; 4]).unwrap().to_hdr().unwrap();
        for sample in white.pixel(0, 0).unwrap() {
            assert!((sample.unit() - 1.0).abs() < 1e-3, "{sample:?}");
        }
        let from_deep = Frame::filled(1, 1, [255; 4]).unwrap().to_deep().unwrap();
        assert_eq!(from_deep.to_hdr().unwrap(), white);
    }

    #[test]
    fn the_normal_version_keeps_order_and_greys_neutral() {
        let shown: Vec<[u8; 4]> = [0.0, 10.0, 50.0, 100.0, 203.0, 400.0, 1000.0, 4000.0]
            .map(|nits| hdr(nits).to_normal().unwrap().pixel(0, 0).unwrap())
            .to_vec();
        for pixel in &shown {
            assert!(pixel[0].abs_diff(pixel[1]) <= 1 && pixel[1].abs_diff(pixel[2]) <= 1);
        }
        assert!(
            shown.windows(2).all(|pair| pair[0][0] <= pair[1][0]),
            "{shown:?}"
        );
        assert_eq!((shown[0][0], shown[7][0]), (0, 255));
        // Text stays bright, and highlights still have room above it.
        assert!((235..=246).contains(&shown[4][0]), "{shown:?}");
    }
}
