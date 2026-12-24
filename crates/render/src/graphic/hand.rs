//! Drawing as if by hand: lines that stray, hatching, dry chalk, marks around things, and the shapes
//! of particles. Everything follows from a seed and never from what was drawn before.

use reframe_core::Rgba;
use reframe_core::graphic::hand::{Grain, Hand, Mark, MarkShape, Shading, Tool, Weather};
use tiny_skia::{FillRule, Path, PathBuilder, Pixmap, Point, Rect, Transform};

use super::shape::{Line, rounded_rect};

/// How far lines stray, as a part of the diagonal of a shape.
const STRAY: f32 = 0.008;
/// The length of one bend, as a part of the diagonal.
const BEND: f32 = 0.13;
/// Points of a line for one bend.
const FINE: f32 = 5.0;
const MAX_POINTS: usize = 4_000;
/// The direction of hatching, in degrees.
const SLOPE: f32 = -41.0;
/// Lines of hatching across the diagonal.
const HATCHES: f32 = 26.0;
const MAX_HATCHES: usize = 400;

fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// From -1 to 1, the same for the same numbers.
fn chance(seed: u64, which: i64) -> f32 {
    (hash(seed ^ hash(which as u64)) as f64 / u64::MAX as f64 * 2.0 - 1.0) as f32
}

/// The same joined smoothly between whole numbers.
fn wave(seed: u64, at: f32) -> f32 {
    let whole = at.floor();
    let t = at - whole;
    let (a, b) = (chance(seed, whole as i64), chance(seed, whole as i64 + 1));
    a + (b - a) * t * t * (3.0 - 2.0 * t)
}

/// How far from a shape its lines may stray.
pub fn strays(bounds: &Rect, hand: &Hand) -> f32 {
    bounds.width().hypot(bounds.height()) * STRAY * hand.rough as f32 * 1.5
}

/// One drawing of a thing: which of its seeds counts now.
#[derive(Clone, Copy)]
pub struct Sketch {
    pub hand: Hand,
    seed: u64,
}

impl Sketch {
    pub fn new(hand: Hand, drawing: u64) -> Sketch {
        Sketch {
            hand,
            seed: hash((u64::from(hand.seed) << 8) | drawing),
        }
    }

    /// The lines a stroke is made of.
    pub fn strokes(&self, outline: &Path) -> Vec<Path> {
        let passes = match self.hand.tool {
            Tool::Pen | Tool::Pencil => 2,
            Tool::Marker | Tool::Chalk => 1,
        };
        let pass = |n: u64| self.stray(outline, n, false);
        (0..passes).filter_map(pass).collect()
    }

    /// The outline for a fill, closed and drawn like the first line.
    pub fn area(&self, outline: &Path) -> Option<Path> {
        self.stray(outline, 0, true)
    }

    fn stray(&self, outline: &Path, pass: u64, close: bool) -> Option<Path> {
        let bounds = outline.bounds();
        let across = bounds.width().hypot(bounds.height());
        let far = across * STRAY * self.hand.rough as f32;
        if far <= 0.0 {
            return Some(outline.clone());
        }
        let bend = (across * BEND).max(1e-3);
        let line = Line::new(outline, bend / FINE, 64);
        let mut builder = PathBuilder::new();
        let mut left = MAX_POINTS;
        for (index, contour) in line.contours.iter().enumerate() {
            let seed = hash(self.seed ^ (pass << 32) ^ index as u64);
            let mut walked = 0.0;
            let mut points = Vec::new();
            for pair in contour.windows(2) {
                let long = pair[0].distance(pair[1]);
                let steps = ((long / bend * FINE).ceil() as usize).clamp(1, left.max(1));
                left = left.saturating_sub(steps);
                for step in 0..steps {
                    let part = step as f32 / steps as f32;
                    points.push((between(pair[0], pair[1], part), walked + long * part));
                }
                walked += long;
            }
            if let Some(last) = contour.last() {
                points.push((*last, walked));
            }
            let ends = contour.first() == contour.last();
            for (n, (point, at)) in points.iter().enumerate() {
                let at = at / bend;
                let (x, y) = (
                    point.x + far * wave(seed, at),
                    point.y + far * wave(seed ^ 0xa5a5, at),
                );
                match n {
                    0 => builder.move_to(x, y),
                    _ => builder.line_to(x, y),
                }
            }
            if close && ends {
                builder.close();
            }
        }
        builder.finish()
    }

    /// The hatching of a shape, and how broad its lines are. `drawn` is how much of it there is.
    pub fn hatching(&self, outline: &Path, rule: FillRule, drawn: f32) -> (Vec<Path>, f32) {
        let bounds = outline.bounds();
        let across = bounds.width().hypot(bounds.height());
        let gap = (across / HATCHES).max(1e-3);
        let width = gap
            * match self.hand.tool {
                Tool::Pen => 0.18,
                Tool::Pencil => 0.22,
                Tool::Marker => 0.75,
                Tool::Chalk => 0.55,
            };
        let slopes: &[f32] = match self.hand.shading {
            Shading::Solid => &[],
            Shading::Hachure | Shading::Scribble => &[SLOPE],
            Shading::Cross => &[SLOPE, SLOPE + 90.0],
        };
        let lines = Line::new(outline, gap / 4.0, 64).contours;
        let mut found = Vec::new();
        for (layer, slope) in slopes.iter().enumerate() {
            let pieces = inside(&lines, *slope, gap, rule);
            let shown = (pieces.len() as f32 * drawn.clamp(0.0, 1.0)).ceil() as usize;
            let pieces = &pieces[..shown.min(pieces.len())];
            if self.hand.shading == Shading::Scribble {
                let mut builder = PathBuilder::new();
                for (n, (from, to)) in pieces.iter().enumerate() {
                    let (from, to) = match n % 2 {
                        0 => (from, to),
                        _ => (to, from),
                    };
                    match n {
                        0 => builder.move_to(from.x, from.y),
                        _ => builder.line_to(from.x, from.y),
                    }
                    builder.line_to(to.x, to.y);
                }
                let path = builder.finish();
                found.extend(path.and_then(|path| self.nudge(&path, layer as u64, gap)));
                continue;
            }
            for (n, (from, to)) in pieces.iter().enumerate() {
                let mut builder = PathBuilder::new();
                builder.move_to(from.x, from.y);
                builder.line_to(to.x, to.y);
                let which = ((layer as u64) << 16) | n as u64;
                let path = builder.finish();
                found.extend(path.and_then(|path| self.nudge(&path, which, gap)));
            }
        }
        (found, width)
    }

    /// Hatching strays by the distance of its lines and not by the size of the shape.
    fn nudge(&self, path: &Path, which: u64, gap: f32) -> Option<Path> {
        let far = gap * 0.22 * self.hand.rough as f32;
        let seed = hash(self.seed ^ 0x5bd1 ^ (which << 20));
        let mut builder = PathBuilder::new();
        let mut n = 0;
        for contour in &Line::new(path, gap, 64).contours {
            for (index, point) in contour.iter().enumerate() {
                n += 1;
                let (x, y) = (
                    point.x + far * chance(seed, n),
                    point.y + far * chance(seed ^ 0xa5a5, n),
                );
                match index {
                    0 => builder.move_to(x, y),
                    _ => builder.line_to(x, y),
                }
            }
        }
        builder.finish()
    }

    /// Whether the picture of the node has to be worked on after it was drawn.
    pub fn has_grain(&self) -> bool {
        matches!(self.hand.tool, Tool::Pencil | Tool::Chalk)
    }

    /// Lets the paper through, as a dry tool does. `to_node` leads from pixels to units of the node,
    /// so that the grain stays on it when it moves.
    pub fn grain(&self, picture: &mut Pixmap, to_node: Transform, unit: f32) {
        let (low, high) = match self.hand.tool {
            Tool::Chalk => (-0.35, 0.25),
            _ => (-1.05, -0.05),
        };
        let seed = self.seed;
        each_row(picture, |y, row| {
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if px[3] == 0 {
                    continue;
                }
                let at = map(to_node, x as f32 + 0.5, y as f32 + 0.5);
                let (u, v) = (at.x / unit, at.y / unit);
                let rough = paper(seed, u, v) * 0.6 + paper(seed ^ 0x77, u * 2.7, v * 2.7) * 0.4;
                let left = ((rough - low) / (high - low)).clamp(0.0, 1.0);
                for c in px.iter_mut() {
                    *c = (f32::from(*c) * left).round() as u8;
                }
            }
        });
    }

    /// Letters and pictures have no line that could stray, so their picture is bent a little.
    pub fn shake(&self, picture: &Pixmap, to_node: Transform, letters: f32, scale: f32) -> Pixmap {
        let mut out = picture.clone();
        let far = letters * 0.035 * self.hand.rough as f32 * scale;
        let bend = letters * 0.45;
        if far <= 0.0 || bend <= 0.0 {
            return out;
        }
        let seed = self.seed;
        each_row(&mut out, |y, row| {
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let at = map(to_node, x as f32 + 0.5, y as f32 + 0.5);
                let (u, v) = (at.x / bend, at.y / bend);
                let dx = far * paper(seed, u, v);
                let dy = far * paper(seed ^ 0xa5a5, u, v);
                *px = mixed(picture, x as f32 + dx, y as f32 + dy);
            }
        });
        out
    }
}

fn each_row(picture: &mut Pixmap, work: impl Fn(usize, &mut [u8]) + Sync) {
    use rayon::prelude::*;
    let row = picture.width() as usize * 4;
    let rows = picture.data_mut().par_chunks_mut(row).enumerate();
    rows.for_each(|(y, row)| work(y, row));
}

fn map(t: Transform, x: f32, y: f32) -> Point {
    Point::from_xy(t.sx * x + t.kx * y + t.tx, t.ky * x + t.sy * y + t.ty)
}

/// Smooth values from -1 to 1 over a plane.
fn paper(seed: u64, x: f32, y: f32) -> f32 {
    let (left, top) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (ease(x - left), ease(y - top));
    let row = |dy: f32| hash(seed ^ hash((top + dy) as i64 as u64));
    let value = |row: u64, dx: f32| chance(row, (left + dx) as i64);
    let (above, below) = (row(0.0), row(1.0));
    let a = value(above, 0.0) + (value(above, 1.0) - value(above, 0.0)) * tx;
    let b = value(below, 0.0) + (value(below, 1.0) - value(below, 0.0)) * tx;
    a + (b - a) * ty
}

/// The picture between its pixels; nothing outside of it.
fn mixed(picture: &Pixmap, x: f32, y: f32) -> [u8; 4] {
    let (left, top) = (x.floor(), y.floor());
    let (tx, ty) = (x - left, y - top);
    let data = picture.data().as_chunks::<4>().0;
    let (width, height) = (picture.width() as i64, picture.height() as i64);
    let pixel = |dx: i64, dy: i64| {
        let (x, y) = (left as i64 + dx, top as i64 + dy);
        let inside = (0..width).contains(&x) && (0..height).contains(&y);
        match inside {
            true => data[(y * width + x) as usize],
            false => [0; 4],
        }
    };
    let (a, b, c, d) = (pixel(0, 0), pixel(1, 0), pixel(0, 1), pixel(1, 1));
    std::array::from_fn(|i| {
        let above = f32::from(a[i]) * (1.0 - tx) + f32::from(b[i]) * tx;
        let below = f32::from(c[i]) * (1.0 - tx) + f32::from(d[i]) * tx;
        (above * (1.0 - ty) + below * ty).round() as u8
    })
}

fn between(a: Point, b: Point, t: f32) -> Point {
    Point::from_xy(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// The pieces of parallel lines that lie in a shape, from one side to the other.
fn inside(lines: &[Vec<Point>], slope: f32, gap: f32, rule: FillRule) -> Vec<(Point, Point)> {
    let (sin, cos) = slope.to_radians().sin_cos();
    // Turned so that the lines are level.
    let level = |p: &Point| Point::from_xy(p.x * cos + p.y * sin, p.y * cos - p.x * sin);
    let back = |x: f32, y: f32| Point::from_xy(x * cos - y * sin, y * cos + x * sin);
    let turned: Vec<Vec<Point>> = lines
        .iter()
        .map(|line| line.iter().map(level).collect())
        .collect();
    let all = || turned.iter().flatten().map(|p| p.y);
    let (low, high) = (
        all().fold(f32::MAX, f32::min),
        all().fold(f32::MIN, f32::max),
    );
    let mut found = Vec::new();
    let mut y = low + gap / 2.0;
    while y < high && found.len() < MAX_HATCHES {
        let mut hits: Vec<(f32, i32)> = Vec::new();
        for line in &turned {
            // A fill closes every line.
            let closing = line.last().copied().zip(line.first().copied());
            let pairs = line.windows(2).map(|pair| (pair[0], pair[1]));
            for (a, b) in pairs.chain(closing) {
                if (a.y <= y) != (b.y <= y) {
                    let x = a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
                    hits.push((x, if b.y > a.y { 1 } else { -1 }));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let filled = |wound: i32| match rule {
            FillRule::Winding => wound != 0,
            FillRule::EvenOdd => wound % 2 != 0,
        };
        // An edge inside of the filled part does not end a line.
        let (mut wound, mut start) = (0, 0.0);
        for (x, direction) in hits {
            let before = filled(wound);
            wound += direction;
            if !before && filled(wound) {
                start = x;
            } else if before && !filled(wound) && x - start > gap * 0.2 {
                found.push((back(start, y), back(x, y)));
            }
        }
        y += gap;
    }
    found
}

/// The line of a mark around `area`: left, top, right, bottom.
pub fn mark(mark: &Mark, [left, top, right, bottom]: [f32; 4]) -> Option<Path> {
    let gap = mark.gap as f32;
    let (width, height) = (right - left, bottom - top);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let mut p = PathBuilder::new();
    match mark.shape {
        MarkShape::Underline => {
            // Nobody draws it quite level.
            let y = bottom + gap;
            p.move_to(left - height * 0.05, y + height * 0.02);
            p.quad_to(
                left + width / 2.0,
                y - height * 0.05,
                right + height * 0.05,
                y,
            );
        }
        MarkShape::CrossOut => {
            p.move_to(left - gap - height * 0.1, top + height * 0.58);
            p.line_to(right + gap + height * 0.1, top + height * 0.46);
        }
        MarkShape::Highlight => {
            let y = (top + bottom) / 2.0;
            p.move_to(left - gap, y);
            p.line_to(right + gap, y);
        }
        MarkShape::Box => {
            let out = gap + height * 0.12;
            let rect = rounded_rect(width + 2.0 * out, height + 2.0 * out, 0.0)?;
            return rect.transform(Transform::from_translate(left - out, top - out));
        }
        MarkShape::Circle => {
            // Around the corners, and a little further than once around.
            let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
            let (rx, ry) = (
                width / 2.0 * 1.06 + height * 0.16 + gap,
                height * 0.72 + gap,
            );
            let turns = 1.06;
            let steps = 28;
            for step in 0..=steps {
                let part = step as f32 / steps as f32;
                let angle = (part * turns - 0.32) * std::f32::consts::TAU;
                let out = 1.0 + part * 0.06;
                let (x, y) = (cx + rx * out * angle.cos(), cy + ry * out * angle.sin());
                match step {
                    0 => p.move_to(x, y),
                    _ => p.line_to(x, y),
                }
            }
        }
        MarkShape::Arrow => {
            // From below, where it covers no other word of the line.
            let long = (height * 1.3).max(width * 0.2);
            let tip = Point::from_xy(left + width * 0.4, bottom + gap);
            let from = Point::from_xy(tip.x - long * 0.9, tip.y + long);
            p.move_to(from.x, from.y);
            p.quad_to(tip.x - long * 0.1, from.y, tip.x, tip.y);
            let head = long * 0.26;
            p.move_to(tip.x - head * 0.75, tip.y + head * 0.8);
            p.line_to(tip.x, tip.y);
            p.line_to(tip.x + head * 0.65, tip.y + head * 0.9);
        }
    }
    p.finish()
}

/// How broad the line of a mark is, when the shape decides that.
pub fn broad(mark: &Mark, area: [f32; 4]) -> Option<f32> {
    (mark.shape == MarkShape::Highlight).then(|| (area[3] - area[1]) * 0.92)
}

/// The shape of a particle, and whether it is an outline of this width.
pub fn grain(look: Weather, grain: &Grain) -> Option<(Path, Option<f32>)> {
    let [x, y] = grain.center.map(|v| v as f32);
    let r = grain.radius as f32;
    let round = |r: f32| PathBuilder::from_circle(x, y, r);
    Some(match look {
        Weather::Snow | Weather::Dust | Weather::Sparks => (round(r)?, None),
        Weather::Bubbles => (round(r)?, Some((r * 0.14).max(0.5))),
        Weather::Rain => {
            let mut p = PathBuilder::new();
            p.move_to(x, y - r);
            p.line_to(x, y + r);
            (p.finish()?, Some((r * 0.09).max(0.5)))
        }
        Weather::Confetti => {
            let flat = grain.flat as f32;
            let rect = Rect::from_xywh(-r, -r * 0.6 * flat, 2.0 * r, 1.2 * r * flat)?;
            let turn = Transform::from_rotate(grain.turn as f32).post_translate(x, y);
            (PathBuilder::from_rect(rect).transform(turn)?, None)
        }
    })
}

pub fn color(grain: &Grain, alpha: f32) -> Rgba {
    let all = f32::from(grain.color.a) * grain.alpha as f32 * alpha;
    Rgba {
        a: all.round().clamp(0.0, 255.0) as u8,
        ..grain.color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Path {
        rounded_rect(100.0, 100.0, 0.0).unwrap()
    }

    #[test]
    fn a_drawing_is_the_same_every_time_and_another_seed_gives_another() {
        let sketch = |seed: u32, drawing: u64| {
            let hand = Hand {
                rough: 1.0,
                seed,
                ..Hand::default()
            };
            let lines = Sketch::new(hand, drawing).strokes(&square());
            assert_eq!(lines.len(), 2, "a pen draws twice");
            lines[0].points().to_vec()
        };
        assert_eq!(sketch(1, 0), sketch(1, 0));
        assert_ne!(sketch(1, 0), sketch(2, 0));
        assert_ne!(sketch(1, 0), sketch(1, 1));
        // It stays near the shape.
        for point in sketch(3, 0) {
            assert!((-2.0..=102.0).contains(&point.x) && (-2.0..=102.0).contains(&point.y));
        }
    }

    #[test]
    fn hatching_stays_inside_and_leaves_holes_open() {
        let mut builder = PathBuilder::new();
        for (from, to) in [(0.0, 100.0), (30.0, 70.0)] {
            builder.push_rect(Rect::from_ltrb(from, from, to, to).unwrap());
        }
        let lines = Line::new(&builder.finish().unwrap(), 1.0, 64).contours;
        let pieces = inside(&lines, SLOPE, 5.0, FillRule::EvenOdd);
        assert!(pieces.len() > 20);
        let hole = |p: Point| (31.0..69.0).contains(&p.x) && (31.0..69.0).contains(&p.y);
        for (from, to) in &pieces {
            for t in 0..=10 {
                let p = between(*from, *to, t as f32 / 10.0);
                assert!((-0.1..=100.1).contains(&p.x) && (-0.1..=100.1).contains(&p.y));
                assert!(!hole(p), "{p:?}");
            }
        }
        // Wound the same way, there is no hole.
        assert!(inside(&lines, SLOPE, 5.0, FillRule::Winding).len() < pieces.len());
    }

    #[test]
    fn chalk_lets_the_paper_through_and_a_pen_does_not() {
        let mut picture = Pixmap::new(64, 64).unwrap();
        picture.fill(tiny_skia::Color::WHITE);
        let hand = Hand {
            tool: Tool::Chalk,
            rough: 1.0,
            ..Hand::default()
        };
        let chalk = Sketch::new(hand, 0);
        assert!(chalk.has_grain() && !Sketch::new(Hand::default(), 0).has_grain());
        chalk.grain(&mut picture, Transform::identity(), 2.0);
        let alphas: Vec<u8> = picture
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3])
            .collect();
        let gone = alphas.iter().filter(|a| **a < 40).count();
        let there = alphas.iter().filter(|a| **a > 215).count();
        assert!(gone > 200 && there > 1_000, "{gone} gone, {there} there");
    }

    #[test]
    fn marks_go_around_what_they_mark() {
        let area = [100.0, 50.0, 200.0, 80.0];
        let of = |shape| {
            let mark_ = Mark {
                on: reframe_core::Id(1),
                shape,
                words: None,
                gap: 2.0,
            };
            mark(&mark_, area).unwrap().bounds()
        };
        for shape in [MarkShape::Circle, MarkShape::Box] {
            let bounds = of(shape);
            assert!(bounds.left() < 100.0 && bounds.right() > 200.0, "{shape:?}");
            assert!(bounds.top() < 50.0 && bounds.bottom() > 80.0, "{shape:?}");
        }
        assert!(of(MarkShape::Underline).top() > 79.0);
        assert!(of(MarkShape::Arrow).top() >= 80.0);
        let line = of(MarkShape::CrossOut);
        assert!(line.top() > 50.0 && line.bottom() < 80.0);
    }
}
