//! What finds the thing at a place in a picture.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use reframe_engine::{ResizeFilter, resize};
use reframe_frame::Frame;
use reframe_neural::choose::{Answer, Chooser, Point, READ_SIDE, Seen};
use reframe_neural::models::ModelStore;

use super::shape::{Shape, coverage, outlined};
use crate::error::{AppError, Result};

/// The four files of the network, which do nothing without each other. The last two are the ones that are
/// opened; each finds its numbers beside it.
pub const CHOICE_MODELS: [&str; 4] = [
    "sam2-1-tiny-picture",
    "sam2-1-tiny-choice",
    "sam2-1-tiny-picture-graph",
    "sam2-1-tiny-choice-graph",
];
/// Pictures that stay read: about 60 MB each.
const KEPT: usize = 2;

/// Answers questions about pictures. Reading one can take seconds, so it is done away from the interface.
pub trait Finder: Send + Sync {
    /// `key` tells pictures apart; `load` is only called for one that was not read yet. `None` when there is
    /// nothing.
    fn find(
        &self,
        key: &str,
        load: &dyn Fn() -> Result<Frame>,
        points: &[Point],
        frame: Option<[f64; 4]>,
    ) -> Result<Option<Shape>>;
}

struct Known {
    key: String,
    picture: Frame,
    seen: Seen,
}

/// The network, loaded with the first question.
pub struct Network {
    reader: PathBuf,
    asker: PathBuf,
    loaded: Mutex<Option<Arc<Chooser>>>,
    known: Mutex<Vec<Arc<Known>>>,
}

fn failed(error: impl std::fmt::Display) -> AppError {
    AppError::state(error.to_string())
}

impl Network {
    pub fn open(store: &ModelStore) -> Result<Network> {
        let path = |id| store.path(id).map_err(failed);
        path(CHOICE_MODELS[0])?;
        path(CHOICE_MODELS[1])?;
        Ok(Network {
            reader: path(CHOICE_MODELS[2])?,
            asker: path(CHOICE_MODELS[3])?,
            loaded: Mutex::default(),
            known: Mutex::default(),
        })
    }

    fn chooser(&self) -> Result<Arc<Chooser>> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(chooser) = &*loaded {
            return Ok(Arc::clone(chooser));
        }
        let chooser = Chooser::load(&self.reader, &self.asker).map_err(failed)?;
        Ok(Arc::clone(loaded.insert(Arc::new(chooser))))
    }

    fn look(
        &self,
        chooser: &Chooser,
        key: &str,
        load: &dyn Fn() -> Result<Frame>,
    ) -> Result<Arc<Known>> {
        // Held while it reads: two questions about a new picture read it once.
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = known.iter().position(|own| own.key == key) {
            let own = known.remove(at);
            known.push(Arc::clone(&own));
            return Ok(own);
        }
        let picture = load()?;
        let (w, h) = (picture.width(), picture.height());
        let by = (READ_SIDE as f64 / f64::from(w.max(h))).min(1.0);
        let side = |v: u32| ((f64::from(v) * by).round() as u32).max(1);
        let picture = resize(&picture, side(w), side(h), ResizeFilter::Area).map_err(failed)?;
        let seen = chooser.look(&picture).map_err(failed)?;
        let own = Arc::new(Known {
            key: key.to_owned(),
            picture,
            seen,
        });
        if known.len() >= KEPT {
            known.remove(0);
        }
        known.push(Arc::clone(&own));
        Ok(own)
    }
}

impl Finder for Network {
    fn find(
        &self,
        key: &str,
        load: &dyn Fn() -> Result<Frame>,
        points: &[Point],
        frame: Option<[f64; 4]>,
    ) -> Result<Option<Shape>> {
        let chooser = self.chooser()?;
        let known = self.look(&chooser, key, load)?;
        let Answer { cells, .. } = chooser.choose(&known.seen, points, frame).map_err(failed)?;
        let cover = coverage(&cells, &known.picture);
        Ok(outlined(&cover, known.picture.width() as usize))
    }
}
