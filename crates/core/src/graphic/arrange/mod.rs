//! Changing a graphic by hand: where its nodes are for the pointer, and the operations that move,
//! size, turn, line up and group them. Nothing here changes a project; every function gives plain
//! operations, to be applied as one step.
//!
//! Points are in the units of the graphic as it is shown on its canvas. The project holds places for
//! the design size and with pins ([`super::layout`]), so what is written differs from what is seen.

mod order;
mod pick;
mod snap;
mod tree;

pub use order::{Axis, Edge};
pub use snap::Guide;
pub use tree::Copied;

use serde_json::{Map, Value, json};

use super::affine::Affine;
use super::combine::{self, Combine, Letters};
use super::layout::{Measure, Moment, Placed};
use super::path::Path;
use super::points::Points;
use super::{Graphic, Hold, Node, NodeKind, NodeProperty as P, Pin, TextFit};
use crate::camera::View;
use crate::clip::{Clip, ClipKind};
use crate::keyframe::{Interpolation, KeyValue};
use crate::op::Operation;
use crate::project::Id;
use crate::property::PropertyPath;

/// Nothing gets smaller than this by hand.
const LEAST_SIDE: f64 = 1.0;
const TINY: f64 = 1e-6;

/// A box along the axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub from: [f64; 2],
    pub to: [f64; 2],
}

impl Area {
    pub fn around(points: impl IntoIterator<Item = [f64; 2]>) -> Option<Area> {
        points.into_iter().fold(None, |area, point| {
            let area = area.unwrap_or(Area {
                from: point,
                to: point,
            });
            Some(Area {
                from: [0, 1].map(|i| area.from[i].min(point[i])),
                to: [0, 1].map(|i| area.to[i].max(point[i])),
            })
        })
    }

    pub fn union(self, other: Area) -> Area {
        Area {
            from: [0, 1].map(|i| self.from[i].min(other.from[i])),
            to: [0, 1].map(|i| self.to[i].max(other.to[i])),
        }
    }

    pub fn size(self) -> [f64; 2] {
        [0, 1].map(|i| self.to[i] - self.from[i])
    }

    pub fn middle(self) -> [f64; 2] {
        [0, 1].map(|i| (self.from[i] + self.to[i]) / 2.0)
    }

    fn moved(self, by: [f64; 2]) -> Area {
        Area {
            from: add(self.from, by),
            to: add(self.to, by),
        }
    }
}

fn add(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn times(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] * b[0], a[1] * b[1]]
}

/// The map without its shift, for distances.
fn direction(map: Affine) -> Affine {
    Affine {
        e: 0.0,
        f: 0.0,
        ..map
    }
}

/// What a node is in: how the place that is written becomes the place that is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Room {
    /// `None` in a stack, where a place is a shift from the row.
    designed: Option<[Option<f64>; 2]>,
    actual: [f64; 2],
}

impl Room {
    /// How far the corner is from the written place, on an axis without a size.
    fn share(&self, node: &Node, given: [bool; 2]) -> [f64; 2] {
        let pins = [node.pin.x, node.pin.y];
        [0, 1].map(|i| match pins[i] {
            _ if given[i] || self.designed.is_none() => 0.0,
            Hold::Center => 0.5,
            Hold::End => 1.0,
            Hold::Start | Hold::Stretch | Hold::Scale => 0.0,
        })
    }

    /// What the written place is multiplied by, and then added to, to become the shown one.
    fn hold(&self, node: &Node) -> [(f64, f64); 2] {
        let pins = [node.pin.x, node.pin.y];
        [0, 1].map(|i| {
            let Some(designed) = self.designed.and_then(|sides| sides[i]) else {
                return (1.0, 0.0);
            };
            let extra = self.actual[i] - designed;
            match pins[i] {
                Hold::Start | Hold::Stretch => (1.0, 0.0),
                Hold::Center => (1.0, extra / 2.0),
                Hold::End => (1.0, extra),
                Hold::Scale if designed > 0.0 => (self.actual[i] / designed, 0.0),
                Hold::Scale => (1.0, 0.0),
            }
        })
    }

    fn shown(&self, node: &Node, written: [f64; 2], size: [f64; 2], given: [bool; 2]) -> [f64; 2] {
        let (hold, share) = (self.hold(node), self.share(node, given));
        [0, 1].map(|i| written[i] * hold[i].0 + hold[i].1 - share[i] * size[i])
    }

    fn written(&self, node: &Node, shown: [f64; 2], size: [f64; 2], given: [bool; 2]) -> [f64; 2] {
        let (hold, share) = (self.hold(node), self.share(node, given));
        [0, 1].map(|i| (shown[i] + share[i] * size[i] - hold[i].1) / hold[i].0)
    }

    /// The smallest a side can be shown: what a stretched node has besides its own size stays.
    fn least(&self, node: &Node, given: [bool; 2]) -> [f64; 2] {
        let pins = [node.pin.x, node.pin.y];
        [0, 1].map(|i| {
            let designed = self.designed.and_then(|sides| sides[i]);
            match (pins[i], designed) {
                (Hold::Stretch, Some(designed)) if given[i] => {
                    (self.actual[i] - designed + LEAST_SIDE).max(LEAST_SIDE)
                }
                _ => LEAST_SIDE,
            }
        })
    }

    /// The pin with which a node can have this size. What stretches is never smaller than what its
    /// parent grew by, so there it gets the usual hold instead.
    fn pin_for(&self, node: &Node, shown: [f64; 2], given: [bool; 2]) -> Pin {
        let least = self.least(node, given);
        let pins = [node.pin.x, node.pin.y];
        let [x, y] = [0, 1].map(|i| match pins[i] {
            Hold::Stretch if given[i] && shown[i] < least[i] => Hold::default(),
            pin => pin,
        });
        Pin { x, y }
    }

    /// The side to write for one that is shown.
    fn written_size(&self, node: &Node, shown: [f64; 2]) -> [f64; 2] {
        let pins = [node.pin.x, node.pin.y];
        [0, 1].map(|i| {
            let Some(designed) = self.designed.and_then(|sides| sides[i]) else {
                return shown[i];
            };
            match pins[i] {
                Hold::Stretch => (shown[i] - (self.actual[i] - designed)).max(LEAST_SIDE),
                Hold::Scale if self.actual[i] > 0.0 => shown[i] * designed / self.actual[i],
                _ => shown[i],
            }
        })
    }
}

/// A node with its place, for the pointer.
#[derive(Debug, Clone)]
pub struct Spot<'a> {
    pub node: &'a Node,
    pub parent: Option<Id>,
    /// Its box goes from zero to this.
    pub size: [f64; 2],
    /// From its box to the graphic.
    pub to_graphic: Affine,
    around: Affine,
    room: Room,
    /// What it was shrunk by to stay in the safe area.
    shrink: f64,
    pub text_scale: f64,
    /// The width at which the lines of a text break, before that scale.
    pub wrap: f64,
    /// What animations add at this moment.
    turned: f64,
    scaled: f64,
    offset: [f64; 2],
    /// It is in a group that is locked, or locked itself.
    pub locked: bool,
}

impl Spot<'_> {
    pub fn area(&self) -> Area {
        let [w, h] = self.size;
        let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        let corners = corners.map(|corner| self.to_graphic.apply(corner));
        Area::around(corners).unwrap_or(Area {
            from: corners[0],
            to: corners[0],
        })
    }

    /// Clockwise degrees on the picture.
    pub fn rotation(&self) -> f64 {
        self.to_graphic.b.atan2(self.to_graphic.a).to_degrees()
    }

    pub fn is_turned(&self) -> bool {
        self.to_graphic.b.abs() > TINY || self.to_graphic.c.abs() > TINY
    }

    pub fn pivot(&self) -> [f64; 2] {
        self.to_graphic
            .apply(times(self.size, [self.node.pivot_x, self.node.pivot_y]))
    }
}

/// How a node is to be. Starts as it is.
#[derive(Debug, Clone)]
struct Shape {
    /// As shown, before scale and turn.
    size: [f64; 2],
    given: [bool; 2],
    scale: [f64; 2],
    rotation: f64,
    pivot: [f64; 2],
    text_size: Option<f64>,
}

/// A graphic clip at one moment, ready to be changed by hand.
pub struct Arranger<'a> {
    clip: &'a Clip,
    graphic: &'a Graphic,
    moment: Moment<'a>,
    measure: Measure<'a>,
    /// The size of the graphic on this canvas.
    pub frame: [f64; 2],
    /// Where the camera looks at this moment.
    view: View,
    /// From the bottom to the top, groups before what is in them. Hidden nodes are left out.
    pub spots: Vec<Spot<'a>>,
    /// More to catch on while something is dragged.
    pub ruled: Ruled,
    canvas: [f64; 2],
    /// How text becomes an outline, for shapes that are combined. Without it a text has none.
    pub letters: Option<Letters<'a>>,
}

/// What somebody put around a picture to line things up.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ruled {
    /// Upright lines, then level ones, in units of the graphic.
    pub lines: [Vec<f64>; 2],
    /// The distance between the lines of a grid; 0 without one.
    pub grid: f64,
}

impl<'a> Arranger<'a> {
    pub fn new(
        clip: &'a Clip,
        canvas: [f64; 2],
        moment: Moment<'a>,
        measure: Measure<'a>,
    ) -> Option<Arranger<'a>> {
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return None;
        };
        let (frame, _) = graphic.frame(canvas);
        let mut arranger = Arranger {
            clip,
            graphic,
            moment,
            measure,
            frame,
            view: graphic.view(frame, moment, measure),
            spots: Vec::new(),
            ruled: Ruled::default(),
            canvas,
            letters: None,
        };
        let room = arranger.top_room();
        let placed = graphic.layout(canvas, moment, measure);
        arranger.walk(&placed, None, Affine::IDENTITY, room, false);
        Some(arranger)
    }

    /// What the camera does to a topmost node at this depth.
    fn lens(&self, depth: f64) -> Affine {
        self.view.at(depth, self.frame)
    }

    /// The depth of a node, or of the topmost group it is in.
    fn depth(&self, spot: &Spot<'_>) -> f64 {
        let mut top = spot;
        while let Some(above) = top.parent.and_then(|id| self.spot(id)) {
            top = above;
        }
        self.graphic.depth_of(top.node)
    }

    fn top_room(&self) -> Room {
        Room {
            designed: Some([Some(self.graphic.width), Some(self.graphic.height)]),
            actual: self.frame,
        }
    }

    fn walk(
        &mut self,
        placed: &[Placed<'a>],
        parent: Option<Id>,
        around: Affine,
        room: Room,
        locked: bool,
    ) {
        for part in placed {
            let to_graphic = around.after(part.local);
            let around = match part.filmed {
                true => self.lens(self.graphic.depth_of(part.node)),
                false => around,
            };
            let local = match around.inverse() {
                Some(back) if part.filmed => back.after(to_graphic),
                _ => part.local,
            };
            let locked = locked || part.node.locked;
            let mut spot = Spot {
                node: part.node,
                parent,
                size: part.size,
                to_graphic,
                around,
                room,
                shrink: 1.0,
                text_scale: part.text_scale,
                wrap: part.wrap,
                turned: part.motion.rotation,
                scaled: part.motion.scale,
                offset: part.motion.offset(self.frame),
                locked,
            };
            // What is left of the size when its own scale is taken away.
            let own = self.turn(&spot, &self.shape(&spot));
            let (is, was) = (local, own);
            let whole = |m: Affine| (m.a * m.d - m.b * m.c).abs();
            if whole(was) > TINY {
                spot.shrink = (whole(is) / whole(was)).sqrt();
            }
            self.spots.push(spot);
            let inside = inner_room(part.node, part.size, self.frame);
            self.walk(
                &part.children,
                Some(part.node.id),
                to_graphic,
                inside,
                locked,
            );
        }
    }

    pub fn spot(&self, id: Id) -> Option<&Spot<'a>> {
        self.spots.iter().find(|spot| spot.node.id == id)
    }

    /// The box around several nodes.
    pub fn area(&self, ids: &[Id]) -> Option<Area> {
        let areas = ids.iter().filter_map(|id| self.spot(*id)).map(Spot::area);
        areas.reduce(Area::union)
    }

    fn number(&self, node: &Node, property: P) -> Option<f64> {
        self.moment.number(node, property)
    }

    fn shape(&self, spot: &Spot<'_>) -> Shape {
        let node = spot.node;
        let number = |property, or| self.number(node, property).unwrap_or(or);
        Shape {
            size: spot.size,
            given: [P::Width, P::Height].map(|side| self.number(node, side).is_some()),
            scale: [number(P::ScaleX, 1.0), number(P::ScaleY, 1.0)],
            rotation: number(P::Rotation, 0.0),
            pivot: [node.pivot_x, node.pivot_y],
            text_size: self.number(node, P::TextSize),
        }
    }

    /// From the box to the parent, without the shift to its corner.
    fn turn(&self, spot: &Spot<'_>, shape: &Shape) -> Affine {
        let turn = Affine::rotate(shape.rotation + spot.turned)
            .after(Affine::scale(
                shape.scale[0] * spot.scaled,
                shape.scale[1] * spot.scaled,
            ))
            .about(times(shape.pivot, shape.size));
        Affine::scale(spot.shrink, spot.shrink).after(turn)
    }

    fn place(&self, node: &Node) -> [f64; 2] {
        match self.moment.value(node, P::Position) {
            Some(KeyValue::Point { point }) => point,
            _ => [node.x, node.y],
        }
    }

    /// How far animations, stacks and the safe area move a node from where it would be.
    fn drift(&self, spot: &Spot<'_>) -> [f64; 2] {
        let own = self.shape(spot);
        let Some(back) = spot.around.inverse() else {
            return [0.0, 0.0];
        };
        let is = sub(
            back.after(spot.to_graphic).apply([0.0, 0.0]),
            self.turn(spot, &own).apply([0.0, 0.0]),
        );
        let written = self.place(spot.node);
        sub(is, spot.room.shown(spot.node, written, own.size, own.given))
    }

    /// The operations that give a node a new shape, with the point `at` of its box, in parts of it,
    /// lying on `target` in the graphic.
    fn settle(&self, spot: &Spot<'_>, shape: &Shape, at: [f64; 2], target: [f64; 2]) -> Changes {
        let into = (spot.room, spot.around);
        self.settle_in(spot, shape, at, target, into, self.drift(spot))
    }

    fn settle_in(
        &self,
        spot: &Spot<'_>,
        shape: &Shape,
        at: [f64; 2],
        target: [f64; 2],
        (room, around): (Room, Affine),
        drift: [f64; 2],
    ) -> Changes {
        let old = self.shape(spot);
        let node = spot.node;
        let Some(back) = around.inverse() else {
            return Changes::default();
        };
        let written = self.place(node);
        let turn = self.turn(spot, shape);
        let corner = sub(back.apply(target), turn.apply(times(at, shape.size)));
        let place = room.written(node, sub(corner, drift), shape.size, shape.given);
        let mut changes = Changes::default();
        if (0..2).any(|i| (place[i] - written[i]).abs() > TINY) {
            changes
                .keyed
                .push((P::Position, KeyValue::Point { point: place }));
        }
        let sides = room.written_size(node, shape.size);
        for (i, side) in [P::Width, P::Height].into_iter().enumerate() {
            let same = old.given[i] && (shape.size[i] - old.size[i]).abs() < TINY;
            if shape.given[i] && !same {
                changes.keyed.push((side, sides[i].into()));
            }
        }
        let numbers = [
            (P::Rotation, old.rotation, shape.rotation),
            (P::ScaleX, old.scale[0], shape.scale[0]),
            (P::ScaleY, old.scale[1], shape.scale[1]),
        ];
        for (property, before, after) in numbers {
            if (before - after).abs() > TINY {
                changes.keyed.push((property, after.into()));
            }
        }
        if let (Some(before), Some(after)) = (old.text_size, shape.text_size)
            && (before - after).abs() > TINY
        {
            changes.keyed.push((P::TextSize, after.into()));
        }
        if old.pivot != shape.pivot {
            changes
                .plain
                .insert("pivot_x".into(), json!(shape.pivot[0]));
            changes
                .plain
                .insert("pivot_y".into(), json!(shape.pivot[1]));
        }
        changes
    }

    /// Writes changes to a node: a key at this moment for what is animated, the value for the rest.
    fn write(&self, node: &Node, changes: Changes) -> Vec<Operation> {
        let clip = self.clip.id;
        let mut ops = Vec::new();
        let mut fields = changes.plain;
        for (property, value) in changes.keyed {
            let path = PropertyPath::Node {
                node: node.id,
                property,
            };
            if let Some(track) = self.clip.keyframes.get(&path) {
                let time = self.moment.time;
                let here = track.keys().iter().find(|key| key.time == time);
                ops.push(Operation::SetKeyframe {
                    clip,
                    path,
                    time,
                    value,
                    interpolation: here.map_or(Interpolation::Linear, |key| key.interpolation),
                });
                continue;
            }
            let number = value.number().map(Value::from).unwrap_or_default();
            let (field, value) = match (property, value) {
                (P::Position, KeyValue::Point { point: [x, y] }) => {
                    fields.insert("x".into(), json!(x));
                    ("y", json!(y))
                }
                (P::Width, _) => ("width", number),
                (P::Height, _) => ("height", number),
                (P::Rotation, _) => ("rotation", number),
                (P::ScaleX, _) => ("scale_x", number),
                (P::ScaleY, _) => ("scale_y", number),
                (P::TextSize, _) => ("kind", json!({ "content": { "size": number } })),
                _ => continue,
            };
            super::edit::merge(fields.entry(field).or_insert(Value::Null), &value);
        }
        if !fields.is_empty() {
            ops.push(Operation::UpdateNode {
                clip,
                node: node.id,
                changes: fields,
            });
        }
        ops
    }

    /// Those of `ids` that can be changed: not locked, and not inside of another one of them.
    pub fn free(&self, ids: &[Id]) -> Vec<Id> {
        let inside = |spot: &Spot<'_>| {
            let mut parent = spot.parent;
            while let Some(id) = parent {
                if ids.contains(&id) {
                    return true;
                }
                parent = self.spot(id).and_then(|spot| spot.parent);
            }
            false
        };
        let spots = self.spots.iter();
        let spots = spots.filter(|s| ids.contains(&s.node.id) && !s.locked && !inside(s));
        spots.map(|spot| spot.node.id).collect()
    }

    fn free_spots(&self, ids: &[Id]) -> Vec<&Spot<'a>> {
        let free = self.free(ids);
        free.iter().filter_map(|id| self.spot(*id)).collect()
    }

    /// Those that have a place of their own. A mark lies on what it marks.
    fn placed_spots(&self, ids: &[Id]) -> Vec<&Spot<'a>> {
        let mut spots = self.free_spots(ids);
        spots.retain(|spot| !is_mark(spot.node));
        spots
    }

    /// The nodes that are not drawn themselves: they cut another one, or are on a screen.
    fn unseen(&self) -> Vec<Id> {
        self.spots.iter().flat_map(|spot| lent(spot.node)).collect()
    }

    /// `ids` with the marks on them, the shapes that cut them and what is on their screens, which
    /// only work beside them.
    fn with_companions(&self, ids: &[Id]) -> Vec<Id> {
        let mut all = ids.to_vec();
        for spot in &self.spots {
            let on = match &spot.node.kind {
                NodeKind::Mark(mark) => ids.contains(&mark.on),
                _ => false,
            };
            let used = |id: &Id| {
                let mut lent = self
                    .spot(*id)
                    .into_iter()
                    .flat_map(|other| lent(other.node));
                lent.any(|id| id == spot.node.id)
            };
            if (on || ids.iter().any(used)) && !all.contains(&spot.node.id) {
                all.push(spot.node.id);
            }
        }
        all
    }

    fn moved(&self, spot: &Spot<'_>, by: [f64; 2]) -> Vec<Operation> {
        let corner = spot.to_graphic.apply([0.0, 0.0]);
        let changes = self.settle(spot, &self.shape(spot), [0.0, 0.0], add(corner, by));
        self.write(spot.node, changes)
    }

    pub fn move_by(&self, ids: &[Id], by: [f64; 2]) -> Vec<Operation> {
        let spots = self.placed_spots(ids).into_iter();
        spots.flat_map(|spot| self.moved(spot, by)).collect()
    }

    /// Turns nodes about their pivots, or several about the middle of all.
    pub fn rotate(&self, ids: &[Id], degrees: f64) -> Vec<Operation> {
        let spots = self.placed_spots(ids);
        let middle = match spots.as_slice() {
            [one] => Some(one.pivot()),
            _ => self.area(ids).map(Area::middle),
        };
        let Some(middle) = middle else {
            return Vec::new();
        };
        let around = Affine::rotate(degrees).about(middle);
        let turned = spots.into_iter().flat_map(|spot| {
            // In a group that is mirrored, clockwise is the other way.
            let flips = spot.around.a * spot.around.d - spot.around.b * spot.around.c < 0.0;
            let own = if flips { -degrees } else { degrees };
            let mut shape = self.shape(spot);
            shape.rotation = tidy_angle(shape.rotation + own);
            let target = around.apply(spot.pivot());
            self.write(spot.node, self.settle(spot, &shape, shape.pivot, target))
        });
        turned.collect()
    }

    /// Moves the point a node turns about, and nothing else.
    pub fn set_pivot(&self, id: Id, to: [f64; 2]) -> Vec<Operation> {
        let Some(spot) = self.spot(id).filter(|s| !s.locked && !is_mark(s.node)) else {
            return Vec::new();
        };
        let Some(back) = spot.to_graphic.inverse() else {
            return Vec::new();
        };
        let point = back.apply(to);
        let mut shape = self.shape(spot);
        shape.pivot = [0, 1].map(|i| match spot.size[i] > 0.0 {
            true => (point[i] / spot.size[i]).clamp(-10.0, 10.0),
            false => 0.5,
        });
        let corner = spot.to_graphic.apply([0.0, 0.0]);
        self.write(spot.node, self.settle(spot, &shape, [0.0, 0.0], corner))
    }

    /// Gives a node the size it is seen with, if it has none of its own.
    pub fn keep_size(&self, id: Id) -> Vec<Operation> {
        let Some(spot) = self.spot(id) else {
            return Vec::new();
        };
        let mut shape = self.shape(spot);
        if shape.given == [true, true] {
            return Vec::new();
        }
        shape.given = [true, true];
        shape.size = shape.size.map(|side| side.max(LEAST_SIDE));
        let corner = spot.to_graphic.apply([0.0, 0.0]);
        let held = held(spot, &spot.room, shape.size, shape.given);
        let spot_held = Spot {
            node: held.as_ref().unwrap_or(spot.node),
            ..spot.clone()
        };
        let into = (spot.room, spot.around);
        let drift = self.drift(spot);
        let mut changes = self.settle_in(&spot_held, &shape, [0.0, 0.0], corner, into, drift);
        if let Some(held) = &held {
            changes.plain.insert("pin".into(), json!(held.pin));
        }
        self.write(spot.node, changes)
    }

    /// The points of a path, or of a shape as if it were one, in units of the graphic.
    pub fn points(&self, id: Id) -> Option<Points> {
        let spot = self.spot(id)?;
        let radius = self.number(spot.node, P::CornerRadius).unwrap_or(0.0);
        let own = Points::of_node(spot.node, spot.size, radius)?;
        Some(own.mapped(|p| spot.to_graphic.apply(p)))
    }

    /// The area of a combined group, in units of the graphic.
    pub fn area_of(&self, id: Id, within: f64) -> Option<combine::Area> {
        let spot = self.spot(id)?;
        let scale = (spot.to_graphic.a * spot.to_graphic.d - spot.to_graphic.b * spot.to_graphic.c)
            .abs()
            .sqrt()
            .max(TINY);
        fn find<'p, 'a>(nodes: &'p [Placed<'a>], id: Id) -> Option<&'p Placed<'a>> {
            let deeper = || nodes.iter().find_map(|placed| find(&placed.children, id));
            nodes
                .iter()
                .find(|placed| placed.node.id == id)
                .or_else(deeper)
        }
        let placed = self.graphic.layout(self.canvas, self.moment, self.measure);
        let no_letters = |_: &_, _, _, _, _| None;
        let letters = self.letters.unwrap_or(&no_letters);
        let own = combine::area(find(&placed, id)?, self.moment, letters, within / scale);
        let put = |line: Vec<[f64; 2]>| line.into_iter().map(|p| spot.to_graphic.apply(p));
        Some(own.into_iter().map(|line| put(line).collect()).collect())
    }

    /// Groups shapes and makes one of them, or changes how a group that is alone does that. The group gets
    /// the look of the lowest one. `fresh` is the next id of the project.
    pub fn combine(&self, ids: &[Id], how: Combine, fresh: Id) -> Vec<Operation> {
        let spots = self.free_spots(ids);
        let clip = self.clip.id;
        let (mut ops, group, first) = match spots.as_slice() {
            [one] if matches!(one.node.kind, NodeKind::Group { .. }) => {
                (Vec::new(), one.node.id, one.node.children().first())
            }
            [] | [_] => return Vec::new(),
            [first, ..] => (self.group(ids, fresh), fresh, Some(first.node)),
        };
        fn look(node: &Node) -> (Option<Value>, Option<Value>) {
            match &node.kind {
                NodeKind::Text { content, .. } => {
                    let plain = super::Paint::solid(content.color);
                    (Some(json!(content.fill.as_ref().unwrap_or(&plain))), None)
                }
                NodeKind::Group { children, .. }
                    if node.fill.is_none() && node.stroke.is_none() =>
                {
                    children.first().map_or((None, None), look)
                }
                _ => (
                    node.fill.as_ref().map(|fill| json!(fill)),
                    node.stroke.as_ref().map(|stroke| json!(stroke)),
                ),
            }
        }
        let mut changes = Map::new();
        changes.insert("kind".into(), json!({ "combine": how }));
        let known = spots
            .iter()
            .any(|spot| spot.node.id == group && spot.node.combined().is_some());
        if !known {
            let (fill, stroke) = first.map_or((None, None), look);
            changes.extend(fill.map(|fill| ("fill".to_owned(), fill)));
            changes.extend(stroke.map(|stroke| ("stroke".to_owned(), stroke)));
            let more = first.filter(|node| !matches!(node.kind, NodeKind::Text { .. }));
            for (field, coats) in more.into_iter().flat_map(|node| {
                [
                    ("fills", json!(node.fills)),
                    ("strokes", json!(node.strokes)),
                ]
            }) {
                changes.insert(field.into(), coats);
            }
            changes.insert("name".into(), "Shape".into());
        }
        if !ops.is_empty() || spots.len() == 1 {
            ops.push(Operation::UpdateNode {
                clip,
                node: group,
                changes,
            });
        }
        ops
    }

    /// Makes one path of a combined group, with the ids of what was in it gone.
    pub fn flatten(&self, id: Id, within: f64) -> Vec<Operation> {
        let combined = self
            .spot(id)
            .is_some_and(|spot| spot.node.combined().is_some());
        let area = combined.then(|| self.area_of(id, within / 4.0)).flatten();
        let points = area.map(|area| combine::path(&area, within));
        match points.filter(|points| !points.is_empty() && points.fits()) {
            Some(points) => {
                let clip = self.clip.id;
                let inside = self.spot(id).map_or(&[][..], |spot| spot.node.children());
                let gone = inside.iter().map(|child| Operation::DeleteNode {
                    clip,
                    node: child.id,
                });
                gone.chain(self.reshape(id, &points, Map::new())).collect()
            }
            None => Vec::new(),
        }
    }

    /// Makes a node the path through these points of the graphic. Its box becomes the one around them,
    /// and `more` is changed with it.
    pub fn reshape(&self, id: Id, points: &Points, more: Map<String, Value>) -> Vec<Operation> {
        let Some(spot) = self.spot(id).filter(|spot| !spot.locked) else {
            return Vec::new();
        };
        let Some(back) = spot.to_graphic.inverse() else {
            return Vec::new();
        };
        let own = points.mapped(|p| back.apply(p));
        let bounds = Path::parse(&own.data()).ok().and_then(|path| path.bounds());
        let Some(bounds) = bounds else {
            return Vec::new();
        };
        let mut shape = self.shape(spot);
        shape.given = [true, true];
        shape.size = [bounds.width, bounds.height].map(|side| side.max(LEAST_SIDE));
        let corner = [bounds.x, bounds.y];
        let target = spot.to_graphic.apply(corner);
        let held = held(spot, &spot.room, shape.size, shape.given);
        let spot_held = Spot {
            node: held.as_ref().unwrap_or(spot.node),
            ..spot.clone()
        };
        let into = (spot.room, spot.around);
        let drift = self.drift(spot);
        let mut changes = self.settle_in(&spot_held, &shape, [0.0, 0.0], target, into, drift);
        if let Some(held) = &held {
            changes.plain.insert("pin".into(), json!(held.pin));
        }
        let data = own.mapped(|p| sub(p, corner)).data();
        let kind = json!({ "type": "path", "data": data, "view": shape.size });
        changes.plain.insert("kind".into(), kind);
        changes.plain.extend(more);
        self.write(spot.node, changes)
    }

    /// Drags a handle of a node. `handle` is -1, 0 or 1 on each axis; the opposite side stays, or
    /// the middle with `centered`. `by` is how far the pointer went in the graphic.
    pub fn resize(
        &self,
        id: Id,
        handle: [i8; 2],
        by: [f64; 2],
        uniform: bool,
        centered: bool,
    ) -> Vec<Operation> {
        let Some(spot) = self.spot(id).filter(|s| !s.locked && !is_mark(s.node)) else {
            return Vec::new();
        };
        let Some(back) = direction(spot.to_graphic).inverse() else {
            return Vec::new();
        };
        let side = handle.map(f64::from);
        let twice = if centered { 2.0 } else { 1.0 };
        let grown = times(back.apply(by), side).map(|v| v * twice);
        let size = spot.size;
        let mut factor = [0, 1].map(|i| match size[i] > TINY {
            true => ((size[i] + grown[i]) / size[i]).max(LEAST_SIDE / size[i].max(LEAST_SIDE)),
            false => 1.0,
        });
        let corner = handle[0] != 0 && handle[1] != 0;
        if corner && (uniform || keeps_shape(&spot.node.kind)) {
            // As far as the pointer went along the diagonal.
            let whole = size[0] * size[0] + size[1] * size[1];
            let along = grown[0] * size[0] + grown[1] * size[1];
            let both = if whole > TINY {
                1.0 + along / whole
            } else {
                1.0
            };
            factor = [both.max(0.01); 2];
        }
        let at = match centered {
            true => [0.5, 0.5],
            false => side.map(|v| (1.0 - v) / 2.0),
        };
        let shape = self.scaled(spot, factor, corner);
        let target = spot.to_graphic.apply(times(at, size));
        self.write(spot.node, self.finish(spot, &shape, at, target))
    }

    fn finish(&self, spot: &Spot<'_>, shape: &Shape, at: [f64; 2], target: [f64; 2]) -> Changes {
        let mut changes = self.settle(spot, shape, at, target);
        if let NodeKind::Path { view: None, .. } = &spot.node.kind
            && shape.size != spot.size
        {
            // From now on the drawing follows its box.
            let view = spot.size.map(|side| side.max(LEAST_SIDE));
            changes.plain.insert("kind".into(), json!({ "view": view }));
        }
        // A size of its own takes the place of the one that the row gave it.
        let mut grow = spot.node.grow;
        let same = |i: usize| (shape.size[i] - spot.size[i]).abs() < TINY;
        (grow.x, grow.y) = (grow.x && same(0), grow.y && same(1));
        if grow != spot.node.grow {
            changes.plain.insert("grow".into(), json!(grow));
        }
        changes
    }

    /// The shape a node has when it gets larger or smaller. `letters` lets text grow with its box;
    /// without it only the box changes.
    fn scaled(&self, spot: &Spot<'_>, factor: [f64; 2], letters: bool) -> Shape {
        let mut shape = self.shape(spot);
        let size = spot.size;
        let least = |given| spot.room.least(spot.node, given);
        match &spot.node.kind {
            NodeKind::Group { .. } => {
                shape.scale = times(shape.scale, factor);
            }
            NodeKind::Text { content, fit, .. } => {
                if letters {
                    let least = least(shape.given);
                    shape.size = [0, 1].map(|i| (size[i] * factor[i]).max(least[i]));
                    shape.text_size = shape.text_size.map(|size| (size * factor[0]).max(1.0));
                    return shape;
                }
                if factor[0] != 1.0 {
                    shape.given[0] = true;
                    shape.size[0] = (size[0] * factor[0]).max(least(shape.given)[0]);
                }
                if factor[1] != 1.0 {
                    shape.given[1] = true;
                    shape.size[1] = (size[1] * factor[1]).max(least(shape.given)[1]);
                }
                if *fit == TextFit::Grow {
                    let text = (self.measure)(content, spot.text_scale, shape.size[0]);
                    let own = if shape.given[1] { shape.size[1] } else { 0.0 };
                    shape.size[1] = own.max(text[1]);
                }
            }
            _ => {
                shape.given = [true, true];
                let least = least(shape.given);
                shape.size = [0, 1].map(|i| (size[i] * factor[i]).max(least[i]));
            }
        }
        shape
    }

    /// Makes several nodes larger or smaller together. `anchor` stays where it is.
    pub fn scale_all(&self, ids: &[Id], factor: f64, anchor: [f64; 2]) -> Vec<Operation> {
        let factor = factor.clamp(0.01, 100.0);
        let about = Affine::scale(factor, factor).about(anchor);
        let spots = self.placed_spots(ids).into_iter();
        let scaled = spots.flat_map(|spot| {
            let shape = self.scaled(spot, [factor, factor], true);
            let middle = [0.5, 0.5];
            let target = about.apply(spot.to_graphic.apply(times(middle, spot.size)));
            self.write(spot.node, self.finish(spot, &shape, middle, target))
        });
        scaled.collect()
    }
}

#[derive(Debug, Default)]
struct Changes {
    /// Of what can be animated.
    keyed: Vec<(P, KeyValue)>,
    plain: Map<String, Value>,
}

/// The node with another pin, if it cannot have this size in `room` with its own.
fn held(spot: &Spot<'_>, room: &Room, shown: [f64; 2], given: [bool; 2]) -> Option<Node> {
    let pin = room.pin_for(spot.node, shown, given);
    (pin != spot.node.pin).then(|| Node {
        pin,
        ..spot.node.clone()
    })
}

/// What a node shows in itself instead of beside it.
fn lent(node: &Node) -> impl Iterator<Item = Id> + use<> {
    let shown = match &node.kind {
        NodeKind::Device(device) => device.shown(),
        _ => None,
    };
    node.matte.map(|matte| matte.node).into_iter().chain(shown)
}

fn is_mark(node: &Node) -> bool {
    matches!(node.kind, NodeKind::Mark(_))
}

fn inner_room(node: &Node, size: [f64; 2], frame: [f64; 2]) -> Room {
    let stacked = matches!(&node.kind, NodeKind::Group { stack: Some(_), .. });
    let given = [node.width, node.height];
    Room {
        designed: (!stacked).then_some(given),
        actual: [0, 1].map(|i| given[i].map_or(frame[i], |_| size[i])),
    }
}

/// Their corners change both sides alike: letters and pictures look wrong otherwise.
fn keeps_shape(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Text { .. }
            | NodeKind::Image { .. }
            | NodeKind::Group { .. }
            | NodeKind::Device(_)
    )
}

/// The same turn between -180 and 180 degrees, without the dust of arithmetic.
fn tidy_angle(degrees: f64) -> f64 {
    let turned = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    (turned * 1e6).round() / 1e6
}
