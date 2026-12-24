//! The sRGB curve and its continuation above white, as functions and as tables.

use std::sync::LazyLock;

use half::f16;
use rayon::prelude::*;

use crate::Raster;
use crate::sample::{HalfSample, MAX_SIGNAL, limited};

/// The light that pixels are calculated in.
///
/// Pictures are stored encoded. Averaging pixels (blur, resizing, transparency) is closest to nature
/// in linear light; sliders and looks are made for encoded values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Light {
    #[default]
    Encoded,
    Linear,
}

/// An encoded value to linear light (IEC 61966-2-1).
pub fn srgb_to_linear(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light to the encoding, also above 1.
pub fn linear_to_srgb(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

static BYTE_TO_LINEAR: LazyLock<[f32; 256]> =
    LazyLock::new(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)));

/// One entry for every bit pattern of a half float. Negative numbers and NaN give 0.
fn half_table(curve: fn(f32) -> f32) -> Box<[f16]> {
    (0..=u16::MAX)
        .map(|bits| {
            let value = limited(f16::from_bits(bits).to_f32(), MAX_SIGNAL);
            limited(curve(value.to_f32()), MAX_SIGNAL)
        })
        .collect()
}

static HALF_TO_LINEAR: LazyLock<Box<[f16]>> = LazyLock::new(|| half_table(srgb_to_linear));
static HALF_TO_ENCODED: LazyLock<Box<[f16]>> = LazyLock::new(|| half_table(linear_to_srgb));

pub(crate) fn byte_to_linear(byte: u8) -> f32 {
    BYTE_TO_LINEAR[usize::from(byte)]
}

pub(crate) fn half_to_linear(encoded: f16) -> f16 {
    HALF_TO_LINEAR[usize::from(encoded.to_bits())]
}

pub(crate) fn half_to_encoded(linear: f16) -> f16 {
    HALF_TO_ENCODED[usize::from(linear.to_bits())]
}

impl<S: HalfSample> Raster<S> {
    /// The picture with its colours in linear light; alpha stays.
    pub fn to_linear(mut self) -> Raster<S> {
        self.map_colours(&HALF_TO_LINEAR);
        self
    }

    /// Undoes [`Raster::to_linear`].
    pub fn to_encoded(mut self) -> Raster<S> {
        self.map_colours(&HALF_TO_ENCODED);
        self
    }

    fn map_colours(&mut self, table: &[f16]) {
        let row = self.row_len();
        self.data_mut().par_chunks_mut(row).for_each(|row| {
            for pixel in row.as_chunks_mut::<4>().0 {
                for value in &mut pixel[..3] {
                    *value = S::from_half(table[usize::from(value.half().to_bits())]);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bright, DeepFrame, Fine, Sample};

    #[test]
    fn ten_bit_levels_stay_apart_in_linear_light_and_back() {
        let mut levels = std::collections::BTreeSet::new();
        for code in 0..1024 {
            let encoded = f16::from_f32(code as f32 / 1023.0);
            let back = half_to_encoded(half_to_linear(encoded));
            assert!(
                (back.to_f32() - encoded.to_f32()).abs() < 0.4 / 1023.0,
                "level {code}: {encoded} became {back}"
            );
            levels.insert(back.to_bits());
        }
        assert_eq!(levels.len(), 1024);
    }

    #[test]
    fn white_is_white_and_highlights_continue_the_curve() {
        assert_eq!(half_to_linear(f16::ONE), f16::ONE);
        assert_eq!(byte_to_linear(255), 1.0);
        let peak = 10_000.0 / 203.0;
        let encoded = Bright::from_unit(linear_to_srgb(peak)).half();
        let back = half_to_linear(encoded).to_f32();
        assert!((back / peak - 1.0).abs() < 0.002, "{back}");
    }

    #[test]
    fn only_colours_change_light() {
        let half = Fine::from_unit(0.5);
        let frame = DeepFrame::filled(3, 2, [half; 4]).unwrap();
        let linear = frame.clone().to_linear();
        let pixel = linear.pixel(2, 1).unwrap();
        assert_eq!(pixel[3], half);
        assert!((pixel[0].unit() - 0.21404).abs() < 1e-3);
        assert_eq!(linear.to_encoded().pixel(2, 1).unwrap()[3], half);
    }

    #[test]
    fn broken_samples_become_black() {
        for broken in [f16::NAN, f16::NEG_INFINITY, f16::from_f32(-1.0)] {
            assert_eq!(half_to_linear(broken).to_f32(), 0.0);
            assert_eq!(half_to_encoded(broken).to_f32(), 0.0);
        }
    }
}
