//! Text presets as project data. The renderer does not know presets: a preset is applied by
//! copying its style into the clip's own `TextContent` (with the preset id recorded), so a text
//! clip renders the same on any build and stays editable.

use reframe_core::TICKS_PER_SECOND;
use reframe_core::Ticks;
use reframe_core::color::Rgba;
use reframe_core::text::{Align, CharAnimation, Shadow, Stroke, TextBox, TextContent};
use reframe_fx::text::{Effect, TextAlign, Unit, presets};

use crate::error::{AppError, Result};
use crate::registries::unit_prefix;

/// The renderer's line height is `line_spacing * 1.2`.
const BASE_LINE_HEIGHT: f64 = 1.2;

/// The id a text clip's `char_animation` carries for an fx animation: `char_typewriter`.
pub fn char_animation_id(unit: Unit, effect: Effect) -> String {
    format!("{}_{}", unit_prefix(unit), effect.label().to_lowercase())
}

pub(crate) fn rgba(c: [u8; 4]) -> Rgba {
    Rgba::new(c[0], c[1], c[2], c[3])
}

fn align(a: TextAlign) -> Align {
    match a {
        TextAlign::Left => Align::Left,
        TextAlign::Right => Align::Right,
        TextAlign::Start | TextAlign::Center | TextAlign::Justify => Align::Center,
    }
}

/// A text clip's content in the style of `preset` (`None` is plain text), `size` pixels tall.
/// The text is truncated to the limit core accepts.
pub fn content_from_preset(text: &str, preset: Option<&str>, size: f64) -> Result<TextContent> {
    let mut content = TextContent::new(text);
    content.size = size;
    let Some(id) = preset else {
        return Ok(content);
    };
    let preset = presets::get(id)
        .ok_or_else(|| AppError::missing(format!("there is no text preset {id:?}")))?;
    let style = &preset.style;
    content.preset = Some(preset.id.to_owned());
    content.weight = style.weight;
    content.italic = style.italic;
    content.underline = style.underline;
    content.color = rgba(style.color);
    content.align = align(style.align);
    content.line_spacing = f64::from(style.line_height) / BASE_LINE_HEIGHT;
    content.letter_spacing = f64::from(style.letter_spacing) * size;
    content.stroke = style.stroke.map(|s| Stroke {
        color: rgba(s.color),
        width: f64::from(s.width),
    });
    content.shadow = style.shadow.map(|s| Shadow {
        color: rgba(s.color),
        dx: f64::from(s.dx),
        dy: f64::from(s.dy),
        blur: f64::from(s.blur),
    });
    content.background = style.background.map(|b| TextBox {
        color: rgba(b.color),
        padding: f64::from(b.padding),
        corner_radius: f64::from(b.radius),
    });
    content.char_animation = preset.animation.map(|a| CharAnimation {
        id: char_animation_id(a.unit, a.effect),
        stagger: Ticks((f64::from(a.stagger) * TICKS_PER_SECOND as f64) as i64),
    });
    content.validate().map_err(|field| {
        AppError::invalid(format!("the preset {id:?} gives an invalid {field}"))
    })?;
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_has_no_preset() {
        let c = content_from_preset("Hello", None, 80.0).unwrap();
        assert_eq!(c.text, "Hello");
        assert_eq!(c.size, 80.0);
        assert_eq!(c.preset, None);
    }

    #[test]
    fn every_preset_yields_valid_content() {
        for preset in presets::all() {
            let c = content_from_preset("Hi", Some(preset.id), 64.0)
                .unwrap_or_else(|e| panic!("{}: {e}", preset.id));
            assert_eq!(c.preset.as_deref(), Some(preset.id));
            assert_eq!(c.char_animation.is_some(), preset.animation.is_some());
        }
    }

    #[test]
    fn unknown_presets_are_not_found() {
        let error = content_from_preset("Hi", Some("nope"), 64.0).unwrap_err();
        assert!(matches!(error, AppError::NotFound(_)));
    }

    #[test]
    fn a_bold_preset_is_bold_and_animation_ids_are_prefixed() {
        let c = content_from_preset("Hi", Some("bold"), 64.0).unwrap();
        assert!(c.is_bold());
        assert_eq!(char_animation_id(Unit::Word, Effect::Pop), "word_pop");
        let animated = presets::all()
            .iter()
            .find(|p| p.animation.is_some())
            .unwrap();
        let c = content_from_preset("Hi", Some(animated.id), 64.0).unwrap();
        let a = c.char_animation.unwrap();
        assert!(
            a.id.starts_with("char_") || a.id.starts_with("word_") || a.id.starts_with("line_")
        );
    }

    #[test]
    fn align_mapping() {
        assert_eq!(align(TextAlign::Left), Align::Left);
        assert_eq!(align(TextAlign::Right), Align::Right);
        assert_eq!(align(TextAlign::Start), Align::Center);
        assert_eq!(align(TextAlign::Justify), Align::Center);
    }
}
