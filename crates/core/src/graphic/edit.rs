//! The operations inside a graphic clip. They change a scratch copy, which is validated as a whole
//! afterwards ([`crate::apply`]), so they check only what validation cannot see.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value};

use super::control::Control;
use super::device::{Device, Screen};
use super::{Fit, Graphic, Hold, ImageFit, Node, NodeKind, NodeProperty, Pin, refresh_nodes};
use crate::camera::Camera;
use crate::clip::{Clip, ClipKind};
use crate::op::OpError;
use crate::project::{Asset, AssetKind, Id, Project};
use crate::property::PropertyPath;
use crate::speed::Speed;
use crate::time::Ticks;
use crate::visual::Transform;

fn graphic_of(clip: &mut Clip) -> Result<&mut Graphic, OpError> {
    match &mut clip.kind {
        ClipKind::Graphic(graphic) => Ok(graphic),
        _ => Err(OpError::NotAGraphic(clip.id)),
    }
}

/// The list that holds the node, and where.
fn locate(nodes: &mut Vec<Node>, id: Id) -> Option<(&mut Vec<Node>, usize)> {
    if let Some(index) = nodes.iter().position(|node| node.id == id) {
        return Some((nodes, index));
    }
    nodes
        .iter_mut()
        .find_map(|node| locate(node.children_mut()?, id))
}

fn find(graphic: &mut Graphic, id: Id) -> Result<&mut Node, OpError> {
    let (list, index) = locate(&mut graphic.nodes, id).ok_or(OpError::MissingNode(id))?;
    Ok(&mut list[index])
}

/// The nodes directly in `parent`, or in the graphic itself.
fn inside(graphic: &mut Graphic, parent: Option<Id>) -> Result<&mut Vec<Node>, OpError> {
    match parent {
        None => Ok(&mut graphic.nodes),
        Some(id) => find(graphic, id)?
            .children_mut()
            .ok_or(OpError::NotAGroup(id)),
    }
}

fn insert(
    graphic: &mut Graphic,
    parent: Option<Id>,
    index: Option<usize>,
    node: Node,
) -> Result<(), OpError> {
    let list = inside(graphic, parent)?;
    let index = index.unwrap_or(list.len());
    if index > list.len() {
        return Err(OpError::Invalid("node index"));
    }
    list.insert(index, node);
    Ok(())
}

/// Ids of nodes that come from outside only tell them apart, so none may stand for two.
pub(crate) fn adopt(nodes: &mut [Node], alloc: &mut dyn FnMut() -> Id) -> Result<(), OpError> {
    let mut seen = HashSet::new();
    let mut twice = false;
    super::visit_nodes_mut(nodes, &mut |node| {
        twice |= node.id.0 != 0 && !seen.insert(node.id);
    });
    if twice {
        return Err(OpError::Invalid("node ids: one is used twice"));
    }
    refresh_nodes(nodes, alloc, &mut BTreeMap::new());
    Ok(())
}

/// [`adopt`] for a whole graphic, whose controls go along.
pub(crate) fn adopt_graphic(
    graphic: &mut Graphic,
    alloc: &mut dyn FnMut() -> Id,
) -> Result<(), OpError> {
    let mut given: Vec<Id> = Vec::new();
    graphic.visit(&mut |node| given.push(node.id));
    adopt(&mut graphic.nodes, alloc)?;
    let mut renames = BTreeMap::new();
    let mut given = given.into_iter();
    graphic.visit(&mut |node| {
        if let Some(old) = given.next().filter(|old| old.0 != 0) {
            renames.insert(old, node.id);
        }
    });
    graphic.rename_targets(&renames);
    graphic.tidy_controls();
    Ok(())
}

pub(crate) fn set_control(clip: &mut Clip, name: &str, value: &Value) -> Result<(), OpError> {
    if let ClipKind::Page(_) = &clip.kind {
        return crate::page::change(clip, |page| page.with_control(name, value));
    }
    graphic_of(clip)?.set_control(name, value)?;
    tidy(clip);
    Ok(())
}

pub(crate) fn set_controls(clip: &mut Clip, controls: &[Control]) -> Result<(), OpError> {
    let graphic = graphic_of(clip)?;
    graphic.controls = controls.to_vec();
    let count = graphic.controls.len();
    graphic.tidy_controls();
    if graphic.controls.len() != count {
        return Err(OpError::Invalid("a control points at nothing"));
    }
    Ok(())
}

/// Forgets what refers to nodes and properties that are gone.
fn tidy(clip: &mut Clip) {
    fn mattes(nodes: &mut Vec<Node>) {
        let beside: HashSet<Id> = nodes.iter().map(|node| node.id).collect();
        // A mark without what it marks is nothing.
        nodes.retain(|node| match &node.kind {
            NodeKind::Mark(mark) => beside.contains(&mark.on),
            _ => true,
        });
        for node in nodes {
            node.matte = node.matte.filter(|matte| beside.contains(&matte.node));
            if let NodeKind::Device(device) = &mut node.kind
                && device.shown().is_some_and(|shown| !beside.contains(&shown))
            {
                device.screen = None;
            }
            if let Some(children) = node.children_mut() {
                mattes(children);
            }
        }
    }
    if let ClipKind::Graphic(graphic) = &mut clip.kind {
        mattes(&mut graphic.nodes);
        graphic.tidy_controls();
    }
    let mut keyframes = std::mem::take(&mut clip.keyframes);
    keyframes.retain(|path, _| clip.has_property(path));
    clip.keyframes = keyframes;
    crate::motion::edit::tidy(clip);
}

pub(crate) fn add(
    clip: &mut Clip,
    parent: Option<Id>,
    index: Option<usize>,
    node: Node,
) -> Result<(), OpError> {
    insert(graphic_of(clip)?, parent, index, node)
}

/// Changes the named fields and keeps the others: a JSON merge patch (RFC 7396), in which `null`
/// puts a field back to its default. An object of another `type` replaces the old one whole.
pub(crate) fn update(clip: &mut Clip, id: Id, changes: &Map<String, Value>) -> Result<(), OpError> {
    let refused = |why: &str| Err(OpError::BadNode(why.to_owned()));
    if changes.contains_key("id") {
        return refused("a node keeps its id");
    }
    if changes
        .get("kind")
        .is_some_and(|k| k.get("children").is_some())
    {
        return refused("children are added, moved and deleted one by one");
    }
    let node = find(graphic_of(clip)?, id)?;
    let children = node.children_mut().map(std::mem::take).unwrap_or_default();
    let bad = |e: serde_json::Error| OpError::BadNode(e.to_string());
    let mut value = serde_json::to_value(&*node).map_err(bad)?;
    merge(&mut value, &Value::Object(changes.clone()));
    let mut changed: Node = serde_json::from_value(value).map_err(bad)?;
    if !names(changes, &["kind", "content", "spans"]) {
        keep_spans(node, &mut changed);
    }
    if !matches!(
        changed.kind,
        NodeKind::Rectangle { .. } | NodeKind::Image { .. }
    ) {
        changed.corners = None;
    }
    if !matches!(changed.kind, NodeKind::Image { .. }) {
        changed.photo = None;
    }
    match changed.children_mut() {
        Some(slot) => *slot = children,
        None if children.is_empty() => {}
        None => return refused("a group with children cannot become something else"),
    }
    let moved = [changed.x - node.x, changed.y - node.y];
    *node = changed;
    let position = PropertyPath::Node {
        node: id,
        property: NodeProperty::Position,
    };
    clip.shift_keys(&position, moved);
    tidy(clip);
    Ok(())
}

fn names(changes: &Map<String, Value>, path: &[&str]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return true;
    };
    match changes.get(*first) {
        Some(Value::Object(inner)) => names(inner, rest),
        Some(_) => true,
        None => false,
    }
}

/// The looks of single words stay on them when only the words change.
fn keep_spans(old: &Node, new: &mut Node) {
    if let (NodeKind::Text { content: old, .. }, NodeKind::Text { content: new, .. }) =
        (&old.kind, &mut new.kind)
        && old.text != new.text
        && !old.spans.is_empty()
    {
        let text = std::mem::replace(&mut new.text, old.text.clone());
        new.set_text(&text);
    }
}

pub(crate) fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(fields) = patch else {
        *target = patch.clone();
        return;
    };
    let other_type = fields
        .get("type")
        .is_some_and(|kind| target.get("type") != Some(kind));
    if other_type || !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(object) = target else {
        return;
    };
    for (name, value) in fields {
        if value.is_null() {
            object.remove(name);
        } else {
            merge(object.entry(name.clone()).or_insert(Value::Null), value);
        }
    }
}

/// Puts nodes, with what is in them, at another place in the tree, one above the other.
pub(crate) fn relocate(
    clip: &mut Clip,
    ids: &[Id],
    parent: Option<Id>,
    index: Option<usize>,
) -> Result<(), OpError> {
    let graphic = graphic_of(clip)?;
    // Taken out first, so a group cannot be put into itself: it is not there to be found.
    let mut taken = Vec::with_capacity(ids.len());
    for id in ids {
        let (list, at) = locate(&mut graphic.nodes, *id).ok_or(OpError::MissingNode(*id))?;
        taken.push(list.remove(at));
    }
    for (above, mut node) in taken.into_iter().enumerate() {
        if parent.is_some() {
            // Only the topmost nodes have these.
            (node.safe, node.depth) = (false, 1.0);
        }
        insert(graphic, parent, index.map(|index| index + above), node)?;
    }
    tidy(clip);
    Ok(())
}

pub(crate) fn delete(clip: &mut Clip, id: Id) -> Result<(), OpError> {
    let graphic = graphic_of(clip)?;
    let (list, at) = locate(&mut graphic.nodes, id).ok_or(OpError::MissingNode(id))?;
    list.remove(at);
    tidy(clip);
    Ok(())
}

pub(crate) fn resize(
    clip: &mut Clip,
    width: f64,
    height: f64,
    fit: Option<Fit>,
) -> Result<(), OpError> {
    let graphic = graphic_of(clip)?;
    (graphic.width, graphic.height) = (width, height);
    graphic.fit = fit.unwrap_or(graphic.fit);
    Ok(())
}

/// Puts what a video, photo, sticker, text or graphic clip shows on the screen of a device.
pub(crate) fn put_on_device(p: &mut Project, id: Id, device: Device) -> Result<(), OpError> {
    let whole = |node: Node, [w, h]: [f64; 2]| Node {
        pin: Pin {
            x: Hold::Stretch,
            y: Hold::Stretch,
        },
        ..node.at(0.0, 0.0, w, h)
    };
    let refused = |why| Err(OpError::Invalid(why));
    let canvas = [p.canvas.width, p.canvas.height].map(f64::from);
    let clip = p.clip(id).ok_or(OpError::MissingClip(id))?;
    if matches!(clip.kind, ClipKind::Text(_)) {
        convert(p, id)?;
    } else {
        leave_media(p, id)?;
    }
    let (device_id, group_id) = (p.alloc_id(), p.alloc_id());
    crate::apply_helpers::with_clip_result(p, id, |clip| {
        let with = |screen| Node {
            id: device_id,
            ..Node::new(NodeKind::Device(Box::new(Device {
                screen: Some(screen),
                ..device.clone()
            })))
        };
        let graphic = match &mut clip.kind {
            ClipKind::Media { asset } | ClipKind::Sticker { asset } => {
                if clip.speed.reverse || clip.speed.curve.is_some() {
                    return refused("device: a screen plays at one speed, forwards");
                }
                let screen = Screen::Media {
                    asset: *asset,
                    from: clip.trim_in,
                    speed: clip.speed.rate.to_f64(),
                    fit: ImageFit::Cover,
                };
                Graphic {
                    nodes: vec![whole(with(screen), canvas)],
                    ..Graphic::new(canvas[0], canvas[1])
                }
            }
            ClipKind::Graphic(graphic) => {
                let size = [graphic.width, graphic.height];
                let mut nodes = std::mem::take(&mut graphic.nodes);
                for node in &mut nodes {
                    // Only what is topmost has these.
                    (node.safe, node.depth) = (false, 1.0);
                }
                let shown = Node {
                    id: group_id,
                    ..Node::group(nodes)
                };
                let screen = with(Screen::Node { node: group_id });
                Graphic {
                    camera: Camera::default(),
                    nodes: vec![whole(shown, size), whole(screen, size)],
                    ..(**graphic).clone()
                }
            }
            _ => return refused("device: only what has a picture can be on a screen"),
        };
        clip.kind = ClipKind::Graphic(Box::new(graphic));
        (clip.trim_in, clip.speed) = (Ticks::ZERO, Speed::default());
        clip.transform.crop = Default::default();
        tidy(clip);
        Ok(())
    })
}

pub(crate) fn film(clip: &mut Clip, camera: Camera) -> Result<(), OpError> {
    graphic_of(clip)?.camera = camera;
    Ok(())
}

/// Prepares a clip that plays a file for becoming a graphic, which cannot have what only a recording
/// has. Nothing that changes how it looks is dropped in silence.
fn leave_media(p: &mut Project, id: Id) -> Result<(), OpError> {
    let clip = p.clip(id).ok_or(OpError::MissingClip(id))?;
    let worked_on =
        clip.stabilization.is_some() || clip.deflicker.is_some() || clip.slowmo || clip.cutout;
    if worked_on {
        return Err(OpError::Invalid(
            "graphic: switch off stabilization, flicker removal, smooth slow motion and the cutout first",
        ));
    }
    if clip.captions.is_some() {
        return Err(OpError::Invalid(
            "graphic: extract the sound first, its captions go with it",
        ));
    }
    crate::links::loosen(p, id)
}

/// Turns a text, sticker or photo clip into a graphic of one node that looks the same.
pub(crate) fn convert(p: &mut Project, id: Id) -> Result<(), OpError> {
    let refused = |why| Err(OpError::Invalid(why));
    leave_media(p, id)?;
    let node_id = p.alloc_id();
    let canvas = [p.canvas.width, p.canvas.height].map(f64::from);
    let assets = std::mem::take(&mut p.assets);
    let result = crate::apply_helpers::with_clip_result(p, id, |clip| {
        let mut graphic = match &clip.kind {
            ClipKind::Text(content) => {
                // These go by the size of the letters, which only the font knows.
                let plain = Transform {
                    anchor_x: 0.5,
                    anchor_y: 0.5,
                    crop: Default::default(),
                    ..clip.transform
                };
                if clip.mask.is_some() || clip.transform != plain {
                    return refused("conversion: remove the crop, mask and anchor first");
                }
                let text = Node {
                    x: canvas[0] / 2.0,
                    y: canvas[1] / 2.0,
                    ..Node::text((**content).clone())
                };
                Graphic {
                    nodes: vec![text],
                    ..Graphic::new(canvas[0], canvas[1])
                }
            }
            ClipKind::Sticker { asset } => sticker(&assets, *asset)?,
            ClipKind::Media { asset } if is_picture(&assets, *asset) => {
                // The crop of a photo is a part of the photo, that of a graphic one of the canvas.
                if clip.transform.crop != Default::default() {
                    return refused("conversion: remove the crop first");
                }
                let whole = Pin {
                    x: Hold::Stretch,
                    y: Hold::Stretch,
                };
                let photo = Node {
                    pin: whole,
                    ..Node::new(NodeKind::Image {
                        asset: *asset,
                        fit: ImageFit::Contain,
                        corner_radius: 0.0,
                    })
                };
                Graphic {
                    nodes: vec![photo.at(0.0, 0.0, canvas[0], canvas[1])],
                    ..Graphic::new(canvas[0], canvas[1])
                }
            }
            _ => return refused("conversion: only text, stickers and photos become graphics"),
        };
        graphic.nodes[0].id = node_id;
        clip.kind = ClipKind::Graphic(Box::new(graphic));
        (clip.trim_in, clip.speed) = (Ticks::ZERO, Speed::default());
        for (path, property) in [
            (PropertyPath::TextColor, NodeProperty::TextColor),
            (PropertyPath::TextWeight, NodeProperty::TextWeight),
        ] {
            if let Some(track) = clip.keyframes.remove(&path) {
                let node = node_id;
                clip.keyframes
                    .insert(PropertyPath::Node { node, property }, track);
            }
        }
        Ok(())
    });
    p.assets = assets;
    result
}

fn is_picture(assets: &[Asset], id: Id) -> bool {
    let mut assets = assets.iter();
    assets.any(|asset| asset.id == id && asset.kind == AssetKind::Image)
}

fn sticker(assets: &[Asset], id: Id) -> Result<Graphic, OpError> {
    let asset = assets
        .iter()
        .find(|asset| asset.id == id)
        .ok_or(OpError::MissingAsset(id))?;
    let facts = asset.facts.as_ref();
    let known = facts.filter(|facts| facts.width > 0 && facts.height > 0);
    let Some((width, height)) = known.map(|facts| (facts.width, facts.height)) else {
        return Err(OpError::Invalid(
            "conversion: the size of the picture is not known",
        ));
    };
    let (width, height) = (f64::from(width), f64::from(height));
    let picture = Node {
        pin: Pin {
            x: Hold::Scale,
            y: Hold::Scale,
        },
        ..Node::new(NodeKind::Image {
            asset: id,
            fit: ImageFit::Stretch,
            corner_radius: 0.0,
        })
    };
    Ok(Graphic {
        fit: Fit::Own,
        camera: Camera::default(),
        nodes: vec![picture.at(0.0, 0.0, width, height)],
        ..Graphic::new(width, height)
    })
}
