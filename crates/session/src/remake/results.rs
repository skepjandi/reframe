//! Choosing among the answers, the way back to the picture before, and what is left over. Everything is read
//! from what the files say they were made from, so it is all still there after a restart.

use reframe_core::graphic::NodeKind;
use reframe_core::{AssetKind, How, Id, Operation, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Landing, Scene, Shown, Site, Source, around, choosing, corners, inside, stretched, whole_number,
};
use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

/// How many are shown for one layer.
const MOST_SHOWN: usize = 24;
/// The longer side of a new picture for a box, in pixels.
const LONG: [f64; 2] = [1_024.0, 2_048.0];
/// How much of the design is shown around a new layer, as a part of its size.
const AROUND: f64 = 0.75;

/// How the picture of the selected layer was made, and what can be there instead.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemakeJson {
    /// Empty when it was not generated here.
    pub task: String,
    pub words: String,
    pub model: String,
    /// The box waits for a picture.
    pub empty: bool,
    /// Of the file, in pixels.
    pub size: [u32; 2],
    /// It is shown larger than its pixels, by this much.
    pub stretched: f64,
    pub results: Vec<ResultJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultJson {
    pub asset: u64,
    /// Where the file is.
    pub file: String,
    pub words: String,
    /// The one from before any of them.
    pub original: bool,
    pub shown: bool,
}

fn how_of(project: &Project, asset: Id) -> Option<&How> {
    project.asset(asset)?.made.as_ref()?.how.as_deref()
}

/// The picture that was changed to get this one.
fn base_of(project: &Project, asset: Id) -> Option<Id> {
    let how = how_of(project, asset)?;
    if matches!(how.task.as_str(), "new" | "cutout") {
        return None;
    }
    let base = *how.from.first()?;
    let there = project.asset(base)?;
    (there.kind == AssetKind::Image && base != asset).then_some(base)
}

/// From this picture back to the first, itself included.
fn line(project: &Project, asset: Id) -> Vec<Id> {
    let mut line = vec![asset];
    while let Some(base) = line.last().and_then(|last| base_of(project, *last)) {
        if line.contains(&base) {
            break;
        }
        line.push(base);
    }
    line
}

impl Shown {
    /// How much the box grows for what was added to its file, in its own units.
    pub(super) fn room_for(&self, grown: [u32; 4]) -> [f64; 4] {
        let [fw, fh] = self.file;
        let [l, t, r, b] = grown.map(f64::from);
        let Some(to_box) = self.from_box.inverse() else {
            return [0.0; 4];
        };
        let whole = around(corners([-l, -t, fw + r, fh + b]).map(|p| to_box.apply(p)));
        let old = around(corners([0.0, 0.0, fw, fh]).map(|p| to_box.apply(p)));
        let [w, h] = self.room;
        let more = [-whole[0], -whole[1], whole[2] - w, whole[3] - h];
        let added = [
            old[0] - whole[0],
            old[1] - whole[1],
            whole[2] - old[2],
            whole[3] - old[3],
        ];
        [0, 1, 2, 3].map(|i| {
            if added[i] > 1e-6 {
                more[i].max(0.0)
            } else {
                0.0
            }
        })
    }
}

impl EditorState {
    /// The layer as it was before its picture was made, and how that was done.
    pub(super) fn before(&self, shown: &Shown) -> Result<(Shown, How)> {
        let none = || AppError::state("the picture it was made from is not there any more");
        let how = how_of(self.project(), shown.asset).cloned();
        let how = how.ok_or_else(|| AppError::state("this picture was not made here"))?;
        let base = base_of(self.project(), shown.asset).ok_or_else(none)?;
        Ok((self.with_picture(shown, base).ok_or_else(none)?, how))
    }

    /// The same layer with a picture that this one was made from, or one that was made from it.
    fn with_picture(&self, shown: &Shown, asset: Id) -> Option<Shown> {
        let project = self.project();
        if asset == shown.asset {
            return Some(shown.clone());
        }
        let info = self.assets.get(asset)?;
        if info.missing || info.width == 0 || info.height == 0 {
            return None;
        }
        let size = [info.width, info.height];
        let mut own = shown.clone();
        own.asset = asset;
        if let NodeKind::Image { asset: there, .. } = &mut own.node.kind {
            *there = asset;
        }
        let back = base_of(project, shown.asset) == Some(asset);
        let forth = base_of(project, asset) == Some(shown.asset);
        let grown = match (back, forth) {
            (true, _) => how_of(project, shown.asset)?.grown,
            (_, true) => how_of(project, asset)?.grown,
            // Another answer to the same wish.
            _ => [0; 4],
        };
        if grown != [0; 4] {
            let changes = match back {
                true => {
                    let [l, t, ..] = grown.map(f64::from);
                    let old = [l, t, l + f64::from(size[0]), t + f64::from(size[1])];
                    let to_box = shown.from_box.inverse()?;
                    let [w, h] = shown.room;
                    let seen = around(corners(old).map(|p| to_box.apply(p)));
                    let seen = inside(seen, [0.0, 0.0, w, h]);
                    if seen[2] - seen[0] < 1.0 || seen[3] - seen[1] < 1.0 {
                        return None;
                    }
                    let by = [-seen[0], -seen[1], seen[2] - w, seen[3] - h];
                    let part = around(corners(seen).map(|p| shown.from_box.apply(p)));
                    let part = [part[0] - l, part[1] - t, part[2] - l, part[3] - t];
                    stretched(&shown.node, &shown.photo, by, [w, h], size, part)
                }
                false => {
                    let by = shown.room_for(grown);
                    let [w, h] = shown.room;
                    let wanted = [-by[0], -by[1], w + by[2], h + by[3]];
                    let wanted = around(corners(wanted).map(|p| shown.from_box.apply(p)));
                    let [l, t, ..] = grown.map(f64::from);
                    let wanted = [wanted[0] + l, wanted[1] + t, wanted[2] + l, wanted[3] + t];
                    stretched(&shown.node, &shown.photo, by, [w, h], size, wanted)
                }
            };
            own.change(&changes);
        }
        let room = [own.node.width?, own.node.height?];
        own.resize(room, size)?;
        Some(own)
    }

    /// What `node` shows, by the files that belong to its picture: from the first one on.
    fn answers(&self, asset: Id) -> Vec<Id> {
        let project = self.project();
        let mut before = line(project, asset);
        before.reverse();
        before.pop();
        let own = how_of(project, asset);
        let group = own.map_or(0, |how| how.group);
        let mut list = before;
        for other in &project.assets {
            let how = other.made.as_ref().and_then(|made| made.how.as_deref());
            let beside = group != 0 && how.is_some_and(|how| how.group == group);
            let after = base_of(project, other.id) == Some(asset);
            if (other.id == asset || beside || after) && !list.contains(&other.id) {
                list.push(other.id);
            }
        }
        let extra = list.len().saturating_sub(MOST_SHOWN);
        // The first and the newest stay.
        list.drain(1..=extra);
        list
    }

    /// Shows another answer, or the picture from before, in a layer of the open graphic.
    pub fn show_result(&mut self, node: Id, asset: Id) -> Result<Outcome> {
        let clip = self.open_clip()?;
        let mut shown = self.picture_layer(clip, node)?;
        let was = shown.asset;
        if asset == was {
            return Ok(Outcome::none());
        }
        let gone = || AppError::missing("this picture is not there any more");
        if !self.answers(was).contains(&asset) {
            return Err(gone());
        }
        let line = line(self.project(), was);
        let steps: Vec<Id> = match line.iter().position(|own| *own == asset) {
            Some(at) => line[1..=at].to_vec(),
            None => vec![asset],
        };
        for step in steps {
            shown = self.with_picture(&shown, step).ok_or_else(gone)?;
        }
        let now = shown.node;
        let mut changes = json!({ "kind": { "asset": asset } });
        let own = self.picture_layer(clip, node)?.node;
        if (own.x, own.y, own.width, own.height) != (now.x, now.y, now.width, now.height) {
            let crop = now.photo.as_deref().map(|photo| photo.crop);
            let crop = crop.unwrap_or_default();
            changes = json!({
                "kind": { "asset": asset }, "pin": now.pin,
                "x": now.x, "y": now.y, "width": now.width, "height": now.height,
                "photo": { "crop": { "left": crop.left, "top": crop.top, "right": crop.right, "bottom": crop.bottom } },
            });
        }
        let changes = changes.as_object().cloned().unwrap_or_default();
        let landing = Landing::Swap {
            clip,
            node,
            was,
            changes: Default::default(),
        };
        let op = Operation::UpdateNode {
            clip,
            node,
            changes,
        };
        self.apply_joined(op, &choosing(&landing))?;
        Ok(Outcome::none())
    }

    /// A new picture for a box that waits for one, or instead of one that was made.
    pub(super) fn in_place(
        &self,
        source: &mut Source,
        clip: Id,
        node: Id,
        site: &Site,
    ) -> Result<()> {
        let gone = || AppError::missing(format!("there is no layer {node} in this graphic"));
        let own = self.graphic_of(clip)?.node(node).ok_or_else(gone)?;
        let NodeKind::Image { asset, .. } = own.kind else {
            return Err(AppError::invalid("that layer is no picture"));
        };
        if own.locked {
            return Err(AppError::state("the layer is locked"));
        }
        let how = how_of(self.project(), asset);
        if site.again {
            let how = how.ok_or_else(|| AppError::state("this picture was not made here"))?;
            source.group = Some(how.group).filter(|group| *group != 0);
        }
        source.landing = Landing::Swap {
            clip,
            node,
            was: asset,
            changes: Default::default(),
        };
        let area = self.with_arranger(self.project(), clip, |arranger, map| {
            let area = arranger.spot(node)?.area();
            let corners = corners([area.from[0], area.from[1], area.to[0], area.to[1]]);
            Some(around(corners.map(|p| map.apply(p))))
        })?;
        let [l, t, r, b] = area.ok_or_else(|| AppError::state("the layer is hidden"))?;
        let (w, h) = ((r - l).max(1.0), (b - t).max(1.0));
        let long = w.max(h);
        let by = long.clamp(LONG[0], LONG[1]) / long;
        let side = |side: f64| whole_number((side * by).round(), 8_192).max(64);
        source.wanted = Some([side(w), side(h)]);
        if site.around {
            let size = self.project().size_around(clip);
            let more = [w * AROUND, h * AROUND];
            let part = [l - more[0], t - more[1], r + more[0], b + more[1]];
            let part = inside(part, [0.0, 0.0, f64::from(size[0]), f64::from(size[1])]);
            let part = super::pixels(part, size);
            let part = part.ok_or_else(|| AppError::state("the layer is not in the picture"))?;
            let still = self.project().still_of(clip);
            source.scene = Some(Box::new(Scene {
                project: match still {
                    Some(still) => still.as_project(self.project(), None),
                    None => self.project().clone(),
                },
                root: self.root().to_path_buf(),
                time: still.map_or(self.playhead, |_| reframe_core::Ticks::ZERO),
                part,
            }));
        }
        Ok(())
    }

    /// Pictures that were made and are nowhere in use, and from which nothing that is used was made.
    fn left_over(&self) -> Vec<Id> {
        let project = self.project();
        let made = project.assets.iter().filter(|own| {
            own.kind == AssetKind::Image && own.made.as_ref().is_some_and(|made| made.how.is_some())
        });
        let unused = |asset: Id| {
            let mut trial = project.clone();
            reframe_core::apply(&mut trial, Operation::RemoveAsset { asset }).is_ok()
        };
        let (unused, _): (Vec<Id>, Vec<Id>) = made.map(|own| own.id).partition(|id| unused(*id));
        let needed: Vec<Id> = project
            .assets
            .iter()
            .filter(|own| !unused.contains(&own.id))
            .flat_map(|own| line(project, own.id))
            .collect();
        unused
            .into_iter()
            .filter(|id| !needed.contains(id))
            .collect()
    }

    /// How many answers nobody took, and how many bytes they fill.
    pub fn unused_results(&self) -> Outcome {
        let unused = self.left_over();
        let bytes = |id: &Id| {
            let file = self.media_path(*id).ok()?;
            Some(std::fs::metadata(file).ok()?.len())
        };
        let bytes: u64 = unused.iter().filter_map(bytes).sum();
        Outcome::data(json!({ "count": unused.len(), "bytes": bytes }))
    }

    /// Deletes them, with their files.
    pub fn delete_unused_results(&mut self) -> Result<Outcome> {
        let unused = self.left_over();
        if unused.is_empty() {
            return Ok(Outcome::none());
        }
        let files = unused.iter().filter_map(|id| self.media_path(*id).ok());
        let files: Vec<_> = files.collect();
        let remove = |asset: &Id| Operation::RemoveAsset { asset: *asset };
        self.batch(unused.iter().map(remove).collect())?;
        for file in files {
            std::fs::remove_file(&file)
                .map_err(|error| AppError::io(file.display().to_string(), error))?;
        }
        Ok(Outcome::none())
    }

    /// For the selected picture of the open graphic.
    pub(crate) fn remake_shown(&self) -> Option<RemakeJson> {
        let [node] = self.selected_nodes() else {
            return None;
        };
        let clip = self.open_clip().ok()?;
        let own = self.graphic_of(clip).ok()?.node(*node)?;
        let NodeKind::Image { asset, .. } = own.kind else {
            return None;
        };
        if asset.0 == 0 {
            return Some(RemakeJson {
                empty: true,
                ..RemakeJson::default()
            });
        }
        let project = self.project();
        let made = project.asset(asset)?.made.as_ref();
        let answers = self.answers(asset);
        let results = answers.iter().filter_map(|id| {
            let own = project.asset(*id)?;
            let words = own.made.as_ref().map(|made| made.prompt.clone());
            Some(ResultJson {
                asset: id.0,
                file: self.root().join(&own.path).display().to_string(),
                words: words.unwrap_or_default(),
                original: base_of(project, *id).is_none() && how_of(project, *id).is_none(),
                shown: *id == asset,
            })
        });
        let info = self.assets.get(asset);
        let place = self.on_file(own).ok().map(|(place, _)| place);
        let larger = place.map_or(0.0, |own| (own.a * own.d - own.b * own.c).abs().sqrt());
        Some(RemakeJson {
            task: how_of(project, asset).map_or_else(String::new, |how| how.task.clone()),
            words: made.map(|made| made.prompt.clone()).unwrap_or_default(),
            model: made.map(|made| made.model.clone()).unwrap_or_default(),
            empty: false,
            size: info.map_or([0; 2], |info| [info.width, info.height]),
            stretched: larger,
            results: match answers.len() {
                0 | 1 => Vec::new(),
                _ => results.collect(),
            },
        })
    }
}

impl Shown {
    /// Takes over changes as [`stretched`] writes them.
    fn change(&mut self, changes: &Value) {
        let number = |value: &Value| value.as_f64().unwrap_or_default();
        self.node.x = number(&changes["x"]);
        self.node.y = number(&changes["y"]);
        self.node.width = changes["width"].as_f64();
        self.node.height = changes["height"].as_f64();
        self.node.pin = serde_json::from_value(changes["pin"].clone()).unwrap_or(self.node.pin);
        let crop = &changes["photo"]["crop"];
        self.photo.crop.left = number(&crop["left"]);
        self.photo.crop.top = number(&crop["top"]);
        self.photo.crop.right = number(&crop["right"]);
        self.photo.crop.bottom = number(&crop["bottom"]);
        self.node.photo = Some(Box::new(self.photo.clone()));
    }

    /// Works out again where a file of this size lies in a box of this one.
    fn resize(&mut self, room: [f64; 2], size: [u32; 2]) -> Option<()> {
        let NodeKind::Image { fit, .. } = self.node.kind else {
            return None;
        };
        self.size = size;
        self.file = size.map(f64::from);
        self.room = room;
        let lie = self.photo.lie(self.file, room, fit);
        let [left, top, wide, high] = lie.seen;
        self.seen = [left, top, left + wide, top + high];
        self.from_box = lie.place.inverse()?;
        Some(())
    }
}
