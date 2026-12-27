//! Hands everything to the renderer as it is, except letters, and stops a page that draws too much.
//!
//! The check of a page cannot tell how many elements a rule applies to. Here everything comes by, one
//! after the other, so the work is counted and has a limit. It is the same on every device.
//!
//! The renderer moves letters to places on the pixels, like CoreGraphics on Apple's systems and like
//! Skia elsewhere. The same page would then look different on each, and moving text would jump from
//! pixel to pixel. It leaves letters where they are when the page is not straight, so it is told that
//! it is turned, by an angle that changes no pixel.

use std::sync::Arc;

use anyrender::filters::Filter;
use anyrender::{
    AntiAliasing, BoxShadowKind, Glyph, GlyphPixelSnap, MaskMode, NonUniformRoundedRect,
    NormalizedCoord, PaintRef, PaintScene, RenderContext,
};
use kurbo::{Affine, Shape, Stroke, Vec2};
use peniko::{BlendMode, Color, Fill, FontData, StyleRef};

/// Far below what a pixel can show, even at the edge of the largest picture.
const TURN: f64 = 1e-12;

/// Each works on many pixels around it, and they are kept until the picture is done.
const MOST_FILTERS: usize = 20;
/// Inside of each other. Each makes the area of the next one larger.
const DEEPEST_FILTERS: usize = 2;
const MOST_SHADOWS: usize = 200;
const MOST_LAYERS: usize = 300;
/// A dash is a shape of its own.
const MOST_DASHES: f64 = 50_000.0;

/// What one picture needed so far.
#[derive(Default)]
pub struct Work {
    filters: usize,
    shadows: usize,
    layers: usize,
    dashes: f64,
    /// For each layer that is open, whether it has a filter.
    open: Vec<bool>,
    /// What there was too much of.
    pub too_much: Option<&'static str>,
}

impl Work {
    /// Whether it may still be done.
    fn allows(&mut self, is_within: bool, what: &'static str) -> bool {
        if !is_within {
            self.too_much.get_or_insert(what);
        }
        is_within
    }
}

pub struct Smooth<'s, S> {
    pub scene: &'s mut S,
    pub work: &'s mut Work,
}

impl<S: RenderContext> RenderContext for Smooth<'_, S> {}

impl<S: PaintScene> PaintScene for Smooth<'_, S> {
    fn reset(&mut self) {
        self.scene.reset();
    }

    fn push_layer(
        &mut self,
        fill: Fill,
        blend: impl Into<BlendMode>,
        alpha: f32,
        transform: Affine,
        clip: &impl Shape,
        filter: Option<Arc<Filter>>,
        backdrop_filter: Option<Arc<Filter>>,
    ) {
        self.work.layers += 1;
        self.work.filters += usize::from(filter.is_some());
        let layers = self.work.layers <= MOST_LAYERS;
        self.work.allows(layers, "see-through or mixed layers");
        let depth = self.work.open.iter().filter(|filter| **filter).count();
        let filters = self.work.filters <= MOST_FILTERS && depth < DEEPEST_FILTERS;
        // The layer itself is still opened, because it will be closed.
        let filter = filter.filter(|_| self.work.allows(filters, "elements with `filter`"));
        self.work.open.push(filter.is_some());
        self.scene
            .push_layer(fill, blend, alpha, transform, clip, filter, backdrop_filter);
    }

    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
        self.work.open.push(false);
        self.scene.push_clip_layer(fill, transform, clip);
    }

    fn push_mask_layer(
        &mut self,
        fill: Fill,
        mode: MaskMode,
        transform: Affine,
        clip: &impl Shape,
    ) {
        self.work.open.push(false);
        self.scene.push_mask_layer(fill, mode, transform, clip);
    }

    fn pop_layer(&mut self) {
        self.work.open.pop();
        self.scene.pop_layer();
    }

    fn stroke<'a>(
        &mut self,
        style: &Stroke,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
        anti_aliasing: AntiAliasing,
    ) {
        if self.work.too_much.is_some() {
            return;
        }
        let pattern: f64 = style.dash_pattern.iter().sum();
        if pattern > 0.0 {
            #[expect(clippy::cast_precision_loss)]
            let count = style.dash_pattern.len() as f64;
            self.work.dashes += shape.perimeter(1.0) / pattern * count;
            let dashes = self.work.dashes <= MOST_DASHES;
            if !self.work.allows(dashes, "dashes in lines") {
                return;
            }
        }
        self.scene.stroke(
            style,
            transform,
            brush,
            brush_transform,
            shape,
            anti_aliasing,
        );
    }

    fn fill<'a>(
        &mut self,
        style: Fill,
        transform: Affine,
        brush: impl Into<PaintRef<'a>>,
        brush_transform: Option<Affine>,
        shape: &impl Shape,
        anti_aliasing: AntiAliasing,
    ) {
        if self.work.too_much.is_some() {
            return;
        }
        self.scene.fill(
            style,
            transform,
            brush,
            brush_transform,
            shape,
            anti_aliasing,
        );
    }

    fn draw_glyphs<'a, 's: 'a>(
        &'s mut self,
        font: &'a FontData,
        font_size: f32,
        _: GlyphPixelSnap,
        normalized_coords: &'a [NormalizedCoord],
        embolden: Vec2,
        style: impl Into<StyleRef<'a>>,
        brush: impl Into<PaintRef<'a>>,
        brush_alpha: f32,
        transform: Affine,
        glyph_transform: Option<Affine>,
        glyphs: impl Iterator<Item = Glyph> + Clone,
        anti_aliasing: AntiAliasing,
    ) {
        if self.work.too_much.is_some() {
            return;
        }
        let [a, b, c, d, e, f] = transform.as_coeffs();
        let is_straight = b == 0.0 && c == 0.0;
        let b = if is_straight { TURN } else { b };
        self.scene.draw_glyphs(
            font,
            font_size,
            GlyphPixelSnap::None,
            normalized_coords,
            embolden,
            style,
            brush,
            brush_alpha,
            Affine::new([a, b, c, d, e, f]),
            glyph_transform,
            glyphs,
            anti_aliasing,
        );
    }

    fn draw_box_shadow(
        &mut self,
        transform: Affine,
        box_shape: &NonUniformRoundedRect,
        offset: Vec2,
        spread: f64,
        std_dev: f64,
        color: Color,
        kind: BoxShadowKind,
    ) {
        if self.work.too_much.is_some() {
            return;
        }
        self.work.shadows += 1;
        let shadows = self.work.shadows <= MOST_SHADOWS;
        if !self.work.allows(shadows, "shadows") {
            return;
        }
        self.scene
            .draw_box_shadow(transform, box_shape, offset, spread, std_dev, color, kind);
    }
}
