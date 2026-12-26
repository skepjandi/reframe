//! What becomes of a chosen thing: a layer of its own, or a mask for something else.

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::brush::{Brush, Stroke, Track, paint};
use reframe_core::graphic::photo::{LocalChange, MAX_LOCAL, Photo};
use reframe_core::graphic::{Graphic, Hold, ImageFit, Node, NodeKind, Pin};
use reframe_core::property::PropertyPath;
use reframe_core::visual::{Adjustments, CropRect, Mask, MaskShape};
use reframe_core::{AssetKind, Clip, ClipKind, Id, Operation, Project};
use reframe_neural::choose::Point;
use reframe_neural::matte::Alpha;
use serde_json::{Value, json};

use super::finder::Finder;
use super::shape::Shape;
use crate::error::{AppError, Result};
use crate::photo;
use crate::smart::{SmartContext, SmartPlan};

/// Room around a thing in its layer, as a part of its size.
const ROOM: f64 = 0.02;

/// What to do with a chosen thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// It becomes a layer in its place. With `fill` the gap behind it is closed.
    Layer {
        fill: bool,
    },
    /// It is hidden, or everything else is.
    Hide,
    Keep,
    /// A part whose light and colour can be changed.
    Part,
}

impl Then {
    pub fn parse(name: &str, fill: bool) -> Option<Then> {
        Some(match name {
            "layer" => Then::Layer { fill },
            "hide" => Then::Hide,
            "keep" => Then::Keep,
            "part" => Then::Part,
            _ => return None,
        })
    }
}

/// A thing in a picture of a graphic. Without its shape it is looked for.
#[derive(Debug, Clone, PartialEq)]
pub struct ThingRequest {
    pub clip: Id,
    pub node: Id,
    pub points: Vec<Point>,
    /// Left, top, right and bottom as fractions of the picture's file.
    pub frame: Option<[f64; 4]>,
    pub shape: Option<Shape>,
    pub then: Then,
    pub name: Option<String>,
    /// The new layer says that an agent made it.
    pub by_agent: bool,
}

/// Outlines in the picture of a file, as strokes on another box. Sizes are fractions of the shorter side.
fn moved(outlines: &[Stroke], file: [f64; 2], place: Affine, room: [f64; 2]) -> Vec<Stroke> {
    let larger = (place.a * place.d - place.b * place.c).abs().sqrt();
    let by = larger * file[0].min(file[1]) / room[0].min(room[1]);
    let one = |own: &Stroke| {
        let points = own.points.0.iter().map(|[x, y, press]| {
            let [x, y] = place.apply([x * file[0], y * file[1]]);
            [x / room[0], y / room[1], *press]
        });
        Stroke {
            points: Track(points.collect()).rounded(),
            size: (own.size * by).clamp(1e-5, 4.0),
            ..own.clone()
        }
    };
    outlines.iter().map(one).collect()
}

fn turned_over(strokes: Vec<Stroke>) -> impl Iterator<Item = Stroke> {
    strokes.into_iter().map(|own| Stroke {
        erase: !own.erase,
        ..own
    })
}

/// Where a node is in its graphic.
fn home(nodes: &[Node], wanted: Id, parent: Option<&Node>) -> Option<(Option<Id>, usize, bool)> {
    for (index, node) in nodes.iter().enumerate() {
        if node.id == wanted {
            let stacked = parent.is_some_and(|parent| {
                matches!(&parent.kind, NodeKind::Group { stack: Some(_), .. })
            });
            return Some((parent.map(|parent| parent.id), index, stacked));
        }
        if let Some(found) = home(node.children(), wanted, Some(node)) {
            return Some(found);
        }
    }
    None
}

fn fixed(hold: Hold) -> Hold {
    match hold {
        Hold::Stretch | Hold::Scale => Hold::Center,
        other => other,
    }
}

/// The group of a node and its place in it. Rows and columns have no room for more on the same place.
pub(super) fn home_of(graphic: &Graphic, node: Id) -> Result<(Option<Id>, usize)> {
    let found = home(&graphic.nodes, node, None);
    let (parent, index, stacked) =
        found.ok_or_else(|| AppError::missing("the layer does not exist"))?;
    match stacked {
        true => Err(AppError::state(
            "take the picture out of its row or column first",
        )),
        false => Ok((parent, index)),
    }
}

/// The layer of a thing: the same picture, cut to where the thing is and masked. It lies exactly where the
/// thing is in `node`.
fn layer(
    clip: &Clip,
    node: &Node,
    room: [f64; 2],
    file: [f64; 2],
    fit: ImageFit,
    shape: &Shape,
) -> Node {
    let photo = node.photo.as_deref().cloned().unwrap_or_default();
    let place = photo.lie(file, room, fit).place;
    let masked = |own: Node, outlines| Node {
        brush: Some(Box::new(Brush {
            full: false,
            strokes: outlines,
        })),
        ..own
    };
    let whole = || masked(node.clone(), moved(&shape.outlines, file, place, room));
    let moves = |path: &PropertyPath| matches!(path, PropertyPath::Node { node: own, .. } if *own == node.id);
    let plain = node.rotation == 0.0
        && node.scale_x == 1.0
        && node.scale_y == 1.0
        && !clip.keyframes.keys().any(moves);
    if !plain {
        return whole();
    }
    // In the picture as it is turned, where a crop is measured.
    let (upright, turned) = (photo.upright(file), photo.turned_size(file));
    let [left, top, right, bottom] = shape.bounds;
    let corners = [[left, top], [right, top], [left, bottom], [right, bottom]];
    let corners = corners.map(|[x, y]| upright.apply([x * file[0], y * file[1]]));
    let seen = photo.seen_crop(file, room, fit);
    let limits = |axis: usize| {
        let low = corners
            .iter()
            .map(|p| p[axis])
            .fold(f64::INFINITY, f64::min)
            / turned[axis];
        let high = corners.iter().map(|p| p[axis]).fold(0.0, f64::max) / turned[axis];
        let spare = (high - low) * ROOM + 4.0 / turned[axis];
        let (first, last) = match axis {
            0 => (seen.left, 1.0 - seen.right),
            _ => (seen.top, 1.0 - seen.bottom),
        };
        ((low - spare).max(first), (high + spare).min(last))
    };
    let ((left, right), (top, bottom)) = (limits(0), limits(1));
    if right - left < 0.01 || bottom - top < 0.01 {
        return whole();
    }
    let to_box = place.after(upright.inverse().unwrap_or(Affine::IDENTITY));
    let from = to_box.apply([left * turned[0], top * turned[1]]);
    let to = to_box.apply([right * turned[0], bottom * turned[1]]);
    let size = [to[0] - from[0], to[1] - from[1]];
    let place = Affine::translate(-from[0], -from[1]).after(place);
    let own = Node {
        x: node.x + from[0],
        y: node.y + from[1],
        width: Some(size[0]),
        height: Some(size[1]),
        // A part of a picture does not grow with the canvas as the picture does.
        pin: Pin {
            x: fixed(node.pin.x),
            y: fixed(node.pin.y),
        },
        photo: Some(Box::new(Photo {
            crop: CropRect {
                left,
                top,
                right: 1.0 - right,
                bottom: 1.0 - bottom,
            },
            ..photo
        })),
        ..node.clone()
    };
    masked(own, moved(&shape.outlines, file, place, size))
}

impl SmartContext {
    /// What finds things, when its model is installed.
    pub(crate) fn finder(&self) -> Result<&dyn Finder> {
        let finder = self.finder.as_deref();
        finder.ok_or_else(|| AppError::state("the model that finds things is not installed"))
    }

    pub(crate) fn thing(&self, wanted: &ThingRequest) -> Result<SmartPlan> {
        let clip = self.project.clip(wanted.clip).cloned();
        let clip = clip.ok_or_else(|| AppError::missing("the clip does not exist"))?;
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return Err(AppError::invalid("that clip is no graphic"));
        };
        let node = graphic.node(wanted.node);
        let node = node.ok_or_else(|| AppError::missing("the layer does not exist"))?;
        if node.locked {
            return Err(AppError::state("the layer is locked"));
        }
        let (NodeKind::Image { asset, fit, .. }, Some(w), Some(h)) =
            (&node.kind, node.width, node.height)
        else {
            return Err(AppError::invalid("that layer is no picture"));
        };
        let (asset, fit, room) = (*asset, *fit, [w, h]);
        let load = || self.first_frame(asset);
        let shape = match &wanted.shape {
            Some(shape) => shape.clone(),
            None => {
                let key = self.media_path(asset)?.display().to_string();
                let found = self
                    .finder()?
                    .find(&key, &load, &wanted.points, wanted.frame)?;
                found.ok_or_else(|| AppError::state("there is nothing at this place"))?
            }
        };
        self.check_cancelled()?;
        (self.progress)(1, 3);
        let info = self.info(asset)?;
        let file = [f64::from(info.width), f64::from(info.height)];
        let photo = node.photo.as_deref().cloned().unwrap_or_default();
        let place = photo.lie(file, room, fit).place;
        let update = |changes: Value| Operation::UpdateNode {
            clip: clip.id,
            node: node.id,
            changes: changes.as_object().cloned().unwrap_or_default(),
        };
        let ops = match wanted.then {
            Then::Keep => {
                let strokes = moved(&shape.outlines, file, place, room);
                vec![update(
                    json!({ "brush": { "full": false, "strokes": strokes } }),
                )]
            }
            Then::Hide => {
                let brush = node.brush.as_deref().cloned();
                let mut brush = brush.unwrap_or(Brush {
                    full: true,
                    strokes: Vec::new(),
                });
                let strokes = moved(&shape.outlines, file, place, room);
                brush.strokes.extend(turned_over(strokes));
                vec![update(json!({ "brush": brush }))]
            }
            Then::Part => {
                let mut local = photo.local;
                if local.len() >= MAX_LOCAL {
                    let reason = format!("a picture has {MAX_LOCAL} changed parts at most");
                    return Err(AppError::state(reason));
                }
                local.push(LocalChange {
                    mask: Mask::new(MaskShape::Circle),
                    brush: Some(Brush {
                        full: false,
                        strokes: shape.outlines.clone(),
                    }),
                    adjustments: Adjustments::default(),
                    hidden: false,
                });
                vec![update(json!({ "photo": { "local": local } }))]
            }
            Then::Layer { fill } => {
                let (parent, index) = home_of(graphic, node.id)?;
                if photo.cutout {
                    return Err(AppError::state("the picture is cut out already"));
                }
                let mut ops = Vec::new();
                if fill {
                    let behind = self.without(asset, &shape)?;
                    let import = Operation::ImportAsset {
                        kind: AssetKind::Image,
                        path: behind,
                        made: None,
                    };
                    // The number that it gets is only known by doing it.
                    let mut trial = Project::clone(&self.project);
                    let made = reframe_core::apply(&mut trial, import.clone())?;
                    let made = made.created.first().copied();
                    let made =
                        made.ok_or_else(|| AppError::state("the picture could not be added"))?;
                    ops.push(import);
                    ops.push(update(json!({ "kind": { "asset": made } })));
                }
                let name = wanted.name.clone().filter(|name| !name.trim().is_empty());
                let thing = Node {
                    name: name.unwrap_or_else(|| match node.name.trim() {
                        "" => "Thing".to_owned(),
                        name => format!("{name}: thing"),
                    }),
                    matte: None,
                    by_agent: wanted.by_agent,
                    ..layer(&clip, node, room, file, fit, &shape)
                };
                ops.push(Operation::AddNode {
                    clip: clip.id,
                    parent,
                    index: Some(index + 1),
                    node: Box::new(thing),
                });
                ops
            }
        };
        (self.progress)(3, 3);
        let [left, top, right, bottom] = shape.bounds;
        Ok(SmartPlan {
            ops,
            analysed: Some(clip),
            measured: None,
            data: json!({ "bounds": [left, top, right, bottom] }),
        })
    }

    /// The file's picture without the thing, as a new file. Returns its path in the project.
    fn without(&self, asset: Id, shape: &Shape) -> Result<String> {
        let picture = self.first_frame(asset)?;
        let (w, h) = (picture.width(), picture.height());
        let mut mask = vec![0; w as usize * h as usize];
        let room = [f64::from(w), f64::from(h)];
        paint(&mut mask, &shape.outlines, room, Affine::IDENTITY, [w, h]);
        self.check_cancelled()?;
        let alpha = Alpha::new(w, h, mask).map_err(|error| AppError::state(error.to_string()))?;
        let behind = photo::behind_closely(&picture, &alpha)?;
        self.check_cancelled()?;
        (self.progress)(2, 3);
        self.picture_file(asset, "without", &behind)
    }
}
