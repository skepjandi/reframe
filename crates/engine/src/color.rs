//! sRGB transfer functions, premultiplication and pixel conversions.

use std::sync::LazyLock;

use reframe_frame::Frame;

use crate::error::EngineError;
use crate::util::build_frame;

static SRGB_TO_LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    let mut lut = [0.0f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = srgb_to_linear_f(i as f32 / 255.0);
    }
    lut
});

/// sRGB-encoded value in 0..=1 to linear light (IEC 61966-2-1).
pub fn srgb_to_linear_f(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light in 0..=1 to the sRGB encoding. Out-of-range input is clamped.
pub fn linear_to_srgb(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    if l >= 1.0 {
        1.0
    } else if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

/// 8-bit sRGB value to linear light, through a 256-entry lookup table.
pub fn srgb_to_linear(v: u8) -> f32 {
    SRGB_TO_LINEAR[usize::from(v)]
}

/// Linear light to an 8-bit sRGB value (rounded to nearest).
pub fn linear_to_srgb_u8(l: f32) -> u8 {
    to_u8(linear_to_srgb(l))
}

/// 0..=1 to 0..=255, rounded to nearest, clamped. NaN maps to 0.
pub fn to_u8(v: f32) -> u8 {
    (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// `i / 255.0` for every byte, precomputed: the hot loops convert millions of bytes per frame
/// and an `f32` division is several times slower than a table load. Values are identical to
/// dividing at run time.
static UNIT: [f32; 256] = {
    let mut table = [0.0f32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = i as f32 / 255.0;
        i += 1;
    }
    table
};

/// A byte as a 0..=1 float (`v / 255.0`).
#[inline]
pub(crate) fn unit(v: u8) -> f32 {
    UNIT[usize::from(v)]
}

/// A straight RGBA8 pixel to premultiplied `[r, g, b, a]` in 0..=1 (still sRGB-encoded).
pub fn premultiply_pixel(p: [u8; 4]) -> [f32; 4] {
    let a = unit(p[3]);
    [unit(p[0]) * a, unit(p[1]) * a, unit(p[2]) * a, a]
}

/// Premultiplied `[r, g, b, a]` in 0..=1 back to a straight RGBA8 pixel. Zero alpha gives
/// transparent black.
pub fn unpremultiply_pixel(p: [f32; 4]) -> [u8; 4] {
    let a = p[3].clamp(0.0, 1.0);
    if a <= 0.0 || a.is_nan() {
        return [0, 0, 0, 0];
    }
    if a == 1.0 {
        return [to_u8(p[0]), to_u8(p[1]), to_u8(p[2]), 255];
    }
    [to_u8(p[0] / a), to_u8(p[1] / a), to_u8(p[2] / a), to_u8(a)]
}

/// Multiplies colour by alpha, storing the result back in a `Frame` (for interchange with code
/// that expects premultiplied bytes). Lossy for low alpha; the engine itself premultiplies in
/// `f32` internally.
pub fn premultiply(frame: &Frame) -> Result<Frame, EngineError> {
    map_pixels(frame, |p| {
        let a = u32::from(p[3]);
        let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
        [m(p[0]), m(p[1]), m(p[2]), p[3]]
    })
}

/// Inverse of [`premultiply`]: divides colour by alpha (rounded). Zero alpha gives zero colour.
pub fn unpremultiply(frame: &Frame) -> Result<Frame, EngineError> {
    map_pixels(frame, |p| {
        let a = u32::from(p[3]);
        if a == 0 {
            return [0, 0, 0, 0];
        }
        let m = |c: u8| ((u32::from(c) * 255 + a / 2) / a).min(255) as u8;
        [m(p[0]), m(p[1]), m(p[2]), p[3]]
    })
}

fn map_pixels<F: Fn([u8; 4]) -> [u8; 4] + Sync + Send>(
    frame: &Frame,
    f: F,
) -> Result<Frame, EngineError> {
    let src = frame.data();
    let row_bytes = frame.row_bytes();
    build_frame(frame.width(), frame.height(), |y, row| {
        let start = y as usize * row_bytes;
        for (dst, s) in row
            .chunks_exact_mut(4)
            .zip(src[start..start + row_bytes].chunks_exact(4))
        {
            dst.copy_from_slice(&f([s[0], s[1], s[2], s[3]]));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lut_matches_formula_and_endpoints() {
        assert_eq!(srgb_to_linear(0), 0.0);
        assert!((srgb_to_linear(255) - 1.0).abs() < 1e-6);
        for v in 0..=255u8 {
            assert_eq!(srgb_to_linear(v), srgb_to_linear_f(f32::from(v) / 255.0));
        }
        // mid-grey 0.5 encoded is about 0.2140 linear
        assert!((srgb_to_linear_f(0.5) - 0.214_041).abs() < 1e-5);
    }

    #[test]
    fn transfer_round_trips_every_byte() {
        for v in 0..=255u8 {
            assert_eq!(linear_to_srgb_u8(srgb_to_linear(v)), v);
        }
    }

    #[test]
    fn linear_to_srgb_branches_and_clamp() {
        assert_eq!(linear_to_srgb(-1.0), 0.0);
        assert_eq!(linear_to_srgb(2.0), 1.0);
        assert!((linear_to_srgb(0.002) - 0.002 * 12.92).abs() < 1e-7);
        assert!((linear_to_srgb(0.5) - 0.735_357).abs() < 1e-5);
    }

    #[test]
    fn to_u8_rounds_clamps_and_handles_nan() {
        assert_eq!(to_u8(0.0), 0);
        assert_eq!(to_u8(1.0), 255);
        assert_eq!(to_u8(2.0), 255);
        assert_eq!(to_u8(-3.0), 0);
        assert_eq!(to_u8(f32::NAN), 0);
        assert_eq!(to_u8(0.5), 128);
    }

    #[test]
    fn premultiply_pixel_round_trips_for_every_alpha_of_mid_colour() {
        for a in 1..=255u8 {
            let p = [200, 100, 50, a];
            let back = unpremultiply_pixel(premultiply_pixel(p));
            assert_eq!(back, p, "alpha {a}");
        }
        assert_eq!(unpremultiply_pixel([0.5, 0.5, 0.5, 0.0]), [0, 0, 0, 0]);
        assert_eq!(unpremultiply_pixel([0.1, 0.1, 0.1, f32::NAN]), [0, 0, 0, 0]);
        assert_eq!(premultiply_pixel([255, 255, 255, 0]), [0.0; 4]);
    }

    #[test]
    fn frame_premultiply_matches_hand_values() {
        let f = Frame::from_rgba(2, 1, vec![255, 128, 0, 128, 10, 20, 30, 0]).unwrap();
        let p = premultiply(&f).unwrap();
        assert_eq!(p.data(), &[128, 64, 0, 128, 0, 0, 0, 0]);
        let u = unpremultiply(&p).unwrap();
        assert_eq!(u.data(), &[255, 128, 0, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn unpremultiply_clamps_invalid_premultiplied_input() {
        let f = Frame::from_rgba(1, 1, vec![200, 0, 0, 100]).unwrap();
        assert_eq!(unpremultiply(&f).unwrap().data(), &[255, 0, 0, 100]);
    }
}
