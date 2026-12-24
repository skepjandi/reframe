//! Turns the drawing usvg parsed into core nodes. usvg has already applied
//! every transform, so each shape is placed in canvas units here.
//!
//! Groups are flattened: a shape keeps its absolute position, and the group's
//! opacity is multiplied into its colours.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use reframe_core::Id;
use reframe_core::color::Rgba;
use reframe_core::graphic::path::Seg;
use reframe_core::graphic::{
    Cap, FillRule, Fit, Graphic, Join, MAX_DASHES, MAX_NODES, MAX_PATH_BYTES, MAX_SIDE, MAX_STOPS,
    Node, NodeKind, Outline, Paint, Stop,
};
use usvg::tiny_skia_path::{self, PathSegment};
use usvg::{
    ImageHrefResolver, ImageKind, Node as SvgNode, Options, PaintOrder, Resolvers, Transform, Tree,
};

use super::guard::Scan;
use super::write::path_data;
use crate::{Imported, MAX_BYTES, MAX_NOTES, VectorError};

/// The core keeps a node's position private; this is the same limit.
const MAX_POSITION: f64 = 100_000.0;
/// Gradient points further than this many boxes away are drawn in one colour.
const MAX_FRACTION: f64 = 10.0;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG_MAGIC: &[u8] = &[0xFF, 0xD8, 0xFF];

pub fn build(text: &str, scan: &Scan) -> Result<Imported, VectorError> {
    // Set when usvg meets a picture it cannot read, so the user hears about it.
    let rejected = AtomicBool::new(false);
    let tree = Tree::from_str(text, &Options::default(), &resolvers(&rejected))
        .map_err(|_| VectorError::NotReadable("it is not a drawing SVG"))?;

    let size = tree.size();
    let (width, height) = (f64::from(size.width()), f64::from(size.height()));
    if !(width > 0.0 && height > 0.0) {
        return Err(VectorError::NotReadable("it has no size"));
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(VectorError::TooMuch("the picture is too large"));
    }

    let mut builder = Builder::default();
    if scan.text {
        builder.note("Text is not kept.");
    }
    if scan.animated {
        builder.note("Animation is not kept; the still picture is imported.");
    }
    builder.group(tree.root(), 1.0);
    if rejected.load(Ordering::Relaxed) {
        builder.note("Some pictures are not PNG or JPEG and are left out.");
    }
    if builder.nodes.is_empty() {
        return Err(VectorError::Empty);
    }

    let mut nodes = builder.nodes;
    for (index, node) in nodes.iter_mut().enumerate() {
        node.id = Id(index as u64 + 1);
    }
    let mut graphic = Graphic::new(width, height);
    graphic.fit = Fit::Own;
    graphic.nodes = nodes;
    Ok(Imported {
        graphic,
        keyframes: Vec::new(),
        duration: None,
        pictures: builder.pictures,
        notes: builder.notes,
    })
}

/// Lets usvg decode embedded PNG and JPEG pictures only. Links to files are
/// never followed, so the resolver for them always answers nothing.
fn resolvers(rejected: &AtomicBool) -> Resolvers<'_> {
    Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(move |_mime, data, _options, _resolvers| {
                if data.starts_with(PNG_MAGIC) {
                    Some(ImageKind::PNG(data))
                } else if data.starts_with(JPEG_MAGIC) {
                    Some(ImageKind::JPEG(data))
                } else {
                    rejected.store(true, Ordering::Relaxed);
                    None
                }
            }),
            resolve_string: Box::new(|_, _, _| None),
        },
    }
}

#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
    pictures: Vec<Vec<u8>>,
    /// Pictures by their address, so one picture that usvg shares is stored once.
    picture_ids: HashMap<*const Vec<u8>, u64>,
    picture_bytes: usize,
    path_bytes: usize,
    notes: Vec<String>,
    /// A limit was reached: nothing more is added.
    full: bool,
}

impl Builder {
    fn note(&mut self, text: &str) {
        if self.notes.len() < MAX_NOTES && !self.notes.iter().any(|n| n == text) {
            self.notes.push(text.to_string());
        }
    }

    /// Walks a group. Its children are in order from the bottom to the top.
    fn group(&mut self, group: &usvg::Group, opacity: f64) {
        if self.full {
            return;
        }
        if group.clip_path().is_some() {
            self.note("Clipping is not kept; the shapes show whole.");
        }
        if group.mask().is_some() {
            self.note("Masks are not kept; the shapes show whole.");
        }
        if !group.filters().is_empty() {
            self.note("Filters are not kept.");
        }
        if !matches!(group.blend_mode(), usvg::BlendMode::Normal) {
            self.note("Blend modes are not kept.");
        }
        let opacity = opacity * f64::from(group.opacity().get());
        if opacity < 1.0 && group.children().len() > 1 {
            // The opacity goes on each shape, not on the group as a whole, so
            // where shapes overlap the result differs a little.
            self.note("Group opacity is applied to each shape, so overlaps can look different.");
        }
        for child in group.children() {
            match child {
                SvgNode::Group(group) => self.group(group, opacity),
                SvgNode::Path(path) => self.path(path, opacity),
                SvgNode::Image(image) => self.image(image, opacity),
                SvgNode::Text(_) => self.note("Text is not kept."),
            }
        }
    }

    fn path(&mut self, path: &usvg::Path, opacity: f64) {
        if self.full || !path.is_visible() {
            return;
        }
        if path.fill().is_none() && path.stroke().is_none() {
            return;
        }
        let ts = path.abs_transform();
        let Some((segs, [lo_x, lo_y, hi_x, hi_y])) = canvas_path(path.data(), ts) else {
            self.note("A shape without valid points is left out.");
            return;
        };

        // The stroke grows the box by half its width on each side, scaled
        // with the shape. Scale is the square root of the area factor.
        let scale = det(ts).abs().sqrt();
        let pad = path
            .stroke()
            .map_or(0.0, |s| f64::from(s.width().get()) * scale / 2.0);
        // A box under one unit would make the rounded numbers collapse.
        let x = lo_x - pad;
        let y = lo_y - pad;
        let width = (hi_x - lo_x + 2.0 * pad).max(1.0);
        let height = (hi_y - lo_y + 2.0 * pad).max(1.0);
        if x.abs() > MAX_POSITION || y.abs() > MAX_POSITION {
            self.note("A shape lies too far from the picture and is left out.");
            return;
        }
        if width > MAX_SIDE || height > MAX_SIDE {
            self.note("A shape is too large and is left out.");
            return;
        }
        let rect = [x, y, width, height];

        let Some(data) = path_data(&segs, x, y) else {
            self.note("A shape has too many points and is left out.");
            return;
        };

        let fill = path.fill().and_then(|f| {
            self.paint(f.paint(), f64::from(f.opacity().get()) * opacity, ts, rect)
                .map(|paint| (paint, matches!(f.rule(), usvg::FillRule::EvenOdd)))
        });
        let outline = path
            .stroke()
            .and_then(|s| self.outline(s, opacity, ts, rect, scale));
        if fill.is_none() && outline.is_none() {
            return;
        }
        let (fill, rule) = match fill {
            Some((paint, even_odd)) => (
                Some(paint),
                if even_odd {
                    FillRule::EvenOdd
                } else {
                    FillRule::NonZero
                },
            ),
            None => (None, FillRule::NonZero),
        };

        // Stroke first means the stroke sits under the fill: two nodes, one
        // per layer, in that order.
        let layers = if path.paint_order() == PaintOrder::StrokeAndFill
            && fill.is_some()
            && outline.is_some()
        {
            vec![(None, outline), (fill, None)]
        } else {
            vec![(fill, outline)]
        };
        for (fill, stroke) in layers {
            if self.nodes.len() >= MAX_NODES {
                self.note("There are too many shapes; the rest is left out.");
                self.full = true;
                return;
            }
            if self.path_bytes + data.len() > MAX_PATH_BYTES {
                self.note("The shapes have too many points; the rest is left out.");
                self.full = true;
                return;
            }
            self.path_bytes += data.len();
            let mut node = Node::new(NodeKind::Path {
                data: data.clone(),
                view: None,
                rule,
            })
            .at(x, y, width, height);
            node.fill = fill;
            node.stroke = stroke;
            self.nodes.push(node);
        }
    }

    fn outline(
        &mut self,
        stroke: &usvg::Stroke,
        opacity: f64,
        ts: Transform,
        rect: [f64; 4],
        scale: f64,
    ) -> Option<Outline> {
        let paint = self.paint(
            stroke.paint(),
            f64::from(stroke.opacity().get()) * opacity,
            ts,
            rect,
        )?;
        let width = f64::from(stroke.width().get()) * scale;
        let cap = match stroke.linecap() {
            usvg::LineCap::Butt => Cap::Butt,
            usvg::LineCap::Round => Cap::Round,
            usvg::LineCap::Square => Cap::Square,
        };
        let join = match stroke.linejoin() {
            usvg::LineJoin::Miter => Join::Miter,
            usvg::LineJoin::MiterClip => {
                self.note("Clipped miter joins are drawn as miter joins.");
                Join::Miter
            }
            usvg::LineJoin::Round => Join::Round,
            usvg::LineJoin::Bevel => Join::Bevel,
        };
        // SVG's default miter limit is 4; the core has no limit of its own.
        if (f64::from(stroke.miterlimit().get()) - 4.0).abs() > 1e-6 {
            self.note("Miter limits are not kept; the default is used.");
        }
        let dash = match stroke.dasharray() {
            Some(list) if list.len() > MAX_DASHES => {
                self.note("Dashes with more than 16 lengths are not kept.");
                Vec::new()
            }
            // The core needs a dash pattern with a visible length.
            Some(list) => {
                let values: Vec<f64> = list.iter().map(|v| f64::from(*v)).collect();
                if values.iter().sum::<f64>() < 0.1 {
                    self.note("Dashes with no visible length are left out.");
                    Vec::new()
                } else {
                    values
                }
            }
            None => Vec::new(),
        };
        Some(Outline {
            paint,
            width,
            cap,
            join,
            dash,
            dash_offset: f64::from(stroke.dashoffset()),
            trim_start: 0.0,
            trim_end: 1.0,
            trim_offset: 0.0,
        })
    }

    fn paint(
        &mut self,
        paint: &usvg::Paint,
        alpha: f64,
        ts: Transform,
        rect: [f64; 4],
    ) -> Option<Paint> {
        match paint {
            usvg::Paint::Color(color) => Some(Paint::Solid {
                color: rgba(color.red, color.green, color.blue, alpha),
            }),
            usvg::Paint::LinearGradient(gradient) => {
                let stops = self.stops(gradient.stops(), alpha, gradient.spread_method())?;
                let grad = gradient.transform();
                let from = gradient_fraction(ts, grad, gradient.x1(), gradient.y1(), rect);
                let to = gradient_fraction(ts, grad, gradient.x2(), gradient.y2(), rect);
                if !within(from) || !within(to) {
                    self.note("Gradients far outside their shape are drawn in one colour.");
                    return solid_last(&stops);
                }
                if from == to {
                    return solid_last(&stops);
                }
                Some(Paint::Linear { from, to, stops })
            }
            usvg::Paint::RadialGradient(gradient) => {
                let stops = self.stops(gradient.stops(), alpha, gradient.spread_method())?;
                let grad = gradient.transform();
                let center = gradient_fraction(ts, grad, gradient.cx(), gradient.cy(), rect);
                let focus = gradient_fraction(ts, grad, gradient.fx(), gradient.fy(), rect);
                if !within(center) {
                    self.note("Gradients far outside their shape are drawn in one colour.");
                    return solid_last(&stops);
                }
                if (focus[0] - center[0]).abs() > 1e-3 || (focus[1] - center[1]).abs() > 1e-3 {
                    self.note("Focal points of radial gradients are not kept.");
                }
                // The core has one radius for both sides of the box, so the
                // radius is the average of the box sides. Only a square box
                // gives a true circle.
                let [_, _, width, height] = rect;
                if (width - height).abs() > 0.01 * width.max(height) {
                    self.note("Radial gradients on shapes that are not square can look stretched.");
                }
                let canvas_radius =
                    f64::from(gradient.r().get()) * (det(ts) * det(grad)).abs().sqrt();
                let radius = canvas_radius / ((width + height) / 2.0);
                if !within([radius, radius]) {
                    self.note("Gradients far outside their shape are drawn in one colour.");
                    return solid_last(&stops);
                }
                Some(Paint::Radial {
                    center,
                    radius,
                    stops,
                })
            }
            usvg::Paint::Pattern(_) => {
                self.note("Patterns are not kept.");
                None
            }
        }
    }

    /// Colour stops with the paint's opacity folded in. Gradients with more
    /// stops than the core keeps lose the middle ones.
    fn stops(
        &mut self,
        stops: &[usvg::Stop],
        alpha: f64,
        spread: usvg::SpreadMethod,
    ) -> Option<Vec<Stop>> {
        if stops.is_empty() {
            return None;
        }
        if spread != usvg::SpreadMethod::Pad {
            self.note("Gradients that repeat or reflect are drawn once, without repeat.");
        }
        let mut out: Vec<Stop> = stops
            .iter()
            .map(|stop| Stop {
                at: f64::from(stop.offset().get()),
                color: rgba(
                    stop.color().red,
                    stop.color().green,
                    stop.color().blue,
                    alpha * f64::from(stop.opacity().get()),
                ),
            })
            .collect();
        if out.len() > MAX_STOPS {
            self.note("Gradients with many colours are simplified.");
            let last = out[out.len() - 1];
            out.truncate(MAX_STOPS - 1);
            out.push(last);
        }
        Some(out)
    }

    fn image(&mut self, image: &usvg::Image, opacity: f64) {
        if !image.is_visible() {
            return;
        }
        let data = match image.kind() {
            ImageKind::PNG(data) | ImageKind::JPEG(data) => data,
            _ => {
                self.note("Pictures that are not PNG or JPEG are left out.");
                return;
            }
        };
        let transform = image.abs_transform();
        if transform.kx != 0.0 || transform.ky != 0.0 {
            self.note("Rotated pictures are drawn upright.");
        }
        let bounds = image.abs_bounding_box();
        let (x, y) = (f64::from(bounds.x()), f64::from(bounds.y()));
        let (width, height) = (f64::from(bounds.width()), f64::from(bounds.height()));
        if !(width > 0.0 && height > 0.0) || width > MAX_SIDE || height > MAX_SIDE {
            self.note("A picture of no size or too large is left out.");
            return;
        }
        if self.nodes.len() >= MAX_NODES {
            self.note("There are too many shapes; the rest is left out.");
            self.full = true;
            return;
        }

        // The same picture is stored once, however many places show it.
        let key = Arc::as_ptr(data);
        let asset = match self.picture_ids.get(&key) {
            Some(&asset) => asset,
            None => {
                if self.picture_bytes + data.len() > MAX_BYTES {
                    self.note("The pictures are too large; the rest is left out.");
                    self.full = true;
                    return;
                }
                self.picture_bytes += data.len();
                self.pictures.push(data.to_vec());
                let asset = self.pictures.len() as u64;
                self.picture_ids.insert(key, asset);
                asset
            }
        };
        let mut node = Node::new(NodeKind::Image {
            asset: Id(asset),
            fit: reframe_core::graphic::ImageFit::Stretch,
            corner_radius: 0.0,
        })
        .at(x, y, width, height);
        node.opacity = opacity.clamp(0.0, 1.0);
        self.nodes.push(node);
    }
}

/// The path's points in canvas units with their bounds. `None` when the path
/// has no point or a bound is not a number.
fn canvas_path(data: &tiny_skia_path::Path, ts: Transform) -> Option<(Vec<Seg>, [f64; 4])> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut at = |p: tiny_skia_path::Point| {
        let q = apply(ts, f64::from(p.x), f64::from(p.y));
        for axis in 0..2 {
            lo[axis] = lo[axis].min(q[axis]);
            hi[axis] = hi[axis].max(q[axis]);
        }
        q
    };
    let mut segs = Vec::new();
    for seg in data.segments() {
        segs.push(match seg {
            PathSegment::MoveTo(p) => Seg::MoveTo(at(p)),
            PathSegment::LineTo(p) => Seg::LineTo(at(p)),
            PathSegment::QuadTo(a, b) => Seg::QuadTo(at(a), at(b)),
            PathSegment::CubicTo(a, b, c) => Seg::CubicTo(at(a), at(b), at(c)),
            PathSegment::Close => Seg::Close,
        });
    }
    let bounds = [lo[0], lo[1], hi[0], hi[1]];
    if segs.is_empty() || !bounds.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some((segs, bounds))
}

/// A gradient point in the box's fractions. The gradient's own transform is
/// applied first, then the shape's.
fn gradient_fraction(ts: Transform, grad: Transform, x: f32, y: f32, rect: [f64; 4]) -> [f64; 2] {
    let [gx, gy] = apply(grad, f64::from(x), f64::from(y));
    let [cx, cy] = apply(ts, gx, gy);
    [(cx - rect[0]) / rect[2], (cy - rect[1]) / rect[3]]
}

fn within(point: [f64; 2]) -> bool {
    point
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_FRACTION)
}

fn solid_last(stops: &[Stop]) -> Option<Paint> {
    stops.last().map(|stop| Paint::Solid { color: stop.color })
}

fn apply(t: Transform, x: f64, y: f64) -> [f64; 2] {
    let (sx, kx, ky, sy) = (
        f64::from(t.sx),
        f64::from(t.kx),
        f64::from(t.ky),
        f64::from(t.sy),
    );
    [
        sx * x + kx * y + f64::from(t.tx),
        ky * x + sy * y + f64::from(t.ty),
    ]
}

fn det(t: Transform) -> f64 {
    f64::from(t.sx) * f64::from(t.sy) - f64::from(t.kx) * f64::from(t.ky)
}

fn rgba(r: u8, g: u8, b: u8, alpha: f64) -> Rgba {
    Rgba {
        r,
        g,
        b,
        a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}
