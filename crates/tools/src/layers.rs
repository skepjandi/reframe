//! The parts of a graphic as layers: pictures in them, groups, masks, lining up, what covers what, and
//! which of them the user has locked.

use std::collections::BTreeMap;

use reframe_core::canvas::Background;
use reframe_core::graphic::arrange::{Area, Arranger, Axis, Edge};
use reframe_core::graphic::layout::Moment;
use reframe_core::graphic::{Graphic, ImageFit, Node, NodeKind};
use reframe_core::keyframe::{KeyValue, KeyframeTrack};
use reframe_core::motion::{Animation, Motions};
use reframe_core::property::PropertyPath;
use reframe_core::{AssetKind, Clip, ClipKind, Id, Operation, Project, Rgba, Ticks};
use reframe_session::state::EditorState;
use reframe_vector::svg::Media;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::graphic::{Work, around, part};

/// A picture without a size is as large as this part of the graphic, at most.
const USUAL: f64 = 0.6;
/// A part counts as covered when so much of it lies under another one.
const COVERED: f64 = 0.5;
const MOST_COVERS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Side {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    SpreadAcross,
    SpreadDown,
}

/// The pictures of the project and their sizes.
pub fn media(state: &EditorState) -> Media {
    let assets = state.project().assets.iter();
    let pictures = assets.filter(|asset| asset.kind == AssetKind::Image);
    let sizes = pictures.map(|asset| {
        let info = state.asset_info(asset.id);
        let size = info.map(|info| [info.width, info.height].map(f64::from));
        let known = size.filter(|[w, h]| *w > 0.0 && *h > 0.0);
        (asset.id.0, known.unwrap_or([100.0, 100.0]))
    });
    sizes.collect()
}

/// `given` as a picture of the project.
fn picture(media: &Media, given: &str) -> Result<u64> {
    let number = given.trim_start_matches("media:").parse().ok();
    number
        .filter(|id| media.contains_key(id))
        .ok_or_else(|| ToolError::unknown("picture", given, media.keys().map(u64::to_string)))
}

/// Whether every picture in a drawing is one of the project.
pub fn known(media: &Media, drawn: &Graphic) -> Result<()> {
    let mut wrong = None;
    drawn.visit(&mut |node| {
        if let NodeKind::Image { asset, .. } = node.kind {
            wrong = wrong.or((!media.contains_key(&asset.0)).then_some(asset));
        }
    });
    match wrong {
        Some(asset) => picture(media, &asset.to_string()).map(drop),
        None => Ok(()),
    }
}

/// Runs `f` with the graphic as it is at rest, in the size it has in its picture.
pub fn arranged<T>(
    project: &Project,
    clip: &Clip,
    f: impl FnOnce(&Arranger<'_>) -> T,
) -> Option<T> {
    let motions = Motions::rest();
    let moment = Moment {
        keyframes: &clip.keyframes,
        time: Ticks::ZERO,
        motions: &motions,
    };
    let canvas = project.size_around(clip.id).map(f64::from);
    Arranger::new(clip, canvas, moment, &reframe_render::node_text_size).map(|all| f(&all))
}

impl Work<'_> {
    fn arrange<T>(&self, f: impl FnOnce(&Arranger<'_>) -> T) -> Result<T> {
        let made = arranged(self.state.project(), self.clip()?, f);
        made.ok_or_else(|| ToolError::invalid("this clip is no graphic").at("clip"))
    }

    fn all(&mut self, ops: Vec<Operation>) -> Result<()> {
        ops.into_iter().try_for_each(|op| self.op(op))
    }

    fn ids(&self, given: &[String]) -> Result<Vec<Id>> {
        let ids = given.iter().map(|given| Ok(self.node(given, "nodes")?.id));
        let ids: Vec<Id> = ids.collect::<Result<_>>()?;
        if ids.is_empty() {
            return Err(ToolError::invalid("say which parts").at("nodes"));
        }
        Ok(ids)
    }

    fn given_picture(&self, given: &Ref) -> Result<Id> {
        let given = match given {
            Ref::Id(id) => id.to_string(),
            Ref::Name(name) => name.clone(),
        };
        let found = picture(&media(self.state), &given);
        found.map(Id).map_err(|error| error.at("media"))
    }

    /// The group and the place in it for `node` that `above` or `below` names.
    pub(crate) fn beside(
        &self,
        node: Id,
        above: Option<&str>,
        below: Option<&str>,
    ) -> Result<(Option<Id>, usize)> {
        let (other, field, after) = match (above, below) {
            (Some(other), None) => (other, "above", 1),
            (None, Some(other)) => (other, "below", 0),
            _ => return Err(ToolError::invalid("give `above` or `below`").at("above")),
        };
        let other = self.node(other, field)?.id;
        if node == other {
            return Err(ToolError::invalid("that is the same part").at("node"));
        }
        let (parent, order) = around(&self.graphic()?.nodes, None, other)
            .ok_or_else(|| ToolError::invalid("this part is gone").at(field))?;
        // Places are counted without the one that moves.
        let mut order = order.into_iter().filter(|id| *id != node);
        let place = order.position(|id| id == other).unwrap_or(0);
        Ok((parent, place + after))
    }

    pub(crate) fn place(
        &mut self,
        given: &Ref,
        name: Option<&str>,
        [x, y, width, height]: [Option<f64>; 4],
    ) -> Result<()> {
        let asset = self.given_picture(given)?;
        let own = media(self.state).get(&asset.0).copied();
        let [w, h] = own.unwrap_or([100.0, 100.0]);
        let graphic = self.graphic()?;
        let within = [graphic.width, graphic.height];
        let (width, height) = match (width, height) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, width * h / w),
            (None, Some(height)) => (height * w / h, height),
            (None, None) => {
                let by = USUAL * (within[0] / w).min(within[1] / h);
                (w * by, h * by)
            }
        };
        let kind = NodeKind::Image {
            asset,
            fit: ImageFit::Contain,
            corner_radius: 0.0,
        };
        let node = Node {
            name: name.unwrap_or("picture").to_owned(),
            ..Node::new(kind).at(
                x.unwrap_or((within[0] - width) / 2.0),
                y.unwrap_or((within[1] - height) / 2.0),
                width,
                height,
            )
        };
        self.op(Operation::AddNode {
            clip: self.clip,
            parent: None,
            index: None,
            node: Box::new(node),
        })
    }

    pub(crate) fn replace(&mut self, node: &str, media: &Ref) -> Result<()> {
        let asset = self.given_picture(media)?;
        let node = self.node(node, "node")?;
        if !matches!(node.kind, NodeKind::Image { .. }) {
            return Err(ToolError::invalid("this part is no picture").at("node"));
        }
        self.change(node.id, json!({ "kind": { "asset": asset.0 } }))
    }

    pub(crate) fn change(&mut self, node: Id, changes: Value) -> Result<()> {
        let Value::Object(changes) = changes else {
            return Err(ToolError::invalid("this cannot be changed"));
        };
        self.op(Operation::UpdateNode {
            clip: self.clip,
            node,
            changes,
        })
    }

    pub(crate) fn group(&mut self, nodes: &[String], name: Option<&str>) -> Result<()> {
        let ids = self.ids(nodes)?;
        let fresh = Id(self.state.project().next_id());
        let ops = self.arrange(|all| all.group(&ids, fresh))?;
        if ops.is_empty() {
            return Err(ToolError::invalid("these parts cannot be grouped").at("nodes"));
        }
        self.all(ops)?;
        match name {
            Some(name) => self.change(fresh, json!({ "name": name })),
            None => Ok(()),
        }
    }

    pub(crate) fn ungroup(&mut self, node: &str) -> Result<()> {
        let id = self.node(node, "node")?.id;
        let (ops, _) = self.arrange(|all| all.ungroup(&[id]))?;
        if ops.is_empty() {
            return Err(ToolError::invalid("this part is no group").at("node"));
        }
        self.all(ops)
    }

    pub(crate) fn duplicate(&mut self, node: &str, name: Option<&str>) -> Result<()> {
        let node = self.node(node, "node")?;
        let fresh = Id(self.state.project().next_id());
        let still = self.state.project().still_of(self.clip).is_some();
        let (ops, copy) = self.arrange(|all| {
            let mut copied = all.copy(&[node.id]);
            if still {
                copied.animations.clear();
                copied.keyframes.clear();
            }
            // The marks on it and the shape that cuts it come along.
            let place = copied.nodes.iter().position(|one| one.id == node.id);
            let (ops, made) = all.paste(&copied, [0.0, 0.0], fresh);
            (ops, place.and_then(|place| made.get(place).copied()))
        })?;
        let copy = copy.ok_or_else(|| ToolError::invalid("this cannot be copied").at("node"))?;
        self.all(ops)?;
        // Right over the first one, in the same group.
        let (parent, order) = around(&self.graphic()?.nodes, None, node.id)
            .ok_or_else(|| ToolError::invalid("this part is gone").at("node"))?;
        if parent.is_some() {
            let place = order.iter().position(|id| *id == node.id).unwrap_or(0) + 1;
            let ops = self.arrange(|all| all.move_to(copy, parent, place))?;
            self.all(ops)?;
        }
        let usual = format!("{} copy", node.name);
        let name = name.unwrap_or(match node.name.is_empty() {
            true => "copy",
            false => &usual,
        });
        self.change(copy, json!({ "name": name }))
    }

    pub(crate) fn mask(
        &mut self,
        node: &str,
        by: Option<&str>,
        bright: bool,
        invert: bool,
    ) -> Result<()> {
        let node = self.node(node, "node")?;
        let Some(by) = by else {
            if node.matte.is_none() {
                return Err(ToolError::invalid("nothing cuts it").at("node"));
            }
            return self.change(node.id, json!({ "matte": null }));
        };
        let by = self.node(by, "by")?.id;
        if by == node.id {
            return Err(ToolError::invalid("a part cannot cut itself").at("by"));
        }
        // Only a part beside it can cut it.
        let nodes = &self.graphic()?.nodes;
        let place = |id| around(nodes, None, id).map(|(parent, order)| (parent, order.len()));
        if let (Some((parent, _)), Some((other, _))) = (place(node.id), place(by))
            && parent != other
        {
            let order = around(nodes, None, node.id).map(|(_, order)| order);
            let index = order.and_then(|order| order.iter().position(|id| *id == node.id));
            let ops = self.arrange(|all| all.move_to(by, parent, index.unwrap_or(0)))?;
            self.all(ops)?;
        }
        let kind = if bright { "brightness" } else { "alpha" };
        let matte = json!({ "node": by.0, "by": kind, "invert": invert });
        self.change(node.id, json!({ "matte": matte }))
    }

    pub(crate) fn align(&mut self, nodes: &[String], to: Side) -> Result<()> {
        let ids = self.ids(nodes)?;
        let edge = match to {
            Side::Left => Edge::Left,
            Side::Center => Edge::Center,
            Side::Right => Edge::Right,
            Side::Top => Edge::Top,
            Side::Middle => Edge::Middle,
            Side::Bottom => Edge::Bottom,
            Side::SpreadAcross | Side::SpreadDown => {
                if ids.len() < 3 {
                    let reason = "name three or more to spread them";
                    return Err(ToolError::invalid(reason).at("nodes"));
                }
                let across = to == Side::SpreadAcross;
                let axis = if across { Axis::Across } else { Axis::Down };
                let ops = self.arrange(|all| all.distribute(&ids, axis))?;
                return self.all(ops);
            }
        };
        let ops = self.arrange(|all| all.align(&ids, edge))?;
        self.all(ops)
    }
}

// -------------------------------------------------------------------------------- what is where

/// Of each part that shows: its box on the graphic (left, top, width, height) and the parts over most
/// of it, from the nearest.
pub fn places(project: &Project, clip: &Clip) -> BTreeMap<Id, ([f64; 4], Vec<Id>)> {
    let found = arranged(project, clip, |all| {
        let cutters: Vec<Id> = all
            .spots
            .iter()
            .filter_map(|s| s.node.matte)
            .map(|m| m.node)
            .collect();
        // What fills nothing hides nothing, and a group is what is in it.
        let hides = |node: &Node| {
            let filled = node.fill.is_some()
                || matches!(node.kind, NodeKind::Image { .. } | NodeKind::Device(_));
            filled && node.opacity > 0.5 && !cutters.contains(&node.id)
        };
        let above = |index: usize, area: Area| {
            let over = all.spots[index + 1..]
                .iter()
                .filter(|spot| hides(spot.node));
            let over = over.filter(|spot| shared(area, spot.area()) > COVERED);
            over.filter(|spot| !within(all, spot.parent, all.spots[index].node.id))
                .map(|spot| spot.node.id)
                .take(MOST_COVERS)
                .collect()
        };
        let each = all.spots.iter().enumerate().map(|(index, spot)| {
            let area = spot.area();
            let [w, h] = area.size();
            (
                spot.node.id,
                ([area.from[0], area.from[1], w, h], above(index, area)),
            )
        });
        each.collect()
    });
    found.unwrap_or_default()
}

fn within(all: &Arranger<'_>, mut parent: Option<Id>, group: Id) -> bool {
    while let Some(id) = parent {
        if id == group {
            return true;
        }
        parent = all.spot(id).and_then(|spot| spot.parent);
    }
    false
}

/// The part of `area` that lies in `other`.
fn shared(area: Area, other: Area) -> f64 {
    let side = |i: usize| (area.to[i].min(other.to[i]) - area.from[i].max(other.from[i])).max(0.0);
    let [w, h] = area.size();
    side(0) * side(1) / (w * h).max(1e-9)
}

/// Leaves only this part of the graphic, with what is in it and what cuts it, on a ground on which
/// light and dark are seen.
pub fn alone(project: &mut Project, clip: Id, given: &str) -> Result<()> {
    let ground = Rgba::new(0x59, 0x61, 0x6B, 0xFF);
    project.canvas.background = Background::Solid(ground);
    let timeline = &mut project.timeline;
    let tracks = timeline.overlay.iter_mut().chain([&mut timeline.main]);
    let mut clips = tracks.flat_map(|track| &mut track.clips);
    if let Some(ClipKind::Graphic(graphic)) = clips.find(|one| one.id == clip).map(|c| &mut c.kind)
    {
        let id = part(graphic, given)?.id;
        only(&mut graphic.nodes, id);
    }
    Ok(())
}

/// Hides what is not on the way to `id`; whether it is in here.
fn only(nodes: &mut [Node], id: Id) -> bool {
    let holds = |node: &Node| {
        let mut found = false;
        node.visit(&mut |node| found |= node.id == id);
        found
    };
    let Some(index) = nodes.iter().position(holds) else {
        return false;
    };
    let cutter = nodes[index].matte.map(|matte| matte.node);
    for (place, node) in nodes.iter_mut().enumerate() {
        if place != index {
            node.hidden |= Some(node.id) != cutter;
            continue;
        }
        node.hidden = false;
        if node.id != id
            && let NodeKind::Group { children, .. } = &mut node.kind
        {
            only(children, id);
        }
    }
    true
}

// ---------------------------------------------------------------------------------------- locks

type Keys = Vec<(PropertyPath, KeyframeTrack<KeyValue>)>;

/// A layer that the user locked, with all that moves it.
struct Lock {
    clip: Id,
    node: Node,
    animations: Vec<Animation>,
    keys: Keys,
}

/// The layers that no agent may change.
pub struct Locks(Vec<Lock>);

impl Locks {
    pub fn of(project: &Project) -> Locks {
        let tracks = project
            .timeline
            .tracks()
            .flat_map(|(track, _)| &track.clips);
        let stills = project.stills.iter().map(|still| &still.clip);
        let mut locks = Vec::new();
        for clip in tracks.chain(stills) {
            let ClipKind::Graphic(graphic) = &clip.kind else {
                continue;
            };
            graphic.visit(&mut |node| {
                if node.locked {
                    let (animations, keys) = moves(clip, node.id);
                    locks.push(Lock {
                        clip: clip.id,
                        node: node.clone(),
                        animations,
                        keys,
                    });
                }
            });
        }
        Locks(locks)
    }

    /// Refuses what changed one of them. A whole clip may still be cut, moved or taken away.
    pub fn check(&self, after: &Project) -> Result<()> {
        for lock in &self.0 {
            let Some(clip) = after.clip(lock.clip) else {
                continue;
            };
            let ClipKind::Graphic(graphic) = &clip.kind else {
                continue;
            };
            let same = graphic.node(lock.node.id) == Some(&lock.node);
            let (animations, keys) = moves(clip, lock.node.id);
            if !same || animations != lock.animations || keys != lock.keys {
                let name = match lock.node.name.as_str() {
                    "" => lock.node.id.to_string(),
                    name => format!("{name:?}"),
                };
                let reason =
                    format!("the user locked the layer {name}; leave it, or ask them to unlock it");
                return Err(ToolError::new(Code::Refused, reason).at("node"));
            }
        }
        Ok(())
    }
}

fn moves(clip: &Clip, node: Id) -> (Vec<Animation>, Keys) {
    let animations = clip.animations.iter().filter(|a| a.node == Some(node));
    let keys = clip
        .keyframes
        .iter()
        .filter(|(path, _)| matches!(path, PropertyPath::Node { node: of, .. } if *of == node));
    let keys = keys.map(|(path, track)| (path.clone(), track.clone()));
    (animations.cloned().collect(), keys.collect())
}
