//! Painting on the player: masks, a cutout put right, paintings, and repairs of a photo.
//!
//! The interface sends the way of the pointer in canvas pixels. A stroke is written while it is drawn, and
//! all of it is one step back.

use std::sync::Arc;

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::brush::{Brush, MAX_POINTS, Repair, Stroke, Track};
use reframe_core::graphic::photo::{LocalChange, MAX_LOCAL, Photo};
use reframe_core::graphic::{Node, NodeKind};
use reframe_core::visual::{Adjustments, Mask, MaskShape};
use reframe_core::{Id, Operation, Rgba};
use reframe_engine::{ResizeFilter, resize};
use reframe_frame::Frame;
use reframe_media::ImageSource;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

/// The longer side of the copy of a photo in which a place to repair with is looked for.
const LOOKED_AT: u32 = 1024;
/// How far from one another points of a stroke are, as a part of its breadth.
const APART: f64 = 0.06;
/// How far a stroke may be from the way of the pointer, as a part of its breadth.
const STRAY: f64 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushFor {
    /// Which parts of a layer are seen.
    Layer,
    /// Where a changed part of a photo is.
    Part(usize),
    Cutout,
    Painting,
    Clone,
    Heal,
}

impl BrushFor {
    fn name(self) -> &'static str {
        match self {
            BrushFor::Layer => "layer",
            BrushFor::Part(_) => "part",
            BrushFor::Cutout => "cutout",
            BrushFor::Painting => "painting",
            BrushFor::Clone => "clone",
            BrushFor::Heal => "heal",
        }
    }
}

/// What is being painted on.
#[derive(Debug, Clone)]
pub(super) struct Open {
    node: Id,
    what: BrushFor,
    /// Where a copy is taken from, as a part of the picture, until the first stroke says how far away it is.
    source: Option<[f64; 2]>,
    from: Option<[f64; 2]>,
    now: Option<Now>,
    /// Tells one stroke from the next, for the way back.
    count: u64,
    since: u64,
}

/// The stroke that is being drawn.
#[derive(Debug, Clone)]
struct Now {
    /// How many there were before it.
    after: usize,
    /// As the pointer went, in canvas pixels.
    way: Vec<[f64; 3]>,
    look: BrushLook,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushLook {
    /// In canvas pixels.
    pub size: f64,
    pub softness: f64,
    pub strength: f64,
    pub erase: bool,
    pub color: Option<Rgba>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrushJson {
    pub node: u64,
    /// `layer`, `part`, `cutout`, `painting`, `clone` or `heal`.
    pub what: String,
    pub part: Option<usize>,
    pub strokes: usize,
    /// Everything is in the mask before the first stroke.
    pub full: bool,
    /// Where a copy is taken from, on the canvas.
    pub source: Option<[f64; 2]>,
    /// From the pointer to there, once a stroke has said how far.
    pub away: Option<[f64; 2]>,
}

/// Rounds off the corners that a fast pointer leaves.
fn smooth(way: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let [first, .., last] = way else {
        return way.to_vec();
    };
    let mut out = vec![*first];
    for two in way.windows(2) {
        let between = |t: f64| [0, 1, 2].map(|i| two[0][i] + (two[1][i] - two[0][i]) * t);
        out.extend([between(0.25), between(0.75)]);
    }
    out.push(*last);
    out
}

/// How the pixels of a small picture lie.
struct Look<'a>(&'a Frame);

impl Look<'_> {
    fn at(&self, [x, y]: [f64; 2]) -> Option<[f64; 3]> {
        let (w, h) = (f64::from(self.0.width()), f64::from(self.0.height()));
        if x < 0.0 || y < 0.0 || x >= w || y >= h {
            return None;
        }
        let at = (y as usize * self.0.width() as usize + x as usize) * 4;
        let pixel = self.0.data().get(at..at + 3)?;
        Some([pixel[0], pixel[1], pixel[2]].map(f64::from))
    }
}

/// From a place that is to be repaired to one that looks like its surroundings, as parts of the picture.
fn alike(picture: &Frame, stroke: &Stroke) -> Option<[f64; 2]> {
    let look = Look(picture);
    let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
    let half = stroke.size * w.min(h) / 2.0;
    let points = &stroke.points.0;
    let far = |i: usize, start: f64, pick: fn(f64, f64) -> f64| {
        points.iter().map(|point| point[i]).fold(start, pick)
    };
    let low = [0, 1].map(|i| far(i, f64::INFINITY, f64::min));
    let high = [0, 1].map(|i| far(i, f64::NEG_INFINITY, f64::max));
    let middle = [(low[0] + high[0]) / 2.0 * w, (low[1] + high[1]) / 2.0 * h];
    let reach = [
        (high[0] - low[0]) / 2.0 * w + half + 2.0,
        (high[1] - low[1]) / 2.0 * h + half + 2.0,
    ];
    const AROUND: usize = 48;
    // Around it, and inside of where it would come from, so that no other spot is brought along.
    let ring = |share: f64| {
        (0..AROUND).map(move |i| {
            let angle = std::f64::consts::TAU * i as f64 / AROUND as f64;
            [
                angle.cos() * reach[0] * share,
                angle.sin() * reach[1] * share,
            ]
        })
    };
    let plus = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
    let apart = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>();
    let mut best: Option<(f64, [f64; 2])> = None;
    for ways in 0..24 {
        let angle = std::f64::consts::TAU * f64::from(ways) / 24.0;
        for far in [2.1, 2.8, 3.8, 5.0] {
            let by = [
                angle.cos() * reach[0].max(half) * far,
                angle.sin() * reach[1].max(half) * far,
            ];
            let there = plus(middle, by);
            let mut cost = 0.0;
            let mut count = 0.0;
            for own in ring(1.0) {
                let Some(around) = look.at(plus(middle, own)) else {
                    continue;
                };
                for share in [1.0, 0.6, 0.25] {
                    let inside = [own[0] * share, own[1] * share];
                    // Out of the picture there is nothing to take.
                    cost += look
                        .at(plus(there, inside))
                        .map_or(1e5, |own| apart(own, around));
                    count += 1.0;
                }
            }
            if count == 0.0 {
                continue;
            }
            let cost = cost / count + far;
            if best.is_none_or(|(least, _)| cost < least) {
                best = Some((cost, by));
            }
        }
    }
    let [x, y] = best?.1;
    Some([(x / w).clamp(-1.0, 1.0), (y / h).clamp(-1.0, 1.0)])
}

fn strokes_of(node: &Node, what: BrushFor) -> usize {
    let photo = node.photo.as_deref();
    match what {
        BrushFor::Layer => node.brush.as_ref().map_or(0, |brush| brush.strokes.len()),
        BrushFor::Part(index) => {
            let part = photo.and_then(|photo| photo.local.get(index));
            let brush = part.and_then(|part| part.brush.as_ref());
            brush.map_or(0, |brush| brush.strokes.len())
        }
        BrushFor::Cutout => photo.map_or(0, |photo| photo.cutout_strokes.len()),
        BrushFor::Painting => match &node.kind {
            NodeKind::Painting { strokes } => strokes.len(),
            _ => 0,
        },
        BrushFor::Clone | BrushFor::Heal => photo.map_or(0, |photo| photo.repairs.len()),
    }
}

/// Without what merge patches would leave as it is.
fn written(brush: &Brush) -> Value {
    json!({ "full": brush.full, "strokes": brush.strokes })
}

fn photo_change(change: Value) -> Map<String, Value> {
    Map::from_iter([("photo".to_owned(), change)])
}

pub(super) fn painted_part() -> LocalChange {
    LocalChange {
        mask: Mask::new(MaskShape::Circle),
        brush: Some(Brush::default()),
        adjustments: Adjustments::default(),
        hidden: false,
    }
}

impl EditorState {
    fn gone() -> AppError {
        AppError::state("select one layer to paint on first")
    }

    fn painted_node(&self, open: &Open) -> Result<Node> {
        let node = self.own_graphic()?.node(open.node).cloned();
        node.ok_or_else(Self::gone)
    }

    /// Where strokes go: from the box they are fractions of to the canvas, and its size.
    fn paper(&self, node: &Node, what: BrushFor) -> Result<(Affine, [f64; 2])> {
        let whole = match what {
            BrushFor::Layer | BrushFor::Painting => None,
            _ => Some(self.file_size(node).ok_or_else(Self::gone)?),
        };
        let found = self.arranger(|arranger, map| {
            let spot = arranger.spot(node.id).filter(|spot| !spot.locked)?;
            let place = map.after(spot.to_graphic);
            let (Some(file), NodeKind::Image { fit, .. }) = (whole, &node.kind) else {
                return Some((place, spot.size));
            };
            let photo = node.photo.as_deref().cloned().unwrap_or_default();
            Some((place.after(photo.lie(file, spot.size, *fit).place), file))
        })?;
        found.ok_or_else(|| AppError::state("it is locked or hidden"))
    }

    /// From the pixels of a picture's file to the canvas, and its size.
    pub(crate) fn on_file(&self, node: &Node) -> Result<(Affine, [f64; 2])> {
        self.paper(node, BrushFor::Heal)
    }

    /// Begins to paint on the selected layer. A painting is made when none is selected.
    pub fn open_brush(&mut self, what: BrushFor) -> Result<Outcome> {
        let selected = match self.selected_nodes() {
            [node] => self
                .own_graphic()
                .ok()
                .and_then(|own| own.node(*node))
                .cloned(),
            _ => None,
        };
        let node = match (what, selected) {
            (BrushFor::Painting, Some(node)) if matches!(node.kind, NodeKind::Painting { .. }) => {
                node
            }
            (BrushFor::Painting, _) => {
                self.add_painting()?;
                let [node] = self.selected_nodes() else {
                    return Err(Self::gone());
                };
                self.own_graphic()?
                    .node(*node)
                    .cloned()
                    .ok_or_else(Self::gone)?
            }
            (_, Some(node)) => node,
            (_, None) => return Err(Self::gone()),
        };
        let photo = node.photo.as_deref();
        match what {
            BrushFor::Layer if matches!(node.kind, NodeKind::Mark(_)) => {
                return Err(AppError::state("a mark cannot be hidden in part"));
            }
            BrushFor::Layer | BrushFor::Painting => {}
            _ if !matches!(node.kind, NodeKind::Image { .. }) => {
                return Err(AppError::state("select one picture first"));
            }
            BrushFor::Cutout if !photo.is_some_and(|photo| photo.cutout) => {
                return Err(AppError::state("cut out the subject first"));
            }
            BrushFor::Part(index) if photo.is_none_or(|photo| index >= photo.local.len()) => {
                return Err(AppError::state("this part is gone"));
            }
            _ => {}
        }
        self.paper(&node, what)?;
        self.stop_cropping();
        self.close_pick();
        self.close_mark();
        self.drawing.points = None;
        self.drawing.brush = Some(Open {
            node: node.id,
            what,
            source: None,
            from: None,
            now: None,
            count: 0,
            since: self.revision(),
        });
        self.redraw_handles();
        self.request_preview();
        Ok(Outcome::none())
    }

    /// Adds a part to the selected picture that is painted, and begins to paint it.
    pub fn paint_new_part(&mut self) -> Result<Outcome> {
        let [node] = self.selected_nodes() else {
            return Err(Self::gone());
        };
        let node = self.own_graphic()?.node(*node).cloned();
        let node = node.ok_or_else(Self::gone)?;
        let mut local = node.photo.map_or_else(Vec::new, |photo| photo.local);
        if local.len() >= MAX_LOCAL {
            let reason = format!("a picture has {MAX_LOCAL} changed parts at most");
            return Err(AppError::state(reason));
        }
        local.push(painted_part());
        let index = local.len() - 1;
        let op = Operation::UpdateNode {
            clip: self.open_clip()?,
            node: node.id,
            changes: photo_change(json!({ "local": local })),
        };
        self.apply(op)?;
        self.open_brush(BrushFor::Part(index))
    }

    pub fn close_brush(&mut self) {
        if self.drawing.brush.take().is_some() {
            self.redraw_handles();
            self.request_preview();
        }
    }

    fn opened_brush(&self) -> Result<Open> {
        let open = self.drawing.brush.clone();
        open.ok_or_else(|| AppError::state("open the brush first"))
    }

    /// Where copies are taken from, on the canvas.
    pub fn take_from(&mut self, at: [f64; 2]) -> Result<Outcome> {
        let mut open = self.opened_brush()?;
        if !matches!(open.what, BrushFor::Clone | BrushFor::Heal) {
            return Err(AppError::state("only a repair takes from another place"));
        }
        let node = self.painted_node(&open)?;
        let (place, [w, h]) = self.paper(&node, open.what)?;
        let [x, y] = place.inverse().ok_or_else(Self::gone)?.apply(at);
        (open.source, open.from) = (Some([x / w, y / h]), None);
        self.drawing.brush = Some(open);
        self.redraw_handles();
        Ok(Outcome::none())
    }

    /// Draws a stroke, or with `on` the next part of the one that is being drawn. `way` is in canvas pixels,
    /// with how hard it presses.
    pub fn brush_stroke(&mut self, way: &[[f64; 3]], look: BrushLook, on: bool) -> Result<Outcome> {
        let mut open = self.opened_brush()?;
        let node = self.painted_node(&open)?;
        let valid = way.iter().flatten().all(|v| v.is_finite()) && look.size.is_finite();
        if way.is_empty() || way.len() > MAX_POINTS || !valid {
            return Err(AppError::invalid("a stroke needs points"));
        }
        let mut now = match (on, open.now.take()) {
            (true, Some(now)) => now,
            (true, None) => return Err(AppError::state("no stroke is being drawn")),
            (false, _) => {
                open.count += 1;
                Now {
                    after: strokes_of(&node, open.what),
                    way: Vec::new(),
                    look,
                }
            }
        };
        now.way.extend_from_slice(way);
        let (place, room) = self.paper(&node, open.what)?;
        let back = place.inverse().ok_or_else(Self::gone)?;
        let stroke = stroke(&now, back, room);
        let changes = match open.what {
            BrushFor::Clone | BrushFor::Heal => {
                let from = match (open.from, open.source, stroke.points.0.first()) {
                    (Some(from), ..) => Some(from),
                    (None, Some([x, y]), Some(first)) => {
                        let away = [x - first[0], y - first[1]].map(|v| v.clamp(-1.0, 1.0));
                        open.from = Some(away);
                        open.from
                    }
                    (None, None, _) if open.what == BrushFor::Heal => {
                        alike(self.small_picture(&node)?.as_ref(), &stroke)
                    }
                    _ => None,
                };
                let from = from.ok_or_else(|| {
                    AppError::state("say first where to copy from: Alt and a click, or the button")
                })?;
                let mut repairs = node.photo.map_or_else(Vec::new, |photo| photo.repairs);
                repairs.truncate(now.after);
                repairs.push(Repair {
                    stroke: Stroke {
                        erase: false,
                        color: None,
                        ..stroke
                    },
                    from,
                    heal: open.what == BrushFor::Heal,
                });
                photo_change(json!({ "repairs": repairs }))
            }
            _ => painted(&node, open.what, |strokes| {
                strokes.truncate(now.after);
                strokes.push(match open.what {
                    BrushFor::Painting => Stroke {
                        color: stroke.color.or_else(|| Some(self.ink())),
                        ..stroke
                    },
                    _ => Stroke {
                        color: None,
                        ..stroke
                    },
                });
            })?,
        };
        open.now = Some(now);
        self.write_painted(open, changes)
    }

    fn write_painted(&mut self, open: Open, changes: Map<String, Value>) -> Result<Outcome> {
        let op = Operation::UpdateNode {
            clip: self.open_clip()?,
            node: open.node,
            changes,
        };
        let key = format!("brush:{}:{}:{}", open.node.0, open.since, open.count);
        self.apply_joined(op, &key)?;
        self.drawing.brush = Some(open);
        Ok(Outcome::none())
    }

    /// Takes all strokes away. A mask then holds everything or nothing.
    pub fn clear_brush(&mut self, full: bool) -> Result<Outcome> {
        let mut open = self.opened_brush()?;
        let node = self.painted_node(&open)?;
        (open.now, open.count) = (None, open.count + 1);
        let changes = match open.what {
            BrushFor::Clone | BrushFor::Heal => photo_change(json!({ "repairs": [] })),
            BrushFor::Layer => {
                let brush = Brush {
                    full,
                    strokes: Vec::new(),
                };
                // One that shows everything is none.
                let brush = if full { Value::Null } else { written(&brush) };
                Map::from_iter([("brush".to_owned(), brush)])
            }
            BrushFor::Part(index) => {
                let mut local = node.photo.map_or_else(Vec::new, |photo| photo.local);
                local.get_mut(index).ok_or_else(Self::gone)?.brush = Some(Brush {
                    full,
                    strokes: Vec::new(),
                });
                photo_change(json!({ "local": local }))
            }
            BrushFor::Cutout | BrushFor::Painting => {
                painted(&node, open.what, |strokes| strokes.clear())?
            }
        };
        self.write_painted(open, changes)
    }

    /// Shows what a mask hides, and hides what it shows.
    pub fn turn_brush_over(&mut self) -> Result<Outcome> {
        let mut open = self.opened_brush()?;
        let node = self.painted_node(&open)?;
        (open.now, open.count) = (None, open.count + 1);
        let over = |brush: Option<&Brush>, none: bool| {
            let mut brush = brush.cloned().unwrap_or(Brush {
                full: none,
                strokes: Vec::new(),
            });
            brush.full = !brush.full;
            brush
                .strokes
                .iter_mut()
                .for_each(|own| own.erase = !own.erase);
            brush
        };
        let changes = match open.what {
            BrushFor::Layer => {
                let brush = written(&over(node.brush.as_deref(), true));
                Map::from_iter([("brush".to_owned(), brush)])
            }
            BrushFor::Part(index) => {
                let mut local = node.photo.map_or_else(Vec::new, |photo| photo.local);
                let part = local.get_mut(index).ok_or_else(Self::gone)?;
                part.brush = Some(over(part.brush.as_ref(), false));
                photo_change(json!({ "local": local }))
            }
            _ => return Err(AppError::state("only a mask can be turned over")),
        };
        self.write_painted(open, changes)
    }

    /// A small copy of the file of a picture, kept for the next stroke.
    fn small_picture(&mut self, node: &Node) -> Result<Arc<Frame>> {
        let NodeKind::Image { asset, .. } = node.kind else {
            return Err(Self::gone());
        };
        if let Some((known, picture)) = &self.drawing.small
            && *known == (self.opened(), asset)
        {
            return Ok(Arc::clone(picture));
        }
        let picture = ImageSource::open(self.media_path(asset)?)?;
        let picture = picture.frame_at(reframe_core::Ticks::ZERO);
        let (w, h) = (picture.width(), picture.height());
        let by = (f64::from(LOOKED_AT) / f64::from(w.max(h))).min(1.0);
        let side = |v: u32| ((f64::from(v) * by) as u32).max(1);
        let small = resize(picture, side(w), side(h), ResizeFilter::Area)
            .map_err(|error| AppError::state(error.to_string()))?;
        let small = Arc::new(small);
        self.drawing.small = Some(((self.opened(), asset), Arc::clone(&small)));
        Ok(small)
    }

    /// After a step back or forward a stroke that was being drawn cannot go on.
    pub(super) fn forget_stroke(&mut self) {
        if let Some(open) = &mut self.drawing.brush {
            (open.now, open.count) = (None, open.count + 1);
        }
    }

    pub(super) fn brush_shown(&self) -> Option<BrushJson> {
        let open = self.drawing.brush.as_ref()?;
        let node = self.painted_node(open).ok()?;
        let (place, [w, h]) = self.paper(&node, open.what).ok()?;
        let (part, full) = match open.what {
            BrushFor::Part(index) => {
                let part = node.photo.as_ref()?.local.get(index);
                let brush = part.and_then(|part| part.brush.as_ref());
                (Some(index), brush.is_some_and(|brush| brush.full))
            }
            BrushFor::Layer => (None, node.brush.as_ref().is_none_or(|brush| brush.full)),
            _ => (None, false),
        };
        let turn = Affine {
            e: 0.0,
            f: 0.0,
            ..place
        };
        Some(BrushJson {
            node: open.node.0,
            what: open.what.name().to_owned(),
            part,
            strokes: strokes_of(&node, open.what),
            full,
            source: open.source.map(|[x, y]| place.apply([x * w, y * h])),
            away: open.from.map(|[x, y]| turn.apply([x * w, y * h])),
        })
    }

    /// The part that is painted while nothing is changed in it yet, which is then shown in a colour.
    pub(super) fn part_to_show(&self) -> Option<(Id, usize)> {
        let open = self.drawing.brush.as_ref()?;
        let BrushFor::Part(index) = open.what else {
            return None;
        };
        let node = self.painted_node(open).ok()?;
        let part = node.photo.as_ref()?.local.get(index)?;
        (part.adjustments == Adjustments::default()).then_some((open.node, index))
    }
}

/// A stroke as it is kept: in parts of its paper, smooth, and with no more points than it needs.
fn stroke(now: &Now, back: Affine, [w, h]: [f64; 2]) -> Stroke {
    let scale = (back.a * back.d - back.b * back.c).abs().sqrt();
    let short = w.min(h);
    let size = (now.look.size * scale / short).clamp(1e-5, 4.0);
    let kept = |[x, y, press]: [f64; 3]| {
        let [x, y] = back.apply([x, y]);
        let near = |v: f64| v.clamp(-5.0, 6.0);
        [near(x / w), near(y / h), press.clamp(0.0, 1.0)]
    };
    let way = Track(now.way.iter().copied().map(kept).collect());
    // The shorter side is the coarser of the two in parts.
    let mut apart = size * APART * short / w.max(h);
    let mut points = way.thinned(apart);
    while points.0.len() * 2 > MAX_POINTS {
        apart *= 2.0;
        points = way.thinned(apart);
    }
    Stroke {
        points: Track(smooth(&points.0))
            .straightened(size * STRAY, size)
            .rounded(),
        size,
        softness: now.look.softness.clamp(0.0, 1.0),
        strength: now.look.strength.clamp(0.0, 1.0),
        area: false,
        erase: now.look.erase,
        color: now.look.color,
    }
}

/// The changes to a node whose strokes are changed.
fn painted(
    node: &Node,
    what: BrushFor,
    change: impl FnOnce(&mut Vec<Stroke>),
) -> Result<Map<String, Value>> {
    let photo = || {
        node.photo
            .as_deref()
            .cloned()
            .unwrap_or_else(Photo::default)
    };
    Ok(match what {
        BrushFor::Layer => {
            let mut brush = node.brush.as_deref().cloned().unwrap_or(Brush {
                full: true,
                strokes: Vec::new(),
            });
            change(&mut brush.strokes);
            Map::from_iter([("brush".to_owned(), written(&brush))])
        }
        BrushFor::Part(index) => {
            let mut local = photo().local;
            let part = local.get_mut(index).ok_or_else(EditorState::gone)?;
            change(&mut part.brush.get_or_insert_default().strokes);
            photo_change(json!({ "local": local }))
        }
        BrushFor::Cutout => {
            let mut strokes = photo().cutout_strokes;
            change(&mut strokes);
            photo_change(json!({ "cutout_strokes": strokes }))
        }
        _ => {
            let NodeKind::Painting { strokes } = &node.kind else {
                return Err(EditorState::gone());
            };
            let mut strokes = strokes.clone();
            change(&mut strokes);
            Map::from_iter([("kind".to_owned(), json!({ "strokes": strokes }))])
        }
    })
}
