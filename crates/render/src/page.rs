//! Page clips: HTML and CSS, drawn by `reframe-page`.

use std::collections::VecDeque;
use std::sync::Arc;

use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::Fit;
use reframe_core::page::Page;
use reframe_core::project::{Id, Project};
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_page::parts::{Look, Part};
use reframe_page::{MAX_SIDE, PageError, Placed, Props, Stage};

use crate::error::{RenderError, Result};
use crate::graphic::{MAX_PIXELS, zoom_step};
use crate::renderer::{Ctx, Quality, Renderer};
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

/// Where the parts of a page are.
#[derive(Debug, Clone, PartialEq)]
pub struct Boxes {
    /// What the page is laid out for. The places are in its pixels.
    pub size: [u32; 2],
    /// Pixels of the canvas for one of the page, before the clip is moved or scaled.
    pub by: f64,
    pub elements: Vec<Placed>,
}

/// A box with these styles and nothing in it, for looks that a graphic cannot have: its picture, and the
/// size of that in pixels of the page. `None` when it cannot be drawn.
pub fn page_box(styles: &str, size: [f64; 2]) -> Option<(Frame, [f64; 2])> {
    let sides = size.map(|side| side.ceil().clamp(16.0, 4096.0));
    let [w, h] = sides;
    let html = format!(
        "<meta name=\"size\" content=\"{w}x{h}\"><style>body {{ margin: 0 }} div {{ box-sizing: border-box; \
         width: {}px; height: {}px; {styles} }}</style><div></div>",
        size[0], size[1]
    );
    // Twice as large, for when it is enlarged.
    let mut stage = Stage::new(&html, None, 2.0, Props::default()).ok()?;
    let frame = stage.frame(0.0).ok()?;
    Some((Frame::clone(&frame), sides))
}

/// What a page is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct Layers {
    /// What the page is laid out for. All sizes are in its pixels.
    pub size: [u32; 2],
    pub whole: Part,
    /// One list for each time.
    pub looks: Vec<Vec<Look>>,
}

fn seconds(at: Ticks) -> f64 {
    at.0 as f64 / TICKS_PER_SECOND as f64
}

fn failed(clip: &Clip, source: PageError) -> RenderError {
    RenderError::Page {
        clip: clip.id.0,
        source,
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
        let Some((key, mut stage, by)) = self.page_stage(ctx, clip, page, at, zoom)? else {
            return Ok(None);
        };
        let width = f64::from(key.layout[0]) * by;
        let frame = stage.frame(seconds(at));
        lock(&self.state).pages.put(key, stage);
        let frame = frame.map_err(|source| failed(clip, source))?;
        let density = f64::from(frame.width()) / width;
        Ok(Some((frame, density)))
    }

    /// Where the elements of a page are that have a name, at `t` on the timeline. `None` for another
    /// clip, and for a page that is not allowed.
    pub fn page_boxes(&self, project: &Project, clip: Id, t: Ticks) -> Result<Option<Boxes>> {
        let found = project.timeline.clip(clip);
        let clip = found.ok_or(RenderError::NoSuchClip(clip.0))?;
        let ClipKind::Page(page) = &clip.kind else {
            return Ok(None);
        };
        let quality = Quality {
            scale: self.options.preview_scale,
            use_proxies: self.options.use_proxies,
        };
        let ctx = self.ctx(project, quality, self.next_render());
        let rel = Ticks(t.0.saturating_sub(clip.start.0).clamp(0, clip.duration.0));
        let at = self.query_time(clip, rel)?;
        let Some((key, mut stage, by)) = self.page_stage(&ctx, clip, page, at, 1.0)? else {
            return Ok(None);
        };
        let size = key.layout;
        let elements = stage.boxes(seconds(at));
        lock(&self.state).pages.put(key, stage);
        let elements = elements.map_err(|source| failed(clip, source))?;
        Ok(Some(Boxes { size, by, elements }))
    }

    /// What a page is made of at the last of `times`, and how everything looks at each of them. Times
    /// count from the start of the clip. `None` for another clip, and for a page that is not allowed.
    pub fn page_layers(
        &self,
        project: &Project,
        clip: Id,
        times: &[Ticks],
    ) -> Result<Option<Layers>> {
        let found = project.timeline.clip(clip);
        let clip = found.ok_or(RenderError::NoSuchClip(clip.0))?;
        let ClipKind::Page(page) = &clip.kind else {
            return Ok(None);
        };
        let quality = Quality {
            scale: 1.0,
            use_proxies: false,
        };
        let ctx = self.ctx(project, quality, self.next_render());
        let times: Result<Vec<Ticks>> = times.iter().map(|at| self.query_time(clip, *at)).collect();
        let times = times?;
        let first = times.first().copied().unwrap_or_default();
        let Some((key, mut stage, _)) = self.page_stage(&ctx, clip, page, first, 1.0)? else {
            return Ok(None);
        };
        let times: Vec<f64> = times.into_iter().map(seconds).collect();
        let looks = stage.looks(&times).map_err(|source| failed(clip, source))?;
        let whole = stage.parts(times.last().copied().unwrap_or_default());
        let whole = whole.map_err(|source| failed(clip, source))?;
        Ok(whole.map(|whole| Layers {
            size: key.layout,
            whole,
            looks,
        }))
    }

    /// A stage for the page that is at `at` or before, and the pixels of the canvas for one of the
    /// page.
    fn page_stage(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        page: &Page,
        at: Ticks,
        zoom: f64,
    ) -> Result<Option<(Key, Stage, f64)>> {
        let Some(own) = page.size() else {
            return Ok(None);
        };
        let canvas = &ctx.project.canvas;
        let canvas = [f64::from(canvas.width), f64::from(canvas.height)];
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
        let kept = lock(&self.state).pages.take(&key, seconds(at));
        let stage = match kept {
            Some(stage) => stage,
            None => {
                let props = Props {
                    fonts: reframe_fx::text::own_fonts(),
                    pictures: self.page_pictures(ctx, clip, page)?,
                };
                let stage = Stage::new(page.html(), Some(layout), scale, props);
                stage.map_err(|source| failed(clip, source))?
            }
        };
        Ok(Some((key, stage, by)))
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
