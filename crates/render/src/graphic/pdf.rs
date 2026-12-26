//! Stills as a PDF: one page for each, with shapes as shapes and text as text that can be selected and
//! searched. What a PDF has no words for is a picture in it.

use krilla::blend::BlendMode as PdfBlend;
use krilla::color::rgb;
use krilla::geom::{Path as PdfPath, PathBuilder, Point, Size, Transform as PdfTransform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint as pdf;
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
use krilla::{Data, Document};
use reframe_core::canvas::Background;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::layout::Placed;
use reframe_core::graphic::{
    Cap, FillRule, Graphic, Join, LineAlign, Node, NodeKind, Outline, Paint, Place, Stop,
};
use reframe_core::motion::Motions;
use reframe_core::project::Project;
use reframe_core::text::TextContent;
use reframe_core::visual::BlendMode;
use reframe_core::{Rgba, Ticks};
use reframe_fx::text::{Face, ITALIC_SLANT, text_glyphs};
use reframe_media::{PictureFormat, encode_picture};
use tiny_skia::{Path, PathSegment};

use super::{Parts, cutters, measured, part_along, part_down, shape, styled};
use crate::error::{RenderError, Result};
use crate::renderer::Renderer;

/// The size letters are laid out at, as when they are drawn large.
const LAID_OUT: f64 = 1024.0;
/// Of a photo that nobody can see through.
const QUALITY: u8 = 92;

/// What is not as in the project.
#[derive(Debug, Default)]
struct Notes(Vec<String>);

impl Notes {
    fn say(&mut self, note: String) {
        if !self.0.contains(&note) {
            self.0.push(note);
        }
    }
}

/// A page: the only graphic of a project ([`reframe_core::still::Still::as_project`]).
pub struct Sheet {
    pub project: Project,
    /// Only this part of its canvas, in pixels: left, top, width and height.
    pub view: Option<[u32; 4]>,
    /// Points for a pixel of the canvas.
    pub scale: f64,
}

struct Writer {
    notes: Notes,
    fonts: Vec<(Face, Option<Font>)>,
}

impl Renderer {
    /// A PDF with these pages. With it comes what is not as in the project.
    pub fn pdf(&self, pages: &[Sheet], title: &str) -> Result<(Vec<u8>, Vec<String>)> {
        let mut document = Document::new();
        document.set_metadata(
            Metadata::new()
                .title(title.to_owned())
                .creator("reframe".to_owned()),
        );
        let mut writer = Writer {
            notes: Notes::default(),
            fonts: Vec::new(),
        };
        for Sheet {
            project,
            view,
            scale,
        } in pages
        {
            let (w, h) = (project.canvas.width, project.canvas.height);
            let [left, top, wide, high] = view.unwrap_or([0, 0, w, h]).map(f64::from);
            let (w, h) = (w as f32, h as f32);
            let settings = PageSettings::from_wh((wide * scale) as f32, (high * scale) as f32)
                .ok_or(RenderError::NoPicture)?;
            let mut page = document.start_page_with(settings);
            let mut surface = page.surface();
            let seen = Affine::scale(*scale, *scale).after(Affine::translate(-left, -top));
            surface.push_transform(&transform(seen));
            if let Background::Solid(ground) = project.canvas.background
                && ground.a > 0
                && let Some(paper) = shape::rounded_rect(w, h, 0.0)
            {
                surface.set_fill(Some(fill(
                    &Paint::solid(ground),
                    [1.0; 2],
                    FillRule::NonZero,
                )));
                surface.set_stroke(None);
                surface.draw_path(&outline(&paper).ok_or(RenderError::NoPicture)?);
            }
            let drawn = self.parts(project, |parts| {
                let place = Affine::scale(parts.scale, parts.scale);
                surface.push_transform(&transform(place));
                let drawn = writer.all(&mut surface, parts, parts.placed, place);
                surface.pop();
                drawn
            });
            // Everything that was begun has to be ended, also when something went wrong.
            surface.pop();
            surface.finish();
            page.finish();
            drawn?;
        }
        let file = document.finish();
        let file = file.map_err(|error| RenderError::Pdf(format!("{error:?}")))?;
        Ok((file, writer.notes.0))
    }
}

fn transform(a: Affine) -> PdfTransform {
    let [a, b, c, d, e, f] = [a.a, a.b, a.c, a.d, a.e, a.f].map(|v| v as f32);
    PdfTransform::from_row(a, b, c, d, e, f)
}

fn is_finite(a: Affine) -> bool {
    [a.a, a.b, a.c, a.d, a.e, a.f].iter().all(|v| v.is_finite())
}

fn part(value: f64) -> NormalizedF32 {
    NormalizedF32::new(value.clamp(0.0, 1.0) as f32).unwrap_or(NormalizedF32::ONE)
}

fn outline(path: &Path) -> Option<PdfPath> {
    let mut out = PathBuilder::new();
    for step in path.segments() {
        match step {
            PathSegment::MoveTo(p) => out.move_to(p.x, p.y),
            PathSegment::LineTo(p) => out.line_to(p.x, p.y),
            PathSegment::QuadTo(a, p) => out.quad_to(a.x, a.y, p.x, p.y),
            PathSegment::CubicTo(a, b, p) => out.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
            PathSegment::Close => out.close(),
        }
    }
    out.finish()
}

fn color(color: Rgba) -> rgb::Color {
    rgb::Color::new(color.r, color.g, color.b)
}

fn stops(stops: &[Stop]) -> Vec<pdf::Stop> {
    let stops = stops.iter().map(|stop| pdf::Stop {
        offset: part(stop.at),
        color: color(stop.color).into(),
        opacity: part(f64::from(stop.color.a) / 255.0),
    });
    stops.collect()
}

/// A paint in a box of this size, and how much of what is below it covers.
fn paint(paint: &Paint, [w, h]: [f64; 2]) -> (pdf::Paint, NormalizedF32) {
    let boxed = Affine::scale(w, h);
    let paint = match paint {
        Paint::Solid { color: own } => {
            return (color(*own).into(), part(f64::from(own.a) / 255.0));
        }
        Paint::Linear {
            from,
            to,
            stops: own,
        } => pdf::LinearGradient {
            x1: (from[0] * w) as f32,
            y1: (from[1] * h) as f32,
            x2: (to[0] * w) as f32,
            y2: (to[1] * h) as f32,
            transform: PdfTransform::identity(),
            spread_method: pdf::SpreadMethod::Pad,
            stops: stops(own),
            anti_alias: false,
        }
        .into(),
        Paint::Radial {
            center: [x, y],
            radius,
            stops: own,
        } => pdf::RadialGradient {
            fx: *x as f32,
            fy: *y as f32,
            fr: 0.0,
            cx: *x as f32,
            cy: *y as f32,
            cr: *radius as f32,
            transform: transform(boxed),
            spread_method: pdf::SpreadMethod::Pad,
            stops: stops(own),
            anti_alias: false,
        }
        .into(),
        Paint::Angular {
            center: [x, y],
            angle,
            stops: own,
        } => pdf::SweepGradient {
            cx: *x as f32,
            cy: *y as f32,
            start_angle: 0.0,
            end_angle: 360.0,
            transform: transform(boxed.after(Affine::rotate(*angle).about([*x, *y]))),
            spread_method: pdf::SpreadMethod::Pad,
            stops: stops(own),
            anti_alias: false,
        }
        .into(),
    };
    (paint, NormalizedF32::ONE)
}

fn rule(rule: FillRule) -> pdf::FillRule {
    match rule {
        FillRule::EvenOdd => pdf::FillRule::EvenOdd,
        FillRule::NonZero => pdf::FillRule::NonZero,
    }
}

fn fill(look: &Paint, size: [f64; 2], over: FillRule) -> pdf::Fill {
    let (paint, opacity) = paint(look, size);
    pdf::Fill {
        paint,
        opacity,
        rule: rule(over),
    }
}

fn line(look: &Outline, size: [f64; 2], width: f64) -> pdf::Stroke {
    let (paint, opacity) = paint(&look.paint, size);
    let mut dash: Vec<f32> = look.dash.iter().map(|length| *length as f32).collect();
    if dash.len() % 2 == 1 {
        dash.extend_from_within(..);
    }
    pdf::Stroke {
        paint,
        width: width as f32,
        miter_limit: 4.0,
        line_cap: match look.cap {
            Cap::Butt => pdf::LineCap::Butt,
            Cap::Round => pdf::LineCap::Round,
            Cap::Square => pdf::LineCap::Square,
        },
        line_join: match look.join {
            Join::Miter => pdf::LineJoin::Miter,
            Join::Round => pdf::LineJoin::Round,
            Join::Bevel => pdf::LineJoin::Bevel,
        },
        opacity,
        dash: (dash.iter().sum::<f32>() > 0.0).then_some(pdf::StrokeDash {
            array: dash,
            offset: look.dash_offset as f32,
        }),
    }
}

/// Whether a line is drawn from its beginning to its end.
fn is_whole(line: &Outline) -> bool {
    (line.trim_start, line.trim_end) == (0.0, 1.0)
}

/// Why a part has to be a picture, if it has to.
fn as_picture(node: &Node) -> Option<&'static str> {
    if node.blur > 0.0 {
        return Some("Blurred parts are pictures.");
    }
    if node.matte.is_some() || node.brush.is_some() {
        return Some("Parts that are cut by others or by a brush are pictures.");
    }
    if node.hand.is_some() {
        return Some("Parts that are drawn by hand are pictures.");
    }
    if !node.all_strokes().all(is_whole) {
        return Some("Lines that are shown in part are pictures.");
    }
    match &node.kind {
        NodeKind::Group {
            stack: _,
            clip: _,
            combine: _,
            children: _,
        } if node.scroll.is_none() => None,
        // Nobody expects anything else.
        NodeKind::Image { .. } => Some(""),
        NodeKind::Rectangle { .. }
        | NodeKind::Ellipse {}
        | NodeKind::Polygon { .. }
        | NodeKind::Path { .. }
        | NodeKind::Text { .. }
        | NodeKind::Chart { .. } => None,
        _ => Some("Devices, marks, paintings and particles are pictures."),
    }
}

impl Writer {
    fn blend(&mut self, mode: BlendMode) -> Option<PdfBlend> {
        Some(match mode {
            BlendMode::Normal => return None,
            BlendMode::Multiply => PdfBlend::Multiply,
            BlendMode::Screen => PdfBlend::Screen,
            BlendMode::Overlay => PdfBlend::Overlay,
            BlendMode::Darken => PdfBlend::Darken,
            BlendMode::Lighten => PdfBlend::Lighten,
            BlendMode::ColorDodge => PdfBlend::ColorDodge,
            BlendMode::ColorBurn => PdfBlend::ColorBurn,
            BlendMode::HardLight => PdfBlend::HardLight,
            BlendMode::SoftLight => PdfBlend::SoftLight,
            BlendMode::Difference => PdfBlend::Difference,
            BlendMode::Exclusion => PdfBlend::Exclusion,
            BlendMode::Hue => PdfBlend::Hue,
            BlendMode::Saturation => PdfBlend::Saturation,
            BlendMode::Color => PdfBlend::Color,
            BlendMode::Luminosity => PdfBlend::Luminosity,
            BlendMode::Add => {
                let note = "PDF does not know the blend mode \"add\"; it is \"screen\" there.";
                self.notes.say(note.to_owned());
                PdfBlend::Screen
            }
        })
    }

    fn all(
        &mut self,
        surface: &mut Surface<'_>,
        parts: &mut Parts<'_>,
        nodes: &[Placed<'_>],
        parent: Affine,
    ) -> Result<()> {
        let cutters = cutters(nodes);
        for placed in nodes.iter().filter(|own| !cutters.contains(&own.node.id)) {
            self.node(surface, parts, placed, nodes, parent)?;
        }
        Ok(())
    }

    fn node(
        &mut self,
        surface: &mut Surface<'_>,
        parts: &mut Parts<'_>,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        parent: Affine,
    ) -> Result<()> {
        let node = placed.node;
        if node.opacity <= 0.0 || !is_finite(placed.local) {
            return Ok(());
        }
        let blend = self.blend(node.blend);
        if let Some(why) = as_picture(node) {
            if !why.is_empty() {
                self.notes.say(why.to_owned());
            }
            return Self::picture(surface, parts, placed, beside, parent, blend, false);
        }
        if let NodeKind::Text { content, .. } = &node.kind
            && Text::of(content, placed)?.is_none()
        {
            let words: String = content.text.chars().take(40).collect();
            self.notes.say(format!(
                "{words:?} has a box, a shadow, an emoji or the like, and is a picture: it cannot be selected."
            ));
            return Self::picture(surface, parts, placed, beside, parent, blend, false);
        }
        if node.shadow.is_some() {
            Self::picture(surface, parts, placed, beside, parent, None, true)?;
        }
        let mut pushed = 1;
        surface.push_transform(&transform(placed.local));
        if let Some(blend) = blend {
            surface.push_blend_mode(blend);
            pushed += 1;
        }
        if node.opacity < 1.0 {
            surface.push_opacity(part(node.opacity));
            pushed += 1;
        }
        // Blend modes of what is in it go no further than its edge.
        if blend.is_some() || node.opacity < 1.0 || mixes(node) {
            surface.push_isolated();
            pushed += 1;
        }
        let drawn = self.content(surface, parts, placed, parent.after(placed.local));
        (0..pushed).for_each(|_| surface.pop());
        drawn
    }

    fn content(
        &mut self,
        surface: &mut Surface<'_>,
        parts: &mut Parts<'_>,
        placed: &Placed<'_>,
        place: Affine,
    ) -> Result<()> {
        let [w, h] = placed.size;
        if placed.node.combined().is_some() {
            return self.shape(surface, parts, placed);
        }
        match &placed.node.kind {
            NodeKind::Group { clip, .. } => {
                let window = shape::rounded_rect(w as f32, h as f32, 0.0);
                let window = window.filter(|_| *clip).as_ref().and_then(outline);
                if *clip && window.is_none() {
                    return Ok(());
                }
                if let Some(window) = &window {
                    surface.push_clip_path(window, &pdf::FillRule::NonZero);
                }
                let drawn = self.all(surface, parts, &placed.children, place);
                if window.is_some() {
                    surface.pop();
                }
                drawn
            }
            NodeKind::Chart { chart } => {
                let size = placed.size.map(|side| side.max(1.0));
                let state = parts.artist.number(placed.node, super::P::ChartState);
                let graphic = Graphic {
                    nodes: chart.nodes(size, state, 1.0, &measured),
                    ..Graphic::new(size[0], size[1])
                };
                let rest = Motions::rest();
                let moment = super::Moment {
                    keyframes: &Default::default(),
                    time: Ticks::ZERO,
                    motions: &rest,
                };
                let inside = graphic.layout(size, moment, &measured);
                self.all(surface, parts, &inside, place)
            }
            NodeKind::Text { content, .. } => self.text(surface, placed, content),
            _ => self.shape(surface, parts, placed),
        }
    }

    fn picture(
        surface: &mut Surface<'_>,
        parts: &mut Parts<'_>,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        parent: Affine,
        blend: Option<PdfBlend>,
        only_shadow: bool,
    ) -> Result<()> {
        let Some(drawn) = parts.picture(placed, beside, Some(parent), only_shadow)? else {
            return Ok(());
        };
        let frame = &drawn.frame;
        let solid = frame.data().chunks_exact(4).all(|pixel| pixel[3] == 255);
        let image = match solid {
            true => {
                let file = encode_picture(frame, PictureFormat::Jpeg, QUALITY);
                let file = file.map_err(|error| RenderError::Pdf(error.to_string()))?;
                Image::from_jpeg(file.into(), true).map_err(RenderError::Pdf)?
            }
            false => Image::from_rgba8(frame.data().to_vec(), frame.width(), frame.height()),
        };
        let [left, top, wide, high] = drawn.area;
        let Some(size) = Size::from_wh(wide as f32, high as f32) else {
            return Ok(());
        };
        surface.push_transform(&transform(Affine::translate(left, top)));
        if let Some(blend) = blend {
            surface.push_blend_mode(blend);
        }
        surface.draw_image(image, size);
        if blend.is_some() {
            surface.pop();
        }
        surface.pop();
        Ok(())
    }

    fn shape(
        &mut self,
        surface: &mut Surface<'_>,
        parts: &Parts<'_>,
        placed: &Placed<'_>,
    ) -> Result<()> {
        let (node, size) = (placed.node, placed.size);
        let Some(drawn) = parts.artist.outline(placed, 4.0) else {
            return Ok(());
        };
        let Some(path) = outline(&drawn) else {
            return Ok(());
        };
        let over = match &node.kind {
            NodeKind::Path { rule, .. } => *rule,
            _ => FillRule::NonZero,
        };
        let lowest = node.fill.iter().map(|look| (look, 1.0, BlendMode::Normal));
        let more = node.fills.iter().filter(|coat| !coat.hidden);
        let more = more.map(|coat| (&coat.look, coat.opacity, coat.blend));
        for (look, opacity, blend) in lowest.chain(more) {
            surface.set_fill(Some(fill(look, size, over)));
            surface.set_stroke(None);
            self.coat(surface, opacity, blend, |surface| surface.draw_path(&path));
        }
        let lowest = node
            .stroke
            .iter()
            .map(|look| (look, 1.0, BlendMode::Normal));
        let more = node.strokes.iter().filter(|coat| !coat.hidden);
        let more = more.map(|coat| (&coat.look, coat.opacity, coat.blend));
        let closed = shape::closed(&drawn);
        for (look, opacity, blend) in lowest.chain(more).filter(|(look, ..)| look.width > 0.0) {
            surface.set_fill(None);
            let side = match closed {
                true => look.align,
                false => LineAlign::Center,
            };
            if side == LineAlign::Center {
                surface.set_stroke(Some(line(look, size, look.width)));
                self.coat(surface, opacity, blend, |surface| surface.draw_path(&path));
                continue;
            }
            // Twice as wide, and only the half that is wanted.
            let (half, by) = match side {
                LineAlign::Inside => (outline(&drawn), rule(over)),
                _ => (around(&drawn, look.width * 8.0), pdf::FillRule::EvenOdd),
            };
            let Some(half) = half else {
                continue;
            };
            surface.set_stroke(Some(line(look, size, look.width * 2.0)));
            self.coat(surface, opacity, blend, |surface| {
                surface.push_clip_path(&half, &by);
                surface.draw_path(&path);
                surface.pop();
            });
        }
        Ok(())
    }

    fn coat(
        &mut self,
        surface: &mut Surface<'_>,
        opacity: f64,
        blend: BlendMode,
        draw: impl FnOnce(&mut Surface<'_>),
    ) {
        let blend = self.blend(blend);
        if let Some(blend) = blend {
            surface.push_blend_mode(blend);
        }
        if opacity < 1.0 {
            surface.push_opacity(part(opacity));
        }
        draw(surface);
        if opacity < 1.0 {
            surface.pop();
        }
        if blend.is_some() {
            surface.pop();
        }
    }

    /// `None` when the licence of the font forbids it, or it cannot be read.
    fn font(&mut self, face: &Face) -> Option<Font> {
        if let Some((_, font)) = self.fonts.iter().find(|(known, _)| known.is(face)) {
            return font.clone();
        }
        let font = face.embeds.then(|| {
            let data: std::sync::Arc<dyn AsRef<[u8]> + Send + Sync> =
                std::sync::Arc::new(face.clone());
            let weight = [(Tag::new(b"wght"), f32::from(face.weight))];
            let axes: &[_] = if face.weight > 0 { &weight } else { &[] };
            Font::new_variable(Data::from(data), face.index, axes)
        });
        let font = font.flatten();
        if font.is_none() {
            self.notes.say(format!(
                "The licence of the font {:?} does not allow it in a file. Its letters are shapes and cannot be selected.",
                face.name
            ));
        }
        self.fonts.push((face.clone(), font.clone()));
        font
    }

    fn text(
        &mut self,
        surface: &mut Surface<'_>,
        placed: &Placed<'_>,
        content: &TextContent,
    ) -> Result<()> {
        let Some(text) = Text::of(content, placed)? else {
            return Ok(());
        };
        surface.push_transform(&transform(text.place));
        let size = text.size;
        let plain = Paint::solid(content.color);
        let ink = content.fill.as_ref().unwrap_or(&plain);
        let shapes: Vec<(PdfPath, Option<[u8; 4]>)> = text
            .letters
            .iter()
            .filter_map(|(path, color)| Some((outline(path)?, *color)))
            .collect();
        // The widest line lies lowest.
        for (width, [r, g, b, a]) in text.lines.iter().rev() {
            let look = Outline {
                join: Join::Round,
                ..Outline::new(Rgba::new(*r, *g, *b, *a), 2.0 * width)
            };
            surface.set_fill(None);
            surface.set_stroke(Some(line(&look, size, 2.0 * width)));
            shapes.iter().for_each(|(path, _)| surface.draw_path(path));
        }
        surface.set_stroke(None);
        let own = |color: Option<[u8; 4]>| {
            let own = color.map(|[r, g, b, a]| Paint::solid(Rgba::new(r, g, b, a)));
            fill(own.as_ref().unwrap_or(ink), size, FillRule::NonZero)
        };
        let fonts: Vec<Option<Font>> = text.runs.iter().map(|run| self.font(&run.face)).collect();
        if fonts.iter().any(Option::is_none) {
            for (path, color) in &shapes {
                surface.set_fill(Some(own(*color)));
                surface.draw_path(path);
            }
            surface.pop();
            return Ok(());
        }
        for (run, font) in text.runs.iter().zip(fonts) {
            let (Some(font), Some(first)) = (font, run.glyphs.first()) else {
                continue;
            };
            let glyphs: Vec<KrillaGlyph> = run
                .glyphs
                .iter()
                .enumerate()
                .map(|(i, glyph)| {
                    let next = run.glyphs.get(i + 1);
                    let width = next.map_or(glyph.width, |next| (next.x - glyph.x) / run.size);
                    let [right, up] = glyph.shift;
                    let id = GlyphId::new(u32::from(glyph.id));
                    KrillaGlyph::new(id, width, right, up, 0.0, glyph.letters.clone(), None)
                })
                .collect();
            surface.set_fill(Some(own(run.color)));
            if run.italic {
                let lean = ITALIC_SLANT;
                let lean = PdfTransform::from_row(1.0, 0.0, -lean, 1.0, lean * run.baseline, 0.0);
                surface.push_transform(&lean);
            }
            let start = Point::from_xy(first.x, run.baseline);
            surface.draw_glyphs(start, &glyphs, font, &run.text, run.size, false);
            if run.underline
                && let Some(last) = run.glyphs.last()
            {
                let (top, high) = (run.baseline + run.size * 0.1, run.size * 0.06);
                let right = last.x + last.width * run.size;
                let mut under = PathBuilder::new();
                under.move_to(first.x, top);
                under.line_to(right, top);
                under.line_to(right, top + high);
                under.line_to(first.x, top + high);
                under.close();
                if let Some(under) = under.finish() {
                    surface.draw_path(&under);
                }
            }
            if run.italic {
                surface.pop();
            }
        }
        surface.pop();
        Ok(())
    }
}

/// Everything around a shape, and not the shape itself, filled by the even-odd rule.
fn around(path: &Path, by: f64) -> Option<PdfPath> {
    let bounds = path.bounds();
    let by = by as f32;
    let mut out = tiny_skia::PathBuilder::new();
    out.push_path(path);
    out.push_rect(tiny_skia::Rect::from_ltrb(
        bounds.left() - by,
        bounds.top() - by,
        bounds.right() + by,
        bounds.bottom() + by,
    )?);
    outline(&out.finish()?)
}

/// Whether its fills and lines blend with each other.
fn mixes(node: &Node) -> bool {
    let fills = node.fills.iter().map(|coat| coat.blend);
    let lines = node.strokes.iter().map(|coat| coat.blend);
    fills.chain(lines).any(|blend| blend != BlendMode::Normal)
}

/// A text laid out large, with the way back to its size.
struct Text {
    /// From the letters to the box of the node.
    place: Affine,
    /// Of all letters together, which their paint goes by.
    size: [f64; 2],
    runs: Vec<reframe_fx::text::Run>,
    letters: Vec<(Path, Option<[u8; 4]>)>,
    /// How far each line around the letters reaches, and its colour.
    lines: Vec<(f64, [u8; 4])>,
}

impl Text {
    /// `None` when it cannot be written as letters.
    fn of(content: &TextContent, placed: &Placed<'_>) -> Result<Option<Text>> {
        let vertical = match &placed.node.kind {
            NodeKind::Text { vertical, .. } => *vertical,
            _ => Place::Start,
        };
        if content.char_animation.is_some() {
            return Ok(None);
        }
        let by = LAID_OUT / (content.size * placed.text_scale);
        let style = styled(content, placed.text_scale * by, placed.wrap * by);
        let Some(glyphs) = text_glyphs(&style, &content.text)? else {
            return Ok(None);
        };
        let Some(letters) = reframe_fx::text::text_letters(&style, &content.text)? else {
            return Ok(None);
        };
        let lines: Vec<(f64, [u8; 4])> = style
            .stroke
            .iter()
            .chain(&style.outlines)
            .scan(0.0, |reach, line| {
                *reach += f64::from(line.width);
                Some((*reach, line.color))
            })
            .collect();
        let x = (placed.size[0] * by - f64::from(glyphs.width)) * part_along(content.align);
        let y = (placed.size[1] * by - f64::from(glyphs.height)) * part_down(vertical);
        let small = 1.0 / by;
        let letters = letters.letters.iter();
        Ok(Some(Text {
            place: Affine::scale(small, small).after(Affine::translate(x, y)),
            size: [f64::from(glyphs.width), f64::from(glyphs.height)],
            runs: glyphs.runs,
            letters: letters
                .filter_map(|letter| Some((super::window::path(&letter.steps)?, letter.color)))
                .collect(),
            lines,
        }))
    }
}
