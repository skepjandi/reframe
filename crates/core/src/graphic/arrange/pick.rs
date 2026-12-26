//! What is under the pointer.

use super::{Area, Arranger, Spot, sub};
use crate::graphic::path::Path;
use crate::graphic::trace::{Line, flatten};
use crate::graphic::{FillRule, NodeKind};
use crate::project::Id;

impl Arranger<'_> {
    /// The topmost node directly in `group`, or in the graphic, that is within `reach` of a point.
    pub fn pick(&self, at: [f64; 2], group: Option<Id>, reach: f64) -> Option<Id> {
        let unseen = self.unseen();
        let hidden = |spot: &Spot<'_>| {
            let mut now = Some(spot);
            while let Some(spot) = now {
                if unseen.contains(&spot.node.id) {
                    return true;
                }
                now = spot.parent.and_then(|id| self.spot(id));
            }
            false
        };
        // What is empty inside is taken by its middle only when nothing else is there.
        [false, true].into_iter().find_map(|loose| {
            let mut above = self.spots.iter().rev();
            above.find_map(|spot| {
                if spot.locked || hidden(spot) {
                    return None;
                }
                let hit = match (&spot.node.kind, self.combined_around(spot, group)) {
                    // It is seen as what it is a part of.
                    (_, Around::Closed) => false,
                    (NodeKind::Group { combine, .. }, _) => {
                        combine.is_some() && self.on_combined(spot, at, reach, loose)
                    }
                    // Inside of an opened one nothing else shows where they are.
                    (_, Around::Open) => touches(spot, at, reach, true),
                    (_, Around::None) => touches(spot, at, reach, loose),
                };
                hit.then(|| self.member(spot, group)).flatten()
            })
        })
    }

    /// Whether it is in a group that makes one shape of it, and that group is being worked in.
    fn combined_around(&self, spot: &Spot<'_>, group: Option<Id>) -> Around {
        let mut around = Around::None;
        let mut now = spot.parent.and_then(|id| self.spot(id));
        while let Some(above) = now {
            if Some(above.node.id) == group {
                // It and everything around it is open.
                return match (&around, self.any_combined(above)) {
                    (Around::None, true) => Around::Open,
                    _ => around,
                };
            }
            if above.node.combined().is_some() {
                around = Around::Closed;
            }
            now = above.parent.and_then(|id| self.spot(id));
        }
        around
    }

    fn any_combined(&self, spot: &Spot<'_>) -> bool {
        let above = spot.parent.and_then(|id| self.spot(id));
        spot.node.combined().is_some() || above.is_some_and(|spot| self.any_combined(spot))
    }

    fn on_combined(&self, spot: &Spot<'_>, at: [f64; 2], reach: f64, loose: bool) -> bool {
        let map = spot.to_graphic;
        let scale = (map.a * map.d - map.b * map.c).abs().sqrt();
        let line = spot
            .node
            .line_reach(spot.node.stroke.as_ref().map_or(0.0, |s| s.width))
            * scale;
        let area = self.area_of(spot.node.id, (reach / 4.0).max(0.1));
        let lines: Vec<Line> = area
            .unwrap_or_default()
            .into_iter()
            .map(Line::closed)
            .collect();
        let filled = spot.node.all_fills().next().is_some() || loose;
        (filled && inside(&lines, at, FillRule::NonZero))
            || lines.iter().any(|own| distance(own, at) <= reach + line)
    }

    /// The node directly in `group` that this one is, or is in.
    fn member(&self, spot: &Spot<'_>, group: Option<Id>) -> Option<Id> {
        let mut now = spot;
        while now.parent != group {
            now = self.spot(now.parent?)?;
        }
        Some(now.node.id)
    }

    /// The nodes directly in `group` that lie in or reach into an area.
    pub fn pick_area(&self, area: Area, group: Option<Id>) -> Vec<Id> {
        let meets = |spot: &&Spot<'_>| {
            let own = spot.area();
            spot.parent == group
                && !spot.locked
                && (0..2).all(|i| own.from[i] <= area.to[i] && own.to[i] >= area.from[i])
        };
        self.spots
            .iter()
            .filter(meets)
            .map(|spot| spot.node.id)
            .collect()
    }
}

/// How a node is in a combined group.
enum Around {
    None,
    /// The group is being worked in.
    Open,
    Closed,
}

fn touches(spot: &Spot<'_>, at: [f64; 2], reach: f64, loose: bool) -> bool {
    let Some(back) = spot.to_graphic.inverse() else {
        return false;
    };
    let p = back.apply(at);
    let map = spot.to_graphic;
    let scale = (map.a * map.d - map.b * map.c).abs().sqrt();
    let line = spot
        .node
        .line_reach(spot.node.stroke.as_ref().map_or(0.0, |s| s.width));
    let reach = reach / scale.max(1e-9) + line;
    let [w, h] = spot.size;
    let near = (-reach..=w + reach).contains(&p[0]) && (-reach..=h + reach).contains(&p[1]);
    if !near {
        return false;
    }
    let filled = spot.node.all_fills().next().is_some() || loose;
    match &spot.node.kind {
        // Through it to what it marks, and through the snow to what is behind.
        NodeKind::Mark(_) => false,
        NodeKind::Particles(_) => loose,
        // Where something is painted.
        NodeKind::Painting { strokes } => {
            loose || strokes.iter().any(|own| own.touches(p, spot.size, reach))
        }
        NodeKind::Rectangle { .. } => {
            let deep = p[0].min(p[1]).min(w - p[0]).min(h - p[1]);
            filled || deep <= reach
        }
        NodeKind::Ellipse {} => {
            let from = [(p[0] - w / 2.0) / (w / 2.0), (p[1] - h / 2.0) / (h / 2.0)];
            let away = from[0].hypot(from[1]);
            let edge = reach / (w.min(h) / 2.0).max(1e-9);
            away <= 1.0 + edge && (filled || away >= 1.0 - edge)
        }
        NodeKind::Path { data, view, rule } => {
            let Ok(path) = Path::parse(data) else {
                return false;
            };
            let by = view.map_or([1.0, 1.0], |[vw, vh]| [w / vw, h / vh]);
            let mut lines = flatten(path.segments().iter().copied());
            for point in lines.iter_mut().flat_map(|line| &mut line.points) {
                *point = [point[0] * by[0], point[1] * by[1]];
            }
            lines.iter().any(|line| distance(line, p) <= reach)
                || (spot.node.fill.is_some() && inside(&lines, p, *rule))
                || (loose && spot.node.fill.is_none())
        }
        _ => true,
    }
}

fn sides(line: &Line) -> impl Iterator<Item = ([f64; 2], [f64; 2])> {
    let count = line.points.len();
    let sides = if line.closed { count } else { count - 1 };
    (0..sides).map(move |i| (line.points[i], line.points[(i + 1) % count]))
}

fn distance(line: &Line, p: [f64; 2]) -> f64 {
    let to = |(a, b): ([f64; 2], [f64; 2])| {
        let (along, from) = (sub(b, a), sub(p, a));
        let whole = along[0] * along[0] + along[1] * along[1];
        let part = match whole > 0.0 {
            true => ((from[0] * along[0] + from[1] * along[1]) / whole).clamp(0.0, 1.0),
            false => 0.0,
        };
        (from[0] - along[0] * part).hypot(from[1] - along[1] * part)
    };
    sides(line).map(to).fold(f64::INFINITY, f64::min)
}

/// Every line counts as closed, as when it is filled.
fn inside(lines: &[Line], p: [f64; 2], rule: FillRule) -> bool {
    let (mut turns, mut crossed) = (0_i32, 0_u32);
    for line in lines {
        let count = line.points.len();
        for i in 0..count {
            let (a, b) = (line.points[i], line.points[(i + 1) % count]);
            if (a[1] <= p[1]) == (b[1] <= p[1]) {
                continue;
            }
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if x > p[0] {
                crossed += 1;
                turns += if b[1] > a[1] { 1 } else { -1 };
            }
        }
    }
    match rule {
        FillRule::NonZero => turns != 0,
        FillRule::EvenOdd => crossed % 2 == 1,
    }
}
