//! Outlines of nodes, and what fills and strokes them. Everything is in the node's own box and
//! drawn through one transform, so place, scale and turn apply to shape and gradient alike.
//!
//! Gradients, strokes and trims are ported from OpenDesigner (MPL-2.0, the same owner).

use reframe_core::Rgba;
use reframe_core::graphic::path::{Path as PathData, Seg};
use reframe_core::graphic::trace;
use reframe_core::graphic::{Cap, FillRule, Join, Node, NodeKind, Outline, Paint, Stop};
use tiny_skia::{
    BlendMode, Color, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Path, PathBuilder,
    PathSegment, Pixmap, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke, StrokeDash,
    SweepGradient, Transform,
};

use super::far;

/// Finest piece a trimmed outline is cut into, in pixels.
const TRIM_STEP: f32 = 0.5;
/// Most pieces of one curve.
const MAX_PIECES: usize = 64;
/// More dashes than this on one line look like a plain line and take forever.
const MAX_DASHES: f32 = 20_000.0;

/// The moving values of a stroke at one moment.
#[derive(Debug, Clone, Copy)]
pub struct StrokeNow {
    pub color: Option<Rgba>,
    pub blend: BlendMode,
    pub width: f64,
    pub dash_offset: f64,
    pub trim: [f64; 2],
    pub trim_offset: f64,
}

/// The outline in the node's box; `None` when there is nothing to draw.
pub fn outline(node: &Node, [w, h]: [f64; 2], corner_radius: f64) -> Option<Path> {
    let (fw, fh) = (w as f32, h as f32);
    match &node.kind {
        NodeKind::Rectangle { .. } => corners_rect(fw, fh, node.radii([w, h], corner_radius)),
        NodeKind::Ellipse {} => PathBuilder::from_oval(Rect::from_xywh(0.0, 0.0, fw, fh)?),
        NodeKind::Polygon {
            points,
            inner_ratio,
        } => polygon(*points, *inner_ratio, [w, h]),
        NodeKind::Path { data, view, .. } => {
            let scale = view.map_or([1.0, 1.0], |view| [w / view[0], h / view[1]]);
            path(data, scale)
        }
        NodeKind::Group { .. }
        | NodeKind::Text { .. }
        | NodeKind::Image { .. }
        | NodeKind::Device(_)
        | NodeKind::Chart { .. }
        | NodeKind::Mark(_)
        | NodeKind::Painting { .. }
        | NodeKind::Particles(_) => None,
    }
}

pub fn rounded_rect(w: f32, h: f32, radius: f32) -> Option<Path> {
    let rect = Rect::from_xywh(0.0, 0.0, w, h).filter(|_| w > 0.0 && h > 0.0)?;
    let r = radius.min(w.min(h) / 2.0);
    if r <= 0.0 {
        return Some(PathBuilder::from_rect(rect));
    }
    /// How far the handles of a quarter circle reach, for a radius of 1.
    const K: f32 = 0.552_284_8;
    let c = r * K;
    let mut p = PathBuilder::new();
    p.move_to(r, 0.0);
    p.line_to(w - r, 0.0);
    p.cubic_to(w - r + c, 0.0, w, r - c, w, r);
    p.line_to(w, h - r);
    p.cubic_to(w, h - r + c, w - r + c, h, w - r, h);
    p.line_to(r, h);
    p.cubic_to(r - c, h, 0.0, h - r + c, 0.0, h - r);
    p.line_to(0.0, r);
    p.cubic_to(0.0, r - c, r - c, 0.0, r, 0.0);
    p.close();
    p.finish()
}

/// A rectangle with a radius for each corner: upper left, upper right, lower right, lower left.
pub fn corners_rect(w: f32, h: f32, radii: [f64; 4]) -> Option<Path> {
    let [a, b, c, d] = radii.map(|r| r as f32);
    if a == b && b == c && c == d {
        return rounded_rect(w, h, a);
    }
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    const K: f32 = 1.0 - 0.552_284_8;
    let mut p = PathBuilder::new();
    p.move_to(a, 0.0);
    p.line_to(w - b, 0.0);
    p.cubic_to(w - b * K, 0.0, w, b * K, w, b);
    p.line_to(w, h - c);
    p.cubic_to(w, h - c * K, w - c * K, h, w - c, h);
    p.line_to(d, h);
    p.cubic_to(d * K, h, 0.0, h - d * K, 0.0, h - d);
    p.line_to(0.0, a);
    p.cubic_to(0.0, a * K, a * K, 0.0, a, 0.0);
    p.close();
    p.finish()
}

/// The first point is at the top.
fn polygon(points: u8, inner: Option<f64>, [w, h]: [f64; 2]) -> Option<Path> {
    let corners = u32::from(points) * if inner.is_some() { 2 } else { 1 };
    let mut builder = PathBuilder::new();
    for i in 0..corners {
        let turn = std::f64::consts::TAU * f64::from(i) / f64::from(corners);
        let reach = match inner {
            Some(inner) if i % 2 == 1 => inner,
            _ => 1.0,
        };
        let x = (w / 2.0 * (1.0 + reach * turn.sin())) as f32;
        let y = (h / 2.0 * (1.0 - reach * turn.cos())) as f32;
        if i == 0 {
            builder.move_to(x, y);
        } else {
            builder.line_to(x, y);
        }
    }
    builder.close();
    builder.finish()
}

fn path(data: &str, [sx, sy]: [f64; 2]) -> Option<Path> {
    from_segments(
        PathData::parse(data).ok()?.segments().iter().copied(),
        [sx, sy],
    )
}

pub fn from_segments(segments: impl Iterator<Item = Seg>, [sx, sy]: [f64; 2]) -> Option<Path> {
    let at = |p: [f64; 2]| Point::from_xy((p[0] * sx) as f32, (p[1] * sy) as f32);
    let mut builder = PathBuilder::new();
    for seg in segments {
        match seg {
            Seg::MoveTo(p) => {
                let p = at(p);
                builder.move_to(p.x, p.y);
            }
            Seg::LineTo(p) => {
                let p = at(p);
                builder.line_to(p.x, p.y);
            }
            Seg::QuadTo(c, p) => {
                let (c, p) = (at(c), at(p));
                builder.quad_to(c.x, c.y, p.x, p.y);
            }
            Seg::CubicTo(a, b, p) => {
                let (a, b, p) = (at(a), at(b), at(p));
                builder.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y);
            }
            Seg::Close => builder.close(),
        }
    }
    builder.finish()
}

/// The outline that `data` gives a node that is a path, or any other shape. Absent a size of the
/// coordinates of its own, they are the node's.
pub fn like(node: &Node, data: &str, [w, h]: [f64; 2]) -> Option<Path> {
    let view = match &node.kind {
        NodeKind::Path { view, .. } => *view,
        _ => None,
    };
    path(
        data,
        view.map_or([1.0, 1.0], |view| [w / view[0], h / view[1]]),
    )
}

/// The shape `amount` of the way from one outline to another.
pub fn between(from: &Path, to: &Path, amount: f64) -> Option<Path> {
    let lines = trace::between(&lines(from), &lines(to), amount);
    let mut builder = PathBuilder::new();
    for line in &lines {
        for (i, point) in line.points.iter().enumerate() {
            let [x, y] = point.map(|v| v as f32);
            match i {
                0 => builder.move_to(x, y),
                _ => builder.line_to(x, y),
            }
        }
        if line.closed {
            builder.close();
        }
    }
    builder.finish()
}

fn lines(path: &Path) -> Vec<trace::Line> {
    let at = |p: Point| [f64::from(p.x), f64::from(p.y)];
    let segs = path.segments().map(|seg| match seg {
        PathSegment::MoveTo(p) => Seg::MoveTo(at(p)),
        PathSegment::LineTo(p) => Seg::LineTo(at(p)),
        PathSegment::QuadTo(c, p) => Seg::QuadTo(at(c), at(p)),
        PathSegment::CubicTo(a, b, p) => Seg::CubicTo(at(a), at(b), at(p)),
        PathSegment::Close => Seg::Close,
    });
    trace::flatten(segs)
}

/// Whether every line of it is closed.
pub fn closed(path: &Path) -> bool {
    let mut open = false;
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(_) if open => return false,
            PathSegment::MoveTo(_) => {}
            PathSegment::Close => open = false,
            _ => open = true,
        }
    }
    !open
}

pub fn fill_rule(node: &Node) -> tiny_skia::FillRule {
    match &node.kind {
        NodeKind::Path {
            rule: FillRule::EvenOdd,
            ..
        } => tiny_skia::FillRule::EvenOdd,
        _ => tiny_skia::FillRule::Winding,
    }
}

/// `color` stands in for a plain paint whose colour moves.
pub fn paint_of(
    paint: &Paint,
    color: Option<Rgba>,
    size: [f64; 2],
    alpha: f32,
) -> tiny_skia::Paint<'static> {
    let shader = match (paint, color) {
        (Paint::Solid { color }, moved) => {
            Shader::SolidColor(sk_color(moved.unwrap_or(*color), alpha))
        }
        (Paint::Linear { from, to, stops }, _) => {
            let at =
                |p: &[f64; 2]| Point::from_xy((p[0] * size[0]) as f32, (p[1] * size[1]) as f32);
            let shader = LinearGradient::new(
                at(from),
                at(to),
                sk_stops(stops, alpha),
                SpreadMode::Pad,
                Transform::identity(),
            );
            shader.unwrap_or_else(|| flat(stops, alpha))
        }
        (
            Paint::Radial {
                center,
                radius,
                stops,
            },
            _,
        ) => {
            // A circle in the unit square, stretched over the box.
            let middle = Point::from_xy(center[0] as f32, center[1] as f32);
            let shader = RadialGradient::new(
                middle,
                0.0,
                middle,
                *radius as f32,
                sk_stops(stops, alpha),
                SpreadMode::Pad,
                Transform::from_scale(size[0] as f32, size[1] as f32),
            );
            shader.unwrap_or_else(|| flat(stops, alpha))
        }
        (
            Paint::Angular {
                center,
                angle,
                stops,
            },
            _,
        ) => {
            let middle = Point::from_xy(center[0] as f32, center[1] as f32);
            let shader = SweepGradient::new(
                middle,
                0.0,
                360.0,
                sk_stops(stops, alpha),
                SpreadMode::Pad,
                Transform::from_scale(size[0] as f32, size[1] as f32)
                    .pre_concat(Transform::from_rotate_at(*angle as f32, middle.x, middle.y)),
            );
            shader.unwrap_or_else(|| flat(stops, alpha))
        }
    };
    tiny_skia::Paint {
        shader,
        ..tiny_skia::Paint::default()
    }
}

/// What a gradient in a box without area comes down to.
fn flat(stops: &[Stop], alpha: f32) -> Shader<'static> {
    let color = stops
        .last()
        .map_or(Color::TRANSPARENT, |stop| sk_color(stop.color, alpha));
    Shader::SolidColor(color)
}

fn sk_stops(stops: &[Stop], alpha: f32) -> Vec<GradientStop> {
    let stops = stops.iter();
    stops
        .map(|stop| GradientStop::new(stop.at as f32, sk_color(stop.color, alpha)))
        .collect()
}

fn sk_color(color: Rgba, alpha: f32) -> Color {
    let mut out = Color::from_rgba8(color.r, color.g, color.b, color.a);
    out.apply_opacity(alpha.clamp(0.0, 1.0));
    out
}

#[allow(clippy::too_many_arguments)]
pub fn stroke(
    canvas: &mut Pixmap,
    mask: Option<&Mask>,
    outline: &Path,
    look: &Outline,
    now: StrokeNow,
    size: [f64; 2],
    place: Transform,
    alpha: f32,
) {
    if now.width <= 0.0 {
        return;
    }
    let mut paint = paint_of(&look.paint, now.color, size, alpha);
    paint.blend_mode = now.blend;
    let mut stroke = Stroke {
        width: now.width as f32,
        line_cap: match look.cap {
            Cap::Butt => LineCap::Butt,
            Cap::Round => LineCap::Round,
            Cap::Square => LineCap::Square,
        },
        line_join: match look.join {
            Join::Miter => LineJoin::Miter,
            Join::Round => LineJoin::Round,
            Join::Bevel => LineJoin::Bevel,
        },
        ..Stroke::default()
    };
    let (low, high) = (now.trim[0].min(now.trim[1]), now.trim[0].max(now.trim[1]));
    let whole = low <= 0.0 && high >= 1.0;
    if whole && look.dash.is_empty() {
        far::stroke(canvas, outline, &paint, &stroke, place, mask);
        return;
    }
    let (sx, sy) = place.get_scale();
    let line = Line::new(outline, TRIM_STEP / sx.max(sy).max(1e-3), MAX_PIECES);
    let mut dash: Vec<f32> = look.dash.iter().map(|d| *d as f32).collect();
    if dash.len() % 2 == 1 {
        dash.extend_from_within(..);
    }
    let period: f32 = dash.iter().sum();
    if period > 0.0 && line.length / period * (dash.len() as f32) < MAX_DASHES {
        stroke.dash = StrokeDash::new(dash, now.dash_offset as f32);
    }
    if whole {
        far::stroke(canvas, outline, &paint, &stroke, place, mask);
        return;
    }
    let part = high - low;
    if part <= 0.0 {
        return;
    }
    let start = (low + now.trim_offset).rem_euclid(1.0);
    let end = start + part;
    // What runs past the end goes on at the beginning.
    let parts = [(start, end.min(1.0)), (0.0, end - 1.0)];
    let mut builder = PathBuilder::new();
    for (from, to) in parts {
        if to > from {
            line.add(&mut builder, from as f32, to as f32);
        }
    }
    if let Some(path) = builder.finish() {
        far::stroke(canvas, &path, &paint, &stroke, place, mask);
    }
}

/// An outline as straight pieces, to walk along by length.
pub struct Line {
    pub contours: Vec<Vec<Point>>,
    length: f32,
}

impl Line {
    pub fn new(path: &Path, step: f32, most: usize) -> Line {
        let mut contours: Vec<Vec<Point>> = Vec::new();
        let (mut at, mut start) = (Point::zero(), Point::zero());
        let mut open = false;
        for seg in path.segments() {
            if let PathSegment::MoveTo(p) = seg {
                (at, start, open) = (p, p, false);
                continue;
            }
            if !open {
                contours.push(vec![at]);
                open = true;
            }
            let Some(line) = contours.last_mut() else {
                continue;
            };
            let mut curve = |reach: f32, place: &dyn Fn(f32) -> Point| {
                let pieces = ((reach / step).ceil() as usize).clamp(2, most);
                line.extend((1..=pieces).map(|i| place(i as f32 / pieces as f32)));
            };
            match seg {
                PathSegment::MoveTo(_) => {}
                PathSegment::LineTo(p) => {
                    line.push(p);
                    at = p;
                }
                PathSegment::QuadTo(c, p) => {
                    let from = at;
                    curve(from.distance(c) + c.distance(p), &|t| {
                        mix(mix(from, c, t), mix(c, p, t), t)
                    });
                    at = p;
                }
                PathSegment::CubicTo(a, b, p) => {
                    let from = at;
                    curve(from.distance(a) + a.distance(b) + b.distance(p), &|t| {
                        let (one, two, three) = (mix(from, a, t), mix(a, b, t), mix(b, p, t));
                        mix(mix(one, two, t), mix(two, three, t), t)
                    });
                    at = p;
                }
                PathSegment::Close => {
                    line.push(start);
                    (at, open) = (start, false);
                }
            }
        }
        let length = contours.iter().map(|line| length(line)).sum();
        Line { contours, length }
    }

    /// Adds the part between two fractions of the whole length.
    fn add(&self, builder: &mut PathBuilder, from: f32, to: f32) {
        let (from, to) = (from * self.length, to * self.length);
        let mut walked = 0.0;
        for line in &self.contours {
            let mut started = false;
            for pair in line.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let long = a.distance(b);
                let (low, high) = (walked, walked + long);
                walked = high;
                if long <= 0.0 || high <= from || low >= to {
                    continue;
                }
                let at = |d: f32| mix(a, b, ((d - low) / long).clamp(0.0, 1.0));
                if !started {
                    let first = at(from.max(low));
                    builder.move_to(first.x, first.y);
                    started = true;
                }
                let last = at(to.min(high));
                builder.line_to(last.x, last.y);
            }
        }
    }
}

fn length(line: &[Point]) -> f32 {
    line.windows(2).map(|pair| pair[0].distance(pair[1])).sum()
}

fn mix(a: Point, b: Point, t: f32) -> Point {
    Point::from_xy(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn half(outline: &Path, from: f32, to: f32) -> Rect {
        let mut builder = PathBuilder::new();
        Line::new(outline, 0.1, MAX_PIECES).add(&mut builder, from, to);
        builder.finish().unwrap().bounds()
    }

    #[test]
    fn a_line_is_walked_by_its_length() {
        let square = rounded_rect(10.0, 10.0, 0.0).unwrap();
        assert!((Line::new(&square, 0.1, MAX_PIECES).length - 40.0).abs() < 1e-3);
        let right = half(&square, 0.25, 0.5);
        assert_eq!((right.left(), right.right()), (10.0, 10.0));
        assert_eq!((right.top(), right.bottom()), (0.0, 10.0));
    }

    #[test]
    fn a_circle_is_as_long_as_a_circle() {
        let circle = PathBuilder::from_oval(Rect::from_xywh(0.0, 0.0, 100.0, 100.0).unwrap());
        let length = Line::new(&circle.unwrap(), 0.5, MAX_PIECES).length;
        assert!(
            (length - std::f32::consts::PI * 100.0).abs() < 0.5,
            "{length}"
        );
    }

    #[test]
    fn a_star_has_its_first_point_on_top_and_fills_its_box() {
        let star = polygon(4, Some(0.4), [100.0, 60.0]).unwrap();
        let box_ = star.bounds();
        assert!((box_.width() - 100.0).abs() < 1e-3 && (box_.height() - 60.0).abs() < 1e-3);
        assert_eq!(star.points()[0], Point::from_xy(50.0, 0.0));
    }

    #[test]
    fn an_outline_without_area_draws_nothing() {
        assert!(rounded_rect(0.0, 10.0, 2.0).is_none());
        assert!(path("M0 0", [1.0, 1.0]).is_none());
    }
}
