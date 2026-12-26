//! The points of a path, to be moved, added and taken away by hand.
//!
//! A path is read from its SVG data and only written back when something about it was changed. Whether
//! a point is a corner or smooth is worked out from its handles; the file knows nothing of it.

use super::path::{MAX_SEGMENTS, Path, Point, Seg, cubic_at, quad_at};
use super::{Node, NodeKind};

/// Handles that differ less than this from a straight line through their point are one line, as the
/// sine of the angle between them.
const STRAIGHT: f64 = 0.02;
/// How much longer one of two like handles may be.
const ALIKE: f64 = 0.01;
/// Two points nearer than this are one.
const SAME: f64 = 1e-6;
/// How far the handles of a quarter circle reach, for a radius of 1.
const ROUND: f64 = 0.552_284_749_830_793_6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub at: Point,
    /// What the line that comes here is pulled to; it is straight without.
    pub before: Option<Point>,
    pub after: Option<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Corner,
    /// The line goes on in the same direction.
    Smooth,
    /// And is bent alike on both sides.
    Symmetric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contour {
    pub anchors: Vec<Anchor>,
    pub closed: bool,
}

/// All lines of a path.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Points {
    pub contours: Vec<Contour>,
}

/// A point of a path: its line, and its place on that.
pub type Which = [usize; 2];

/// The place on a path that is nearest to another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Near {
    /// The point its piece of the line begins at.
    pub from: Which,
    pub part: f64,
    pub at: Point,
    pub distance: f64,
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn times(a: Point, by: f64) -> Point {
    [a[0] * by, a[1] * by]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn long(a: Point) -> f64 {
    a[0].hypot(a[1])
}

fn unit(a: Point) -> Option<Point> {
    let length = long(a);
    (length > SAME).then(|| times(a, 1.0 / length))
}

fn mix(a: Point, b: Point, part: f64) -> Point {
    add(a, times(sub(b, a), part))
}

impl Anchor {
    pub fn corner(at: Point) -> Anchor {
        Anchor {
            at,
            before: None,
            after: None,
        }
    }

    pub fn handle(&self, side: Side) -> Option<Point> {
        match side {
            Side::Before => self.before,
            Side::After => self.after,
        }
    }

    fn handle_mut(&mut self, side: Side) -> &mut Option<Point> {
        match side {
            Side::Before => &mut self.before,
            Side::After => &mut self.after,
        }
    }

    pub fn kind(&self) -> Kind {
        let arms = [self.before, self.after].map(|handle| handle.map(|p| sub(p, self.at)));
        let [Some(before), Some(after)] = arms else {
            return Kind::Corner;
        };
        let (Some(a), Some(b)) = (unit(before), unit(after)) else {
            return Kind::Corner;
        };
        let turned = (a[0] * b[1] - a[1] * b[0]).abs();
        if dot(a, b) >= 0.0 || turned > STRAIGHT {
            return Kind::Corner;
        }
        let (a, b) = (long(before), long(after));
        match (a - b).abs() <= ALIKE * a.max(b) {
            true => Kind::Symmetric,
            false => Kind::Smooth,
        }
    }

    pub fn moved(&self, by: Point) -> Anchor {
        self.mapped(|p| add(p, by))
    }

    pub fn mapped(&self, to: impl Fn(Point) -> Point) -> Anchor {
        Anchor {
            at: to(self.at),
            before: self.before.map(&to),
            after: self.after.map(&to),
        }
    }

    /// Pulls a handle to a place. The other one stays opposite when it is, unless they are parted.
    pub fn pull(&mut self, side: Side, to: Point, part: bool) {
        let kind = self.kind();
        *self.handle_mut(side) = Some(to);
        let arm = sub(to, self.at);
        let other = match side {
            Side::Before => Side::After,
            Side::After => Side::Before,
        };
        let at = self.at;
        let (Some(opposite), Some(direction)) = (self.handle_mut(other).as_mut(), unit(arm)) else {
            return;
        };
        match kind {
            _ if part => {}
            Kind::Corner => {}
            Kind::Smooth => {
                let length = long(sub(*opposite, at));
                *opposite = sub(at, times(direction, length));
            }
            Kind::Symmetric => *opposite = sub(at, arm),
        }
    }
}

/// A piece between two points as a curve.
fn curve(a: &Anchor, b: &Anchor) -> [Point; 4] {
    [
        a.at,
        a.after.unwrap_or(a.at),
        b.before.unwrap_or(b.at),
        b.at,
    ]
}

fn is_line(a: &Anchor, b: &Anchor) -> bool {
    a.after.is_none() && b.before.is_none()
}

fn curve_at([a, b, c, d]: [Point; 4], t: f64) -> Point {
    cubic_at(a, b, c, d, t)
}

/// The curve before and after `t`, together the same as the whole.
fn split([a, b, c, d]: [Point; 4], t: f64) -> [[Point; 4]; 2] {
    let (ab, bc, cd) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
    let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
    let middle = mix(abc, bcd, t);
    [[a, ab, abc, middle], [middle, bcd, cd, d]]
}

/// The curve with these ends and directions there that comes nearest to points on the way, whose
/// place on it is given with them.
fn fitted(ends: [Point; 2], directions: [Point; 2], through: &[(f64, Point)]) -> [Point; 4] {
    let [from, to] = ends;
    let (mut c, mut x) = ([[0.0; 2]; 2], [0.0; 2]);
    for (t, p) in through {
        let u = 1.0 - t;
        let (b1, b2) = (3.0 * u * u * t, 3.0 * u * t * t);
        let near = b1 + u * u * u;
        let rest = sub(*p, add(times(from, near), times(to, 1.0 - near)));
        let a = [times(directions[0], b1), times(directions[1], b2)];
        for i in 0..2 {
            for j in 0..2 {
                c[i][j] += dot(a[i], a[j]);
            }
            x[i] += dot(a[i], rest);
        }
    }
    let whole = c[0][0] * c[1][1] - c[0][1] * c[1][0];
    let apart = long(sub(to, from));
    let mut reach = [apart / 3.0; 2];
    if whole.abs() > 1e-12 {
        let found = [
            (x[0] * c[1][1] - x[1] * c[0][1]) / whole,
            (c[0][0] * x[1] - c[1][0] * x[0]) / whole,
        ];
        if found
            .iter()
            .all(|by| *by > apart * 1e-3 && *by < apart * 20.0)
        {
            reach = found;
        }
    }
    [
        from,
        add(from, times(directions[0], reach[0])),
        add(to, times(directions[1], reach[1])),
        to,
    ]
}

/// How far along points are, from 0 to 1.
fn spread(points: &[Point]) -> Vec<(f64, Point)> {
    let mut sum = 0.0;
    let mut along = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            sum += long(sub(*p, points[i - 1]));
        }
        along.push((sum, *p));
    }
    let whole = sum.max(f64::MIN_POSITIVE);
    along.into_iter().map(|(at, p)| (at / whole, p)).collect()
}

/// Moves each place on the curve nearer to its point (one step of Newton's method).
fn settle(bend: [Point; 4], through: &mut [(f64, Point)]) {
    let [a, b, c, d] = bend;
    for (t, p) in through {
        let off = sub(curve_at(bend, *t), *p);
        let slope = quad_at(sub(b, a), sub(c, b), sub(d, c), *t).map(|v| v * 3.0);
        let turn = mix(
            sub(add(c, a), times(b, 2.0)),
            sub(add(d, b), times(c, 2.0)),
            *t,
        );
        let below = dot(slope, slope) + dot(off, turn.map(|v| v * 6.0));
        if below.abs() > 1e-12 {
            *t = (*t - dot(off, slope) / below).clamp(0.0, 1.0);
        }
    }
}

/// Curves through points that lie on one smooth line, none further off than `within`.
fn fit(points: &[Point], directions: [Point; 2], within: f64, out: &mut Vec<[Point; 4]>) {
    let ends = [points[0], points[points.len() - 1]];
    if points.len() < 3 {
        let third = long(sub(ends[1], ends[0])) / 3.0;
        out.push([
            ends[0],
            add(ends[0], times(directions[0], third)),
            add(ends[1], times(directions[1], third)),
            ends[1],
        ]);
        return;
    }
    let mut through = spread(points);
    let mut worst = (0, f64::MAX);
    for _ in 0..5 {
        let bend = fitted(ends, directions, &through);
        settle(bend, &mut through);
        let off = through.iter().enumerate();
        let off = off.map(|(i, (t, p))| (i, long(sub(curve_at(bend, *t), *p))));
        worst = off.fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        if worst.1 <= within {
            out.push(bend);
            return;
        }
        if worst.1 > within * 8.0 {
            break;
        }
    }
    let middle = worst.0.clamp(1, points.len() - 2);
    let across = unit(sub(points[middle - 1], points[middle + 1]));
    let across = across.unwrap_or(directions[1]);
    fit(&points[..=middle], [directions[0], across], within, out);
    let on = times(across, -1.0);
    fit(&points[middle..], [on, directions[1]], within, out);
}

impl Contour {
    /// Pieces of the line.
    pub fn sides(&self) -> usize {
        match self.closed {
            true => self.anchors.len(),
            false => self.anchors.len().saturating_sub(1),
        }
    }

    fn next(&self, index: usize) -> usize {
        (index + 1) % self.anchors.len()
    }

    fn piece(&self, from: usize) -> [Point; 4] {
        curve(&self.anchors[from], &self.anchors[self.next(from)])
    }

    fn insert(&mut self, from: usize, part: f64) -> usize {
        let next = self.next(from);
        let (a, b) = (self.anchors[from], self.anchors[next]);
        let made = match is_line(&a, &b) {
            true => Anchor::corner(mix(a.at, b.at, part)),
            false => {
                let [first, second] = split(curve(&a, &b), part);
                self.anchors[from].after = Some(first[1]);
                self.anchors[next].before = Some(second[2]);
                Anchor {
                    at: first[3],
                    before: Some(first[2]),
                    after: Some(second[1]),
                }
            }
        };
        self.anchors.insert(from + 1, made);
        from + 1
    }

    /// Takes a point away and lets the line go as it went, as well as one curve can.
    fn remove(&mut self, index: usize) {
        let count = self.anchors.len();
        let inside = self.closed || (index > 0 && index + 1 < count);
        if inside && count > 2 {
            let before = (index + count - 1) % count;
            let next = self.next(index);
            let gone = self.anchors[index];
            let (a, b) = (self.anchors[before], self.anchors[next]);
            if !(is_line(&a, &gone) && is_line(&gone, &b)) {
                let halves = [curve(&a, &gone), curve(&gone, &b)];
                let points: Vec<Point> = (0..=32)
                    .map(|i| {
                        let at = f64::from(i) / 16.0;
                        let half = usize::from(at > 1.0);
                        curve_at(halves[half], at - half as f64)
                    })
                    .collect();
                let to = |from: Point, tries: [Point; 3]| {
                    let mut tries = tries.into_iter();
                    tries.find_map(|p| unit(sub(p, from))).unwrap_or([0.0; 2])
                };
                let [p, q] = halves;
                let directions = [to(p[0], [p[1], p[2], p[3]]), to(q[3], [q[2], q[1], q[0]])];
                let mut through = spread(&points);
                let mut bend = fitted([a.at, b.at], directions, &through);
                for _ in 0..8 {
                    settle(bend, &mut through);
                    bend = fitted([a.at, b.at], directions, &through);
                }
                // When both halves came from one curve, that is the best.
                let arms = [long(sub(p[3], p[2])), long(sub(q[1], q[0]))];
                let part = arms[0] / (arms[0] + arms[1]).max(f64::MIN_POSITIVE);
                if part > 0.01 && part < 0.99 {
                    let whole = [
                        p[0],
                        mix(p[0], p[1], 1.0 / part),
                        mix(q[3], q[2], 1.0 / (1.0 - part)),
                        q[3],
                    ];
                    let off = |bend: [Point; 4]| {
                        let points = points.iter().step_by(4);
                        let off =
                            points.map(|p| long(sub(curve_at(bend, nearest_on(bend, *p)), *p)));
                        off.fold(0.0, f64::max)
                    };
                    if off(whole) <= off(bend) {
                        bend = whole;
                    }
                }
                self.anchors[before].after = Some(bend[1]);
                self.anchors[next].before = Some(bend[2]);
            }
        }
        self.anchors.remove(index);
        if !self.closed {
            // Nothing pulls at an end.
            if let Some(first) = self.anchors.first_mut() {
                first.before = None;
            }
            if let Some(last) = self.anchors.last_mut() {
                last.after = None;
            }
        }
    }

    fn reverse(&mut self) {
        self.anchors.reverse();
        for anchor in &mut self.anchors {
            std::mem::swap(&mut anchor.before, &mut anchor.after);
        }
    }

    fn set_kind(&mut self, index: usize, kind: Kind) {
        let count = self.anchors.len();
        let around = |by: usize| match self.closed || (index + by > 0 && index + by <= count) {
            true => Some(self.anchors[(index + count + by - 1) % count].at),
            false => None,
        };
        let (before, next) = (around(0), around(2));
        let anchor = &mut self.anchors[index];
        if kind == Kind::Corner {
            (anchor.before, anchor.after) = (None, None);
            return;
        }
        let at = anchor.at;
        let (Some(before), Some(next)) = (before, next) else {
            return;
        };
        let arms = [anchor.before, anchor.after].map(|p| p.map(|p| sub(p, at)));
        // Along the handles that are there, or as the neighbours lie.
        let along = match arms {
            [Some(a), Some(b)] => match (unit(a), unit(b)) {
                (Some(a), Some(b)) => unit(sub(b, a)),
                _ => None,
            },
            [Some(a), None] => unit(times(a, -1.0)),
            [None, Some(b)] => unit(b),
            [None, None] => None,
        };
        let Some(along) = along.or_else(|| unit(sub(next, before))) else {
            return;
        };
        let length = |arm: Option<Point>, to: Point| arm.map_or(long(sub(to, at)) / 3.0, long);
        let mut reach = [length(arms[0], before), length(arms[1], next)];
        if kind == Kind::Symmetric {
            reach = [(reach[0] + reach[1]) / 2.0; 2];
        }
        anchor.before = Some(sub(at, times(along, reach[0])));
        anchor.after = Some(add(at, times(along, reach[1])));
    }

    /// The same line with fewer points, none of it further off than `within`.
    fn simplified(&self, within: f64) -> Contour {
        let count = self.anchors.len();
        if count < 3 {
            return self.clone();
        }
        // Runs from corner to corner, each as points on the way.
        let sharp = |i: usize| self.anchors[i].kind() == Kind::Corner;
        let bends = |i: usize| {
            // Of straight pieces only what turns a lot is a corner; the rest was drawn by hand.
            let (a, b) = (
                &self.anchors[(i + count - 1) % count],
                &self.anchors[self.next(i)],
            );
            let own = &self.anchors[i];
            if !is_line(a, own) || !is_line(own, b) {
                return true;
            }
            match (unit(sub(own.at, a.at)), unit(sub(b.at, own.at))) {
                (Some(a), Some(b)) => dot(a, b) < 0.7,
                _ => false,
            }
        };
        let ends = |i: usize| !self.closed && (i == 0 || i + 1 == count);
        let corners: Vec<usize> = (0..count)
            .filter(|i| ends(*i) || (sharp(*i) && bends(*i)))
            .collect();
        let whole = corners.is_empty();
        let first = corners.first().copied().unwrap_or(0);
        let mut curves: Vec<[Point; 4]> = Vec::new();
        let mut run = vec![self.anchors[first].at];
        for step in 0..self.sides() {
            let from = (first + step) % count;
            let next = self.next(from);
            let straight = is_line(&self.anchors[from], &self.anchors[next]);
            let pieces = if straight { 1 } else { 12 };
            let bend = self.piece(from);
            let way = (1..=pieces).map(|i| curve_at(bend, f64::from(i) / f64::from(pieces)));
            run.extend(way);
            let done = step + 1 == self.sides();
            if done || corners.contains(&next) {
                run.dedup_by(|a, b| long(sub(*a, *b)) < SAME);
                if run.len() > 1 {
                    let last = run.len() - 1;
                    let mut directions = [sub(run[1], run[0]), sub(run[last - 1], run[last])];
                    if whole && self.closed {
                        // It goes on where it began.
                        let through = sub(run[1], run[last - 1]);
                        directions = [through, times(through, -1.0)];
                    }
                    let directions = directions.map(|d| unit(d).unwrap_or([1.0, 0.0]));
                    fit(&run, directions, within, &mut curves);
                }
                run = vec![self.anchors[next].at];
            }
        }
        let mut made: Vec<Anchor> = Vec::new();
        for [from, a, b, to] in curves {
            // A curve that is as good as straight.
            let along = unit(sub(to, from)).unwrap_or([1.0, 0.0]);
            let off = |p: Point| {
                let p = sub(p, from);
                (p[0] * along[1] - p[1] * along[0]).abs()
            };
            let straight = off(a).max(off(b)) * 0.75 <= within.min(0.05);
            if made.is_empty() {
                made.push(Anchor::corner(from));
            }
            if let Some(last) = made.last_mut().filter(|_| !straight) {
                last.after = Some(a);
            }
            made.push(Anchor {
                before: (!straight).then_some(b),
                ..Anchor::corner(to)
            });
        }
        if self.closed
            && made.len() > 1
            && let Some(last) = made.pop()
        {
            made[0].before = last.before;
        }
        match made.len() < count {
            true => Contour {
                anchors: made,
                closed: self.closed,
            },
            false => self.clone(),
        }
    }
}

/// A number with as many places as a path needs.
fn number(out: &mut String, value: f64) {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if !out.is_empty() && out.ends_with(|c: char| c.is_ascii_digit() || c == '.') {
        out.push(' ');
    }
    out.push_str(if text == "-0" { "0" } else { text });
}

impl Points {
    pub fn of(path: &Path) -> Points {
        let mut contours: Vec<Contour> = Vec::new();
        let mut open = Contour::default();
        let mut finish = |contour: &mut Contour| {
            let contour = std::mem::take(contour);
            // A lone point draws nothing.
            if contour.anchors.len() > 1 {
                contours.push(contour);
            }
        };
        for seg in path.segments() {
            let last = open.anchors.last().map_or([0.0; 2], |anchor| anchor.at);
            let mut to = |after: Option<Point>, before: Option<Point>, at: Point| {
                if let Some(last) = open.anchors.last_mut() {
                    last.after = after;
                }
                open.anchors.push(Anchor {
                    at,
                    before,
                    after: None,
                });
            };
            match *seg {
                Seg::MoveTo(p) => {
                    finish(&mut open);
                    open.anchors.push(Anchor::corner(p));
                }
                Seg::LineTo(p) => to(None, None, p),
                Seg::QuadTo(c, p) => {
                    let third = 2.0 / 3.0;
                    to(Some(mix(last, c, third)), Some(mix(p, c, third)), p);
                }
                Seg::CubicTo(a, b, p) => to(Some(a), Some(b), p),
                Seg::Close => {
                    let start = open.anchors.first().map(|anchor| anchor.at);
                    open.closed = true;
                    let anchors = &mut open.anchors;
                    if let (Some(first), Some(last)) =
                        (anchors.first().copied(), anchors.last().copied())
                        && anchors.len() > 2
                        && long(sub(first.at, last.at)) < 1e-4
                    {
                        anchors.pop();
                        anchors[0].before = last.before;
                    }
                    finish(&mut open);
                    open.anchors.extend(start.map(Anchor::corner));
                }
            }
        }
        finish(&mut open);
        // A handle on its point pulls at nothing.
        for anchor in contours.iter_mut().flat_map(|c| &mut c.anchors) {
            let at = anchor.at;
            let pulls = |handle: &Point| long(sub(*handle, at)) > 1e-4;
            anchor.before = anchor.before.filter(pulls);
            anchor.after = anchor.after.filter(pulls);
        }
        Points { contours }
    }

    /// The points of a path or a shape in its box of this size.
    pub fn of_node(node: &Node, size: [f64; 2], corner_radius: f64) -> Option<Points> {
        let NodeKind::Path { data, view, .. } = &node.kind else {
            return Points::of_shape(node, size, corner_radius);
        };
        let by = view.map_or([1.0; 2], |view| [size[0] / view[0], size[1] / view[1]]);
        let points = Points::of(&Path::parse(data).ok()?);
        Some(points.mapped(|p| [p[0] * by[0], p[1] * by[1]]))
    }

    /// The points of a shape that has this size. `None` for what has no outline of its own.
    pub fn of_shape(node: &Node, [w, h]: [f64; 2], corner_radius: f64) -> Option<Points> {
        let one = |anchors| {
            Some(Points {
                contours: vec![Contour {
                    anchors,
                    closed: true,
                }],
            })
        };
        // From the middle of a side to a handle and back: `at`, and the direction the line goes in.
        let round = |at: Point, along: Point| Anchor {
            at,
            before: Some(sub(at, along)),
            after: Some(add(at, along)),
        };
        match &node.kind {
            NodeKind::Rectangle { .. } => {
                let corners = [
                    ([0.0, 0.0], [0.0, 1.0], [1.0, 0.0]),
                    ([w, 0.0], [-1.0, 0.0], [0.0, 1.0]),
                    ([w, h], [0.0, -1.0], [-1.0, 0.0]),
                    ([0.0, h], [1.0, 0.0], [0.0, -1.0]),
                ];
                let radii = node.radii([w, h], corner_radius);
                let corners = corners.into_iter().zip(radii);
                let all = corners.flat_map(|((at, back, on), r)| {
                    if r <= 0.0 {
                        return vec![Anchor::corner(at)];
                    }
                    let left = r * (1.0 - ROUND);
                    let (from, to) = (add(at, times(back, r)), add(at, times(on, r)));
                    vec![
                        Anchor {
                            after: Some(add(at, times(back, left))),
                            ..Anchor::corner(from)
                        },
                        Anchor {
                            before: Some(add(at, times(on, left))),
                            ..Anchor::corner(to)
                        },
                    ]
                });
                one(all.collect())
            }
            NodeKind::Ellipse {} => {
                let (x, y) = (w / 2.0, h / 2.0);
                let (kx, ky) = (x * ROUND, y * ROUND);
                one(vec![
                    round([x, 0.0], [kx, 0.0]),
                    round([w, y], [0.0, ky]),
                    round([x, h], [-kx, 0.0]),
                    round([0.0, y], [0.0, -ky]),
                ])
            }
            NodeKind::Polygon {
                points,
                inner_ratio,
            } => {
                let count = u32::from(*points) * if inner_ratio.is_some() { 2 } else { 1 };
                let corner = |i: u32| {
                    let turn = std::f64::consts::TAU * f64::from(i) / f64::from(count);
                    let reach = inner_ratio.filter(|_| i % 2 == 1).unwrap_or(1.0);
                    let x = w / 2.0 * (1.0 + reach * turn.sin());
                    Anchor::corner([x, h / 2.0 * (1.0 - reach * turn.cos())])
                };
                one((0..count).map(corner).collect())
            }
            _ => None,
        }
    }

    pub fn data(&self) -> String {
        let mut out = String::new();
        let mut put = |letter: char, points: &[Point]| {
            out.push(letter);
            for point in points {
                number(&mut out, point[0]);
                out.push(' ');
                number(&mut out, point[1]);
            }
        };
        for contour in &self.contours {
            let Some(first) = contour.anchors.first() else {
                continue;
            };
            put('M', &[first.at]);
            for from in 0..contour.sides() {
                let (a, b) = (&contour.anchors[from], &contour.anchors[contour.next(from)]);
                let back = contour.closed && from + 1 == contour.anchors.len();
                match is_line(a, b) {
                    true if back => {}
                    true => put('L', &[b.at]),
                    false => put('C', &curve(a, b)[1..]),
                }
            }
            if contour.closed {
                put('Z', &[]);
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.contours.iter().map(|c| c.anchors.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether it can be written: a path has a limit.
    pub fn fits(&self) -> bool {
        let segments = self.contours.iter().map(|c| c.sides() + 2);
        segments.sum::<usize>() <= MAX_SEGMENTS
    }

    pub fn get(&self, [line, point]: Which) -> Option<&Anchor> {
        self.contours.get(line)?.anchors.get(point)
    }

    pub fn get_mut(&mut self, [line, point]: Which) -> Option<&mut Anchor> {
        self.contours.get_mut(line)?.anchors.get_mut(point)
    }

    pub fn all(&self) -> impl Iterator<Item = (Which, &Anchor)> {
        let lines = self.contours.iter().enumerate();
        lines.flat_map(|(line, contour)| {
            let points = contour.anchors.iter().enumerate();
            points.map(move |(point, anchor)| ([line, point], anchor))
        })
    }

    #[must_use]
    pub fn mapped(&self, to: impl Fn(Point) -> Point) -> Points {
        let contours = self.contours.iter().map(|contour| Contour {
            anchors: contour.anchors.iter().map(|a| a.mapped(&to)).collect(),
            closed: contour.closed,
        });
        Points {
            contours: contours.collect(),
        }
    }

    pub fn move_by(&mut self, which: &[Which], by: Point) {
        for one in which {
            if let Some(anchor) = self.get_mut(*one) {
                *anchor = anchor.moved(by);
            }
        }
    }

    pub fn nearest(&self, to: Point) -> Option<Near> {
        let mut best: Option<Near> = None;
        for (line, contour) in self.contours.iter().enumerate() {
            for from in 0..contour.sides() {
                let bend = contour.piece(from);
                if best.is_some_and(|best| apart(&bend, to) > best.distance) {
                    continue;
                }
                let straight =
                    is_line(&contour.anchors[from], &contour.anchors[contour.next(from)]);
                let part = match straight {
                    true => {
                        let way = sub(bend[3], bend[0]);
                        let along = dot(sub(to, bend[0]), way) / dot(way, way).max(SAME * SAME);
                        along.clamp(0.0, 1.0)
                    }
                    false => nearest_on(bend, to),
                };
                let at = match straight {
                    true => mix(bend[0], bend[3], part),
                    false => curve_at(bend, part),
                };
                let distance = long(sub(at, to));
                if best.is_none_or(|best| distance < best.distance) {
                    best = Some(Near {
                        from: [line, from],
                        part,
                        at,
                        distance,
                    });
                }
            }
        }
        best
    }

    /// Puts a point on the line without changing how it looks.
    pub fn insert(&mut self, [line, from]: Which, part: f64) -> Option<Which> {
        let contour = self.contours.get_mut(line)?;
        let inside = from < contour.sides();
        inside.then(|| [line, contour.insert(from, part.clamp(0.0, 1.0))])
    }

    pub fn remove(&mut self, which: &[Which]) {
        let mut which = which.to_vec();
        which.sort_unstable();
        which.dedup();
        for [line, point] in which.into_iter().rev() {
            if let Some(contour) = self.contours.get_mut(line)
                && point < contour.anchors.len()
            {
                contour.remove(point);
            }
        }
        self.contours.retain(|contour| contour.anchors.len() > 1);
    }

    pub fn set_kind(&mut self, which: &[Which], kind: Kind) {
        for [line, point] in which {
            if let Some(contour) = self.contours.get_mut(*line)
                && *point < contour.anchors.len()
            {
                contour.set_kind(*point, kind);
            }
        }
    }

    /// Opens a closed line at a point, or cuts an open one in two there. Gives the two ends.
    pub fn cut(&mut self, [line, point]: Which) -> Option<[Which; 2]> {
        let contour = self.contours.get_mut(line)?;
        let anchor = *contour.anchors.get(point)?;
        let start = Anchor {
            before: None,
            ..anchor
        };
        let end = Anchor {
            after: None,
            ..anchor
        };
        if contour.closed {
            contour.closed = false;
            contour.anchors.rotate_left(point);
            contour.anchors[0] = start;
            contour.anchors.push(end);
            return Some([[line, contour.anchors.len() - 1], [line, 0]]);
        }
        if point == 0 || point + 1 == contour.anchors.len() {
            return None;
        }
        let mut rest = contour.anchors.split_off(point);
        contour.anchors.push(end);
        rest[0] = start;
        let anchors = rest;
        let closed = false;
        self.contours.insert(line + 1, Contour { anchors, closed });
        Some([[line, point], [line + 1, 0]])
    }

    fn is_end(&self, [line, point]: Which) -> bool {
        let contour = self.contours.get(line);
        contour.is_some_and(|c| !c.closed && (point == 0 || point + 1 == c.anchors.len()))
    }

    /// The end of an open line within `reach`.
    pub fn end_near(&self, at: Point, reach: f64) -> Option<Which> {
        let ends = self.all().filter(|(which, _)| self.is_end(*which));
        let near = ends.map(|(which, anchor)| (which, long(sub(anchor.at, at))));
        let near = near.filter(|(_, distance)| *distance <= reach);
        near.min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(which, _)| which)
    }

    /// Joins two ends with a straight piece, or makes one point of them when they lie on each other.
    /// The two ends of one line close it.
    pub fn join(&mut self, a: Which, b: Which) -> bool {
        if a == b || !self.is_end(a) || !self.is_end(b) {
            return false;
        }
        let touch = match (self.get(a), self.get(b)) {
            (Some(a), Some(b)) => long(sub(a.at, b.at)) < 1e-3,
            _ => return false,
        };
        if a[0] == b[0] {
            let contour = &mut self.contours[a[0]];
            contour.closed = true;
            if touch
                && contour.anchors.len() > 2
                && let Some(last) = contour.anchors.pop()
            {
                contour.anchors[0].before = last.before;
            }
            return true;
        }
        let (first, second) = (a, b);
        // The first ends where the second begins.
        if first[1] == 0 {
            self.contours[first[0]].reverse();
        }
        if second[1] != 0 {
            self.contours[second[0]].reverse();
        }
        let mut more = std::mem::take(&mut self.contours[second[0]].anchors);
        let own = &mut self.contours[first[0]].anchors;
        if touch && let Some(last) = own.last_mut() {
            last.after = more[0].after;
            more.remove(0);
        }
        own.append(&mut more);
        self.contours.remove(second[0]);
        true
    }

    pub fn reverse(&mut self, line: usize) {
        if let Some(contour) = self.contours.get_mut(line) {
            contour.reverse();
        }
    }

    pub fn simplify(&mut self, within: f64) {
        for contour in &mut self.contours {
            *contour = contour.simplified(within);
        }
    }
}

/// The place on a curve that is nearest. It can come near in several narrow places, so it is halved until
/// its parts are short, without those that are further off than what was found, and each is looked at.
fn nearest_on(bend: [Point; 4], to: Point) -> f64 {
    const SHORT: f64 = 1.0 / 512.0;
    let whole = bend;
    let off = |t: f64| long(sub(curve_at(whole, t), to));
    let mut best = (0.0, off(0.0));
    let mut open = vec![(0.0, 1.0, bend)];
    while let Some((from, end, bend)) = open.pop() {
        let distance = long(sub(bend[3], to));
        if distance < best.1 {
            best = (end, distance);
        }
        if apart(&bend, to) >= best.1 {
            continue;
        }
        let middle = (from + end) / 2.0;
        if end - from > SHORT {
            let [first, second] = split(bend, 0.5);
            let mut halves = [(from, middle, first), (middle, end, second)];
            // The nearer one next.
            if apart(&halves[0].2, to) < apart(&halves[1].2, to) {
                halves.reverse();
            }
            open.extend(halves);
            continue;
        }
        let (mut low, mut high) = (from, end);
        for _ in 0..30 {
            let third = (high - low) / 3.0;
            match off(low + third) < off(high - third) {
                true => high -= third,
                false => low += third,
            }
        }
        let distance = off((low + high) / 2.0);
        if distance < best.1 {
            best = ((low + high) / 2.0, distance);
        }
    }
    best.0
}

/// No part of a curve is nearer than the box around its points.
fn apart(bend: &[Point; 4], to: Point) -> f64 {
    let along = |i: usize| {
        let side = bend.map(|p| p[i]);
        let low = side.into_iter().fold(f64::MAX, f64::min);
        let high = side.into_iter().fold(f64::MIN, f64::max);
        (low - to[i]).max(to[i] - high).max(0.0)
    };
    along(0).hypot(along(1))
}
