//! Where layers meet the canvas. They wait in a [`Stack`] until somebody needs the picture below them,
//! so that the graphics card gets many at once. Everything it does, the processor can do too: without
//! a card, with one that fails, or when the work is too small to be worth the way there and back.

use std::sync::{Arc, OnceLock};

use reframe_engine::{composite_in, transform_frame};
use reframe_frame::{Light, Raster};
use reframe_gpu::{Gpu, GpuError, Layer};

use crate::error::{RenderError, Result};
use crate::kind::Draw;

/// Below this many placed pixels the processor is done before a picture has reached the card. Measured with
/// `cargo run --release -p reframe-gpu --example speed`.
const WORTH_THE_WAY: u64 = 1920 * 1080;

/// The graphics card of this computer, opened when it is needed for the first time.
#[derive(Default)]
pub(crate) struct Card(OnceLock<Option<Gpu>>);

impl Card {
    fn get(&self) -> Option<&Gpu> {
        let card = self.0.get_or_init(|| {
            // To find out whether a wrong picture comes from a driver.
            let off = std::env::var_os("REFRAME_GRAPHICS_CARD").is_some_and(|v| v == "off");
            if off { None } else { Gpu::open().ok() }
        });
        card.as_ref().filter(|card| !card.is_lost())
    }

    /// Its name, while it is used.
    pub(crate) fn name(&self) -> Option<&str> {
        self.get().map(Gpu::name)
    }
}

/// A canvas and the layers that lie on it but are not mixed in yet.
pub(crate) struct Stack<'a, S> {
    canvas: Raster<S>,
    waiting: Vec<Layer<S>>,
    light: Light,
    card: Option<&'a Card>,
}

impl<'a, S: Draw> Stack<'a, S> {
    pub(crate) fn new(canvas: Raster<S>, light: Light, card: Option<&'a Card>) -> Stack<'a, S> {
        Stack {
            canvas,
            waiting: Vec::new(),
            light,
            card,
        }
    }

    /// An empty stack of the same kind.
    pub(crate) fn beside(&self, canvas: Raster<S>) -> Stack<'a, S> {
        Stack::new(canvas, self.light, self.card)
    }

    /// A stack with the same picture, to lay something else on.
    pub(crate) fn copy(&mut self) -> Result<Stack<'a, S>> {
        let canvas = self.canvas()?.clone();
        Ok(self.beside(canvas))
    }

    pub(crate) fn lay(&mut self, layer: Layer<S>) {
        self.waiting.push(layer);
    }

    /// The canvas with everything on it.
    pub(crate) fn canvas(&mut self) -> Result<&mut Raster<S>> {
        self.mix()?;
        Ok(&mut self.canvas)
    }

    pub(crate) fn into_canvas(mut self) -> Result<Raster<S>> {
        self.mix()?;
        Ok(self.canvas)
    }

    fn mix(&mut self) -> Result<()> {
        let layers = std::mem::take(&mut self.waiting);
        if layers.is_empty() {
            return Ok(());
        }
        let size = (self.canvas.width(), self.canvas.height());
        let pixels = u64::from(size.0) * u64::from(size.1);
        // What lies as it is costs the processor next to nothing.
        let placed = layers.iter().filter(|layer| {
            let picture = (layer.picture.width(), layer.picture.height());
            !layer.transform.keeps(picture, size)
        });
        let work = placed.count() as u64 * pixels;
        if work >= WORTH_THE_WAY
            && let Some(card) = self.card.and_then(Card::get)
        {
            match card.draw(&mut self.canvas, &layers, self.light) {
                Ok(()) => return Ok(()),
                Err(GpuError::Engine(error)) => return Err(error.into()),
                // The canvas is as it was, and the processor can do it.
                Err(GpuError::None(_) | GpuError::Lost(_) | GpuError::TooLarge) => {}
            }
        }
        for layer in layers {
            let picture = (layer.picture.width(), layer.picture.height());
            // A picture that lies on the canvas as it is needs no copy.
            let placed = if layer.transform.keeps(picture, size) {
                layer.picture
            } else {
                Arc::new(S::in_light(self.light, &[&*layer.picture], |pictures| {
                    let (w, h) = size;
                    Ok::<_, RenderError>(transform_frame(pictures[0], &layer.transform, w, h)?)
                })?)
            };
            composite_in(
                self.light,
                &mut self.canvas,
                &placed,
                layer.mode,
                layer.opacity,
                None,
            )?;
        }
        Ok(())
    }
}
