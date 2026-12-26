//! Groups, copies and styles.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{Affine, Arranger, Room, Shape, Spot, is_mark, tidy_angle, times};
use crate::graphic::layout::TEXT_WRAP;
use crate::graphic::{Node, NodeKind, NodeProperty, Pin, refresh_nodes};
use crate::keyframe::{KeyValue, KeyframeTrack};
use crate::motion::Animation;
use crate::op::Operation;
use crate::project::Id;
use crate::property::PropertyPath;

/// Nodes on their way to another place, with what moves them.
#[derive(Debug, Clone, PartialEq)]
pub struct Copied {
    /// Placed as in the graphic itself, whatever group they were in.
    pub nodes: Vec<Node>,
    pub animations: Vec<Animation>,
    pub keyframes: BTreeMap<PropertyPath, KeyframeTrack<KeyValue>>,
}

/// How a node looks, without what it is.
const LOOKS: [&str; 10] = [
    "fill", "stroke", "fills", "strokes", "corners", "shadow", "opacity", "blend", "blur", "hand",
];
/// What the style of a text is made of, besides its words.
const NOT_STYLE: [&str; 4] = ["text", "spans", "area", "path"];

impl<'a> Arranger<'a> {
    /// The list a node is in, and its place there. Hidden ones count.
    fn beside(&self, id: Id) -> Option<(Option<Id>, usize)> {
        fn find(nodes: &[Node], parent: Option<Id>, id: Id) -> Option<(Option<Id>, usize)> {
            if let Some(index) = nodes.iter().position(|node| node.id == id) {
                return Some((parent, index));
            }
            let mut inner = nodes.iter();
            inner.find_map(|node| find(node.children(), Some(node.id), id))
        }
        find(&self.graphic.nodes, None, id)
    }

    /// What the nodes in `group` are in, and the map from there to the graphic. Outside of all
    /// groups it depends on the depth.
    fn inside(&self, group: Option<Id>, depth: f64) -> Option<(Room, Affine)> {
        let Some(id) = group else {
            return Some((self.top_room(), self.lens(depth)));
        };
        let spot = self.spot(id)?;
        let room = super::inner_room(spot.node, spot.size, self.frame);
        Some((room, spot.to_graphic))
    }

    /// The shape with which a node looks the same in a group that lies like `around`.
    fn reshaped(&self, spot: &Spot<'_>, around: Affine) -> Shape {
        let old = self.shape(spot);
        let Some(back) = around.inverse() else {
            return old;
        };
        let local = back.after(spot.to_graphic);
        let across = local.a.hypot(local.b);
        let down = match across > 1e-9 {
            true => (local.a * local.d - local.b * local.c) / across,
            false => 0.0,
        };
        let by = spot.shrink * spot.scaled;
        // A skew, from a group that is stretched and turned, is lost: a node has none.
        let shape = Shape {
            scale: match by > 1e-9 {
                true => [across / by, down / by],
                false => old.scale,
            },
            rotation: tidy_angle(local.b.atan2(local.a).to_degrees() - spot.turned),
            ..old.clone()
        };
        let same = |a: f64, b: f64| (a - b).abs() < 1e-7;
        let kept = same(shape.rotation, old.rotation)
            && same(shape.scale[0], old.scale[0])
            && same(shape.scale[1], old.scale[1]);
        if kept { old } else { shape }
    }

    /// The changes that keep a node where it is seen while it goes into another group.
    fn rehome(&self, spot: &Spot<'a>, room: Room, around: Affine) -> Vec<Operation> {
        let sized = [spot.node.width, spot.node.height].map(|side| side.is_some());
        let held = super::held(spot, &room, spot.size, sized);
        let pin = held.as_ref().map(|node| node.pin);
        let spot = &Spot {
            node: held.as_ref().unwrap_or(spot.node),
            ..spot.clone()
        };
        let same = |a: f64, b: f64| (a - b).abs() < 1e-7;
        let mut shape = self.reshaped(spot, around);
        if let NodeKind::Text { content, .. } = &spot.node.kind
            && !shape.given[0]
        {
            // Its lines broke at the width of its old group, and would now break elsewhere.
            let wrap = room.actual[0] * TEXT_WRAP;
            let text = (self.measure)(content, spot.text_scale, wrap);
            if !same(text[0], spot.size[0]) {
                shape.given[0] = true;
                shape.size[0] = spot.size[0].ceil() + 1.0;
            }
        }
        let middle = [0.5, 0.5];
        let target = spot.to_graphic.apply(times(middle, spot.size));
        // What its old group did to its place stays behind; what its animations do goes along.
        let into = (room, around);
        let mut changes = self.settle_in(spot, &shape, middle, target, into, spot.offset);
        // The size that shows is written anew where a pin made it differ.
        let given = [spot.node.width, spot.node.height];
        let sides = room.written_size(spot.node, spot.size);
        for (i, side) in ["width", "height"].into_iter().enumerate() {
            if given[i].is_some_and(|given| !same(given, sides[i])) {
                changes.plain.insert(side.into(), sides[i].into());
            }
        }
        if let Some(pin) = pin {
            changes.plain.insert("pin".into(), serde_json::json!(pin));
        }
        // All keys of its place go along, not only the one at this moment.
        let is = self.place(spot.node);
        let moved = changes
            .keyed
            .iter()
            .find_map(|(property, value)| match value {
                KeyValue::Point { point } if *property == NodeProperty::Position => Some(*point),
                _ => None,
            });
        if let Some([x, y]) = moved {
            changes
                .keyed
                .retain(|(property, _)| *property != NodeProperty::Position);
            let (x, y) = (spot.node.x + x - is[0], spot.node.y + y - is[1]);
            changes.plain.insert("x".into(), x.into());
            changes.plain.insert("y".into(), y.into());
        }
        self.write(spot.node, changes)
    }

    /// How large a group is that has no size of its own, with these in it, when it lies like `inner`.
    fn reach(&self, spots: &[&Spot<'a>], inner: Affine) -> [f64; 2] {
        let Some(back) = inner.inverse() else {
            return [0.0, 0.0];
        };
        let ends = spots.iter().map(|spot| {
            let shape = self.reshaped(spot, inner);
            let at = times([0.5, 0.5], spot.size);
            let middle = back.apply(spot.to_graphic.apply(at));
            let turned = self.turn(spot, &shape).apply(at);
            [0, 1].map(|i| middle[i] - turned[i] - spot.offset[i] + spot.size[i] * spot.shrink)
        });
        ends.fold([0.0, 0.0], |a: [f64; 2], b| {
            [a[0].max(b[0]), a[1].max(b[1])]
        })
    }

    /// Puts nodes into a new group that gets the id `fresh`, the next one of the project.
    pub fn group(&self, ids: &[Id], fresh: Id) -> Vec<Operation> {
        let ids = self.with_companions(ids);
        let all = self.free_spots(&ids);
        let spots = self.placed_spots(&ids);
        let Some(top) = spots.last() else {
            return Vec::new();
        };
        let Some((parent, index)) = self.beside(top.node.id) else {
            return Vec::new();
        };
        let depth = self.depth(top);
        let Some((room, around)) = self.inside(parent, depth) else {
            return Vec::new();
        };
        let Some(back) = around.inverse() else {
            return Vec::new();
        };
        let corners = spots.iter().flat_map(|spot| {
            let [w, h] = spot.size;
            let map = back.after(spot.to_graphic);
            [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|corner| map.apply(corner))
        });
        let Some(area) = super::Area::around(corners) else {
            return Vec::new();
        };
        let first = spots[0].node.pin;
        let same = |pin: fn(Pin) -> crate::graphic::Hold| {
            let all = spots.iter().all(|spot| pin(spot.node.pin) == pin(first));
            if all { pin(first) } else { Default::default() }
        };
        // A text that is as wide as its words has to stay free to grow, and the group with it.
        let loose = spots.iter().any(|spot| grows(spot.node));
        let inner_map = around.after(Affine::translate(area.from[0], area.from[1]));
        let size = match loose {
            true => self.reach(&spots, inner_map),
            false => area.size(),
        };
        let size = size.map(|side| side.max(super::LEAST_SIDE));
        let mut group = Node {
            name: "Group".into(),
            depth: if parent.is_none() { depth } else { 1.0 },
            pin: Pin {
                x: same(|pin| pin.x),
                y: same(|pin| pin.y),
            },
            ..Node::new(NodeKind::Group {
                combine: None,
                stack: None,
                clip: false,
                children: Vec::new(),
            })
        };
        group.pin = room.pin_for(&group, size, [!loose; 2]);
        [group.x, group.y] = room.written(&group, area.from, size, [!loose; 2]);
        let sides = room.written_size(&group, size);
        if !loose {
            (group.width, group.height) = (Some(sides[0]), Some(sides[1]));
        }
        let clip = self.clip.id;
        let inner = Room {
            designed: Some(sides.map(|side| (!loose).then_some(side))),
            actual: if loose { room.actual } else { size },
        };
        let mut ops = vec![Operation::AddNode {
            clip,
            parent,
            index: Some(index + 1),
            node: Box::new(group),
        }];
        ops.push(Operation::MoveNodes {
            clip,
            nodes: all.iter().map(|spot| spot.node.id).collect(),
            parent: Some(fresh),
            index: None,
        });
        for spot in &spots {
            ops.extend(self.rehome(spot, inner, inner_map));
        }
        ops
    }

    /// Takes groups apart. What was in them stays where it is seen. Gives the nodes that were set
    /// free.
    pub fn ungroup(&self, ids: &[Id]) -> (Vec<Operation>, Vec<Id>) {
        let clip = self.clip.id;
        let (mut ops, mut freed) = (Vec::new(), Vec::new());
        // From the top, so that the places of those below stay right.
        for spot in self.free_spots(ids).into_iter().rev() {
            let NodeKind::Group { children, .. } = &spot.node.kind else {
                continue;
            };
            let Some((parent, index)) = self.beside(spot.node.id) else {
                continue;
            };
            let depth = self.depth(spot);
            let Some((room, around)) = self.inside(parent, depth) else {
                continue;
            };
            ops.push(Operation::MoveNodes {
                clip,
                nodes: children.iter().map(|child| child.id).collect(),
                parent,
                index: Some(index + 1),
            });
            for child in children {
                if let Some(inner) = self.spot(child.id).filter(|s| !is_mark(s.node)) {
                    ops.extend(self.rehome(inner, room, around));
                }
                let strength = spot.node.opacity * child.opacity;
                if (strength - child.opacity).abs() > 1e-9 {
                    ops.push(update(clip, child.id, [("opacity", strength.into())]));
                }
                if parent.is_none() && depth != 1.0 {
                    ops.push(update(clip, child.id, [("depth", depth.into())]));
                }
                freed.push(child.id);
            }
            ops.push(Operation::DeleteNode {
                clip,
                node: spot.node.id,
            });
        }
        (ops, freed)
    }

    /// Puts a node into another group, or elsewhere in its own, where it stays as it is seen. Its
    /// marks go along.
    pub fn move_to(&self, id: Id, parent: Option<Id>, index: usize) -> Vec<Operation> {
        let clip = self.clip.id;
        let before = self.beside(id).map(|(parent, _)| parent);
        if before == Some(parent) {
            return vec![Operation::MoveNode {
                clip,
                node: id,
                parent,
                index: Some(index),
            }];
        }
        let nodes = self.with_companions(&[id]);
        let nodes: Vec<Id> = match self.spot(id) {
            Some(_) => self.in_order(&nodes),
            None => nodes,
        };
        let mut ops = vec![Operation::MoveNodes {
            clip,
            nodes: nodes.clone(),
            parent,
            index: Some(index),
        }];
        let depth = self.spot(id).map_or(1.0, |spot| self.depth(spot));
        if let Some((room, around)) = self.inside(parent, depth) {
            if parent.is_none() && depth != 1.0 {
                let moved = nodes.iter();
                ops.extend(moved.map(|id| update(clip, *id, [("depth", depth.into())])));
            }
            let spots = nodes.iter().filter_map(|id| self.spot(*id));
            for spot in spots.filter(|spot| !is_mark(spot.node)) {
                ops.extend(self.rehome(spot, room, around));
            }
        }
        ops
    }

    /// In the order they lie above each other.
    fn in_order(&self, ids: &[Id]) -> Vec<Id> {
        let spots = self.spots.iter().map(|spot| spot.node.id);
        spots.filter(|id| ids.contains(id)).collect()
    }

    pub fn delete(&self, ids: &[Id]) -> Vec<Operation> {
        let clip = self.clip.id;
        let free = self.free(ids).into_iter();
        free.map(|node| Operation::DeleteNode { clip, node })
            .collect()
    }

    /// Copies of nodes, from the bottom to the top.
    pub fn copy(&self, ids: &[Id]) -> Copied {
        let top = self.top_room();
        let ids = &self.with_companions(ids);
        let spots = self.free_spots(ids);
        let nodes = spots.iter().map(|spot| {
            let mut node = spot.node.clone();
            if spot.parent.is_some() {
                node.depth = self.depth(spot);
            }
            if spot.parent.is_some() && !is_mark(&node) {
                for op in self.rehome(spot, top, self.lens(node.depth)) {
                    if let Operation::UpdateNode { changes, .. } = op {
                        node = merged(&node, &changes).unwrap_or(node);
                    }
                }
            }
            // Its mask stays behind, unless it is copied too.
            node.matte = node.matte.filter(|matte| ids.contains(&matte.node));
            if let NodeKind::Device(device) = &mut node.kind
                && device.shown().is_some_and(|shown| !ids.contains(&shown))
            {
                device.screen = None;
            }
            node
        });
        let nodes: Vec<Node> = nodes.collect();
        let mut within = Vec::new();
        for node in &nodes {
            node.visit(&mut |node| within.push(node.id));
        }
        let animations = self.clip.animations.iter();
        let animations = animations.filter(|a| a.node.is_some_and(|node| within.contains(&node)));
        let of = |path: &&PropertyPath| matches!(path, PropertyPath::Node { node, .. } if within.contains(node));
        let keyframes = self.clip.keyframes.iter();
        let keyframes = keyframes.filter(|(path, _)| of(path));
        Copied {
            nodes,
            animations: animations.cloned().collect(),
            keyframes: keyframes
                .map(|(path, track)| (path.clone(), track.clone()))
                .collect(),
        }
    }

    /// Adds copies on top of everything, moved by so much. `fresh` is the next id of the project.
    /// Gives the new nodes; [`Arranger::move_to`] puts them into a group.
    pub fn paste(&self, copied: &Copied, by: [f64; 2], fresh: Id) -> (Vec<Operation>, Vec<Id>) {
        let clip = self.clip.id;
        if copied.nodes.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let mut nodes = copied.nodes.clone();
        for node in &mut nodes {
            (node.x, node.y) = (node.x + by[0], node.y + by[1]);
            // Not inside of a group, not even on the way.
            (node.safe, node.depth) = (false, 1.0);
        }
        // Added in a group, so that marks and masks among them find each other, and taken out of it.
        let mut together = vec![Node::new(NodeKind::Group {
            combine: None,
            stack: None,
            clip: false,
            children: nodes,
        })];
        let node = Box::new(together[0].clone());
        // The ids the project is going to give, to say what the animations are of.
        let mut next = fresh.0;
        let mut renames = BTreeMap::new();
        let mut alloc = || {
            next += 1;
            Id(next - 1)
        };
        refresh_nodes(&mut together, &mut alloc, &mut renames);
        let made: Vec<Id> = together[0].children().iter().map(|node| node.id).collect();
        let mut ops = vec![
            Operation::AddNode {
                clip,
                parent: None,
                index: None,
                node,
            },
            Operation::MoveNodes {
                clip,
                nodes: made.clone(),
                parent: None,
                index: None,
            },
            Operation::DeleteNode { clip, node: fresh },
        ];
        for (node, id) in copied.nodes.iter().zip(&made) {
            if node.safe || node.depth != 1.0 {
                let own = [("safe", node.safe.into()), ("depth", node.depth.into())];
                ops.push(update(clip, *id, own));
            }
        }
        for (path, track) in &copied.keyframes {
            let PropertyPath::Node { node, property } = path else {
                continue;
            };
            let Some(node) = renames.get(node).copied() else {
                continue;
            };
            let top = made.contains(&node);
            for key in track.keys() {
                let value = match key.value {
                    KeyValue::Point { point } if top => KeyValue::Point {
                        point: [point[0] + by[0], point[1] + by[1]],
                    },
                    other => other,
                };
                ops.push(Operation::SetKeyframe {
                    clip,
                    path: PropertyPath::Node {
                        node,
                        property: *property,
                    },
                    time: key.time,
                    value,
                    interpolation: key.interpolation,
                });
            }
        }
        let mut animations = copied.animations.clone();
        let known: Vec<Id> = animations.iter().map(|animation| animation.id).collect();
        for animation in &mut animations {
            animation.node = animation.node.and_then(|node| renames.get(&node).copied());
            // One that waited for something that was not copied begins by itself.
            if animation
                .after
                .is_some_and(|after| !known.contains(&after.animation))
            {
                animation.after = None;
                animation.delay = animation.delay.max(crate::time::Ticks::ZERO);
            }
        }
        if !animations.is_empty() {
            ops.push(Operation::AddAnimations { clip, animations });
        }
        (ops, made)
    }

    /// The look of a node, for [`Arranger::restyle`].
    pub fn style(&self, id: Id) -> Option<Map<String, Value>> {
        let node = self.graphic.node(id)?;
        let Ok(Value::Object(all)) = serde_json::to_value(node) else {
            return None;
        };
        let look = |field: &str| {
            (
                field.to_owned(),
                all.get(field).cloned().unwrap_or_default(),
            )
        };
        let mut style: Map<String, Value> = LOOKS.into_iter().map(look).collect();
        if let NodeKind::Image { .. } = node.kind {
            // How it is cropped is not a look.
            let photo = node.photo.as_deref().cloned().unwrap_or_default();
            style.insert("photo".into(), photo.color_changes());
        }
        let kind = &all["kind"];
        if let Some(radius) = kind.get("corner_radius") {
            style.insert("corner_radius".into(), radius.clone());
        }
        if let NodeKind::Text { .. } = node.kind
            && let Value::Object(content) = &kind["content"]
        {
            let mut content = content.clone();
            content.retain(|field, _| !NOT_STYLE.contains(&field.as_str()));
            style.insert("content".into(), content.into());
        }
        Some(style)
    }

    /// Gives nodes the look of another one, as far as they can have it.
    pub fn restyle(&self, ids: &[Id], style: &Map<String, Value>) -> Vec<Operation> {
        let clip = self.clip.id;
        let restyled = self.free_spots(ids).into_iter().map(|spot| {
            let kind = &spot.node.kind;
            let text = matches!(kind, NodeKind::Text { .. });
            let shape = matches!(
                kind,
                NodeKind::Rectangle { .. }
                    | NodeKind::Ellipse {}
                    | NodeKind::Polygon { .. }
                    | NodeKind::Path { .. }
                    | NodeKind::Mark(_)
            );
            let round = matches!(kind, NodeKind::Rectangle { .. } | NodeKind::Image { .. });
            let from_text = style.contains_key("content");
            let mut changes = Map::new();
            for (field, value) in style {
                match field.as_str() {
                    // A text has no fill of its own to give.
                    "fills" | "strokes" if matches!(kind, NodeKind::Mark(_)) => {}
                    "fill" | "stroke" | "fills" | "strokes" if shape && !from_text => {
                        changes.insert(field.clone(), value.clone());
                    }
                    "fill" | "stroke" | "fills" | "strokes" => {}
                    "corners" if !round => {}
                    "photo" if !matches!(kind, NodeKind::Image { .. }) => {}
                    "content" if text => {
                        changes.insert("kind".into(), serde_json::json!({ "content": value }));
                    }
                    "corner_radius" if round => {
                        let radius = serde_json::json!({ "corner_radius": value });
                        changes.insert("kind".into(), radius);
                    }
                    "content" | "corner_radius" => {}
                    "hand" if matches!(kind, NodeKind::Group { .. } | NodeKind::Particles(_)) => {}
                    // Painted for this one thing.
                    "brush" => {}
                    _ => {
                        changes.insert(field.clone(), value.clone());
                    }
                }
            }
            Operation::UpdateNode {
                clip,
                node: spot.node.id,
                changes,
            }
        });
        restyled.collect()
    }
}

/// Whether it is as wide as the words in it.
fn grows(node: &Node) -> bool {
    node.width.is_none()
        && match &node.kind {
            NodeKind::Text { .. } => true,
            NodeKind::Group { children, .. } => children.iter().any(grows),
            _ => false,
        }
}

fn update<const N: usize>(clip: Id, node: Id, fields: [(&str, Value); N]) -> Operation {
    let changes = fields.map(|(field, value)| (field.to_owned(), value));
    Operation::UpdateNode {
        clip,
        node,
        changes: Map::from_iter(changes),
    }
}

fn merged(node: &Node, changes: &Map<String, Value>) -> Option<Node> {
    let mut value = serde_json::to_value(node).ok()?;
    crate::graphic::edit::merge(&mut value, &Value::Object(changes.clone()));
    serde_json::from_value(value).ok()
}
