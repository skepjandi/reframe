//! Text rendering with `cosmic-text`: shaping (including bidi and complex scripts), wrapping,
//! alignment, outline, shadow, background box, underline and per-element animation, all
//! rasterised to a straight-alpha RGBA [`Frame`].
//!
//! The bundled font (Noto Sans, SIL OFL 1.1; see `assets/fonts`) is embedded in the binary, so
//! rendering never depends on system fonts unless [`FontSource::Family`] names one that a
//! [`TextEngine::with_system_fonts`] engine loaded. User fonts are added with
//! [`TextEngine::load_font_data`] / [`TextEngine::load_font_file`], which return the family name
//! to put in a [`FontSource::Family`].
//!
//! Limitations: colour (emoji) glyphs are drawn as single-colour coverage; italic is a synthetic
//! slant of the chosen font.

mod anim;
mod pieces;
pub mod presets;
mod raster;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use cosmic_text::fontdb::{self, Source};
use cosmic_text::{
    Align, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
};
use reframe_frame::Frame;

use crate::error::{FxError, check_range};
use crate::pixels::unpremultiply;
use raster::{Bitmap, Mask, Transform};

pub use anim::{Effect, ElementState, MAX_STAGGER, TextAnimation, Unit, element_state};
pub use pieces::{Edge, Piece, Pieces};

/// Longest accepted text, in bytes.
pub const MAX_TEXT_BYTES: usize = 20_000;
/// Largest rendered frame, in pixels (8192 x 8192).
pub const MAX_CANVAS_PIXELS: u64 = 8192 * 8192;
const MAX_CANVAS_SIDE: f64 = 16_384.0;
/// Horizontal shear applied to synthesise italic (about 12 degrees).
pub const ITALIC_SLANT: f32 = 0.2126;
/// Family name of the bundled font.
pub const BUNDLED_FAMILY: &str = "Noto Sans";

static NOTO_SANS_REGULAR: &[u8] = include_bytes!("../../../../assets/fonts/NotoSans-Regular.ttf");
static NOTO_SANS_BOLD: &[u8] = include_bytes!("../../../../assets/fonts/NotoSans-Bold.ttf");
static NOTO_SANS_ARABIC: &[u8] =
    include_bytes!("../../../../assets/fonts/NotoSansArabic-Regular.ttf");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontSource {
    /// The embedded Noto Sans (Regular and Bold; Arabic script supported).
    Bundled,
    /// A family name known to the engine (system or user-loaded font).
    Family(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    /// The natural start edge of each paragraph: left for LTR, right for RTL.
    Start,
    Left,
    Center,
    Right,
    /// Stretch wrapped lines to `max_width`.
    Justify,
}

impl TextAlign {
    fn cosmic(self) -> Option<Align> {
        match self {
            TextAlign::Start => None,
            TextAlign::Left => Some(Align::Left),
            TextAlign::Center => Some(Align::Center),
            TextAlign::Right => Some(Align::Right),
            TextAlign::Justify => Some(Align::Justified),
        }
    }
}

/// An outline drawn outside the glyphs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    /// Outline thickness in pixels, `0.0..=64.0` (0 draws nothing).
    pub width: f32,
    pub color: [u8; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// Offset in pixels, each within `-512.0..=512.0`.
    pub dx: f32,
    pub dy: f32,
    /// Gaussian standard deviation in pixels, `0.0..=128.0`.
    pub blur: f32,
    pub color: [u8; 4],
}

/// A filled rounded box behind the text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Background {
    pub color: [u8; 4],
    /// Space between the text box and the box edge in pixels, `0.0..=512.0`.
    pub padding: f32,
    /// Corner radius in pixels, `0.0..=512.0` (clamped to half the shorter side).
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub font: FontSource,
    /// Font size in pixels, `1.0..=1024.0`.
    pub size: f32,
    /// CSS-style weight, `100..=900`.
    pub weight: u16,
    pub italic: bool,
    pub color: [u8; 4],
    pub stroke: Option<Stroke>,
    pub shadow: Option<Shadow>,
    pub background: Option<Background>,
    pub align: TextAlign,
    /// Line height as a multiple of `size`, `0.5..=4.0`.
    pub line_height: f32,
    /// Extra advance per glyph in ems, `-0.5..=2.0`.
    pub letter_spacing: f32,
    pub underline: bool,
    /// Wrap lines wider than this many pixels (`1.0..=16384.0`); `None` never wraps.
    pub max_width: Option<f32>,
}

impl Default for TextStyle {
    fn default() -> TextStyle {
        TextStyle {
            font: FontSource::Bundled,
            size: 48.0,
            weight: 400,
            italic: false,
            color: [255, 255, 255, 255],
            stroke: None,
            shadow: None,
            background: None,
            align: TextAlign::Start,
            line_height: 1.2,
            letter_spacing: 0.0,
            underline: false,
            max_width: None,
        }
    }
}

impl TextStyle {
    pub fn validate(&self) -> Result<(), FxError> {
        check_range("size", f64::from(self.size), 1.0, 1024.0)?;
        check_range("weight", f64::from(self.weight), 100.0, 900.0)?;
        check_range("line_height", f64::from(self.line_height), 0.5, 4.0)?;
        check_range("letter_spacing", f64::from(self.letter_spacing), -0.5, 2.0)?;
        if let FontSource::Family(name) = &self.font
            && name.trim().is_empty()
        {
            return Err(FxError::bad_param("font", "family name is empty"));
        }
        if let Some(w) = self.max_width {
            check_range("max_width", f64::from(w), 1.0, MAX_CANVAS_SIDE)?;
        }
        if let Some(s) = &self.stroke {
            check_range("stroke.width", f64::from(s.width), 0.0, 64.0)?;
        }
        if let Some(s) = &self.shadow {
            check_range("shadow.dx", f64::from(s.dx), -512.0, 512.0)?;
            check_range("shadow.dy", f64::from(s.dy), -512.0, 512.0)?;
            check_range("shadow.blur", f64::from(s.blur), 0.0, 128.0)?;
        }
        if let Some(b) = &self.background {
            check_range("background.padding", f64::from(b.padding), 0.0, 512.0)?;
            check_range("background.radius", f64::from(b.radius), 0.0, 512.0)?;
        }
        Ok(())
    }
}

/// Size of laid-out text before effects (stroke, shadow, padding) are added.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMetrics {
    /// Width of the widest line in pixels.
    pub width: f32,
    /// Total height: line count times line height.
    pub height: f32,
    pub lines: usize,
    /// True when the first line's paragraph direction is right-to-left.
    pub rtl: bool,
}

/// A pixel rectangle; `x`/`y` may be negative only for [`RenderedText::text_box`] bookkeeping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderedText {
    pub frame: Frame,
    /// Where the laid-out text box sits in `frame`.
    pub text_box: Rect,
    /// Where the picture of the text would be if nothing moved: all of `frame`, unless letters move
    /// beyond it.
    pub at_rest: Rect,
    /// Tight box around the drawn glyphs (fill only); `None` when nothing was drawn.
    pub ink: Option<Rect>,
    pub metrics: TextMetrics,
}

struct Item {
    bm: Bitmap,
    char_i: usize,
    word_i: usize,
    line_i: usize,
    baseline: f32,
}

struct Layout {
    items: Vec<Item>,
    /// Left, top, right and bottom of every letter, word and line.
    boxes: [Vec<[f32; 4]>; 3],
    metrics: TextMetrics,
}

impl Layout {
    fn boxes(&self, unit: Unit) -> &[[f32; 4]] {
        match unit {
            Unit::Character => &self.boxes[0],
            Unit::Word => &self.boxes[1],
            Unit::Line => &self.boxes[2],
        }
    }
}

/// Owns the font database and glyph cache. Build once and reuse; construction is cheap, system
/// font discovery is not.
pub struct TextEngine {
    fonts: FontSystem,
    cache: SwashCache,
    /// Whether a family the engine lacks makes it load the installed fonts (once).
    discover: bool,
}

impl Default for TextEngine {
    fn default() -> TextEngine {
        TextEngine::new()
    }
}

fn bundled_database() -> fontdb::Database {
    let mut db = fontdb::Database::new();
    for bytes in [NOTO_SANS_REGULAR, NOTO_SANS_BOLD, NOTO_SANS_ARABIC] {
        db.load_font_source(Source::Binary(Arc::new(bytes)));
    }
    db.set_sans_serif_family(BUNDLED_FAMILY);
    db
}

impl TextEngine {
    /// An engine with only the bundled fonts: fully hermetic.
    pub fn new() -> TextEngine {
        TextEngine::from_database(bundled_database())
    }

    /// An engine with the bundled fonts plus every font installed on this machine.
    pub fn with_system_fonts() -> TextEngine {
        let mut db = bundled_database();
        db.load_system_fonts();
        TextEngine::from_database(db)
    }

    fn from_database(db: fontdb::Database) -> TextEngine {
        TextEngine {
            fonts: FontSystem::new_with_locale_and_db("en-US".to_owned(), db),
            cache: SwashCache::new(),
            discover: false,
        }
    }

    fn has_family(&self, name: &str) -> bool {
        self.fonts.db().faces().any(|face| {
            face.families
                .iter()
                .any(|(family, _)| family.eq_ignore_ascii_case(name))
        })
    }

    /// Adds the installed fonts the first time they are needed: finding them takes a while, and
    /// projects that stay with the bundled font never need them.
    fn load_installed(&mut self) {
        if std::mem::take(&mut self.discover) {
            self.fonts.db_mut().load_system_fonts();
        }
    }

    /// Adds a TrueType/OpenType font and returns its family name.
    pub fn load_font_data(&mut self, data: Vec<u8>) -> Result<String, FxError> {
        let ids = self
            .fonts
            .db_mut()
            .load_font_source(Source::Binary(Arc::new(data)));
        let family = ids
            .first()
            .and_then(|id| self.fonts.db().face(*id))
            .and_then(|face| face.families.first())
            .map(|(name, _)| name.clone());
        family.ok_or_else(|| FxError::Font("data is not a usable font file".to_owned()))
    }

    /// Reads a font file and adds it; see [`TextEngine::load_font_data`].
    pub fn load_font_file(&mut self, path: &Path) -> Result<String, FxError> {
        let data =
            std::fs::read(path).map_err(|e| FxError::Font(format!("{}: {e}", path.display())))?;
        self.load_font_data(data)
    }

    /// Names of every family this engine can use, sorted and de-duplicated.
    pub fn families(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .fonts
            .db()
            .faces()
            .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn measure(&mut self, style: &TextStyle, text: &str) -> Result<TextMetrics, FxError> {
        style.validate()?;
        check_text(text)?;
        Ok(self.layout(style, text)?.metrics)
    }

    pub fn render(&mut self, style: &TextStyle, text: &str) -> Result<RenderedText, FxError> {
        self.render_inner(style, text, None, &[], None)
    }

    /// Renders text with words in `highlight_words` overlaid in `highlight_color`.
    pub fn render_highlighted(
        &mut self,
        style: &TextStyle,
        text: &str,
        highlight_words: &[String],
        highlight_color: [u8; 4],
    ) -> Result<RenderedText, FxError> {
        self.render_inner(
            style,
            text,
            None,
            &[],
            Some((highlight_words, highlight_color)),
        )
    }

    /// Renders with per-element animation at `progress` (`0.0..=1.0`). The canvas is padded for
    /// the largest possible displacement, so its size is the same at every progress value.
    pub fn render_animated(
        &mut self,
        style: &TextStyle,
        text: &str,
        animation: &TextAnimation,
        progress: f32,
    ) -> Result<RenderedText, FxError> {
        animation.validate()?;
        check_range("progress", f64::from(progress), 0.0, 1.0)?;
        self.render_inner(style, text, Some((animation, progress)), &[], None)
    }

    fn layout(&mut self, style: &TextStyle, text: &str) -> Result<Layout, FxError> {
        if let FontSource::Family(name) = &style.font
            && !self.has_family(name)
        {
            self.load_installed();
        }
        let size = style.size;
        let mut buffer = Buffer::new(
            &mut self.fonts,
            Metrics::new(size, size * style.line_height),
        );
        let family = match &style.font {
            FontSource::Bundled => Family::Name(BUNDLED_FAMILY),
            FontSource::Family(name) => Family::Name(name),
        };
        let attrs = Attrs::new()
            .family(family)
            .weight(Weight(style.weight))
            .letter_spacing(style.letter_spacing);
        let align = style.align.cosmic();
        buffer.set_size(style.max_width, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, align);
        buffer.shape_until_scroll(&mut self.fonts, false);
        // The block is as wide as its longest line, wrapped or not, and lines align inside it: the
        // rest of the wrap width is not part of the text. Justified lines fill that width.
        let from_left = matches!(style.align, TextAlign::Start | TextAlign::Left)
            && !buffer.layout_runs().any(|r| r.rtl);
        let justified = style.align == TextAlign::Justify && style.max_width.is_some();
        if !from_left && !justified {
            let widest = buffer
                .layout_runs()
                .map(|r| r.line_w)
                .fold(0.0_f32, f32::max);
            buffer.set_size(Some(widest.ceil()), None);
            buffer.shape_until_scroll(&mut self.fonts, false);
        }

        let mut items = Vec::new();
        let mut boxes: [Vec<[f32; 4]>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let (mut width, mut height, mut lines) = (0.0_f32, 0.0_f32, 0usize);
        let mut rtl = false;
        let mut word = 0usize;
        let thickness = ((size * 0.06).round() as usize).max(1);
        for run in buffer.layout_runs() {
            if lines == 0 {
                rtl = run.rtl;
            }
            let line_i = lines;
            lines += 1;
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            boxes[2].push([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
            let mut in_word = false;
            for glyph in run.glyphs {
                let cluster = run.text.get(glyph.start..glyph.end).unwrap_or("");
                if cluster.chars().all(char::is_whitespace) {
                    in_word = false;
                } else if !in_word {
                    in_word = true;
                    boxes[1].push([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
                    word = boxes[1].len() - 1;
                }
                let word_i = word.min(boxes[1].len().saturating_sub(1));
                if boxes[1].is_empty() {
                    boxes[1].push([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
                }
                let char_i = boxes[0].len();
                let gbox = [
                    glyph.x,
                    run.line_top,
                    glyph.x + glyph.w,
                    run.line_top + run.line_height,
                ];
                boxes[0].push(gbox);
                union_into(&mut boxes[1][word_i], gbox);
                union_into(&mut boxes[2][line_i], gbox);
                let pg = glyph.physical((0.0, run.line_y), 1.0);
                if let Some(image) = self.cache.get_image(&mut self.fonts, pg.cache_key)
                    && let Some(bm) = bitmap_of(image, pg.x, pg.y)
                {
                    items.push(Item {
                        bm,
                        char_i,
                        word_i,
                        line_i,
                        baseline: run.line_y,
                    });
                }
                if style.underline {
                    let top = (run.line_y + size * 0.1).round() as i32;
                    let w = (glyph.w.round() as usize).max(1);
                    let bm = Bitmap::solid(glyph.x.round() as i32, top, w, thickness);
                    items.push(Item {
                        bm,
                        char_i,
                        word_i,
                        line_i,
                        baseline: run.line_y,
                    });
                }
            }
        }
        for place in boxes.iter_mut().flatten().filter(|b| b[0] > b[2]) {
            *place = [0.0; 4];
        }
        Ok(Layout {
            items,
            boxes,
            metrics: TextMetrics {
                width,
                height,
                lines,
                rtl,
            },
        })
    }

    fn render_inner(
        &mut self,
        style: &TextStyle,
        text: &str,
        anim: Option<(&TextAnimation, f32)>,
        moving: &[Pieces<'_>],
        highlight: Option<(&[String], [u8; 4])>,
    ) -> Result<RenderedText, FxError> {
        style.validate()?;
        check_text(text)?;
        let lay = self.layout(style, text)?;
        let m = lay.metrics;
        let slant = if style.italic { ITALIC_SLANT } else { 0.0 };

        let moved = match moving.is_empty() {
            true => Vec::new(),
            false => pieces::place(&lay, moving, slant),
        };

        // Canvas extents in layout space.
        let mut content = Extent::empty();
        if m.lines > 0 {
            content.add(0.0, 0.0, m.width, m.height);
        }
        for it in &lay.items {
            let (l, t) = (it.bm.left as f32, it.bm.top as f32);
            let (r, b) = (l + it.bm.w as f32, t + it.bm.h as f32);
            let left_shift = ((it.baseline - b) * slant).min(0.0);
            let right_shift = ((it.baseline - t) * slant).max(0.0);
            content.add(l + left_shift, t, r + right_shift, b);
        }
        let rest = content;
        for letter in &moved {
            content.union(letter.extent());
        }
        if !content.fits() {
            // Letters that fly this far are cut off.
            content = rest;
        }
        let around = |content: Extent| {
            let mut outer = content;
            let mut shape = content;
            if let Some(s) = style.stroke.filter(|s| s.width > 0.0) {
                shape = shape.grown(s.width.ceil() + 1.0);
                outer.union(shape);
            }
            if let Some(s) = style.shadow {
                let reach = (s.blur * 3.0).ceil() + 1.0;
                outer.union(shape.shifted(s.dx.round(), s.dy.round()).grown(reach));
            }
            if let Some(b) = style.background {
                let mut text_box = Extent::empty();
                text_box.add(0.0, 0.0, m.width, m.height);
                outer.union(text_box.grown(b.padding.ceil()));
            }
            outer
        };
        let mut outer = around(content);
        if anim.is_some() {
            outer = outer.grown((style.size + 0.25 * m.width).ceil());
        }
        if outer.is_empty() {
            outer.add(0.0, 0.0, 1.0, 1.0);
        }
        let (x0, y0) = (f64::from(outer.x0.floor()), f64::from(outer.y0.floor()));
        let (x1, y1) = (f64::from(outer.x1.ceil()), f64::from(outer.y1.ceil()));
        let (cw, ch) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        if cw > MAX_CANVAS_SIDE
            || ch > MAX_CANVAS_SIDE
            || (cw as u64) * (ch as u64) > MAX_CANVAS_PIXELS
        {
            return Err(FxError::bad_param(
                "text",
                format!("renders to {cw} x {ch} pixels, over the limit"),
            ));
        }
        let (w, h) = (cw as usize, ch as usize);
        let origin = ((-x0) as i32, (-y0) as i32);
        let at_rest = match moved.is_empty() {
            true => outer,
            false => around(rest),
        };
        let at_rest = Rect {
            x: at_rest.x0.floor() as i32 + origin.0,
            y: at_rest.y0.floor() as i32 + origin.1,
            width: (at_rest.x1.ceil() - at_rest.x0.floor()).max(1.0) as u32,
            height: (at_rest.y1.ceil() - at_rest.y0.floor()).max(1.0) as u32,
        };

        let mut fill = Mask::new(w, h);
        let highlighted_words: Vec<usize> = highlight
            .map(|(words, _)| {
                text.split_whitespace()
                    .enumerate()
                    .filter(|(_, word)| {
                        let normalized = word.trim_matches(|c: char| !c.is_alphanumeric());
                        words.iter().any(|highlight| {
                            highlight
                                .trim_matches(|c: char| !c.is_alphanumeric())
                                .eq_ignore_ascii_case(normalized)
                        })
                    })
                    .map(|(index, _)| index)
                    .collect()
            })
            .unwrap_or_default();
        let mut highlighted_fill = (!highlighted_words.is_empty()).then(|| Mask::new(w, h));
        for letter in &moved {
            fill.draw(letter, origin);
        }
        for it in lay.items.iter().filter(|_| moving.is_empty()) {
            let (state, anchor) = match anim {
                None => (ElementState::REST, (0.0, 0.0)),
                Some((a, p)) => {
                    let index = match a.unit {
                        Unit::Character => it.char_i,
                        Unit::Word => it.word_i,
                        Unit::Line => it.line_i,
                    };
                    let boxes = lay.boxes(a.unit);
                    let place = boxes.get(index).copied().unwrap_or_default();
                    let middle = ((place[0] + place[2]) * 0.5, (place[1] + place[3]) * 0.5);
                    (element_state(a, index, boxes.len(), p), middle)
                }
            };
            let t = Transform {
                dx: state.dx * style.size,
                dy: state.dy * style.size,
                scale: state.scale,
                alpha: state.alpha,
                anchor,
                baseline: it.baseline,
                slant,
            };
            fill.blit(&it.bm, origin, &t);
            if highlighted_words.contains(&it.word_i)
                && let Some(highlights) = highlighted_fill.as_mut()
            {
                highlights.blit(&it.bm, origin, &t);
            }
        }
        let ink = fill.bounds(0.0).map(|(a, b, c, d)| Rect {
            x: a as i32,
            y: b as i32,
            width: (c - a) as u32,
            height: (d - b) as u32,
        });

        // Composite back to front: background, shadow, stroke, fill.
        let mut canvas = vec![[0.0_f32; 4]; w * h];
        if let Some(b) = style.background {
            let rect = (
                origin.0 as f32 - b.padding,
                origin.1 as f32 - b.padding,
                origin.0 as f32 + m.width + b.padding,
                origin.1 as f32 + m.height + b.padding,
            );
            over(
                &mut canvas,
                &Mask::rounded_rect(w, h, rect, b.radius),
                b.color,
            );
        }
        let stroke = style
            .stroke
            .filter(|s| s.width > 0.0)
            .map(|s| (fill.outline(s.width), s.color));
        if let Some(s) = style.shadow {
            let source = stroke.as_ref().map_or(&fill, |(m, _)| m);
            let moved = source
                .shifted(s.dx.round() as i64, s.dy.round() as i64)
                .blurred(s.blur);
            over(&mut canvas, &moved, s.color);
        }
        if let Some((mask, color)) = &stroke {
            over(&mut canvas, mask, *color);
        }
        over(&mut canvas, &fill, style.color);
        if let (Some((_, color)), Some(mask)) = (highlight, highlighted_fill.as_ref()) {
            over(&mut canvas, mask, color);
        }

        let data: Vec<u8> = canvas.iter().flat_map(|&p| unpremultiply(p)).collect();
        let frame = Frame::from_rgba(w as u32, h as u32, data)?;
        let text_box = Rect {
            x: origin.0,
            y: origin.1,
            width: m.width.ceil() as u32,
            height: m.height.ceil() as u32,
        };
        Ok(RenderedText {
            frame,
            text_box,
            at_rest,
            ink,
            metrics: m,
        })
    }
}

fn check_text(text: &str) -> Result<(), FxError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(FxError::bad_param(
            "text",
            format!("is {} bytes; the limit is {MAX_TEXT_BYTES}", text.len()),
        ));
    }
    Ok(())
}

fn union_into(b: &mut [f32; 4], o: [f32; 4]) {
    b[0] = b[0].min(o[0]);
    b[1] = b[1].min(o[1]);
    b[2] = b[2].max(o[2]);
    b[3] = b[3].max(o[3]);
}

/// Converts a rasterised glyph to a coverage bitmap placed in layout space.
fn bitmap_of(image: &cosmic_text::SwashImage, x: i32, y: i32) -> Option<Bitmap> {
    let (w, h) = (
        image.placement.width as usize,
        image.placement.height as usize,
    );
    if w == 0 || h == 0 {
        return None;
    }
    let data: Vec<u8> = match image.content {
        SwashContent::Mask => image.data.clone(),
        SwashContent::SubpixelMask => image
            .data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| ((u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2])) / 3) as u8)
            .collect(),
        SwashContent::Color => image.data.as_chunks::<4>().0.iter().map(|c| c[3]).collect(),
    };
    if data.len() != w * h {
        return None;
    }
    Some(Bitmap {
        left: x + image.placement.left,
        top: y - image.placement.top,
        w,
        h,
        data,
    })
}

/// Composites `color` through `mask` over the premultiplied canvas (0..255 scale).
fn over(canvas: &mut [[f32; 4]], mask: &Mask, color: [u8; 4]) {
    let ca = f32::from(color[3]) / 255.0;
    for (px, &m) in canvas.iter_mut().zip(&mask.a) {
        let sa = m * ca;
        if sa <= 0.0 {
            continue;
        }
        let inv = 1.0 - sa;
        for c in 0..3 {
            px[c] = f32::from(color[c]) * sa + px[c] * inv;
        }
        px[3] = 255.0 * sa + px[3] * inv;
    }
}

#[derive(Clone, Copy)]
struct Extent {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Extent {
    /// Whether a picture of it, with room for outlines and shadows, can be made.
    fn fits(&self) -> bool {
        let (w, h) = (f64::from(self.x1 - self.x0), f64::from(self.y1 - self.y0));
        w <= MAX_CANVAS_SIDE / 2.0
            && h <= MAX_CANVAS_SIDE / 2.0
            && w * h <= MAX_CANVAS_PIXELS as f64 / 4.0
    }

    fn empty() -> Extent {
        Extent {
            x0: f32::MAX,
            y0: f32::MAX,
            x1: f32::MIN,
            y1: f32::MIN,
        }
    }

    fn is_empty(&self) -> bool {
        self.x0 > self.x1 || self.y0 > self.y1
    }

    fn add(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.x0 = self.x0.min(x0);
        self.y0 = self.y0.min(y0);
        self.x1 = self.x1.max(x1);
        self.y1 = self.y1.max(y1);
    }

    fn union(&mut self, o: Extent) {
        if !o.is_empty() {
            self.add(o.x0, o.y0, o.x1, o.y1);
        }
    }

    fn grown(self, by: f32) -> Extent {
        if self.is_empty() {
            return self;
        }
        Extent {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }

    fn shifted(self, dx: f32, dy: f32) -> Extent {
        if self.is_empty() {
            return self;
        }
        Extent {
            x0: self.x0 + dx,
            y0: self.y0 + dy,
            x1: self.x1 + dx,
            y1: self.y1 + dy,
        }
    }
}

/// Every font family [`render_text`] can draw with: the bundled fonts and the installed ones,
/// without the hidden system families (their names start with a dot).
pub fn font_families() -> Vec<String> {
    let mut engine = shared();
    engine.load_installed();
    let mut names = engine.families();
    names.retain(|name| !name.starts_with('.'));
    names
}

fn shared() -> MutexGuard<'static, TextEngine> {
    static ENGINE: OnceLock<Mutex<TextEngine>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            Mutex::new(TextEngine {
                discover: true,
                ..TextEngine::new()
            })
        })
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Renders `text` with the shared bundled-font engine.
pub fn render_text(style: &TextStyle, text: &str) -> Result<Frame, FxError> {
    Ok(shared().render(style, text)?.frame)
}

/// Like [`render_text`] but also reports layout, text box and ink bounds.
pub fn render_text_detailed(style: &TextStyle, text: &str) -> Result<RenderedText, FxError> {
    shared().render(style, text)
}

/// Like [`render_text_detailed`] but overlays exact word matches with `highlight_color`.
pub fn render_text_highlighted(
    style: &TextStyle,
    text: &str,
    highlight_words: &[String],
    highlight_color: [u8; 4],
) -> Result<RenderedText, FxError> {
    shared().render_highlighted(style, text, highlight_words, highlight_color)
}

/// Like [`render_text_detailed`], with letters, words or lines that move on their own. The picture is as
/// large as it has to be; `text_box` says where the text is when it rests.
pub fn render_text_in_pieces(
    style: &TextStyle,
    text: &str,
    moving: &[Pieces<'_>],
) -> Result<RenderedText, FxError> {
    shared().render_inner(style, text, None, moving, None)
}

/// Measured layout size with the shared bundled-font engine.
pub fn measure_text(style: &TextStyle, text: &str) -> Result<TextMetrics, FxError> {
    shared().measure(style, text)
}

/// Animated render with the shared bundled-font engine.
pub fn render_text_animated(
    style: &TextStyle,
    text: &str,
    animation: &TextAnimation,
    progress: f32,
) -> Result<Frame, FxError> {
    Ok(render_text_animated_detailed(style, text, animation, progress)?.frame)
}

/// Like [`render_text_animated`] but also reports layout and text box.
pub fn render_text_animated_detailed(
    style: &TextStyle,
    text: &str,
    animation: &TextAnimation,
    progress: f32,
) -> Result<RenderedText, FxError> {
    shared().render_animated(style, text, animation, progress)
}
