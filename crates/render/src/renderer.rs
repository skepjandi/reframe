//! The frame graph: one function from a project and a time to a picture.
//!
//! # Order of operations for the frame at time `t`
//!
//! 1. The canvas starts as the project background (solid, a blurred copy of the main clip, or an
//!    image).
//! 2. Tracks are drawn bottom-up: the main track, then the overlay tracks from the lowest to the
//!    topmost (`Timeline::overlay` is stored top to bottom). On a track at most one clip is
//!    active: `start <= t < start + duration`.
//! 3. An active clip becomes a picture, in this order:
//!    1. **source**: a video frame, a still or animated image, rendered text, or a compound
//!       clip's nested timeline, at the source time given by the clip's speed map (exact ticks;
//!       reverse shows the frame *before* the consumed end; freeze clips hold one source time);
//!    2. **chroma key**;
//!    3. **filter** (at its intensity);
//!    4. **adjustments, HSL, curves and LUT** (one fx `Look`);
//!    5. **effects**, in list order, each with its keyframed parameters;
//!    6. **mask** (multiplies the picture's alpha, in clip-normalized coordinates);
//!    7. **transform** (crop, flip, anchor, scale, rotation, position) onto the canvas, after the
//!       in, out and loop animation presets nudge the keyframed values;
//!    8. **composite** onto the canvas with the clip's blend mode and keyframed opacity.
//! 4. A clip inside a transition window blends the canvas *without* the clip into the canvas
//!    *with* it. At a cut with a touching neighbour on the same track, the neighbour stands in
//!    for the missing side: the previous clip continues past its end (holding its last picture
//!    when its source runs out) during the in-transition, and the next clip is shown from its
//!    first picture during the out-transition.
//! 5. An *effect clip* (an adjustment layer) applies steps 3-5 to everything drawn so far and
//!    mixes the result back by opacity and mask.
//!
//! Export calls exactly this function for every frame, so preview and export cannot disagree.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use reframe_ai::interp::{InterpConfig, PairFlow, interpolate_with, pair_flow};
use reframe_core::Background as CoreBackground;
use reframe_core::analysis::{Brightness, CameraPath};
use reframe_core::caption::{CaptionStyle, Cue};
use reframe_core::clip::{Clip, ClipKind, SourceColor};
use reframe_core::graphic::NodeKind;
use reframe_core::graphic::device::Screen;
use reframe_core::motion::{DEAF, Motion};
use reframe_core::project::{AssetKind, MAX_NESTING, Project, Timeline, Track};
use reframe_core::property::PropertyPath;
use reframe_core::text::{BOLD, REGULAR};
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_core::visual::{CropRect, Transform};
use reframe_engine::{Background, BlendMode, BlurKind, FitMode, Mask, ResizeFilter, transition};
use reframe_frame::{Frame, Light, Picture as AnyPicture, PictureSample, Raster, Sample};
use reframe_fx::effects::Context;
use reframe_fx::filters;
use reframe_fx::text::{FontSource, Stroke, TextAlign, TextStyle, render_text_highlighted};
use reframe_gpu::Layer;
use reframe_media::HdrToSdr;

use crate::convert;
use crate::error::{RenderError, Result};
use crate::graphic::device::screen_time;
use crate::kind::{Draw, kind_of, light_of, with_kind};
use crate::look;
use crate::mix::{Card, Stack};
use crate::options::RenderOptions;
use crate::pool::{BUDGET, Pool};
use crate::source::{self, Picture, State, VideoReader, lock};
use crate::text;
use crate::unavailable;

/// A rendered picture and the frame slot it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedFrame {
    /// Frame number at the project frame rate.
    pub index: i64,
    /// The exact start time of that frame.
    pub time: Ticks,
    pub frame: Frame,
}

/// What the caches hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    pub pictures: usize,
    pub bytes: usize,
    pub hits: u64,
    pub misses: u64,
    /// Open video decoders.
    pub decoders: usize,
}

/// Decode work since the renderer's caches were last cleared. Counts only; they never change a result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderCounters {
    pub decoders_opened: u64,
    pub seeks: u64,
    pub frames_converted: u64,
}

#[cfg(feature = "neural")]
pub trait CutoutResolver: Send + Sync {
    fn matte(&self, clip: u64, frame: &Frame)
    -> crate::error::Result<reframe_neural::matte::Alpha>;
}

/// Turns a project into pictures. Holds the decoder and picture caches, so keep one per open
/// project and reuse it across frames.
pub struct Renderer {
    pub(crate) root: PathBuf,
    pub(crate) options: RenderOptions,
    pub(crate) state: Mutex<State>,
    pub(crate) pool: Pool,
    /// Used only when the options allow it.
    card: Card,
    /// Numbers the renders, so a decoder read can tell how old it is.
    render_seq: AtomicU64,
    #[cfg(feature = "neural")]
    cutout_resolver: Option<Arc<dyn CutoutResolver>>,
}

pub(crate) struct Ctx<'a> {
    pub project: &'a Project,
    pub w: u32,
    pub h: u32,
    /// Output pixels per canvas pixel; `w` and `h` include it.
    pub scale: f64,
    pub use_proxies: bool,
    pub light: Light,
    /// The number of this render. Decoder reads carry it so the pool can tell old reads from new.
    pub frame: u64,
}

/// How good one picture must be. Every quality of a renderer shares its caches and decoders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    /// See [`RenderOptions::preview_scale`].
    pub scale: f64,
    pub use_proxies: bool,
}

/// A clip's picture before the effect chain, and whether it is placed at its pixel size.
struct Source<S> {
    frame: Arc<Raster<S>>,
    native: bool,
    /// Pixels of `frame` per pixel of the original: below 1 for a picture that was decoded smaller,
    /// a proxy, or a layer drawn at the preview's scale. Sizes given in pixels must shrink with it.
    density: f64,
}

/// How early the decoder of a clip about to begin is opened: longer than it takes to open a 4K
/// file and read to a picture between two key frames.
const DECODE_AHEAD: Ticks = Ticks(TICKS_PER_SECOND / 2);

fn black<S: Sample>() -> [S; 4] {
    [S::default(), S::default(), S::default(), S::FULL]
}

fn active(track: &Track, t: Ticks) -> Option<usize> {
    let after = track.clips.partition_point(|c| c.start <= t);
    let idx = after.checked_sub(1)?;
    let clip = &track.clips[idx];
    let end = clip.start.checked_add(clip.duration).ok()?;
    (t < end).then_some(idx)
}

fn apply_alpha<S: Draw>(frame: &Raster<S>, mask: &[u8]) -> Result<Raster<S>> {
    let mut data = frame.data().to_vec();
    for (px, &m) in data.chunks_exact_mut(4).zip(mask) {
        px[3] = S::alpha_from_unit(px[3].unit() * m.unit());
    }
    Ok(Raster::from_rgba(frame.width(), frame.height(), data)?)
}

/// `a + (b - a) * opacity * mask` per channel: replaces `a` with `b` by weight.
pub(crate) fn mix_frames<S: Draw>(
    a: &Raster<S>,
    b: &Raster<S>,
    opacity: f32,
    mask: Option<&Mask>,
) -> Result<Raster<S>> {
    let mut out = a.clone();
    let masks = mask.map(Mask::data);
    for (i, (o, s)) in out
        .data_mut()
        .chunks_exact_mut(4)
        .zip(b.data().chunks_exact(4))
        .enumerate()
    {
        let weight = opacity * masks.map_or(1.0, |m| f32::from(m[i]) / 255.0);
        if weight >= 1.0 {
            o.copy_from_slice(s);
        } else if weight > 0.0 {
            for (d, &v) in o.iter_mut().zip(s) {
                *d = S::from_level(d.level() + (v.level() - d.level()) * weight);
            }
        }
    }

    Ok(out)
}
fn draw_caption<S: Draw>(
    canvas: &mut Raster<S>,
    cue: &Cue,
    scale: f64,
    band_bottom: &mut u32,
) -> Result<()> {
    let default_style;
    let settings = match cue.style.as_ref() {
        Some(style) => style,
        None => {
            default_style = CaptionStyle::default();
            &default_style
        }
    };
    let color = settings.color;
    let font = if settings.font_family == "sans-serif" {
        FontSource::Bundled
    } else {
        FontSource::Family(settings.font_family.clone())
    };
    let style = TextStyle {
        font,
        size: (settings.size * scale).clamp(1.0, 1024.0) as f32,
        weight: if settings.bold { BOLD } else { REGULAR },
        italic: settings.italic,
        color: [color.r, color.g, color.b, color.a],
        stroke: settings.outline_color.map(|c| Stroke {
            color: [c.r, c.g, c.b, c.a],
            width: (2.0 * scale).clamp(0.0, 64.0) as f32,
        }),
        align: match settings.align {
            reframe_core::text::Align::Left => TextAlign::Left,
            reframe_core::text::Align::Center => TextAlign::Center,
            reframe_core::text::Align::Right => TextAlign::Right,
        },
        underline: settings.underline,
        max_width: Some((canvas.width() as f32 * 0.9).max(1.0)),
        ..TextStyle::default()
    };
    let highlight = settings
        .highlight_color
        .unwrap_or(reframe_core::Rgba::new(255, 220, 0, 255));
    let overlay = render_text_highlighted(
        &style,
        &cue.text,
        &settings.highlight_words,
        [highlight.r, highlight.g, highlight.b, highlight.a],
    )?
    .frame;
    let x0 = canvas.width().saturating_sub(overlay.width()) / 2;
    let y0 = band_bottom.saturating_sub(overlay.height());
    *band_bottom = y0.saturating_sub((8.0 * scale).round() as u32);
    for y in 0..overlay.height().min(canvas.height().saturating_sub(y0)) {
        for x in 0..overlay.width().min(canvas.width().saturating_sub(x0)) {
            let src_start = ((y * overlay.width() + x) * 4) as usize;
            let src = &overlay.data()[src_start..src_start + 4];
            if src[3] == 0 {
                continue;
            }
            let dst_start = ((y + y0) * canvas.width() + x + x0) as usize * 4;
            let dst = &mut canvas.data_mut()[dst_start..dst_start + 4];
            let below = [dst[0], dst[1], dst[2], dst[3]];
            let text = [src[0], src[1], src[2], src[3]];
            dst.copy_from_slice(&S::caption(below, text));
        }
    }
    Ok(())
}

fn gain_frame<S: Draw>(frame: &Raster<S>, gain: f64) -> Result<Raster<S>> {
    let mut data = frame.data().to_vec();
    for pixel in data.chunks_exact_mut(4) {
        for channel in &mut pixel[..3] {
            let level = f64::from(channel.level()) * gain;
            // Rounded here, bytes come out the same as when they were calculated in f64.
            let level = if channel.byte().is_some() {
                level.round()
            } else {
                level
            };
            *channel = S::from_level(level as f32);
        }
    }
    Ok(Raster::from_rgba(frame.width(), frame.height(), data)?)
}

#[cfg(feature = "neural")]
fn cutout_frame<S: Draw>(
    resolver: &dyn CutoutResolver,
    clip: u64,
    frame: &Raster<S>,
) -> Result<Raster<S>> {
    // The model knows normal pictures only.
    let alpha = resolver.matte(clip, &S::leave(frame.clone())?)?;
    if (alpha.width(), alpha.height()) != (frame.width(), frame.height()) {
        return Err(RenderError::CutoutSize {
            clip,
            width: frame.width(),
            height: frame.height(),
            mask_width: alpha.width(),
            mask_height: alpha.height(),
        });
    }
    apply_alpha(frame, alpha.data())
}

/// The tracks with pictures, in the order they are drawn.
fn from_below(timeline: &Timeline) -> impl Iterator<Item = &Track> {
    std::iter::once(&timeline.main).chain(timeline.overlay.iter().rev())
}

impl Renderer {
    /// A renderer for the project folder at `project_root` (the folder holding `media/`).
    pub fn new(project_root: impl Into<PathBuf>, options: RenderOptions) -> Result<Renderer> {
        options.validate()?;
        Ok(Renderer {
            root: project_root.into(),
            options,
            state: Mutex::new(State::new()),
            pool: Pool::new(BUDGET.decoders),
            card: Card::default(),
            render_seq: AtomicU64::new(0),
            #[cfg(feature = "neural")]
            cutout_resolver: None,
        })
    }

    #[cfg(feature = "neural")]
    pub fn with_cutout_resolver(
        project_root: impl Into<PathBuf>,
        options: RenderOptions,
        resolver: Arc<dyn CutoutResolver>,
    ) -> Result<Renderer> {
        let mut renderer = Self::new(project_root, options)?;
        renderer.cutout_resolver = Some(resolver);
        Ok(renderer)
    }

    /// Only the subject of a picture in a graphic. `node` tells it from others.
    #[cfg(feature = "neural")]
    pub(crate) fn cut_out(&self, clip: u64, node: u64, frame: &Frame) -> Result<Frame> {
        let resolver = self.cutout_resolver.as_deref();
        cutout_frame(
            resolver.ok_or(RenderError::CutoutUnavailable(clip))?,
            node,
            frame,
        )
    }

    #[cfg(not(feature = "neural"))]
    pub(crate) fn cut_out(&self, clip: u64, _: u64, _: &Frame) -> Result<Frame> {
        Err(RenderError::CutoutUnavailable(clip))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The graphics card that places and mixes layers, if one is allowed, there and working.
    pub fn graphics_card(&self) -> Option<&str> {
        let allowed = self.options.graphics_card;
        allowed.then(|| self.card.name()).flatten()
    }

    pub fn options(&self) -> RenderOptions {
        self.options
    }

    /// The size of the frames this renderer produces for `project`.
    pub fn canvas_size(&self, project: &Project) -> (u32, u32) {
        self.options
            .scaled_size(project.canvas.width, project.canvas.height)
    }

    pub fn cache_stats(&self) -> CacheStats {
        let decoders = self.pool.open_count();
        let state = lock(&self.state);
        CacheStats {
            pictures: state.frames.len(),
            bytes: state.frames.bytes(),
            hits: state.frames.hits(),
            misses: state.frames.misses(),
            decoders,
        }
    }

    /// Decode work since the caches were last cleared. A decoder that is reading now counts once
    /// its read returns.
    pub fn counters(&self) -> RenderCounters {
        self.pool.counters()
    }

    /// Drops every cached picture, decoder, image, LUT, probe and text bitmap, and resets the
    /// counters.
    pub fn clear_caches(&self) {
        *lock(&self.state) = State::new();
        self.pool.clear();
    }

    /// Closes the idle decoders and drops the cached pictures. Images, LUTs, probes, text bitmaps
    /// and the counters stay. Decoders that are reading now stay open and return to the pool.
    pub fn release_memory(&self) {
        let mut state = lock(&self.state);
        state.frames.clear();
        state.entered.clear();
        state.pages.clear();
        drop(state);
        self.pool.close_idle();
    }

    /// The picture of `project` at timeline time `t`, including any active caption cues.
    pub fn render_frame(&self, project: &Project, t: Ticks) -> Result<Frame> {
        self.render_frame_with(project, t, self.quality())
    }

    fn quality(&self) -> Quality {
        Quality {
            scale: self.options.preview_scale,
            use_proxies: self.options.use_proxies,
        }
    }

    pub(crate) fn ctx<'a>(&self, project: &'a Project, quality: Quality, frame: u64) -> Ctx<'a> {
        let options = RenderOptions {
            preview_scale: quality.scale,
            ..self.options
        };
        text::load_fonts(&self.root, project);
        lock(&self.state).use_fonts(reframe_fx::text::font_files());
        let (w, h) = options.scaled_size(project.canvas.width, project.canvas.height);
        Ctx {
            project,
            w,
            h,
            scale: quality.scale,
            use_proxies: quality.use_proxies,
            light: light_of(&project.canvas.color),
            frame,
        }
    }

    /// [`Renderer::render_frame`] at another quality than the renderer was made for.
    pub fn render_frame_with(
        &self,
        project: &Project,
        t: Ticks,
        quality: Quality,
    ) -> Result<Frame> {
        with_kind!(kind_of(&project.canvas.color), S => {
            Ok(S::leave(self.draw::<S>(project, t, quality)?)?)
        })
    }

    /// [`Renderer::render_frame`] in the precision and range the project is calculated in, for HDR
    /// screens and files.
    pub fn render_picture(&self, project: &Project, t: Ticks) -> Result<AnyPicture> {
        self.render_picture_with(project, t, self.quality())
    }

    /// [`Renderer::render_picture`] at another quality than the renderer was made for.
    pub fn render_picture_with(
        &self,
        project: &Project,
        t: Ticks,
        quality: Quality,
    ) -> Result<AnyPicture> {
        with_kind!(kind_of(&project.canvas.color), S => {
            Ok(S::picture(Arc::new(self.draw::<S>(project, t, quality)?)))
        })
    }

    fn draw<S: Draw>(&self, project: &Project, t: Ticks, quality: Quality) -> Result<Raster<S>> {
        if t < Ticks::ZERO {
            return Err(RenderError::NegativeTime(t.0));
        }
        let options = RenderOptions {
            preview_scale: quality.scale,
            ..self.options
        };
        options.validate()?;
        let ctx = self.ctx(project, quality, self.next_render());
        self.decode_together::<S>(&self.pictures_at(&ctx, t), ctx.frame, ctx.use_proxies);
        let canvas = if self.covering(&ctx, &project.timeline, t) > 0 {
            Raster::filled(ctx.w, ctx.h, black())?
        } else if options.no_background {
            Raster::new(ctx.w, ctx.h)?
        } else {
            self.background(&ctx, t)?
        };
        let mut frame = self.render_timeline(&ctx, &project.timeline, t, canvas, 0)?;
        let mut active = project.captions_at(t);
        active.sort_by_key(|cue| (cue.lane, cue.start, cue.id));
        let margin = (32.0 * ctx.scale).round() as u32;
        let mut band_bottom = frame.height().saturating_sub(margin);
        for cue in active {
            draw_caption(&mut frame, &cue, ctx.scale, &mut band_bottom)?;
        }
        Ok(frame)
    }

    /// The frame to show while the audio clock reads `clock`: the frame whose slot contains it,
    /// so playback shows exactly the pictures export writes.
    pub fn frame_for_clock(&self, project: &Project, clock: Ticks) -> Result<RenderedFrame> {
        let rate = project.canvas.frame_rate;
        let index = rate.frame_index(Ticks(clock.0.max(0)));
        let time = rate.frame_start(index)?;
        Ok(RenderedFrame {
            index,
            time,
            frame: self.render_frame(project, time)?,
        })
    }

    fn background<S: Draw>(&self, ctx: &Ctx<'_>, t: Ticks) -> Result<Raster<S>> {
        let (w, h) = (ctx.w, ctx.h);
        match &ctx.project.canvas.background {
            CoreBackground::Solid(c) => {
                let colour = S::enter(Arc::new(Frame::filled(1, 1, [c.r, c.g, c.b, c.a])?))?;
                let colour = colour.pixel(0, 0).unwrap_or(black());
                Ok(Background::Solid(colour).render(w, h)?)
            }
            CoreBackground::BlurMain { radius } => {
                let main = &ctx.project.timeline.main;
                let picture = match active(main, t) {
                    Some(idx) => {
                        let clip = &main.clips[idx];
                        let rel = Ticks(t.0 - clip.start.0);
                        match &clip.kind {
                            ClipKind::Media { .. } | ClipKind::Freeze { .. } => {
                                let shown = self.shown(ctx, clip, rel, rel, false)?;
                                let shrink = self.shrink_for(ctx, clip, &shown.transform)?;
                                self.source::<S>(ctx, clip, rel, 0, shrink)?
                                    .map(|s| s.frame)
                            }
                            _ => None,
                        }
                    }
                    None => None,
                };
                match picture {
                    Some(frame) => S::in_light(ctx.light, &[&*frame], |pictures| {
                        Ok(Background::Blurred {
                            source: pictures[0],
                            sigma: (radius / 100.0 * f64::from(w)) as f32,
                            kind: BlurKind::Gaussian,
                        }
                        .render(w, h)?)
                    }),
                    None => Ok(Background::Solid(black()).render(w, h)?),
                }
            }
            CoreBackground::Image { asset } => {
                let a = source::resolve(&self.root, &self.state, ctx.project, 0, *asset)?;
                if a.kind != AssetKind::Image {
                    return Err(RenderError::WrongAsset {
                        clip: 0,
                        asset: asset.0,
                        expected: "an image",
                    });
                }
                let image = source::image_frame(&self.state, &a, Ticks::ZERO)?;
                let image = source::entered::<S>(&self.state, image)?;
                S::in_light(ctx.light, &[&*image], |pictures| {
                    Ok(Background::Image {
                        image: pictures[0],
                        fit: FitMode::Fill,
                    }
                    .render(w, h)?)
                })
            }
        }
    }

    pub(crate) fn render_timeline<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        timeline: &Timeline,
        t: Ticks,
        canvas: Raster<S>,
        depth: usize,
    ) -> Result<Raster<S>> {
        if depth > MAX_NESTING {
            return Err(RenderError::bad_clip(0, "compound clips nest too deep"));
        }
        let mut stack = self.stack(ctx, canvas);
        for track in from_below(timeline).skip(self.lowest_seen(ctx, timeline, t)) {
            if !track.hidden
                && let Some(idx) = active(track, t)
            {
                self.apply_clip(ctx, track, idx, t, &mut stack, depth)?;
            }
        }
        stack.into_canvas()
    }

    /// A canvas to lay clips on, on the graphics card if that is allowed.
    pub(crate) fn stack<S: Draw>(&self, ctx: &Ctx<'_>, canvas: Raster<S>) -> Stack<'_, S> {
        let card = self.options.graphics_card.then_some(&self.card);
        Stack::new(canvas, ctx.light, card)
    }

    fn apply_clip<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        track: &Track,
        idx: usize,
        t: Ticks,
        stack: &mut Stack<'_, S>,
        depth: usize,
    ) -> Result<()> {
        let clip = &track.clips[idx];
        let rel = Ticks(t.0 - clip.start.0);
        if let Some(tr) = &clip.transition_in
            && rel < tr.duration
            && let Some(kind) = convert::transition_kind(&tr.kind)
        {
            let mut to = stack.copy()?;
            self.draw_clip(ctx, clip, rel, rel, &mut to, depth, false)?;
            // The stack itself becomes the picture it comes from.
            if let Some(prev) = idx.checked_sub(1).map(|i| &track.clips[i])
                && prev.end()? == clip.start
            {
                let src = Ticks(t.0 - prev.start.0);
                let vis = Ticks(src.0.min(prev.duration.0 - 1));
                self.draw_clip(ctx, prev, vis, src, stack, depth, true)?;
            }
            let p = convert::eased_progress(tr.ease, rel.0 as f64 / tr.duration.0 as f64);
            let to = to.into_canvas()?;
            let from = stack.canvas()?;
            *from = S::in_light(ctx.light, &[&*from, &to], |pictures| {
                Ok::<_, RenderError>(transition(
                    pictures[0],
                    pictures[1],
                    kind,
                    p,
                    convert::linear_ease(),
                )?)
            })?;
            return Ok(());
        }
        if let Some(tr) = &clip.transition_out {
            let start = clip.duration.0 - tr.duration.0;
            if rel.0 >= start
                && let Some(kind) = convert::transition_kind(&tr.kind)
            {
                let mut from = stack.copy()?;
                self.draw_clip(ctx, clip, rel, rel, &mut from, depth, false)?;
                if let Some(next) = track.clips.get(idx + 1)
                    && next.start == clip.end()?
                {
                    let src = Ticks(t.0 - next.start.0);
                    self.draw_clip(ctx, next, Ticks::ZERO, src, stack, depth, true)?;
                }
                let fraction = (rel.0 - start) as f64 / tr.duration.0 as f64;
                let p = convert::eased_progress(tr.ease, fraction);
                let from = from.into_canvas()?;
                let to = stack.canvas()?;
                *to = S::in_light(ctx.light, &[&from, &*to], |pictures| {
                    Ok::<_, RenderError>(transition(
                        pictures[0],
                        pictures[1],
                        kind,
                        p,
                        convert::linear_ease(),
                    )?)
                })?;
                return Ok(());
            }
        }
        self.draw_clip(ctx, clip, rel, rel, stack, depth, false)
    }

    /// Lays one clip on `stack`. `rel_vis` is the clip-relative time for keyframes and
    /// animations, `rel_src` the one for the source (they differ only for the neighbour that
    /// stands in during a transition, which skips in/out animations).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_clip<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_vis: Ticks,
        rel_src: Ticks,
        stack: &mut Stack<'_, S>,
        depth: usize,
        neighbour: bool,
    ) -> Result<()> {
        if clip.motion_blur > 0.0
            && self.draw_moving(ctx, clip, rel_vis, rel_src, stack, depth, neighbour)?
        {
            return Ok(());
        }
        let res = self.shown(ctx, clip, rel_vis, rel_src, neighbour)?;
        if let ClipKind::Effect = clip.kind {
            let canvas = stack.canvas()?;
            let below = Source {
                frame: Arc::new(canvas.clone()),
                native: true,
                density: ctx.scale,
            };
            let processed = self.grade(ctx, clip, &res, rel_vis, &below)?;
            let mask = match &res.mask {
                Some(m) => Some(convert::mask_spec(m, ctx.w, ctx.h).render(ctx.w, ctx.h)?),
                None => None,
            };
            *canvas = mix_frames(canvas, &processed, res.opacity as f32, mask.as_ref())?;
            return Ok(());
        }
        let shrink = self.shrink_for(ctx, clip, &res.transform)?;
        let Some(mut source) = self.source(ctx, clip, rel_src, depth, shrink)? else {
            return Ok(());
        };
        let frame = &mut source.frame;
        if clip.cutout {
            #[cfg(feature = "neural")]
            {
                let resolver = self
                    .cutout_resolver
                    .as_deref()
                    .ok_or(RenderError::CutoutUnavailable(clip.id.0))?;
                *frame = Arc::new(cutout_frame(resolver, clip.id.0, frame)?);
            }
            #[cfg(not(feature = "neural"))]
            return Err(RenderError::CutoutUnavailable(clip.id.0));
        }
        if let Some(key) = clip.deflicker.and_then(|deflicker| deflicker.analysis)
            && let Some(light) = source::measured::<Brightness>(&self.root, &self.state, &key)
            && let Some(gain) = light.at(&key, self.query_time(clip, rel_src)?)
        {
            *frame = Arc::new(gain_frame(frame, gain)?);
        }
        if let Some(key) = &clip.chroma_key {
            *frame = Arc::new(reframe_engine::chroma_key(
                frame,
                &convert::chroma_key(key),
            )?);
        }
        let mut frame = self.grade(ctx, clip, &res, rel_vis, &source)?;
        let (fw, fh) = (frame.width(), frame.height());
        if let Some(m) = &res.mask {
            let mask = convert::mask_spec(m, fw, fh).render(fw, fh)?;
            frame = Arc::new(apply_alpha(&frame, mask.data())?);
        }
        if let Some(wipe) = look::wiped(&res.motion) {
            frame = Arc::new(look::wipe(&frame, wipe, &res.transform.crop));
        }
        let extra = if source.native {
            let (cw, ch) = match &clip.kind {
                ClipKind::Text(_) => (ctx.w, ctx.h),
                _ => (ctx.project.canvas.width, ctx.project.canvas.height),
            };
            // A sticker is placed by the size of its file, a title by the canvas it was drawn for.
            let density = match &clip.kind {
                ClipKind::Text(_) => 1.0,
                _ => source.density,
            };
            let part = |side: u32, of: u32| f64::from(side) / density / f64::from(of);
            part(fw, cw).max(part(fh, ch))
        } else {
            1.0
        };
        let scale = f64::from(ctx.w) / f64::from(ctx.project.canvas.width);
        let transform = convert::engine_transform(&res.transform, scale, extra, FitMode::Fit);
        let mut layer = Layer {
            picture: frame,
            transform,
            mode: convert::blend_mode(clip.blend),
            opacity: res.opacity as f32,
        };
        // Blur and glow go over the edge of the picture, so they need it on the canvas.
        if look::softens(&res.motion) {
            let mut alone = stack.beside(Raster::new(ctx.w, ctx.h)?);
            alone.lay(Layer {
                mode: BlendMode::Normal,
                opacity: 1.0,
                ..layer
            });
            let placed = Arc::new(alone.into_canvas()?);
            layer.picture = look::soften(placed, &res.motion, ctx.light)?;
            layer.transform = reframe_engine::Transform::default();
        }
        stack.lay(layer);
        Ok(())
    }

    /// How the clip is placed and looks at `rel_vis`: keyframes, stabilization and animations.
    fn shown(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_vis: Ticks,
        rel_src: Ticks,
        neighbour: bool,
    ) -> Result<convert::Resolved> {
        let mut res = convert::resolve(clip, rel_vis);
        if let Some(stabilization) = clip.stabilization
            && let Some(key) = stabilization.analysis
            && let Some(path) = source::measured::<CameraPath>(&self.root, &self.state, &key)
            && let Some(source) = self.source_size(ctx, clip)?
            && let Some((sample, zoom)) = path.at(
                &key,
                self.query_time(clip, rel_src)?,
                stabilization.strength,
            )
        {
            let canvas = &ctx.project.canvas;
            convert::stabilize(
                &mut res.transform,
                &sample,
                zoom,
                source,
                (f64::from(canvas.width), f64::from(canvas.height)),
            );
        }
        let canvas = &ctx.project.canvas;
        let motion = self.motion(ctx, clip, rel_vis, neighbour);
        let [x, y] = motion.offset([f64::from(canvas.width), f64::from(canvas.height)]);
        res.opacity = (res.opacity * motion.opacity).clamp(0.0, 1.0);
        res.transform.position_x += x;
        res.transform.position_y += y;
        res.transform.scale_x *= motion.scale;
        res.transform.scale_y *= motion.scale;
        res.transform.rotation += motion.rotation;
        res.motion = motion;
        Ok(res)
    }

    /// How many times smaller than the file a clip's picture can be decoded without losing detail
    /// on the canvas: 1, 2, 4 or 8. Few steps, so that an animated size does not ask for a new
    /// picture on every frame. Always 1 at full scale: what is exported comes from full pictures.
    fn shrink_for(&self, ctx: &Ctx<'_>, clip: &Clip, placed: &Transform) -> Result<u32> {
        if ctx.scale >= 1.0 {
            return Ok(1);
        }
        let Some((width, height)) = self.source_size(ctx, clip)? else {
            return Ok(1);
        };
        let crop = &placed.crop;
        let seen = (
            (width * (1.0 - crop.left - crop.right)).max(1.0),
            (height * (1.0 - crop.top - crop.bottom)).max(1.0),
        );
        // Output pixels per picture pixel. A sticker's file is as large as it is on the canvas.
        let drawn = match clip.kind {
            ClipKind::Sticker { .. } => ctx.scale,
            _ => (f64::from(ctx.w) / seen.0).min(f64::from(ctx.h) / seen.1),
        } * placed.scale_x.abs().max(placed.scale_y.abs());
        let fits = |by: &u32| drawn * f64::from(*by) <= 1.0;
        Ok([8, 4, 2].into_iter().find(fits).unwrap_or(1))
    }

    /// What the animations of the whole clip do to it. One that stands in for the missing side of
    /// a transition does not come or go.
    pub(crate) fn motion(&self, ctx: &Ctx<'_>, clip: &Clip, rel: Ticks, neighbour: bool) -> Motion {
        let ears = |listen: &_, rel| self.hears(ctx.project, clip, listen, rel);
        let motions = clip.motions(rel, &ears);
        match neighbour {
            true => motions.without_ends().of(None),
            false => motions.of(None),
        }
    }

    /// Filter, adjustments (with HSL, curves and LUT) and effects, in that order.
    fn grade<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        res: &convert::Resolved,
        rel: Ticks,
        source: &Source<S>,
    ) -> Result<Arc<Raster<S>>> {
        let mut frame = Arc::clone(&source.frame);
        if let Some(f) = &clip.filter
            && let Some(def) = filters::get(&f.id)
            && f.intensity > 0.0
        {
            frame = Arc::new(def.apply_with_strength(&frame, f.intensity as f32)?);
        }
        let lut = match clip.lut {
            Some(id) => {
                let asset = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, id)?;
                if asset.kind != AssetKind::Lut {
                    return Err(RenderError::WrongAsset {
                        clip: clip.id.0,
                        asset: id.0,
                        expected: "a LUT",
                    });
                }
                let colors = ctx.project.asset(id).map(|a| a.lut_colors);
                Some((
                    source::lut(&self.state, &asset)?,
                    colors.unwrap_or_default(),
                ))
            }
            None => None,
        };
        let look = convert::look(&res.adjustments, lut, clip.id.0);
        if !look.is_neutral() {
            frame = Arc::new(look.apply(&frame)?);
        }
        for effect in clip.effects.iter().filter(|e| e.enabled) {
            let Some(def) = unavailable::effect(effect) else {
                continue;
            };
            let mut params = convert::effect_params(def, &effect.params, |name| {
                clip.value_at(
                    &reframe_core::property::PropertyPath::Effect {
                        uid: effect.uid,
                        param: name.to_owned(),
                    },
                    rel,
                )
            });
            convert::scale_pixel_effect_params(def, &mut params, source.density);
            frame = Arc::new(def.apply(
                &frame,
                &params,
                &Context::at(rel.as_secs_f64()).in_light(ctx.light),
            )?);
        }
        Ok(frame)
    }

    /// The source time to ask a media file for; see [`Clip::shown_source_time`].
    pub(crate) fn query_time(&self, clip: &Clip, rel: Ticks) -> Result<Ticks> {
        let map = clip.time_map()?;
        Ok(clip.shown_source_time(&map, rel)?)
    }

    /// The number of a new render.
    pub(crate) fn next_render(&self) -> u64 {
        self.render_seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// A reader for the video pictures of render `frame`.
    pub(crate) fn reader(&self, frame: u64, use_proxies: bool) -> VideoReader<'_> {
        VideoReader {
            root: &self.root,
            state: &self.state,
            pool: &self.pool,
            hardware: self.options.hardware,
            use_proxies,
            frame,
        }
    }

    /// The video pictures that the visible clips show at `t`. Slow motion and transitions need
    /// others besides, which are read when they are drawn. A clip that cannot be read is left out;
    /// drawing it reports why.
    fn pictures_at(&self, ctx: &Ctx<'_>, t: Ticks) -> Vec<Picture> {
        let timeline = &ctx.project.timeline;
        let mut wanted: Vec<Picture> = Vec::new();
        let seen = from_below(timeline).skip(self.lowest_seen(ctx, timeline, t));
        for track in seen.filter(|track| !track.hidden) {
            let clip = active(track, t).map(|index| &track.clips[index]);
            let Some(clip) = clip.filter(|clip| !clip.slowmo) else {
                continue;
            };
            if clip.transition_in.is_some() || clip.transition_out.is_some() {
                continue;
            }
            let rel = Ticks(t.0 - clip.start.0);
            for picture in self.pictures(ctx, clip, rel) {
                if !wanted.contains(&picture) {
                    wanted.push(picture);
                }
            }
        }
        wanted
    }

    /// The first track, from below, that can be seen at `t`: a video that fills the canvas hides
    /// everything under it.
    fn lowest_seen(&self, ctx: &Ctx<'_>, timeline: &Timeline, t: Ticks) -> usize {
        self.covering(ctx, timeline, t).saturating_sub(1)
    }

    /// The number, from below and counted from 1, of the topmost track whose clip hides all under
    /// it; 0 when there is none.
    fn covering(&self, ctx: &Ctx<'_>, timeline: &Timeline, t: Ticks) -> usize {
        let hides = |track: &&Track| {
            !track.hidden
                && active(track, t).is_some_and(|index| self.fills(ctx, &track.clips[index]))
        };
        let tracks = 1 + timeline.overlay.len();
        let above = std::iter::once(&timeline.main)
            .chain(timeline.overlay.iter().rev())
            .rev();
        above
            .enumerate()
            .find(|(_, track)| hides(track))
            .map_or(0, |(index, _)| tracks - index)
    }

    /// Whether the clip is a plain, opaque video that covers the canvas exactly, all the time it
    /// is shown. Anything that could let something through says no.
    fn fills(&self, ctx: &Ctx<'_>, clip: &Clip) -> bool {
        let ClipKind::Media { asset } = &clip.kind else {
            return false;
        };
        let plain = clip.opacity == 1.0
            && clip.blend == reframe_core::visual::BlendMode::Normal
            && clip.transform == Transform::default()
            && clip.keyframes.is_empty()
            && clip.effects.is_empty()
            && clip.mask.is_none()
            && clip.chroma_key.is_none()
            && !clip.cutout
            && clip.transition_in.is_none()
            && clip.transition_out.is_none()
            && clip.animations.is_empty()
            && clip.stabilization.is_none();
        if !plain {
            return false;
        }
        let asset = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, *asset);
        let probe = asset
            .ok()
            .filter(|asset| matches!(asset.kind, AssetKind::Video))
            .and_then(|asset| source::probe(&self.state, &asset).ok());
        let Some(video) = probe.as_ref().and_then(|probe| probe.video.as_ref()) else {
            return false;
        };
        let same_shape =
            u64::from(video.width) * u64::from(ctx.h) == u64::from(video.height) * u64::from(ctx.w);
        same_shape && !video.has_alpha
    }

    /// Whether the pictures at `a` and `b` are the same because nothing moves: only stills, titles
    /// and colours without animation are shown, the same ones at both times.
    pub(crate) fn is_still(&self, project: &Project, a: Ticks, b: Ticks) -> bool {
        let timeline = &project.timeline;
        if matches!(project.canvas.background, CoreBackground::BlurMain { .. }) {
            return false;
        }
        let same = from_below(timeline)
            .filter(|track| !track.hidden)
            .all(|track| {
                let clip = active(track, a);
                clip == active(track, b)
                    && clip.is_none_or(|index| self.holds_still(project, &track.clips[index]))
            });
        same && project.captions_at(a) == project.captions_at(b)
    }

    fn holds_still(&self, project: &Project, clip: &Clip) -> bool {
        let moves = !clip.keyframes.is_empty()
            || !clip.effects.is_empty()
            || clip.transition_in.is_some()
            || clip.transition_out.is_some()
            || !clip.animations.is_empty();
        if moves {
            return false;
        }
        match &clip.kind {
            ClipKind::Freeze { .. } => true,
            ClipKind::Text(content) => content.char_animation.is_none(),
            ClipKind::Media { asset } | ClipKind::Sticker { asset } => {
                let asset = source::resolve(&self.root, &self.state, project, clip.id.0, *asset);
                asset.is_ok_and(|asset| {
                    matches!(asset.kind, AssetKind::Image)
                        && source::is_still_image(&self.state, &asset)
                })
            }
            ClipKind::Graphic(graphic) => self.graphic_holds_still(project, clip, graphic),
            ClipKind::Page(page) => page.length().is_none(),
            ClipKind::Effect | ClipKind::Compound { .. } => false,
        }
    }

    /// Decodes what the frame at `t` shows, so that drawing it later finds it.
    pub(crate) fn decode_for(&self, project: &Project, t: Ticks) {
        let ctx = self.ctx(project, self.quality(), self.next_render());
        let wanted = self.pictures_at(&ctx, t);
        with_kind!(kind_of(&project.canvas.color), S => {
            self.decode_together::<S>(&wanted, ctx.frame, ctx.use_proxies)
        });
    }

    /// The video pictures that a clip shows at `rel`: its own, or those on the screens of devices.
    fn pictures(&self, ctx: &Ctx<'_>, clip: &Clip, rel: Ticks) -> Vec<Picture> {
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return self
                .picture(ctx, clip, rel)
                .ok()
                .flatten()
                .into_iter()
                .collect();
        };
        let mut found = Vec::new();
        graphic.visit(&mut |node| {
            let NodeKind::Device(device) = &node.kind else {
                return;
            };
            if let (
                Some(Screen::Media {
                    asset, from, speed, ..
                }),
                false,
            ) = (&device.screen, node.hidden)
                && let Ok(file) =
                    source::resolve(&self.root, &self.state, ctx.project, clip.id.0, *asset)
                && file.kind == AssetKind::Video
            {
                let time = screen_time(*from, *speed, rel);
                found.push(self.screen_picture(ctx, clip, file, time));
            }
        });
        found
    }

    /// A picture of a video on the screen of a device. A preview reads it smaller, but at least as
    /// large as the whole canvas is.
    pub(crate) fn screen_picture(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        asset: source::Resolved,
        time: Ticks,
    ) -> Picture {
        let probe = source::probe(&self.state, &asset).ok();
        let video = probe.as_ref().and_then(|probe| probe.video.as_ref());
        let longest = video.map_or(0, |video| video.width.max(video.height));
        let wanted = ctx.w.max(ctx.h).max(1);
        let fits = |by: &u32| ctx.scale < 1.0 && longest / by >= wanted;
        Picture {
            time,
            shrink: [8, 4, 2].into_iter().find(fits).unwrap_or(1),
            hdr_to_sdr: self.hdr_to_sdr(clip),
            asset,
        }
    }

    /// The video picture that a media clip shows at `rel`.
    fn picture(&self, ctx: &Ctx<'_>, clip: &Clip, rel: Ticks) -> Result<Option<Picture>> {
        let ClipKind::Media { asset } = &clip.kind else {
            return Ok(None);
        };
        let asset = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, *asset)?;
        if !matches!(asset.kind, AssetKind::Video) {
            return Ok(None);
        }
        let shown = self.shown(ctx, clip, rel, rel, false)?;
        Ok(Some(Picture {
            time: self.query_time(clip, rel)?,
            shrink: self.shrink_for(ctx, clip, &shown.transform)?,
            hdr_to_sdr: self.hdr_to_sdr(clip),
            asset,
        }))
    }

    fn hdr_to_sdr(&self, clip: &Clip) -> HdrToSdr {
        match clip.source_color {
            SourceColor::Automatic => self.options.hdr_to_sdr,
            SourceColor::Off => HdrToSdr::Off,
        }
    }

    /// Decodes pictures at the same time, so that layers do not wait for each other. They go to the
    /// picture cache, where drawing finds them; the output does not depend on this step.
    fn decode_together<S: Draw>(&self, wanted: &[Picture], frame: u64, use_proxies: bool) {
        let reader = self.reader(frame, use_proxies);
        let missing = |p: &&Picture| !reader.is_cached(p, S::KIND);
        let wanted: Vec<&Picture> = wanted.iter().filter(missing).collect();
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some(p) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                // Drawing reads it again and reports any error.
                let _ = reader.frame::<S>(p);
            }
        };
        // Ordinary threads, not rayon: see `Pool::read`. One that does not start leaves its work to
        // the others.
        std::thread::scope(|scope| {
            for _ in 1..wanted.len().min(BUDGET.decoders) {
                let _ = std::thread::Builder::new().spawn_scoped(scope, work);
            }
            work();
        });
    }

    /// Decodes ahead of the playback position `t`: the pictures of the next frame, and the first
    /// ones of clips that begin soon, so that a cut does not wait for a file to open.
    pub fn decode_ahead(&self, project: &Project, t: Ticks, quality: Quality) {
        with_kind!(kind_of(&project.canvas.color), S => {
            self.decode_ahead_as::<S>(project, t, quality)
        });
    }

    fn decode_ahead_as<S: Draw>(&self, project: &Project, t: Ticks, quality: Quality) {
        // The number of the frame on screen: its decoders are still needed for the next one, so a
        // clip about to begin gets one of its own.
        let shown = self.render_seq.load(Ordering::Relaxed);
        let ctx = self.ctx(project, quality, shown);
        let step = project.canvas.frame_rate.ticks_per_frame();
        let mut wanted = self.pictures_at(&ctx, Ticks(t.0.saturating_add(step.0)));
        self.decode_together::<S>(&wanted, self.next_render(), ctx.use_proxies);
        let soon = t.0.saturating_add(DECODE_AHEAD.0);
        wanted.clear();
        let tracks = project.timeline.tracks().filter(|(track, _)| !track.hidden);
        for clip in tracks.flat_map(|(track, _)| &track.clips) {
            if t < clip.start && clip.start.0 <= soon {
                wanted.extend(self.pictures(&ctx, clip, Ticks::ZERO));
            }
        }
        wanted.truncate(BUDGET.decoders / 2);
        let now = self.render_seq.load(Ordering::Relaxed);
        self.decode_together::<S>(&wanted, now, ctx.use_proxies);
    }

    fn decode<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        asset: reframe_core::project::Id,
        t: Ticks,
        shrink: u32,
    ) -> Result<Option<Arc<Raster<S>>>> {
        let a = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, asset)?;
        match a.kind {
            AssetKind::Video => {
                let reader = self.reader(ctx.frame, ctx.use_proxies);
                Ok(Some(reader.frame(&Picture {
                    asset: a,
                    time: t,
                    shrink,
                    hdr_to_sdr: self.hdr_to_sdr(clip),
                })?))
            }
            AssetKind::Image => {
                let image = source::image_frame(&self.state, &a, t)?;
                Ok(Some(source::entered(&self.state, image)?))
            }
            AssetKind::Audio => Ok(None),
            AssetKind::Lut | AssetKind::Font => Err(RenderError::WrongAsset {
                clip: clip.id.0,
                asset: asset.0,
                expected: "a picture or video",
            }),
        }
    }

    /// The upright pixel size of the original video behind `clip` (never a proxy's). `None` for
    /// anything else.
    fn source_size(&self, ctx: &Ctx<'_>, clip: &Clip) -> Result<Option<(f64, f64)>> {
        let Some(asset) = clip.asset() else {
            return Ok(None);
        };
        let asset = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, asset)?;
        if asset.kind != AssetKind::Video {
            return Ok(None);
        }
        let probe = source::probe(&self.state, &asset)?;
        Ok(probe
            .video
            .as_ref()
            .map(|v| (f64::from(v.width), f64::from(v.height))))
    }

    fn slowmo_frame<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        asset: reframe_core::project::Id,
        rel: Ticks,
        shrink: u32,
    ) -> Result<Option<Arc<Raster<S>>>> {
        if !clip.slowmo || clip.speed.reverse {
            return Ok(None);
        }
        let step = ctx.project.canvas.frame_rate.ticks_per_frame();
        let map = clip.time_map()?;
        let next = Ticks(rel.0.saturating_add(step.0));
        if map.consumed(next)?.0.saturating_sub(map.consumed(rel)?.0) >= step.0 {
            return Ok(None);
        }
        let source_time = map.source_time(rel)?;
        let frame_index = source_time.0.div_euclid(step.0);
        let start = Ticks(frame_index * step.0);
        let end = start.checked_add(step)?;
        let progress = ((source_time.0 - start.0) as f64 / step.0 as f64) as f32;
        if progress <= 0.0 {
            return self.decode(ctx, clip, asset, start, shrink);
        }
        let Some(first) = self.decode(ctx, clip, asset, start, shrink)? else {
            return Ok(None);
        };
        let Some(second) = self.decode(ctx, clip, asset, end, shrink)? else {
            return Ok(Some(first));
        };
        let config = InterpConfig::default();
        let flow = self.flow_between(&first, &second, &config)?;
        let between = interpolate_with(&first, &second, &flow, progress, &config)?;
        Ok(Some(Arc::new(between)))
    }

    /// The movement between two pictures. Slow motion asks for it again for every picture between
    /// them, so the last few are kept.
    fn flow_between<S: Draw>(
        &self,
        first: &Arc<Raster<S>>,
        second: &Arc<Raster<S>>,
        config: &InterpConfig,
    ) -> Result<Arc<PairFlow>> {
        let is =
            |kept: &AnyPicture, picture| S::of(kept).is_some_and(|kept| Arc::ptr_eq(kept, picture));
        let same = |(a, b, _): &&source::Movement| is(a, first) && is(b, second);
        if let Some((_, _, flow)) = lock(&self.state).flows.iter().find(same) {
            return Ok(Arc::clone(flow));
        }
        // The movement is measured on normal pictures, whatever the project is drawn in.
        let (from, to) = (
            S::leave(first.as_ref().clone())?,
            S::leave(second.as_ref().clone())?,
        );
        let flow = Arc::new(pair_flow(&from, &to, config)?);
        let mut state = lock(&self.state);
        if state.flows.len() >= source::MAX_FLOWS {
            state.flows.pop_front();
        }
        let pictures = [first, second].map(|picture| S::picture(Arc::clone(picture)));
        let [from, to] = pictures;
        let movement = (from, to, Arc::clone(&flow));
        state.flows.push_back(movement);
        Ok(flow)
    }

    /// The raw picture of a clip at `rel_src`, `None` when the clip has nothing to draw. A video
    /// picture comes `shrink` times smaller than its file.
    fn source<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_src: Ticks,
        depth: usize,
        shrink: u32,
    ) -> Result<Option<Source<S>>> {
        let (frame, native) = match &clip.kind {
            ClipKind::Media { asset } => {
                let t = self.query_time(clip, rel_src)?;
                let frame = match self.slowmo_frame(ctx, clip, *asset, rel_src, shrink)? {
                    Some(between) => Some(between),
                    None => self.decode(ctx, clip, *asset, t, shrink)?,
                };
                (frame, false)
            }
            ClipKind::Freeze { asset, source_time } => {
                let frame = self.decode(ctx, clip, *asset, *source_time, shrink)?;
                (frame, false)
            }
            ClipKind::Sticker { asset } => {
                let t = self.query_time(clip, rel_src)?;
                (self.decode(ctx, clip, *asset, t, shrink)?, true)
            }
            ClipKind::Text(content) => {
                let frame = self.text_picture(clip, content, ctx.scale, ctx.w, rel_src)?;
                let entered = frame.map(|frame| source::entered(&self.state, frame));
                (entered.transpose()?, true)
            }
            ClipKind::Compound { timeline } => {
                let t = self.query_time(clip, rel_src)?;
                let transparent = Raster::new(ctx.w, ctx.h)?;
                let inner = self.render_timeline(ctx, timeline, t, transparent, depth + 1)?;
                (Some(Arc::new(inner)), false)
            }
            ClipKind::Graphic(graphic) => {
                let placed = self.shown(ctx, clip, rel_src, rel_src, false)?.transform;
                let zoom = placed.scale_x.abs().max(placed.scale_y.abs());
                let (frame, density) = self.graphic_picture(ctx, clip, graphic, rel_src, zoom)?;
                return Ok(Some(Source {
                    frame: source::entered(&self.state, frame)?,
                    native: true,
                    density,
                }));
            }
            ClipKind::Page(page) => {
                let placed = self.shown(ctx, clip, rel_src, rel_src, false)?.transform;
                let zoom = placed.scale_x.abs().max(placed.scale_y.abs());
                let at = self.query_time(clip, rel_src)?;
                let Some((frame, density)) = self.page_picture(ctx, clip, page, at, zoom)? else {
                    return Ok(None);
                };
                return Ok(Some(Source {
                    frame: source::entered(&self.state, frame)?,
                    native: true,
                    density,
                }));
            }
            ClipKind::Effect => (None, false),
        };
        let Some(frame) = frame else {
            return Ok(None);
        };
        let density = match clip.kind {
            ClipKind::Text(_) | ClipKind::Compound { .. } => ctx.scale,
            _ => self
                .source_size(ctx, clip)?
                .map_or(1.0, |(width, _)| f64::from(frame.width()) / width),
        };
        Ok(Some(Source {
            frame,
            native,
            density,
        }))
    }

    fn text_picture(
        &self,
        clip: &Clip,
        content: &reframe_core::text::TextContent,
        scale: f64,
        canvas_w: u32,
        rel: Ticks,
    ) -> Result<Option<Arc<Frame>>> {
        if content.text.trim().is_empty() {
            return Ok(None);
        }
        let now = text::Now {
            color: clip
                .keyframes
                .get(&PropertyPath::TextColor)
                .and_then(|track| track.sample(rel)?.color()),
            weight: clip
                .keyframes
                .get(&PropertyPath::TextWeight)
                .and_then(|track| track.sample(rel)?.number()),
            count: clip.motions(rel, DEAF).of(None).count,
            animation: text::animation(clip.id.0, content, clip.duration, rel),
            pieces: clip.motions(rel, DEAF).pieces(None),
        };
        // A mask, a crop and an anchor go by the picture of the text at rest.
        let whole = clip.mask.is_none()
            && convert::resolve(clip, rel).transform.crop == CropRect::default()
            && (clip.transform.anchor_x, clip.transform.anchor_y) == (0.5, 0.5);
        let still = now.pieces.is_empty() && now.count == 1.0;
        let look = (now.color, now.weight, &now.animation, whole);
        let key = format!("{content:?}|{scale}|{canvas_w}|{look:?}");
        if still && let Some(hit) = lock(&self.state).text.get(&key) {
            return Ok(Some(Arc::clone(hit)));
        }
        let picture = text::clip_picture(content, &now, scale, canvas_w, whole)?;
        let frame = Arc::new(picture);
        if !still {
            return Ok(Some(frame));
        }
        lock(&self.state).remember_text(key, Arc::clone(&frame));
        Ok(Some(frame))
    }

    /// Resizes a picture with the high quality filter used for thumbnails.
    pub(crate) fn shrink(frame: &Frame, height: u32) -> Result<Frame> {
        let (w, h) = (frame.width(), frame.height());
        if h <= height {
            return Ok(frame.clone());
        }
        let nw = ((u64::from(w) * u64::from(height) + u64::from(h) / 2) / u64::from(h)).max(1);
        Ok(reframe_engine::resize(
            frame,
            nw as u32,
            height,
            ResizeFilter::Area,
        )?)
    }
}

impl Renderer {
    /// One clip as the canvas shows it at `t`, over nothing: its looks, transform and opacity, but
    /// no neighbours and no background. Transparent where the clip is not.
    pub fn clip_layer(
        &self,
        project: &Project,
        clip: reframe_core::project::Id,
        t: Ticks,
    ) -> Result<Frame> {
        let ctx = self.ctx(project, self.quality(), self.next_render());
        let clip = project
            .timeline
            .clip(clip)
            .ok_or(RenderError::NoSuchClip(clip.0))?;
        let rel = Ticks(t.0 - clip.start.0);
        with_kind!(kind_of(&project.canvas.color), S => {
            let mut stack = self.stack(&ctx, Raster::<S>::new(ctx.w, ctx.h)?);
            if rel >= Ticks::ZERO && rel < clip.duration {
                self.draw_clip(&ctx, clip, rel, rel, &mut stack, 0, false)?;
            }
            Ok(S::leave(stack.into_canvas()?)?)
        })
    }

    /// A clip's own picture (no effects, transform or neighbours) at clip-relative `rel`, at least
    /// twice as high as `height`: what a timeline thumbnail is made from. `None` for clips without
    /// a picture (audio, effect layers).
    pub(crate) fn clip_picture(
        &self,
        project: &Project,
        clip: &Clip,
        rel: Ticks,
        height: u32,
    ) -> Result<Option<Arc<Frame>>> {
        let ctx = self.ctx(project, self.quality(), self.next_render());
        let enough = 2.0 * f64::from(height);
        let shrink = self.source_size(&ctx, clip)?.map_or(1, |(_, full)| {
            let fits = |by: &u32| full / f64::from(*by) >= enough;
            [8, 4, 2].into_iter().find(fits).unwrap_or(1)
        });
        Ok(self
            .source::<u8>(&ctx, clip, rel, 0, shrink)?
            .map(|s| s.frame))
    }
}
