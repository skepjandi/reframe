//! Text clips: the project's [`TextContent`] as an fx [`TextStyle`] and character animation.

use reframe_core::motion::{Motion, Parts, Pieces as MovingParts, Side};
use reframe_core::text::{Align, TextContent};
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_fx::text::{
    Background, Edge, Effect, FontSource, Piece, Pieces, RenderedText, Shadow, Stroke, TextAlign,
    TextAnimation, TextStyle, Unit, element_state, render_text_animated_detailed,
    render_text_detailed, render_text_in_pieces,
};

use crate::error::Result;
use crate::look;

/// The family name that selects the bundled font (also used for anything unset).
pub const GENERIC_FAMILY: &str = "sans-serif";
/// Wrapping width as a fraction of the canvas width.
pub const WRAP_FRACTION: f64 = 0.9;
/// A character animation plays over the first second of the clip (or all of a shorter clip).
pub const ANIMATION_WINDOW: Ticks = Ticks(TICKS_PER_SECOND);

pub(crate) fn rgba(c: reframe_core::Rgba) -> [u8; 4] {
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
/// `line_`); the unit defaults to characters. `None` when this build has no such effect.
pub fn parse_animation(id: &str) -> Option<(Unit, Effect)> {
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
        _ => return None,
    };
    Some((unit, effect))
}

/// The fx animation for a text clip and its progress at clip-relative `rel`. The animation runs
/// over [`ANIMATION_WINDOW`] (shorter if the clip is); `stagger` becomes the fraction of that
/// window spent staggering element starts.
pub fn animation(
    clip: u64,
    content: &TextContent,
    clip_duration: Ticks,
    rel: Ticks,
) -> Option<(TextAnimation, f32)> {
    let spec = content.char_animation.as_ref()?;
    let (unit, effect) = parse_animation(&spec.id)?;
    let window = ANIMATION_WINDOW.0.min(clip_duration.0).max(1);
    let progress = (rel.0.max(0) as f64 / window as f64).clamp(0.0, 1.0) as f32;
    let stagger = (spec.stagger.0.max(0) as f64 / window as f64).clamp(0.0, 0.95) as f32;
    Some((
        TextAnimation {
            stagger,
            seed: clip,
            ..TextAnimation::new(unit, effect)
        },
        progress,
    ))
}

/// How big one letter counts as for its movements: a slide of half a frame is five letters long.
const LETTER_FRAME: f64 = 10.0;

fn unit(over: Parts) -> Unit {
    match over {
        Parts::Letters | Parts::Children => Unit::Character,
        Parts::Words => Unit::Word,
        Parts::Lines => Unit::Line,
    }
}

/// `size` is that of the letters and `scale` that of the canvas, both in pixels.
fn piece(motion: &Motion, size: f64, scale: f64) -> Piece {
    let frame = size * LETTER_FRAME;
    let along = motion.along.map(|v| v * scale);
    let shift = motion.shift.map(|v| v * frame);
    // Farther than this nothing is seen of it.
    let far = frame * 2.0;
    Piece {
        alpha: motion.opacity as f32,
        offset: [0, 1].map(|i| (shift[i] + along[i]).clamp(-far, far) as f32),
        scale: motion.scale.clamp(0.0, 20.0) as f32,
        rotation: motion.rotation as f32,
        blur: (motion.blur * frame).min(size) as f32,
        wipe: look::wiped(motion).map(|wipe| {
            let edge = match wipe.from {
                Side::Left => Edge::Left,
                Side::Right => Edge::Right,
                Side::Top => Edge::Top,
                Side::Bottom => Edge::Bottom,
            };
            (edge, wipe.shown as f32)
        }),
    }
}

/// Draws text with what moves its letters, words and lines at this moment.
pub(crate) fn draw(
    style: &TextStyle,
    text: &str,
    animation: Option<(TextAnimation, f32)>,
    pieces: &[MovingParts<'_>],
    scale: f64,
) -> Result<RenderedText> {
    if pieces.is_empty() {
        return Ok(match animation {
            Some((animation, progress)) => {
                render_text_animated_detailed(style, text, &animation, progress)?
            }
            None => render_text_detailed(style, text)?,
        });
    }
    let size = f64::from(style.size);
    let of_text = animation.map(|(animation, progress)| {
        let at = move |i, n| element_state(&animation, i, n, progress).piece(style.size);
        (
            animation.unit,
            Box::new(at) as Box<dyn Fn(usize, usize) -> Piece>,
        )
    });
    let of_clip = pieces.iter().map(|parts| {
        let at = move |i, n| piece(&parts.motion(i, n), size, scale);
        (
            unit(parts.over),
            Box::new(at) as Box<dyn Fn(usize, usize) -> Piece>,
        )
    });
    let layers: Vec<_> = of_text.into_iter().chain(of_clip).collect();
    let layers: Vec<Pieces<'_>> = layers
        .iter()
        .map(|(unit, at)| Pieces { unit: *unit, at })
        .collect();
    Ok(render_text_in_pieces(style, text, &layers)?)
}

/// A picture whose middle is that of the text at rest, because a clip is placed by its middle.
/// `whole` keeps the letters that are outside of the resting text's picture.
pub(crate) fn about_its_middle(drawn: &RenderedText, whole: bool) -> Result<Frame> {
    let (frame, rest) = (&drawn.frame, drawn.at_rest);
    let room = |before: i32, own: u32, side: u32| {
        let after = i64::from(side) - i64::from(before) - i64::from(own);
        match whole {
            true => i64::from(before).max(after).max(0),
            false => 0,
        }
    };
    let across = room(rest.x, rest.width, frame.width());
    let down = room(rest.y, rest.height, frame.height());
    let width = i64::from(rest.width) + 2 * across;
    let mut out = Frame::new(width as u32, (i64::from(rest.height) + 2 * down) as u32)?;
    let (left, top) = (across - i64::from(rest.x), down - i64::from(rest.y));
    let columns = left.max(0)..(left + i64::from(frame.width())).min(width);
    if columns.is_empty() {
        return Ok(out);
    }
    let bytes = |x: i64| x as usize * 4;
    let rows = out.data_mut().chunks_exact_mut(bytes(width)).enumerate();
    for (y, row) in rows {
        let from = y as i64 - top;
        if (0..i64::from(frame.height())).contains(&from) {
            let start = bytes(from * i64::from(frame.width()) + columns.start - left);
            let row = &mut row[bytes(columns.start)..bytes(columns.end)];
            row.copy_from_slice(&frame.data()[start..start + row.len()]);
        }
    }
    Ok(out)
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
        assert_eq!(parse_animation("pop"), Some((Unit::Character, Effect::Pop)));
        assert_eq!(
            parse_animation("word_fade"),
            Some((Unit::Word, Effect::Fade))
        );
        assert_eq!(
            parse_animation("line_slide"),
            Some((Unit::Line, Effect::Slide))
        );
        assert_eq!(
            parse_animation("char_wave"),
            Some((Unit::Character, Effect::Wave))
        );
        for name in ["typewriter", "bounce", "glitch"] {
            assert!(parse_animation(name).is_some());
        }
        for bad in ["", "nope", "word_nope", "para_fade", "_fade"] {
            assert_eq!(parse_animation(bad), None, "{bad}");
        }
    }

    #[test]
    fn animation_progress_runs_over_the_first_second() {
        let mut t = TextContent::new("hello");
        assert!(animation(1, &t, Ticks(TICKS_PER_SECOND * 5), Ticks(0)).is_none());
        t.char_animation = Some(CharAnimation {
            id: "fade".to_owned(),
            stagger: Ticks(TICKS_PER_SECOND / 4),
        });
        let d = Ticks(TICKS_PER_SECOND * 5);
        let (a, p) = animation(1, &t, d, Ticks(TICKS_PER_SECOND / 2)).unwrap();
        assert!((p - 0.5).abs() < 1e-6 && (a.stagger - 0.25).abs() < 1e-6);
        assert_eq!(a.seed, 1);
        let (_, end) = animation(1, &t, d, Ticks(TICKS_PER_SECOND * 3)).unwrap();
        assert_eq!(end, 1.0);
        let (_, start) = animation(1, &t, d, Ticks(-5)).unwrap();
        assert_eq!(start, 0.0);
        let short = Ticks(TICKS_PER_SECOND / 2);
        let (s, p) = animation(1, &t, short, short).unwrap();
        assert_eq!(p, 1.0);
        assert_eq!(s.stagger, 0.5);
        t.char_animation = Some(CharAnimation {
            id: "x".to_owned(),
            stagger: Ticks(0),
        });
        assert!(animation(1, &t, d, Ticks(0)).is_none());
        t.char_animation = Some(CharAnimation {
            id: "fade".to_owned(),
            stagger: Ticks(TICKS_PER_SECOND * 100),
        });
        assert_eq!(animation(1, &t, d, Ticks(0)).unwrap().0.stagger, 0.95);
    }
}
