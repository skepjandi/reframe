//! Text clip content and style.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::effects::valid_identifier;
use crate::time::Ticks;
use crate::visual::{FieldResult, check, in_range};

pub const MAX_TEXT_CHARS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub color: Rgba,
    pub width: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    pub color: Rgba,
    pub dx: f64,
    pub dy: f64,
    pub blur: f64,
}

impl Shadow {
    pub(crate) fn validate(&self, field: &'static str) -> FieldResult {
        let ok = in_range(self.dx, -2000.0, 2000.0)
            && in_range(self.dy, -2000.0, 2000.0)
            && in_range(self.blur, 0.0, 500.0);
        check(ok, field)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextBox {
    pub color: Rgba,
    pub padding: f64,
    pub corner_radius: f64,
}

/// Per-character animation: a preset id the engine defines and the time between characters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CharAnimation {
    pub id: String,
    pub stagger: Ticks,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextContent {
    pub text: String,
    #[serde(default = "default_family")]
    pub font_family: String,
    /// Height in canvas pixels.
    #[serde(default = "default_size")]
    pub size: f64,
    #[serde(default = "white")]
    pub color: Rgba,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<TextBox>,
    #[serde(default)]
    pub align: Align,
    /// Extra space between characters, in canvas pixels.
    #[serde(default)]
    pub letter_spacing: f64,
    /// Multiplier on the font's line height.
    #[serde(default = "one")]
    pub line_spacing: f64,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_animation: Option<CharAnimation>,
}

fn default_family() -> String {
    "sans-serif".to_owned()
}

fn default_size() -> f64 {
    64.0
}

fn white() -> Rgba {
    Rgba::WHITE
}

fn one() -> f64 {
    1.0
}

impl TextContent {
    pub fn new(text: &str) -> TextContent {
        TextContent {
            text: text.to_owned(),
            font_family: default_family(),
            size: default_size(),
            color: Rgba::WHITE,
            stroke: None,
            shadow: None,
            background: None,
            align: Align::Center,
            letter_spacing: 0.0,
            line_spacing: 1.0,
            bold: false,
            italic: false,
            underline: false,
            preset: None,
            char_animation: None,
        }
    }

    pub fn validate(&self) -> FieldResult {
        check(self.text.chars().count() <= MAX_TEXT_CHARS, "text.text")?;
        let family = self.font_family.chars().count();
        check(
            (1..=100).contains(&family) && !self.font_family.contains('\0'),
            "text.font_family",
        )?;
        check(in_range(self.size, 1.0, 4000.0), "text.size")?;
        check(
            in_range(self.letter_spacing, -1000.0, 1000.0),
            "text.letter_spacing",
        )?;
        check(in_range(self.line_spacing, 0.1, 10.0), "text.line_spacing")?;
        if let Some(stroke) = &self.stroke {
            check(in_range(stroke.width, 0.0, 500.0), "text.stroke")?;
        }
        if let Some(shadow) = &self.shadow {
            shadow.validate("text.shadow")?;
        }
        if let Some(background) = &self.background {
            let ok = in_range(background.padding, 0.0, 1000.0)
                && in_range(background.corner_radius, 0.0, 1000.0);
            check(ok, "text.background")?;
        }
        if let Some(preset) = &self.preset {
            check(valid_identifier(preset), "text.preset")?;
        }
        if let Some(animation) = &self.char_animation {
            check(valid_identifier(&animation.id), "text.char_animation")?;
            check(animation.stagger >= Ticks::ZERO, "text.char_animation")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate_and_round_trip() {
        let t = TextContent::new("Hello");
        assert_eq!(t.validate(), Ok(()));
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<TextContent>(&json).unwrap(), t);
        assert_eq!(
            serde_json::from_str::<TextContent>(r#"{"text":"x"}"#)
                .unwrap()
                .size,
            64.0
        );
        assert_eq!(Align::default(), Align::Center);
    }

    #[test]
    fn every_bound_is_enforced() {
        let with = |f: &dyn Fn(&mut TextContent)| {
            let mut t = TextContent::new("a");
            f(&mut t);
            t.validate()
        };
        let rgba = Rgba::BLACK;
        assert_eq!(with(&|t| t.text = "é".repeat(MAX_TEXT_CHARS)), Ok(()));
        assert_eq!(
            with(&|t| t.text = "é".repeat(MAX_TEXT_CHARS + 1)),
            Err("text.text")
        );
        assert_eq!(
            with(&|t| t.font_family = String::new()),
            Err("text.font_family")
        );
        assert_eq!(
            with(&|t| t.font_family = "a\0".into()),
            Err("text.font_family")
        );
        assert_eq!(
            with(&|t| t.font_family = "a".repeat(101)),
            Err("text.font_family")
        );
        assert_eq!(with(&|t| t.size = 0.5), Err("text.size"));
        assert_eq!(with(&|t| t.size = f64::NAN), Err("text.size"));
        assert_eq!(
            with(&|t| t.letter_spacing = 5000.0),
            Err("text.letter_spacing")
        );
        assert_eq!(with(&|t| t.line_spacing = 0.0), Err("text.line_spacing"));
        assert_eq!(
            with(&|t| t.stroke = Some(Stroke {
                color: rgba,
                width: -1.0
            })),
            Err("text.stroke")
        );
        assert_eq!(
            with(&|t| t.stroke = Some(Stroke {
                color: rgba,
                width: 2.0
            })),
            Ok(())
        );
        assert_eq!(
            with(&|t| t.shadow = Some(Shadow {
                color: rgba,
                dx: 1.0,
                dy: 1.0,
                blur: 600.0
            })),
            Err("text.shadow")
        );
        assert_eq!(
            with(&|t| t.shadow = Some(Shadow {
                color: rgba,
                dx: 1.0,
                dy: 1.0,
                blur: 4.0
            })),
            Ok(())
        );
        assert_eq!(
            with(&|t| t.background = Some(TextBox {
                color: rgba,
                padding: -1.0,
                corner_radius: 0.0
            })),
            Err("text.background")
        );
        assert_eq!(
            with(&|t| t.background = Some(TextBox {
                color: rgba,
                padding: 8.0,
                corner_radius: 4.0
            })),
            Ok(())
        );
        assert_eq!(
            with(&|t| t.preset = Some("bad id".into())),
            Err("text.preset")
        );
        assert_eq!(with(&|t| t.preset = Some("title.bold".into())), Ok(()));
        let animation = |id: &str, s: i64| CharAnimation {
            id: id.into(),
            stagger: Ticks(s),
        };
        assert_eq!(
            with(&|t| t.char_animation = Some(animation("typewriter", 5))),
            Ok(())
        );
        assert_eq!(
            with(&|t| t.char_animation = Some(animation("bad id", 5))),
            Err("text.char_animation")
        );
        assert_eq!(
            with(&|t| t.char_animation = Some(animation("a", -5))),
            Err("text.char_animation")
        );
    }
}
