//! Text clips: the project's [`TextContent`] as an fx [`TextStyle`] and character animation.

use reframe_core::text::{Align, TextContent};
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_fx::text::{
    Background, Effect, FontSource, Shadow, Stroke, TextAlign, TextAnimation, TextStyle, Unit,
};

use crate::error::{RenderError, Result};

/// The family name that selects the bundled font (also used for anything unset).
pub const GENERIC_FAMILY: &str = "sans-serif";
/// Wrapping width as a fraction of the canvas width.
pub const WRAP_FRACTION: f64 = 0.9;
/// A character animation plays over the first second of the clip (or all of a shorter clip).
pub const ANIMATION_WINDOW: Ticks = Ticks(TICKS_PER_SECOND);

fn rgba(c: reframe_core::Rgba) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

/// Converts to the fx style at canvas `scale` (the preview scale): every pixel quantity scales,
/// so the preview is the same layout as the export. Values are clamped to fx's accepted ranges.
///
/// - `font_family` `"sans-serif"` selects the bundled font; other names are looked up and fall
///   back to it.
/// - `bold` is weight 700, otherwise 400. `line_spacing` multiplies the 1.2 line height.
/// - `letter_spacing` is in pixels and becomes `letter_spacing / size` em.
/// - Text wraps at 90% of the canvas width.
pub fn style(content: &TextContent, scale: f64, canvas_width: u32) -> TextStyle {
    let size = (content.size * scale).clamp(1.0, 1024.0);
    let px = |v: f64, max: f64| (v * scale).clamp(0.0, max) as f32;
    let offset = |v: f64| (v * scale).clamp(-512.0, 512.0) as f32;
    TextStyle {
        font: if content.font_family == GENERIC_FAMILY || content.font_family.trim().is_empty() {
            FontSource::Bundled
        } else {
            FontSource::Family(content.font_family.clone())
        },
        size: size as f32,
        weight: if content.bold { 700 } else { 400 },
        italic: content.italic,
        color: rgba(content.color),
        stroke: content.stroke.map(|s| Stroke {
            width: px(s.width, 64.0),
            color: rgba(s.color),
        }),
        shadow: content.shadow.map(|s| Shadow {
            dx: offset(s.dx),
            dy: offset(s.dy),
            blur: px(s.blur, 128.0),
            color: rgba(s.color),
        }),
        background: content.background.map(|b| Background {
            color: rgba(b.color),
            padding: px(b.padding, 512.0),
            radius: px(b.corner_radius, 512.0),
        }),
        align: match content.align {
            Align::Left => TextAlign::Left,
            Align::Center => TextAlign::Center,
            Align::Right => TextAlign::Right,
        },
        line_height: (1.2 * content.line_spacing).clamp(0.5, 4.0) as f32,
        letter_spacing: (content.letter_spacing * scale / size).clamp(-0.5, 2.0) as f32,
        underline: content.underline,
        max_width: Some((f64::from(canvas_width) * WRAP_FRACTION).clamp(1.0, 16_000.0) as f32),
    }
}

/// Parses a character-animation id: an effect name (`typewriter`, `fade`, `bounce`, `slide`,
/// `pop`, `wave`, `glitch`) optionally prefixed by the unit and an underscore (`char_`, `word_`,
/// `line_`); the unit defaults to characters.
pub fn parse_animation(clip: u64, id: &str) -> Result<(Unit, Effect)> {
    let unknown = || RenderError::UnknownTextAnimation {
        clip,
        id: id.to_owned(),
    };
    let (unit, name) = match id.split_once('_') {
        Some(("char", rest)) => (Unit::Character, rest),
        Some(("word", rest)) => (Unit::Word, rest),
        Some(("line", rest)) => (Unit::Line, rest),
        _ => (Unit::Character, id),
    };
    let effect = match name {
        "typewriter" => Effect::Typewriter,
        "fade" => Effect::Fade,
        "bounce" => Effect::Bounce,
        "slide" => Effect::Slide,
        "pop" => Effect::Pop,
        "wave" => Effect::Wave,
        "glitch" => Effect::Glitch,
        _ => return Err(unknown()),
    };
    Ok((unit, effect))
}

/// The fx animation for a text clip and its progress at clip-relative `rel`. The animation runs
/// over [`ANIMATION_WINDOW`] (shorter if the clip is); `stagger` becomes the fraction of that
/// window spent staggering element starts.
pub fn animation(
    clip: u64,
    content: &TextContent,
    clip_duration: Ticks,
    rel: Ticks,
) -> Result<Option<(TextAnimation, f32)>> {
    let Some(spec) = &content.char_animation else {
        return Ok(None);
    };
    let (unit, effect) = parse_animation(clip, &spec.id)?;
    let window = ANIMATION_WINDOW.0.min(clip_duration.0).max(1);
    let progress = (rel.0.max(0) as f64 / window as f64).clamp(0.0, 1.0) as f32;
    let stagger = (spec.stagger.0.max(0) as f64 / window as f64).clamp(0.0, 0.95) as f32;
    Ok(Some((
        TextAnimation {
            stagger,
            seed: clip,
            ..TextAnimation::new(unit, effect)
        },
        progress,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::Rgba;
    use reframe_core::text::{CharAnimation, TextBox};

    #[test]
    fn style_maps_every_field_and_scales_pixels() {
        let mut t = TextContent::new("hi");
        t.size = 100.0;
        t.bold = true;
        t.italic = true;
        t.underline = true;
        t.color = Rgba::new(1, 2, 3, 4);
        t.align = Align::Right;
        t.line_spacing = 2.0;
        t.letter_spacing = 10.0;
        t.font_family = "Inter".to_owned();
        t.stroke = Some(reframe_core::text::Stroke {
            color: Rgba::new(9, 9, 9, 255),
            width: 4.0,
        });
        t.shadow = Some(reframe_core::text::Shadow {
            color: Rgba::BLACK,
            dx: 2.0,
            dy: -3.0,
            blur: 6.0,
        });
        t.background = Some(TextBox {
            color: Rgba::WHITE,
            padding: 8.0,
            corner_radius: 4.0,
        });
        let s = style(&t, 0.5, 1000);
        assert_eq!(s.font, FontSource::Family("Inter".to_owned()));
        assert_eq!(
            (s.size, s.weight, s.italic, s.underline),
            (50.0, 700, true, true)
        );
        assert_eq!(s.color, [1, 2, 3, 4]);
        assert_eq!(s.align, TextAlign::Right);
        assert!((s.line_height - 2.4).abs() < 1e-6);
        assert!((s.letter_spacing - 0.1).abs() < 1e-6);
        assert_eq!(s.stroke.map(|v| v.width), Some(2.0));
        let sh = s.shadow.unwrap();
        assert_eq!((sh.dx, sh.dy, sh.blur), (1.0, -1.5, 3.0));
        let bg = s.background.unwrap();
        assert_eq!((bg.padding, bg.radius), (4.0, 2.0));
        assert_eq!(s.max_width, Some(900.0));
        assert!(s.validate().is_ok());
    }

    #[test]
    fn defaults_use_the_bundled_font_and_clamp_extremes() {
        let mut t = TextContent::new("x");
        assert_eq!(style(&t, 1.0, 100).font, FontSource::Bundled);
        t.font_family = "  ".to_owned();
        assert_eq!(style(&t, 1.0, 100).font, FontSource::Bundled);
        t.size = 4000.0;
        t.letter_spacing = 1e6;
        t.line_spacing = 10.0;
        let s = style(&t, 1.0, 100);
        assert_eq!(s.size, 1024.0);
        assert_eq!(s.letter_spacing, 2.0);
        assert_eq!(s.line_height, 4.0);
        assert!(s.validate().is_ok());
        t.size = 1.0;
        t.letter_spacing = -1e6;
        assert_eq!(style(&t, 0.05, 100).size, 1.0);
        assert_eq!(style(&t, 1.0, 100).letter_spacing, -0.5);
    }

    #[test]
    fn animation_ids_parse_with_optional_units() {
        assert_eq!(
            parse_animation(1, "pop").unwrap(),
            (Unit::Character, Effect::Pop)
        );
        assert_eq!(
            parse_animation(1, "word_fade").unwrap(),
            (Unit::Word, Effect::Fade)
        );
        assert_eq!(
            parse_animation(1, "line_slide").unwrap(),
            (Unit::Line, Effect::Slide)
        );
        assert_eq!(
            parse_animation(1, "char_wave").unwrap(),
            (Unit::Character, Effect::Wave)
        );
        for name in ["typewriter", "bounce", "glitch"] {
            assert!(parse_animation(1, name).is_ok());
        }
        for bad in ["", "nope", "word_nope", "para_fade", "_fade"] {
            assert!(matches!(
                parse_animation(9, bad),
                Err(RenderError::UnknownTextAnimation { clip: 9, .. })
            ));
        }
    }

    #[test]
    fn animation_progress_runs_over_the_first_second() {
        let mut t = TextContent::new("hello");
        assert!(
            animation(1, &t, Ticks(TICKS_PER_SECOND * 5), Ticks(0))
                .unwrap()
                .is_none()
        );
        t.char_animation = Some(CharAnimation {
            id: "fade".to_owned(),
            stagger: Ticks(TICKS_PER_SECOND / 4),
        });
        let d = Ticks(TICKS_PER_SECOND * 5);
        let (a, p) = animation(1, &t, d, Ticks(TICKS_PER_SECOND / 2))
            .unwrap()
            .unwrap();
        assert!((p - 0.5).abs() < 1e-6 && (a.stagger - 0.25).abs() < 1e-6);
        assert_eq!(a.seed, 1);
        let (_, end) = animation(1, &t, d, Ticks(TICKS_PER_SECOND * 3))
            .unwrap()
            .unwrap();
        assert_eq!(end, 1.0);
        let (_, start) = animation(1, &t, d, Ticks(-5)).unwrap().unwrap();
        assert_eq!(start, 0.0);
        let short = Ticks(TICKS_PER_SECOND / 2);
        let (s, p) = animation(1, &t, short, short).unwrap().unwrap();
        assert_eq!(p, 1.0);
        assert_eq!(s.stagger, 0.5);
        t.char_animation = Some(CharAnimation {
            id: "x".to_owned(),
            stagger: Ticks(0),
        });
        assert!(animation(1, &t, d, Ticks(0)).is_err());
        t.char_animation = Some(CharAnimation {
            id: "fade".to_owned(),
            stagger: Ticks(TICKS_PER_SECOND * 100),
        });
        assert_eq!(
            animation(1, &t, d, Ticks(0)).unwrap().unwrap().0.stagger,
            0.95
        );
    }
}
