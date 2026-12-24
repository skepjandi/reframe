//! Premultiplication and pixel conversions.

use reframe_frame::{Frame, Sample};

use crate::error::EngineError;
use crate::util::build_frame;

/// A straight pixel to premultiplied `[r, g, b, a]`, in the light the pixel is stored in.
pub fn premultiply_pixel<S: Sample>(p: [S; 4]) -> [f32; 4] {
    let a = p[3].unit();
    [p[0].unit() * a, p[1].unit() * a, p[2].unit() * a, a]
}

/// Premultiplied `[r, g, b, a]` back to a straight pixel. Zero alpha gives transparent black.
pub fn unpremultiply_pixel<S: Sample>(p: [f32; 4]) -> [S; 4] {
    let a = p[3].clamp(0.0, 1.0);
    if a <= 0.0 || a.is_nan() {
        return [S::default(); 4];
    }
    if a == 1.0 {
        return [
            S::from_unit(p[0]),
            S::from_unit(p[1]),
            S::from_unit(p[2]),
            S::FULL,
        ];
    }
    [
        S::from_unit(p[0] / a),
        S::from_unit(p[1] / a),
        S::from_unit(p[2] / a),
        S::alpha_from_unit(a),
    ]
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
    let row_bytes = frame.row_len();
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
    fn premultiply_pixel_round_trips_for_every_alpha_of_mid_colour() {
        for a in 1..=255u8 {
            let p = [200u8, 100, 50, a];
            let back: [u8; 4] = unpremultiply_pixel(premultiply_pixel(p));
            assert_eq!(back, p, "alpha {a}");
        }
        assert_eq!(unpremultiply_pixel::<u8>([0.5, 0.5, 0.5, 0.0]), [0u8; 4]);
        assert_eq!(
            unpremultiply_pixel::<u8>([0.1, 0.1, 0.1, f32::NAN]),
            [0u8; 4]
        );
        assert_eq!(premultiply_pixel([255u8, 255, 255, 0]), [0.0; 4]);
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
