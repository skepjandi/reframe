//! Text rendering with `cosmic-text`: shaping (including bidi and complex scripts), wrapping,
//! alignment, outline, shadow, background box, underline and per-element animation, all
//! rasterised to a straight-alpha RGBA [`Frame`].
//!
//! Noto Sans, the default, and a dozen other families (SIL OFL 1.1; see `assets/fonts`) are in the
//! binary, so rendering never depends on system fonts unless [`FontSource::Family`] names one that a
//! [`TextEngine::with_system_fonts`] engine loaded. User fonts are added with
//! [`TextEngine::load_font_data`] / [`TextEngine::load_font_file`], which return the family name
//! to put in a [`FontSource::Family`].
//!
//! Italic is a synthetic slant of the chosen font. A variable font is drawn at any weight, but not at
//! other widths, which `cosmic-text` 0.19 cannot shape.

mod anim;
mod draw;
mod glyphs;
mod layout;
mod letters;
mod path;
mod pieces;
pub mod presets;
mod raster;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use cosmic_text::fontdb::{self, Source};
use cosmic_text::skrifa::{FontRef, MetadataProvider};
use cosmic_text::{Align, FontSystem, SwashCache};
use reframe_frame::Frame;

use crate::error::{FxError, check_range};

pub use anim::{Effect, ElementState, MAX_STAGGER, TextAnimation, Unit, element_state};
pub use glyphs::{Face, Glyph, Glyphs, Run};
pub use letters::{Letter, Letters, Step};
pub use path::{Line, TextPath};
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

macro_rules! fonts {
    ($($file:literal),* $(,)?) => {
        [$(include_bytes!(concat!("../../../../assets/fonts/", $file)) as &[u8]),*]
    };
}

/// The fonts in the program; `assets/fonts/README.md` says where they are from.
static BUNDLED: [&[u8]; 15] = fonts![
    "NotoSans-Regular.ttf",
    "NotoSans-Bold.ttf",
    "NotoSansArabic-Regular.ttf",
    "Inter.ttf",
    "SpaceGrotesk.ttf",
    "Fredoka.ttf",
    "Oswald.ttf",
    "Anton-Regular.ttf",
    "BebasNeue-Regular.ttf",
    "PlayfairDisplay.ttf",
    "DMSerifDisplay-Regular.ttf",
    "JetBrainsMono.ttf",
    "Caveat.ttf",
    "Pacifico-Regular.ttf",
    "Bangers-Regular.ttf",
];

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

/// Letters that look different from the rest. `None` is as in the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    /// The first letter and the one after the last, counted in `char`s.
    pub from: usize,
    pub to: usize,
    pub font: Option<FontSource>,
    /// Times the size of the rest.
    pub scale: f32,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub color: Option<[u8; 4]>,
    /// In ems of its own size.
    pub letter_spacing: Option<f32>,
    pub highlight: Option<Background>,
}

impl Span {
    pub fn new(from: usize, to: usize) -> Span {
        Span {
            from,
            to,
            font: None,
            scale: 1.0,
            weight: None,
            italic: None,
            underline: None,
            color: None,
            letter_spacing: None,
            highlight: None,
        }
    }
}

/// Colours that run into each other. Points are fractions of the text's box.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub shape: GradientShape,
    /// From 0 to 1, rising.
    pub stops: Vec<(f32, [u8; 4])>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientShape {
    Linear {
        from: [f32; 2],
        to: [f32; 2],
    },
    Radial {
        center: [f32; 2],
        radius: f32,
    },
    /// Clockwise around the centre; `turn` is where it starts from the right, in turns.
    Angular {
        center: [f32; 2],
        turn: f32,
    },
}

impl Gradient {
    fn at(&self, x: f32, y: f32) -> [u8; 4] {
        let along = match self.shape {
            GradientShape::Linear { from, to } => {
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let long = (dx * dx + dy * dy).max(f32::MIN_POSITIVE);
                ((x - from[0]) * dx + (y - from[1]) * dy) / long
            }
            GradientShape::Radial { center, radius } => {
                (x - center[0]).hypot(y - center[1]) / radius.max(f32::MIN_POSITIVE)
            }
            GradientShape::Angular { center, turn } => {
                let angle = (y - center[1]).atan2(x - center[0]);
                (angle / std::f32::consts::TAU - turn).rem_euclid(1.0)
            }
        };
        let after = self.stops.partition_point(|(at, _)| *at <= along);
        let before = after.checked_sub(1).and_then(|i| self.stops.get(i));
        match (before, self.stops.get(after)) {
            (Some((a, from)), Some((b, to))) => {
                let part = (along - a) / (b - a).max(f32::MIN_POSITIVE);
                let mix =
                    |i: usize| f32::from(from[i]) + (f32::from(to[i]) - f32::from(from[i])) * part;
                [mix(0), mix(1), mix(2), mix(3)].map(|v| v.round() as u8)
            }
            (Some((_, color)), None) | (None, Some((_, color))) => *color,
            (None, None) => [0; 4],
        }
    }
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
    /// Colours that run over the text's box, in place of `color`.
    pub fill: Option<Gradient>,
    /// More outlines, each outside of the one before; the first is around `stroke`.
    pub outlines: Vec<Stroke>,
    /// Letters that look different, in their order and without overlaps.
    pub spans: Vec<Span>,
    /// What needs more lines ends in an ellipsis.
    pub max_lines: Option<usize>,
    /// Breaks lines so that they are about as long as each other.
    pub balance: bool,
    /// Puts the text on a line, in the pixels of the picture.
    pub path: Option<TextPath>,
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
            fill: None,
            outlines: Vec::new(),
            spans: Vec::new(),
            max_lines: None,
            balance: false,
            path: None,
            max_width: None,
        }
    }
}

impl TextStyle {
    pub(crate) fn highlight_of(&self, span: usize) -> Option<&Background> {
        self.spans.get(span)?.highlight.as_ref()
    }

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
        for s in self.stroke.iter().chain(&self.outlines) {
            check_range("stroke.width", f64::from(s.width), 0.0, 64.0)?;
        }
        for span in &self.spans {
            check_range("span.scale", f64::from(span.scale), 0.05, 20.0)?;
            check_range("span.size", f64::from(span.scale * self.size), 0.05, 2048.0)?;
            check_range(
                "span.weight",
                f64::from(span.weight.unwrap_or(400)),
                100.0,
                900.0,
            )?;
            let spacing = f64::from(span.letter_spacing.unwrap_or(0.0));
            check_range("span.letter_spacing", spacing, -0.5, 2.0)?;
        }
        if self.max_lines == Some(0) {
            return Err(FxError::bad_param("max_lines", "is 0"));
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
    /// From the top to where the letters of the first line stand.
    pub baseline: f32,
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
    for bytes in BUNDLED {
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
        let database = self.fonts.db_mut();
        let ids = database.load_font_source(Source::Binary(Arc::new(data)));
        // A loaded font goes before an installed one of the same name and weight.
        let looks = |face: &fontdb::FaceInfo| {
            let family = face.families.first().map(|(name, _)| name.clone());
            (family, face.weight, face.style, face.stretch)
        };
        let new: Vec<_> = ids
            .iter()
            .filter_map(|id| database.face(*id))
            .map(looks)
            .collect();
        let installed = database
            .faces()
            .filter(|face| matches!(face.source, Source::File(_)));
        let hidden = installed
            .filter(|face| new.contains(&looks(face)))
            .map(|face| face.id);
        for id in hidden.collect::<Vec<_>>() {
            database.remove_face(id);
        }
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
        draw::check_text(text)?;
        Ok(self.layout(style, text)?.metrics)
    }

    pub fn render(&mut self, style: &TextStyle, text: &str) -> Result<RenderedText, FxError> {
        self.draw(style, text, &[], false)
    }

    /// Renders text with letters, words or lines that move on their own. The picture is as large as it
    /// has to be; `at_rest` says where it would be if nothing moved.
    pub fn render_pieces(
        &mut self,
        style: &TextStyle,
        text: &str,
        moving: &[Pieces<'_>],
    ) -> Result<RenderedText, FxError> {
        self.draw(style, text, moving, false)
    }

    /// Renders text with words in `highlight_words` in `highlight_color`.
    pub fn render_highlighted(
        &mut self,
        style: &TextStyle,
        text: &str,
        highlight_words: &[String],
        highlight_color: [u8; 4],
    ) -> Result<RenderedText, FxError> {
        let bare = |word: &str| {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            word.to_lowercase()
        };
        let wanted: Vec<String> = highlight_words.iter().map(|word| bare(word)).collect();
        let mut spans = Vec::new();
        let mut from = 0;
        for word in text.split(char::is_whitespace) {
            let to = from + word.chars().count();
            if to > from && wanted.contains(&bare(word)) {
                spans.push(Span {
                    color: Some(highlight_color),
                    ..Span::new(from, to)
                });
            }
            from = to + 1;
        }
        let style = TextStyle {
            spans,
            ..style.clone()
        };
        self.draw(&style, text, &[], false)
    }
}

/// How many font files are in use. Text drawn before this grew may look different now.
static FONT_FILES: AtomicUsize = AtomicUsize::new(0);

pub fn font_files() -> usize {
    FONT_FILES.load(Ordering::Acquire)
}

/// Makes a font file known to every text that is drawn from now on, before installed fonts of the
/// same name. Returns its family.
pub fn use_font_file(path: &Path) -> Result<String, FxError> {
    static USED: Mutex<BTreeMap<PathBuf, Option<String>>> = Mutex::new(BTreeMap::new());
    let unusable = || FxError::Font(format!("{} is not a usable font file", path.display()));
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(family) = used.get(path) {
        return family.clone().ok_or_else(unusable);
    }
    if !path.is_file() {
        // It may still be copied.
        return Err(unusable());
    }
    let family = shared().load_font_file(path);
    if family.is_ok() {
        FONT_FILES.fetch_add(1, Ordering::Release);
    }
    used.insert(path.to_owned(), family.as_ref().ok().cloned());
    family
}

/// Whether there is a bundled, loaded or installed font of this family.
pub fn has_family(name: &str) -> bool {
    let mut engine = shared();
    if !engine.has_family(name) {
        engine.load_installed();
    }
    engine.has_family(name)
}

/// A font file in memory.
pub type FontData = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// The fonts of the app and those of the project, without the installed ones: they are the same on
/// every device.
pub fn own_fonts() -> Vec<FontData> {
    let engine = shared();
    let mut found: Vec<FontData> = Vec::new();
    for face in engine.fonts.db().faces() {
        // A file can have several faces.
        if let Source::Binary(data) = &face.source
            && !found.iter().any(|known| Arc::ptr_eq(known, data))
        {
            found.push(Arc::clone(data));
        }
    }
    found
}

/// Those of `signs` that none of [`own_fonts`] can draw. Spaces and signs nobody sees do not count.
pub fn not_in_own_fonts(signs: impl IntoIterator<Item = char>) -> Vec<char> {
    let unseen = |sign: char| {
        sign.is_whitespace()
            || sign.is_control()
            || matches!(sign, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
            || matches!(sign, '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e0fff}')
    };
    let mut missing: Vec<char> = signs.into_iter().filter(|sign| !unseen(*sign)).collect();
    if missing.is_empty() {
        return missing;
    }
    let engine = shared();
    for face in engine.fonts.db().faces() {
        if let Source::Binary(data) = &face.source
            && let Ok(font) = FontRef::from_index(data.as_ref().as_ref(), face.index)
        {
            let signs = font.charmap();
            missing.retain(|sign| signs.map(*sign).is_none());
        }
    }
    missing
}

/// Whether [`own_fonts`] have this family.
pub fn has_own_family(name: &str) -> bool {
    shared().fonts.db().faces().any(|face| {
        let mut names = face.families.iter();
        matches!(face.source, Source::Binary(_))
            && names.any(|(family, _)| family.eq_ignore_ascii_case(name))
    })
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
    shared().render_pieces(style, text, moving)
}

/// The outlines of the letters, with the shared bundled-font engine; see [`TextEngine::letters`].
pub fn text_letters(style: &TextStyle, text: &str) -> Result<Option<Letters>, FxError> {
    shared().letters(style, text)
}

/// The glyphs of a text, with the shared bundled-font engine; see [`TextEngine::glyphs`].
pub fn text_glyphs(style: &TextStyle, text: &str) -> Result<Option<Glyphs>, FxError> {
    shared().glyphs(style, text)
}

/// Measured layout size with the shared bundled-font engine.
pub fn measure_text(style: &TextStyle, text: &str) -> Result<TextMetrics, FxError> {
    shared().measure(style, text)
}

/// Left, top, right and bottom of every word in the box of the text, from its first to its last,
/// without the space after it.
pub fn word_boxes(style: &TextStyle, text: &str) -> Result<Vec<[f32; 4]>, FxError> {
    style.validate()?;
    draw::check_text(text)?;
    let layout = shared().layout(style, text)?;
    let letters = layout.boxes(Unit::Character);
    let mut words = layout.boxes(Unit::Word).to_vec();
    for (index, word) in words.iter_mut().enumerate() {
        let drawn = layout.items.iter().filter(|item| item.word == index);
        let drawn = drawn.filter_map(|item| letters.get(item.letter));
        let left = drawn.clone().map(|b| b[0]).fold(f32::MAX, f32::min);
        let right = drawn.map(|b| b[2]).fold(f32::MIN, f32::max);
        if left < right {
            (word[0], word[2]) = (left, right);
        }
    }
    Ok(words)
}

/// The text with line breaks where this style breaks its lines, so that they stay there when some of
/// it is replaced by something shorter. It has as many characters as before.
pub fn break_lines(style: &TextStyle, text: &str) -> Result<String, FxError> {
    style.validate()?;
    draw::check_text(text)?;
    Ok(shared().broken(style, text))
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
