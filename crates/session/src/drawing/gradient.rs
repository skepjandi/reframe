//! A gradient of the selected node on the picture: where it starts and ends, and its colours.

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::{MAX_STOPS, Node, NodeKind, Paint, Stop};
use reframe_core::{Operation, Rgba};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

use super::rows;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientJson {
    /// Where it is in the node, as in the paths of the inspector.
    pub path: String,
    /// `linear`, `radial` or `angular`.
    pub kind: String,
    /// The start and the end on the canvas; the middle and a place on the edge when it is round.
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub stops: Vec<StopJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StopJson {
    /// 0 to 1 of the way.
    pub at: f64,
    pub color: String,
    /// On the canvas.
    pub place: [f64; 2],
}

/// Every gradient of a node, from the lowest fill to the highest line.
fn gradients(node: &Node) -> Vec<(String, &Paint)> {
    let mut all: Vec<(String, &Paint)> = Vec::new();
    if let NodeKind::Text { content, .. } = &node.kind {
        let fill = content.fill.iter();
        all.extend(fill.map(|paint| ("kind.content.fill".to_owned(), paint)));
    }
    all.extend(node.fill.iter().map(|paint| ("fill".to_owned(), paint)));
    let fills = node.fills.iter().enumerate();
    all.extend(fills.map(|(i, coat)| (format!("fills.{i}.look"), &coat.look)));
    let line = node.stroke.iter();
    all.extend(line.map(|line| ("stroke.paint".to_owned(), &line.paint)));
    let lines = node.strokes.iter().enumerate();
    all.extend(lines.map(|(i, coat)| (format!("strokes.{i}.look.paint"), &coat.look.paint)));
    all.retain(|(_, paint)| paint.stops().is_some());
    all
}

/// How far from the middle the colours of an angular gradient are shown, as a share of the box.
const ROUND: f64 = 0.35;

fn around(center: [f64; 2], degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [center[0] + ROUND * cos, center[1] + ROUND * sin]
}

/// Where a gradient is, in shares of the box.
fn ends(paint: &Paint) -> [[f64; 2]; 2] {
    match paint {
        Paint::Solid { .. } => [[0.0; 2]; 2],
        Paint::Linear { from, to, .. } => [*from, *to],
        Paint::Radial { center, radius, .. } => [*center, [center[0] + radius, center[1]]],
        Paint::Angular { center, angle, .. } => [*center, around(*center, *angle)],
    }
}

fn place(paint: &Paint, at: f64) -> [f64; 2] {
    if let Paint::Angular { center, angle, .. } = paint {
        return around(*center, angle + at * 360.0);
    }
    let [from, to] = ends(paint);
    [0, 1].map(|i| from[i] + (to[i] - from[i]) * at)
}

/// How far along a gradient a point is, 0 to 1.
fn share(paint: &Paint, p: [f64; 2]) -> f64 {
    let [from, to] = ends(paint);
    let on = [p[0] - from[0], p[1] - from[1]];
    if let Paint::Angular { angle, .. } = paint {
        let turn = on[1].atan2(on[0]).to_degrees() - angle;
        return turn.rem_euclid(360.0) / 360.0;
    }
    let along = [to[0] - from[0], to[1] - from[1]];
    let long = along[0] * along[0] + along[1] * along[1];
    ((on[0] * along[0] + on[1] * along[1]) / long.max(1e-12)).clamp(0.0, 1.0)
}

fn mixed(stops: &[Stop], at: f64) -> Rgba {
    let after = stops.partition_point(|stop| stop.at <= at);
    let before = after.checked_sub(1).and_then(|i| stops.get(i));
    match (before, stops.get(after)) {
        (Some(a), Some(b)) => {
            let part = (at - a.at) / (b.at - a.at).max(1e-9);
            let mix =
                |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * part).round() as u8;
            let (a, b) = (a.color, b.color);
            Rgba::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
        }
        (Some(stop), None) | (None, Some(stop)) => stop.color,
        (None, None) => Rgba::WHITE,
    }
}

pub(super) fn shown(node: &Node, size: [f64; 2], to_canvas: Affine) -> Vec<GradientJson> {
    let put = |[x, y]: [f64; 2]| to_canvas.apply([x * size[0], y * size[1]]);
    let one = |(path, paint): (String, &Paint)| {
        let [from, to] = ends(paint).map(put);
        let stops = paint.stops().unwrap_or_default().iter();
        GradientJson {
            path,
            kind: rows::paint_kind(Some(paint)).to_owned(),
            from,
            to,
            stops: stops
                .map(|stop| StopJson {
                    at: stop.at,
                    color: stop.color.to_string(),
                    place: put(place(paint, stop.at)),
                })
                .collect(),
        }
    };
    gradients(node).into_iter().map(one).collect()
}

/// What is done to a gradient.
#[derive(Debug, Clone, Default)]
pub struct GradientEdit {
    /// `start`, `end`, `stop`, `add`, `remove` or `color`.
    pub how: String,
    /// The colour stop that it is about.
    pub index: usize,
    /// A place on the canvas.
    pub point: Option<[f64; 2]>,
    /// In place of a point for a stop: how far along, 0 to 1.
    pub at: Option<f64>,
    pub color: Option<Rgba>,
}

fn edited(paint: &Paint, edit: &GradientEdit, point: Option<[f64; 2]>) -> Result<(Paint, usize)> {
    let missing = |what: &str| AppError::invalid(format!("{what} is missing"));
    let mut paint = paint.clone();
    let along = || {
        let share = point.map(|p| share(&paint, p));
        let at = edit.at.or(share).ok_or_else(|| missing("a place"))?;
        Ok::<f64, AppError>(at.clamp(0.0, 1.0))
    };
    let mut index = edit.index;
    match edit.how.as_str() {
        "start" | "end" => {
            let to = point.ok_or_else(|| missing("a place"))?;
            let to = to.map(|v| v.clamp(-10.0, 10.0));
            let start = edit.how == "start";
            match &mut paint {
                Paint::Solid { .. } => {}
                Paint::Linear { from, to: end, .. } => {
                    let (moved, other) = if start { (from, end) } else { (end, from) };
                    // Without a length it has no direction.
                    if (to[0] - other[0]).hypot(to[1] - other[1]) > 1e-3 {
                        *moved = to;
                    }
                }
                Paint::Radial { center, radius, .. } => match start {
                    true => *center = to,
                    false => {
                        let far = (to[0] - center[0]).hypot(to[1] - center[1]);
                        *radius = far.clamp(0.01, 10.0);
                    }
                },
                Paint::Angular { center, angle, .. } => match start {
                    true => *center = to,
                    false => {
                        let turn = (to[1] - center[1]).atan2(to[0] - center[0]);
                        *angle = (turn.to_degrees() * 10.0).round() / 10.0;
                    }
                },
            }
        }
        "stop" => {
            let at = along()?;
            let stops = paint.stops_mut().ok_or_else(|| missing("a gradient"))?;
            let before = index.checked_sub(1).and_then(|i| stops.get(i));
            let low = before.map_or(0.0, |stop| stop.at);
            let high = stops.get(index + 1).map_or(1.0, |stop| stop.at);
            let stop = stops.get_mut(index).ok_or_else(|| missing("this colour"))?;
            // They stay in their order.
            stop.at = at.clamp(low, high);
        }
        "add" => {
            let at = along()?;
            let stops = paint.stops_mut().ok_or_else(|| missing("a gradient"))?;
            if stops.len() >= MAX_STOPS {
                let reason = format!("a gradient has at most {MAX_STOPS} colours");
                return Err(AppError::state(reason));
            }
            let color = edit.color.unwrap_or_else(|| mixed(stops, at));
            index = stops.partition_point(|stop| stop.at <= at);
            stops.insert(index, Stop { at, color });
        }
        "remove" => {
            let stops = paint.stops_mut().ok_or_else(|| missing("a gradient"))?;
            if stops.len() <= 2 {
                return Err(AppError::state("a gradient needs two colours"));
            }
            if index >= stops.len() {
                return Err(missing("this colour"));
            }
            stops.remove(index);
            index = index.min(stops.len() - 1);
        }
        "color" => {
            let color = edit.color.ok_or_else(|| missing("a colour"))?;
            let stops = paint.stops_mut().ok_or_else(|| missing("a gradient"))?;
            let stop = stops.get_mut(index).ok_or_else(|| missing("this colour"))?;
            stop.color = color;
        }
        other => {
            return Err(AppError::invalid(format!(
                "no way to change a gradient: {other}"
            )));
        }
    }
    Ok((paint, index))
}

/// What to change in the node so that it has this paint there.
fn written(node: &Node, path: &str, paint: &Paint) -> Map<String, Value> {
    let paint = json!(paint);
    let mut parts = path.split('.');
    let changes = match (
        parts.next(),
        parts.next().and_then(|i| i.parse::<usize>().ok()),
    ) {
        (Some("fills"), Some(index)) => {
            let mut fills = json!(node.fills);
            fills[index]["look"] = paint;
            json!({ "fills": fills })
        }
        (Some("strokes"), Some(index)) => {
            let mut lines = json!(node.strokes);
            lines[index]["look"]["paint"] = paint;
            json!({ "strokes": lines })
        }
        (Some("stroke"), _) => json!({ "stroke": { "paint": paint } }),
        (Some("kind"), _) => json!({ "kind": { "content": { "fill": paint } } }),
        _ => json!({ "fill": paint }),
    };
    match changes {
        Value::Object(changes) => changes,
        _ => Map::new(),
    }
}

impl EditorState {
    /// Changes the gradient at `path` of the selected node. Dragging is one step.
    pub fn edit_gradient(&mut self, path: &str, edit: &GradientEdit) -> Result<Outcome> {
        let clip = self.open_clip()?;
        let [id] = self.selected_nodes()[..] else {
            return Err(AppError::state("select one thing with a gradient first"));
        };
        let found = self.arranger(|arranger, map| {
            let spot = arranger.spot(id)?;
            let back = map.after(spot.to_graphic).inverse();
            let point = edit.point.zip(back).map(|(point, back)| {
                let p = back.apply(point);
                [0, 1].map(|i| p[i] / spot.size[i].max(1e-6))
            });
            Some((spot.node.clone(), point))
        })?;
        let (node, point) = found.ok_or_else(|| AppError::state("it is not shown now"))?;
        let gradient = gradients(&node).into_iter().find(|(own, _)| own == path);
        let (_, paint) = gradient
            .ok_or_else(|| AppError::invalid(format!("the selection has no gradient {path:?}")))?;
        let (paint, index) = edited(paint, edit, point)?;
        let op = Operation::UpdateNode {
            clip,
            node: id,
            changes: written(&node, path, &paint),
        };
        self.apply_keyed(op, &format!("gradient:{}:{path}:{}", id.0, edit.how))?;
        Ok(Outcome::data(json!({ "index": index })))
    }
}
