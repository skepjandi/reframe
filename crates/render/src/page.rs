//! Page clips: HTML and CSS, drawn by `reframe-page`.

use std::collections::VecDeque;
use std::sync::Arc;

use reframe_core::clip::Clip;
use reframe_core::graphic::Fit;
use reframe_core::page::Page;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_page::{MAX_SIDE, Props, Stage};

use crate::error::{RenderError, Result};
use crate::graphic::{MAX_PIXELS, zoom_step};
use crate::renderer::{Ctx, Renderer};
use crate::source::{self, lock};

/// Several frames are drawn at once, and several clips can be pages.
const MOST_STAGES: usize = 12;

/// What a stage was made for: the text, the size it is laid out for, and the scale.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    html: String,
    layout: [u32; 2],
    scale: f64,
}

/// Pages that are not being drawn at the moment, the last ones behind.
#[derive(Default)]
pub struct Stages(VecDeque<(Key, Stage)>);

impl Stages {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The one that is just before `seconds`, because a page cannot go back; else any.
    fn take(&mut self, key: &Key, seconds: f64) -> Option<Stage> {
        let same = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, (known, _))| known == key);
        let near = |stage: &Stage| match stage.at() <= seconds {
            true => seconds - stage.at(),
            false => f64::INFINITY,
        };
        let best = same.min_by(|(_, (_, a)), (_, (_, b))| near(a).total_cmp(&near(b)));
        let place = best.map(|(place, _)| place)?;
        self.0.remove(place).map(|(_, stage)| stage)
    }

    fn put(&mut self, key: Key, stage: Stage) {
        if self.0.len() >= MOST_STAGES {
            self.0.pop_front();
        }
        self.0.push_back((key, stage));
    }
}

/// The size a page is laid out for on a canvas of another shape: the shorter sides match.
fn laid_out(page: [u32; 2], canvas: [f64; 2]) -> [u32; 2] {
    let shorter = f64::from(page[0].min(page[1]));
    let by = shorter / canvas[0].min(canvas[1]);
    // The side is between 1 and what fits into a picture.
    canvas.map(|side| (side * by).round().clamp(1.0, MAX_SIDE) as u32)
}

impl Renderer {
    /// The picture of a page at `at` of its own time, and its pixels per canvas pixel. `None` for a
    /// page that is not allowed; [`crate::unavailable`] says why.
    pub(crate) fn page_picture(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        page: &Page,
        at: Ticks,
        zoom: f64,
    ) -> Result<Option<(Arc<Frame>, f64)>> {
        let Some(own) = page.size() else {
            return Ok(None);
        };
        let canvas = &ctx.project.canvas;
        let canvas = [f64::from(canvas.width), f64::from(canvas.height)];
        // Canvas pixels for one of the page.
        let (layout, by) = match page.fit {
            Fit::Canvas => {
                let layout = laid_out(own, canvas);
                (layout, canvas[0] / f64::from(layout[0]))
            }
            Fit::Own => (own, 1.0),
        };
        let [width, height] = layout.map(|side| f64::from(side) * by * ctx.scale);
        let zoom = zoom_step(zoom).min((MAX_PIXELS / (width * height)).sqrt());
        let scale = by * ctx.scale * zoom;
        let key = Key {
            html: page.html().to_owned(),
            layout,
            scale,
        };
        let seconds = at.0 as f64 / TICKS_PER_SECOND as f64;
        let failed = |source| RenderError::Page {
            clip: clip.id.0,
            source,
        };
        let kept = lock(&self.state).pages.take(&key, seconds);
        let mut stage = match kept {
            Some(stage) => stage,
            None => {
                let props = Props {
                    fonts: reframe_fx::text::own_fonts(),
                    pictures: self.page_pictures(ctx, clip, page)?,
                };
                Stage::new(page.html(), Some(layout), scale, props).map_err(failed)?
            }
        };
        let frame = stage.frame(seconds);
        lock(&self.state).pages.put(key, stage);
        let frame = frame.map_err(failed)?;
        let density = f64::from(frame.width()) / (f64::from(layout[0]) * by);
        Ok(Some((frame, density)))
    }

    /// Videos and animated pictures show their first one.
    fn page_pictures(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        page: &Page,
    ) -> Result<Vec<(u64, Arc<Frame>)>> {
        let assets = page.assets().into_iter();
        let pictures = assets.map(|asset| {
            let file = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, asset)?;
            let frame = source::image_frame(&self.state, &file, Ticks::ZERO)?;
            Ok((asset.0, frame))
        });
        pictures.collect()
    }
}
