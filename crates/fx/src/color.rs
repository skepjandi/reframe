//! Colour math shared by grading and effects: sRGB transfer, Rec. 709 luma, HSL, hashing noise.

use std::sync::OnceLock;

/// Rec. 709 luma weights.
pub const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

pub fn luma(rgb: [f32; 3]) -> f32 {
    rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2]
}

pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear light of each of the 256 sRGB byte values.
pub fn byte_to_linear(b: u8) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            *slot = srgb_to_linear(i as f32 / 255.0);
        }
        t
    })[b as usize]
}

pub fn to_unit(b: u8) -> f32 {
    f32::from(b) / 255.0
}

/// Rounds `v` (nominally 0 to 1) to the nearest byte; NaN becomes 0.
pub fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

pub fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `[h in 0..360, s, l]` from straight RGB in 0..1.
pub fn rgb_to_hsl(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= f32::EPSILON {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(f32::EPSILON);
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, clamp01(s), l]
}

pub fn hsl_to_rgb(hsl: [f32; 3]) -> [f32; 3] {
    let [h, s, l] = hsl;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    [r + m, g + m, b + m]
}

/// Deterministic 32-bit hash of a position and a seed; the basis of all procedural noise, so
/// output never depends on thread scheduling.
pub fn hash(seed: u64, a: u32, b: u32, c: u32) -> u32 {
    let mut h = seed ^ 0x9E37_79B9_7F4A_7C15;
    for v in [a, b, c] {
        h = (h ^ u64::from(v)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 29;
    }
    h = (h ^ (h >> 32)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (h >> 32) as u32
}

/// Uniform in `[0, 1)`.
pub fn hash01(seed: u64, a: u32, b: u32, c: u32) -> f32 {
    (hash(seed, a, b, c) >> 8) as f32 / 16_777_216.0
}

/// Uniform in `[-1, 1)`.
pub fn noise(seed: u64, a: u32, b: u32, c: u32) -> f32 {
    hash01(seed, a, b, c) * 2.0 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_round_trip_and_table() {
        for i in 0..=255u8 {
            let lin = byte_to_linear(i);
            assert!((lin - srgb_to_linear(to_unit(i))).abs() < 1e-7);
            assert_eq!(to_byte(linear_to_srgb(lin)), i);
        }
        assert_eq!(srgb_to_linear(0.0), 0.0);
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
        assert!((linear_to_srgb(0.002) - 0.002 * 12.92).abs() < 1e-7);
    }

    #[test]
    fn to_byte_clamps_and_handles_nan() {
        assert_eq!(to_byte(-1.0), 0);
        assert_eq!(to_byte(2.0), 255);
        assert_eq!(to_byte(f32::NAN), 0);
        assert_eq!(to_byte(0.5), 128);
    }

    #[test]
    fn luma_weights_sum_to_one() {
        assert!((luma([1.0, 1.0, 1.0]) - 1.0).abs() < 1e-6);
        assert!((luma([1.0, 0.0, 0.0]) - 0.2126).abs() < 1e-7);
    }

    #[test]
    fn hsl_round_trips_primaries_and_grays() {
        for rgb in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.3, 0.6, 0.9],
            [0.9, 0.2, 0.5],
            [0.5, 0.5, 0.5],
            [0.2, 0.9, 0.9],
            [0.9, 0.9, 0.1],
            [0.9, 0.1, 0.9],
        ] {
            let back = hsl_to_rgb(rgb_to_hsl(rgb));
            for c in 0..3 {
                assert!((back[c] - rgb[c]).abs() < 1e-5, "{rgb:?} -> {back:?}");
            }
        }
        assert_eq!(rgb_to_hsl([1.0, 0.0, 0.0])[0], 0.0);
        assert!((rgb_to_hsl([0.0, 1.0, 0.0])[0] - 120.0).abs() < 1e-4);
        assert!((rgb_to_hsl([0.0, 0.0, 1.0])[0] - 240.0).abs() < 1e-4);
        assert_eq!(rgb_to_hsl([0.4, 0.4, 0.4])[1], 0.0);
    }

    #[test]
    fn smoothstep_and_lerp() {
        assert_eq!(smoothstep(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smoothstep(0.0, 1.0, 2.0), 1.0);
        assert!((smoothstep(0.0, 1.0, 0.5) - 0.5).abs() < 1e-7);
        assert_eq!(lerp(2.0, 4.0, 0.5), 3.0);
        assert_eq!(clamp01(3.0), 1.0);
    }

    #[test]
    fn hash_is_deterministic_and_spread() {
        assert_eq!(hash(1, 2, 3, 4), hash(1, 2, 3, 4));
        assert_ne!(hash(1, 2, 3, 4), hash(2, 2, 3, 4));
        assert_ne!(hash(1, 2, 3, 4), hash(1, 3, 3, 4));
        let mut sum = 0.0;
        for i in 0..4096 {
            let v = hash01(7, i, 0, 0);
            assert!((0.0..1.0).contains(&v));
            sum += v;
        }
        assert!((sum / 4096.0 - 0.5).abs() < 0.03);
        let n = noise(1, 1, 1, 1);
        assert!((-1.0..1.0).contains(&n));
    }
}
