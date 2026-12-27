//! Blitz with one page.

use std::sync::Arc;
use std::time::Duration;

use anyrender::ImageRenderer as _;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{DocumentConfig, FontContext};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
use parley::fontique::{Blob, Collection, CollectionOptions, GenericFamily, Script, SourceCache};
use reframe_frame::Frame;

use crate::loading::Given;
use crate::painter::{Smooth, Work};
use crate::parts::{self, Look, Part};
use crate::{PageError, Placed, Props, Result, boxes};

pub struct Engine {
    html: String,
    scale: f64,
    size: (u32, u32),
    fonts: FontContext,
    given: Arc<Given>,
    renderer: VelloCpuImageRenderer,
    /// The document and the time it is at. It cannot go back.
    shown: Option<(HtmlDocument, f64)>,
}

impl Engine {
    pub fn new(html: String, layout: [u32; 2], scale: f64, props: &Props) -> Engine {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let side = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
        let size = (side(layout[0]), side(layout[1]));
        Engine {
            html,
            scale,
            size,
            fonts: fonts(props),
            given: Arc::new(Given::new(&props.pictures)),
            renderer: VelloCpuImageRenderer::new(size.0, size.1),
            shown: None,
        }
    }

    fn open(&self) -> HtmlDocument {
        #[expect(clippy::cast_possible_truncation)]
        let viewport = Viewport::new(
            self.size.0,
            self.size.1,
            self.scale as f32,
            // Not what the computer is set to: the page would look different elsewhere.
            ColorScheme::Light,
        );
        let config = DocumentConfig {
            viewport: Some(viewport),
            net_provider: Some(Arc::clone(&self.given) as _),
            font_ctx: Some(self.fonts.clone()),
            ..DocumentConfig::default()
        };
        let mut document = HtmlDocument::from_markup(&self.html, config);
        // Animations begin at the first time they are seen.
        document.resolve_frame(Timestamp::ZERO);
        document
    }

    /// The document at a time.
    fn at(&mut self, seconds: f64) -> HtmlDocument {
        let (mut document, _) = match self.shown.take() {
            Some((document, at)) if at <= seconds => (document, at),
            _ => (self.open(), 0.0),
        };
        document.resolve_frame(Timestamp::from_duration(Duration::from_secs_f64(seconds)));
        document
    }

    pub fn boxes(&mut self, seconds: f64) -> Vec<Placed> {
        let document = self.at(seconds);
        let found = boxes::boxes(&document, self.scale);
        self.shown = Some((document, seconds));
        found
    }

    pub fn parts(&mut self, seconds: f64) -> Option<Part> {
        let document = self.at(seconds);
        let found = parts::read(&document, self.scale);
        self.shown = Some((document, seconds));
        found
    }

    pub fn looks(&mut self, times: &[f64]) -> Vec<Vec<Look>> {
        let looks = |seconds: &f64| self.parts(*seconds).map(|part| part.looks());
        times
            .iter()
            .map(looks)
            .map(Option::unwrap_or_default)
            .collect()
    }

    pub fn frame(&mut self, seconds: f64) -> Result<Arc<Frame>> {
        let mut document = self.at(seconds);
        let (width, height) = self.size;
        let (mut pixels, mut work) = (Vec::new(), Work::default());
        // It draws over what was there before.
        self.renderer.reset();
        self.renderer.render_to_vec(
            |scene| {
                let mut scene = Smooth {
                    scene,
                    work: &mut work,
                };
                blitz_paint::paint_scene(&mut scene, document.as_mut(), 1.0, width, height, 0, 0);
            },
            &mut pixels,
        );
        self.shown = Some((document, seconds));
        if let Some(what) = work.too_much {
            return Err(PageError::TooMuch(what));
        }
        straighten(&mut pixels);
        let frame = Frame::from_rgba(width, height, pixels);
        frame.map(Arc::new).map_err(|_| PageError::Crashed)
    }
}

/// The renderer gives colours that are multiplied with alpha, and frames have them as they are.
fn straighten(pixels: &mut [u8]) {
    let (pixels, _) = pixels.as_chunks_mut::<4>();
    for pixel in pixels {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            *pixel = [0; 4];
        } else if alpha < 255 {
            for color in &mut pixel[..3] {
                let straight = (u32::from(*color) * 255 + alpha / 2) / alpha;
                *color = u8::try_from(straight).unwrap_or(u8::MAX);
            }
        }
    }
}

/// Which fonts stand in for the general names, those that are there.
const GENERAL: &[(GenericFamily, &str)] = &[
    (GenericFamily::SansSerif, "Inter"),
    (GenericFamily::SystemUi, "Inter"),
    (GenericFamily::Serif, "Playfair Display"),
    (GenericFamily::Monospace, "JetBrains Mono"),
    (GenericFamily::Cursive, "Caveat"),
];

fn fonts(props: &Props) -> FontContext {
    let mut context = FontContext {
        source_cache: SourceCache::new_shared(),
        collection: Collection::new(CollectionOptions {
            shared: false,
            // They differ between computers.
            system_fonts: false,
        }),
    };
    let collection = &mut context.collection;
    let mut all = Vec::new();
    for font in &props.fonts {
        let families = collection.register_fonts(Blob::new(Arc::clone(font)), None);
        all.extend(families.into_iter().map(|(family, _)| family));
    }
    all.dedup();
    for (general, name) in GENERAL {
        let first = collection.family_id(name);
        let families = first.into_iter().chain(all.iter().copied());
        collection.append_generic_families(*general, families);
    }
    collection.append_generic_families(GenericFamily::Emoji, all.iter().copied());
    // For a page that names a font and nothing behind it, and for signs the font does not have.
    for script in [b"Latn", b"Arab", b"Cyrl", b"Grek", b"Zyyy", b"Zinh"] {
        collection.set_fallbacks(Script::from_bytes(*script), all.iter().copied());
    }
    context
}
