//! Turns the drawing that `usvg` parsed into nodes. Every shape gets the place it has on the picture,
//! with all transforms worked into its points; so no node is turned or slanted, except pictures and
//! texts. Groups stay where they mean something: a name, a common opacity, a blend mode, a clip.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use reframe_core::Id;
use reframe_core::color::Rgba;
use reframe_core::graphic::path::Seg;
use reframe_core::graphic::{
    Cap, FillRule, Fit, Graphic, Hold, ImageFit, Join, MAX_DASHES, MAX_NODES, MAX_PATH_BYTES,
    MAX_SIDE, MAX_STOPS, Matte, MatteBy, Node, NodeKind, Outline, Paint, Pin, Place, Stop, TextFit,
};
use reframe_core::text::{Align, TextContent};
use reframe_core::visual::BlendMode;
use resvg::tiny_skia::Pixmap;
use usvg::tiny_skia_path::{self, PathSegment};
use usvg::{
    ImageHrefResolver, ImageKind, Node as SvgNode, Options, PaintOrder, Resolvers, Transform, Tree,
};

use super::Media;
use super::guard::Scan;
use super::prepare::{Anchor, MARK, MEDIA_MARK, Pictured, Words, prepare};
use super::write::path_data;
use crate::{Imported, MAX_BYTES, MAX_NOTES, VectorError};

const MAX_POSITION: f64 = 90_000.0;
/// Gradient points further than this many boxes away are drawn in one colour.
const MAX_FRACTION: f64 = 10.0;
const MAX_NAME: usize = 100;
/// Levels of nodes the core takes, and up to which a group is kept only for its name.
const LEVELS: usize = 15;
const NAMED_LEVELS: usize = 8;
/// For what is drawn as a picture: pixels for one unit, the longer side, and all together.
const FINE: f64 = 2.0;
const MAX_PICTURE_SIDE: f64 = 4_096.0;
const MAX_PIXELS: f64 = 16_000_000.0;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG_MAGIC: &[u8] = &[0xFF, 0xD8, 0xFF];

pub fn build(text: &str, scan: &Scan, media: Option<&Media>) -> Result<Imported, VectorError> {
    let prepared = prepare(text, media);
    // Set when usvg meets a picture it cannot read, so the user hears about it.
    let rejected = AtomicBool::new(false);
    let tree = Tree::from_str(&prepared.text, &Options::default(), &resolvers(&rejected))
        .map_err(|_| VectorError::NotReadable("it is no SVG drawing"))?;
    let size = tree.size();
    let (width, height) = (f64::from(size.width()), f64::from(size.height()));
    if !(width >= 1.0 && height >= 1.0) {
        return Err(VectorError::NotReadable("it has no size"));
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(VectorError::TooMuch("the picture is too large"));
    }

    let mut builder = Builder {
        words: prepared.words,
        pictured: prepared.pictured,
        // Points of a small drawing are written finer.
        decimals: if width.max(height) <= 1_000.0 { 3 } else { 2 },
        ..Builder::default()
    };
    for note in prepared.notes {
        builder.note(note);
    }
    if scan.animated {
        builder.note("Animation is not kept; the still picture is imported.");
    }
    let mut nodes = builder.children(tree.root(), Transform::identity())?;
    if rejected.load(Ordering::Relaxed) {
        builder.note("Some pictures are not PNG or JPEG and are left out.");
    }
    if nodes.is_empty() {
        return Err(VectorError::Empty);
    }
    let mut next = 0;
    number(&mut nodes, &mut next, &mut HashMap::new());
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

/// Gives the nodes ids from 1 on, in the order in which they are visited.
fn number(nodes: &mut [Node], next: &mut u64, known: &mut HashMap<Id, Id>) {
    for node in nodes.iter_mut() {
        *next += 1;
        known.insert(node.id, Id(*next));
        node.id = Id(*next);
        if let NodeKind::Group { children, .. } = &mut node.kind {
            number(children, next, known);
        }
    }
    for matte in nodes.iter_mut().filter_map(|node| node.matte.as_mut()) {
        matte.node = known.get(&matte.node).copied().unwrap_or(matte.node);
    }
}

/// Lets usvg decode embedded PNG and JPEG pictures only. Links to files are
/// never followed, so the resolver for them always answers nothing.
#[allow(clippy::needless_update)] // The feature `text`, which the drawing of pages turns on, adds a field.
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
        ..Resolvers::default()
    }
}

#[derive(Default)]
struct Builder {
    words: Vec<Words>,
    pictured: Vec<Pictured>,
    decimals: usize,
    /// Ids for now; they get their real ones at the end.
    made: u64,
    pictures: Vec<Vec<u8>>,
    pixels: f64,
    path_bytes: usize,
    notes: Vec<String>,
}

impl Builder {
    fn note(&mut self, text: &str) {
        if self.notes.len() < MAX_NOTES && !self.notes.iter().any(|note| note == text) {
            self.notes.push(text.to_owned());
        }
    }

    fn node(&mut self, kind: NodeKind, name: &str) -> Result<Node, VectorError> {
        self.made += 1;
        if self.made > MAX_NODES as u64 {
            return Err(VectorError::TooMuch("shapes"));
        }
        let name = name
            .chars()
            .filter(|letter| !letter.is_control())
            .take(MAX_NAME);
        Ok(Node {
            id: Id(self.made),
            name: name.collect(),
            // Made larger, a group takes its shapes along.
            pin: Pin {
                x: Hold::Scale,
                y: Hold::Scale,
            },
            ..Node::new(kind)
        })
    }

    /// A group around nodes that lie on the picture.
    fn wrap(&mut self, mut children: Vec<Node>, name: &str) -> Result<Node, VectorError> {
        let (mut from, mut to) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for child in &children {
            let size = [child.width.unwrap_or(1.0), child.height.unwrap_or(1.0)];
            for (axis, at) in [child.x, child.y].into_iter().enumerate() {
                from[axis] = from[axis].min(at);
                to[axis] = to[axis].max(at + size[axis]);
            }
        }
        for child in &mut children {
            child.x -= from[0];
            child.y -= from[1];
        }
        let kind = NodeKind::Group {
            combine: None,
            stack: None,
            clip: false,
            children,
        };
        let [width, height] = [0, 1].map(|axis| (to[axis] - from[axis]).clamp(0.01, MAX_POSITION));
        Ok(self.node(kind, name)?.at(from[0], from[1], width, height))
    }

    /// `base` comes after all transforms that `usvg` knows of; it is for clips and masks.
    fn children(&mut self, group: &usvg::Group, base: Transform) -> Result<Vec<Node>, VectorError> {
        let mut nodes = Vec::new();
        for child in group.children() {
            match child {
                SvgNode::Group(inner) => nodes.extend(self.group(child, inner, base)?),
                SvgNode::Path(path) => nodes.extend(self.path(child, path, base)?),
                SvgNode::Image(image) => nodes.extend(self.image(image, base)?),
                SvgNode::Text(_) => self.note("Some text is left out."),
            }
        }
        Ok(nodes)
    }

    fn group(
        &mut self,
        whole: &SvgNode,
        group: &usvg::Group,
        base: Transform,
    ) -> Result<Vec<Node>, VectorError> {
        if !group.filters().is_empty() {
            self.note("Shapes with a filter are drawn as a picture.");
            let back = group.transform().invert().unwrap_or_default();
            let parent = group.abs_transform().pre_concat(back);
            return self.picture(whole, name_of(group), parent, base);
        }
        let mut nodes = self.children(group, base)?;
        let deep = levels(&nodes);
        if nodes.is_empty() {
            return Ok(nodes);
        }
        let opacity = f64::from(group.opacity().get());
        let blend = blend(group.blend_mode());
        let plain = opacity == 1.0 && blend == BlendMode::Normal;
        let cut = group.clip_path().is_some() || group.mask().is_some();
        if plain && !cut && (group.id().is_empty() || deep >= NAMED_LEVELS) {
            return Ok(nodes);
        }
        if deep + 2 >= LEVELS {
            self.note(
                "Groups that lie very deep are taken apart; their opacity and clips are gone.",
            );
            return Ok(nodes);
        }
        let here = base.pre_concat(group.abs_transform());
        if let Some(clip) = group.clip_path() {
            let cutter = self.cutter(clip, here)?;
            nodes = self.cut(nodes, cutter, MatteBy::Alpha)?;
        }
        if let Some(mask) = group.mask() {
            let by = match mask.kind() {
                usvg::MaskType::Luminance => MatteBy::Brightness,
                usvg::MaskType::Alpha => MatteBy::Alpha,
            };
            if mask.mask().is_some() {
                self.note("A mask on a mask is left out.");
            }
            let cutter = self.children(mask.root(), here)?;
            nodes = self.cut(nodes, cutter, by)?;
        }
        if plain && group.id().is_empty() {
            return Ok(nodes);
        }
        // One shape needs no group to carry these, whether it is cut or not.
        let carries = |node: &Node| {
            let unnamed = node.name.is_empty() || group.id().is_empty();
            unnamed && (blend == BlendMode::Normal || node.blend == BlendMode::Normal)
        };
        let carrier = match &mut nodes[..] {
            [node] if carries(node) => Some(node),
            [cutter, node] if is_cut_by(node, cutter) && carries(node) => Some(node),
            _ => None,
        };
        if let Some(node) = carrier {
            if node.name.is_empty() {
                node.name = group.id().chars().take(MAX_NAME).collect();
            }
            node.opacity *= opacity;
            if blend != BlendMode::Normal {
                node.blend = blend;
            }
            return Ok(nodes);
        }
        let mut node = self.wrap(nodes, group.id())?;
        node.opacity = opacity;
        node.blend = blend;
        Ok(vec![node])
    }

    /// The shapes of a clip path, all white.
    fn cutter(&mut self, clip: &usvg::ClipPath, here: Transform) -> Result<Vec<Node>, VectorError> {
        let here = here.pre_concat(clip.transform());
        let mut nodes = self.children(clip.root(), here)?;
        whiten(&mut nodes);
        match clip.clip_path() {
            Some(outer) if !nodes.is_empty() => {
                let by = self.cutter(outer, here)?;
                self.cut(nodes, by, MatteBy::Alpha)
            }
            _ => Ok(nodes),
        }
    }

    /// `nodes` where `cutter` is: the cutter, and beside it what is cut.
    fn cut(
        &mut self,
        nodes: Vec<Node>,
        cutter: Vec<Node>,
        by: MatteBy,
    ) -> Result<Vec<Node>, VectorError> {
        if cutter.is_empty() || nodes.is_empty() {
            // Cut by nothing, nothing is left.
            return Ok(Vec::new());
        }
        let cutter = self.one(cutter, "clip")?;
        let mut shown = self.one(nodes, "")?;
        shown.matte = Some(Matte {
            node: cutter.id,
            by,
            invert: false,
        });
        Ok(vec![cutter, shown])
    }

    /// A single node that is not cut itself: the only one there is, or a group around all.
    fn one(&mut self, mut nodes: Vec<Node>, name: &str) -> Result<Node, VectorError> {
        match &nodes[..] {
            [only] if only.matte.is_none() => Ok(nodes.remove(0)),
            _ => self.wrap(nodes, name),
        }
    }

    fn path(
        &mut self,
        whole: &SvgNode,
        path: &usvg::Path,
        base: Transform,
    ) -> Result<Vec<Node>, VectorError> {
        if !path.is_visible() || (path.fill().is_none() && path.stroke().is_none()) {
            return Ok(Vec::new());
        }
        let ts = base.pre_concat(path.abs_transform());
        if let Some(index) = path.id().strip_prefix(MARK) {
            let words = index
                .parse()
                .ok()
                .and_then(|index: usize| self.words.get(index).cloned());
            return match words {
                Some(words) => self.text(&words, path, ts),
                None => Ok(Vec::new()),
            };
        }
        if let Some(index) = path.id().strip_prefix(MEDIA_MARK) {
            let pictured = index.parse().ok();
            let pictured = pictured.and_then(|index: usize| self.pictured.get(index).cloned());
            return match pictured {
                Some(pictured) => self.of_project(&pictured, path, ts),
                None => Ok(Vec::new()),
            };
        }
        let paints = [
            path.fill().map(usvg::Fill::paint),
            path.stroke().map(usvg::Stroke::paint),
        ];
        let patterned = |paint: &&usvg::Paint| matches!(paint, usvg::Paint::Pattern(_));
        if paints.iter().flatten().any(patterned) {
            self.note("Shapes with a pattern are drawn as a picture.");
            return self.picture(whole, path.id(), path.abs_transform(), base);
        }
        let Some((segs, [lo_x, lo_y, hi_x, hi_y])) = canvas_path(path.data(), ts) else {
            self.note("A shape without valid points is left out.");
            return Ok(Vec::new());
        };
        let mut rect = [lo_x, lo_y, (hi_x - lo_x).max(0.01), (hi_y - lo_y).max(0.01)];
        // A round gradient fills the node's box, so the box takes the shape of the gradient.
        let round = paints.into_iter().flatten().find_map(|paint| match paint {
            usvg::Paint::RadialGradient(gradient) => Some(ts.pre_concat(gradient.transform())),
            _ => None,
        });
        if let Some(turned) = round {
            let [wide, high] = [
                f64::from(turned.sx).hypot(f64::from(turned.kx)),
                f64::from(turned.sy).hypot(f64::from(turned.ky)),
            ];
            let ratio = if high > 0.0 {
                (wide / high).clamp(0.01, 100.0)
            } else {
                1.0
            };
            let height = rect[3].max(rect[2] / ratio);
            let width = height * ratio;
            rect = [
                rect[0] - (width - rect[2]) / 2.0,
                rect[1] - (height - rect[3]) / 2.0,
                width,
                height,
            ];
        }
        let [x, y, width, height] = rect;
        if x.abs() > MAX_POSITION || y.abs() > MAX_POSITION || width.max(height) > MAX_POSITION {
            self.note("A shape that is too large or too far from the picture is left out.");
            return Ok(Vec::new());
        }
        let Some(data) = path_data(&segs, [x, y], self.decimals) else {
            self.note("A shape has too many points and is left out.");
            return Ok(Vec::new());
        };
        let rule = match path.fill().map(usvg::Fill::rule) {
            Some(usvg::FillRule::EvenOdd) => FillRule::EvenOdd,
            _ => FillRule::NonZero,
        };
        let fill = path
            .fill()
            .map(|fill| self.paint(fill.paint(), f64::from(fill.opacity().get()), ts, rect));
        let outline = path.stroke().map(|stroke| self.outline(stroke, ts, rect));
        // Stroke first means the stroke sits under the fill: two nodes, one
        // per layer, in that order.
        let layers = match (path.paint_order(), fill, outline) {
            (PaintOrder::StrokeAndFill, Some(fill), Some(outline)) => {
                vec![(None, Some(outline)), (Some(fill), None)]
            }
            (_, fill, outline) => vec![(fill, outline)],
        };
        let mut nodes = Vec::with_capacity(layers.len());
        for (fill, stroke) in layers {
            self.path_bytes += data.len();
            if self.path_bytes > MAX_PATH_BYTES {
                return Err(VectorError::TooMuch("points"));
            }
            let kind = NodeKind::Path {
                data: data.clone(),
                view: Some([width, height]),
                rule,
            };
            let mut node = self.node(kind, path.id())?.at(x, y, width, height);
            node.fill = fill;
            node.stroke = stroke;
            nodes.push(node);
        }
        Ok(nodes)
    }

    fn text(
        &mut self,
        words: &Words,
        path: &usvg::Path,
        ts: Transform,
    ) -> Result<Vec<Node>, VectorError> {
        let Some(mark) = path.data().points().first().copied() else {
            return Ok(Vec::new());
        };
        let [x, y] = apply(ts, f64::from(mark.x), f64::from(mark.y));
        let size = words.size * det(ts).abs().sqrt();
        if !(1.0..=4_000.0).contains(&size) || x.abs().max(y.abs()) > MAX_POSITION {
            self.note("Text that is too small or too far away is left out.");
            return Ok(Vec::new());
        }
        let mut content = TextContent::new(&words.text);
        content.size = size;
        content.weight = words.weight;
        content.italic = words.italic;
        content.letter_spacing = words.spacing * size / words.size;
        if !words.family.is_empty() {
            words.family.clone_into(&mut content.font_family);
            let family = &words.family;
            self.note(&format!(
                "It needs the font {family}; without it another one is shown."
            ));
        }
        match path
            .fill()
            .map(|fill| (fill.paint(), f64::from(fill.opacity().get())))
        {
            Some((usvg::Paint::Color(color), alpha)) => {
                content.color = rgba(color.red, color.green, color.blue, alpha);
            }
            Some(_) => {
                content.color = Rgba::BLACK;
                self.note("Text with a gradient or a pattern has one colour.");
            }
            None => return Ok(Vec::new()),
        }
        let hold = match words.anchor {
            Anchor::Start => (Align::Left, Hold::Start),
            Anchor::Middle => (Align::Center, Hold::Center),
            Anchor::End => (Align::Right, Hold::End),
        };
        content.align = hold.0;
        let kind = NodeKind::Text {
            content: Box::new(content),
            fit: TextFit::Grow,
            vertical: Place::Start,
        };
        let mut node = self.node(kind, "")?;
        node.pin = Pin {
            x: hold.1,
            y: Hold::Start,
        };
        self.note("Texts may sit a little higher or lower than in the file.");
        // The file says where the letters stand; most fonts rise nine tenths of their size.
        let rise = -0.95 * size;
        let turn = f64::from(ts.ky).atan2(f64::from(ts.sx)).to_degrees();
        if turn.abs() < 0.01 {
            (node.x, node.y) = (x, y + rise);
            return Ok(vec![node]);
        }
        (node.x, node.y) = (0.0, rise);
        let kind = NodeKind::Group {
            combine: None,
            stack: None,
            clip: false,
            children: vec![node],
        };
        let mut around = self.node(kind, "")?.at(x, y, 1.0, 1.0);
        (around.pivot_x, around.pivot_y) = (0.0, 0.0);
        around.rotation = turn;
        Ok(vec![around])
    }

    fn outline(&mut self, stroke: &usvg::Stroke, ts: Transform, rect: [f64; 4]) -> Outline {
        let paint = self.paint(stroke.paint(), f64::from(stroke.opacity().get()), ts, rect);
        let scale = det(ts).abs().sqrt();
        let [wide, high] = [
            f64::from(ts.sx).hypot(f64::from(ts.ky)),
            f64::from(ts.kx).hypot(f64::from(ts.sy)),
        ];
        if (wide - high).abs() > 0.01 * wide.max(high) {
            self.note(
                "Lines that are stretched more in one direction have the same width all around.",
            );
        }
        let mut outline = Outline::new(
            Rgba::BLACK,
            (f64::from(stroke.width().get()) * scale).min(2_000.0),
        );
        outline.paint = paint;
        outline.cap = match stroke.linecap() {
            usvg::LineCap::Butt => Cap::Butt,
            usvg::LineCap::Round => Cap::Round,
            usvg::LineCap::Square => Cap::Square,
        };
        outline.join = match stroke.linejoin() {
            usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => Join::Miter,
            usvg::LineJoin::Round => Join::Round,
            usvg::LineJoin::Bevel => Join::Bevel,
        };
        let dash = stroke.dasharray().unwrap_or_default();
        let dash: Vec<f64> = dash
            .iter()
            .map(|length| f64::from(*length) * scale)
            .collect();
        if dash.len() > MAX_DASHES {
            self.note("Lines with a long pattern of dashes have none.");
        } else if dash.iter().sum::<f64>() >= 0.1 {
            outline.dash = dash;
            outline.dash_offset = f64::from(stroke.dashoffset()) * scale;
        }
        outline
    }

    fn paint(&mut self, paint: &usvg::Paint, alpha: f64, ts: Transform, rect: [f64; 4]) -> Paint {
        let gradient: &usvg::BaseGradient = match paint {
            usvg::Paint::Color(color) => {
                return Paint::solid(rgba(color.red, color.green, color.blue, alpha));
            }
            usvg::Paint::LinearGradient(gradient) => gradient,
            usvg::Paint::RadialGradient(gradient) => gradient,
            usvg::Paint::Pattern(_) => return Paint::solid(Rgba::BLACK),
        };
        if gradient.spread_method() != usvg::SpreadMethod::Pad {
            self.note("Gradients that repeat are drawn once.");
        }
        let stops = self.stops(gradient.stops(), alpha);
        let last = stops.last().map_or(Rgba::BLACK, |stop| stop.color);
        let turned = ts.pre_concat(gradient.transform());
        let share = |[x, y]: [f64; 2]| [(x - rect[0]) / rect[2], (y - rect[1]) / rect[3]];
        let near = |point: [f64; 2]| point.iter().all(|side| side.abs() <= MAX_FRACTION);
        let made = match paint {
            usvg::Paint::LinearGradient(line) => {
                let from = apply(turned, f64::from(line.x1()), f64::from(line.y1()));
                let to = apply(turned, f64::from(line.x2()), f64::from(line.y2()));
                // Lines of one colour run across the gradient in the file's space. Stretched, they
                // are not across it any more; the end moves so that they are where they were.
                let (dx, dy) = (
                    f64::from(line.x2() - line.x1()),
                    f64::from(line.y2() - line.y1()),
                );
                let origin = apply(turned, 0.0, 0.0);
                let across = apply(turned, -dy, dx);
                let across = [across[0] - origin[0], across[1] - origin[1]];
                let long = across[0].hypot(across[1]);
                let normal = [across[1] / long, -across[0] / long];
                let far = (to[0] - from[0]) * normal[0] + (to[1] - from[1]) * normal[1];
                let to = [from[0] + normal[0] * far, from[1] + normal[1] * far];
                let (from, to) = (share(from), share(to));
                let usable = stops.len() > 1 && far.abs() > 1e-6 && near(from) && near(to);
                usable.then_some(Paint::Linear { from, to, stops })
            }
            usvg::Paint::RadialGradient(round) => {
                let center = apply(turned, f64::from(round.cx()), f64::from(round.cy()));
                let focus = [round.fx() - round.cx(), round.fy() - round.cy()];
                if focus.iter().any(|side| side.abs() > 0.01 * round.r().get()) {
                    self.note("Round gradients have their light in the middle.");
                }
                let slant = [
                    f64::from(turned.kx) * f64::from(turned.sx),
                    f64::from(turned.ky) * f64::from(turned.sy),
                ];
                let area = det(turned).abs();
                if (slant[0] + slant[1]).abs() > 0.02 * area {
                    self.note("Round gradients that are slanted are drawn upright.");
                }
                let radius = f64::from(round.r().get())
                    * f64::from(turned.sx).hypot(f64::from(turned.kx))
                    / rect[2];
                let center = share(center);
                let usable =
                    stops.len() > 1 && near(center) && (0.001..=MAX_FRACTION).contains(&radius);
                usable.then_some(Paint::Radial {
                    center,
                    radius,
                    stops,
                })
            }
            _ => None,
        };
        made.unwrap_or(Paint::solid(last))
    }

    /// Colour stops with the paint's opacity in them.
    fn stops(&mut self, stops: &[usvg::Stop], alpha: f64) -> Vec<Stop> {
        let color = |stop: &usvg::Stop| {
            let (color, opacity) = (stop.color(), f64::from(stop.opacity().get()));
            rgba(color.red, color.green, color.blue, alpha * opacity)
        };
        let mut made: Vec<Stop> = stops
            .iter()
            .map(|stop| Stop {
                at: f64::from(stop.offset().get()),
                color: color(stop),
            })
            .collect();
        if made.len() > MAX_STOPS {
            self.note("Gradients with many colours have fewer.");
            let last = made.pop();
            made.truncate(MAX_STOPS - 1);
            made.extend(last);
        }
        made
    }

    /// Draws what nodes cannot say. `parent` is the transform around `node`.
    fn picture(
        &mut self,
        node: &SvgNode,
        name: &str,
        parent: Transform,
        base: Transform,
    ) -> Result<Vec<Node>, VectorError> {
        let Some(bounds) = node.abs_layer_bounding_box().filter(|_| base.is_identity()) else {
            self.note("A part of a clip or a mask is left out.");
            return Ok(Vec::new());
        };
        let (x, y) = (f64::from(bounds.x()), f64::from(bounds.y()));
        let (width, height) = (f64::from(bounds.width()), f64::from(bounds.height()));
        let fits = MAX_PICTURE_SIDE / width.max(height);
        let left = ((MAX_PIXELS - self.pixels).max(0.0) / (width * height)).sqrt();
        let fine = FINE.min(fits).min(left);
        let [wide, high] = [width, height].map(|side| (side * fine).ceil().max(1.0));
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pixmap = Pixmap::new(wide as u32, high as u32);
        let Some(mut pixmap) = pixmap.filter(|_| fine > 0.1 && x.abs().max(y.abs()) < MAX_POSITION)
        else {
            self.note("A part that has to be drawn as a picture is too large and is left out.");
            return Ok(Vec::new());
        };
        self.pixels += wide * high;
        // The renderer moves by the box itself, before `parent`.
        #[expect(clippy::cast_possible_truncation)]
        let scale = Transform::from_scale((wide / width) as f32, (high / height) as f32);
        let place = scale
            .pre_translate(-bounds.x(), -bounds.y())
            .pre_concat(parent)
            .pre_translate(bounds.x(), bounds.y());
        let drawn = resvg::render_node(node, place, &mut pixmap.as_mut());
        let Some(file) = drawn.and_then(|()| pixmap.encode_png().ok()) else {
            return Ok(Vec::new());
        };
        self.pictures.push(file);
        let kind = NodeKind::Image {
            asset: Id(self.pictures.len() as u64),
            fit: ImageFit::Stretch,
            corner_radius: 0.0,
        };
        Ok(vec![self.node(kind, name)?.at(x, y, width, height)])
    }

    fn image(&mut self, image: &usvg::Image, base: Transform) -> Result<Vec<Node>, VectorError> {
        if !image.is_visible() {
            return Ok(Vec::new());
        }
        let (ImageKind::PNG(data) | ImageKind::JPEG(data)) = image.kind() else {
            self.note("Pictures that are not PNG or JPEG are left out.");
            return Ok(Vec::new());
        };
        let ts = base.pre_concat(image.abs_transform());
        let size = image.size();
        let size = [f64::from(size.width()), f64::from(size.height())];
        let Some(spot) = self.turned_box(ts, [0.0, 0.0], size) else {
            return Ok(Vec::new());
        };
        // The same picture is stored once, however many places show it.
        let known = self.pictures.iter().position(|known| known == &**data);
        let place = known.unwrap_or(self.pictures.len());
        if known.is_none() {
            self.pictures.push(data.to_vec());
            if self.pictures.iter().map(Vec::len).sum::<usize>() > MAX_BYTES {
                return Err(VectorError::TooMuch("pictures"));
            }
        }
        let asset = place as u64 + 1;
        let kind = NodeKind::Image {
            asset: Id(asset),
            fit: ImageFit::Stretch,
            corner_radius: 0.0,
        };
        Ok(vec![spot.put(self.node(kind, image.id())?)])
    }

    /// A picture of the project, where a rectangle stands for it.
    fn of_project(
        &mut self,
        pictured: &Pictured,
        path: &usvg::Path,
        ts: Transform,
    ) -> Result<Vec<Node>, VectorError> {
        let bounds = path.data().bounds();
        let at = [f64::from(bounds.x()), f64::from(bounds.y())];
        let size = [f64::from(bounds.width()), f64::from(bounds.height())];
        let Some(place) = self.turned_box(ts, at, size) else {
            return Ok(Vec::new());
        };
        let kind = NodeKind::Image {
            asset: Id(pictured.asset),
            fit: pictured.fit,
            corner_radius: pictured.radius * place.size[0] / size[0],
        };
        Ok(vec![place.put(self.node(kind, &pictured.name)?)])
    }

    /// Where a box of the file lies on the picture: turned and mirrored as it is; slanted it cannot be.
    fn turned_box(
        &mut self,
        ts: Transform,
        [x, y]: [f64; 2],
        [w, h]: [f64; 2],
    ) -> Option<TurnedBox> {
        let wide = f64::from(ts.sx).hypot(f64::from(ts.ky));
        let high = if wide > 0.0 { det(ts) / wide } else { 0.0 };
        let size = [w * wide, h * high.abs()];
        if !(size[0] > 0.0 && size[1] > 0.0) || size[0].max(size[1]) > MAX_SIDE {
            self.note("A picture of no size or too large is left out.");
            return None;
        }
        let slant = f64::from(ts.sx) * f64::from(ts.kx) + f64::from(ts.ky) * f64::from(ts.sy);
        if slant.abs() > 0.01 * det(ts).abs() {
            self.note("Slanted pictures are drawn straight.");
        }
        Some(TurnedBox {
            at: apply(ts, x, y),
            size,
            rotation: f64::from(ts.ky).atan2(f64::from(ts.sx)).to_degrees(),
            flip: high.signum(),
        })
    }
}

struct TurnedBox {
    at: [f64; 2],
    size: [f64; 2],
    rotation: f64,
    flip: f64,
}

impl TurnedBox {
    fn put(&self, node: Node) -> Node {
        Node {
            pivot_x: 0.0,
            pivot_y: 0.0,
            rotation: self.rotation,
            scale_y: self.flip,
            ..node.at(self.at[0], self.at[1], self.size[0], self.size[1])
        }
    }
}

fn is_cut_by(node: &Node, cutter: &Node) -> bool {
    node.matte.is_some_and(|matte| matte.node == cutter.id)
}

fn levels(nodes: &[Node]) -> usize {
    let each = nodes.iter().map(|node| 1 + levels(node.children()));
    each.max().unwrap_or(0)
}

fn whiten(nodes: &mut [Node]) {
    for node in nodes {
        match &mut node.kind {
            NodeKind::Group { children, .. } => whiten(children),
            NodeKind::Text { content, .. } => content.color = Rgba::WHITE,
            NodeKind::Image { .. } => {}
            _ => {
                node.fill = Some(Paint::solid(Rgba::WHITE));
                node.stroke = None;
            }
        }
    }
}

/// `usvg` puts a group of its own around a shape with a filter; the name stays on the shape.
fn name_of(group: &usvg::Group) -> &str {
    match group.children() {
        [only] if group.id().is_empty() => match only {
            SvgNode::Group(inner) => name_of(inner),
            other => other.id(),
        },
        _ => group.id(),
    }
}

fn blend(mode: usvg::BlendMode) -> BlendMode {
    use usvg::BlendMode as B;
    match mode {
        B::Normal => BlendMode::Normal,
        B::Multiply => BlendMode::Multiply,
        B::Screen => BlendMode::Screen,
        B::Overlay => BlendMode::Overlay,
        B::Darken => BlendMode::Darken,
        B::Lighten => BlendMode::Lighten,
        B::ColorDodge => BlendMode::ColorDodge,
        B::ColorBurn => BlendMode::ColorBurn,
        B::HardLight => BlendMode::HardLight,
        B::SoftLight => BlendMode::SoftLight,
        B::Difference => BlendMode::Difference,
        B::Exclusion => BlendMode::Exclusion,
        B::Hue => BlendMode::Hue,
        B::Saturation => BlendMode::Saturation,
        B::Color => BlendMode::Color,
        B::Luminosity => BlendMode::Luminosity,
        B::PlusLighter => BlendMode::Add,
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
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgba::new(r, g, b, a)
}
