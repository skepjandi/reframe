use half::f16;

use crate::transfer;

/// The brightest value a [`crate::HdrFrame`] keeps. In linear light with white at 203 nits, the
/// 10,000 nits HDR video can describe are 49.3. The limit keeps every later calculation finite.
pub const MAX_SIGNAL: f32 = 64.0;

/// One channel of a pixel.
///
/// Pixel code calculates in `f32`, either on 0 to 1 (`unit`) or on 0 to 255 (`level`), and stores
/// through the matching `from_` function, which rounds and limits as the format needs. For `u8`
/// both scales give the same bytes as the 8-bit code always did.
pub trait Sample: Copy + Default + PartialEq + std::fmt::Debug + Send + Sync + 'static {
    /// Full alpha, and white of text and graphics.
    const FULL: Self;
    /// The brightest `unit` value the format can store: 1 where white is the
    /// end, [`MAX_SIGNAL`] in HDR.
    const CEILING: f32;

    fn unit(self) -> f32;
    fn level(self) -> f32;
    /// NaN becomes 0.
    fn from_unit(value: f32) -> Self;
    /// NaN becomes 0.
    fn from_level(value: f32) -> Self;
    /// Coverage: like [`Sample::from_unit`], and never above [`Sample::FULL`].
    fn alpha_from_unit(value: f32) -> Self;
    /// Coverage: like [`Sample::from_level`], and never above [`Sample::FULL`].
    fn alpha_from_level(value: f32) -> Self;
    fn from_byte(byte: u8) -> Self;
    /// The sample as a table index, for formats with 256 values.
    fn byte(self) -> Option<u8>;
    /// The linear light of an encoded sample.
    fn to_linear(self) -> f32;
    /// The encoded sample of linear light. NaN becomes 0.
    fn from_linear(value: f32) -> Self;
}

/// `i / 255.0` for every byte. The hot loops convert millions of bytes per frame, and a table load
/// is several times faster than a division.
static UNIT: [f32; 256] = {
    let mut table = [0.0f32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = i as f32 / 255.0;
        i += 1;
    }
    table
};

impl Sample for u8 {
    const FULL: u8 = 255;
    const CEILING: f32 = 1.0;

    #[inline]
    fn unit(self) -> f32 {
        UNIT[usize::from(self)]
    }

    #[inline]
    fn level(self) -> f32 {
        f32::from(self)
    }

    #[inline]
    fn from_unit(value: f32) -> u8 {
        u8::from_level(value * 255.0)
    }

    #[inline]
    fn from_level(value: f32) -> u8 {
        (value + 0.5).clamp(0.0, 255.0) as u8
    }

    #[inline]
    fn alpha_from_unit(value: f32) -> u8 {
        u8::from_unit(value)
    }

    #[inline]
    fn alpha_from_level(value: f32) -> u8 {
        u8::from_level(value)
    }

    #[inline]
    fn from_byte(byte: u8) -> u8 {
        byte
    }

    #[inline]
    fn byte(self) -> Option<u8> {
        Some(self)
    }

    #[inline]
    fn to_linear(self) -> f32 {
        transfer::byte_to_linear(self)
    }

    #[inline]
    fn from_linear(value: f32) -> u8 {
        if value >= 1.0 {
            u8::FULL
        } else {
            u8::from_unit(transfer::linear_to_srgb(value))
        }
    }
}

/// A half float of a normal project: BT.709 primaries, and like a byte it ends at white. The same
/// calculation gives the same look as on bytes, only finer.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct Fine(f16);

/// A half float of an HDR project: BT.2020 primaries, white of text and graphics at 1.0, and
/// highlights above it.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct Bright(f16);

/// What [`Fine`] and [`Bright`] share.
pub trait HalfSample: Sample {
    fn from_half(value: f16) -> Self;
    fn half(self) -> f16;
}

macro_rules! half_sample {
    ($name:ident, $ceiling:expr) => {
        impl HalfSample for $name {
            /// Keeps the value within what the picture can hold.
            #[inline]
            fn from_half(value: f16) -> $name {
                $name::from_unit(value.to_f32())
            }

            #[inline]
            fn half(self) -> f16 {
                self.0
            }
        }

        impl Sample for $name {
            const FULL: $name = $name(f16::ONE);
            const CEILING: f32 = $ceiling;

            #[inline]
            fn unit(self) -> f32 {
                self.0.to_f32()
            }

            #[inline]
            fn level(self) -> f32 {
                self.0.to_f32() * 255.0
            }

            #[inline]
            fn from_unit(value: f32) -> $name {
                $name(limited(value, $ceiling))
            }

            #[inline]
            fn from_level(value: f32) -> $name {
                $name::from_unit(value / 255.0)
            }

            #[inline]
            fn alpha_from_unit(value: f32) -> $name {
                $name(limited(value, 1.0))
            }

            #[inline]
            fn alpha_from_level(value: f32) -> $name {
                $name::alpha_from_unit(value / 255.0)
            }

            #[inline]
            fn from_byte(byte: u8) -> $name {
                $name(f16::from_f32(byte.unit()))
            }

            #[inline]
            fn byte(self) -> Option<u8> {
                None
            }

            #[inline]
            fn to_linear(self) -> f32 {
                transfer::half_to_linear(self.0).to_f32()
            }

            #[inline]
            fn from_linear(value: f32) -> $name {
                $name(transfer::half_to_encoded(limited(value, $ceiling)))
            }
        }
    };
}

half_sample!(Fine, 1.0);
half_sample!(Bright, MAX_SIGNAL);

/// `value` within 0 to `ceiling`; NaN becomes 0, which `clamp` alone would let through.
#[inline]
pub(crate) fn limited(value: f32, ceiling: f32) -> f16 {
    if value > 0.0 {
        f16::from_f32(value.min(ceiling))
    } else {
        f16::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_survive_both_scales() {
        for byte in 0..=255u8 {
            assert_eq!(u8::from_unit(byte.unit()), byte);
            assert_eq!(u8::from_level(byte.level()), byte);
        }
    }

    #[test]
    fn bytes_survive_linear_light() {
        for byte in 0..=255u8 {
            assert_eq!(u8::from_linear(byte.to_linear()), byte);
        }
        assert_eq!(u8::from_linear(2.0), 255);
        assert_eq!(u8::from_linear(-1.0), 0);
        assert_eq!(u8::from_linear(f32::NAN), 0);
        assert!((f32::from(u8::from_linear(0.5)) - 0.735_357 * 255.0).abs() <= 0.5);
    }

    #[test]
    fn half_floats_keep_the_levels_of_ten_bit_video() {
        let levels: std::collections::BTreeSet<u16> = (0..1024)
            .map(|code| Fine::from_unit(code as f32 / 1023.0).half().to_bits())
            .collect();
        assert_eq!(levels.len(), 1024);
    }

    #[test]
    fn only_hdr_goes_above_white_and_alpha_never_does() {
        assert_eq!(Bright::from_unit(2.5).unit(), 2.5);
        assert_eq!(Bright::from_level(510.0).unit(), 2.0);
        assert_eq!(Bright::alpha_from_unit(2.5), Bright::FULL);
        assert_eq!(Fine::from_unit(2.5), Fine::FULL);
        assert_eq!(Fine::from_linear(2.5), Fine::FULL);
    }

    #[test]
    fn hostile_numbers_become_storable_values() {
        for (value, unit) in [
            (f32::NAN, 0.0),
            (f32::NEG_INFINITY, 0.0),
            (-0.5, 0.0),
            (f32::INFINITY, MAX_SIGNAL),
        ] {
            assert_eq!(Bright::from_unit(value).unit(), unit, "{value}");
            assert_eq!(Bright::from_level(value).unit(), unit, "{value}");
        }
        assert_eq!(Bright::alpha_from_unit(f32::NAN).unit(), 0.0);
        assert_eq!(u8::from_unit(f32::NAN), 0);
        assert_eq!(u8::from_unit(f32::INFINITY), 255);
    }
}
