//! Text clip content and style.

mod count;

use serde::{Deserialize, Serialize};

use crate::brand::TypeRole;
use crate::color::Rgba;
use crate::effects::valid_identifier;
use crate::graphic::path::Path;
use crate::graphic::{Paint, Place, TextFit};
use crate::time::Ticks;
use crate::visual::{FieldResult, check, in_range, is_default};

pub const MAX_TEXT_CHARS: usize = 10_000;
pub const MAX_SPANS: usize = 500;
pub const MAX_OUTLINES: usize = 8;
/// Weights as in CSS: 400 is regular, 700 bold. A font has some of them, or all.
pub const WEIGHTS: std::ops::RangeInclusive<u16> = 100..=900;
pub const REGULAR: u16 = 400;
pub const BOLD: u16 = 700;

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

/// Letters that look different from the rest. What is absent is as in the rest of the text.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Span {
    /// The first letter and the one after the last, counted in Unicode characters.
    pub from: usize,
    pub to: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Times the size of the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgba>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter_spacing: Option<f64>,
    /// A box behind these letters on every line they are on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<TextBox>,
}

impl Span {
    pub fn new(from: usize, to: usize) -> Span {
        Span {
            from,
            to,
            ..Span::default()
        }
    }
}

/// The box of a text clip, in canvas pixels. A text in a graphic has the box of its node instead.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextArea {
    pub width: f64,
    /// Absent: as high as the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub vertical: Place,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: TextFit,
}

/// A line that the text stands on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextPath {
    /// SVG path data, in canvas pixels or the units of the graphic.
    pub data: String,
    /// Moves the text along, in parts of the length. `align` says where it is without this.
    #[serde(default, skip_serializing_if = "is_default")]
    pub offset: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextContent {
    pub text: String,
    #[serde(default = "default_family")]
    pub font_family: String,
    /// Takes font and weight from the brand kit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<TypeRole>,
    /// Height in canvas pixels.
    #[serde(default = "default_size")]
    pub size: f64,
    #[serde(default = "white")]
    pub color: Rgba,
    /// A gradient over the whole text, in place of `color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Paint>,
    #[serde(default = "regular", skip_serializing_if = "is_regular")]
    pub weight: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
    /// More outlines around `stroke`, each outside of the one before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outlines: Vec<Stroke>,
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
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_animation: Option<CharAnimation>,
    /// In their order, without overlaps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<TextArea>,
    /// What does not fit into this many lines ends in an ellipsis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u16>,
    /// Breaks lines so that they are about as long as each other.
    #[serde(default, skip_serializing_if = "is_default")]
    pub balance: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<TextPath>,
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

fn regular() -> u16 {
    REGULAR
}

fn is_regular(weight: &u16) -> bool {
    *weight == REGULAR
}

fn one() -> f64 {
    1.0
}

impl TextContent {
    /// Whether builds before format version 8 cannot read it.
    pub(crate) fn needs_v8(&self) -> bool {
        self.fill.as_ref().is_some_and(Paint::needs_v8)
    }

    pub fn new(text: &str) -> TextContent {
        TextContent {
            text: text.to_owned(),
            font_family: default_family(),
            role: None,
            size: default_size(),
            color: Rgba::WHITE,
            fill: None,
            weight: REGULAR,
            stroke: None,
            outlines: Vec::new(),
            shadow: None,
            background: None,
            align: Align::Center,
            letter_spacing: 0.0,
            line_spacing: 1.0,
            italic: false,
            underline: false,
            preset: None,
            char_animation: None,
            spans: Vec::new(),
            area: None,
            max_lines: None,
            balance: false,
            path: None,
        }
    }

    /// Changes the words. Spans stay on the letters they were on: what is typed into one, or at its
    /// end, joins it, and a word put in place of another looks like it.
    pub fn set_text(&mut self, text: &str) {
        let old: Vec<char> = self.text.chars().collect();
        let new: Vec<char> = text.chars().collect();
        let same = |a: &char, b: &char| a == b;
        let before = old.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
        let most = old.len().min(new.len()) - before;
        let ends = old.iter().rev().zip(new.iter().rev()).take(most);
        let after = ends.take_while(|(a, b)| same(a, b)).count();
        let (old_end, new_end) = (old.len() - after, new.len() - after);
        let inserted = before == old_end;
        let start = |at: usize| match at {
            at if at < before || (at == before && (!inserted || at == 0)) => at,
            at if at >= old_end => at - old_end + new_end,
            _ => new_end,
        };
        let end = |at: usize| match at {
            at if at >= old_end => at - old_end + new_end,
            at => at.min(before),
        };
        for span in &mut self.spans {
            (span.from, span.to) = (start(span.from), end(span.to));
        }
        self.spans.retain(|span| span.from < span.to);
        self.text = text.to_owned();
    }

    pub fn is_bold(&self) -> bool {
        self.weight > 500
    }

    pub fn validate(&self) -> FieldResult {
        check(self.text.chars().count() <= MAX_TEXT_CHARS, "text.text")?;
        check(is_family(&self.font_family), "text.font_family")?;
        check(in_range(self.size, 1.0, 4000.0), "text.size")?;
        check(
            in_range(self.letter_spacing, -1000.0, 1000.0),
            "text.letter_spacing",
        )?;
        check(in_range(self.line_spacing, 0.1, 10.0), "text.line_spacing")?;
        if let Some(stroke) = &self.stroke {
            check(in_range(stroke.width, 0.0, 500.0), "text.stroke")?;
        }
        check(WEIGHTS.contains(&self.weight), "text.weight")?;
        if let Some(fill) = &self.fill {
            check(fill.validate().is_ok(), "text.fill")?;
        }
        let outlines = self.outlines.iter().all(|s| in_range(s.width, 0.0, 500.0));
        check(
            outlines && self.outlines.len() <= MAX_OUTLINES,
            "text.outlines",
        )?;
        self.validate_spans()?;
        if let Some(area) = &self.area {
            let side = |v: f64| in_range(v, 1.0, 32_768.0);
            let ok = side(area.width) && area.height.is_none_or(side);
            check(
                ok && (area.fit == TextFit::Grow || area.height.is_some()),
                "text.area",
            )?;
        }
        check(self.max_lines != Some(0), "text.max_lines")?;
        if let Some(path) = &self.path {
            let ok = Path::parse(&path.data).is_ok() && in_range(path.offset, -10.0, 10.0);
            check(ok, "text.path")?;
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

    fn validate_spans(&self) -> FieldResult {
        check(self.spans.len() <= MAX_SPANS, "text.spans")?;
        let letters = if self.spans.is_empty() {
            0
        } else {
            self.text.chars().count()
        };
        let mut end = 0;
        for span in &self.spans {
            let boxed = |b: &TextBox| {
                in_range(b.padding, 0.0, 1000.0) && in_range(b.corner_radius, 0.0, 1000.0)
            };
            let ok = span.from >= end
                && span.from < span.to
                && span.to <= letters
                && span.font_family.as_deref().is_none_or(is_family)
                && span.scale.is_none_or(|v| in_range(v, 0.05, 20.0))
                && span.weight.is_none_or(|v| WEIGHTS.contains(&v))
                && span
                    .letter_spacing
                    .is_none_or(|v| in_range(v, -1000.0, 1000.0))
                && span.highlight.as_ref().is_none_or(boxed);
            check(ok, "text.spans")?;
            end = span.to;
        }
        Ok(())
    }
}

fn is_family(name: &str) -> bool {
    (1..=100).contains(&name.chars().count()) && !name.contains('\0')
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
    fn spans_stay_on_their_words() {
        let spanned = |old: &str, spans: &[(usize, usize)], new: &str| {
            let mut t = TextContent::new(old);
            t.spans = spans.iter().map(|(a, b)| Span::new(*a, *b)).collect();
            t.validate().unwrap();
            t.set_text(new);
            t.validate().unwrap();
            let words: Vec<String> = t
                .spans
                .iter()
                .map(|s| t.text.chars().skip(s.from).take(s.to - s.from).collect())
                .collect();
            words
        };
        let big = &[(4, 7)][..];
        assert_eq!(spanned("The big sale", big, "The huge sale"), ["huge"]);
        assert_eq!(spanned("The big sale", big, "Our big sale"), ["big"]);
        assert_eq!(spanned("The big sale", big, "The big summer sale"), ["big"]);
        assert_eq!(spanned("The big sale", big, "The bigger sale"), ["bigger"]);
        assert_eq!(spanned("The big sale", big, "Oh, the big sale"), ["big"]);
        assert_eq!(spanned("The big sale", big, "The sale"), [""; 0]);
        assert_eq!(spanned("The big sale", big, ""), [""; 0]);
        assert_eq!(spanned("Go", &[(0, 2)], "Go now"), ["Go now"]);
        assert_eq!(spanned("ab", &[(0, 1), (1, 2)], "axb"), ["ax", "b"]);
        assert_eq!(spanned("é日本 x", &[(1, 3)], "é日本語 x"), ["日本語"]);
    }

    #[test]
    fn spans_boxes_and_paths_are_checked() {
        let with = |f: &dyn Fn(&mut TextContent)| {
            let mut t = TextContent::new("Two words");
            f(&mut t);
            t.validate()
        };
        let spans = |list: &[(usize, usize)]| {
            let list: Vec<Span> = list.iter().map(|(a, b)| Span::new(*a, *b)).collect();
            with(&move |t| t.spans = list.clone())
        };
        assert_eq!(spans(&[(0, 3), (3, 9)]), Ok(()));
        for bad in [
            &[(0, 10)][..],
            &[(3, 3)],
            &[(0, 4), (3, 9)],
            &[(4, 9), (0, 3)],
        ] {
            assert_eq!(spans(bad), Err("text.spans"));
        }
        assert_eq!(with(&|t| t.weight = 1000), Err("text.weight"));
        assert_eq!(with(&|t| t.max_lines = Some(0)), Err("text.max_lines"));
        let area = |height, fit| {
            with(&move |t| {
                t.area = Some(TextArea {
                    width: 500.0,
                    height,
                    vertical: Place::Start,
                    fit,
                });
            })
        };
        assert_eq!(area(None, TextFit::Grow), Ok(()));
        assert_eq!(area(None, TextFit::Shrink), Err("text.area"));
        assert_eq!(area(Some(0.0), TextFit::Shrink), Err("text.area"));
        let path = |data: &str| {
            let path = TextPath {
                data: data.to_owned(),
                offset: 0.0,
            };
            with(&move |t| t.path = Some(path.clone()))
        };
        assert_eq!(path("M0 0 H100"), Ok(()));
        assert_eq!(path("nonsense"), Err("text.path"));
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
