//! A picture in a graphic: cropping it on the player, and looking at it as it was.
//!
//! While a picture is cropped the player shows all of it, and where the crop is. Everything that is done
//! until the crop is closed is one step back.

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::photo::{MAX_STRAIGHTEN, Photo};
use reframe_core::graphic::{Graphic, ImageFit, Node, NodeKind, NodeProperty as P};
use reframe_core::property::PropertyPath;
use reframe_core::visual::{Adjustments, CropRect};
use reframe_core::{ClipKind, Id, Operation, Project, ProjectKind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

use super::BoxJson;
use super::shown::boxed;

/// The least that is left of a picture, as a part of it.
const LEAST: f64 = 0.02;

/// The picture that is being cropped.
#[derive(Debug, Clone, Copy)]
pub(super) struct Open {
    pub node: Id,
    /// The page is as large as the picture, and gets as large as the crop.
    page: bool,
    /// Tells one time of cropping from the next, for the way back.
    since: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CropJson {
    pub node: u64,
    /// All of the picture, on the canvas.
    pub frame: BoxJson,
    /// What is cut off, as parts of it.
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub straighten: f64,
    /// What is left, in pixels of the file.
    pub size: [u32; 2],
}

/// A part of a picture that is changed, for its handles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartJson {
    /// `circle`, `linear` and so on.
    pub shape: String,
    /// On the canvas.
    pub place: BoxJson,
    pub feather: f64,
    pub invert: bool,
    /// By hand, and so without handles.
    pub painted: bool,
}

/// Where a part of a picture goes, on the canvas.
#[derive(Debug, Clone, Copy, Default)]
pub struct PartEdit {
    pub middle: Option<[f64; 2]>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub rotation: Option<f64>,
    pub feather: Option<f64>,
}

/// How the crop changes.
#[derive(Debug, Clone, Copy, Default)]
pub struct CropEdit {
    pub left: Option<f64>,
    pub top: Option<f64>,
    pub right: Option<f64>,
    pub bottom: Option<f64>,
    /// Width by height, in pixels.
    pub ratio: Option<f64>,
}

/// The picture with the crop that it shows, in a box that has just that.
fn settled(node: &Node, file: [f64; 2]) -> Option<Node> {
    let NodeKind::Image { fit, .. } = node.kind else {
        return None;
    };
    let size = [node.width?, node.height?];
    let photo = node.photo.as_deref().cloned().unwrap_or_default();
    let seen = photo.lie(file, size, fit).seen;
    let crop = photo.seen_crop(file, size, fit);
    let mut node = moved(node, seen);
    node.photo = Some(Box::new(Photo {
        crop,
        focus: [0.5; 2],
        ..photo
    }));
    Some(node)
}

/// The node in a part of its box: left, top, width and height. It turns about the same point as before.
fn moved(node: &Node, [left, top, width, height]: [f64; 4]) -> Node {
    let (w, h) = (node.width.unwrap_or(width), node.height.unwrap_or(height));
    let pivot = |share: f64, side: f64, from: f64, new: f64| {
        ((share * side - from) / new.max(1e-6)).clamp(-10.0, 10.0)
    };
    Node {
        x: node.x + left,
        y: node.y + top,
        width: Some(width),
        height: Some(height),
        pivot_x: pivot(node.pivot_x, w, left, width),
        pivot_y: pivot(node.pivot_y, h, top, height),
        ..node.clone()
    }
}

/// Another crop of a settled picture, which stays where it is.
fn cropped(node: &Node, crop: CropRect) -> Node {
    let photo = node.photo.as_deref().cloned().unwrap_or_default();
    let (w, h) = (node.width.unwrap_or(1.0), node.height.unwrap_or(1.0));
    let old = photo.crop;
    let whole = [
        w / (1.0 - old.left - old.right),
        h / (1.0 - old.top - old.bottom),
    ];
    let part = [
        (crop.left - old.left) * whole[0],
        (crop.top - old.top) * whole[1],
        (1.0 - crop.left - crop.right) * whole[0],
        (1.0 - crop.top - crop.bottom) * whole[1],
    ];
    Node {
        photo: Some(Box::new(Photo { crop, ..photo })),
        ..moved(node, part)
    }
}

/// The largest part of this shape with the same middle that lies in `crop`; `whole` is the turned picture.
fn shaped(crop: CropRect, ratio: f64, whole: [f64; 2]) -> CropRect {
    let size = [
        (1.0 - crop.left - crop.right) * whole[0],
        (1.0 - crop.top - crop.bottom) * whole[1],
    ];
    let width = size[0].min(size[1] * ratio);
    let spare = [
        (size[0] - width) / 2.0 / whole[0],
        (size[1] - width / ratio) / 2.0 / whole[1],
    ];
    CropRect {
        left: crop.left + spare[0],
        right: crop.right + spare[0],
        top: crop.top + spare[1],
        bottom: crop.bottom + spare[1],
    }
}

/// What makes `old` this node, without its look and children.
fn difference(new: &Node) -> Map<String, Value> {
    let photo = new.photo.as_ref();
    let crop = photo.map_or_else(CropRect::default, |photo| photo.crop);
    let changes = json!({
        "x": new.x, "y": new.y, "width": new.width, "height": new.height,
        "pivot_x": new.pivot_x, "pivot_y": new.pivot_y,
        "photo": {
            "crop": crop,
            "focus": null,
            "turns": photo.map_or(0, |photo| photo.turns),
            "flip_h": photo.is_some_and(|photo| photo.flip_h),
            "flip_v": photo.is_some_and(|photo| photo.flip_v),
            "straighten": photo.map_or(0.0, |photo| photo.straighten),
        },
    });
    match changes {
        Value::Object(changes) => changes,
        _ => Map::new(),
    }
}

/// Finds a node, to change it in a picture that is only shown.
fn node_in(nodes: &mut [Node], id: Id) -> Option<&mut Node> {
    nodes.iter_mut().find_map(|node| {
        if node.id == id {
            return Some(node);
        }
        match &mut node.kind {
            NodeKind::Group { children, .. } => node_in(children, id),
            _ => None,
        }
    })
}

impl EditorState {
    /// The size of the photo of a new project and that of its still, when the photo has more pixels than a
    /// still can.
    pub(crate) fn smaller_than_its_photo(&self) -> Option<([u32; 2], [u32; 2])> {
        let project = self.project();
        let still = project.stills.first()?;
        let first = still.graphic()?.nodes.first()?;
        let photo = self.file_size(first)?.map(|side| side as u32);
        let size = [still.width, still.height];
        let photo_project = project.kind == ProjectKind::Photo;
        (photo_project && photo != size).then_some((photo, size))
    }

    /// The size of the file of a picture, as it is shown.
    pub(crate) fn file_size(&self, node: &Node) -> Option<[f64; 2]> {
        let NodeKind::Image { asset, .. } = node.kind else {
            return None;
        };
        let info = self.assets.get(asset)?;
        let known = info.width > 0 && info.height > 0;
        known.then(|| [f64::from(info.width), f64::from(info.height)])
    }

    /// The width of a picture by its height, as it is turned.
    pub(super) fn photo_ratio(&self, node: &Node) -> Option<f64> {
        let photo = node.photo.as_deref().cloned().unwrap_or_default();
        let [w, h] = photo.turned_size(self.file_size(node)?);
        Some(w / h)
    }

    /// The selected picture, with the map from the pixels of its file to the canvas.
    fn picture_on_canvas(&self) -> Option<(Node, [f64; 2], Affine)> {
        let [id] = self.selected_nodes() else {
            return None;
        };
        let node = self.own_graphic().ok()?.node(*id)?.clone();
        let NodeKind::Image { fit, .. } = node.kind else {
            return None;
        };
        let file = self.file_size(&node)?;
        let photo = node.photo.as_deref()?;
        let place = self.arranger(|arranger, map| {
            let spot = arranger.spot(*id)?;
            let lie = photo.lie(file, spot.size, fit);
            Some(map.after(spot.to_graphic).after(lie.place))
        });
        let place = place.ok()??;
        Some((node, file, place))
    }

    pub(super) fn parts_shown(&self) -> Vec<PartJson> {
        let Some((node, [w, h], place)) = self.picture_on_canvas() else {
            return Vec::new();
        };
        let local = node.photo.iter().flat_map(|photo| &photo.local);
        local
            .map(|part| {
                let mask = &part.mask;
                let size = [mask.width * w, mask.height * h];
                let own = Affine::translate(mask.center_x * w, mask.center_y * h)
                    .after(Affine::rotate(mask.rotation))
                    .after(Affine::translate(-size[0] / 2.0, -size[1] / 2.0));
                PartJson {
                    shape: crate::props::mask_shape_name(&mask.shape).to_owned(),
                    place: boxed(place.after(own), size),
                    feather: mask.feather,
                    invert: mask.invert,
                    painted: part.brush.is_some(),
                }
            })
            .collect()
    }

    /// Moves or sizes a part of the selected picture by its handles. Dragging is one step.
    pub fn place_part(&mut self, index: usize, edit: &PartEdit) -> Result<Outcome> {
        let missing = || AppError::state("select one picture with changed parts first");
        let (mut node, [w, h], place) = self.picture_on_canvas().ok_or_else(missing)?;
        let clip = self.open_clip()?;
        let scale = place.a.hypot(place.b);
        // A mirrored picture turns the other way.
        let mirrored = place.a * place.d - place.b * place.c < 0.0;
        let turned = place.b.atan2(place.a).to_degrees();
        let id = node.id;
        let mut photo = node.photo.take().ok_or_else(missing)?;
        let mask = &mut photo.local.get_mut(index).ok_or_else(missing)?.mask;
        if let Some(middle) = edit.middle {
            let [x, y] = place.inverse().ok_or_else(missing)?.apply(middle);
            mask.center_x = (x / w).clamp(0.0, 1.0);
            mask.center_y = (y / h).clamp(0.0, 1.0);
        }
        let side = |given: f64, whole: f64| (given / scale / whole).clamp(0.01, 10.0);
        if let Some(width) = edit.width {
            mask.width = side(width, w);
        }
        if let Some(height) = edit.height {
            mask.height = side(height, h);
        }
        if let Some(rotation) = edit.rotation {
            let own = rotation - turned;
            let own = if mirrored { -own } else { own };
            mask.rotation = (own + 180.0).rem_euclid(360.0) - 180.0;
        }
        if let Some(feather) = edit.feather {
            mask.feather = feather.clamp(0.0, 100.0);
        }
        let op = Operation::UpdateNode {
            clip,
            node: id,
            changes: Map::from_iter([("photo".to_owned(), json!({ "local": photo.local }))]),
        };
        self.apply_keyed(op, &format!("part:{}:{index}", id.0))?;
        Ok(Outcome::none())
    }

    fn picture_to_crop(&self, id: Id) -> Result<(Node, [f64; 2])> {
        let node = self.own_graphic()?.node(id);
        let node = node.ok_or_else(|| AppError::state("this picture is gone"))?;
        let file = self
            .file_size(node)
            .ok_or_else(|| AppError::state("select a picture to crop"))?;
        let settled = settled(node, file);
        let node = settled.ok_or_else(|| AppError::state("select a picture to crop"))?;
        Ok((node, file))
    }

    fn crop_key(open: &Open) -> String {
        format!("crop:{}:{}", open.node.0, open.since)
    }

    /// Shows all of the selected picture, and where it is cut.
    pub fn open_crop(&mut self, node: Option<Id>) -> Result<Outcome> {
        let id = match (node, self.selected_nodes()) {
            (Some(node), _) => node,
            (None, [node]) => *node,
            _ => return Err(AppError::state("select one picture first")),
        };
        let (node, file) = self.picture_to_crop(id)?;
        let clip = self.clip(self.open_clip()?)?;
        let moves = [P::Position, P::Width, P::Height]
            .into_iter()
            .chain(P::PHOTO);
        let moves = moves.filter(|property| !matches!(property, P::Adjust(_)));
        let mut moves = moves.map(|property| PropertyPath::Node { node: id, property });
        if moves.any(|path| clip.keyframes.contains_key(&path)) {
            let reason = "its place or crop is animated; change that in the list of values";
            return Err(AppError::state(reason));
        }
        if self.arranger(|arranger, _| arranger.spot(id).is_none_or(|spot| spot.locked))? {
            return Err(AppError::state("it is locked or hidden"));
        }
        self.take(vec![id], false);
        let mut open = Open {
            node: id,
            page: false,
            since: self.revision(),
        };
        let still = self.project().still_of(clip.id).cloned();
        if let (ProjectKind::Photo, Some(still)) = (self.project().kind, still)
            && let Some(graphic) = still.graphic()
            && fills(graphic, &node)
        {
            open.page = true;
            let whole = cropped(&node, CropRect::default());
            self.fit_page(&open, &node, &whole, file)?;
        }
        self.drawing.crop = Some(open);
        self.redraw_handles();
        self.request_preview();
        Ok(Outcome::none())
    }

    /// Makes the page as large as `area`, a part of the plane that `node` is in, and puts `node` there.
    fn fit_page(&mut self, open: &Open, node: &Node, area: &Node, file: [f64; 2]) -> Result<()> {
        let clip = self.open_clip()?;
        let still = self.project().still_of(clip);
        let mut still = Box::new(
            still
                .cloned()
                .ok_or_else(|| AppError::state("open a still first"))?,
        );
        let photo = area.photo.as_deref().cloned().unwrap_or_default();
        let [w, h] = photo.cropped_size(file);
        let (w, h) = reframe_core::still::nearest_size(w, h);
        (still.width, still.height) = (w, h);
        let ClipKind::Graphic(graphic) = &mut still.clip.kind else {
            return Err(AppError::state("that is not a graphic"));
        };
        for other in &mut graphic.nodes {
            if other.id == node.id {
                *other = node.clone();
                (other.pivot_x, other.pivot_y) = (0.5, 0.5);
            }
            other.x -= area.x;
            other.y -= area.y;
        }
        graphic.width = area.width.unwrap_or(graphic.width);
        graphic.height = area.height.unwrap_or(graphic.height);
        self.apply_joined(Operation::SetStill { still }, &Self::crop_key(open))?;
        Ok(())
    }

    /// Ends cropping. A page that was as large as its photo gets as large as what is left.
    pub fn close_crop(&mut self) -> Result<Outcome> {
        let Some(open) = self.drawing.crop.take() else {
            return Ok(Outcome::none());
        };
        if open.page {
            let (node, file) = self.picture_to_crop(open.node)?;
            self.fit_page(&open, &node, &node, file)?;
        }
        self.redraw_handles();
        self.request_preview();
        Ok(Outcome::none())
    }

    /// Ends cropping because something else is done.
    pub(crate) fn stop_cropping(&mut self) {
        if let Err(error) = self.close_crop() {
            self.set_error(Some(error.to_string()));
        }
    }

    /// Forgets that a picture was being cropped, for a step back that also takes that back.
    pub(crate) fn forget_crop(&mut self) {
        self.forget_stroke();
        if self.drawing.crop.take().is_some() {
            self.redraw_handles();
        }
    }

    fn opened_crop(&self) -> Result<(Open, Node, [f64; 2])> {
        let open = self.drawing.crop;
        let open = open.ok_or_else(|| AppError::state("no picture is being cropped"))?;
        let (node, file) = self.picture_to_crop(open.node)?;
        Ok((open, node, file))
    }

    fn write_crop(&mut self, open: &Open, node: &Node) -> Result<Outcome> {
        let op = Operation::UpdateNode {
            clip: self.open_clip()?,
            node: node.id,
            changes: difference(node),
        };
        self.apply_joined(op, &Self::crop_key(open))?;
        Ok(Outcome::none())
    }

    /// Moves the edges of the crop. The ones that are given move; with a shape, the others follow.
    pub fn crop_photo(&mut self, edit: &CropEdit) -> Result<Outcome> {
        let (open, node, file) = self.opened_crop()?;
        let photo = node.photo.as_deref().cloned().unwrap_or_default();
        let whole = photo.turned_size(file);
        let old = photo.crop;
        let side = |given: Option<f64>, old: f64, other: f64| {
            let given = given.filter(|v| v.is_finite()).unwrap_or(old);
            given.clamp(0.0, 1.0 - LEAST - other)
        };
        let both = |a: Option<f64>, b: Option<f64>| a.is_some() && b.is_some();
        let mut crop = old;
        // Both together is a move, which has no fixed side.
        let fixed = |moved: bool, now: f64| if moved { 0.0 } else { now };
        crop.left = side(
            edit.left,
            old.left,
            fixed(both(edit.left, edit.right), old.right),
        );
        crop.right = side(edit.right, old.right, crop.left);
        crop.top = side(
            edit.top,
            old.top,
            fixed(both(edit.top, edit.bottom), old.bottom),
        );
        crop.bottom = side(edit.bottom, old.bottom, crop.top);
        if let Some(ratio) = edit.ratio.filter(|v| v.is_finite() && *v > 0.0) {
            let ratio = ratio.clamp(0.02, 50.0);
            let one = |a: Option<f64>, b: Option<f64>| a.is_some() != b.is_some();
            let (across, down) = (one(edit.left, edit.right), one(edit.top, edit.bottom));
            crop = match across || down {
                false => shaped(crop, ratio, whole),
                true => follows(crop, edit, ratio, whole, [across, down]),
            };
        }
        self.write_crop(&open, &cropped(&node, crop))
    }

    /// Turns the picture by a quarter: 1 is clockwise, -1 the other way.
    pub fn turn_photo(&mut self, by: i32) -> Result<Outcome> {
        let (open, node, file) = self.opened_crop()?;
        let mut photo = node.photo.as_deref().cloned().unwrap_or_default();
        let quarters = by.rem_euclid(4);
        photo.turns = ((i32::from(photo.turns) + quarters) % 4) as u8;
        for _ in 0..quarters {
            let old = photo.crop;
            photo.crop = CropRect {
                left: old.bottom,
                top: old.left,
                right: old.top,
                bottom: old.right,
            };
        }
        let mut turned = node.clone();
        if quarters % 2 == 1 {
            let (w, h) = (node.width.unwrap_or(1.0), node.height.unwrap_or(1.0));
            turned = moved(&node, [(w - h) / 2.0, (h - w) / 2.0, h, w]);
        }
        turned.photo = Some(Box::new(photo));
        self.write_turned(&open, &turned, file)
    }

    /// A page that is one with its picture lies under all of it again.
    fn write_turned(&mut self, open: &Open, node: &Node, file: [f64; 2]) -> Result<Outcome> {
        if !open.page {
            return self.write_crop(open, node);
        }
        let whole = cropped(node, CropRect::default());
        self.fit_page(open, node, &whole, file)?;
        Ok(Outcome::none())
    }

    /// Mirrors the picture as it is seen: across, or with `down` upside down.
    pub fn flip_photo(&mut self, down: bool) -> Result<Outcome> {
        let (open, mut node, file) = self.opened_crop()?;
        let mut photo = node.photo.as_deref().cloned().unwrap_or_default();
        let crop = &mut photo.crop;
        match down {
            true => std::mem::swap(&mut crop.top, &mut crop.bottom),
            false => std::mem::swap(&mut crop.left, &mut crop.right),
        }
        // It is mirrored before it is turned.
        match down == (photo.turns % 2 == 0) {
            true => photo.flip_v = !photo.flip_v,
            false => photo.flip_h = !photo.flip_h,
        }
        photo.straighten = 0.0 - photo.straighten;
        node.photo = Some(Box::new(photo));
        self.write_turned(&open, &node, file)
    }

    /// Straightens the picture: by degrees, or so that a line on the canvas becomes level or upright.
    pub fn level_photo(
        &mut self,
        degrees: Option<f64>,
        line: Option<([f64; 2], [f64; 2])>,
    ) -> Result<Outcome> {
        let (open, mut node, _) = self.opened_crop()?;
        let mut photo = node.photo.as_deref().cloned().unwrap_or_default();
        let to = match (degrees, line) {
            (Some(degrees), _) => degrees,
            (None, Some((from, to))) => {
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                if dx.hypot(dy) < 1.0 {
                    return Err(AppError::invalid("draw a longer line"));
                }
                // How far it is from the nearer of level and upright.
                let angle = dy.atan2(dx).to_degrees();
                photo.straighten - (angle - (angle / 90.0).round() * 90.0)
            }
            (None, None) => return Err(AppError::invalid("degrees or a line are needed")),
        };
        photo.straighten = ((to * 100.0).round() / 100.0).clamp(-MAX_STRAIGHTEN, MAX_STRAIGHTEN);
        node.photo = Some(Box::new(photo));
        self.write_crop(&open, &node)
    }

    /// The selected pictures, when `clip` is the open graphic (or not said) and nothing else is selected. The
    /// panels for light, colour and looks then change these, and not the graphic as a whole.
    pub(crate) fn selected_pictures(&self, clip: Option<Id>) -> Vec<Node> {
        let open = self.drawing.clip;
        if open.is_none() || clip.is_some() && clip != open {
            return Vec::new();
        }
        let Ok(graphic) = self.own_graphic() else {
            return Vec::new();
        };
        let nodes = self.drawing.nodes.iter();
        let nodes: Vec<Node> = nodes.filter_map(|id| graphic.node(*id)).cloned().collect();
        let all = nodes.iter();
        match all
            .clone()
            .all(|node| matches!(node.kind, NodeKind::Image { .. }))
        {
            true => nodes,
            false => Vec::new(),
        }
    }

    /// The row of the selected pictures that a property of a clip stands for.
    pub(crate) fn picture_path(&self, clip: Option<Id>, path: &str) -> Option<String> {
        let own = match path.split_once('.')? {
            ("adjust", param) => format!("photo.adjustments.{param}"),
            ("filter", "intensity") => "photo.filter.intensity".to_owned(),
            _ => return None,
        };
        (!self.selected_pictures(clip).is_empty()).then_some(own)
    }

    /// Changes the light and colour of the selected pictures. `None` when there are none: then it is about
    /// the clip.
    pub(crate) fn change_pictures(
        &mut self,
        clip: Option<Id>,
        key: &str,
        change: impl Fn(&mut Photo),
    ) -> Option<Result<Outcome>> {
        let pictures = self.selected_pictures(clip);
        if pictures.is_empty() {
            return None;
        }
        let clip = match self.open_clip() {
            Ok(clip) => clip,
            Err(error) => return Some(Err(error)),
        };
        let ops = pictures.iter().map(|node| {
            let mut photo = node.photo.as_deref().cloned().unwrap_or_default();
            change(&mut photo);
            Operation::UpdateNode {
                clip,
                node: node.id,
                changes: Map::from_iter([("photo".to_owned(), photo.color_changes())]),
            }
        });
        let op = Operation::Batch { ops: ops.collect() };
        let applied = self.apply_keyed(op, &format!("photo:{key}"));
        Some(applied.map(|_| Outcome::none()))
    }

    pub(super) fn crop_shown(&self) -> Option<CropJson> {
        let (open, node, file) = self.opened_crop().ok()?;
        let photo = node.photo.as_deref()?;
        let whole = cropped(&node, CropRect::default());
        let frame = self
            .arranger(|arranger, map| {
                let spot = arranger.spot(open.node)?;
                // The box of the settled picture may begin elsewhere than that of the node.
                let from = [whole.x - spot.node.x, whole.y - spot.node.y];
                let place = Affine::translate(from[0], from[1]);
                let place = map.after(spot.to_graphic).after(place);
                Some(boxed(place, [whole.width?, whole.height?]))
            })
            .ok()??;
        let [w, h] = photo.cropped_size(file).map(|v| v.round() as u32);
        Some(CropJson {
            node: open.node.0,
            frame,
            left: photo.crop.left,
            top: photo.crop.top,
            right: photo.crop.right,
            bottom: photo.crop.bottom,
            straighten: photo.straighten,
            size: [w, h],
        })
    }

    /// Shows the pictures of the graphic without what was done to their colours, until told otherwise.
    pub fn show_original(&mut self, on: bool) {
        if self.drawing.original != on {
            self.drawing.original = on;
            self.request_preview();
        }
    }

    /// Whether [`EditorState::photo_view`] does anything.
    pub(crate) fn changes_pictures(&self) -> bool {
        self.drawing.clip.is_some()
            && (self.drawing.crop.is_some()
                || self.drawing.original
                || self.part_to_show().is_some())
    }

    /// The project as the player shows it while a picture is cropped or compared with what it was.
    pub(crate) fn photo_view(&self, project: &mut Project) {
        let Some(clip) = self.drawing.clip else {
            return;
        };
        let whole = self.opened_crop().ok();
        let whole = whole.map(|(_, node, _)| cropped(&node, CropRect::default()));
        let timeline = &mut project.timeline;
        let tracks = timeline.overlay.iter_mut().chain([&mut timeline.main]);
        let mut clips = tracks.flat_map(|track| &mut track.clips);
        let Some(clip) = clips.find(|own| own.id == clip) else {
            return;
        };
        let ClipKind::Graphic(graphic) = &mut clip.kind else {
            return;
        };
        if let Some(whole) = whole
            && let Some(node) = node_in(&mut graphic.nodes, whole.id)
        {
            *node = whole;
        }
        if let Some((node, part)) = self.part_to_show()
            && let Some(node) = node_in(&mut graphic.nodes, node)
            && let Some(part) = node.photo.as_mut().and_then(|own| own.local.get_mut(part))
        {
            part.adjustments = Adjustments {
                temperature: 80.0,
                tint: 100.0,
                ..Adjustments::default()
            };
        }
        if self.drawing.original {
            plain(&mut graphic.nodes);
        }
    }
}

fn plain(nodes: &mut [Node]) {
    for node in nodes {
        if let Some(photo) = &mut node.photo {
            photo.adjustments = Adjustments::default();
            (photo.filter, photo.lut, photo.cutout) = (None, None, false);
            photo.local.clear();
            photo.repairs.clear();
        }
        if let NodeKind::Group { children, .. } = &mut node.kind {
            plain(children);
        }
    }
}

/// Whether the picture is one with the page.
fn fills(graphic: &Graphic, node: &Node) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1.0;
    let top = graphic.nodes.iter().any(|own| own.id == node.id);
    let straight = node.rotation == 0.0 && node.scale_x == 1.0 && node.scale_y == 1.0;
    let same = near(node.x, 0.0)
        && near(node.y, 0.0)
        && node.width.is_some_and(|w| near(w, graphic.width))
        && node.height.is_some_and(|h| near(h, graphic.height));
    let whole = matches!(node.kind, NodeKind::Image { fit, .. } if fit != ImageFit::Stretch);
    top && straight && same && whole
}

/// A crop of which one side or corner was moved, in a shape. The opposite side stays.
fn follows(
    crop: CropRect,
    edit: &CropEdit,
    ratio: f64,
    whole: [f64; 2],
    [across, down]: [bool; 2],
) -> CropRect {
    let size = [
        (1.0 - crop.left - crop.right) * whole[0],
        (1.0 - crop.top - crop.bottom) * whole[1],
    ];
    let mut width = match (across, down) {
        (true, false) => size[0],
        (false, true) => size[1] * ratio,
        // A corner: as large as the pointer went on the longer way.
        _ => size[0].max(size[1] * ratio),
    };
    // The side that stays, or the middle.
    let room = |low: f64, high: f64, from_low: bool, from_high: bool| match (from_low, from_high) {
        (true, _) => 1.0 - low,
        (_, true) => 1.0 - high,
        _ => 1.0 - (low - high).abs(),
    };
    let (left_stays, right_stays) = (edit.right.is_some(), edit.left.is_some());
    let (top_stays, bottom_stays) = (edit.bottom.is_some(), edit.top.is_some());
    width = width
        .min(room(crop.left, crop.right, left_stays, right_stays) * whole[0])
        .min(room(crop.top, crop.bottom, top_stays, bottom_stays) * whole[1] * ratio);
    let part = [width / whole[0], width / ratio / whole[1]];
    let sides = |low: f64, high: f64, part: f64, low_stays: bool, high_stays: bool| {
        if low_stays {
            return (low, (1.0 - low - part).max(0.0));
        }
        if high_stays {
            return ((1.0 - high - part).max(0.0), high);
        }
        let middle = (low + 1.0 - high) / 2.0;
        let low = (middle - part / 2.0).clamp(0.0, 1.0 - part);
        (low, (1.0 - low - part).max(0.0))
    };
    let (left, right) = sides(crop.left, crop.right, part[0], left_stays, right_stays);
    let (top, bottom) = sides(crop.top, crop.bottom, part[1], top_stays, bottom_stays);
    CropRect {
        left,
        top,
        right,
        bottom,
    }
}
