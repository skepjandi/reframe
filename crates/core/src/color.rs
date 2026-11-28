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
}
