//! HSL qualifiers: eight hue bands, each with hue, saturation and lightness shifts.

use crate::color::{clamp01, hsl_to_rgb, rgb_to_hsl};
use crate::error::{FxError, check_range};

pub const BAND_COUNT: usize = 8;
pub const BAND_NAMES: [&str; BAND_COUNT] = [
    "red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta",
];
/// Hue (degrees) at the centre of each band; weights fall off linearly to the neighbours.
pub const BAND_CENTERS: [f32; BAND_COUNT] = [0.0, 30.0, 60.0, 120.0, 180.0, 240.0, 280.0, 320.0];

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HslBand {
    /// Hue shift in degrees, -180..=180.
    pub hue: f32,
    /// Saturation change, -1..=1 (-1 desaturates fully).
    pub saturation: f32,
    /// Lightness change, -1..=1 (towards black or white).
    pub lightness: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hsl {
    pub bands: [HslBand; BAND_COUNT],
}

impl Hsl {
    pub fn is_neutral(&self) -> bool {
        self.bands.iter().all(|b| *b == HslBand::default())
    }

    pub fn validate(&self) -> Result<(), FxError> {
        for (name, band) in BAND_NAMES.iter().zip(&self.bands) {
            check_range(
                &format!("hsl.{name}.hue"),
                f64::from(band.hue),
                -180.0,
                180.0,
            )?;
            check_range(
                &format!("hsl.{name}.saturation"),
                f64::from(band.saturation),
                -1.0,
                1.0,
            )?;
            check_range(
                &format!("hsl.{name}.lightness"),
                f64::from(band.lightness),
                -1.0,
                1.0,
            )?;
        }
        Ok(())
    }

    /// The two bands around `hue` and their weights (summing to 1).
    pub fn weights(hue: f32) -> [(usize, f32); 2] {
        let h = hue.rem_euclid(360.0);
        let upper = BAND_CENTERS.iter().position(|&c| c > h).unwrap_or(0);
        let lower = (upper + BAND_COUNT - 1) % BAND_COUNT;
        let lo = BAND_CENTERS[lower];
        let hi = BAND_CENTERS[upper];
        let span = (hi - lo).rem_euclid(360.0);
        let t = (h - lo).rem_euclid(360.0) / span;
        [(lower, 1.0 - t), (upper, t)]
    }

    pub(crate) fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let [h, s, l] = rgb_to_hsl(rgb);
        // Greys have no hue: fade the effect in with saturation.
        let presence = (s * 4.0).min(1.0);
        let (mut dh, mut ds, mut dl) = (0.0, 0.0, 0.0);
        for (i, w) in Hsl::weights(h) {
            let band = &self.bands[i];
            dh += w * band.hue;
            ds += w * band.saturation;
            dl += w * band.lightness;
        }
        let s2 = clamp01(s * (1.0 + ds * presence));
        let l2 = if dl >= 0.0 {
            l + (1.0 - l) * dl * presence
        } else {
            l + l * dl * presence
        };
        hsl_to_rgb([h + dh * presence, s2, clamp01(l2)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_sum_to_one_and_peak_at_centres() {
        for i in 0..720 {
            let [(_, a), (_, b)] = Hsl::weights(i as f32 * 0.5);
            assert!((a + b - 1.0).abs() < 1e-5 && a >= 0.0 && b >= 0.0);
        }
        assert_eq!(Hsl::weights(120.0), [(3, 1.0), (4, 0.0)]);
        let wrap = Hsl::weights(340.0);
        assert_eq!(wrap[0].0, 7);
        assert_eq!(wrap[1].0, 0);
        assert_eq!(Hsl::weights(-10.0)[0].0, 7);
    }

    #[test]
    fn neutral_changes_nothing_in_range() {
        let h = Hsl::default();
        assert!(h.is_neutral());
        h.validate().unwrap();
        let out = h.apply([0.2, 0.5, 0.8]);
        for (a, b) in out.iter().zip([0.2, 0.5, 0.8]) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn red_band_shift_moves_red_only() {
        let mut h = Hsl::default();
        h.bands[0].hue = 60.0;
        let red = h.apply([1.0, 0.0, 0.0]);
        assert!(
            red[1] > 0.9 && red[0] > 0.9,
            "red moved towards yellow: {red:?}"
        );
        let blue = h.apply([0.0, 0.0, 1.0]);
        assert!(blue[2] > 0.99 && blue[0] < 0.01);
        let grey = h.apply([0.5, 0.5, 0.5]);
        assert_eq!(grey, [0.5; 3]);
    }

    #[test]
    fn saturation_and_lightness_shifts() {
        let mut h = Hsl::default();
        h.bands[3].saturation = -1.0;
        let out = h.apply([0.0, 1.0, 0.0]);
        assert!(
            (out[0] - out[1]).abs() < 1e-4,
            "green fully desaturated: {out:?}"
        );
        let mut h = Hsl::default();
        h.bands[0].lightness = 1.0;
        let out = h.apply([0.8, 0.1, 0.1]);
        assert!(out[1] > 0.9);
        let mut h = Hsl::default();
        h.bands[0].lightness = -1.0;
        let out = h.apply([0.8, 0.1, 0.1]);
        assert!(out[0] < 0.1);
    }

    #[test]
    fn validate_flags_each_field() {
        for i in 0..3 {
            let mut h = Hsl::default();
            match i {
                0 => h.bands[2].hue = 181.0,
                1 => h.bands[2].saturation = 1.5,
                _ => h.bands[2].lightness = f32::NAN,
            }
            let err = h.validate().unwrap_err().to_string();
            assert!(err.contains("hsl.yellow"), "{err}");
            assert!(!h.is_neutral());
        }
    }
}
