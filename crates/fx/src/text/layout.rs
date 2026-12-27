//! Shaping: from a text and its style to letters with their places.

use std::collections::BTreeMap;

use cosmic_text::{
    Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, LayoutGlyph, LetterSpacing, Metrics,
    Shaping, SwashContent, Weight,
};
use unicode_segmentation::UnicodeSegmentation;

use super::path::Line;
use super::pieces::Matrix;
use super::raster::Bitmap;
use super::{FontSource, ITALIC_SLANT, Span, TextAlign, TextEngine, TextMetrics, TextStyle, Unit};
use crate::error::FxError;

/// The font of the letters that stand in for missing ones, in every font.
const MISSING: u16 = 0;
/// Halvings of the width when lines are balanced.
const BALANCE_STEPS: usize = 8;

pub(super) struct Item {
    pub bm: Bitmap,
    pub letter: usize,
    pub word: usize,
    pub line: usize,
    /// Where it is put, with its slant.
    pub matrix: Matrix,
    /// Its own colour, when it is not that of the rest.
    pub color: Option<[u8; 4]>,
}

/// A box behind some letters of one line, and which letters.
pub(super) struct Mark {
    pub place: [f32; 4],
    pub span: usize,
    pub letters: Vec<usize>,
}

pub(super) struct Layout {
    pub items: Vec<Item>,
    /// Left, top, right and bottom of every letter, word and line.
    boxes: [Vec<[f32; 4]>; 3],
    pub marks: Vec<Mark>,
    /// What the letters of the first line stand on.
    baseline: f32,
    pub metrics: TextMetrics,
}

impl Layout {
    pub fn boxes(&self, unit: Unit) -> &[[f32; 4]] {
        match unit {
            Unit::Character => &self.boxes[0],
            Unit::Word => &self.boxes[1],
            Unit::Line => &self.boxes[2],
        }
    }
}

/// Scripts whose letters hang together within a word, so that they cannot move on their own.
fn is_connected(c: char) -> bool {
    matches!(u32::from(c),
        0x0600..=0x07FF     // Arabic, Syriac, Thaana, N'Ko
        | 0x0840..=0x08FF   // Mandaic, Arabic
        | 0x0900..=0x0A7F   // Devanagari, Bengali, Gurmukhi
        | 0x1800..=0x18AF   // Mongolian
        | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF // Arabic
        | 0x1E900..=0x1E95F // Adlam
    )
}

/// The parts of one line that move on their own, by the byte they start at.
struct Parts {
    /// Start, whether it is blank, and the word it is in.
    letters: Vec<(usize, usize)>,
    words: usize,
}

impl Parts {
    fn of(text: &str) -> Parts {
        let mut letters: Vec<(usize, usize)> = Vec::new();
        let (mut words, mut in_word, mut hangs) = (0, false, false);
        for (start, letter) in text.grapheme_indices(true) {
            let connected = letter.chars().any(is_connected);
            if letter.chars().all(char::is_whitespace) {
                (in_word, hangs) = (false, false);
                letters.push((start, words.max(1) - 1));
                continue;
            }
            if !in_word {
                in_word = true;
                words += 1;
            }
            // Joined to the letter before it.
            if !(hangs && connected) {
                letters.push((start, words - 1));
            }
            hangs = connected;
        }
        Parts {
            letters,
            words: words.max(1),
        }
    }

    fn at(&self, byte: usize) -> (usize, usize) {
        let after = self.letters.partition_point(|(start, _)| *start <= byte);
        let index = after.saturating_sub(1);
        let word = self.letters.get(index).map_or(0, |(_, word)| *word);
        (index, word)
    }
}

/// The look of letter ranges in bytes, the rest between them without one.
fn pieces<'t>(text: &'t str, spans: &[Span]) -> Vec<(&'t str, Option<usize>)> {
    let mut bytes: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    bytes.push(text.len());
    let byte = |letter: usize| bytes[letter.min(bytes.len() - 1)];
    let mut parts = Vec::new();
    let mut done = 0;
    for (index, span) in spans.iter().enumerate() {
        let (from, to) = (byte(span.from).max(done), byte(span.to));
        if from >= to {
            continue;
        }
        if from > done {
            parts.push((&text[done..from], None));
        }
        parts.push((&text[from..to], Some(index)));
        done = to;
    }
    if done < text.len() {
        parts.push((&text[done..], None));
    }
    parts
}

fn family(font: &FontSource) -> Family<'_> {
    match font {
        FontSource::Bundled => Family::Name(super::BUNDLED_FAMILY),
        FontSource::Family(name) => Family::Name(name),
    }
}

impl TextEngine {
    /// The text with its lines broken, once every font it asks for was looked for.
    pub(super) fn ready(&mut self, style: &TextStyle, text: &str) -> Buffer {
        let fonts = style.spans.iter().filter_map(|span| span.font.as_ref());
        for font in fonts.chain([&style.font]) {
            if let FontSource::Family(name) = font
                && !self.has_family(name)
            {
                self.load_installed();
            }
        }
        let mut buffer = self.shaped(style, text);
        let missing = |buffer: &Buffer| {
            let mut runs = buffer.layout_runs();
            runs.any(|run| run.glyphs.iter().any(|glyph| glyph.glyph_id == MISSING))
        };
        if self.discover && missing(&buffer) {
            // Another script, or emoji: the device may have a font for them.
            self.load_installed();
            buffer = self.shaped(style, text);
        }
        buffer
    }

    pub(super) fn layout(&mut self, style: &TextStyle, text: &str) -> Result<Layout, FxError> {
        let flat;
        let text = match &style.path {
            Some(_) => {
                // A path is one line.
                flat = text.replace(['\n', '\r'], " ");
                flat.as_str()
            }
            None => text,
        };
        let buffer = self.ready(style, text);
        let mut layout = self.collect(style, &buffer);
        if let Some(path) = &style.path {
            follow(&mut layout, style.align, &path.line, path.offset);
        }
        Ok(layout)
    }

    /// The text with a line break in place of every space at which a line is full. It has as many
    /// characters as before.
    pub(super) fn broken(&mut self, style: &TextStyle, text: &str) -> String {
        let buffer = self.shaped(style, text);
        let mut full = Vec::new();
        let (mut paragraph, mut start, mut after) = (None, 0, 0);
        for run in buffer.layout_runs() {
            if paragraph != Some(run.line_i) {
                paragraph = Some(run.line_i);
                let rest = text.get(after..).unwrap_or("");
                start = after + rest.find(run.text).unwrap_or(0);
                after = start + run.text.len();
                continue;
            }
            let first = run.glyphs.iter().map(|glyph| glyph.start).min();
            let before = first.and_then(|at| run.text.get(..at)?.char_indices().next_back());
            if let Some((at, _)) = before.filter(|(_, c)| c.is_whitespace()) {
                full.push(start + at);
            }
        }
        let letters = text.char_indices();
        let broken = letters.map(|(at, c)| match full.binary_search(&at) {
            Ok(_) => '\n',
            Err(_) => c,
        });
        broken.collect()
    }

    fn shaped(&mut self, style: &TextStyle, text: &str) -> Buffer {
        let size = style.size;
        let line = |size: f32| Metrics::new(size, size * style.line_height);
        let mut buffer = Buffer::new(&mut self.fonts, line(size));
        let base = Attrs::new()
            .family(family(&style.font))
            .weight(Weight(style.weight))
            .letter_spacing(style.letter_spacing);
        let parts = pieces(text, &style.spans).into_iter().map(|(part, index)| {
            let Some((index, span)) = index.and_then(|i| Some((i, style.spans.get(i)?))) else {
                return (part, base.clone());
            };
            let mut attrs = base.clone().metadata(index + 1);
            if let Some(font) = &span.font {
                attrs = attrs.family(family(font));
            }
            if let Some(weight) = span.weight {
                attrs = attrs.weight(Weight(weight));
            }
            if let Some(spacing) = span.letter_spacing {
                attrs.letter_spacing_opt = Some(LetterSpacing(spacing));
            }
            if span.scale != 1.0 {
                attrs = attrs.metrics(line(size * span.scale));
            }
            (part, attrs)
        });
        let align = style.align.cosmic();
        let width = style.max_width.filter(|_| style.path.is_none());
        buffer.set_size(width, None);
        if let Some(lines) = style.max_lines {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(lines)));
        }
        match style.spans.is_empty() {
            true => buffer.set_text(text, &base, Shaping::Advanced, align),
            false => buffer.set_rich_text(parts, &base, Shaping::Advanced, align),
        }
        buffer.shape_until_scroll(&mut self.fonts, false);
        if style.balance
            && let Some(width) = width
        {
            self.balance(&mut buffer, width);
        }
        // The block is as wide as its longest line, wrapped or not, and lines align inside it: the
        // rest of the wrap width is not part of the text. Justified lines fill that width.
        let from_left = matches!(style.align, TextAlign::Start | TextAlign::Left)
            && !buffer.layout_runs().any(|r| r.rtl);
        let justified = style.align == TextAlign::Justify && style.max_width.is_some();
        if !from_left && !justified {
            let widest = buffer.layout_runs().map(|r| r.line_w);
            let widest = widest.fold(0.0_f32, f32::max);
            buffer.set_size(Some(widest.ceil()), None);
            buffer.shape_until_scroll(&mut self.fonts, false);
        }
        buffer
    }

    /// Makes the box as narrow as it can be without another line, so lines get about as long as
    /// each other.
    fn balance(&mut self, buffer: &mut Buffer, width: f32) {
        let lines = |buffer: &Buffer| buffer.layout_runs().count();
        let most = lines(buffer);
        if most < 2 {
            return;
        }
        let (mut low, mut high) = (0.0, width);
        for _ in 0..BALANCE_STEPS {
            let middle = (low + high) / 2.0;
            buffer.set_size(Some(middle), None);
            buffer.shape_until_scroll(&mut self.fonts, false);
            // A word that is broken apart is no better than an uneven line.
            let whole = buffer.layout_runs().all(|run| run.line_w <= middle + 0.5);
            match lines(buffer) <= most && whole && !splits_words(buffer) {
                true => high = middle,
                false => low = middle,
            }
        }
        buffer.set_size(Some(high.ceil()), None);
        buffer.shape_until_scroll(&mut self.fonts, false);
    }

    fn collect(&mut self, style: &TextStyle, buffer: &Buffer) -> Layout {
        const NOTHING: [f32; 4] = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut items = Vec::new();
        let mut marks: BTreeMap<(usize, usize), Mark> = BTreeMap::new();
        let mut boxes: [Vec<[f32; 4]>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let (mut width, mut height, mut lines) = (0.0_f32, 0.0_f32, 0usize);
        let (mut rtl, mut baseline) = (false, 0.0);
        for run in buffer.layout_runs() {
            if lines == 0 {
                (rtl, baseline) = (run.rtl, run.line_y);
            }
            let line = lines;
            lines += 1;
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            boxes[2].push(NOTHING);
            // Only what is on this line: a paragraph can be on several.
            let begin = run.glyphs.iter().map(|g| g.start).min().unwrap_or(0);
            let end = run.glyphs.iter().map(|g| g.end).max().unwrap_or(0);
            let parts = Parts::of(run.text.get(begin..end).unwrap_or(""));
            let (letters, words) = (boxes[0].len(), boxes[1].len());
            boxes[0].resize(letters + parts.letters.len(), NOTHING);
            boxes[1].resize(words + parts.words, NOTHING);
            for glyph in run.glyphs {
                let (letter, word) = parts.at(glyph.start.saturating_sub(begin));
                let (letter, word) = (letters + letter, words + word);
                let place = [
                    glyph.x,
                    run.line_top,
                    glyph.x + glyph.w,
                    run.line_top + run.line_height,
                ];
                for (kind, index) in [(0, letter), (1, word), (2, line)] {
                    if let Some(whole) = boxes[kind].get_mut(index) {
                        unite(whole, place);
                    }
                }
                let span = glyph.metadata.checked_sub(1);
                let look = span.and_then(|i| style.spans.get(i));
                if let (Some(span), Some(_)) = (span, look.and_then(|look| look.highlight)) {
                    let mark = marks.entry((line, span)).or_insert_with(|| Mark {
                        place: NOTHING,
                        span,
                        letters: Vec::new(),
                    });
                    let (over, under) = (glyph.font_size * 0.95, glyph.font_size * 0.3);
                    let part = [
                        glyph.x,
                        run.line_y - over,
                        glyph.x + glyph.w,
                        run.line_y + under,
                    ];
                    unite(&mut mark.place, part);
                    mark.letters.push(letter);
                }
                let italic = look.and_then(|look| look.italic).unwrap_or(style.italic);
                let matrix = match italic {
                    true => Matrix::slant(ITALIC_SLANT, run.line_y),
                    false => Matrix::NONE,
                };
                let color = look.and_then(|look| look.color);
                let mut add = |bm| {
                    items.push(Item {
                        bm,
                        letter,
                        word,
                        line,
                        matrix,
                        color,
                    });
                };
                if let Some(bm) = self.bitmap(glyph, run.line_y) {
                    add(bm);
                }
                let underline = look.and_then(|look| look.underline);
                if underline.unwrap_or(style.underline) {
                    let thickness = ((glyph.font_size * 0.06).round() as usize).max(1);
                    let top = (run.line_y + glyph.font_size * 0.1).round() as i32;
                    let long = (glyph.w.round() as usize).max(1);
                    add(Bitmap::solid(glyph.x.round() as i32, top, long, thickness));
                }
            }
        }
        for place in boxes.iter_mut().flatten().filter(|b| b[0] > b[2]) {
            *place = [0.0; 4];
        }
        Layout {
            items,
            boxes,
            marks: marks.into_values().collect(),
            baseline,
            metrics: TextMetrics {
                width,
                height,
                lines,
                baseline,
                rtl,
            },
        }
    }

    /// The picture of a letter where it lies in the layout.
    fn bitmap(&mut self, glyph: &LayoutGlyph, baseline: f32) -> Option<Bitmap> {
        let place = glyph.physical((0.0, baseline), 1.0);
        let image = self.cache.get_image(&mut self.fonts, place.cache_key);
        let image = image.as_ref()?;
        let (w, h) = (
            image.placement.width as usize,
            image.placement.height as usize,
        );
        if w == 0 || h == 0 {
            return None;
        }
        let mut picture = None;
        let data: Vec<u8> = match image.content {
            SwashContent::Mask => image.data.clone(),
            SwashContent::SubpixelMask => {
                let pixels = image.data.as_chunks::<3>().0.iter();
                let mean = |c: &[u8; 3]| c.iter().map(|v| u16::from(*v)).sum::<u16>() / 3;
                pixels.map(|c| mean(c) as u8).collect()
            }
            SwashContent::Color => {
                let pixels = image.data.as_chunks::<4>().0;
                picture = Some(pixels.iter().map(|c| [c[0], c[1], c[2]]).collect());
                pixels.iter().map(|c| c[3]).collect()
            }
        };
        (data.len() == w * h).then(|| Bitmap {
            left: place.x + image.placement.left,
            top: place.y - image.placement.top,
            w,
            h,
            data,
            picture,
        })
    }
}

fn unite(whole: &mut [f32; 4], part: [f32; 4]) {
    whole[0] = whole[0].min(part[0]);
    whole[1] = whole[1].min(part[1]);
    whole[2] = whole[2].max(part[2]);
    whole[3] = whole[3].max(part[3]);
}

/// Whether a line ends in the middle of a word.
fn splits_words(buffer: &Buffer) -> bool {
    buffer.layout_runs().any(|run| {
        let end = run.glyphs.iter().map(|glyph| glyph.end).max();
        let Some((before, after)) = end.and_then(|end| run.text.split_at_checked(end)) else {
            return false;
        };
        // Some scripts have no spaces and break between any two letters.
        let latin =
            |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() && u32::from(c) < 0x2E80);
        latin(before.chars().next_back()) && latin(after.chars().next())
    })
}

/// Puts letters that lie in a row onto a line.
fn follow(layout: &mut Layout, align: TextAlign, line: &Line, offset: f32) {
    let long = layout.metrics.width;
    let start = match align {
        TextAlign::Start | TextAlign::Left | TextAlign::Justify => 0.0,
        TextAlign::Center => (line.length() - long) / 2.0,
        TextAlign::Right => line.length() - long,
    };
    let start = start + offset * line.length();
    let letters = layout.boxes[0].clone();
    let baseline = layout.baseline;
    let moves: Vec<Matrix> = letters
        .iter()
        .map(|place| {
            let middle = (place[0] + place[2]) / 2.0;
            let (to, angle) = line.at(start + middle);
            Matrix::turn(angle, (middle, baseline), to)
        })
        .collect();
    for item in &mut layout.items {
        if let Some(by) = moves.get(item.letter) {
            item.matrix = by.after(item.matrix);
        }
    }
    let moved = |place: [f32; 4], by: Matrix| {
        let [l, t, r, b] = place;
        let mut whole = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in [(l, t), (r, t), (l, b), (r, b)] {
            let (x, y) = by.apply(x, y);
            unite(&mut whole, [x, y, x, y]);
        }
        whole
    };
    let nothing = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut words = vec![nothing; layout.boxes[1].len()];
    let mut lines = vec![nothing; layout.boxes[2].len()];
    for (place, by) in layout.boxes[0].iter_mut().zip(&moves) {
        *place = moved(*place, *by);
    }
    for item in &layout.items {
        let Some(place) = layout.boxes[0].get(item.letter) else {
            continue;
        };
        unite(&mut words[item.word], *place);
        unite(&mut lines[item.line], *place);
    }
    layout.boxes[1] = words;
    layout.boxes[2] = lines;
    // A box cannot be bent.
    layout.marks.clear();
    let [_, _, right, bottom] = line.bounds();
    (layout.metrics.width, layout.metrics.height) = (right.max(0.0), bottom.max(0.0));
}
