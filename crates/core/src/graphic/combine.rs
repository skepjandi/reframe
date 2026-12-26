//! Several shapes as one: united, cut out of each other, where they meet, or where they do not.
//!
//! The shapes stay as they are in the group; what they come to is worked out when it is drawn or
//! touched. Curves are short straight pieces then, too short to be seen.

use i_overlay::core::fill_rule::FillRule as Rule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;
use serde::{Deserialize, Serialize};

use super::layout::{Moment, Placed};
use super::path::{MAX_COORD, Point, Seg};
use super::points::{Anchor, Contour, Points};
use super::{FillRule, NodeKind, NodeProperty, Place};
use crate::text::TextContent;

/// Points of all shapes together. Beyond that curves get coarser.
const MOST: usize = 60_000;
/// Pieces of one curve.
const PIECES: f64 = 256.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// Everything that is in one of them.
    Unite,
    /// The lowest without those above it.
    Subtract,
    /// Only what is in all of them.
    Intersect,
    /// What is in one of them and not in the next.
    Exclude,
}

impl Combine {
    pub const ALL: [Combine; 4] = [
        Combine::Unite,
        Combine::Subtract,
        Combine::Intersect,
        Combine::Exclude,
    ];

    /// As in a project file.
    pub fn name(self) -> &'static str {
        match self {
            Combine::Unite => "unite",
            Combine::Subtract => "subtract",
            Combine::Intersect => "intersect",
            Combine::Exclude => "exclude",
        }
    }

    pub fn from_name(name: &str) -> Option<Combine> {
        Combine::ALL.into_iter().find(|how| how.name() == name)
    }
}

/// Closed lines around an area. Those around a hole go the other way round.
pub type Area = Vec<Vec<Point>>;

/// The outline of a text in its box as SVG path data, from its letters' scale, the width at which its
/// lines break, the size of its box, and where in that it stands.
pub type Letters<'a> = &'a dyn Fn(&TextContent, f64, f64, [f64; 2], Place) -> Option<String>;

fn length(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// As straight pieces, none of them further than `within` from the curve.
fn straight(points: &Points, within: f64) -> Area {
    let line = |contour: &Contour| {
        let count = contour.anchors.len();
        let mut line = Vec::with_capacity(count);
        for (i, a) in contour.anchors.iter().enumerate() {
            line.push(a.at);
            let b = &contour.anchors[(i + 1) % count];
            let last = i + 1 == count;
            if (last && !contour.closed) || (a.after.is_none() && b.before.is_none()) {
                continue;
            }
            let (c, d) = (a.after.unwrap_or(a.at), b.before.unwrap_or(b.at));
            let bent = |p: Point, q: Point, r: Point| {
                let off = [0, 1].map(|i| p[i] - 2.0 * q[i] + r[i]);
                off[0].hypot(off[1])
            };
            let most = bent(a.at, c, d).max(bent(c, d, b.at));
            let pieces = (0.75 * most / within).sqrt().ceil().clamp(1.0, PIECES);
            for piece in 1..pieces as u32 {
                let t = f64::from(piece) / pieces;
                line.push(super::path::cubic_at(a.at, c, d, b.at, t));
            }
        }
        line.retain(|p| p.iter().all(|v| v.is_finite()));
        for v in line.iter_mut().flatten() {
            *v = v.clamp(-MAX_COORD, MAX_COORD);
        }
        line
    };
    let lines = points.contours.iter().map(line);
    lines.filter(|line| line.len() > 2).collect()
}

/// The area that a path fills, without lines that cross each other.
pub fn filled(points: &Points, rule: FillRule, within: f64) -> Area {
    let within = within.max(1e-6);
    let mut lines = straight(points, within);
    let mut coarser = within;
    while lines.iter().map(Vec::len).sum::<usize>() > MOST && coarser < 1e6 {
        coarser *= 4.0;
        lines = straight(points, coarser);
    }
    let rule = match rule {
        FillRule::NonZero => Rule::NonZero,
        FillRule::EvenOdd => Rule::EvenOdd,
    };
    let shapes = lines.simplify_shape(rule);
    shapes.into_iter().flatten().collect()
}

/// What several areas come to, from the lowest to the topmost.
pub fn merged(areas: Vec<Area>, how: Combine) -> Area {
    let mut areas = areas.into_iter();
    let Some(first) = areas.next() else {
        return Area::new();
    };
    let rule = match how {
        Combine::Unite => OverlayRule::Union,
        Combine::Subtract => OverlayRule::Difference,
        Combine::Intersect => OverlayRule::Intersect,
        Combine::Exclude => OverlayRule::Xor,
    };
    if matches!(how, Combine::Unite | Combine::Subtract) {
        // All of the others at once: they are united either way.
        let others: Area = areas.flatten().collect();
        return overlay(first, others, rule);
    }
    areas.fold(first, |area, next| overlay(area, next, rule))
}

fn overlay(a: Area, b: Area, rule: OverlayRule) -> Area {
    match (a.is_empty(), b.is_empty(), rule) {
        (_, true, OverlayRule::Intersect) | (true, _, OverlayRule::Intersect) => Area::new(),
        (true, _, OverlayRule::Difference) => Area::new(),
        (_, true, _) => a,
        // Not joined with each other yet.
        (true, false, _) => {
            let shapes = b.simplify_shape(Rule::NonZero);
            shapes.into_iter().flatten().collect()
        }
        _ => {
            let shapes = a.overlay(&b, rule, Rule::NonZero);
            shapes.into_iter().flatten().collect()
        }
    }
}

/// The area of a node in its own box: of a shape, a text, or a group and what is in it. Empty for all
/// else.
pub fn area(placed: &Placed<'_>, moment: Moment<'_>, letters: Letters<'_>, within: f64) -> Area {
    let node = placed.node;
    match &node.kind {
        NodeKind::Group { combine, .. } => {
            let parts = placed.children.iter().map(|child| {
                let map = child.local;
                let scale = (map.a * map.d - map.b * map.c).abs().sqrt().max(1e-9);
                let own = area(child, moment, letters, within / scale);
                let put = |line: Vec<Point>| line.into_iter().map(|p| map.apply(p)).collect();
                let mut own: Area = own.into_iter().map(put).collect();
                if map.a * map.d < map.b * map.c {
                    // Mirrored: holes and what is around them still go different ways.
                    own.iter_mut().for_each(|line| line.reverse());
                }
                own
            });
            merged(parts.collect(), combine.unwrap_or(Combine::Unite))
        }
        NodeKind::Text {
            content, vertical, ..
        } => {
            let data = letters(
                content,
                placed.text_scale,
                placed.wrap,
                placed.size,
                *vertical,
            );
            let path = data.and_then(|data| super::path::Path::parse(&data).ok());
            path.map_or_else(Area::new, |path| {
                filled(&Points::of(&path), FillRule::NonZero, within)
            })
        }
        _ => {
            let radius = moment.number(node, NodeProperty::CornerRadius);
            let points = Points::of_node(node, placed.size, radius.unwrap_or(0.0));
            let rule = match &node.kind {
                NodeKind::Path { rule, .. } => *rule,
                _ => FillRule::NonZero,
            };
            points.map_or_else(Area::new, |points| filled(&points, rule, within))
        }
    }
}

/// The area as a path to be drawn.
pub fn outline(area: &Area) -> impl Iterator<Item = Seg> {
    area.iter().flat_map(|line| {
        let steps = line.iter().enumerate().map(|(i, p)| match i {
            0 => Seg::MoveTo(*p),
            _ => Seg::LineTo(*p),
        });
        steps.chain([Seg::Close])
    })
}

/// The area as a path to be changed by hand: with curves again where there were some, nowhere further off
/// than `within`.
pub fn path(area: &Area, within: f64) -> Points {
    let line = |line: &Vec<Point>| {
        let mut anchors: Vec<Anchor> = line.iter().map(|p| Anchor::corner(*p)).collect();
        anchors.dedup_by(|a, b| length(a.at, b.at) < 1e-6);
        Contour {
            anchors,
            closed: true,
        }
    };
    let mut points = Points {
        contours: area.iter().map(line).collect(),
    };
    points.contours.retain(|line| line.anchors.len() > 2);
    points.simplify(within);
    points
}
