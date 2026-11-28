//! Original text presets: a [`TextStyle`] plus an optional animation, for the UI to enumerate.
//! Presets use the bundled font; the caller sets `size` (and `max_width`) to fit the project.

use std::sync::OnceLock;

use super::{Background, Effect, Shadow, Stroke, TextAlign, TextAnimation, TextStyle, Unit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetCategory {
    Basic,
    Outline,
    Glow,
    Label,
    Animated,
}

impl PresetCategory {
    pub fn label(self) -> &'static str {
        match self {
            PresetCategory::Basic => "Basic",
            PresetCategory::Outline => "Outline",
            PresetCategory::Glow => "Glow",
            PresetCategory::Label => "Label",
            PresetCategory::Animated => "Animated",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub category: PresetCategory,
    pub style: TextStyle,
    pub animation: Option<TextAnimation>,
}

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn style(f: impl FnOnce(&mut TextStyle)) -> TextStyle {
    let mut s = TextStyle::default();
    f(&mut s);
    s
}

fn stroke(width: f32, color: [u8; 4]) -> Option<Stroke> {
    Some(Stroke { width, color })
}

fn shadow(dx: f32, dy: f32, blur: f32, color: [u8; 4]) -> Option<Shadow> {
    Some(Shadow {
        dx,
        dy,
        blur,
        color,
    })
}

fn boxed(color: [u8; 4], padding: f32, radius: f32) -> Option<Background> {
    Some(Background {
        color,
        padding,
        radius,
    })
}

fn anim(unit: Unit, effect: Effect, stagger: f32, seed: u64) -> Option<TextAnimation> {
    Some(TextAnimation {
        unit,
        effect,
        stagger,
        seed,
    })
}

fn glow(color: [u8; 4]) -> TextStyle {
    style(|s| {
        s.weight = 700;
        s.color = color;
        s.shadow = shadow(0.0, 0.0, 10.0, color);
    })
}

/// Every preset, in display order.
pub fn all() -> &'static [TextPreset] {
    static ALL: OnceLock<Vec<TextPreset>> = OnceLock::new();
    ALL.get_or_init(|| {
        use PresetCategory as C;
        let p = |id, name, category, style, animation| TextPreset {
            id,
            name,
            category,
            style,
            animation,
        };
        vec![
            p("plain", "Plain", C::Basic, style(|_| {}), None),
            p("bold", "Bold", C::Basic, style(|s| s.weight = 700), None),
            p(
                "italic",
                "Italic",
                C::Basic,
                style(|s| s.italic = true),
                None,
            ),
            p(
                "headline",
                "Headline",
                C::Basic,
                style(|s| {
                    s.weight = 700;
                    s.size = 72.0;
                    s.letter_spacing = -0.02;
                    s.line_height = 1.05;
                }),
                None,
            ),
            p(
                "spaced_caps",
                "Spaced",
                C::Basic,
                style(|s| {
                    s.letter_spacing = 0.3;
                    s.weight = 700;
                }),
                None,
            ),
            p(
                "underlined",
                "Underlined",
                C::Basic,
                style(|s| s.underline = true),
                None,
            ),
            p(
                "subtitle",
                "Subtitle",
                C::Outline,
                style(|s| {
                    s.weight = 700;
                    s.stroke = stroke(3.0, BLACK);
                    s.align = TextAlign::Center;
                }),
                None,
            ),
            p(
                "comic",
                "Comic Pop",
                C::Outline,
                style(|s| {
                    s.weight = 700;
                    s.color = [255, 214, 10, 255];
                    s.stroke = stroke(6.0, BLACK);
                    s.shadow = shadow(4.0, 4.0, 0.0, [0, 0, 0, 200]);
                }),
                None,
            ),
            p(
                "outline_red",
                "Red Outline",
                C::Outline,
                style(|s| {
                    s.weight = 700;
                    s.stroke = stroke(4.0, [214, 40, 40, 255]);
                }),
                None,
            ),
            p(
                "hard_shadow",
                "Hard Shadow",
                C::Outline,
                style(|s| {
                    s.weight = 700;
                    s.shadow = shadow(5.0, 5.0, 0.0, [0, 0, 0, 230]);
                }),
                None,
            ),
            p(
                "soft_shadow",
                "Soft Shadow",
                C::Outline,
                style(|s| {
                    s.shadow = shadow(0.0, 4.0, 8.0, [0, 0, 0, 180]);
                }),
                None,
            ),
            p(
                "neon_blue",
                "Neon Blue",
                C::Glow,
                glow([80, 190, 255, 255]),
                None,
            ),
            p(
                "neon_pink",
                "Neon Pink",
                C::Glow,
                glow([255, 90, 200, 255]),
                None,
            ),
            p(
                "neon_green",
                "Neon Green",
                C::Glow,
                glow([110, 255, 140, 255]),
                None,
            ),
            p(
                "label_dark",
                "Dark Label",
                C::Label,
                style(|s| {
                    s.background = boxed([20, 20, 24, 220], 14.0, 10.0);
                    s.align = TextAlign::Center;
                }),
                None,
            ),
            p(
                "label_light",
                "Light Label",
                C::Label,
                style(|s| {
                    s.color = [24, 24, 28, 255];
                    s.background = boxed([245, 245, 240, 240], 14.0, 10.0);
                    s.weight = 700;
                }),
                None,
            ),
            p(
                "label_pill",
                "Pill",
                C::Label,
                style(|s| {
                    s.weight = 700;
                    s.background = boxed([255, 77, 94, 255], 18.0, 512.0);
                }),
                None,
            ),
            p(
                "label_stamp",
                "Stamp",
                C::Label,
                style(|s| {
                    s.weight = 700;
                    s.letter_spacing = 0.15;
                    s.color = [230, 60, 60, 255];
                    s.stroke = stroke(2.0, [230, 60, 60, 255]);
                    s.background = boxed([0, 0, 0, 0], 12.0, 4.0);
                }),
                None,
            ),
            p(
                "typewriter",
                "Typewriter",
                C::Animated,
                style(|_| {}),
                anim(Unit::Character, Effect::Typewriter, 0.0, 0),
            ),
            p(
                "fade_chars",
                "Fade In",
                C::Animated,
                style(|_| {}),
                anim(Unit::Character, Effect::Fade, 0.7, 0),
            ),
            p(
                "bounce_chars",
                "Bounce",
                C::Animated,
                style(|s| s.weight = 700),
                anim(Unit::Character, Effect::Bounce, 0.7, 0),
            ),
            p(
                "slide_words",
                "Slide Words",
                C::Animated,
                style(|_| {}),
                anim(Unit::Word, Effect::Slide, 0.6, 0),
            ),
            p(
                "pop_words",
                "Pop Words",
                C::Animated,
                style(|s| s.weight = 700),
                anim(Unit::Word, Effect::Pop, 0.6, 0),
            ),
            p(
                "wave_chars",
                "Wave",
                C::Animated,
                style(|s| s.weight = 700),
                anim(Unit::Character, Effect::Wave, 0.0, 0),
            ),
            p(
                "glitch_chars",
                "Glitch",
                C::Animated,
                style(|s| {
                    s.weight = 700;
                    s.shadow = shadow(3.0, 0.0, 0.0, [0, 255, 255, 160]);
                }),
                anim(Unit::Character, Effect::Glitch, 0.3, 7),
            ),
            p(
                "rise_lines",
                "Rise Lines",
                C::Animated,
                style(|s| s.align = TextAlign::Center),
                anim(Unit::Line, Effect::Slide, 0.5, 0),
            ),
        ]
    })
}

pub fn get(id: &str) -> Option<&'static TextPreset> {
    all().iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn at_least_twenty_unique_valid_presets() {
        assert!(all().len() >= 20);
        let ids: BTreeSet<_> = all().iter().map(|p| p.id).collect();
        let names: BTreeSet<_> = all().iter().map(|p| p.name).collect();
        assert_eq!(ids.len(), all().len());
        assert_eq!(names.len(), all().len());
        for p in all() {
            p.style
                .validate()
                .unwrap_or_else(|e| panic!("{}: {e}", p.id));
            if let Some(a) = &p.animation {
                a.validate().unwrap_or_else(|e| panic!("{}: {e}", p.id));
            }
            assert!(!p.category.label().is_empty());
        }
        assert!(all().iter().any(|p| p.animation.is_some()));
    }

    #[test]
    fn every_preset_renders_visible_text() {
        for p in all() {
            let rendered = super::super::render_text_detailed(&p.style, "Reframe 123").unwrap();
            assert!(rendered.ink.is_some(), "{}", p.id);
            if let Some(a) = &p.animation {
                let frame =
                    super::super::render_text_animated(&p.style, "Reframe 123", a, 1.0).unwrap();
                assert!(
                    frame.data().as_chunks::<4>().0.iter().any(|px| px[3] > 0),
                    "{}",
                    p.id
                );
            }
        }
    }

    #[test]
    fn lookup() {
        assert_eq!(get("neon_blue").unwrap().name, "Neon Blue");
        assert!(get("nope").is_none());
    }
}
