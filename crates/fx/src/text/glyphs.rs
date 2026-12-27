//! A text as the glyphs of its fonts, for files that keep text as text.

use std::ops::Range;
use std::sync::Arc;

use cosmic_text::skrifa::{MetadataProvider, raw::TableProvider};

use super::{TextEngine, TextStyle, draw};
use crate::error::FxError;

/// A font at the weight it is used with. As bytes it is the whole file.
#[derive(Clone)]
pub struct Face {
    font: Arc<cosmic_text::Font>,
    pub name: String,
    /// Its place in a file with several.
    pub index: u32,
    pub weight: u16,
    /// Whether its licence lets it be put into a document, as the font itself says.
    pub embeds: bool,
}

impl Face {
    pub fn is(&self, other: &Face) -> bool {
        Arc::ptr_eq(&self.font, &other.font) && self.weight == other.weight
    }
}

impl AsRef<[u8]> for Face {
    fn as_ref(&self) -> &[u8] {
        self.font.data()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub id: u16,
    /// The letters it stands for, in the text of its run.
    pub letters: Range<usize>,
    /// From the left of the text box. The others are parts of the size.
    pub x: f32,
    pub width: f32,
    pub shift: [f32; 2],
}

/// Glyphs of one line that look alike.
#[derive(Clone)]
pub struct Run {
    pub face: Face,
    pub text: String,
    pub glyphs: Vec<Glyph>,
    pub size: f32,
    /// From the top of the text box to the line the letters stand on.
    pub baseline: f32,
    pub italic: bool,
    pub underline: bool,
    /// Their own colour, when it is not that of the rest.
    pub color: Option<[u8; 4]>,
}

#[derive(Clone)]
pub struct Glyphs {
    pub runs: Vec<Run>,
    pub width: f32,
    pub height: f32,
}

/// What a font says about being put into documents. One that says nothing allows it.
fn embeds(data: &[u8], index: u32) -> bool {
    let font = cosmic_text::skrifa::FontRef::from_index(data, index);
    let Ok(rights) = font.and_then(|font| Ok(font.os2()?.fs_type())) else {
        return true;
    };
    // Only with a licence of its own; no parts of it; only as pixels.
    rights & 0x000F != 0x0002 && rights & 0x0300 == 0
}

impl TextEngine {
    /// `None` when there is something in it that is more than letters in a line; see
    /// [`TextEngine::letters`].
    pub fn glyphs(&mut self, style: &TextStyle, text: &str) -> Result<Option<Glyphs>, FxError> {
        style.validate()?;
        draw::check_text(text)?;
        if self.letters(style, text)?.is_none() {
            return Ok(None);
        }
        let buffer = self.ready(style, text);
        let mut all = Glyphs {
            runs: Vec::new(),
            width: 0.0,
            height: 0.0,
        };
        for line in buffer.layout_runs() {
            all.width = all.width.max(line.line_w);
            all.height = all.height.max(line.line_top + line.line_height);
            let mut before = None;
            for glyph in line.glyphs {
                let look = glyph.metadata.checked_sub(1);
                let look = look.and_then(|i| style.spans.get(i));
                let key = (
                    glyph.font_id,
                    glyph.font_weight,
                    glyph.metadata,
                    glyph.level.is_rtl(),
                );
                if before != Some(key) {
                    before = Some(key);
                    let Some(font) = self.fonts.get_font(glyph.font_id, glyph.font_weight) else {
                        return Ok(None);
                    };
                    let info = self.fonts.db().face(glyph.font_id);
                    let index = info.map_or(0, |info| info.index);
                    let name = info.and_then(|info| info.families.first());
                    let variable = cosmic_text::skrifa::FontRef::from_index(font.data(), index)
                        .is_ok_and(|font| !font.axes().is_empty());
                    all.runs.push(Run {
                        face: Face {
                            embeds: embeds(font.data(), index),
                            name: name.map(|(name, _)| name.clone()).unwrap_or_default(),
                            index,
                            weight: if variable { glyph.font_weight.0 } else { 0 },
                            font,
                        },
                        text: line.text.to_owned(),
                        glyphs: Vec::new(),
                        size: glyph.font_size,
                        baseline: line.line_y,
                        italic: look.and_then(|look| look.italic).unwrap_or(style.italic),
                        underline: look
                            .and_then(|look| look.underline)
                            .unwrap_or(style.underline),
                        color: look.and_then(|look| look.color),
                    });
                }
                if let Some(run) = all.runs.last_mut() {
                    run.glyphs.push(Glyph {
                        id: glyph.glyph_id,
                        letters: glyph.start..glyph.end,
                        x: glyph.x,
                        width: glyph.w / glyph.font_size,
                        shift: [glyph.x_offset, glyph.y_offset + glyph.y / glyph.font_size],
                    });
                }
            }
        }
        Ok(Some(all))
    }
}
