//! What a model that makes pictures is given of a project, and where its answer goes.
//!
//! Everything happens in the pixels of a layer's file. The answer is as large as the file was, so the layer
//! keeps its place, size, crop, mask, colours and animation. The file from before is never changed, and
//! outside of the part that was asked for every pixel stays as it was.

mod mark;
mod results;

pub(crate) use mark::Mark;
pub use mark::{MarkJson, MarkStrokeJson, Marker};
pub use results::{RemakeJson, ResultJson};

use std::path::PathBuf;

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::brush::{Stroke, Track, paint};
use reframe_core::graphic::photo::Photo;
use reframe_core::graphic::{Graphic, Hold, ImageFit, Node, NodeKind, Pin};
use reframe_core::import::{Imported, Step};
use reframe_core::property::PropertyPath;
use reframe_core::store::ProjectStore;
use reframe_core::{AssetKind, ClipKind, How, Id, MAX_MADE_FROM, Made, Operation, Project, Ticks};
use reframe_frame::Frame;
use reframe_media::{ImageSource, resized};
use reframe_render::{RenderOptions, Renderer};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::pick::home_of;
use crate::state::{Doc, EditorState};

/// The longest side of a picture that is made here.
pub const MOST_SIDE: u32 = 8_192;
const MOST_PIXELS: u64 = 40_000_000;
/// The most pictures that can go along to say what something looks like.
pub const MOST_REFERENCES: usize = 6;
/// How much around a changed part goes along, as a part of its size, and at least, in pixels.
const AROUND: f64 = 0.5;
const LEAST_AROUND: f64 = 64.0;
/// How broad the edge is, inside of the changed part, in which old and new blend.
const EDGE: f32 = 12.0;

/// What is done to a layer, or that there will be a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    New,
    Change,
    Fill,
    Extend,
    Split,
    Enlarge,
}

/// Where, in the words of whoever asks. Numbers are in the units of the graphic.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Site {
    /// The graphic. A new picture without it is only added to the media.
    pub clip: Option<Id>,
    pub layer: Option<Id>,
    /// The corners of what is to be filled.
    pub area: Vec<[f64; 2]>,
    /// What the user marked on the picture is to be filled.
    pub marked: bool,
    /// The same as the layer's picture was made with, from the picture before it.
    pub again: bool,
    /// What is around a new layer goes along, so that it fits in.
    pub around: bool,
    /// How much is added: left, top, right and bottom.
    pub extend: Option<[f64; 4]>,
    /// The box of a new layer: left, top, width and height.
    pub frame: Option<[f64; 4]>,
    /// What a new layer is called.
    pub name: Option<String>,
    /// Pictures of the media that show what something should look like.
    pub references: Vec<Id>,
}

/// What is read, away from the interface, by [`Source::read`].
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    base: Option<Base>,
    references: Vec<PathBuf>,
    scene: Option<Box<Scene>>,
    /// The pictures of the project that go in.
    pub from: Vec<Id>,
    /// The answers belong to those that are there already.
    group: Option<u64>,
    /// How large a new picture has to be for its box.
    pub wanted: Option<[u32; 2]>,
    pub landing: Landing,
}

/// A design as it is, and the part of it around a new layer.
#[derive(Debug, Clone, PartialEq)]
struct Scene {
    project: Project,
    root: PathBuf,
    time: Ticks,
    /// Left, top, width and height, in pixels of the design.
    part: [u32; 4],
}

#[derive(Debug, Clone, PartialEq)]
struct Base {
    file: PathBuf,
    size: [u32; 2],
    /// What is added to it on each side, in its pixels.
    grown: [u32; 4],
    /// The part that is sent and comes back: left, top, width and height, in the grown picture.
    window: [u32; 4],
    /// What is new, in parts of the grown picture. Empty: all of the window, or what was added.
    area: Vec<Stroke>,
}

/// Where the answer goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Landing {
    Media,
    Layer {
        clip: Id,
        frame: Option<[f64; 4]>,
        name: String,
    },
    /// It takes the place of the picture `was` of a layer.
    Swap {
        clip: Id,
        node: Id,
        was: Id,
        changes: Map<String, Value>,
    },
    /// Several, one over the other, where this layer is.
    Apart {
        clip: Id,
        node: Id,
        was: Id,
    },
}

/// The pictures themselves.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    /// The whole picture with what is added to it, and nothing of it changed yet.
    whole: Option<Frame>,
    window: [u32; 4],
    /// How much of each pixel of the window is new.
    blend: Option<Vec<f32>>,
    /// What a model sees.
    pub picture: Option<Frame>,
    /// White where it may paint, black elsewhere.
    pub mask: Option<Frame>,
    pub references: Vec<Frame>,
}

/// What became of the answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Landed {
    pub assets: Vec<Id>,
    pub layers: Vec<Id>,
    /// Why it is only in the media, if it was meant for a layer.
    pub instead: Option<&'static str>,
}

fn whole_number(value: f64, most: u32) -> u32 {
    value.clamp(0.0, f64::from(most)) as u32
}

/// The box around some points: left, top, right and bottom.
fn around(points: impl IntoIterator<Item = [f64; 2]>) -> [f64; 4] {
    let start = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    points.into_iter().fold(start, |[l, t, r, b], [x, y]| {
        [l.min(x), t.min(y), r.max(x), b.max(y)]
    })
}

fn corners([l, t, r, b]: [f64; 4]) -> [[f64; 2]; 4] {
    [[l, t], [r, t], [r, b], [l, b]]
}

fn inside([l, t, r, b]: [f64; 4], [x, y, w, h]: [f64; 4]) -> [f64; 4] {
    [l.max(x), t.max(y), r.min(x + w), b.min(y + h)]
}

/// Whole pixels: left, top, width and height.
fn pixels([l, t, r, b]: [f64; 4], [w, h]: [u32; 2]) -> Option<[u32; 4]> {
    let (left, top) = (
        whole_number((l + 0.01).floor(), w),
        whole_number((t + 0.01).floor(), h),
    );
    let (right, bottom) = (
        whole_number((r - 0.01).ceil(), w),
        whole_number((b - 0.01).ceil(), h),
    );
    (right > left && bottom > top).then(|| [left, top, right - left, bottom - top])
}

fn fixed(hold: Hold) -> Hold {
    match hold {
        Hold::Stretch | Hold::Scale => Hold::Center,
        other => other,
    }
}

/// A layer that shows a picture, with all that says how.
#[derive(Clone)]
struct Shown {
    node: Node,
    asset: Id,
    photo: Photo,
    file: [f64; 2],
    size: [u32; 2],
    room: [f64; 2],
    /// From the graphic to the pixels of the file.
    to_file: Affine,
    /// From the box of the layer to them.
    from_box: Affine,
    /// The part of the box that has a picture: left, top, right and bottom.
    seen: [f64; 4],
}

impl EditorState {
    /// Works out what would be read and where the answer would go. Nothing is changed.
    ///
    /// # Errors
    /// What is wrong with `site`, in words for whoever asked.
    pub fn source(&self, want: Want, site: &Site) -> Result<Source> {
        if site.references.len() > MOST_REFERENCES {
            let most = format!("{MOST_REFERENCES} pictures can go along at most");
            return Err(AppError::invalid(most));
        }
        let mut references = Vec::new();
        for id in &site.references {
            let asset = self.project().asset(*id);
            let picture = asset.filter(|asset| asset.kind == AssetKind::Image);
            picture.ok_or_else(|| AppError::invalid(format!("media {id} is no picture")))?;
            references.push(self.media_path(*id)?);
        }
        let mut source = Source {
            base: None,
            references,
            scene: None,
            from: site.references.clone(),
            group: None,
            wanted: None,
            landing: Landing::Media,
        };
        if want == Want::New {
            if let (Some(clip), Some(node)) = (site.clip, site.layer) {
                self.in_place(&mut source, clip, node, site)?;
            } else if let Some(clip) = site.clip {
                self.graphic_of(clip)?;
                if site.frame.is_some_and(|[x, y, w, h]| {
                    ![x, y, w, h].iter().all(|v| v.is_finite()) || w < 1.0 || h < 1.0
                }) {
                    return Err(AppError::invalid("`frame` is left, top, width and height"));
                }
                source.landing = Landing::Layer {
                    clip,
                    frame: site.frame,
                    name: site.name.clone().unwrap_or_default(),
                };
            }
            return Ok(source);
        }
        let (Some(clip), Some(node)) = (site.clip, site.layer) else {
            return Err(AppError::invalid("say which picture: `clip` and `layer`"));
        };
        let mut shown = self.picture_layer(clip, node)?;
        let now = shown.asset;
        let mut before = None;
        if site.again {
            let (earlier, how) = self.before(&shown)?;
            shown = earlier;
            source.group = Some(how.group).filter(|group| *group != 0);
            before = Some(how);
        }
        let own = |changes: Value| Landing::Swap {
            clip,
            node,
            was: now,
            changes: changes.as_object().cloned().unwrap_or_default(),
        };
        let whole = [0, 0, shown.size[0], shown.size[1]];
        let seen = around(corners(shown.seen).map(|p| shown.from_box.apply(p)));
        let seen = inside(seen, [0.0, 0.0, shown.file[0], shown.file[1]]);
        let gone = || AppError::invalid("nothing of the picture is seen there");
        let mut base = Base {
            file: self.media_path(shown.asset)?,
            size: shown.size,
            grown: [0; 4],
            window: whole,
            area: Vec::new(),
        };
        source.landing = own(json!({}));
        match want {
            Want::New => {}
            Want::Change => base.window = pixels(seen, shown.size).ok_or_else(gone)?,
            Want::Fill => {
                base.area = match &before {
                    Some(how) => how.area.clone(),
                    None if site.marked => self.marked(shown.node.id)?,
                    None => shown.strokes(site)?,
                };
                let part = bounds_of(&base.area, shown.file);
                let part = inside(
                    part,
                    [seen[0], seen[1], seen[2] - seen[0], seen[3] - seen[1]],
                );
                if part[2] - part[0] < 2.0 || part[3] - part[1] < 2.0 {
                    return Err(gone());
                }
                let more = [part[2] - part[0], part[3] - part[1]]
                    .map(|side| (side * AROUND).max(LEAST_AROUND));
                let [l, t, r, b] = part;
                let room = [l - more[0], t - more[1], r + more[0], b + more[1]];
                let room = inside(
                    room,
                    [seen[0], seen[1], seen[2] - seen[0], seen[3] - seen[1]],
                );
                base.window = pixels(room, shown.size).ok_or_else(gone)?;
            }
            Want::Extend => {
                let by = match &before {
                    Some(how) => Some(shown.room_for(how.grown)),
                    None => site.extend,
                };
                let changes = self.extended(clip, &shown, by, &mut base)?;
                source.landing = own(changes);
            }
            Want::Split => {
                home_of(self.graphic_of(clip)?, node)?;
                source.landing = Landing::Apart {
                    clip,
                    node,
                    was: shown.asset,
                };
            }
            Want::Enlarge => {
                if shown
                    .size
                    .iter()
                    .max()
                    .is_some_and(|side| side * 2 > MOST_SIDE)
                {
                    return Err(AppError::invalid("this picture is large enough"));
                }
            }
        }
        source.from.insert(0, shown.asset);
        source.base = Some(base);
        Ok(source)
    }

    fn graphic_of(&self, clip: Id) -> Result<&Graphic> {
        match self.project().clip(clip).map(|clip| &clip.kind) {
            Some(ClipKind::Graphic(graphic)) => Ok(graphic),
            _ => Err(AppError::missing(format!("there is no graphic {clip}"))),
        }
    }

    fn picture_layer(&self, clip: Id, node: Id) -> Result<Shown> {
        let gone = || AppError::missing(format!("there is no layer {node} in this graphic"));
        let node = self.graphic_of(clip)?.node(node).ok_or_else(gone)?;
        let NodeKind::Image { asset, fit, .. } = node.kind else {
            return Err(AppError::invalid("that layer is no picture"));
        };
        if node.locked {
            return Err(AppError::state("the layer is locked"));
        }
        let kind = self.project().asset(asset).map(|asset| asset.kind);
        if kind != Some(AssetKind::Image) {
            return Err(AppError::invalid("that layer has no picture yet"));
        }
        let file = self.file_size(node);
        let file = file.ok_or_else(|| AppError::state("the size of the picture is not known"))?;
        let photo = node.photo.as_deref().cloned().unwrap_or_default();
        let found = self.with_arranger(self.project(), clip, |arranger, _| {
            let spot = arranger.spot(node.id)?;
            let lie = photo.lie(file, spot.size, fit);
            let to_graphic = spot.to_graphic.after(lie.place).inverse()?;
            Some((spot.size, lie, to_graphic, lie.place.inverse()?))
        })?;
        let hidden = || AppError::state("the layer is hidden");
        let (room, lie, to_file, from_box) = found.ok_or_else(hidden)?;
        let [left, top, wide, high] = lie.seen;
        Ok(Shown {
            node: node.clone(),
            asset,
            photo,
            file,
            size: file.map(|side| side as u32),
            room,
            to_file,
            from_box,
            seen: [left, top, left + wide, top + high],
        })
    }

    /// The box grows, and the picture with it as far as the file does not reach. Returns what changes in the
    /// layer.
    fn extended(
        &self,
        clip: Id,
        shown: &Shown,
        by: Option<[f64; 4]>,
        base: &mut Base,
    ) -> Result<Value> {
        let wrong = || AppError::invalid("`extend` is how much to add left, top, right and bottom");
        let by = by.ok_or_else(wrong)?;
        if !by.iter().all(|v| v.is_finite() && *v >= 0.0) {
            return Err(wrong());
        }
        let node = &shown.node;
        home_of(self.graphic_of(clip)?, node.id)?;
        let photo = &shown.photo;
        let moves = |path: &PropertyPath| matches!(path, PropertyPath::Node { node: own, .. } if *own == node.id);
        let moving = self
            .project()
            .clip(clip)
            .is_some_and(|clip| clip.keyframes.keys().any(moves));
        let plain = node.rotation == 0.0 && node.scale_x == 1.0 && node.scale_y == 1.0;
        if !plain || moving || photo.straighten != 0.0 {
            let reason = "a picture that is turned or moves cannot be extended";
            return Err(AppError::state(reason));
        }
        let painted = photo.cutout || !photo.local.is_empty() || !photo.repairs.is_empty();
        if painted || node.brush.is_some() {
            let reason = "a picture with a cutout, a mask or changed parts cannot be extended";
            return Err(AppError::state(reason));
        }
        let [w, h] = shown.room;
        let wanted = [-by[0], -by[1], w + by[2], h + by[3]];
        let wanted = around(corners(wanted).map(|p| shown.from_box.apply(p)));
        let [fw, fh] = shown.file;
        let more = [-wanted[0], -wanted[1], wanted[2] - fw, wanted[3] - fh];
        // Less than a pixel is nothing to make.
        let grown = more.map(|v| whole_number((v - 0.25).ceil(), MOST_SIDE));
        if grown == [0; 4] {
            let reason = "the picture reaches that far already; make its crop larger instead";
            return Err(AppError::invalid(reason));
        }
        let size = [
            shown.size[0] + grown[0] + grown[2],
            shown.size[1] + grown[1] + grown[3],
        ];
        if size.iter().any(|side| *side > MOST_SIDE)
            || u64::from(size[0]) * u64::from(size[1]) > MOST_PIXELS
        {
            return Err(AppError::invalid("that would be too large"));
        }
        let moved = [f64::from(grown[0]), f64::from(grown[1])];
        let wanted = [
            wanted[0] + moved[0],
            wanted[1] + moved[1],
            wanted[2] + moved[0],
            wanted[3] + moved[1],
        ];
        base.grown = grown;
        base.window = pixels(wanted, size).ok_or_else(wrong)?;
        Ok(stretched(node, photo, by, [w, h], size, wanted))
    }

    /// Takes the answers in, as one step. `sizes` are theirs, in pixels.
    pub fn land(
        &mut self,
        files: &[(PathBuf, [u32; 2])],
        made: &Made,
        landing: &Landing,
        by_agent: bool,
    ) -> Result<Landed> {
        let instead = self.instead(landing);
        let first = self.project().next_id();
        let (mut ops, mut assets, mut taken) = (Vec::new(), Vec::new(), Vec::new());
        let Doc::Stored(store) = &mut self.doc else {
            return Err(AppError::state("save the project to a folder first"));
        };
        for (file, _) in files {
            let plan = store.plan_import(file, Some(AssetKind::Image))?;
            let imported = plan.run(&mut |_, _| Step::Continue).map_err(failed)?;
            match ProjectStore::registration(&imported) {
                Some(Operation::ImportAsset { kind, path, .. }) => {
                    assets.push(Id(first + ops.len() as u64));
                    let made = Some(made.clone());
                    ops.push(Operation::ImportAsset { kind, path, made });
                }
                _ => {
                    if let Imported::Existing(id) = imported {
                        assets.push(id);
                    }
                }
            }
            taken.push(imported);
        }
        let known: Vec<Id> = self.layers_of(landing);
        let placed = match instead {
            None => self.landing_ops(landing, &assets, files, by_agent),
            Some(_) => Ok(Vec::new()),
        };
        let done = placed.and_then(|placed| {
            ops.extend(placed);
            match ops.is_empty() {
                true => Ok(()),
                // Choosing another answer right after it is the same step.
                false => {
                    let op = Operation::Batch { ops };
                    self.apply_joined(op, &choosing(landing)).map(|_| ())
                }
            }
        });
        if let Err(error) = done {
            if let Doc::Stored(store) = &self.doc {
                for imported in &taken {
                    store.forget_import(imported);
                }
            }
            return Err(error);
        }
        if let Landing::Swap { node, .. } = landing
            && self
                .drawing
                .mark
                .as_ref()
                .is_some_and(|mark| mark.is_on(*node))
        {
            self.close_mark();
        }
        let mut layers = self.layers_of(landing);
        layers.retain(|id| !known.contains(id));
        if let (Landing::Swap { node, .. }, None) = (landing, instead) {
            layers = vec![*node];
        }
        let numbers: Vec<u64> = layers.iter().map(|id| id.0).collect();
        self.select_layers(&numbers);
        Ok(Landed {
            assets,
            layers,
            instead,
        })
    }

    /// A picture of the media becomes a layer in the middle of the open graphic.
    pub fn add_picture(&mut self, asset: Id) -> Result<Outcome> {
        let clip = self.open_clip()?;
        let known = self.project().asset(asset).map(|own| own.kind);
        if known != Some(AssetKind::Image) {
            return Err(AppError::invalid(format!("media {asset} is no picture")));
        }
        let info = self.assets.get(asset);
        let size = info.map(|info| [info.width.max(1), info.height.max(1)]);
        let size = size.ok_or_else(|| AppError::state("the size of the picture is not known"))?;
        let landing = Landing::Layer {
            clip,
            frame: None,
            name: String::new(),
        };
        let ops = self.landing_ops(&landing, &[asset], &[(PathBuf::new(), size)], false)?;
        let made = self.batch(ops)?;
        self.select_layers(&made.created);
        Ok(made)
    }

    fn layers_of(&self, landing: &Landing) -> Vec<Id> {
        let clip = match landing {
            Landing::Media => return Vec::new(),
            Landing::Layer { clip, .. }
            | Landing::Swap { clip, .. }
            | Landing::Apart { clip, .. } => *clip,
        };
        let mut layers = Vec::new();
        if let Ok(graphic) = self.graphic_of(clip) {
            graphic.visit(&mut |node| layers.push(node.id));
        }
        layers
    }

    /// Why the answer cannot go where it was meant to. Making it takes a while, and the user goes on working.
    fn instead(&self, landing: &Landing) -> Option<&'static str> {
        let (clip, node, was) = match landing {
            Landing::Media => return None,
            Landing::Layer { clip, .. } => {
                let gone = self.graphic_of(*clip).is_err();
                return gone.then_some("the graphic is gone");
            }
            Landing::Swap {
                clip, node, was, ..
            }
            | Landing::Apart { clip, node, was } => (*clip, *node, *was),
        };
        let node = self.graphic_of(clip).ok().and_then(|own| own.node(node));
        match node {
            None => Some("the layer is gone"),
            Some(node) if node.locked => Some("the layer is locked now"),
            Some(node) => match node.kind {
                NodeKind::Image { asset, .. } if asset == was => None,
                _ => Some("the layer has another picture now"),
            },
        }
    }

    fn landing_ops(
        &self,
        landing: &Landing,
        assets: &[Id],
        files: &[(PathBuf, [u32; 2])],
        by_agent: bool,
    ) -> Result<Vec<Operation>> {
        let none = || AppError::state("no picture came back");
        let (first, (_, size)) = (
            *assets.first().ok_or_else(none)?,
            files.first().ok_or_else(none)?,
        );
        let told = |clip: Id| by_agent && self.project().still_of(clip).is_some();
        match landing {
            Landing::Media => Ok(Vec::new()),
            Landing::Layer { clip, frame, name } => {
                let graphic = self.graphic_of(*clip)?;
                let [x, y, w, h] = frame.unwrap_or_else(|| {
                    let (w, h) = (graphic.width, graphic.height);
                    [w * 0.2, h * 0.2, w * 0.6, h * 0.6]
                });
                let own = size.map(f64::from);
                let by = (w / own[0]).min(h / own[1]);
                let [wide, high] = own.map(|side| side * by);
                let name = match name.trim() {
                    "" => "Picture",
                    name => name,
                };
                let node = Node {
                    name: name.chars().take(80).collect(),
                    by_agent: told(*clip),
                    ..Node::new(NodeKind::Image {
                        asset: first,
                        fit: ImageFit::default(),
                        corner_radius: 0.0,
                    })
                    .at(
                        x + (w - wide) / 2.0,
                        y + (h - high) / 2.0,
                        wide,
                        high,
                    )
                };
                Ok(vec![Operation::AddNode {
                    clip: *clip,
                    parent: None,
                    index: None,
                    node: Box::new(node),
                }])
            }
            Landing::Swap {
                clip,
                node,
                changes,
                ..
            } => {
                let mut changes = changes.clone();
                changes.insert("kind".to_owned(), json!({ "asset": first }));
                Ok(vec![Operation::UpdateNode {
                    clip: *clip,
                    node: *node,
                    changes,
                }])
            }
            Landing::Apart { clip, node, .. } => {
                let graphic = self.graphic_of(*clip)?;
                let own = graphic.node(*node).ok_or_else(none)?;
                let (parent, index) = home_of(graphic, *node)?;
                let NodeKind::Image {
                    fit, corner_radius, ..
                } = own.kind
                else {
                    return Err(none());
                };
                let mut ops = Vec::new();
                for (at, asset) in assets.iter().enumerate() {
                    let part = Node {
                        name: format!("{} {}", own.name.trim(), at + 1).trim().to_owned(),
                        by_agent: told(*clip),
                        kind: NodeKind::Image {
                            asset: *asset,
                            fit,
                            corner_radius,
                        },
                        ..own.clone()
                    };
                    ops.push(Operation::AddNode {
                        clip: *clip,
                        parent,
                        index: Some(index + 1 + at),
                        node: Box::new(part),
                    });
                }
                // The picture that was taken apart stays, out of sight.
                let hidden = json!({ "hidden": true });
                ops.push(Operation::UpdateNode {
                    clip: *clip,
                    node: *node,
                    changes: hidden.as_object().cloned().unwrap_or_default(),
                });
                Ok(ops)
            }
        }
    }
}

/// What changes in a layer whose box gets larger by `by` on its sides, and shows the part `wanted` of a file of
/// `size` then.
fn stretched(
    node: &Node,
    photo: &Photo,
    by: [f64; 4],
    [w, h]: [f64; 2],
    size: [u32; 2],
    wanted: [f64; 4],
) -> Value {
    let file = size.map(f64::from);
    let (upright, turned) = (photo.upright(file), photo.turned_size(file));
    let [left, top, right, bottom] = around(corners(wanted).map(|p| upright.apply(p)));
    let part = |at: f64, side: f64| (at / side).clamp(0.0, 0.99);
    let pin = Pin {
        x: fixed(node.pin.x),
        y: fixed(node.pin.y),
    };
    json!({
        "x": node.x - by[0],
        "y": node.y - by[1],
        "width": w + by[0] + by[2],
        "height": h + by[1] + by[3],
        "pin": pin,
        "photo": { "crop": {
            "left": part(left, turned[0]),
            "top": part(top, turned[1]),
            "right": part(turned[0] - right, turned[0]),
            "bottom": part(turned[1] - bottom, turned[1]),
        } },
    })
}

/// The box around strokes in pixels of a file: left, top, right and bottom.
fn bounds_of(area: &[Stroke], [w, h]: [f64; 2]) -> [f64; 4] {
    let less = w.min(h) / 2.0;
    let points = area.iter().filter(|own| !own.erase).flat_map(|own| {
        let reach = own.size * less;
        own.points.0.iter().flat_map(move |[x, y, _]| {
            let (x, y) = (x * w, y * h);
            [[x - reach, y - reach], [x + reach, y + reach]]
        })
    });
    around(points)
}

impl Shown {
    /// What is to be filled, in parts of the file.
    fn strokes(&self, site: &Site) -> Result<Vec<Stroke>> {
        let wrong =
            || AppError::invalid("`area` needs three or more corners inside of the picture");
        let [fw, fh] = self.file;
        let mut strokes = Vec::new();
        if !site.area.is_empty() {
            let finite = site.area.iter().flatten().all(|v| v.is_finite());
            if site.area.len() < 3 || site.area.len() > 1_000 || !finite {
                return Err(wrong());
            }
            let corners = site.area.iter().chain(site.area.first());
            let points = corners.map(|at| {
                let [x, y] = self.to_file.apply(*at);
                [(x / fw).clamp(-1.0, 2.0), (y / fh).clamp(-1.0, 2.0), 1.0]
            });
            strokes.push(Stroke {
                points: Track(points.collect()),
                size: 1e-5,
                softness: 0.0,
                strength: 1.0,
                erase: false,
                area: true,
                color: None,
            });
        }
        match strokes.iter().any(|own| !own.erase) {
            true => Ok(strokes),
            false => Err(wrong()),
        }
    }
}

/// What makes landing and choosing among the answers one step for the way back.
fn choosing(landing: &Landing) -> String {
    match landing {
        Landing::Swap { clip, node, .. } => format!("answers:{clip}:{node}"),
        _ => format!("landing:{landing:?}"),
    }
}

fn failed(error: impl std::fmt::Display) -> AppError {
    AppError::state(error.to_string())
}

fn first_frame(file: &PathBuf) -> Result<Frame> {
    Ok(Frame::clone(ImageSource::open(file)?.frame_at(Ticks::ZERO)))
}

/// A part of a picture: left, top, width and height.
pub fn cut(frame: &Frame, [x, y, w, h]: [u32; 4]) -> Result<Frame> {
    let row = frame.width() as usize * 4;
    let (from, wide) = (x as usize * 4, w as usize * 4);
    let mut data = Vec::with_capacity(wide * h as usize);
    for line in frame
        .data()
        .chunks_exact(row)
        .skip(y as usize)
        .take(h as usize)
    {
        data.extend(line.get(from..from + wide).unwrap_or_default());
    }
    Frame::from_rgba(w, h, data).map_err(failed)
}

/// With more on each side, which repeats what is at the edge.
fn grown(frame: Frame, [left, top, right, bottom]: [u32; 4]) -> Result<Frame> {
    if [left, top, right, bottom] == [0; 4] {
        return Ok(frame);
    }
    let (w, h) = (frame.width(), frame.height());
    let (wide, high) = (w + left + right, h + top + bottom);
    let source = frame.data().as_chunks::<4>().0;
    let mut data = Vec::with_capacity(wide as usize * high as usize * 4);
    for y in 0..high {
        let line = y.saturating_sub(top).min(h - 1) as usize * w as usize;
        let line = &source[line..][..w as usize];
        for x in 0..wide {
            data.extend(line[x.saturating_sub(left).min(w - 1) as usize]);
        }
    }
    Frame::from_rgba(wide, high, data).map_err(failed)
}

/// How far each pixel of a hole is from its edge. The edges of the picture are none.
fn depths(hole: &[bool], w: usize) -> Vec<f32> {
    let h = hole.len() / w;
    let mut far: Vec<f32> = hole
        .iter()
        .map(|open| if *open { f32::MAX } else { 0.0 })
        .collect();
    let slant = std::f32::consts::SQRT_2;
    for y in 0..h {
        for x in 0..w {
            let at = y * w + x;
            let mut least = far[at];
            let mut look = |there: bool, from: usize, step: f32| {
                if there {
                    least = least.min(far[from] + step);
                }
            };
            look(x > 0, at.wrapping_sub(1), 1.0);
            look(y > 0, at.wrapping_sub(w), 1.0);
            look(x > 0 && y > 0, at.wrapping_sub(w + 1), slant);
            look(
                x + 1 < w && y > 0,
                at.wrapping_sub(w).wrapping_add(1),
                slant,
            );
            far[at] = least;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let at = y * w + x;
            let mut least = far[at];
            let mut look = |there: bool, from: usize, step: f32| {
                if there {
                    least = least.min(far[from] + step);
                }
            };
            look(x + 1 < w, at + 1, 1.0);
            look(y + 1 < h, at + w, 1.0);
            look(x + 1 < w && y + 1 < h, at + w + 1, slant);
            look(x > 0 && y + 1 < h, at + w - 1, slant);
            far[at] = least;
        }
    }
    far
}

/// How much of each pixel is new: nothing outside of the hole, all of it further inside.
fn blending(hole: &[bool], w: usize) -> Vec<f32> {
    let depths = depths(hole, w);
    let deepest = depths.iter().copied().fold(0.0, f32::max);
    let edge = EDGE.min(deepest / 2.0).max(1.0);
    let part = |depth: f32| (depth / edge).min(1.0);
    depths.into_iter().map(part).collect()
}

impl Scene {
    fn draw(&self) -> Result<Frame> {
        let renderer = Renderer::new(&self.root, RenderOptions::default())?;
        cut(&renderer.render_frame(&self.project, self.time)?, self.part)
    }
}

impl Source {
    /// What is kept with an answer of this size, so that the same can be asked for again. `group` is for
    /// a wish that is new.
    pub fn how(&self, task: &str, [width, height]: [u32; 2], group: u64) -> How {
        let mut from = self.from.clone();
        from.truncate(MAX_MADE_FROM);
        How {
            task: task.to_owned(),
            width,
            height,
            seed: None,
            from,
            area: self
                .base
                .iter()
                .flat_map(|base| base.area.clone())
                .collect(),
            grown: self.base.as_ref().map_or([0; 4], |base| base.grown),
            group: self.group.unwrap_or(group),
        }
    }

    /// How many pictures only show what something looks like.
    pub fn references(&self) -> usize {
        self.references.len() + usize::from(self.scene.is_some())
    }

    /// Whether the first of them shows where the new one will be.
    pub fn has_scene(&self) -> bool {
        self.scene.is_some()
    }

    /// Of the picture that goes along and comes back, in pixels. `None` when there is none.
    pub fn size(&self) -> Option<[u32; 2]> {
        self.base
            .as_ref()
            .map(|base| [base.window[2], base.window[3]])
    }

    /// Reads the pictures. Takes a moment.
    pub fn read(&self) -> Result<Material> {
        let mut references = Vec::new();
        if let Some(scene) = &self.scene {
            references.push(scene.draw()?);
        }
        for file in &self.references {
            references.push(first_frame(file)?);
        }
        let mut material = Material {
            whole: None,
            window: [0; 4],
            blend: None,
            picture: None,
            mask: None,
            references,
        };
        let Some(base) = &self.base else {
            return Ok(material);
        };
        let whole = first_frame(&base.file)?;
        if [whole.width(), whole.height()] != base.size {
            return Err(AppError::state("the file of the picture has changed"));
        }
        let whole = grown(whole, base.grown)?;
        let [x, y, w, h] = base.window;
        let picture = cut(&whole, base.window)?;
        let hole: Option<Vec<bool>> = if !base.area.is_empty() {
            let mut mask = vec![0; w as usize * h as usize];
            let room = [f64::from(whole.width()), f64::from(whole.height())];
            let place = Affine::translate(-f64::from(x), -f64::from(y));
            paint(&mut mask, &base.area, room, place, [w, h]);
            Some(mask.into_iter().map(|cover| cover > 0).collect())
        } else if base.grown != [0; 4] {
            let [left, top, ..] = base.grown;
            let (right, bottom) = (left + base.size[0], top + base.size[1]);
            let old = |at: u32| {
                let (x, y) = (x + at % w, y + at / w);
                (left..right).contains(&x) && (top..bottom).contains(&y)
            };
            Some((0..w * h).map(|at| !old(at)).collect())
        } else {
            None
        };
        if let Some(hole) = hole {
            if !hole.contains(&true) {
                return Err(AppError::invalid("nothing of the picture is seen there"));
            }
            let white = |open: &bool| [[0, 0, 0, 255], [255; 4]][usize::from(*open)];
            let mask = hole.iter().flat_map(white).collect();
            material.mask = Some(Frame::from_rgba(w, h, mask).map_err(failed)?);
            material.blend = Some(blending(&hole, w as usize));
        }
        material.window = base.window;
        material.picture = Some(picture);
        material.whole = Some(whole);
        Ok(material)
    }
}

impl Material {
    /// The whole picture with the answer in it. The answer may have another size, not another shape.
    pub fn put_back(&self, answer: &Frame) -> Result<Frame> {
        let Some(whole) = &self.whole else {
            return Ok(answer.clone());
        };
        let [x, y, w, h] = self.window;
        let answer = resized(answer, w, h)?;
        let (new, _) = answer.data().as_chunks::<4>();
        let solid = new.iter().all(|px| px[3] == 255);
        let mut out = whole.clone();
        let row = whole.width() as usize;
        let (old, _) = out.data_mut().as_chunks_mut::<4>();
        for line in 0..h as usize {
            let from = (y as usize + line) * row + x as usize;
            let line = line * w as usize;
            for at in 0..w as usize {
                let (own, mut px) = (&mut old[from + at], new[line + at]);
                let part = self.blend.as_ref().map_or(1.0, |blend| blend[line + at]);
                if self.blend.is_none() && solid {
                    // The outline of what had one stays.
                    px[3] = own[3];
                }
                if part >= 1.0 {
                    *own = px;
                } else if part > 0.0 {
                    *own = mixed(*own, px, part);
                }
            }
        }
        Ok(out)
    }

    /// An answer with more pixels, `by` times the picture that was given.
    pub fn enlarged(&self, answer: &Frame, by: u32) -> Result<Frame> {
        let Some(whole) = &self.whole else {
            return Ok(answer.clone());
        };
        let large = resized(answer, whole.width() * by, whole.height() * by)?;
        let solid = |frame: &Frame| {
            frame
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[3] == 255)
        };
        if solid(whole) || !solid(&large) {
            return Ok(large);
        }
        let outline = resized(whole, large.width(), large.height())?;
        let mut large = large;
        let pixels = large.data_mut().as_chunks_mut::<4>().0.iter_mut();
        for (px, own) in pixels.zip(outline.data().as_chunks::<4>().0) {
            px[3] = own[3];
        }
        Ok(large)
    }
}

fn mixed(old: [u8; 4], new: [u8; 4], part: f32) -> [u8; 4] {
    let (a, b) = (f32::from(old[3]) * (1.0 - part), f32::from(new[3]) * part);
    let sum = a + b;
    if sum <= 0.0 {
        return [0; 4];
    }
    let color = |i: usize| ((f32::from(old[i]) * a + f32::from(new[i]) * b) / sum).round() as u8;
    [color(0), color(1), color(2), sum.round() as u8]
}
