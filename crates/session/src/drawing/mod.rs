//! Working inside of a graphic on the player: what is open and selected, what is under the pointer,
//! dragging, and arranging. The geometry is [`reframe_core::graphic::arrange`]; every edit is an
//! ordinary operation.

mod brush;
mod gradient;
mod make;
mod motion;
mod photo;
mod points;
mod rows;
mod shown;

use std::sync::Arc;

use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::arrange::{Area, Arranger, Axis, Copied, Edge, Guide, Ruled};
use reframe_core::graphic::combine::Combine;
use reframe_core::graphic::layout::Moment;
use reframe_core::graphic::{Graphic, Matte, Node, NodeKind};
use reframe_core::project::Project;
use reframe_core::{Id, Operation, Ticks};
use reframe_frame::Frame;
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

pub use brush::{BrushFor, BrushJson, BrushLook};
pub use gradient::{GradientEdit, GradientJson, StopJson};
pub use make::{PenPoint, Tool};
pub(crate) use motion::Tried;
pub use motion::presets;
pub use photo::{CropEdit, CropJson, PartEdit, PartJson};
pub use points::{ArmJson, Hold, PointsJson};
pub use shown::{AwaitedJson, BoxJson, GraphicJson, LayerJson, MotionJson, WordsJson};

/// How far a copy lies from what it was copied from.
const COPY_SHIFT: f64 = 20.0;
/// Turning catches on multiples of this with `uniform`.
const TURN_STEP: f64 = 15.0;

/// What is open and selected inside of a graphic, and what is being done to it.
#[derive(Default)]
pub(crate) struct Drawing {
    pub(crate) clip: Option<Id>,
    /// The group whose nodes are being edited; `None` for the graphic itself.
    group: Option<Id>,
    nodes: Vec<Id>,
    /// The path whose points are worked on.
    points: Option<points::Open>,
    /// The picture that is being cropped.
    crop: Option<photo::Open>,
    /// What is being painted on.
    brush: Option<brush::Open>,
    /// The picture in which something is being chosen.
    pub(crate) pick: Option<crate::pick::Open>,
    /// What is marked to be filled.
    pub(crate) mark: Option<crate::remake::Mark>,
    /// A small copy of a photo that is being repaired, with the project and asset it is of.
    small: Option<((u64, Id), Arc<Frame>)>,
    /// Pictures are shown without what was done to their colours.
    original: bool,
    drag: Option<Drag>,
    /// With the number of the opened project it is from.
    copied: Option<(u64, Copied)>,
    pastes: u32,
    style: Option<Map<String, Value>>,
    /// What an agent changed last of the open graphic, and how often one did.
    touched: Vec<Id>,
    touches: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Move,
    /// A handle, -1, 0 or 1 on each axis.
    Resize([i8; 2]),
    Rotate,
    Pivot,
    /// Points of the open path.
    Path(Hold),
}

struct Drag {
    grip: Grip,
    /// Where it began, in canvas pixels.
    from: [f64; 2],
    /// The project as it was then. Every step is worked out from it, so nothing adds up.
    start: Arc<Project>,
    /// Takes the last step back.
    undo: Option<Operation>,
}

/// How a drag goes on, from the keys that are held.
#[derive(Debug, Clone, Copy, Default)]
pub struct Way {
    /// Keeps the shape, moves along one axis, or turns in steps.
    pub uniform: bool,
    /// From the middle.
    pub centered: bool,
    /// Catches on others that are this near, in canvas pixels; 0 for not at all.
    pub snap: f64,
    /// Also on a grid of this many canvas pixels; 0 without one.
    pub grid: f64,
}

pub(crate) fn changed_nodes(
    clip: Id,
    changes: impl IntoIterator<Item = (Id, Value)>,
) -> Vec<Operation> {
    let one = |(node, changes)| match changes {
        Value::Object(changes) => Some(Operation::UpdateNode {
            clip,
            node,
            changes,
        }),
        _ => None,
    };
    changes.into_iter().filter_map(one).collect()
}
fn clip_in(project: &Project, id: Id) -> Result<&Clip> {
    let clip = project.clip(id);
    clip.ok_or_else(|| AppError::missing("the graphic is gone"))
}

fn scale_of(map: Affine) -> f64 {
    (map.a * map.d - map.b * map.c).abs().sqrt().max(1e-9)
}

impl EditorState {
    /// The time in a clip that the player shows, or the nearest one. A still has no other than its
    /// start.
    fn time_in(&self, clip: &Clip) -> Ticks {
        if self.project().still_of(clip.id).is_some() {
            return Ticks::ZERO;
        }
        let last = Ticks((clip.duration.0 - 1).max(0));
        Ticks((self.playhead.0 - clip.start.0).clamp(0, last.0))
    }

    /// Runs `f` with a graphic of `project` as it is at the playhead, and the map from its units to
    /// canvas pixels.
    pub(crate) fn with_arranger<T>(
        &self,
        project: &Project,
        clip: Id,
        f: impl FnOnce(&mut Arranger<'_>, Affine) -> T,
    ) -> Result<T> {
        let clip = clip_in(project, clip)?;
        let time = self.time_in(clip);
        let silent = |_: &_, _| 0.0;
        let motions = clip.motions(time, &silent);
        let moment = Moment {
            keyframes: &clip.keyframes,
            time,
            motions: &motions,
        };
        let canvas = project.size_around(clip.id).map(f64::from);
        let arranger = Arranger::new(clip, canvas, moment, &reframe_render::node_text_size);
        let mut arranger = arranger.ok_or_else(|| AppError::state("that is not a graphic"))?;
        arranger.letters = Some(&reframe_render::text_shape);
        let map = crate::snapshots::graphic_on_canvas(canvas, clip, time, arranger.frame);
        Ok(f(&mut arranger, map))
    }

    pub(crate) fn open_clip(&self) -> Result<Id> {
        let clip = self.drawing.clip;
        clip.ok_or_else(|| AppError::state("open a graphic first"))
    }

    pub(super) fn arranger<T>(&self, f: impl FnOnce(&Arranger<'_>, Affine) -> T) -> Result<T> {
        self.with_arranger(self.project(), self.open_clip()?, |arranger, map| {
            f(arranger, map)
        })
    }

    /// Remembers which parts of the open graphic an edit of an agent made or changed.
    pub(crate) fn note_touched(&mut self, before: &Project) {
        let graphic_of = |project: &Project| {
            let clip = project.clip(self.drawing.clip?)?;
            match &clip.kind {
                ClipKind::Graphic(graphic) => Some(graphic.clone()),
                _ => None,
            }
        };
        let (Some(before), Some(now)) = (graphic_of(before), graphic_of(self.project())) else {
            return;
        };
        let mut touched = Vec::new();
        now.visit(&mut |node| {
            // A group is not changed by what is in it.
            let own = |node: &Node| Node {
                kind: match &node.kind {
                    NodeKind::Group { .. } => NodeKind::Ellipse {},
                    kind => kind.clone(),
                },
                ..node.clone()
            };
            let known = before.node(node.id).map(own);
            if known.as_ref() != Some(&own(node)) {
                touched.push(node.id);
            }
        });
        if !touched.is_empty() {
            self.drawing.touched = touched;
            self.drawing.touches += 1;
            self.redraw_handles();
        }
    }

    pub(crate) fn redraw_handles(&mut self) {
        self.changed.inspector = true;
    }

    /// Forgets what is no longer there. Runs after every change of the project.
    pub(crate) fn tidy_drawing(&mut self) {
        let Some(open) = self.drawing.clip else {
            return;
        };
        let clip = self.doc.project().clip(open);
        let Some(ClipKind::Graphic(graphic)) = clip.map(|clip| &clip.kind) else {
            self.drawing.clip = None;
            self.drawing.group = None;
            self.drawing.nodes.clear();
            self.drawing.points = None;
            self.drawing.crop = None;
            self.drawing.drag = None;
            return;
        };
        self.drawing.nodes.retain(|id| graphic.node(*id).is_some());
        let gone = |open: &points::Open| graphic.node(open.node).is_none();
        if self.drawing.points.as_ref().is_some_and(gone) {
            self.drawing.points = None;
        }
        let gone = |open: photo::Open| graphic.node(open.node).is_none();
        if self.drawing.crop.is_some_and(gone) {
            self.drawing.crop = None;
        }
        let group = self.drawing.group.and_then(|id| graphic.node(id));
        let group = group.filter(|node| matches!(node.kind, NodeKind::Group { .. }));
        self.drawing.group = group.map(|node| node.id);
    }

    /// Opens a graphic to work inside of it. A text or a sticker becomes a graphic that looks the
    /// same.
    pub fn open_graphic(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let clip = self.clip(id)?;
        match clip.kind {
            ClipKind::Graphic(_) => {}
            ClipKind::Text(_) | ClipKind::Sticker { .. } => {
                self.batch(vec![Operation::ConvertToGraphic { clip: id }])?;
            }
            _ => {
                return Err(AppError::state(
                    "select a graphic, a text or a sticker first",
                ));
            }
        }
        self.select(&[id], crate::selection::SelectMode::Replace);
        // Handles need a moment at which the graphic is on the picture.
        let shown = clip.start.0..clip.start.0 + clip.duration.0;
        let is_still = self.project().still_of(id).is_some();
        // With the playhead at the end that is the last frame.
        let now = self.project().picture_time(self.playhead);
        if !is_still && !shown.contains(&now.0) {
            self.seek(clip.start)?;
        }
        if self.drawing.clip != Some(id) {
            self.drawing.touched.clear();
        }
        self.drawing.clip = Some(id);
        self.drawing.group = None;
        self.drawing.nodes.clear();
        self.drawing.drag = None;
        self.redraw_handles();
        Ok(Outcome::data(json!({ "clip": id.0 })))
    }

    pub(crate) fn open_graphic_clip(&self) -> Option<Id> {
        self.drawing.clip
    }

    pub fn close_graphic(&mut self) {
        self.stop_cropping();
        self.close_brush();
        self.close_pick();
        self.close_mark();
        self.end_drag();
        self.try_motion(None);
        self.drawing.clip = None;
        self.drawing.group = None;
        self.drawing.nodes.clear();
        self.drawing.points = None;
        self.redraw_handles();
    }

    pub fn selected_nodes(&self) -> &[Id] {
        &self.drawing.nodes
    }

    pub(crate) fn take(&mut self, nodes: Vec<Id>, add: bool) {
        self.stop_cropping();
        self.close_brush();
        self.close_pick();
        self.close_mark();
        self.drawing.points = None;
        if !add {
            self.drawing.nodes = nodes;
        } else {
            // Once more takes a node out again.
            for node in nodes {
                match self.drawing.nodes.iter().position(|id| *id == node) {
                    Some(index) => drop(self.drawing.nodes.remove(index)),
                    None => self.drawing.nodes.push(node),
                }
            }
        }
        self.redraw_handles();
    }

    /// Selects what is under the pointer, given in canvas pixels. `enter` is a double click: it goes
    /// into a group, or says that a text wants to be typed in.
    pub fn pick_node(
        &mut self,
        at: [f64; 2],
        reach: f64,
        add: bool,
        enter: bool,
    ) -> Result<Outcome> {
        let group = self.drawing.group;
        let (found, inner, text) = self.arranger(|arranger, map| {
            let Some(back) = map.inverse() else {
                return (None, None, false);
            };
            let (at, reach) = (back.apply(at), reach / scale_of(map));
            let found = arranger.pick(at, group, reach);
            let kind = found
                .and_then(|id| arranger.spot(id))
                .map(|spot| &spot.node.kind);
            let inner = match kind {
                Some(NodeKind::Group { .. }) => arranger.pick(at, found, reach),
                _ => None,
            };
            (found, inner, matches!(kind, Some(NodeKind::Text { .. })))
        })?;
        if enter && inner.is_some() {
            self.drawing.group = found;
            self.take(inner.into_iter().collect(), false);
        } else if found.is_none() && group.is_some() && !add {
            // Beside the group: out of it.
            self.drawing.group = None;
            self.take(Vec::new(), false);
            return self.pick_node(at, reach, add, false);
        } else if found.is_some() || !add {
            let known = found.is_some_and(|id| self.drawing.nodes.contains(&id));
            // Several can be dragged by one of them.
            if add || !known {
                self.take(found.into_iter().collect(), add);
            }
        }
        Ok(Outcome::data(json!({
            "node": found.map(|id| id.0),
            "type": enter && text,
        })))
    }

    /// Selects what lies in a part of the picture, from one corner to the other in canvas pixels.
    pub fn pick_nodes(&mut self, from: [f64; 2], to: [f64; 2], add: bool) -> Result<Outcome> {
        let group = self.drawing.group;
        let corners = [from, [to[0], from[1]], to, [from[0], to[1]]];
        let found = self.arranger(|arranger, map| {
            let back = map.inverse()?;
            let area = Area::around(corners.map(|corner| back.apply(corner)))?;
            Some(arranger.pick_area(area, group))
        })?;
        let mut found = found.unwrap_or_default();
        if add {
            found.retain(|id| !self.drawing.nodes.contains(id));
        }
        self.take(found, add);
        Ok(Outcome::none())
    }

    /// Selects by hand from the list, everything that is open, or the next one by keyboard.
    pub fn select_nodes(&mut self, nodes: Vec<Id>, add: bool) -> Result<Outcome> {
        let parent = self.arranger(|arranger, _| {
            let known = nodes.iter().all(|id| arranger.spot(*id).is_some());
            let hidden = !known;
            let last = nodes.last().and_then(|id| arranger.spot(*id));
            (hidden, last.and_then(|spot| spot.parent))
        })?;
        // One from another group opens that group, so that handles and picking go with it.
        if !parent.0 && parent.1 != self.drawing.group && !nodes.is_empty() {
            self.drawing.group = parent.1;
            self.drawing.nodes.clear();
        }
        self.take(nodes, add);
        Ok(Outcome::none())
    }

    fn members(&self) -> Result<Vec<Id>> {
        let group = self.drawing.group;
        self.arranger(|arranger, _| {
            let spots = arranger.spots.iter();
            let spots = spots.filter(|spot| spot.parent == group && !spot.locked);
            spots.map(|spot| spot.node.id).collect()
        })
    }

    pub fn select_every_node(&mut self) -> Result<Outcome> {
        if self.drawing.points.is_some() {
            return self.choose_every_point();
        }
        let all = self.members()?;
        self.take(all, false);
        Ok(Outcome::none())
    }

    pub fn step_node(&mut self, back: bool) -> Result<Outcome> {
        if self.drawing.points.is_some() {
            return self.step_point(back);
        }
        let all = self.members()?;
        if all.is_empty() {
            return Ok(Outcome::none());
        }
        let now = self.drawing.nodes.last();
        let now = now.and_then(|id| all.iter().position(|other| other == id));
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => all.len() - 1,
            (Some(now), false) => (now + 1) % all.len(),
            (Some(now), true) => (now + all.len() - 1) % all.len(),
        };
        self.take(vec![all[next]], false);
        Ok(Outcome::none())
    }

    /// One step out: from a node to its group, then to nothing selected, then out of the graphic.
    pub fn leave_group(&mut self) -> Result<Outcome> {
        self.open_clip()?;
        if self.drawing.points.is_some() {
            self.leave_points();
        } else if let Some(group) = self.drawing.group {
            let parent =
                self.arranger(|arranger, _| arranger.spot(group).and_then(|spot| spot.parent))?;
            self.drawing.group = parent;
            self.take(vec![group], false);
        } else if !self.drawing.nodes.is_empty() {
            self.take(Vec::new(), false);
        } else {
            self.close_graphic();
        }
        Ok(Outcome::data(
            json!({ "open": self.drawing.clip.is_some() }),
        ))
    }

    // ---------------------------------------------------------------- dragging

    pub fn start_drag(&mut self, grip: Grip, from: [f64; 2]) -> Result<Outcome> {
        self.open_clip()?;
        if self.drawing.nodes.is_empty() {
            return Err(AppError::state("select something in the graphic first"));
        }
        let gesture = self.begin_gesture();
        self.drawing.drag = Some(Drag {
            grip,
            from,
            start: self.project_arc(),
            undo: None,
        });
        Ok(Outcome::data(json!({ "gesture": gesture })))
    }

    /// Goes on with a drag. Gives the lines that show what it caught on.
    pub fn drag_to(&mut self, to: [f64; 2], way: Way) -> Result<Outcome> {
        let clip = self.open_clip()?;
        let Some(drag) = &self.drawing.drag else {
            return Err(AppError::state("nothing is being dragged"));
        };
        let nodes = self.drawing.nodes.clone();
        let (grip, from, start) = (drag.grip, drag.from, Arc::clone(&drag.start));
        let undo = drag.undo.clone();
        let points = self.drawing.points.clone();
        let guides = start.still_of(clip).map(|still| still.guides.clone());
        let stepped = self.with_arranger(&start, clip, |arranger, map| {
            let back = map.inverse()?;
            let lines = guides.unwrap_or_default();
            arranger.ruled = Ruled {
                lines: [
                    lines.x.iter().map(|x| back.apply([*x, 0.0])[0]).collect(),
                    lines.y.iter().map(|y| back.apply([0.0, *y])[1]).collect(),
                ],
                grid: way.grid / scale_of(map),
            };
            let way = Way {
                snap: way.snap / scale_of(map),
                ..way
            };
            let ends = [from, to].map(|p| back.apply(p));
            let (ops, guides) = match (grip, &points) {
                (Grip::Path(hold), Some(open)) => points::drag(arranger, open, hold, ends, way),
                _ => step(arranger, &nodes, grip, ends, way),
            };
            let guides = guides.into_iter().map(|guide| {
                let [a, b] = [guide.from, guide.to].map(|p| map.apply(p));
                json!([a[0], a[1], b[0], b[1]])
            });
            Some((ops, guides.collect::<Vec<_>>()))
        })?;
        let (mut ops, guides) = stepped.unwrap_or_default();
        let moves = !ops.is_empty();
        if let Some(undo) = undo {
            ops.insert(0, undo);
        }
        if !ops.is_empty() {
            self.apply(Operation::Batch { ops })?;
        }
        // From where it is now back to the start.
        let undo = moves.then(|| start.way_back_from(self.project()));
        if let Some(drag) = &mut self.drawing.drag {
            drag.undo = undo;
        }
        Ok(Outcome::data(json!({ "guides": guides })))
    }

    pub fn end_drag(&mut self) {
        if self.drawing.drag.take().is_some() {
            self.end_gesture();
            self.redraw_handles();
        }
    }

    /// Moves the selection by so many units of the graphic.
    pub fn nudge_nodes(&mut self, by: [f64; 2]) -> Result<Outcome> {
        if self.drawing.points.is_some() {
            return self.nudge_points(by);
        }
        let nodes = self.drawing.nodes.clone();
        let ops = self.arranger(|arranger, _| arranger.move_by(&nodes, by))?;
        self.apply_some(ops)
    }

    fn apply_some(&mut self, ops: Vec<Operation>) -> Result<Outcome> {
        match ops.is_empty() {
            true => Ok(Outcome::none()),
            false => self.batch(ops),
        }
    }

    // --------------------------------------------------------------- arranging

    pub(crate) fn own_graphic(&self) -> Result<&Graphic> {
        let clip = clip_in(self.project(), self.open_clip()?)?;
        match &clip.kind {
            ClipKind::Graphic(graphic) => Ok(graphic),
            _ => Err(AppError::state("that is not a graphic")),
        }
    }

    /// The uppermost of the nodes cuts the others to its shape.
    fn masked(&self, nodes: &[Id]) -> Result<Vec<Operation>> {
        fn beside<'a>(all: &'a [Node], ids: &[Id]) -> Option<&'a [Node]> {
            if all.iter().any(|node| ids.contains(&node.id)) {
                return Some(all);
            }
            all.iter().find_map(|node| beside(node.children(), ids))
        }
        let graphic = self.own_graphic()?;
        let chosen = beside(&graphic.nodes, nodes).unwrap_or_default().iter();
        let mut chosen: Vec<&Node> = chosen.filter(|node| nodes.contains(&node.id)).collect();
        if chosen.len() < 2 || chosen.len() != nodes.len() {
            let reason = "select two or more layers that lie beside each other; the upper one cuts";
            return Err(AppError::state(reason));
        }
        let Some(cutter) = chosen.pop() else {
            return Ok(Vec::new());
        };
        let matte = json!({ "matte": { "node": cutter.id.0 } });
        let cut = chosen.into_iter().map(|node| (node.id, matte.clone()));
        Ok(changed_nodes(self.open_clip()?, cut))
    }

    /// Everything that is done to a selection with one press.
    pub fn arrange_nodes(&mut self, how: &str) -> Result<Outcome> {
        if how == "delete" && self.drawing.points.is_some() {
            return self.edit_points(how, None);
        }
        let nodes = self.drawing.nodes.clone();
        let edge = match how {
            "left" => Some(Edge::Left),
            "center" => Some(Edge::Center),
            "right" => Some(Edge::Right),
            "top" => Some(Edge::Top),
            "middle" => Some(Edge::Middle),
            "bottom" => Some(Edge::Bottom),
            _ => None,
        };
        if let Some(edge) = edge {
            let ops = self.arranger(|arranger, _| arranger.align(&nodes, edge))?;
            return self.apply_some(ops);
        }
        let places = match how {
            "front" => i32::MAX,
            "forward" => 1,
            "backward" => -1,
            "back" => i32::MIN,
            _ => 0,
        };
        if places != 0 {
            let ops = self.arranger(|arranger, _| arranger.raise(&nodes, places))?;
            return self.apply_some(ops);
        }
        match how {
            "spread_across" | "spread_down" => {
                let axis = match how {
                    "spread_across" => Axis::Across,
                    _ => Axis::Down,
                };
                if nodes.len() < 3 {
                    return Err(AppError::state("select three or more to spread them"));
                }
                let ops = self.arranger(|arranger, _| arranger.distribute(&nodes, axis))?;
                self.apply_some(ops)
            }
            "unite" | "subtract" | "intersect" | "exclude" => {
                let how = Combine::from_name(how).unwrap_or(Combine::Unite);
                let fresh = Id(self.project().next_id());
                let ops = self.arranger(|arranger, _| arranger.combine(&nodes, how, fresh))?;
                if ops.is_empty() {
                    return Err(AppError::state("select two or more shapes first"));
                }
                let groups = nodes.len() > 1;
                let made = self.batch(ops)?;
                if groups {
                    self.take(vec![fresh], false);
                }
                Ok(made)
            }
            "mask" => {
                let ops = self.masked(&nodes)?;
                self.batch(ops)
            }
            "release_mask" => {
                let graphic = self.own_graphic()?;
                let mut ops = Vec::new();
                graphic.visit(&mut |node| {
                    let mine =
                        |matte: Matte| nodes.contains(&node.id) || nodes.contains(&matte.node);
                    if node.matte.is_some_and(mine) {
                        ops.push((node.id, json!({ "matte": null })));
                    }
                });
                if ops.is_empty() {
                    return Err(AppError::state("nothing that is selected is cut by a mask"));
                }
                let clip = self.open_clip()?;
                self.batch(changed_nodes(clip, ops))
            }
            "flatten" => {
                let ops = self.arranger(|arranger, map| {
                    let within = 0.1 / scale_of(map);
                    let nodes = nodes.iter();
                    nodes
                        .flat_map(|id| arranger.flatten(*id, within))
                        .collect::<Vec<_>>()
                })?;
                if ops.is_empty() {
                    return Err(AppError::state("select combined shapes first"));
                }
                self.batch(ops)
            }
            "group" => {
                let fresh = Id(self.project().next_id());
                let ops = self.arranger(|arranger, _| arranger.group(&nodes, fresh))?;
                if ops.is_empty() {
                    return Err(AppError::state("select something in the graphic first"));
                }
                let made = self.batch(ops)?;
                self.take(vec![fresh], false);
                Ok(made)
            }
            "ungroup" => {
                let (ops, freed) = self.arranger(|arranger, _| arranger.ungroup(&nodes))?;
                if ops.is_empty() {
                    return Err(AppError::state("select a group first"));
                }
                let made = self.batch(ops)?;
                self.take(freed, false);
                Ok(made)
            }
            "delete" => {
                let ops = self.arranger(|arranger, _| arranger.delete(&nodes))?;
                self.apply_some(ops)
            }
            "copy" => self.copy_nodes(&nodes),
            "cut" => {
                self.copy_nodes(&nodes)?;
                self.arrange_nodes("delete")
            }
            "paste" => {
                let opened = self.opened();
                let copied = self.drawing.copied.clone();
                let copied = copied.ok_or_else(|| AppError::state("nothing was copied"))?;
                let mut nodes = copied.1;
                if copied.0 != opened {
                    make::without_pictures(&mut nodes);
                }
                self.drawing.pastes += 1;
                let by = COPY_SHIFT * f64::from(self.drawing.pastes);
                self.put_nodes(&nodes, [by, by])
            }
            "duplicate" => {
                let copied = self.arranger(|arranger, _| arranger.copy(&nodes))?;
                self.put_nodes(&copied, [COPY_SHIFT, COPY_SHIFT])
            }
            "copy_style" => {
                let style =
                    self.arranger(|arranger, _| nodes.last().and_then(|id| arranger.style(*id)))?;
                let style = style
                    .ok_or_else(|| AppError::state("select something in the graphic first"))?;
                self.drawing.style = Some(style);
                self.redraw_handles();
                Ok(Outcome::none())
            }
            "paste_style" => {
                let style = self.drawing.style.clone();
                let style = style.ok_or_else(|| AppError::state("no style was copied"))?;
                let ops = self.arranger(|arranger, _| arranger.restyle(&nodes, &style))?;
                self.apply_some(ops)
            }
            other => Err(AppError::invalid(format!(
                "there is no way to arrange {other:?}"
            ))),
        }
    }

    fn copy_nodes(&mut self, nodes: &[Id]) -> Result<Outcome> {
        let copied = self.arranger(|arranger, _| arranger.copy(nodes))?;
        if copied.nodes.is_empty() {
            return Err(AppError::state("select something in the graphic first"));
        }
        self.drawing.copied = Some((self.opened(), copied));
        self.drawing.pastes = 0;
        self.redraw_handles();
        Ok(Outcome::none())
    }

    /// Adds nodes on top of what is open, and selects them. One undo step.
    fn put_nodes(&mut self, copied: &Copied, by: [f64; 2]) -> Result<Outcome> {
        let clip = self.open_clip()?;
        // Into a still they come without what moves them.
        let is_still = self.project().still_of(clip).is_some();
        let at_rest = is_still.then(|| Copied {
            nodes: copied.nodes.clone(),
            animations: Vec::new(),
            keyframes: Default::default(),
        });
        let copied = at_rest.as_ref().unwrap_or(copied);
        let fresh = Id(self.project().next_id());
        let (ops, made) = self.arranger(|arranger, _| arranger.paste(copied, by, fresh))?;
        if ops.is_empty() {
            return Err(AppError::state("select something in the graphic first"));
        }
        let own = !self.gesture_active();
        if own {
            self.begin_gesture();
        }
        let done = self.batch(ops).and_then(|outcome| {
            if let Some(group) = self.drawing.group {
                for id in &made {
                    let top = self.with_arranger(self.project(), clip, |arranger, _| {
                        let room = arranger.spot(group).map(|spot| spot.node.children().len());
                        arranger.move_to(*id, Some(group), room.unwrap_or(0))
                    })?;
                    self.batch(top)?;
                }
            }
            Ok(outcome)
        });
        if own {
            self.end_gesture();
        }
        let outcome = done?;
        self.take(made, false);
        Ok(outcome)
    }

    // ------------------------------------------------------------------ layers

    /// Puts a node elsewhere in the tree. It stays where it is seen. `index` counts from the bottom.
    pub fn move_layer(&mut self, node: Id, parent: Option<Id>, index: usize) -> Result<Outcome> {
        let ops = self.arranger(|arranger, _| arranger.move_to(node, parent, index))?;
        self.batch(ops)
    }

    pub fn set_layer(&mut self, node: Id, set: Map<String, Value>) -> Result<Outcome> {
        let known = ["name", "hidden", "locked"];
        if let Some(odd) = set.keys().find(|key| !known.contains(&key.as_str())) {
            return Err(AppError::invalid(format!("a layer has no {odd:?}")));
        }
        let clip = self.open_clip()?;
        self.batch(vec![Operation::UpdateNode {
            clip,
            node,
            changes: set,
        }])
    }
}

/// One step of a drag, from the start of it.
fn step(
    arranger: &Arranger<'_>,
    nodes: &[Id],
    grip: Grip,
    [from, to]: [[f64; 2]; 2],
    way: Way,
) -> (Vec<Operation>, Vec<Guide>) {
    let mut by = [to[0] - from[0], to[1] - from[1]];
    let free = arranger.free(nodes);
    let Some(area) = arranger.area(&free) else {
        return (Vec::new(), Vec::new());
    };
    let moved = |by: [f64; 2]| Area {
        from: [area.from[0] + by[0], area.from[1] + by[1]],
        to: [area.to[0] + by[0], area.to[1] + by[1]],
    };
    match grip {
        Grip::Move => {
            let mut sides = [[true; 3]; 2];
            if way.uniform {
                let along = usize::from(by[1].abs() > by[0].abs());
                by[1 - along] = 0.0;
                sides[1 - along] = [false; 3];
            }
            let (more, guides) = arranger.snap(moved(by), sides, &free, way.snap);
            let by = [by[0] + more[0], by[1] + more[1]];
            (arranger.move_by(&free, by), guides)
        }
        Grip::Rotate => {
            let middle = match free.as_slice() {
                [one] => arranger.spot(*one).map(|spot| spot.pivot()),
                _ => Some(area.middle()),
            };
            let middle = middle.unwrap_or(area.middle());
            let angle = |p: [f64; 2]| (p[1] - middle[1]).atan2(p[0] - middle[0]).to_degrees();
            let mut degrees = angle(to) - angle(from);
            if way.uniform {
                let now = match free.as_slice() {
                    [one] => arranger.spot(*one).map_or(0.0, |spot| spot.rotation()),
                    _ => 0.0,
                };
                degrees = ((now + degrees) / TURN_STEP).round() * TURN_STEP - now;
            }
            (arranger.rotate(&free, degrees), Vec::new())
        }
        Grip::Path(_) => (Vec::new(), Vec::new()),
        Grip::Pivot => match free.as_slice() {
            [one] => (arranger.set_pivot(*one, to), Vec::new()),
            _ => (Vec::new(), Vec::new()),
        },
        Grip::Resize(handle) => {
            let one = match free.as_slice() {
                [one] => arranger.spot(*one),
                _ => None,
            };
            let mut guides = Vec::new();
            let straight = one.is_none_or(|spot| !spot.is_turned());
            // A side that is dragged catches; with a fixed shape the other side could not follow.
            if straight && !way.uniform && way.snap > 0.0 {
                let sides = handle.map(|side| [side < 0, false, side > 0]);
                let (more, lines) = arranger.snap(moved(by), sides, &free, way.snap);
                by = [by[0] + more[0], by[1] + more[1]];
                guides = lines;
            }
            if let Some(spot) = one {
                let ops = arranger.resize(spot.node.id, handle, by, way.uniform, way.centered);
                return (ops, guides);
            }
            // Several keep their shapes: as far as the pointer went along the diagonal.
            let size = area.size();
            let side = handle.map(f64::from);
            let twice = if way.centered { 2.0 } else { 1.0 };
            let whole: f64 = (0..2).map(|i| (size[i] * side[i]).powi(2)).sum();
            let along: f64 = (0..2).map(|i| by[i] * side[i] * twice * size[i]).sum();
            let factor = 1.0 + along / whole.max(1.0);
            let anchor = [0, 1].map(|i| match way.centered {
                true => area.middle()[i],
                false => area.from[i] + size[i] * (1.0 - side[i]) / 2.0,
            });
            (arranger.scale_all(&free, factor, anchor), Vec::new())
        }
    }
}
