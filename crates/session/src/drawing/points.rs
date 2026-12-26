//! Working on the points of one path. A shape shows its points as well; it becomes a path when one of
//! them is changed, and stays what it is until then.

use reframe_core::graphic::arrange::{Area, Arranger, Guide};
use reframe_core::graphic::path::Path;
use reframe_core::graphic::points::{Anchor, Kind, Near, Points, Side, Which};
use reframe_core::graphic::{NodeKind, Paint};
use reframe_core::{Id, Operation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::make::PenPoint;
use super::{Way, scale_of};
use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

/// Lines at multiples of this many degrees with `uniform`.
const TURN: f64 = 45.0;

/// The path whose points are worked on.
#[derive(Debug, Clone)]
pub(super) struct Open {
    pub(super) node: Id,
    chosen: Vec<Which>,
}

/// What is taken hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Points,
    /// `None` pulls both handles out of a corner.
    Handle(Option<Side>),
}

/// The points of a path, in canvas pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PointsJson {
    pub node: u64,
    /// The whole line as SVG path data.
    pub outline: String,
    /// `[x, y, kind, chosen]`: 0 for a corner, 1 smooth, 2 symmetric; 1 when it is chosen.
    pub dots: Vec<[f64; 4]>,
    /// Of the chosen points.
    pub arms: Vec<ArmJson>,
    /// What all chosen ones are, or empty.
    pub kind: String,
    pub chosen: usize,
    /// It is a shape that becomes a path when it is changed.
    pub is_shape: bool,
    /// Two ends are chosen.
    pub can_join: bool,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmJson {
    /// `before` or `after`.
    pub side: String,
    pub from: [f64; 2],
    pub at: [f64; 2],
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Corner => "corner",
        Kind::Smooth => "smooth",
        Kind::Symmetric => "symmetric",
    }
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn far(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The nearest direction in steps, as long as it goes along that.
fn straightened(by: [f64; 2]) -> [f64; 2] {
    let turn = (by[1].atan2(by[0]).to_degrees() / TURN).round() * TURN;
    let along = [turn.to_radians().cos(), turn.to_radians().sin()];
    let length = by[0] * along[0] + by[1] * along[1];
    along.map(|v| v * length)
}

fn nothing_open() -> AppError {
    AppError::state("open the points of a path first")
}

fn none_chosen() -> AppError {
    AppError::state("choose a point first")
}

/// One step of dragging points or a handle, from the start of it. In units of the graphic.
pub(super) fn drag(
    arranger: &mut Arranger<'_>,
    open: &Open,
    hold: Hold,
    [from, to]: [[f64; 2]; 2],
    way: Way,
) -> (Vec<Operation>, Vec<Guide>) {
    let Some(mut points) = arranger.points(open.node) else {
        return (Vec::new(), Vec::new());
    };
    let Some(first) = open.chosen.first().copied() else {
        return (Vec::new(), Vec::new());
    };
    let others = points
        .all()
        .filter(|(which, _)| !open.chosen.contains(which));
    let others: Vec<[f64; 2]> = others.map(|(_, anchor)| anchor.at).collect();
    for (axis, lines) in arranger.ruled.lines.iter_mut().enumerate() {
        lines.extend(others.iter().map(|at| at[axis]));
    }
    let snap = |at: [f64; 2]| {
        let area = Area { from: at, to: at };
        let one = [[true, false, false]; 2];
        match way.uniform {
            true => ([0.0; 2], Vec::new()),
            false => arranger.snap(area, one, &[open.node], way.snap),
        }
    };
    let mut by = sub(to, from);
    let guides = match hold {
        Hold::Points => {
            if way.uniform {
                by = straightened(by);
            }
            // The one that was taken hold of catches.
            let held = open.chosen.iter().filter_map(|which| points.get(*which));
            let held = held.min_by(|a, b| far(a.at, from).total_cmp(&far(b.at, from)));
            let at = held.map_or(from, |anchor| anchor.at);
            let (more, guides) = snap([at[0] + by[0], at[1] + by[1]]);
            points.move_by(&open.chosen, [by[0] + more[0], by[1] + more[1]]);
            guides
        }
        Hold::Handle(side) => {
            // Several can show handles; it is the nearest that is held.
            let which = side.and_then(|side| {
                let arms = open
                    .chosen
                    .iter()
                    .filter_map(|which| Some((*which, points.get(*which)?.handle(side)?)));
                let near = arms.min_by(|a, b| far(a.1, from).total_cmp(&far(b.1, from)));
                near.map(|(which, _)| which)
            });
            let which = which.unwrap_or(first);
            let Some(anchor) = points.get_mut(which) else {
                return (Vec::new(), Vec::new());
            };
            let at = anchor.at;
            let start = side.and_then(|side| anchor.handle(side)).unwrap_or(at);
            let mut arm = sub([start[0] + by[0], start[1] + by[1]], at);
            if way.uniform {
                arm = straightened(arm);
            }
            let (more, guides) = snap([at[0] + arm[0], at[1] + arm[1]]);
            let arm = [arm[0] + more[0], arm[1] + more[1]];
            let end = [at[0] + arm[0], at[1] + arm[1]];
            match side {
                Some(side) => anchor.pull(side, end, way.centered),
                None => {
                    anchor.after = Some(end);
                    anchor.before = Some(sub(at, arm));
                }
            }
            guides
        }
    };
    (arranger.reshape(open.node, &points, Map::new()), guides)
}

impl EditorState {
    fn opened_points(&self) -> Result<(Open, Points)> {
        let open = self.drawing.points.clone().ok_or_else(nothing_open)?;
        let points = self.arranger(|arranger, _| arranger.points(open.node))?;
        Ok((open, points.ok_or_else(nothing_open)?))
    }

    /// Shows the points of a path or a shape, the selected one without `node`.
    pub fn open_points(&mut self, node: Option<Id>) -> Result<Outcome> {
        let node = match (node, self.drawing.nodes.as_slice()) {
            (Some(node), _) => node,
            (None, [node]) => *node,
            _ => return Err(AppError::state("select one path or shape first")),
        };
        let known = self.arranger(|arranger, _| {
            let locked = arranger.spot(node).is_some_and(|spot| spot.locked);
            arranger.points(node).map(|_| locked)
        })?;
        match known {
            None => return Err(AppError::state("only a path or a shape has points")),
            Some(true) => return Err(AppError::state("it is locked")),
            Some(false) => {}
        }
        self.take(vec![node], false);
        self.drawing.points = Some(Open {
            node,
            chosen: Vec::new(),
        });
        self.redraw_handles();
        Ok(Outcome::none())
    }

    pub fn close_points(&mut self) {
        self.end_drag();
        self.drawing.points = None;
        self.redraw_handles();
    }

    fn choose(&mut self, which: Vec<Which>, add: bool) {
        if let Some(open) = &mut self.drawing.points {
            if !add {
                open.chosen = which;
            } else {
                for one in which {
                    match open.chosen.iter().position(|known| *known == one) {
                        Some(index) => drop(open.chosen.remove(index)),
                        None => open.chosen.push(one),
                    }
                }
            }
            self.redraw_handles();
        }
    }

    /// Chooses the point under the pointer, given in canvas pixels. Says what is there: a `handle` with
    /// its `side`, a `point`, the `line`, or nothing.
    pub fn pick_point(&mut self, at: [f64; 2], reach: f64, add: bool) -> Result<Outcome> {
        let (open, points) = self.opened_points()?;
        let (at, reach) = self.in_graphic(at, reach)?;
        let sides = [Side::Before, Side::After];
        let arms = open.chosen.iter().filter_map(|which| points.get(*which));
        let arms = arms.flat_map(|anchor| {
            sides.map(|side| anchor.handle(side).map(|end| (side, far(end, at))))
        });
        let arm = arms.flatten().filter(|(_, off)| *off <= reach);
        let arm = arm.min_by(|a, b| a.1.total_cmp(&b.1));
        let dot = points
            .all()
            .map(|(which, anchor)| (which, far(anchor.at, at)));
        let dot = dot.filter(|(_, off)| *off <= reach);
        let dot = dot.min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((side, off)) = arm.filter(|_| !add)
            && dot.is_none_or(|(_, near)| off < near)
        {
            let side = if side == Side::Before {
                "before"
            } else {
                "after"
            };
            return Ok(Outcome::data(json!({ "found": "handle", "side": side })));
        }
        if let Some((which, _)) = dot {
            // Several are dragged by one of them.
            if add || !open.chosen.contains(&which) {
                self.choose(vec![which], add);
            }
            return Ok(Outcome::data(json!({ "found": "point" })));
        }
        if !add {
            self.choose(Vec::new(), false);
        }
        let on = points
            .nearest(at)
            .is_some_and(|near| near.distance <= reach);
        let found = if on { json!("line") } else { Value::Null };
        Ok(Outcome::data(json!({ "found": found })))
    }

    pub fn pick_points(&mut self, from: [f64; 2], to: [f64; 2], add: bool) -> Result<Outcome> {
        let (open, points) = self.opened_points()?;
        let inside = self.arranger(|_, map| {
            let within = |p: [f64; 2]| {
                (0..2).all(|i| p[i] >= from[i].min(to[i]) && p[i] <= from[i].max(to[i]))
            };
            let all = points.all();
            let all = all.filter(|(_, anchor)| within(map.apply(anchor.at)));
            all.map(|(which, _)| which).collect::<Vec<_>>()
        })?;
        let fresh = |which: &Which| !add || !open.chosen.contains(which);
        self.choose(inside.into_iter().filter(fresh).collect(), add);
        Ok(Outcome::none())
    }

    pub(super) fn choose_every_point(&mut self) -> Result<Outcome> {
        let (_, points) = self.opened_points()?;
        self.choose(points.all().map(|(which, _)| which).collect(), false);
        Ok(Outcome::none())
    }

    pub(super) fn step_point(&mut self, back: bool) -> Result<Outcome> {
        let (open, points) = self.opened_points()?;
        let all: Vec<Which> = points.all().map(|(which, _)| which).collect();
        let now = open.chosen.last();
        let now = now.and_then(|which| all.iter().position(|other| other == which));
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => all.len() - 1,
            (Some(now), false) => (now + 1) % all.len(),
            (Some(now), true) => (now + all.len() - 1) % all.len(),
        };
        self.choose(vec![all[next]], false);
        Ok(Outcome::none())
    }

    /// Whether there is something chosen, which `leave_group` lets go of first.
    pub(super) fn leave_points(&mut self) {
        let chosen = self.drawing.points.as_ref();
        match chosen.is_some_and(|open| !open.chosen.is_empty()) {
            true => self.choose(Vec::new(), false),
            false => self.close_points(),
        }
    }

    fn in_graphic(&self, at: [f64; 2], reach: f64) -> Result<([f64; 2], f64)> {
        let found = self.arranger(|_, map| {
            let back = map.inverse()?;
            Some((back.apply(at), reach / scale_of(map)))
        })?;
        found.ok_or_else(|| AppError::state("the graphic is too small to draw on"))
    }

    fn put_points(&mut self, node: Id, points: &Points) -> Result<Outcome> {
        if points.is_empty() {
            self.drawing.points = None;
            return self.arrange_nodes("delete");
        }
        if !points.fits() {
            return Err(AppError::invalid(
                "a path cannot have more points than this",
            ));
        }
        let ops = self.arranger(|arranger, _| arranger.reshape(node, points, Map::new()))?;
        self.batch(ops)
    }

    /// Puts a point on the line, under the pointer.
    pub fn add_point(&mut self, at: [f64; 2], reach: f64) -> Result<Outcome> {
        let (open, mut points) = self.opened_points()?;
        let (at, reach) = self.in_graphic(at, reach)?;
        let near = points.nearest(at).filter(|near| near.distance <= reach);
        let Some(Near { from, part, .. }) = near else {
            return Err(AppError::state("there is no line there"));
        };
        let made = points.insert(from, part);
        let done = self.put_points(open.node, &points)?;
        self.choose(made.into_iter().collect(), false);
        Ok(done)
    }

    pub(super) fn nudge_points(&mut self, by: [f64; 2]) -> Result<Outcome> {
        let (open, mut points) = self.opened_points()?;
        if open.chosen.is_empty() {
            return Err(none_chosen());
        }
        points.move_by(&open.chosen, by);
        self.put_points(open.node, &points)
    }

    /// Moves a handle of the chosen points by so many units of the graphic. A corner gets one.
    pub fn nudge_handle(&mut self, side: Side, by: [f64; 2]) -> Result<Outcome> {
        let (open, mut points) = self.opened_points()?;
        if open.chosen.is_empty() {
            return Err(none_chosen());
        }
        for which in &open.chosen {
            if let Some(anchor) = points.get_mut(*which) {
                let end = anchor.handle(side).unwrap_or(anchor.at);
                anchor.pull(side, [end[0] + by[0], end[1] + by[1]], false);
            }
        }
        self.put_points(open.node, &points)
    }

    /// Everything that is done to points with one press. `within` is how far `simplify` may go off the
    /// line, in canvas pixels.
    pub fn edit_points(&mut self, how: &str, within: Option<f64>) -> Result<Outcome> {
        let (open, mut points) = self.opened_points()?;
        let needs = !matches!(how, "simplify" | "reverse" | "close");
        if needs && open.chosen.is_empty() {
            return Err(none_chosen());
        }
        let mut lines: Vec<usize> = open.chosen.iter().map(|which| which[0]).collect();
        if lines.is_empty() {
            lines = (0..points.contours.len()).collect();
        }
        lines.sort_unstable();
        lines.dedup();
        let mut next = open.chosen.clone();
        match how {
            "corner" => points.set_kind(&open.chosen, Kind::Corner),
            "smooth" => points.set_kind(&open.chosen, Kind::Smooth),
            "symmetric" => points.set_kind(&open.chosen, Kind::Symmetric),
            "delete" => {
                points.remove(&open.chosen);
                next.clear();
            }
            "add" => {
                // In the middle of what follows each of them, from the last on so that places stay.
                let mut chosen = open.chosen.clone();
                chosen.sort_unstable();
                next.clear();
                for which in chosen.into_iter().rev() {
                    next.extend(points.insert(which, 0.5));
                }
                if next.is_empty() {
                    return Err(AppError::state("no line follows this point"));
                }
                next.truncate(1);
            }
            "cut" => {
                let ends = points.cut(open.chosen[0]);
                let ends = ends.ok_or_else(|| AppError::state("this is an end already"))?;
                next = ends[1..].to_vec();
            }
            "join" => {
                let [a, b] = open.chosen[..] else {
                    return Err(AppError::state("choose two ends first"));
                };
                if !points.join(a, b) {
                    return Err(AppError::state("choose two ends first"));
                }
                next.clear();
            }
            "close" => {
                let open_ones = lines.iter().filter(|line| !points.contours[**line].closed);
                let open_ones: Vec<usize> = open_ones.copied().collect();
                if open_ones.is_empty() {
                    return Err(AppError::state("the line is closed already"));
                }
                for line in open_ones {
                    let last = points.contours[line].anchors.len() - 1;
                    points.join([line, 0], [line, last]);
                }
                next.clear();
            }
            "reverse" => {
                lines.iter().for_each(|line| points.reverse(*line));
                next.clear();
            }
            "simplify" => {
                let (_, within) = self.in_graphic([0.0; 2], within.unwrap_or(1.0))?;
                let before = points.len();
                points.simplify(within.clamp(0.001, 1000.0));
                if points.len() == before {
                    return Err(AppError::state("it has no points to spare"));
                }
                next.clear();
            }
            other => {
                return Err(AppError::invalid(format!(
                    "no way to change points: {other:?}"
                )));
            }
        }
        let done = self.put_points(open.node, &points)?;
        self.choose(next, false);
        Ok(done)
    }

    /// Where the pen goes on: an end of the selected path near the pointer.
    pub fn pen_end(&self, at: [f64; 2], reach: f64) -> Result<Outcome> {
        let none = Outcome::data(json!({ "end": null }));
        let [node] = self.drawing.nodes[..] else {
            return Ok(none);
        };
        if self.drawing.clip.is_none() {
            return Ok(none);
        }
        let (near, reach) = self.in_graphic(at, reach)?;
        let found = self.arranger(|arranger, map| {
            let points = arranger.points(node)?;
            let end = points.end_near(near, reach)?;
            Some((end, map.apply(points.get(end)?.at)))
        })?;
        Ok(found.map_or(none, |(end, at)| {
            Outcome::data(json!({ "end": end, "at": at }))
        }))
    }

    /// Goes on with the selected path from one of its ends. The first of `pen` is that end.
    pub fn extend_path(&mut self, from: Which, pen: &[PenPoint], closed: bool) -> Result<Outcome> {
        let [node] = self.drawing.nodes[..] else {
            return Err(AppError::state("select one path or shape first"));
        };
        let found =
            self.arranger(|arranger, map| Some((arranger.points(node)?, map.inverse()?)))?;
        let (mut points, back) = found.ok_or_else(nothing_open)?;
        let line = points.contours.get(from[0]);
        let last = line.map_or(0, |line| line.anchors.len().saturating_sub(1));
        let is_end = line.is_some_and(|line| !line.closed && (from[1] == 0 || from[1] == last));
        let Some((start, rest)) = pen.split_first().filter(|_| is_end) else {
            return Err(AppError::state("a path goes on from one of its ends"));
        };
        if from[1] == 0 {
            points.reverse(from[0]);
        }
        let line = &mut points.contours[from[0]];
        if let Some(end) = line.anchors.last_mut() {
            end.after = start.after.map(|p| back.apply(p));
        }
        line.anchors.extend(rest.iter().map(|point| Anchor {
            at: back.apply(point.at),
            before: point.before.map(|p| back.apply(p)),
            after: point.after.map(|p| back.apply(p)),
        }));
        if closed {
            let last = line.anchors.len() - 1;
            points.join([from[0], 0], [from[0], last]);
        } else if let Some(end) = line.anchors.last_mut() {
            end.after = None;
        }
        self.put_points(node, &points)
    }

    /// Makes the selected shapes and texts paths. The words of a text can not be typed any more.
    pub fn to_path(&mut self) -> Result<Outcome> {
        let nodes = self.drawing.nodes.clone();
        let made = self.arranger(|arranger, _| {
            let mut ops = Vec::new();
            for id in nodes {
                let Some(spot) = arranger.spot(id) else {
                    continue;
                };
                let mut more = Map::new();
                let points = match &spot.node.kind {
                    NodeKind::Path { .. } => continue,
                    NodeKind::Text {
                        content, vertical, ..
                    } => {
                        let (scale, wrap) = (spot.text_scale, spot.wrap);
                        let size = spot.size;
                        let data =
                            reframe_render::text_outline(content, scale, wrap, size, *vertical);
                        let data = data.ok_or_else(|| {
                            AppError::state(
                                "only text in one colour, without outline, shadow, box or emoji, can become a path",
                            )
                        })?;
                        let fill = content.fill.clone();
                        let fill = fill.unwrap_or_else(|| Paint::solid(content.color));
                        more.insert("fill".to_owned(), json!(fill));
                        let path = Path::parse(&data).map_err(|_| {
                            AppError::invalid("this text is too long to become a path")
                        })?;
                        let own = Points::of(&path);
                        Some(own.mapped(|p| spot.to_graphic.apply(p)))
                    }
                    _ => arranger.points(id),
                };
                let points = points.ok_or_else(|| {
                    AppError::state("only shapes and texts can become a path")
                })?;
                if !points.fits() {
                    return Err(AppError::invalid("this text is too long to become a path"));
                }
                ops.extend(arranger.reshape(id, &points, more));
            }
            Ok(ops)
        })??;
        if made.is_empty() {
            return Err(AppError::state("select a shape or a text first"));
        }
        self.batch(made)
    }

    /// Gives a node the outline in `data`, whose coordinates begin at the corner of its box.
    pub fn set_path(&mut self, clip: Id, node: Id, data: &str) -> Result<Outcome> {
        let path = Path::parse(data).map_err(|error| AppError::invalid(error.to_string()))?;
        let ops = self.with_arranger(self.project(), clip, |arranger, _| {
            let spot = arranger.spot(node)?;
            arranger.points(node)?;
            let points = Points::of(&path).mapped(|p| spot.to_graphic.apply(p));
            (!points.is_empty() && points.fits())
                .then(|| arranger.reshape(node, &points, Map::new()))
        })?;
        let ops = ops.filter(|ops| !ops.is_empty());
        self.batch(ops.ok_or_else(|| AppError::state("only a path or a shape has points"))?)
    }

    /// Makes one path of a combined group.
    pub fn flatten_node(&mut self, clip: Id, node: Id) -> Result<Outcome> {
        let ops = self.with_arranger(self.project(), clip, |arranger, map| {
            arranger.flatten(node, 0.1 / scale_of(map))
        })?;
        if ops.is_empty() {
            return Err(AppError::state("select combined shapes first"));
        }
        self.batch(ops)
    }

    pub(super) fn points_shown(&self) -> Option<PointsJson> {
        let open = self.drawing.points.as_ref()?;
        let shown = self.arranger(|arranger, map| {
            let is_shape = !matches!(arranger.spot(open.node)?.node.kind, NodeKind::Path { .. });
            let points = arranger.points(open.node)?.mapped(|p| map.apply(p));
            let round = |v: f64| (v * 1000.0).round() / 1000.0;
            let mut chosen = std::collections::HashSet::new();
            chosen.extend(
                open.chosen
                    .iter()
                    .copied()
                    .filter(|w| points.get(*w).is_some()),
            );
            let dots = points.all().map(|(which, anchor)| {
                let on = f64::from(u8::from(chosen.contains(&which)));
                [
                    round(anchor.at[0]),
                    round(anchor.at[1]),
                    f64::from(anchor.kind() as u8),
                    on,
                ]
            });
            let own = || chosen.iter().filter_map(|which| points.get(*which));
            let arms = own().flat_map(|anchor| {
                let arm = |side, name: &str| {
                    anchor.handle(side).map(|at| ArmJson {
                        side: name.to_owned(),
                        from: anchor.at,
                        at,
                    })
                };
                [arm(Side::Before, "before"), arm(Side::After, "after")]
            });
            // Handles of very many points hide the picture.
            let arms = arms.flatten().take(64).collect();
            let mut kinds = own().map(|anchor| anchor.kind());
            let first = kinds.next();
            let kind = first.filter(|first| kinds.all(|kind| kind == *first));
            let ends = open.chosen.iter().filter(|[line, point]| {
                let line = points.contours.get(*line);
                line.is_some_and(|l| !l.closed && (*point == 0 || point + 1 == l.anchors.len()))
            });
            Some(PointsJson {
                node: open.node.0,
                outline: points.data(),
                dots: dots.collect(),
                arms,
                kind: kind.map_or("", name).to_owned(),
                chosen: chosen.len(),
                is_shape,
                can_join: open.chosen.len() == 2 && ends.count() == 2,
                closed: points.contours.iter().all(|line| line.closed),
            })
        });
        shown.ok()?
    }
}
