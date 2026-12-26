//! The outlines of letters, for pictures so large that letters made of pixels would be blurred.

use cosmic_text::{Command, LayoutGlyph};

use super::pieces::Matrix;
use super::{ITALIC_SLANT, TextEngine, TextStyle, draw};
use crate::error::FxError;

/// A step of an outline, in the pixels of the text box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([f32; 2], [f32; 2]),
    Curve([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Letter {
    pub steps: Vec<Step>,
    /// Its own colour, when it is not that of the rest.
    pub color: Option<[u8; 4]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Letters {
    pub letters: Vec<Letter>,
    pub width: f32,
    pub height: f32,
}

impl TextEngine {
    /// `None` when there is something in it that has no outline: an emoji, a box behind the text, a
    /// shadow, or letters along a path.
    pub fn letters(&mut self, style: &TextStyle, text: &str) -> Result<Option<Letters>, FxError> {
        style.validate()?;
        draw::check_text(text)?;
        let boxed = style.background.is_some() || style.spans.iter().any(|s| s.highlight.is_some());
        if style.path.is_some() || style.shadow.is_some() || boxed {
            return Ok(None);
        }
        let buffer = self.ready(style, text);
        let mut all = Letters {
            letters: Vec::new(),
            width: 0.0,
            height: 0.0,
        };
        for run in buffer.layout_runs() {
            all.width = all.width.max(run.line_w);
            all.height = all.height.max(run.line_top + run.line_height);
            for glyph in run.glyphs {
                let span = glyph.metadata.checked_sub(1);
                let look = span.and_then(|i| style.spans.get(i));
                let italic = look.and_then(|look| look.italic).unwrap_or(style.italic);
                let slant = match italic {
                    true => Matrix::slant(ITALIC_SLANT, run.line_y),
                    false => Matrix::NONE,
                };
                let color = look.and_then(|look| look.color);
                let Some(steps) = self.outline(glyph, run.line_y, slant) else {
                    return Ok(None);
                };
                if !steps.is_empty() {
                    all.letters.push(Letter { steps, color });
                }
                let underline = look.and_then(|look| look.underline);
                if underline.unwrap_or(style.underline) {
                    let size = glyph.font_size;
                    let (left, top) = (glyph.x, run.line_y + size * 0.1);
                    let (right, bottom) = (left + glyph.w, top + size * 0.06);
                    let steps = vec![
                        Step::Move([left, top]),
                        Step::Line([right, top]),
                        Step::Line([right, bottom]),
                        Step::Line([left, bottom]),
                        Step::Close,
                    ];
                    all.letters.push(Letter { steps, color });
                }
            }
        }
        Ok(Some(all))
    }

    /// No steps for a space; `None` for a letter that is a picture.
    fn outline(&mut self, glyph: &LayoutGlyph, baseline: f32, slant: Matrix) -> Option<Vec<Step>> {
        let key = glyph.physical((0.0, baseline), 1.0).cache_key;
        let Some(commands) = self.cache.get_outline_commands(&mut self.fonts, key) else {
            let image = self.cache.get_image(&mut self.fonts, key).as_ref();
            let blank = image.is_none_or(|image| image.data.is_empty());
            return blank.then(Vec::new);
        };
        let x = glyph.x + glyph.font_size * glyph.x_offset;
        let y = baseline + glyph.y - glyph.font_size * glyph.y_offset;
        let steps = commands.iter().map(|command| {
            // Fonts count upwards.
            let at = |px: f32, py: f32| {
                let (x, y) = slant.apply(x + px, y - py);
                [x, y]
            };
            match command {
                Command::MoveTo(p) => Step::Move(at(p.x, p.y)),
                Command::LineTo(p) => Step::Line(at(p.x, p.y)),
                Command::QuadTo(a, p) => Step::Quad(at(a.x, a.y), at(p.x, p.y)),
                Command::CurveTo(a, b, p) => Step::Curve(at(a.x, a.y), at(b.x, b.y), at(p.x, p.y)),
                Command::Close => Step::Close,
            }
        });
        Some(steps.collect())
    }
}
