//! Choosing a thing in a picture by pointing at it, and what is done with it. The answer comes from a network
//! on this device; it is kept as outlines, never as pixels.

mod finder;
mod flat;
mod lift;
mod shape;

use std::sync::Arc;

use reframe_core::graphic::NodeKind;
use reframe_core::graphic::brush::Stroke;
use reframe_core::{ClipKind, Id, Ticks};
use reframe_frame::Frame;
use reframe_media::ImageSource;
use reframe_neural::choose::{MAX_POINTS, Point};
use serde::{Deserialize, Serialize};

pub use finder::{CHOICE_MODELS, Finder, Network};
pub use flat::{FlatLine, FlatRequest, READ_MODELS, ReadNetwork, Reader};
pub(crate) use lift::home_of;
pub use lift::{Then, ThingRequest};
pub use shape::Shape;

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::events::Event;
use crate::models::model_missing;
use crate::smart::SmartRequest;
use crate::state::EditorState;

/// The picture in which something is being chosen.
#[derive(Debug)]
pub(crate) struct Open {
    node: Id,
    points: Vec<Point>,
    frame: Option<[f64; 4]>,
    shape: Option<Shape>,
    /// The question that is being answered, and whether there is a newer one.
    asked: Option<u64>,
    stale: bool,
    error: Option<String>,
}

/// What the player shows of it. Places are on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickJson {
    /// `empty`, `looking`, `found`, `nothing` or `failed`.
    pub state: String,
    pub error: String,
    /// Each closed: across and down, one after the other.
    pub outlines: Vec<Vec<f64>>,
    pub points: Vec<PickPointJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickPointJson {
    pub x: f64,
    pub y: f64,
    pub away: bool,
}

fn closed() -> AppError {
    AppError::state("say first in which picture to choose")
}

impl EditorState {
    /// Another finder than the network, for tests.
    pub fn set_finder(&mut self, finder: Arc<dyn Finder>) {
        self.finder = Some(finder);
    }

    /// What finds things, or that its model is missing.
    pub(crate) fn ready_to_find(&mut self) -> Result<Arc<dyn Finder>> {
        if let Some(finder) = &self.finder {
            return Ok(Arc::clone(finder));
        }
        for model in CHOICE_MODELS {
            if !self.model_installed(model)? {
                return Err(model_missing(CHOICE_MODELS[0], &self.models_dir()?));
            }
        }
        let finder: Arc<dyn Finder> = Arc::new(Network::open(&self.model_store()?)?);
        self.finder = Some(Arc::clone(&finder));
        Ok(finder)
    }

    /// Another reader than the network, for tests.
    pub fn set_reader(&mut self, reader: Arc<dyn Reader>) {
        self.reader = Some(reader);
    }

    /// What reads text in pictures, or that its model is missing.
    pub(crate) fn ready_to_read(&mut self) -> Result<Arc<dyn Reader>> {
        if let Some(reader) = &self.reader {
            return Ok(Arc::clone(reader));
        }
        for model in READ_MODELS {
            if !self.model_installed(model)? {
                return Err(model_missing(READ_MODELS[1], &self.models_dir()?));
            }
        }
        let reader: Arc<dyn Reader> = Arc::new(ReadNetwork::open(&self.model_store()?)?);
        self.reader = Some(Arc::clone(&reader));
        Ok(reader)
    }

    /// The selected picture of the open graphic, to be taken apart by hand.
    pub(crate) fn flat_here(&self) -> Result<(Id, Id)> {
        let none = || AppError::state("select one picture first");
        let [node] = self.selected_nodes() else {
            return Err(none());
        };
        Ok((self.open_clip().map_err(|_| none())?, *node))
    }

    /// Begins to choose something in the selected picture.
    pub fn open_pick(&mut self) -> Result<Outcome> {
        self.ready_to_find()?;
        let none = || AppError::state("select one picture first");
        let [node] = self.selected_nodes() else {
            return Err(none());
        };
        let node = self.own_graphic()?.node(*node).cloned().ok_or_else(none)?;
        if !matches!(node.kind, NodeKind::Image { asset, .. } if asset.0 != 0) {
            return Err(none());
        }
        self.on_file(&node)?;
        self.stop_cropping();
        self.close_brush();
        self.close_mark();
        self.drawing.pick = Some(Open {
            node: node.id,
            points: Vec::new(),
            frame: None,
            shape: None,
            asked: None,
            stale: false,
            error: None,
        });
        self.redraw_handles();
        Ok(Outcome::none())
    }

    pub fn close_pick(&mut self) {
        if self.drawing.pick.take().is_some() {
            self.redraw_handles();
        }
    }

    fn opened_pick(&mut self) -> Result<&mut Open> {
        self.drawing.pick.as_mut().ok_or_else(closed)
    }

    /// A place on the canvas as fractions of the picture's file.
    fn in_picture(&self, at: [f64; 2]) -> Result<[f64; 2]> {
        let open = self.drawing.pick.as_ref().ok_or_else(closed)?;
        let node = self
            .own_graphic()?
            .node(open.node)
            .cloned()
            .ok_or_else(closed)?;
        let (place, [w, h]) = self.on_file(&node)?;
        let [x, y] = place.inverse().ok_or_else(closed)?.apply(at);
        Ok([x / w, y / h])
    }

    /// One more place that belongs to the thing, or with `away` one that does not.
    pub fn pick_at(&mut self, at: [f64; 2], away: bool) -> Result<Outcome> {
        let at = self.in_picture(at)?;
        if !at.iter().all(|v| (0.0..=1.0).contains(v)) {
            return Err(AppError::invalid("this place is not in the picture"));
        }
        let open = self.opened_pick()?;
        if open.points.len() >= MAX_POINTS {
            return Err(AppError::state(format!("{MAX_POINTS} places are enough")));
        }
        open.points.push(Point { at, away });
        self.ask()
    }

    /// What is in a frame between two corners. It takes the place of everything before.
    pub fn pick_in(&mut self, from: [f64; 2], to: [f64; 2]) -> Result<Outcome> {
        let (from, to) = (self.in_picture(from)?, self.in_picture(to)?);
        let low = [0, 1].map(|i| from[i].min(to[i]).clamp(0.0, 1.0));
        let high = [0, 1].map(|i| from[i].max(to[i]).clamp(0.0, 1.0));
        if high[0] - low[0] < 0.002 || high[1] - low[1] < 0.002 {
            return Err(AppError::invalid("draw a frame around the thing"));
        }
        let open = self.opened_pick()?;
        open.points.clear();
        open.frame = Some([low[0], low[1], high[0], high[1]]);
        self.ask()
    }

    /// Takes the last place back.
    pub fn pick_back(&mut self) -> Result<Outcome> {
        let open = self.opened_pick()?;
        if open.points.pop().is_none() {
            open.frame = None;
        }
        if open.points.is_empty() && open.frame.is_none() {
            // What is still being worked out is of no use.
            (open.shape, open.asked, open.stale) = (None, None, false);
            self.redraw_handles();
            return Ok(Outcome::none());
        }
        self.ask()
    }

    /// Looks for what is at the places, away from the interface. The newest question counts.
    fn ask(&mut self) -> Result<Outcome> {
        let open = self.opened_pick()?;
        open.error = None;
        if open.asked.is_some() {
            open.stale = true;
            return Ok(Outcome::none());
        }
        let (node, points, frame) = (open.node, open.points.clone(), open.frame);
        let finder = self.ready_to_find()?;
        let node = self.own_graphic()?.node(node).ok_or_else(closed)?;
        let NodeKind::Image { asset, .. } = node.kind else {
            return Err(closed());
        };
        let path = self.media_path(asset)?;
        self.jobs += 1;
        let (id, sink) = (self.jobs, self.events.sink());
        let run = move || {
            let load = || -> Result<Frame> {
                Ok(Frame::clone(
                    ImageSource::open(&path)?.frame_at(Ticks::ZERO),
                ))
            };
            let found = finder.find(&path.display().to_string(), &load, &points, frame);
            let result = found.map(|shape| shape.map(Box::new));
            let result = result.map_err(|error| error.to_string());
            sink.send(Event::ThingFound { id, result });
        };
        let thread = std::thread::Builder::new().name("reframe-pick".into());
        thread
            .spawn(run)
            .map_err(|error| AppError::io("starting to look", error))?;
        let open = self.opened_pick()?;
        (open.asked, open.stale) = (Some(id), false);
        self.redraw_handles();
        Ok(Outcome::none())
    }

    pub(crate) fn finish_pick(
        &mut self,
        id: u64,
        result: std::result::Result<Option<Box<Shape>>, String>,
    ) {
        let Some(open) = self
            .drawing
            .pick
            .as_mut()
            .filter(|open| open.asked == Some(id))
        else {
            return;
        };
        open.asked = None;
        if open.stale {
            if let Err(error) = self.ask()
                && let Some(open) = &mut self.drawing.pick
            {
                open.error = Some(error.to_string());
            }
        } else {
            match result {
                Ok(shape) => open.shape = shape.map(|shape| *shape),
                Err(error) => (open.shape, open.error) = (None, Some(error)),
            }
        }
        self.redraw_handles();
    }

    /// The request of an agent: `places` and `frame` (left, top, right, bottom) are in the units of the
    /// graphic, where the numbers of its layers are.
    pub fn thing_at(
        &self,
        clip: Id,
        node: Id,
        places: &[([f64; 2], bool)],
        frame: Option<[f64; 4]>,
        then: Then,
    ) -> Result<ThingRequest> {
        let gone = || AppError::missing(format!("there is no layer {node} in this graphic"));
        let graphic = self.project().clip(clip).map(|clip| &clip.kind);
        let Some(ClipKind::Graphic(graphic)) = graphic else {
            return Err(gone());
        };
        let own = graphic.node(node).ok_or_else(gone)?;
        let NodeKind::Image { fit, .. } = own.kind else {
            return Err(AppError::invalid("that layer is no picture"));
        };
        let file = self.file_size(own);
        let file = file.ok_or_else(|| AppError::state("the size of the picture is not known"))?;
        let photo = own.photo.as_deref().cloned().unwrap_or_default();
        let place = self.with_arranger(self.project(), clip, |arranger, _| {
            let spot = arranger.spot(node)?;
            let place = photo.lie(file, spot.size, fit).place;
            spot.to_graphic.after(place).inverse()
        })?;
        let place = place.ok_or_else(|| AppError::state("it is locked or hidden"))?;
        let inside = |at: [f64; 2]| {
            let [x, y] = place.apply(at);
            [x / file[0], y / file[1]]
        };
        let mut points = Vec::new();
        for (at, away) in places {
            let at = inside(*at);
            if !at.iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(AppError::invalid("a place is not in the picture"));
            }
            points.push(Point { at, away: *away });
        }
        let frame = frame.map(|[left, top, right, bottom]| {
            let corners = [[left, top], [right, top], [left, bottom], [right, bottom]].map(inside);
            let least = |i: usize| corners.iter().map(|p| p[i]).fold(1.0, f64::min).max(0.0);
            let most = |i: usize| corners.iter().map(|p| p[i]).fold(0.0, f64::max).min(1.0);
            [least(0), least(1), most(0), most(1)]
        });
        if points.is_empty() && frame.is_none() {
            return Err(AppError::invalid(
                "say where the thing is: places on it or a frame",
            ));
        }
        Ok(ThingRequest {
            clip,
            node,
            points,
            frame,
            shape: None,
            then,
            name: None,
            by_agent: false,
        })
    }

    /// What was found, in parts of the file of which picture.
    pub(crate) fn picked_shape(&self) -> Result<(Id, Vec<Stroke>)> {
        let open = self.drawing.pick.as_ref().ok_or_else(closed)?;
        let shape = open.shape.as_ref().filter(|_| open.asked.is_none());
        let shape = shape.ok_or_else(|| AppError::state("choose something first"))?;
        Ok((open.node, shape.outlines.clone()))
    }

    /// Does something with what was chosen.
    pub fn use_pick(&mut self, then: Then) -> Result<Outcome> {
        let open = self.drawing.pick.as_ref().ok_or_else(closed)?;
        if open.asked.is_some() {
            return Err(AppError::state("wait until it is found"));
        }
        let shape = open.shape.clone();
        let shape = shape.ok_or_else(|| AppError::state("choose something first"))?;
        let request = ThingRequest {
            clip: self.open_clip()?,
            node: open.node,
            points: Vec::new(),
            frame: None,
            shape: Some(shape),
            then,
            name: None,
            by_agent: false,
        };
        self.start_smart("pick_thing", SmartRequest::Thing(Box::new(request)))?;
        self.close_pick();
        Ok(Outcome::none())
    }

    /// Selects those of these new things that are layers of the open graphic.
    pub(crate) fn select_layers(&mut self, made: &[u64]) {
        let Ok(graphic) = self.own_graphic() else {
            return;
        };
        let layers = made.iter().map(|id| Id(*id));
        let layers: Vec<Id> = layers.filter(|id| graphic.node(*id).is_some()).collect();
        if !layers.is_empty() {
            self.take(layers, false);
            self.redraw_handles();
        }
    }

    pub(crate) fn pick_shown(&self) -> Option<PickJson> {
        let open = self.drawing.pick.as_ref()?;
        let node = self.own_graphic().ok()?.node(open.node)?;
        let (place, [w, h]) = self.on_file(node).ok()?;
        let on_canvas = |x: f64, y: f64| {
            place
                .apply([x * w, y * h])
                .map(|v| (v * 100.0).round() / 100.0)
        };
        let outlines = open.shape.iter().flat_map(|shape| &shape.outlines);
        let outlines = outlines.map(|own| {
            let points = own.points.0.iter();
            points.flat_map(|[x, y, _]| on_canvas(*x, *y)).collect()
        });
        let points = open.points.iter().map(|own| {
            let [x, y] = on_canvas(own.at[0], own.at[1]);
            PickPointJson {
                x,
                y,
                away: own.away,
            }
        });
        let state = match (open.asked, &open.error, &open.shape) {
            (Some(_), ..) => "looking",
            (_, Some(_), _) => "failed",
            (_, _, Some(_)) => "found",
            _ if open.points.is_empty() && open.frame.is_none() => "empty",
            _ => "nothing",
        };
        Some(PickJson {
            state: state.to_owned(),
            error: open.error.clone().unwrap_or_default(),
            outlines: outlines.collect(),
            points: points.collect(),
        })
    }
}
