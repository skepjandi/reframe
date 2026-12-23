//! An sRGB color with straight alpha, written as `#RRGGBBAA` in project files.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("color must be #RRGGBB or #RRGGBBAA, got {0:?}")]
pub struct ColorError(pub String);

impl Rgba {
    pub const BLACK: Rgba = Rgba::new(0, 0, 0, 255);
    pub const WHITE: Rgba = Rgba::new(255, 255, 255, 255);
    pub const GREEN: Rgba = Rgba::new(0, 255, 0, 255);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Rgba {
        Rgba { r, g, b, a }
    }

    /// The colour `progress` (0 to 1) of the way to `other`, in OKLab with premultiplied alpha:
    /// even to the eye, and a transparent end does not tint the way there.
    pub fn blend(self, other: Rgba, progress: f64) -> Rgba {
        let p = progress.clamp(0.0, 1.0);
        let (from, to) = (self.oklab(), other.oklab());
        let mix = |a: f64, b: f64| a + (b - a) * p;
        let alpha = mix(from[3], to[3]);
        if alpha <= 0.0 {
            return Rgba::new(self.r, self.g, self.b, 0);
        }
        let part = |i: usize| mix(from[i] * from[3], to[i] * to[3]) / alpha;
        Rgba::from_oklab([part(0), part(1), part(2), alpha])
    }

    /// `[L, a, b, alpha]` (Björn Ottosson's OKLab over linear sRGB).
    fn oklab(self) -> [f64; 4] {
        let [r, g, b] = [self.r, self.g, self.b].map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        [
            0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
            f64::from(self.a) / 255.0,
        ]
    }

    fn from_oklab([lightness, a, b, alpha]: [f64; 4]) -> Rgba {
        let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
        let [r, g, b] = [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ]
        .map(|v| {
            let v = if v <= 0.0031308 {
                12.92 * v
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            to_byte(v)
        });
        Rgba::new(r, g, b, to_byte(alpha))
    }
}

fn to_byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "#{:02X}{:02X}{:02X}{:02X}",
            self.r, self.g, self.b, self.a
        )
    }
}

impl FromStr for Rgba {
    type Err = ColorError;
    fn from_str(text: &str) -> Result<Self, ColorError> {
        let bad = || ColorError(text.to_owned());
        let digits = text.strip_prefix('#').ok_or_else(bad)?;
        if !digits.is_ascii() || (digits.len() != 6 && digits.len() != 8) {
            return Err(bad());
        }
        let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| bad());
        let alpha = if digits.len() == 8 { byte(6)? } else { 255 };
        Ok(Rgba::new(byte(0)?, byte(2)?, byte(4)?, alpha))
    }
}

impl Serialize for Rgba {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        assert_eq!(
            "#FF8000".parse::<Rgba>().unwrap(),
            Rgba::new(255, 128, 0, 255)
        );
        assert_eq!(
            "#ff800040".parse::<Rgba>().unwrap(),
            Rgba::new(255, 128, 0, 64)
        );
        assert_eq!(Rgba::new(1, 2, 3, 4).to_string(), "#01020304");
        for bad in [
            "",
            "#",
            "FF8000",
            "#FF80",
            "#GG0000",
            "#FF8000F",
            "#é12345",
            "#FF8000FFFF",
        ] {
            assert!(bad.parse::<Rgba>().is_err(), "{bad}");
        }
    }

    #[test]
    fn serde_round_trip() {
        let json = serde_json::to_string(&Rgba::GREEN).unwrap();
        assert_eq!(json, "\"#00FF00FF\"");
        assert_eq!(serde_json::from_str::<Rgba>(&json).unwrap(), Rgba::GREEN);
        assert!(serde_json::from_str::<Rgba>("\"nope\"").is_err());
        assert!(serde_json::from_str::<Rgba>("5").is_err());
        assert_eq!(Rgba::BLACK.a, 255);
        assert_eq!(Rgba::WHITE.r, 255);
    }

    #[test]
    fn a_blend_is_exact_at_both_ends_and_a_clear_end_adds_no_tint() {
        let (a, b) = (Rgba::new(230, 40, 7, 255), Rgba::new(3, 90, 250, 128));
        assert_eq!(a.blend(b, 0.0), a);
        assert_eq!(a.blend(b, 1.0), b);
        let clear_blue = Rgba::new(0, 0, 255, 0);
        let half = a.blend(clear_blue, 0.5);
        assert_eq!((half.r, half.g, half.b, half.a), (230, 40, 7, 128));
        for step in 0..=255u8 {
            let grey = Rgba::new(step, step, step, 255);
            assert_eq!(grey.blend(grey, 0.3), grey);
        }
    }
}
