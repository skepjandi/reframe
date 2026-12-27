//! Marking a part of a picture by hand: with a frame, a line around it, or a brush. It is no part of the
//! project.

use reframe_core::Id;
use reframe_core::graphic::NodeKind;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::brush::{MAX_STROKES, Stroke, Track};
use serde::{Deserialize, Serialize};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

/// How far a line may be from where the pointer went, in pixels of the file.
const STRAY: f64 = 0.7;

/// What is marked, in parts of the picture's file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    node: Id,
    strokes: Vec<Stroke>,
}

impl Mark {
    pub(super) fn is_on(&self, node: Id) -> bool {
        self.node == node
    }
}

/// What the player shows of it. Places are on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkJson {
    pub strokes: Vec<MarkStrokeJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkStrokeJson {
    /// Across and down, one after the other.
    pub points: Vec<f64>,
    /// How broad it is. 0 for the edge of an area.
    pub size: f64,
    pub area: bool,
    pub erase: bool,
}

/// How the pointer marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    /// Between two corners.
    Frame,
    /// What the line goes around.
    Line,
    Brush,
}

impl Marker {
    pub fn parse(name: &str) -> Option<Marker> {
        Some(match name {
            "frame" => Marker::Frame,
            "line" => Marker::Line,
            "brush" => Marker::Brush,
            _ => return None,
        })
    }
}

fn none() -> AppError {
    AppError::state("mark what is to be filled first")
}

impl EditorState {
    /// Begins to mark a part of the selected picture.
    pub fn open_mark(&mut self) -> Result<Outcome> {
        let one = || AppError::state("select one picture first");
        let [node] = self.selected_nodes() else {
            return Err(one());
        };
        let node = self.own_graphic()?.node(*node).cloned().ok_or_else(one)?;
        if !matches!(node.kind, NodeKind::Image { asset, .. } if asset.0 != 0) {
            return Err(one());
        }
        self.on_file(&node)?;
        self.stop_cropping();
        self.close_brush();
        self.close_pick();
        self.drawing.mark = Some(Mark {
            node: node.id,
            strokes: Vec::new(),
        });
        self.redraw_handles();
        Ok(Outcome::none())
    }

    pub fn close_mark(&mut self) {
        if self.drawing.mark.take().is_some() {
            self.redraw_handles();
        }
    }

    /// From the pixels of the marked picture's file to the canvas, and the size of the file.
    fn mark_place(&self) -> Result<(Affine, [f64; 2])> {
        let mark = self.drawing.mark.as_ref().ok_or_else(none)?;
        self.on_file(self.own_graphic()?.node(mark.node).ok_or_else(none)?)
    }

    /// One more part, or with `erase` one less. `way` is where the pointer went on the canvas, and `size` how
    /// broad a brush is there.
    pub fn mark(
        &mut self,
        how: Marker,
        way: &[[f64; 2]],
        size: f64,
        erase: bool,
    ) -> Result<Outcome> {
        let wrong = || AppError::invalid("draw a frame, a line around it, or paint over it");
        if way.is_empty() || !way.iter().flatten().all(|v| v.is_finite()) {
            return Err(wrong());
        }
        let (place, [w, h]) = self.mark_place()?;
        let back = place.inverse().ok_or_else(none)?;
        let larger = (back.a * back.d - back.b * back.c).abs().sqrt();
        let mut points: Vec<[f64; 2]> = match (how, way) {
            (Marker::Frame, [[x, y], .., [x2, y2]]) => {
                vec![[*x, *y], [*x2, *y], [*x2, *y2], [*x, *y2], [*x, *y]]
            }
            (Marker::Frame, _) => return Err(wrong()),
            (Marker::Line, way) if way.len() < 3 => return Err(wrong()),
            (Marker::Line, way) => way.iter().chain(way.first()).copied().collect(),
            (Marker::Brush, way) => way.to_vec(),
        };
        points.iter_mut().for_each(|at| *at = back.apply(*at));
        let whole = Track(points.iter().map(|[x, y]| [*x, *y, 1.0]).collect());
        let mut track = whole.straightened(STRAY, 0.0);
        for [x, y, _] in &mut track.0 {
            (*x, *y) = ((*x / w).clamp(-1.0, 2.0), (*y / h).clamp(-1.0, 2.0));
        }
        let area = how != Marker::Brush;
        let broad = size * larger / w.min(h);
        let mark = self.drawing.mark.as_mut().ok_or_else(none)?;
        if mark.strokes.len() >= MAX_STROKES {
            return Err(AppError::state("that are enough strokes"));
        }
        mark.strokes.push(Stroke {
            points: track.rounded(),
            size: if area { 1e-5 } else { broad.clamp(1e-4, 4.0) },
            softness: 0.0,
            strength: 1.0,
            erase,
            area,
            color: None,
        });
        self.redraw_handles();
        Ok(Outcome::none())
    }

    pub fn mark_back(&mut self) -> Result<Outcome> {
        let mark = self.drawing.mark.as_mut().ok_or_else(none)?;
        mark.strokes.pop();
        self.redraw_handles();
        Ok(Outcome::none())
    }

    /// What was found by pressing on it is marked, with a bit of room around it.
    pub fn mark_pick(&mut self) -> Result<Outcome> {
        let (node, outlines) = self.picked_shape()?;
        let strokes = outlines.into_iter().map(|own| Stroke {
            // Its shadow and its edge belong to it.
            size: if own.erase { own.size } else { 0.03 },
            softness: 0.0,
            ..own
        });
        let strokes = strokes.collect();
        self.close_pick();
        self.drawing.mark = Some(Mark { node, strokes });
        self.redraw_handles();
        Ok(Outcome::none())
    }

    /// What is marked on `node`.
    pub(super) fn marked(&self, node: Id) -> Result<Vec<Stroke>> {
        let mark = self.drawing.mark.as_ref();
        let mark = mark.filter(|mark| mark.node == node && !mark.strokes.is_empty());
        mark.map(|mark| mark.strokes.clone()).ok_or_else(none)
    }

    pub(crate) fn mark_shown(&self) -> Option<MarkJson> {
        let mark = self.drawing.mark.as_ref()?;
        let (place, [w, h]) = self.mark_place().ok()?;
        let larger = (place.a * place.d - place.b * place.c).abs().sqrt();
        let round = |v: f64| (v * 100.0).round() / 100.0;
        let strokes = mark.strokes.iter().map(|own| MarkStrokeJson {
            points: own
                .points
                .0
                .iter()
                .flat_map(|[x, y, _]| place.apply([x * w, y * h]).map(round))
                .collect(),
            size: round(own.size * w.min(h) * larger),
            area: own.area,
            erase: own.erase,
        });
        Some(MarkJson {
            strokes: strokes.collect(),
        })
    }
}
