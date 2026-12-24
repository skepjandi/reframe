//! Solid, gradient, checkerboard and noise generators. All deterministic.

use reframe_frame::{Frame, Raster, Sample};

use crate::color::{premultiply_pixel, unpremultiply_pixel};
use crate::error::EngineError;
use crate::util::{build_frame, finite};

pub fn solid<S: Sample>(width: u32, height: u32, rgba: [S; 4]) -> Result<Raster<S>, EngineError> {
    Ok(Raster::filled(width, height, rgba)?)
}

fn lerp_px<S: Sample>(a: [S; 4], b: [S; 4], t: f32) -> [S; 4] {
    let (pa, pb) = (premultiply_pixel(a), premultiply_pixel(b));
    let mut m = [0.0f32; 4];
    for i in 0..4 {
        m[i] = pa[i] + (pb[i] - pa[i]) * t;
    }
    unpremultiply_pixel(m)
}

/// Linear gradient from `from` to `to`. `angle_deg` is the direction of increasing `t`, measured
/// clockwise from "left to right" (0 = left to right, 90 = top to bottom). `t` is 0 at the
/// corner the direction starts from and 1 at the opposite corner; interpolation is premultiplied.
pub fn linear_gradient<S: Sample>(
    width: u32,
    height: u32,
    from: [S; 4],
    to: [S; 4],
    angle_deg: f32,
) -> Result<Raster<S>, EngineError> {
    finite("angle_deg", angle_deg)?;
    let (s, c) = f64::from(angle_deg).to_radians().sin_cos();
    let (w, h) = (f64::from(width), f64::from(height));
    let extent = (w * c.abs() + h * s.abs()).max(f64::MIN_POSITIVE);
    build_frame(width, height, |y, row| {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let dx = x as f64 + 0.5 - w / 2.0;
            let dy = f64::from(y) + 0.5 - h / 2.0;
            let t = ((dx * c + dy * s) / extent + 0.5).clamp(0.0, 1.0);
            out.copy_from_slice(&lerp_px(from, to, t as f32));
        }
    })
}

/// Radial gradient: `inner` at the centre, `outer` at the distance of the farthest corner.
pub fn radial_gradient<S: Sample>(
    width: u32,
    height: u32,
    inner: [S; 4],
    outer: [S; 4],
) -> Result<Raster<S>, EngineError> {
    let (w, h) = (f64::from(width), f64::from(height));
    let radius = (w * w + h * h).sqrt() / 2.0;
    build_frame(width, height, |y, row| {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let dx = x as f64 + 0.5 - w / 2.0;
            let dy = f64::from(y) + 0.5 - h / 2.0;
            let t = ((dx * dx + dy * dy).sqrt() / radius).clamp(0.0, 1.0);
            out.copy_from_slice(&lerp_px(inner, outer, t as f32));
        }
    })
}

/// Checkerboard of `cell` x `cell` squares; the top-left square is `a`.
pub fn checkerboard<S: Sample>(
    width: u32,
    height: u32,
    cell: u32,
    a: [S; 4],
    b: [S; 4],
) -> Result<Raster<S>, EngineError> {
    if cell == 0 {
        return Err(EngineError::Degenerate {
            what: "checkerboard cell",
        });
    }
    build_frame(width, height, |y, row| {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let even = (x as u32 / cell + y / cell).is_multiple_of(2);
            out.copy_from_slice(if even { &a } else { &b });
        }
    })
}

pub(crate) fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Deterministic pseudo-random RGBA noise (all four channels random). Same seed, same frame.
pub fn noise(width: u32, height: u32, seed: u64) -> Result<Frame, EngineError> {
    build_frame(width, height, |y, row| {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let key = seed ^ (u64::from(y) << 32) ^ (x as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
            out.copy_from_slice(&splitmix64(key).to_le_bytes()[..4]);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_fills() {
        let f = solid(3, 2, [1, 2, 3, 4]).unwrap();
        assert!(f.data().chunks_exact(4).all(|p| p == [1, 2, 3, 4]));
        assert!(solid(0, 2, [0; 4]).is_err());
    }

    #[test]
    fn horizontal_gradient_is_monotonic_with_exact_ends_nearby() {
        let f = linear_gradient(256, 1, [0, 0, 0, 255], [255, 255, 255, 255], 0.0).unwrap();
        let mut last = 0u8;
        for x in 0..256 {
            let v = f.pixel(x, 0).unwrap()[0];
            assert!(v >= last);
            last = v;
        }
        assert_eq!(f.pixel(0, 0).unwrap()[0], 0);
        assert_eq!(f.pixel(255, 0).unwrap()[0], 255);
        // the centre of a symmetric gradient is the midpoint
        assert!(f.pixel(127, 0).unwrap()[0].abs_diff(127) <= 1);
    }

    #[test]
    fn vertical_and_reversed_gradients() {
        let v = linear_gradient(1, 100, [0, 0, 0, 255], [200, 0, 0, 255], 90.0).unwrap();
        assert!(v.pixel(0, 0).unwrap()[0] < 5);
        assert!(v.pixel(0, 99).unwrap()[0] > 195);
        let r = linear_gradient(100, 1, [0, 0, 0, 255], [200, 0, 0, 255], 180.0).unwrap();
        assert!(r.pixel(0, 0).unwrap()[0] > 195);
        assert!(linear_gradient(4, 4, [0; 4], [0; 4], f32::NAN).is_err());
        assert!(linear_gradient(4, 4, [0; 4], [0; 4], f32::INFINITY).is_err());
    }

    #[test]
    fn gradient_interpolates_alpha_premultiplied() {
        let f = linear_gradient(3, 1, [255, 0, 0, 0], [0, 0, 255, 255], 0.0).unwrap();
        // transparent red start must not tint the result: colour stays pure blue where visible
        let mid = f.pixel(1, 0).unwrap();
        assert_eq!(mid[0], 0, "{mid:?}");
        assert_eq!(mid[2], 255);
        assert!((100..=156).contains(&mid[3]));
    }

    #[test]
    fn radial_gradient_centre_and_corner() {
        let f = radial_gradient(101, 101, [255, 255, 255, 255], [0, 0, 0, 255]).unwrap();
        assert_eq!(f.pixel(50, 50).unwrap()[0], 255);
        assert!(f.pixel(0, 0).unwrap()[0] < 5);
    }

    #[test]
    fn checkerboard_pattern() {
        let f = checkerboard(4, 4, 2, [1, 1, 1, 255], [2, 2, 2, 255]).unwrap();
        assert_eq!(f.pixel(0, 0).unwrap()[0], 1);
        assert_eq!(f.pixel(2, 0).unwrap()[0], 2);
        assert_eq!(f.pixel(0, 2).unwrap()[0], 2);
        assert_eq!(f.pixel(3, 3).unwrap()[0], 1);
        assert!(checkerboard(4, 4, 0, [0; 4], [0; 4]).is_err());
    }

    #[test]
    fn noise_is_deterministic_and_seed_sensitive() {
        assert_eq!(noise(8, 8, 1).unwrap(), noise(8, 8, 1).unwrap());
        assert_ne!(noise(8, 8, 1).unwrap(), noise(8, 8, 2).unwrap());
        let n = noise(64, 64, 3).unwrap();
        let mean = n.data().iter().map(|v| f64::from(*v)).sum::<f64>() / n.data().len() as f64;
        assert!((mean - 127.5).abs() < 4.0, "mean {mean}");
    }
}
