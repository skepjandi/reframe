//! The shapes of a layer. A fill or a stroke paints all shapes before it in its group; that becomes
//! one node for each style, or one for both when they belong together.

use std::fmt::Write;

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::path::{Path, Seg};
use reframe_core::graphic::{
    Cap, FillRule, Join, MAX_DASHES, MAX_STOPS, Node, NodeKind, NodeProperty as P, Outline, Paint,
    Stop,
};
use reframe_core::keyframe::KeyValue;
use serde_json::Value;

use super::anim::{Anim, Clock, number, track};
use super::build::{Builder, Made, shares, text};
use crate::VectorError;

/// Groups inside of each other.
const MAX_GROUPS: usize = 10;

/// Path data of `shape` at the start, and whether it changes later.
struct Drawn {
    data: String,
    moves: bool,
}

fn place(data: &mut String, command: char, points: &[[f64; 2]], by: &Affine) {
    data.push(command);
    for point in points {
        let [x, y] = by.apply(*point);
        let _ = write!(data, "{:.4} {:.4} ", x, y);
    }
}

fn written(path: &Path, by: &Affine) -> String {
    let mut data = String::new();
    for step in path.segments() {
        match *step {
            Seg::MoveTo(to) => place(&mut data, 'M', &[to], by),
            Seg::LineTo(to) => place(&mut data, 'L', &[to], by),
            Seg::QuadTo(a, to) => place(&mut data, 'Q', &[a, to], by),
            Seg::CubicTo(a, b, to) => place(&mut data, 'C', &[a, b, to], by),
            Seg::Close => data.push('Z'),
        }
    }
    data
}

/// The outline of a Lottie path: points with handles.
fn bezier(shape: &Value, by: &Affine) -> Made<String> {
    let wrong = || VectorError::NotReadable("a path is broken");
    let points = |name: &str| -> Made<Vec<[f64; 2]>> {
        let all = shape[name].as_array().ok_or_else(wrong)?;
        let point = |value: &Value| Some([number(&value[0])?, number(&value[1])?]);
        all.iter()
            .map(|value| point(value).ok_or_else(wrong))
            .collect()
    };
    let (at, into, out) = (points("v")?, points("i")?, points("o")?);
    if at.len() != into.len() || at.len() != out.len() {
        return Err(wrong());
    }
    let Some(first) = at.first() else {
        return Ok(String::new());
    };
    let mut data = String::new();
    place(&mut data, 'M', &[*first], by);
    let closed = shape["c"] == Value::Bool(true);
    let steps = if closed { at.len() } else { at.len() - 1 };
    let sum = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
    for from in 0..steps {
        let to = (from + 1) % at.len();
        let curve = [sum(at[from], out[from]), sum(at[to], into[to]), at[to]];
        place(&mut data, 'C', &curve, by);
    }
    if closed {
        data.push('Z');
    }
    Ok(data)
}

fn rectangle([x, y]: [f64; 2], [w, h]: [f64; 2], round: f64, by: &Affine) -> String {
    let (w, h) = (w.abs() / 2.0, h.abs() / 2.0);
    let r = round.clamp(0.0, w.min(h));
    let mut data = String::new();
    // The share of a radius at which the handles of a quarter circle are.
    let k = r * (1.0 - 0.552_284_75);
    place(&mut data, 'M', &[[x + w, y - h + r]], by);
    place(&mut data, 'L', &[[x + w, y + h - r]], by);
    let corners = [
        ([x + w, y + h], [0.0, -1.0], [-1.0, 0.0], [x - w + r, y + h]),
        ([x - w, y + h], [1.0, 0.0], [0.0, -1.0], [x - w, y - h + r]),
        ([x - w, y - h], [0.0, 1.0], [1.0, 0.0], [x + w - r, y - h]),
        ([x + w, y - h], [-1.0, 0.0], [0.0, 1.0], [x + w, y - h + r]),
    ];
    for (corner, before, after, next) in corners {
        let near = |way: [f64; 2], far: f64| [corner[0] + way[0] * far, corner[1] + way[1] * far];
        if r > 0.0 {
            place(
                &mut data,
                'C',
                &[near(before, k), near(after, k), near(after, r)],
                by,
            );
        } else {
            place(&mut data, 'L', &[corner], by);
        }
        place(&mut data, 'L', &[next], by);
    }
    data.push('Z');
    data
}

fn ellipse([x, y]: [f64; 2], [w, h]: [f64; 2], by: &Affine) -> String {
    let (w, h) = (w.abs() / 2.0, h.abs() / 2.0);
    let k = 0.552_284_75;
    let point = |a: f64, b: f64| [x + a * w, y + b * h];
    let mut data = String::new();
    place(&mut data, 'M', &[point(0.0, -1.0)], by);
    for [a, b, c] in [
        [[k, -1.0], [1.0, -k], [1.0, 0.0]],
        [[1.0, k], [k, 1.0], [0.0, 1.0]],
        [[-k, 1.0], [-1.0, k], [-1.0, 0.0]],
        [[-1.0, -k], [-k, -1.0], [0.0, -1.0]],
    ] {
        let curve = [a, b, c].map(|[a, b]| point(a, b));
        place(&mut data, 'C', &curve, by);
    }
    data.push('Z');
    data
}

impl Builder<'_> {
    /// Several properties of a shape at the start, and whether one of them moves.
    fn values<const N: usize>(
        &mut self,
        shape: &Value,
        names: [(&str, &[f64]); N],
        clock: &Clock,
    ) -> Made<([Vec<f64>; N], bool)> {
        let mut moves = false;
        let mut found: [Vec<f64>; N] = std::array::from_fn(|_| Vec::new());
        for (place, (name, usual)) in found.iter_mut().zip(names) {
            let anim = self.read(&shape[name], usual)?;
            moves |= anim.moves();
            *place = anim.first(clock);
        }
        Ok((found, moves))
    }

    fn drawn(&mut self, shape: &Value, clock: &Clock, by: &Affine) -> Made<Option<Drawn>> {
        let zero: &[f64] = &[0.0, 0.0];
        let two = |value: &[f64]| [value[0], value[1]];
        Ok(Some(match text(shape, "ty") {
            "sh" => {
                let path = &shape["ks"];
                let keys = path["k"].as_array();
                let first = keys.and_then(|keys| keys.first());
                let shape = match first {
                    Some(first) => &first["s"][0],
                    None => &path["k"],
                };
                Drawn {
                    data: bezier(shape, by)?,
                    moves: keys.is_some_and(|keys| keys.len() > 1),
                }
            }
            "rc" => {
                let names = [("p", zero), ("s", zero), ("r", &[0.0][..])];
                let ([at, size, round], moves) = self.values(shape, names, clock)?;
                Drawn {
                    data: rectangle(two(&at), two(&size), round[0], by),
                    moves,
                }
            }
            "el" => {
                let ([at, size], moves) = self.values(shape, [("p", zero), ("s", zero)], clock)?;
                Drawn {
                    data: ellipse(two(&at), two(&size), by),
                    moves,
                }
            }
            "sr" => {
                let one: &[f64] = &[0.0];
                let names = [
                    ("p", zero),
                    ("pt", &[5.0]),
                    ("or", one),
                    ("ir", one),
                    ("r", one),
                ];
                let ([at, points, outer, inner, turn], moves) = self.values(shape, names, clock)?;
                let star = number(&shape["sy"]) != Some(2.0);
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let points = points[0].round().clamp(3.0, 100.0) as u32;
                let count = if star { points * 2 } else { points };
                let mut data = String::new();
                for corner in 0..count {
                    let radius = if star && corner % 2 == 1 {
                        inner[0]
                    } else {
                        outer[0]
                    };
                    let angle = turn[0] - 90.0 + 360.0 * f64::from(corner) / f64::from(count);
                    let (sin, cos) = angle.to_radians().sin_cos();
                    let point = [at[0] + radius * cos, at[1] + radius * sin];
                    place(&mut data, if corner == 0 { 'M' } else { 'L' }, &[point], by);
                }
                data.push('Z');
                let ([a, b], _) = self.values(shape, [("os", one), ("is", one)], clock)?;
                if a[0] != 0.0 || b[0] != 0.0 {
                    self.notes.add("Stars with round corners have sharp ones.");
                }
                Drawn { data, moves }
            }
            _ => return Ok(None),
        }))
    }

    /// The shapes in `items` that are painted from outside, those in groups without a style too.
    fn bare(
        &mut self,
        items: &[Value],
        clock: &Clock,
        by: Affine,
        deep: usize,
        found: &mut Vec<Drawn>,
    ) -> Made<()> {
        for item in items.iter().filter(|item| item["hd"] != Value::Bool(true)) {
            self.step()?;
            if let Some(drawn) = self.drawn(item, clock, &by)? {
                found.push(drawn);
            }
            let inside = item["it"].as_array().filter(|_| text(item, "ty") == "gr");
            if let Some(inside) = inside.filter(|inside| !has_style(inside)) {
                if deep >= MAX_GROUPS {
                    return Err(VectorError::TooMuch("groups inside of each other"));
                }
                let mut place = Affine::IDENTITY;
                if let Some(at) = inside.iter().find(|item| text(item, "ty") == "tr") {
                    let zero: &[f64] = &[0.0, 0.0];
                    let names = [
                        ("p", zero),
                        ("a", zero),
                        ("s", &[100.0, 100.0]),
                        ("r", &[0.0]),
                    ];
                    let ([p, a, s, r], moves) = self.values(at, names, clock)?;
                    if moves {
                        self.notes
                            .add("Shapes that share a colour do not move one by one.");
                    }
                    place = Affine::translate(p[0], p[1])
                        .after(Affine::rotate(r[0]))
                        .after(Affine::scale(s[0] / 100.0, s[1] / 100.0))
                        .after(Affine::translate(-a[0], -a[1]));
                }
                self.bare(inside, clock, by.after(place), deep + 1, found)?;
            }
        }
        Ok(())
    }

    /// A node for path data, with its box around it.
    fn path(&mut self, data: &str, rule: FillRule, square: bool, name: &str) -> Made<Option<Node>> {
        if data.is_empty() {
            return Ok(None);
        }
        let too_much = |_| VectorError::TooMuch("points in one path");
        let path = Path::parse(data).map_err(too_much)?;
        let Some(bounds) = path.bounds() else {
            return Ok(None);
        };
        let mut size = [bounds.width, bounds.height];
        let mut corner = [bounds.x, bounds.y];
        if square {
            // A round gradient is as wide as it is high only in a square.
            let side = size[0].max(size[1]).max(0.01);
            corner = [0, 1].map(|axis| corner[axis] - (side - size[axis]) / 2.0);
            size = [side, side];
        }
        let moved = Affine::translate(-corner[0], -corner[1]);
        let data = written(&path, &moved);
        let kind = NodeKind::Path {
            data,
            view: None,
            rule,
        };
        let node = self.node(kind, name)?;
        Ok(Some(node.at(corner[0], corner[1], size[0], size[1])))
    }

    /// The path of a mask.
    pub fn outline(&mut self, path: &Value, clock: &Clock) -> Made<Option<Node>> {
        let shape = serde_json::json!({ "ty": "sh", "ks": path });
        let Some(drawn) = self.drawn(&shape, clock, &Affine::IDENTITY)? else {
            return Ok(None);
        };
        if drawn.moves {
            self.notes
                .add("Paths that change their form keep their first one.");
        }
        self.path(&drawn.data, FillRule::NonZero, false, "")
    }

    /// The nodes of a list of shapes, from the bottom to the top. `trim` is from a group around.
    pub fn shapes(
        &mut self,
        items: &[Value],
        clock: &Clock,
        deep: usize,
        trim: Option<&Value>,
    ) -> Made<Vec<Node>> {
        if deep > MAX_GROUPS {
            return Err(VectorError::TooMuch("groups inside of each other"));
        }
        let shown = |item: &&Value| item["hd"] != Value::Bool(true);
        let items: Vec<&Value> = items.iter().filter(shown).collect();
        let own = items.iter().find(|item| text(item, "ty") == "tm").copied();
        let trim = own.or(trim);
        let mut nodes = Vec::new();
        let mut skip = None;
        for (at, item) in items.iter().enumerate() {
            self.step()?;
            let kind = text(item, "ty");
            match kind {
                "gr" => {
                    let inside = item["it"].as_array();
                    let inside = inside.map_or(&[][..], Vec::as_slice);
                    if has_style(inside) {
                        nodes.extend(self.inner(item, inside, clock, deep, trim)?);
                    }
                }
                "fl" | "gf" | "st" | "gs" if skip != Some(at) => {
                    let before: Vec<Value> =
                        items[..at].iter().map(|item| (*item).clone()).collect();
                    // The style right after paints the same shapes, under this one.
                    let stroke = matches!(kind, "st" | "gs");
                    let next = items
                        .get(at + 1)
                        .filter(|next| stroke && matches!(text(next, "ty"), "fl" | "gf"));
                    skip = next.map(|_| at + 1);
                    let (fill, line) = match (stroke, next) {
                        (true, next) => (next.copied(), Some(*item)),
                        (false, _) => (Some(*item), None),
                    };
                    nodes.extend(self.painted(&before, fill, line, trim, clock)?);
                }
                "mm" => self
                    .notes
                    .add("Shapes that are merged are drawn one over the other."),
                "rp" => self.notes.add("Shapes that are repeated are drawn once."),
                "rd" => self
                    .notes
                    .add("Corners that are rounded afterwards stay sharp."),
                "zz" | "op" | "pb" | "tw" => {
                    self.notes
                        .add("Shapes that are bent afterwards keep their form.");
                }
                _ => {}
            }
        }
        nodes.reverse();
        Ok(nodes)
    }

    /// The nodes of a group, from the top to the bottom.
    fn inner(
        &mut self,
        group: &Value,
        items: &[Value],
        clock: &Clock,
        deep: usize,
        trim: Option<&Value>,
    ) -> Made<Vec<Node>> {
        let mut nodes = self.shapes(items, clock, deep + 1, trim)?;
        if nodes.is_empty() {
            return Ok(nodes);
        }
        let name = text(group, "nm");
        let place = items.iter().find(|item| text(item, "ty") == "tr");
        let still = match place {
            None => true,
            Some(place) => {
                let zero: &[f64] = &[0.0, 0.0];
                let names = [
                    ("p", zero),
                    ("a", zero),
                    ("s", &[100.0, 100.0]),
                    ("r", &[0.0]),
                    ("o", &[100.0]),
                    ("sk", &[0.0]),
                ];
                let ([p, a, s, r, o, sk], moves) = self.values(place, names, clock)?;
                let same = p == a && s[0] == 100.0 && s[1] == 100.0;
                !moves && same && r[0] == 0.0 && o[0] == 100.0 && sk[0] == 0.0
            }
        };
        if still {
            if let [only] = &mut nodes[..]
                && !name.is_empty()
            {
                only.name = name.chars().take(100).collect();
            }
            nodes.reverse();
            return Ok(nodes);
        }
        // Any size will do for a group; the anchor is given as a share of it.
        let mut around = self.group(nodes, [100.0, 100.0], name, false)?;
        let anchor = self.read(&place.map_or(&Value::Null, |place| place)["a"], &[0.0, 0.0])?;
        let far = anchor
            .first(clock)
            .iter()
            .fold(100.0_f64, |far, side| far.max(side.abs()));
        (around.width, around.height) = (Some(far), Some(far));
        if let Some(place) = place {
            self.transform(&mut around, place, clock, true)?;
        }
        Ok(vec![around])
    }

    /// One node for `shapes` with a fill, a stroke or both.
    fn painted(
        &mut self,
        shapes: &[Value],
        fill: Option<&Value>,
        line: Option<&Value>,
        trim: Option<&Value>,
        clock: &Clock,
    ) -> Made<Option<Node>> {
        let round = |style: Option<&Value>| {
            style.is_some_and(|style| {
                matches!(text(style, "ty"), "gf" | "gs") && number(&style["t"]) == Some(2.0)
            })
        };
        let square = round(fill) || round(line);
        let own: Vec<&Value> = shapes
            .iter()
            .filter(|shape| matches!(text(shape, "ty"), "sh" | "rc" | "el" | "sr"))
            .collect();
        let groups = shapes.iter().any(|shape| text(shape, "ty") == "gr");
        let name = own.first().map_or("", |shape| text(shape, "nm"));
        let single = match &own[..] {
            [only] if !groups && !square && trim.is_none() => self.simple(only, clock)?,
            _ => None,
        };
        let node = match single {
            Some(node) => Some(node),
            None => {
                let mut all = Vec::new();
                self.bare(shapes, clock, Affine::IDENTITY, 0, &mut all)?;
                if all.iter().any(|drawn| drawn.moves) {
                    self.notes
                        .add("Paths that change their form keep their first one.");
                }
                let data: String = all.into_iter().map(|drawn| drawn.data).collect();
                let even = fill.is_some_and(|fill| number(&fill["r"]) == Some(2.0));
                let rule = if even {
                    FillRule::EvenOdd
                } else {
                    FillRule::NonZero
                };
                self.path(&data, rule, square, name)?
            }
        };
        let Some(mut node) = node else {
            return Ok(None);
        };
        if let Some(style) = fill {
            node.fill = Some(self.paint(&node, style, P::FillColor, clock)?);
            if trim.is_some() {
                self.notes.add("A fill is not trimmed with its line.");
            }
        }
        if let Some(style) = line {
            node.stroke = Some(self.line(&node, style, trim, clock)?);
        }
        Ok(Some(node))
    }

    /// A rectangle or an ellipse as such, so that its size can move.
    fn simple(&mut self, shape: &Value, clock: &Clock) -> Made<Option<Node>> {
        let kind = match text(shape, "ty") {
            "rc" => NodeKind::Rectangle { corner_radius: 0.0 },
            "el" => NodeKind::Ellipse {},
            _ => return Ok(None),
        };
        let size = self.read(&shape["s"], &[0.0, 0.0])?;
        let middle = self.read(&shape["p"], &[0.0, 0.0])?;
        let corner = |parts: &[Vec<f64>]| {
            [0, 1].map(|axis| {
                (parts[0][axis] - parts[1][axis].abs() / 2.0).clamp(-100_000.0, 100_000.0)
            })
        };
        let side = |all: &[f64], axis: usize| all[axis].abs().min(100_000.0);
        let first = [middle.first(clock), size.first(clock)];
        let [x, y] = corner(&first);
        let (width, height) = (side(&first[1], 0), side(&first[1], 1));
        let mut node = self.node(kind, text(shape, "nm"))?.at(x, y, width, height);
        let keys = track(&[&middle, &size], clock, &|parts| KeyValue::Point {
            point: corner(parts),
        });
        self.keep(node.id, P::Position, keys)?;
        for (axis, property) in [P::Width, P::Height].into_iter().enumerate() {
            let keys = track(&[&size], clock, &|parts| {
                KeyValue::Number(side(&parts[0], axis))
            });
            self.keep(node.id, property, keys)?;
        }
        if matches!(node.kind, NodeKind::Rectangle { .. }) {
            let round = self.read(&shape["r"], &[0.0])?;
            let round = self.number(node.id, P::CornerRadius, &round, clock, 1.0)?;
            node.kind = NodeKind::Rectangle {
                corner_radius: round,
            };
        }
        Ok(Some(node))
    }

    fn paint(&mut self, node: &Node, style: &Value, property: P, clock: &Clock) -> Made<Paint> {
        let opacity = self.read(&style["o"], &[100.0])?;
        if matches!(text(style, "ty"), "gf" | "gs") {
            return self.gradient(node, style, &opacity, clock);
        }
        let color = self.read(&style["c"], &[0.0, 0.0, 0.0])?;
        let mixed = |parts: &[Vec<f64>]| shares(&parts[0], parts[1][0] / 100.0);
        let keys = track(&[&color, &opacity], clock, &|parts| KeyValue::Color {
            color: mixed(parts),
        });
        self.keep(node.id, property, keys)?;
        Ok(Paint::solid(mixed(&[
            color.first(clock),
            opacity.first(clock),
        ])))
    }

    fn gradient(
        &mut self,
        node: &Node,
        style: &Value,
        opacity: &Anim,
        clock: &Clock,
    ) -> Made<Paint> {
        let zero: &[f64] = &[0.0, 0.0];
        let ([from, to], moves) = self.values(style, [("s", zero), ("e", zero)], clock)?;
        let colors = self.read(&style["g"]["k"], &[])?;
        if moves || colors.moves() || opacity.moves() {
            self.notes
                .add("Gradients that change keep their first colours and places.");
        }
        let all = colors.first(clock);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = number(&style["g"]["p"]).unwrap_or(0.0).clamp(0.0, 1_000.0) as usize;
        let split = (count * 4).min(all.len());
        let (solid, clear) = all.split_at(split);
        // Opacity has stops of its own.
        let clear = clear.as_chunks::<2>().0;
        let seen = |at: f64| {
            let next = clear.partition_point(|stop| stop[0] <= at);
            match (
                next.checked_sub(1).and_then(|i| clear.get(i)),
                clear.get(next),
            ) {
                (Some(a), Some(b)) if b[0] > a[0] => {
                    a[1] + (b[1] - a[1]) * (at - a[0]) / (b[0] - a[0])
                }
                (Some(only), _) | (_, Some(only)) => only[1],
                _ => 1.0,
            }
        };
        let whole = opacity.first(clock)[0] / 100.0;
        let mut stops: Vec<Stop> = solid
            .as_chunks::<4>()
            .0
            .iter()
            .map(|stop| Stop {
                at: stop[0].clamp(0.0, 1.0),
                color: shares(&stop[1..], whole * seen(stop[0])),
            })
            .collect();
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        if stops.len() > MAX_STOPS {
            self.notes.add("Gradients with many colours have fewer.");
            stops.truncate(MAX_STOPS);
        }
        let Some((first, last)) = stops.first().copied().zip(stops.last().copied()) else {
            return Err(VectorError::NotReadable("a gradient has no colours"));
        };
        let size = [node.width, node.height].map(|side| side.unwrap_or(1.0).max(0.001));
        let share = |point: &[f64]| {
            [0, 1].map(|axis| {
                let corner = if axis == 0 { node.x } else { node.y };
                ((point[axis] - corner) / size[axis]).clamp(-10.0, 10.0)
            })
        };
        let (from_, to_) = (share(&from), share(&to));
        if stops.len() < 2 || from_ == to_ {
            return Ok(Paint::solid(if stops.len() < 2 {
                first.color
            } else {
                last.color
            }));
        }
        if number(&style["t"]) == Some(2.0) {
            let radius = (to[0] - from[0]).hypot(to[1] - from[1]) / size[0];
            let ([glow], _) = self.values(style, [("h", &[0.0])], clock)?;
            if glow[0] != 0.0 {
                self.notes
                    .add("Round gradients have their light in the middle.");
            }
            return Ok(Paint::Radial {
                center: from_,
                radius: radius.clamp(0.001, 10.0),
                stops,
            });
        }
        Ok(Paint::Linear {
            from: from_,
            to: to_,
            stops,
        })
    }

    fn line(
        &mut self,
        node: &Node,
        style: &Value,
        trim: Option<&Value>,
        clock: &Clock,
    ) -> Made<Outline> {
        let paint = self.paint(node, style, P::StrokeColor, clock)?;
        let mut line = Outline::new(reframe_core::color::Rgba::BLACK, 1.0);
        line.paint = paint;
        let width = self.read(&style["w"], &[1.0])?;
        line.width = self.number(node.id, P::StrokeWidth, &width, clock, 1.0)?;
        line.cap = match number(&style["lc"]) {
            Some(2.0) => Cap::Round,
            Some(3.0) => Cap::Square,
            _ => Cap::Butt,
        };
        line.join = match number(&style["lj"]) {
            Some(2.0) => Join::Round,
            Some(3.0) => Join::Bevel,
            _ => Join::Miter,
        };
        for part in style["d"].as_array().into_iter().flatten() {
            let value = self.read(&part["v"], &[0.0])?;
            if text(part, "n") == "o" {
                line.dash_offset = self.number(node.id, P::DashOffset, &value, clock, 1.0)?;
            } else if line.dash.len() < MAX_DASHES {
                if value.moves() {
                    self.notes
                        .add("Dashes that change keep their first length.");
                }
                line.dash.push(value.first(clock)[0].clamp(0.0, 100_000.0));
            }
        }
        if line.dash.iter().sum::<f64>() < 0.1 {
            line.dash.clear();
        }
        if let Some(trim) = trim {
            if number(&trim["m"]) == Some(2.0) {
                self.notes
                    .add("Lines that are drawn one after the other are drawn together.");
            }
            let (start, end) = (
                self.read(&trim["s"], &[0.0])?,
                self.read(&trim["e"], &[100.0])?,
            );
            // Files may name the end first.
            let turned =
                start.first(clock)[0] > end.first(clock)[0] && !start.moves() && !end.moves();
            let (start, end) = if turned { (end, start) } else { (start, end) };
            line.trim_start = self.number(node.id, P::TrimStart, &start, clock, 0.01)?;
            line.trim_end = self.number(node.id, P::TrimEnd, &end, clock, 0.01)?;
            let offset = self.read(&trim["o"], &[0.0])?;
            line.trim_offset = self.number(node.id, P::TrimOffset, &offset, clock, 1.0 / 360.0)?;
        }
        Ok(line)
    }
}

fn has_style(items: &[Value]) -> bool {
    items.iter().any(|item| {
        let inside = item["it"].as_array();
        matches!(text(item, "ty"), "fl" | "gf" | "st" | "gs")
            || inside.is_some_and(|inside| has_style(inside))
    })
}
