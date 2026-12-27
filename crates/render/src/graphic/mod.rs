//! Drawing graphic clips with `tiny-skia`.
//!
//! A graphic is drawn at the size it has on screen, so it stays sharp when its clip is enlarged.
//! `tiny-skia` works with premultiplied alpha; the finished picture becomes a [`Frame`] once, at
//! the end. Text comes from the text engine that text clips use, blurs and shrinking from
//! `reframe-engine`.
//!
//! A node that blurs, casts a shadow, is cut by another, blends or is see-through as a whole gets a
//! layer of its own. Blurs are worked out on a smaller layer the wider they are, which looks the
//! same and takes a fraction of the time.

mod brush;
pub(crate) mod device;
mod far;
mod hand;
mod kept;
mod parts;
mod pdf;
mod photo;
mod places;
mod shape;
mod window;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use rayon::prelude::*;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::chart::Chart;
use reframe_core::graphic::combine;
use reframe_core::graphic::hand::{Hand, Mark as HandMark, Particles, Shading, Tool};
use reframe_core::graphic::layout::{Moment, Placed};
use reframe_core::graphic::{
    Cap, Fit, Graphic, ImageFit, Join, LineAlign, Matte, MatteBy, Node, NodeKind,
    NodeProperty as P, Paint, Place,
};
use reframe_core::motion::{Motion, Motions, Side, Wipe};
use reframe_core::project::{AssetKind, Id};
use reframe_core::property::PropertyPath;
use reframe_core::text::{Align, Shadow, TextContent};
use reframe_core::time::Ticks;
use reframe_core::visual::BlendMode as CoreBlend;
use reframe_engine::{BlurKind, ResizeFilter, blur, resize};
use reframe_frame::Frame;
use reframe_fx::text::{TextStyle, measure_text, word_boxes};
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, Mask, Pattern, Pixmap, PixmapPaint, SpreadMode, Transform,
};

use hand::Sketch;
pub(crate) use kept::Kept;
use kept::Still;
pub use parts::{Drawn, Parts, part_of, visible_part};
pub use pdf::Sheet;
pub use places::{NodePlace, node_places};
use shape::StrokeNow;
pub use window::letters;
pub use window::{Window, text_outline};

use crate::error::{RenderError, Result};
use crate::look;
use crate::renderer::{Ctx, Renderer};
use crate::source::{self, lock};
use crate::text;

/// Standard deviations a blur reaches out to.
const REACH: f32 = 3.0;
/// A blur is worked out at the smallest size at which it is still this many pixels wide.
const FINE_BLUR: f32 = 4.0;
/// The largest picture of a graphic, in pixels (8K).
pub(crate) const MAX_PIXELS: f64 = 7680.0 * 4320.0;
/// How many times the size of the picture all layers of one graphic may have together. What is
/// beyond is drawn without blur, shadow and matte, so a hostile file cannot stall the app.
const LAYER_ALLOWANCE: f64 = 64.0;
/// Still neighbours are kept as one picture when they are at least this many nodes, or have a blur,
/// a shadow or a matte.
const WORTH_KEEPING: usize = 16;
/// The largest letters the text engine draws; bigger ones are enlarged.
const MAX_LETTERS: f64 = 1024.0;

/// Where and how a node is drawn.
#[derive(Clone, Copy)]
struct At {
    /// From the coordinates of its parent to pixels.
    place: Transform,
    /// The same of the graphic itself.
    frame: Transform,
    alpha: f32,
    /// Whether it changes its place, and its size, while the clip plays.
    moves: bool,
    grows: bool,
    /// How far animations have moved it from where it rests, in pixels.
    drift: [f32; 2],
}

/// A rectangle of pixels: left, top, right, bottom.
#[derive(Clone, Copy, Debug)]
struct Area([f32; 4]);

impl Area {
    fn union(self, other: Area) -> Area {
        let (a, b) = (self.0, other.0);
        Area([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    }

    fn within(self, other: Area) -> Area {
        let (a, b) = (self.0, other.0);
        Area([
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ])
    }

    fn meets(self, other: Area) -> bool {
        let (a, b) = (self.0, other.0);
        a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
    }

    fn holds(self, other: Area) -> bool {
        let (a, b) = (self.0, other.0);
        a[0] <= b[0] && a[1] <= b[1] && b[2] <= a[2] && b[3] <= a[3]
    }

    fn grown(self, by: f32) -> Area {
        let [left, top, right, bottom] = self.0;
        Area([left - by, top - by, right + by, bottom + by])
    }

    fn placed(self, place: Transform) -> Area {
        let [left, top, right, bottom] = self.0;
        let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
        let corners = corners.map(|(x, y)| {
            let (x, y) = (
                place.sx * x + place.kx * y + place.tx,
                place.ky * x + place.sy * y + place.ty,
            );
            Area([x, y, x, y])
        });
        let [first, rest @ ..] = corners;
        rest.into_iter().fold(first, Area::union)
    }
}

/// The scale a graphic is drawn at for a clip that is enlarged `zoom` times: a few steps, so that
/// a growing clip does not ask for a new picture on every frame.
pub(crate) fn zoom_step(zoom: f64) -> f64 {
    if !zoom.is_finite() || zoom <= 0.0 || (zoom - 1.0).abs() < 1e-6 {
        return 1.0;
    }
    let steps = (zoom.log2() * 2.0 - 1e-6).ceil();
    (steps / 2.0).exp2().clamp(0.125, 4.0)
}

fn sk_transform(a: Affine) -> Transform {
    Transform::from_row(
        a.a as f32, a.b as f32, a.c as f32, a.d as f32, a.e as f32, a.f as f32,
    )
}

/// Pixels per unit: a mean of both axes when they differ.
fn scale_of(place: Transform) -> f32 {
    (place.sx * place.sy - place.kx * place.ky).abs().sqrt()
}

fn sk_blend(mode: CoreBlend) -> BlendMode {
    match mode {
        CoreBlend::Normal => BlendMode::SourceOver,
        CoreBlend::Multiply => BlendMode::Multiply,
        CoreBlend::Screen => BlendMode::Screen,
        CoreBlend::Overlay => BlendMode::Overlay,
        CoreBlend::Darken => BlendMode::Darken,
        CoreBlend::Lighten => BlendMode::Lighten,
        CoreBlend::ColorDodge => BlendMode::ColorDodge,
        CoreBlend::ColorBurn => BlendMode::ColorBurn,
        CoreBlend::HardLight => BlendMode::HardLight,
        CoreBlend::SoftLight => BlendMode::SoftLight,
        CoreBlend::Difference => BlendMode::Difference,
        CoreBlend::Exclusion => BlendMode::Exclusion,
        CoreBlend::Add => BlendMode::Plus,
        CoreBlend::Hue => BlendMode::Hue,
        CoreBlend::Saturation => BlendMode::Saturation,
        CoreBlend::Color => BlendMode::Color,
        CoreBlend::Luminosity => BlendMode::Luminosity,
    }
}

fn pixmap(width: u32, height: u32) -> Result<Pixmap> {
    Pixmap::new(width, height)
        .ok_or_else(|| reframe_frame::FrameError::BadDimensions(width, height).into())
}

/// Straight alpha, as everywhere outside this module.
pub(crate) fn to_frame(pixmap: Pixmap) -> Result<Frame> {
    let (width, height) = (pixmap.width(), pixmap.height());
    let mut data = pixmap.take();
    data.par_chunks_mut(width as usize * 4).for_each(|row| {
        for px in row.as_chunks_mut::<4>().0 {
            let alpha = u32::from(px[3]);
            if alpha != 0 && alpha != 255 {
                for c in &mut px[..3] {
                    *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
    });
    Ok(Frame::from_rgba(width, height, data)?)
}

fn to_pixmap(frame: &Frame) -> Result<Pixmap> {
    let mut out = pixmap(frame.width(), frame.height())?;
    let row = frame.width() as usize * 4;
    out.data_mut()
        .par_chunks_mut(row)
        .zip(frame.data().par_chunks(row))
        .for_each(|(out, row)| {
            let pixels = out.as_chunks_mut::<4>().0.iter_mut();
            for (out, px) in pixels.zip(row.as_chunks::<4>().0) {
                let alpha = u32::from(px[3]);
                for (o, c) in out[..3].iter_mut().zip(px) {
                    *o = ((u32::from(*c) * alpha + 127) / 255) as u8;
                }
                out[3] = px[3];
            }
        });
    Ok(out)
}

/// How big the letters of `content` get, in the graphic's units.
/// How large the text of a node is, with its letters scaled and its lines broken at `wrap`.
pub fn measured(content: &TextContent, scale: f64, wrap: f64) -> [f64; 2] {
    // Letters larger than the engine draws are measured smaller.
    let by = (MAX_LETTERS / (content.size * scale)).min(1.0);
    let style = styled(content, scale * by, wrap * by);
    match measure_text(&style, &content.text) {
        Ok(size) => [f64::from(size.width) / by, f64::from(size.height) / by],
        Err(_) => [0.0, 0.0],
    }
}

fn styled(content: &TextContent, scale: f64, wrap: f64) -> TextStyle {
    TextStyle {
        max_width: Some(text::wrap(wrap)),
        ..text::style(content, scale, 1)
    }
}

impl Renderer {
    /// The picture of a graphic clip at `rel` after its start, and its pixels per canvas pixel.
    /// `zoom` is how much the clip is enlarged on the canvas.
    pub(crate) fn graphic_picture(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        graphic: &Graphic,
        rel: Ticks,
        zoom: f64,
    ) -> Result<(Arc<Frame>, f64)> {
        let canvas = &ctx.project.canvas;
        let canvas = [f64::from(canvas.width), f64::from(canvas.height)];
        let (units, _) = graphic.frame(canvas);
        let (full, own) = match graphic.fit {
            Fit::Canvas => ([f64::from(ctx.w), f64::from(ctx.h)], canvas[0]),
            Fit::Own => (units.map(|side| side * ctx.scale), graphic.width),
        };
        let most = (MAX_PIXELS / (full[0] * full[1])).sqrt();
        let zoom = zoom_step(zoom).min(most);
        let side = |v: f64| (v * zoom).round().clamp(1.0, 16_384.0) as u32;
        let size = (side(full[0]), side(full[1]));
        let density = f64::from(size.0) / own;

        let ears = |listen: &_, rel| self.hears(ctx.project, clip, listen, rel);
        let motions = clip.motions(rel, &ears);
        let mut artist = Artist {
            renderer: self,
            ctx,
            clip,
            moment: Moment {
                keyframes: &clip.keyframes,
                time: rel,
                motions: &motions,
            },
            moving: moving_nodes(clip),
            sizes: [[graphic.width, graphic.height], units],
            allowance: LAYER_ALLOWANCE * f64::from(size.0) * f64::from(size.1),
            close: false,
            shadow_of: None,
        };
        let nodes = graphic.nodes.iter();
        let still = motions.children_rest(None)
            && !motions.films()
            && !films_by_hand(clip)
            && nodes.clone().all(|node| artist.is_still(node));
        let key = match still {
            true => Some(artist.still(&graphic.nodes, &[], size)?),
            false => None,
        };
        if let Some(key) = &key {
            let mut state = lock(&self.state);
            let hit = state.graphics.frames.get(|(g, k)| g == graphic && k == key);
            if let Some(frame) = hit {
                return Ok((frame, density));
            }
        }
        let placed = graphic.layout(canvas, artist.moment, &measured);
        let mut picture = pixmap(size.0, size.1)?;
        let place = Transform::from_scale(
            (f64::from(size.0) / units[0]) as f32,
            (f64::from(size.1) / units[1]) as f32,
        );
        let at = At {
            place,
            frame: place,
            alpha: 1.0,
            moves: false,
            grows: false,
            drift: [0.0, 0.0],
        };
        if still {
            artist.nodes(&mut picture, &placed, at, None)?;
        } else {
            artist.kept_nodes(&mut picture, &placed, at)?;
        }
        let frame = Arc::new(to_frame(picture)?);
        if let Some(key) = key {
            let bytes = frame.data().len();
            let mut state = lock(&self.state);
            let key = (graphic.clone(), key);
            state.graphics.frames.put(key, Arc::clone(&frame), bytes);
        }
        Ok((frame, density))
    }

    /// Whether the graphic looks the same at every moment of its clip.
    pub(crate) fn graphic_holds_still(
        &self,
        project: &reframe_core::Project,
        clip: &Clip,
        graphic: &Graphic,
    ) -> bool {
        let mut still =
            moving_nodes(clip).is_empty() && !films_by_hand(clip) && clip.animations.is_empty();
        let stands = |asset: Id| {
            let file = source::resolve(&self.root, &self.state, project, clip.id.0, asset);
            file.is_ok_and(|file| source::is_still_image(&self.state, &file))
        };
        graphic.visit(&mut |node| {
            still &= !changes_by_itself(node);
            still &= match &node.kind {
                NodeKind::Text { content, .. } => content.char_animation.is_none(),
                NodeKind::Image { asset: Id(0), .. } => true,
                NodeKind::Image { asset, .. } => stands(*asset),
                NodeKind::Device(device) => {
                    device.touches.is_empty() && device.asset().is_none_or(stands)
                }
                _ => true,
            };
        });
        still
    }
}

fn films_by_hand(clip: &Clip) -> bool {
    let mut paths = clip.keyframes.keys();
    paths.any(|path| matches!(path, PropertyPath::Camera(_)))
}

fn moving_nodes(clip: &Clip) -> HashSet<Id> {
    let paths = clip.keyframes.keys();
    paths
        .filter_map(|path| match path {
            PropertyPath::Node { node, .. } => Some(*node),
            _ => None,
        })
        .collect()
}

/// Draws the nodes of one graphic at one moment.
struct Artist<'a> {
    renderer: &'a Renderer,
    ctx: &'a Ctx<'a>,
    clip: &'a Clip,
    moment: Moment<'a>,
    moving: HashSet<Id>,
    sizes: [[f64; 2]; 2],
    /// Pixels that layers may still take.
    allowance: f64,
    /// A part of the picture is drawn for someone who looks closely at it.
    close: bool,
    /// Of this node only the shadow is wanted.
    shadow_of: Option<Id>,
}

/// A node's picture on its way to the canvas: `by` canvas pixels to one of its own.
struct Layer {
    picture: Pixmap,
    left: f32,
    top: f32,
    by: [f32; 2],
}

impl Layer {
    fn put(&self, onto: &mut Pixmap, alpha: f32, blend: BlendMode, mask: Option<&Mask>) {
        let as_is = self.by == [1.0, 1.0];
        let paint = PixmapPaint {
            opacity: alpha,
            blend_mode: blend,
            quality: if as_is && self.left.fract() == 0.0 && self.top.fract() == 0.0 {
                FilterQuality::Nearest
            } else {
                FilterQuality::Bilinear
            },
        };
        let place = Transform::from_row(self.by[0], 0.0, 0.0, self.by[1], self.left, self.top);
        far::stamp(onto, &self.picture, &paint, place, mask);
    }
}

/// How many times smaller a layer can be for a blur of `sigma` pixels.
fn reduction(sigma: f32) -> f32 {
    (sigma / FINE_BLUR)
        .max(1.0)
        .log2()
        .floor()
        .exp2()
        .min(256.0)
}

impl Artist<'_> {
    fn number(&self, node: &Node, property: P) -> f64 {
        self.moment.number(node, property).unwrap_or_default()
    }

    fn animated(&self, node: &Node, properties: &[P]) -> bool {
        self.moving.contains(&node.id)
            && properties.iter().any(|property| {
                self.moment.keyframes.contains_key(&PropertyPath::Node {
                    node: node.id,
                    property: *property,
                })
            })
    }

    fn is_still_image(&self, asset: Id) -> bool {
        self.image(asset)
            .is_ok_and(|file| source::is_still_image(&self.renderer.state, &file))
    }

    fn file(&self, asset: Id) -> Result<source::Resolved> {
        let (root, state) = (&self.renderer.root, &self.renderer.state);
        source::resolve(root, state, self.ctx.project, self.clip.id.0, asset)
    }

    fn image(&self, asset: Id) -> Result<source::Resolved> {
        let id = self.clip.id.0;
        let file = self.file(asset)?;
        if file.kind != AssetKind::Image {
            return Err(RenderError::WrongAsset {
                clip: id,
                asset: asset.0,
                expected: "an image",
            });
        }
        Ok(file)
    }

    fn lut_file(&self, lut: Id) -> Result<source::Resolved> {
        let file = self.file(lut)?;
        if file.kind != AssetKind::Lut {
            return Err(RenderError::WrongAsset {
                clip: self.clip.id.0,
                asset: lut.0,
                expected: "a LUT",
            });
        }
        Ok(file)
    }

    /// Whether the node and everything in it looks the same at every moment.
    fn is_still(&self, node: &Node) -> bool {
        !self.moving.contains(&node.id)
            && self.moment.motions.rests(node.id)
            && !changes_by_itself(node)
            && match &node.kind {
                NodeKind::Text { content, .. } => content.char_animation.is_none(),
                NodeKind::Image { asset: Id(0), .. } => true,
                NodeKind::Image { asset, .. } => self.is_still_image(*asset),
                NodeKind::Device(device) => {
                    device.touches.is_empty()
                        && device
                            .asset()
                            .is_none_or(|asset| self.is_still_image(asset))
                }
                _ => node.children().iter().all(|child| self.is_still(child)),
            }
    }

    /// What the picture of `nodes` depends on, with the nodes that cut them.
    fn still(&self, nodes: &[Node], cutters: &[&Node], size: (u32, u32)) -> Result<Still> {
        let mut all: Vec<Node> = cutters.iter().map(|node| (*node).clone()).collect();
        all.extend(nodes.iter().cloned());
        let of = Graphic {
            nodes: all,
            ..Graphic::new(1.0, 1.0)
        };
        let files: Result<Vec<PathBuf>> = of
            .assets()
            .into_iter()
            .map(|asset| Ok(self.image(asset)?.path))
            .collect();
        let mut files = files?;
        for lut in of.luts() {
            files.push(self.lut_file(lut)?.path);
        }
        Ok(Still {
            files,
            nodes: of.nodes,
            sizes: self.sizes,
            size,
        })
    }

    /// Draws the topmost nodes, and takes the picture of neighbours that do not move from before.
    fn kept_nodes(&mut self, canvas: &mut Pixmap, nodes: &[Placed<'_>], at: At) -> Result<()> {
        let hidden: HashSet<Id> = cutters(nodes);
        let by_id = |id: Id| nodes.iter().find(|placed| placed.node.id == id);
        let mut run: Vec<usize> = Vec::new();
        for i in 0..=nodes.len() {
            let joins = nodes.get(i).is_some_and(|placed| {
                let node = placed.node;
                let still = |placed: &Placed<'_>| {
                    placed.motion == Motion::REST && !placed.filmed && self.is_still(placed.node)
                };
                still(placed) && helpers(node).filter_map(by_id).all(still) && !blends(node)
            });
            if joins {
                run.push(i);
                continue;
            }
            self.run(canvas, nodes, &std::mem::take(&mut run), at)?;
            if let Some(placed) = nodes.get(i).filter(|p| !hidden.contains(&p.node.id)) {
                self.node(canvas, placed, nodes, at, None)?;
            }
        }
        Ok(())
    }

    fn run(
        &mut self,
        canvas: &mut Pixmap,
        nodes: &[Placed<'_>],
        run: &[usize],
        at: At,
    ) -> Result<()> {
        let hidden = cutters(nodes);
        let shown: Vec<&Placed<'_>> = run
            .iter()
            .map(|i| &nodes[*i])
            .filter(|placed| !hidden.contains(&placed.node.id))
            .collect();
        let worth = shown
            .iter()
            .map(|placed| effort(placed.node))
            .sum::<usize>();
        if worth < WORTH_KEEPING {
            for placed in shown {
                self.node(canvas, placed, nodes, at, None)?;
            }
            return Ok(());
        }
        let own: Vec<Node> = shown.iter().map(|placed| placed.node.clone()).collect();
        let cutting: Vec<&Node> = own
            .iter()
            .flat_map(helpers)
            .filter_map(|id| nodes.iter().find(|p| p.node.id == id))
            .map(|placed| placed.node)
            .collect();
        let key = self.still(&own, &cutting, (canvas.width(), canvas.height()))?;
        let hit = lock(&self.renderer.state)
            .graphics
            .layers
            .get(|k| *k == key);
        let picture = match hit {
            Some(picture) => picture,
            None => {
                let mut picture = pixmap(canvas.width(), canvas.height())?;
                for placed in shown {
                    self.node(&mut picture, placed, nodes, at, None)?;
                }
                let picture = Arc::new(picture);
                let bytes = picture.data().len();
                let mut state = lock(&self.renderer.state);
                state.graphics.layers.put(key, Arc::clone(&picture), bytes);
                picture
            }
        };
        let paint = PixmapPaint::default();
        canvas.draw_pixmap(
            0,
            0,
            (*picture).as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
        Ok(())
    }

    fn nodes(
        &mut self,
        canvas: &mut Pixmap,
        nodes: &[Placed<'_>],
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let hidden = cutters(nodes);
        for placed in nodes.iter().filter(|p| !hidden.contains(&p.node.id)) {
            self.node(canvas, placed, nodes, at, mask)?;
        }
        Ok(())
    }

    fn at(&self, placed: &Placed<'_>, parent: At) -> At {
        let node = placed.node;
        let place = parent.place.pre_concat(sk_transform(placed.local));
        let sizes = [
            P::ScaleX,
            P::ScaleY,
            P::Rotation,
            P::Width,
            P::Height,
            P::TextSize,
        ];
        let motion = &placed.motion;
        let grows =
            parent.grows || self.animated(node, &sizes) || motion.scale != 1.0 || placed.filmed;
        let [x, y] = motion.offset(self.sizes[1]).map(|v| v as f32);
        let by = parent.place;
        let drift = [
            parent.drift[0] + by.sx * x + by.kx * y,
            parent.drift[1] + by.ky * x + by.sy * y,
        ];
        At {
            drift,
            place,
            frame: parent.frame,
            alpha: parent.alpha,
            moves: parent.moves || grows || self.animated(node, &[P::Position]),
            grows,
        }
    }

    fn node(
        &mut self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        parent: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let node = placed.node;
        let at = self.at(placed, parent);
        let motion = &placed.motion;
        let own = self.moment.number(node, P::Opacity).unwrap_or(1.0) * motion.opacity;
        let own = own as f32;
        let alpha = parent.alpha * own;
        if alpha <= 0.0 || !at.place.is_finite() {
            return Ok(());
        }
        let parts = match &node.kind {
            NodeKind::Group { children, .. } if node.combined().is_none() => children.len() > 1,
            NodeKind::Device(device) => device.flat,
            NodeKind::Chart { .. } => true,
            _ => node.all_fills().count() + node.all_strokes().count() > 1 || node.hand.is_some(),
        };
        let layered = node.shadow.is_some()
            || node.matte.is_some()
            || node.brush.is_some()
            || node.blend != CoreBlend::Normal
            || self.blur_of(placed) > 0.0
            || motion.glow > 0.0
            || worked_over(node)
            || mixes(node)
            || (alpha < 1.0 && parts);
        let at = At { alpha, ..at };
        let shape = node.combined().is_some()
            || !matches!(
                node.kind,
                NodeKind::Group { .. }
                    | NodeKind::Text { .. }
                    | NodeKind::Image { .. }
                    | NodeKind::Chart { .. }
                    | NodeKind::Particles(_)
                    | NodeKind::Painting { .. }
                    | NodeKind::Device(_)
            );
        // The outline of a shape is drawn along its line and a chart grows; everything else comes
        // from the left.
        let grows = matches!(node.kind, NodeKind::Chart { .. });
        let lined = node.all_strokes().next().is_some();
        let wipe = match grows || (shape && lined) {
            true => motion.wipe,
            false => look::wiped(motion),
        };
        let mut own = None;
        if let Some(wipe) = wipe {
            let Some(window) = window(wipe, placed.size) else {
                return Ok(());
            };
            own = Some(self.within(canvas, mask, &window, at.place)?);
        }
        let mask = own.as_ref().or(mask);
        if layered && self.layered(canvas, placed, beside, parent, at, mask)? {
            return Ok(());
        }
        self.content(canvas, placed, beside, at, mask)
    }

    /// Shakes the edges of letters and pictures, and lets the paper through.
    fn by_hand(&self, mut picture: Pixmap, placed: &Placed<'_>, place: Transform) -> Pixmap {
        let (Some(sketch), Some(to_node)) = (self.sketch(placed.node), place.invert()) else {
            return picture;
        };
        let letters = match &placed.node.kind {
            NodeKind::Text { content, .. } => Some(content.size * placed.text_scale),
            NodeKind::Image { .. } => Some(placed.size[0].min(placed.size[1]) * 0.12),
            _ => None,
        };
        if let Some(letters) = letters {
            picture = sketch.shake(&picture, to_node, letters as f32, scale_of(place));
        }
        if sketch.has_grain() {
            sketch.grain(&mut picture, to_node, (self.side() * 0.002) as f32);
        }
        picture
    }

    fn sketch(&self, node: &Node) -> Option<Sketch> {
        let hand = node.hand?;
        Some(Sketch::new(hand, hand.drawing(self.moment.time)))
    }

    /// Draws the node on a layer of its own; `false` when there is no allowance left for that.
    fn layered(
        &mut self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        parent: At,
        at: At,
        mask: Option<&Mask>,
    ) -> Result<bool> {
        let node = placed.node;
        let scale = scale_of(at.place);
        let sigma = self.blur_of(placed) as f32 * scale;
        let Some(ink) = self.ink(placed, parent.place) else {
            return Ok(true);
        };
        let view = Area([0.0, 0.0, canvas.width() as f32, canvas.height() as f32]);
        let reach = self.reach(placed, scale);
        let [left, top, right, bottom] = ink.within(view.grown(reach)).0;
        let (left, top) = (left.floor(), top.floor());
        let (width, height) = (right.ceil() - left, bottom.ceil() - top);
        if !(width >= 1.0 && height >= 1.0) {
            return Ok(true);
        }
        let by = reduction(sigma);
        let pixels = f64::from(width) * f64::from(height);
        let cost = pixels / f64::from(by * by) + if node.matte.is_some() { pixels } else { 0.0 };
        if cost > self.allowance || width > 16_384.0 || height > 16_384.0 {
            return Ok(false);
        }
        self.allowance -= cost;

        let onto_layer = Transform::from_row(1.0 / by, 0.0, 0.0, 1.0 / by, -left / by, -top / by);
        let mut picture = pixmap((width / by).ceil() as u32, (height / by).ceil() as u32)?;
        let inside = At {
            place: onto_layer.pre_concat(at.place),
            frame: onto_layer.pre_concat(at.frame),
            alpha: 1.0,
            ..at
        };
        self.content(&mut picture, placed, beside, inside, None)?;
        if worked_over(node) {
            picture = self.by_hand(picture, placed, inside.place);
        }
        if let Some(brush) = &node.brush {
            self.brushed(&mut picture, brush, placed.size, inside.place)?;
        }
        if sigma > 0.0 {
            let frame = blur(&to_frame(picture)?, sigma / by, BlurKind::Gaussian)?;
            picture = to_pixmap(&frame)?;
        }
        let layer = Layer {
            picture,
            left,
            top,
            by: [by, by],
        };
        let shadow = match &node.shadow {
            Some(shadow) => Some(cast(&layer, shadow, scale)?),
            None => None,
        };
        if self.shadow_of == Some(node.id) {
            if let Some(shadow) = shadow {
                shadow.put(canvas, at.alpha, BlendMode::SourceOver, mask);
            }
            return Ok(true);
        }
        let glow = match placed.motion.glow > 0.0 {
            true => Some(self.shine(&layer, scale)?),
            false => None,
        };
        let shine = placed.motion.glow as f32;
        let blend = sk_blend(node.blend);
        let one = at.alpha >= 1.0 && blend == BlendMode::SourceOver;
        if node.matte.is_none() && (shadow.is_none() || one) {
            if let Some(shadow) = shadow {
                shadow.put(canvas, 1.0, BlendMode::SourceOver, mask);
            }
            layer.put(canvas, at.alpha, blend, mask);
            if let Some(glow) = glow {
                glow.put(canvas, at.alpha * shine, BlendMode::Screen, mask);
            }
            return Ok(true);
        }
        // Together first, because what follows applies to the whole.
        let mut whole = pixmap(width as u32, height as u32)?;
        for part in shadow.iter().chain([&layer]) {
            let part = Layer {
                picture: part.picture.clone(),
                left: part.left - left,
                top: part.top - top,
                by: part.by,
            };
            part.put(&mut whole, 1.0, BlendMode::SourceOver, None);
        }
        if let Some(matte) = node.matte
            && let Some(cutter) = beside.iter().find(|p| p.node.id == matte.node)
        {
            let mut shape = pixmap(whole.width(), whole.height())?;
            let place = Transform::from_translate(-left, -top).pre_concat(parent.place);
            let parent = At {
                place,
                alpha: 1.0,
                ..parent
            };
            self.node(&mut shape, cutter, &[], parent, None)?;
            cut(&mut whole, &shape, matte);
        }
        let whole = Layer {
            picture: whole,
            left,
            top,
            by: [1.0, 1.0],
        };
        whole.put(canvas, at.alpha, blend, mask);
        if let Some(glow) = glow {
            glow.put(canvas, at.alpha * shine, BlendMode::Screen, mask);
        }
        Ok(true)
    }

    /// What a layer casts around itself when it glows.
    fn shine(&self, layer: &Layer, scale: f32) -> Result<Layer> {
        let sigma = (look::GLOW * self.side()) as f32 * scale;
        let frame = to_frame(layer.picture.clone())?;
        let frame = blur(
            &frame,
            (sigma / layer.by[0]).min(1000.0),
            BlurKind::Gaussian,
        )?;
        Ok(Layer {
            picture: to_pixmap(&frame)?,
            ..*layer
        })
    }

    /// The shorter side of the graphic, which blur and glow go by.
    fn side(&self) -> f64 {
        self.sizes[1][0].min(self.sizes[1][1])
    }

    fn blur_of(&self, placed: &Placed<'_>) -> f64 {
        self.number(placed.node, P::Blur) + placed.motion.blur * self.side()
    }

    /// `mask`, or everything, inside of `shape`.
    fn within(
        &self,
        canvas: &Pixmap,
        mask: Option<&Mask>,
        shape: &tiny_skia::Path,
        place: Transform,
    ) -> Result<Mask> {
        let mut own = match mask {
            Some(mask) => mask.clone(),
            None => {
                let (w, h) = (canvas.width(), canvas.height());
                let bad = reframe_frame::FrameError::BadDimensions(w, h);
                let mut own = Mask::new(w, h).ok_or(bad)?;
                own.data_mut().fill(255);
                own
            }
        };
        far::intersect(&mut own, shape, place);
        Ok(own)
    }

    fn content(
        &mut self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let size = placed.size;
        if placed.node.combined().is_some() {
            self.shape(canvas, placed, at, mask);
            return Ok(());
        }
        match &placed.node.kind {
            NodeKind::Group { clip, .. } => {
                let mut inner = None;
                if *clip {
                    let Some(shape) = shape::rounded_rect(size[0] as f32, size[1] as f32, 0.0)
                    else {
                        return Ok(());
                    };
                    inner = Some(self.within(canvas, mask, &shape, at.place)?);
                }
                if let Some(scroll) = placed.node.scroll {
                    return self.running(canvas, placed, scroll, at, mask);
                }
                self.nodes(canvas, &placed.children, at, inner.as_ref().or(mask))
            }
            NodeKind::Text {
                content, vertical, ..
            } => self.text(canvas, placed, content, *vertical, at, mask),
            // Still to be chosen.
            NodeKind::Image { asset: Id(0), .. } => Ok(()),
            NodeKind::Image { asset, fit, .. } => {
                self.picture(canvas, placed, *asset, *fit, at, mask)
            }
            NodeKind::Chart { chart } => self.chart(canvas, placed, chart, at, mask),
            NodeKind::Particles(particles) => {
                self.particles(canvas, placed, particles, at, mask);
                Ok(())
            }
            NodeKind::Painting { strokes } => self.painting(canvas, strokes, size, at, mask),
            NodeKind::Device(device) => self.device(canvas, placed, beside, device, at, mask),
            _ => {
                self.shape(canvas, placed, at, mask);
                Ok(())
            }
        }
    }

    /// A chart is drawn as the shapes and texts it comes to at this moment.
    fn chart(
        &mut self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        chart: &Chart,
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let state = self.number(placed.node, P::ChartState);
        let [width, height] = placed.size.map(|side| side.max(1.0));
        let mut nodes = chart.nodes([width, height], state, placed.motion.drawn, &measured);
        if let Some(hand) = placed.node.hand {
            by_hand(&mut nodes, hand, &mut 0);
        }
        let graphic = Graphic {
            fit: Fit::Own,
            nodes,
            ..Graphic::new(width, height)
        };
        let rest = Motions::rest();
        let moment = Moment {
            motions: &rest,
            ..self.moment
        };
        let parts = graphic.layout([width, height], moment, &measured);
        self.nodes(canvas, &parts, at, mask)
    }

    /// The children of a group side by side without an end, on their way.
    fn running(
        &mut self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        scroll: [f64; 2],
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let size = placed.size;
        let window = shape::rounded_rect(size[0] as f32, size[1] as f32, 0.0);
        let Some(window) = window else {
            return Ok(());
        };
        let window = self.within(canvas, mask, &window, at.place)?;
        let seconds = self.moment.time.as_secs_f64();
        let places = |axis: usize| match scroll[axis] {
            0.0 => vec![0.0],
            speed => {
                let on = (speed * seconds).rem_euclid(size[axis]);
                vec![on - size[axis], on]
            }
        };
        for x in places(0) {
            for y in places(1) {
                let place = at.place.pre_translate(x as f32, y as f32);
                let moved = At {
                    place,
                    moves: true,
                    ..at
                };
                self.nodes(canvas, &placed.children, moved, Some(&window))?;
            }
        }
        Ok(())
    }

    fn particles(
        &self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        particles: &Particles,
        at: At,
        mask: Option<&Mask>,
    ) {
        for grain in particles.at(placed.size, self.moment.time) {
            let Some((path, line)) = hand::grain(particles.look, &grain) else {
                continue;
            };
            let paint = Paint::solid(hand::color(&grain, at.alpha));
            let paint = shape::paint_of(&paint, None, placed.size, 1.0);
            match line {
                Some(width) => {
                    let stroke = tiny_skia::Stroke {
                        width,
                        line_cap: tiny_skia::LineCap::Round,
                        ..tiny_skia::Stroke::default()
                    };
                    far::stroke(canvas, &path, &paint, &stroke, at.place, mask);
                }
                None => far::fill(canvas, &path, &paint, FillRule::Winding, at.place, mask),
            }
        }
    }

    /// What a mark lies on, in the box of the node it marks.
    fn marked(&self, placed: &Placed<'_>, mark: &HandMark) -> Option<[f32; 4]> {
        let [width, height] = placed.size.map(|side| side as f32);
        let whole = [0.0, 0.0, width, height];
        let Some([first, last]) = mark.words else {
            return Some(whole);
        };
        let ClipKind::Graphic(graphic) = &self.clip.kind else {
            return None;
        };
        let mut marked = None;
        graphic.visit(&mut |node| {
            if node.id == mark.on {
                marked = Some(node);
            }
        });
        let NodeKind::Text {
            content, vertical, ..
        } = &marked?.kind
        else {
            return Some(whole);
        };
        let by = (MAX_LETTERS / (content.size * placed.text_scale)).min(1.0);
        let style = styled(content, placed.text_scale * by, placed.wrap * by);
        let words = word_boxes(&style, &content.text).ok()?;
        let text = measure_text(&style, &content.text).ok()?;
        let along = part_along(content.align);
        let down = part_down(*vertical);
        let by = by as f32;
        let x = (width - text.width / by) * along as f32;
        let y = (height - text.height / by) * down as f32;
        let words = words.get(usize::from(first)..)?;
        let count = usize::from(last - first) + 1;
        let around = |a: [f32; 4], b: &[f32; 4]| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        };
        let one = words.first()?;
        let all = words.iter().take(count).fold(*one, around);
        let [left, top, right, bottom] = all.map(|v| v / by);
        Some([left + x, top + y, right + x, bottom + y])
    }

    /// The outline of a shape, on its way to another one if it is.
    /// `scale` is how many pixels a unit of it is.
    fn outline(&self, placed: &Placed<'_>, scale: f32) -> Option<tiny_skia::Path> {
        let node = placed.node;
        if node.combined().is_some() {
            let within = 0.1 / f64::from(scale).max(1e-6);
            let area = combine::area(placed, self.moment, &letters, within);
            return shape::from_segments(combine::outline(&area), [1.0, 1.0]);
        }
        if let NodeKind::Mark(mark) = &node.kind {
            return hand::mark(mark, self.marked(placed, mark)?);
        }
        let radius = self.number(node, P::CornerRadius);
        let own = shape::outline(node, placed.size, radius)?;
        let Some(morph) = placed.motion.morph else {
            return Some(own);
        };
        let other = self.clip.animations.get(morph.animation)?.path.as_deref()?;
        let other = shape::like(node, other, placed.size)?;
        shape::between(&own, &other, morph.amount)
    }

    fn shape(&self, canvas: &mut Pixmap, placed: &Placed<'_>, at: At, mask: Option<&Mask>) {
        let (node, size) = (placed.node, placed.size);
        let Some(outline) = self.outline(placed, scale_of(at.place)) else {
            return;
        };
        let sketch = self.sketch(node);
        let drawn = placed.motion.drawn;
        let color = |property| self.moment.value(node, property)?.color();
        let lined = node.all_strokes().next().is_some();
        // An outline that is being drawn fills up once most of it is there.
        let filled = match lined {
            true => ((drawn - 0.6) / 0.4).clamp(0.0, 1.0) as f32,
            false => 1.0,
        };
        let rule = shape::fill_rule(node);
        let fills = node.fill.iter().map(|fill| {
            let color = color(P::FillColor);
            (fill, color, 1.0, BlendMode::SourceOver)
        });
        let more = node.fills.iter().filter(|coat| !coat.hidden);
        let more = more.map(|coat| {
            let blend = sk_blend(coat.blend);
            (&coat.look, None, coat.opacity as f32, blend)
        });
        for (fill, color, opacity, blend) in fills.chain(more) {
            let hatched = sketch.filter(|sketch| sketch.hand.shading != Shading::Solid);
            if let Some(sketch) = hatched {
                // Line by line, after the outline when there is one.
                let there = match lined {
                    true => (drawn - 0.5) / 0.5,
                    false => drawn,
                };
                let (lines, width) = sketch.hatching(&outline, rule, there as f32);
                let alpha = at.alpha * thin(&sketch) * opacity;
                let mut paint = shape::paint_of(fill, color, size, alpha);
                paint.blend_mode = blend;
                let stroke = tiny_skia::Stroke {
                    width,
                    line_cap: tiny_skia::LineCap::Round,
                    line_join: tiny_skia::LineJoin::Round,
                    ..tiny_skia::Stroke::default()
                };
                for line in &lines {
                    far::stroke(canvas, line, &paint, &stroke, at.place, mask);
                }
            } else {
                let area = sketch.and_then(|sketch| sketch.area(&outline));
                let area = area.as_ref().unwrap_or(&outline);
                let mut paint = shape::paint_of(fill, color, size, at.alpha * filled * opacity);
                paint.blend_mode = blend;
                far::fill(canvas, area, &paint, rule, at.place, mask);
            }
        }
        let broad = self.broad(placed);
        let trimmed = |start: f64, end: f64| [start, start + (end - start) * drawn];
        let lines = node.stroke.iter().map(|stroke| {
            let [start, end] = [P::TrimStart, P::TrimEnd].map(|p| self.number(node, p));
            let now = StrokeNow {
                color: color(P::StrokeColor),
                blend: BlendMode::SourceOver,
                width: broad.unwrap_or_else(|| self.number(node, P::StrokeWidth)),
                dash_offset: self.number(node, P::DashOffset),
                trim: trimmed(start, end),
                trim_offset: self.number(node, P::TrimOffset),
            };
            (stroke, now, 1.0)
        });
        let more = node.strokes.iter().filter(|coat| !coat.hidden);
        let more = more.map(|coat| {
            let line = &coat.look;
            let now = StrokeNow {
                color: None,
                blend: sk_blend(coat.blend),
                width: line.width,
                dash_offset: line.dash_offset,
                trim: trimmed(line.trim_start, line.trim_end),
                trim_offset: line.trim_offset,
            };
            (line, now, coat.opacity as f32)
        });
        for (stroke, now, opacity) in lines.chain(more) {
            let alpha = at.alpha * opacity;
            let Some(sketch) = sketch else {
                let side = match shape::closed(&outline) {
                    true => stroke.align,
                    false => LineAlign::Center,
                };
                if side == LineAlign::Center {
                    shape::stroke(canvas, mask, &outline, stroke, now, size, at.place, alpha);
                    continue;
                }
                // Twice as wide, and only the half that is wanted.
                let inside = side == LineAlign::Inside;
                let window = (canvas.width(), canvas.height());
                let Some(half) = far::side(mask, window, &outline, rule, at.place, inside) else {
                    continue;
                };
                let wide = StrokeNow {
                    width: now.width * 2.0,
                    ..now
                };
                shape::stroke(
                    canvas,
                    Some(&half),
                    &outline,
                    stroke,
                    wide,
                    size,
                    at.place,
                    alpha,
                );
                continue;
            };
            let round = reframe_core::graphic::Outline {
                cap: if broad.is_some() {
                    Cap::Butt
                } else {
                    Cap::Round
                },
                join: Join::Round,
                ..stroke.clone()
            };
            let alpha = alpha * thin(&sketch);
            for line in sketch.strokes(&outline) {
                shape::stroke(canvas, mask, &line, &round, now, size, at.place, alpha);
            }
        }
    }

    /// The width of a mark that is as broad as what it marks.
    fn broad(&self, placed: &Placed<'_>) -> Option<f64> {
        let NodeKind::Mark(mark) = &placed.node.kind else {
            return None;
        };
        Some(f64::from(hand::broad(mark, self.marked(placed, mark)?)?))
    }

    fn text(
        &self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        content: &TextContent,
        vertical: Place,
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        if content.text.trim().is_empty() {
            return Ok(());
        }
        if self.close && self.letters(canvas, placed, content, vertical, at, mask)? {
            return Ok(());
        }
        // Letters that grow are drawn in a few sizes, so that they do not tremble.
        let mut scale = f64::from(scale_of(at.place));
        if at.grows {
            scale = ((scale.log2() * 4.0).ceil() / 4.0).exp2();
        }
        let letters = content.size * placed.text_scale;
        let scale = scale.clamp(1.0 / letters, (MAX_LETTERS / letters).max(1.0 / letters));
        let styled = |content| styled(content, placed.text_scale * scale, placed.wrap * scale);
        let mut style = styled(content);
        let counted;
        let content = match placed.motion.count {
            1.0 => content,
            part => {
                counted = text::counted(content, &style, part)?;
                style = styled(&counted);
                &counted
            }
        };
        if let Some(weight) = self.moment.number(placed.node, P::TextWeight) {
            style.weight = weight.round() as u16;
        }
        if let Some(color) = self
            .moment
            .value(placed.node, P::TextColor)
            .and_then(|value| value.color())
        {
            style.color = text::rgba(color);
        }
        let animation = text::animation(
            placed.node.id.0,
            content,
            self.clip.duration,
            self.moment.time,
        );
        let drawn = text::draw(&style, &content.text, animation, &placed.pieces, scale)?;
        let (width, height) = (
            f64::from(drawn.metrics.width),
            f64::from(drawn.metrics.height),
        );
        let (along, down) = (part_along(content.align), part_down(vertical));
        let x = (placed.size[0] * scale - width) * along - f64::from(drawn.text_box.x);
        let y = (placed.size[1] * scale - height) * down - f64::from(drawn.text_box.y);
        let small = 1.0 / scale as f32;
        let mut place = at
            .place
            .pre_scale(small, small)
            .pre_translate(x as f32, y as f32);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let upright = near(place.sx, 1.0) && near(place.sy, 1.0) && near(place.kx, 0.0);
        let quality = if upright && near(place.ky, 0.0) && !at.moves {
            // Sharp where it rests, and on its way there without a jump at the end.
            let [dx, dy] = at.drift;
            let rest = |at: f32, drift: f32| (at - drift).round() + drift;
            place = Transform::from_translate(rest(place.tx, dx), rest(place.ty, dy));
            match near(dx, dx.round()) && near(dy, dy.round()) {
                true => FilterQuality::Nearest,
                false => FilterQuality::Bilinear,
            }
        } else {
            FilterQuality::Bilinear
        };
        let paint = PixmapPaint {
            opacity: at.alpha,
            blend_mode: BlendMode::SourceOver,
            quality,
        };
        let picture = to_pixmap(&drawn.frame)?;
        far::stamp(canvas, &picture, &paint, place, mask);
        Ok(())
    }

    fn picture(
        &self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        asset: Id,
        fit: ImageFit,
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let file = self.image(asset)?;
        let frame = source::image_frame(&self.renderer.state, &file, self.moment.time)?;
        let node = placed.node;
        let photo = node.photo.as_ref();
        let photo = photo.map(|photo| photo.at(|property| self.moment.number(node, property)));
        let photo = photo.unwrap_or_default();
        let native = [f64::from(frame.width()), f64::from(frame.height())];
        let lie = photo.lie(native, placed.size, fit);
        // From pixels of the file to those of the screen, along the side that is enlarged more.
        let own = Affine {
            e: 0.0,
            f: 0.0,
            ..lie.place
        };
        let shown = own.a.hypot(own.b).max(own.c.hypot(own.d)) * f64::from(scale_of(at.place));
        if !shown.is_finite() || shown <= 0.0 {
            return Ok(());
        }
        // Halved until less than twice as big as it is shown, or fine detail would flicker.
        let halvings = (-shown.log2()).floor().clamp(0.0, 14.0) as u32;
        let picture = self.colored(node, &photo, &frame, halvings)?;
        let pattern = sk_transform(lie.place.after(Affine::scale(
            native[0] / f64::from(picture.width()),
            native[1] / f64::from(picture.height()),
        )));
        // What the outline is drawn with is applied to the picture as well.
        let pattern = match far::between_pixels(at.place.pre_concat(pattern)) {
            whole if whole == at.place.pre_concat(pattern) => pattern,
            _ => pattern.pre_scale(1.0 + 1e-5, 1.0 + 1e-5),
        };
        let paint = tiny_skia::Paint {
            shader: Pattern::new(
                (*picture).as_ref(),
                SpreadMode::Pad,
                match self.close && shown >= window::SEPARATE {
                    true => FilterQuality::Nearest,
                    false => FilterQuality::Bilinear,
                },
                at.alpha,
                pattern,
            ),
            ..tiny_skia::Paint::default()
        };
        let [left, top, wide, high] = lie.seen;
        let radius = self.number(node, P::CornerRadius);
        let radii = node.radii([wide, high], radius);
        let [left, top, wide, high] = [left, top, wide, high].map(|v| v as f32);
        let Some(outline) = shape::corners_rect(wide, high, radii) else {
            return Ok(());
        };
        let to = Transform::from_translate(left, top);
        if let Some(outline) = outline.transform(to) {
            far::fill(canvas, &outline, &paint, FillRule::Winding, at.place, mask);
        }
        Ok(())
    }

    fn halved(&self, frame: &Arc<Frame>, halvings: u32) -> Result<Arc<Pixmap>> {
        let hit = lock(&self.renderer.state)
            .graphics
            .images
            .get(|(known, n)| Arc::ptr_eq(known, frame) && *n == halvings);
        if let Some(hit) = hit {
            return Ok(hit);
        }
        let side = |v: u32| (v >> halvings).max(1);
        let picture = if halvings == 0 {
            to_pixmap(frame)?
        } else {
            let (w, h) = (side(frame.width()), side(frame.height()));
            to_pixmap(&resize(frame, w, h, ResizeFilter::Area)?)?
        };
        let picture = Arc::new(picture);
        // The full picture is held as well, so that its place in memory stays its own.
        let bytes = picture.data().len() + frame.data().len();
        let key = (Arc::clone(frame), halvings);
        let mut state = lock(&self.renderer.state);
        state.graphics.images.put(key, Arc::clone(&picture), bytes);
        Ok(picture)
    }

    /// How far blur and shadow reach past what the node paints, in pixels.
    fn reach(&self, placed: &Placed<'_>, scale: f32) -> f32 {
        let node = placed.node;
        let glow = if placed.motion.glow > 0.0 {
            look::GLOW
        } else {
            0.0
        };
        let blur = (self.blur_of(placed) + glow * self.side()) as f32 * scale * REACH;
        let shadow = node.shadow.as_ref().map_or(0.0, |s| {
            (s.dx.abs().max(s.dy.abs()) as f32 + s.blur as f32 * REACH) * scale
        });
        blur + shadow
    }

    /// The pixels that the node and everything in it can reach; `None` when there are none.
    fn ink(&self, placed: &Placed<'_>, parent: Transform) -> Option<Area> {
        let node = placed.node;
        let place = parent.pre_concat(sk_transform(placed.local));
        let [w, h] = placed.size.map(|side| side as f32);
        let whole = Area([0.0, 0.0, w, h]);
        let own = match &node.kind {
            NodeKind::Group { clip, .. } if node.combined().is_none() => {
                let children = placed.children.iter();
                let inside = children.filter_map(|child| self.ink(child, place));
                let inside = inside.reduce(Area::union)?;
                match clip {
                    true => inside.within(whole.placed(place).grown(1.0)),
                    false => inside,
                }
            }
            NodeKind::Text { content, .. } => {
                let mut around = (text::reach(content, REACH) * placed.text_scale) as f32;
                if content.char_animation.is_some() {
                    around = around * 2.0 + w * 0.25;
                }
                if !placed.pieces.is_empty() {
                    // Letters may go anywhere; what is outside the picture is not drawn.
                    around += w.max(h) + self.sizes[1][0].max(self.sizes[1][1]) as f32;
                }
                whole.grown(around).placed(place)
            }
            NodeKind::Image { .. } => whole.placed(place),
            NodeKind::Painting { strokes } => {
                let spots = strokes.iter().flat_map(|stroke| {
                    let half = stroke.size * f64::from(w.min(h)) / 2.0;
                    stroke.points.0.iter().map(move |[x, y, _]| {
                        let (x, y) = (x * f64::from(w), y * f64::from(h));
                        Area([x - half, y - half, x + half, y + half].map(|v| v as f32))
                    })
                });
                spots.reduce(Area::union)?.grown(1.0).placed(place)
            }
            // Labels may reach a little past its box.
            NodeKind::Chart { chart } => {
                let around = chart.style.size * 2.0 + text::reach(&chart.style, REACH);
                whole.grown(around as f32).placed(place)
            }
            NodeKind::Particles(particles) => {
                // The largest of them, half outside of the box.
                whole
                    .grown(w.min(h) * 0.03 * particles.size as f32)
                    .placed(place)
            }
            // On the way into its screen it is larger than its box.
            NodeKind::Device(_) if placed.motion.dive > 0.0 => Area([-1e5, -1e5, 1e5, 1e5]),
            NodeKind::Device(_) => whole.placed(place),
            _ => {
                let bounds = self.outline(placed, scale_of(place))?.bounds();
                // A sharp corner reaches up to four times half the width.
                let line = self.broad(placed);
                let line = line.unwrap_or_else(|| self.number(node, P::StrokeWidth));
                let line = node.line_reach(line) as f32 * 4.0;
                let line = line + node.hand.map_or(0.0, |hand| hand::strays(&bounds, &hand));
                let edges = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
                Area(edges).grown(line).placed(place)
            }
        };
        let area = own.grown(self.reach(placed, scale_of(place)) + 1.0);
        area.0.iter().all(|v| v.is_finite()).then_some(area)
    }
}

/// The box of a node up to where a wipe has come, and well past its other sides. `None` at the start.
fn window(wipe: Wipe, size: [f64; 2]) -> Option<tiny_skia::Path> {
    if wipe.shown <= 0.0 {
        return None;
    }
    let past = size[0].max(size[1]) + 1_000.0;
    let (mut from, mut to) = ([-past; 2], size.map(|side| side + past));
    match wipe.from {
        Side::Left => to[0] = size[0] * wipe.shown,
        Side::Right => from[0] = size[0] * (1.0 - wipe.shown),
        Side::Top => to[1] = size[1] * wipe.shown,
        Side::Bottom => from[1] = size[1] * (1.0 - wipe.shown),
    }
    let [left, top, right, bottom] = [from[0], from[1], to[0], to[1]].map(|v| v as f32);
    let rect = tiny_skia::Rect::from_ltrb(left, top, right, bottom)?;
    Some(tiny_skia::PathBuilder::from_rect(rect))
}

/// Where a text begins in a box that is wider, and in one that is higher.
fn part_along(align: Align) -> f64 {
    match align {
        Align::Left => 0.0,
        Align::Center => 0.5,
        Align::Right => 1.0,
    }
}

fn part_down(place: Place) -> f64 {
    match place {
        Place::Start => 0.0,
        Place::Center => 0.5,
        Place::End => 1.0,
    }
}

/// Whether it looks different from moment to moment without any animation.
fn changes_by_itself(node: &Node) -> bool {
    let runs = node.scroll.is_some_and(|scroll| scroll != [0.0, 0.0]);
    let boils = node.hand.is_some_and(|hand| hand.boil > Ticks::ZERO);
    runs || boils || matches!(&node.kind, NodeKind::Particles(p) if p.speed > 0.0)
}

/// Everything a chart comes to is drawn by hand, each part a little differently.
fn by_hand(nodes: &mut [Node], hand: Hand, count: &mut u32) {
    for node in nodes {
        *count += 1;
        if let NodeKind::Group { children, .. } = &mut node.kind {
            by_hand(children, hand, count);
            continue;
        }
        let seed = hand.seed.wrapping_add(*count);
        node.hand = Some(Hand { seed, ..hand });
    }
}

/// Whether its picture has to be worked on after it was drawn.
fn worked_over(node: &Node) -> bool {
    if matches!(node.kind, NodeKind::Chart { .. }) {
        return false;
    }
    let picture = matches!(node.kind, NodeKind::Text { .. } | NodeKind::Image { .. });
    node.hand.is_some_and(|hand| {
        (picture && hand.rough > 0.0) || matches!(hand.tool, Tool::Pencil | Tool::Chalk)
    })
}

/// How much a tool covers.
fn thin(sketch: &Sketch) -> f32 {
    match sketch.hand.tool {
        Tool::Marker => 0.85,
        Tool::Pen | Tool::Pencil | Tool::Chalk => 1.0,
    }
}

/// The nodes that cut others, or are on their screens, and are not drawn themselves.
fn cutters(nodes: &[Placed<'_>]) -> HashSet<Id> {
    nodes
        .iter()
        .flat_map(|placed| helpers(placed.node))
        .collect()
}

/// The nodes beside `node` that only its picture shows: what cuts it, and what is on its screen.
fn helpers(node: &Node) -> impl Iterator<Item = Id> {
    let shown = match &node.kind {
        NodeKind::Device(device) => device.shown(),
        _ => None,
    };
    node.matte.map(|matte| matte.node).into_iter().chain(shown)
}

/// Whether its fills and lines blend with each other, which needs a layer so that they do not with what is
/// below.
fn mixes(node: &Node) -> bool {
    let fills = node.fills.iter().map(|coat| (coat.hidden, coat.blend));
    let lines = node.strokes.iter().map(|coat| (coat.hidden, coat.blend));
    fills
        .chain(lines)
        .any(|(hidden, blend)| !hidden && blend != CoreBlend::Normal)
}

fn blends(node: &Node) -> bool {
    node.blend != CoreBlend::Normal || node.children().iter().any(blends)
}

/// How much work it is to draw, in plain nodes.
fn effort(node: &Node) -> usize {
    let heavy = matches!(node.kind, NodeKind::Chart { .. } | NodeKind::Device(_))
        || node.blur > 0.0
        || node.shadow.is_some()
        || node.matte.is_some()
        || mixes(node)
        || node.hand.is_some();
    let own = if heavy { WORTH_KEEPING } else { 1 };
    own + node.children().iter().map(effort).sum::<usize>()
}

/// The shadow of a layer: its shape in one colour, blurred.
fn cast(layer: &Layer, shadow: &Shadow, scale: f32) -> Result<Layer> {
    let color = shadow.color;
    let (width, height) = (layer.picture.width(), layer.picture.height());
    let mut data = Vec::with_capacity(layer.picture.data().len());
    for px in layer.picture.data().as_chunks::<4>().0 {
        let alpha = (u32::from(px[3]) * u32::from(color.a) + 127) / 255;
        data.extend([color.r, color.g, color.b, alpha as u8]);
    }
    let mut frame = Frame::from_rgba(width, height, data)?;
    let sigma = shadow.blur as f32 * scale;
    let more = (reduction(sigma) / layer.by[0]).max(1.0);
    let mut by = layer.by;
    if more > 1.0 {
        let side = |v: u32| (v as f32 / more).ceil() as u32;
        let (w, h) = (side(width), side(height));
        frame = resize(&frame, w, h, ResizeFilter::Area)?;
        by = [
            by[0] * width as f32 / w as f32,
            by[1] * height as f32 / h as f32,
        ];
    }
    if sigma > 0.0 {
        frame = blur(&frame, sigma / by[0], BlurKind::Gaussian)?;
    }
    Ok(Layer {
        picture: to_pixmap(&frame)?,
        left: layer.left + shadow.dx as f32 * scale,
        top: layer.top + shadow.dy as f32 * scale,
        by,
    })
}

fn cut(picture: &mut Pixmap, shape: &Pixmap, matte: Matte) {
    let pixels = picture.data_mut().as_chunks_mut::<4>().0.iter_mut();
    for (px, by) in pixels.zip(shape.data().as_chunks::<4>().0) {
        let weight = match matte.by {
            MatteBy::Alpha => u32::from(by[3]),
            MatteBy::Brightness => {
                let part = |i: usize, of: u32| u32::from(by[i]) * of;
                (part(0, 54) + part(1, 183) + part(2, 19) + 128) >> 8
            }
        };
        let weight = if matte.invert { 255 - weight } else { weight };
        for c in px {
            *c = ((u32::from(*c) * weight + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_goes_in_steps_and_is_never_too_small() {
        assert_eq!(zoom_step(1.0), 1.0);
        assert_eq!(zoom_step(2.0), 2.0);
        assert_eq!(zoom_step(f64::NAN), 1.0);
        for i in 1..400 {
            let zoom = f64::from(i) / 100.0;
            let step = zoom_step(zoom);
            assert!(step >= zoom * 0.999, "{zoom}: {step}");
            assert!(step <= zoom.max(0.125) * 1.42, "{zoom}: {step}");
        }
    }

    #[test]
    fn a_wide_blur_is_worked_out_small_but_never_too_coarse() {
        assert_eq!(reduction(0.0), 1.0);
        assert_eq!(reduction(7.9), 1.0);
        for sigma in [8.0f32, 30.0, 100.0, 499.0] {
            let left = sigma / reduction(sigma);
            assert!(
                (FINE_BLUR..2.0 * FINE_BLUR).contains(&left),
                "{sigma}: {left}"
            );
        }
    }

    #[test]
    fn premultiplied_and_back_is_the_same_where_it_can_be() {
        let mut data = Vec::new();
        for alpha in [0u8, 1, 127, 254, 255] {
            data.extend([200, 100, 0, alpha]);
        }
        let frame = Frame::from_rgba(5, 1, data).unwrap();
        let back = to_frame(to_pixmap(&frame).unwrap()).unwrap();
        assert_eq!(back.pixel(0, 0), Some([0, 0, 0, 0]));
        for x in 2..5 {
            let (a, b) = (frame.pixel(x, 0).unwrap(), back.pixel(x, 0).unwrap());
            let near = a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{a:?} {b:?}");
        }
    }
}
