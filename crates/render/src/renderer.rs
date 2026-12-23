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

use reframe_ai::interp::{InterpConfig, interpolate_frame};
use reframe_core::Background as CoreBackground;
use reframe_core::caption::{CaptionStyle, Cue};
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::project::{AssetKind, MAX_NESTING, Project, Timeline, Track};
use reframe_core::time::Ticks;
use reframe_engine::{
    Background, BlurKind, FitMode, Mask, ResizeFilter, composite, transform_frame, transition,
};
use reframe_frame::Frame;
use reframe_fx::effects::Context;
use reframe_fx::filters;
use reframe_fx::text::{FontSource, Stroke, TextAlign, TextStyle, render_text_highlighted};

use crate::anim::{self, Delta, Slot};
use crate::convert;
use crate::error::{RenderError, Result};
use crate::options::RenderOptions;
use crate::pool::{BUDGET, Pool};
use crate::source::{self, Resolved, State, VideoReader, lock};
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
    /// Numbers the renders, so a decoder read can tell how old it is.
    render_seq: AtomicU64,
    #[cfg(feature = "neural")]
    cutout_resolver: Option<Arc<dyn CutoutResolver>>,
}

pub(crate) struct Ctx<'a> {
    pub project: &'a Project,
    pub w: u32,
    pub h: u32,
    /// The number of this render. Decoder reads carry it so the pool can tell old reads from new.
    pub frame: u64,
}

/// A clip's picture before the effect chain, and whether it is placed at its pixel size.
struct Source {
    frame: Arc<Frame>,
    native: bool,
}

fn active(track: &Track, t: Ticks) -> Option<usize> {
    let after = track.clips.partition_point(|c| c.start <= t);
    let idx = after.checked_sub(1)?;
    let clip = &track.clips[idx];
    let end = clip.start.checked_add(clip.duration).ok()?;
    (t < end).then_some(idx)
}

fn apply_alpha(frame: &Frame, mask: &Mask) -> Result<Frame> {
    let mut data = frame.data().to_vec();
    for (px, &m) in data.chunks_exact_mut(4).zip(mask.data()) {
        px[3] = ((u32::from(px[3]) * u32::from(m) + 127) / 255) as u8;
    }
    Ok(Frame::from_rgba(frame.width(), frame.height(), data)?)
}

/// `a + (b - a) * opacity * mask` per channel: replaces `a` with `b` by weight.
fn mix_frames(a: &Frame, b: &Frame, opacity: f32, mask: Option<&Mask>) -> Result<Frame> {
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
                *d = (f32::from(*d) + (f32::from(v) - f32::from(*d)) * weight).round() as u8;
            }
        }
    }

    Ok(out)
}
fn draw_caption(canvas: &mut Frame, cue: &Cue, scale: f64, band_bottom: &mut u32) -> Result<()> {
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
        weight: if settings.bold { 700 } else { 400 },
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
    let highlight = settings.highlight_color.unwrap_or(reframe_core::Rgba {
        r: 255,
        g: 220,
        b: 0,
        a: 255,
    });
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
            let sa = u32::from(src[3]);
            let da = u32::from(dst[3]);
            let out_a = sa + (da * (255 - sa) + 127) / 255;
            for c in 0..3 {
                let premultiplied =
                    u32::from(src[c]) * sa + (u32::from(dst[c]) * da * (255 - sa) + 127) / 255;
                dst[c] = (premultiplied + out_a / 2)
                    .checked_div(out_a)
                    .map_or(0, |v| v.min(255) as u8);
            }
            dst[3] = out_a.min(255) as u8;
        }
    }
    Ok(())
}

fn gain_frame(frame: &Frame, gain: f64) -> Result<Frame> {
    let mut data = frame.data().to_vec();
    for pixel in data.chunks_exact_mut(4) {
        for channel in &mut pixel[..3] {
            *channel = (f64::from(*channel) * gain).round().clamp(0.0, 255.0) as u8;
        }
    }
    Ok(Frame::from_rgba(frame.width(), frame.height(), data)?)
}

#[cfg(feature = "neural")]
fn cutout_frame(resolver: &dyn CutoutResolver, clip: u64, frame: &Frame) -> Result<Frame> {
    let alpha = resolver.matte(clip, frame)?;
    if (alpha.width(), alpha.height()) != (frame.width(), frame.height()) {
        return Err(RenderError::CutoutSize {
            clip,
            width: frame.width(),
            height: frame.height(),
            mask_width: alpha.width(),
            mask_height: alpha.height(),
        });
    }
    let mut data = frame.data().to_vec();
    for (pixel, mask) in data.chunks_exact_mut(4).zip(alpha.data()) {
        pixel[3] = ((u16::from(pixel[3]) * u16::from(*mask) + 127) / 255) as u8;
    }
    Ok(Frame::from_rgba(frame.width(), frame.height(), data)?)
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

    pub fn root(&self) -> &Path {
        &self.root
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
        lock(&self.state).frames.clear();
        self.pool.close_idle();
    }

    /// The picture of `project` at timeline time `t`, including any active caption cues.
    pub fn render_frame(&self, project: &Project, t: Ticks) -> Result<Frame> {
        if t < Ticks::ZERO {
            return Err(RenderError::NegativeTime(t.0));
        }
        let (w, h) = self.canvas_size(project);
        let ctx = Ctx {
            project,
            w,
            h,
            frame: self.next_render(),
        };
        self.prefetch(&ctx, t);
        let canvas = self.background(&ctx, t)?;
        let mut frame = self.render_timeline(&ctx, &project.timeline, t, canvas, 0)?;
        let mut active = project.captions_at(t);
        active.sort_by_key(|cue| (cue.lane, cue.start, cue.id));
        let margin = (32.0 * self.options.preview_scale).round() as u32;
        let mut band_bottom = frame.height().saturating_sub(margin);
        for cue in active {
            draw_caption(
                &mut frame,
                &cue,
                self.options.preview_scale,
                &mut band_bottom,
            )?;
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

    fn background(&self, ctx: &Ctx<'_>, t: Ticks) -> Result<Frame> {
        let (w, h) = (ctx.w, ctx.h);
        match &ctx.project.canvas.background {
            CoreBackground::Solid(c) => Ok(Background::Solid([c.r, c.g, c.b, c.a]).render(w, h)?),
            CoreBackground::BlurMain { radius } => {
                let main = &ctx.project.timeline.main;
                let picture = match active(main, t) {
                    Some(idx) => {
                        let clip = &main.clips[idx];
                        let rel = Ticks(t.0 - clip.start.0);
                        match &clip.kind {
                            ClipKind::Media { .. } | ClipKind::Freeze { .. } => {
                                self.source(ctx, clip, rel, 0)?.map(|s| s.frame)
                            }
                            _ => None,
                        }
                    }
                    None => None,
                };
                match picture {
                    Some(frame) => Ok(Background::Blurred {
                        source: &frame,
                        sigma: (radius / 100.0 * f64::from(w)) as f32,
                        kind: BlurKind::Gaussian,
                    }
                    .render(w, h)?),
                    None => Ok(Background::Solid([0, 0, 0, 255]).render(w, h)?),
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
                Ok(Background::Image {
                    image: &image,
                    fit: FitMode::Fill,
                }
                .render(w, h)?)
            }
        }
    }

    pub(crate) fn render_timeline(
        &self,
        ctx: &Ctx<'_>,
        timeline: &Timeline,
        t: Ticks,
        mut canvas: Frame,
        depth: usize,
    ) -> Result<Frame> {
        if depth > MAX_NESTING {
            return Err(RenderError::bad_clip(0, "compound clips nest too deep"));
        }
        let tracks = std::iter::once(&timeline.main).chain(timeline.overlay.iter().rev());
        for track in tracks {
            if !track.hidden
                && let Some(idx) = active(track, t)
            {
                canvas = self.apply_clip(ctx, track, idx, t, canvas, depth)?;
            }
        }
        Ok(canvas)
    }

    fn apply_clip(
        &self,
        ctx: &Ctx<'_>,
        track: &Track,
        idx: usize,
        t: Ticks,
        canvas: Frame,
        depth: usize,
    ) -> Result<Frame> {
        let clip = &track.clips[idx];
        let rel = Ticks(t.0 - clip.start.0);
        if let Some(tr) = &clip.transition_in
            && rel < tr.duration
            && let Some(kind) = convert::transition_kind(&tr.kind)
        {
            let mut to = canvas.clone();
            self.draw_clip(ctx, clip, rel, rel, &mut to, depth, false)?;
            let mut from = canvas;
            if let Some(prev) = idx.checked_sub(1).map(|i| &track.clips[i])
                && prev.end()? == clip.start
            {
                let src = Ticks(t.0 - prev.start.0);
                let vis = Ticks(src.0.min(prev.duration.0 - 1));
                self.draw_clip(ctx, prev, vis, src, &mut from, depth, true)?;
            }
            let p = convert::eased_progress(tr.ease, rel.0 as f64 / tr.duration.0 as f64);
            return Ok(transition(&from, &to, kind, p, convert::linear_ease())?);
        }
        if let Some(tr) = &clip.transition_out {
            let start = clip.duration.0 - tr.duration.0;
            if rel.0 >= start
                && let Some(kind) = convert::transition_kind(&tr.kind)
            {
                let mut from = canvas.clone();
                self.draw_clip(ctx, clip, rel, rel, &mut from, depth, false)?;
                let mut to = canvas;
                if let Some(next) = track.clips.get(idx + 1)
                    && next.start == clip.end()?
                {
                    let src = Ticks(t.0 - next.start.0);
                    self.draw_clip(ctx, next, Ticks::ZERO, src, &mut to, depth, true)?;
                }
                let fraction = (rel.0 - start) as f64 / tr.duration.0 as f64;
                let p = convert::eased_progress(tr.ease, fraction);
                return Ok(transition(&from, &to, kind, p, convert::linear_ease())?);
            }
        }
        let mut canvas = canvas;
        self.draw_clip(ctx, clip, rel, rel, &mut canvas, depth, false)?;
        Ok(canvas)
    }

    /// Draws one clip onto `canvas`. `rel_vis` is the clip-relative time for keyframes and
    /// animations, `rel_src` the one for the source (they differ only for the neighbour that
    /// stands in during a transition, which skips in/out animations).
    #[allow(clippy::too_many_arguments)]
    fn draw_clip(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_vis: Ticks,
        rel_src: Ticks,
        canvas: &mut Frame,
        depth: usize,
        neighbour: bool,
    ) -> Result<()> {
        let mut res = convert::resolve(clip, rel_vis);
        if let Some(stabilization) = &clip.stabilization
            && let Some(source) = self.source_size(ctx, clip)?
            && let Some(sample) = stabilization.sample_at(self.query_time(clip, rel_src)?)
        {
            let canvas = &ctx.project.canvas;
            convert::stabilize(
                &mut res.transform,
                sample,
                stabilization.zoom,
                source,
                (f64::from(canvas.width), f64::from(canvas.height)),
            );
        }
        let delta = self.animation_delta(clip, rel_vis, neighbour)?;
        res.opacity = (res.opacity * delta.opacity).clamp(0.0, 1.0);
        res.transform.position_x += delta.dx * f64::from(ctx.project.canvas.width);
        res.transform.position_y += delta.dy * f64::from(ctx.project.canvas.height);
        res.transform.scale_x *= delta.scale;
        res.transform.scale_y *= delta.scale;
        res.transform.rotation += delta.rotation;
        if let ClipKind::Effect = clip.kind {
            let processed = self.grade(ctx, clip, &res, rel_vis, Arc::new(canvas.clone()))?;
            let mask = match &res.mask {
                Some(m) => Some(convert::mask_spec(m, ctx.w, ctx.h).render(ctx.w, ctx.h)?),
                None => None,
            };
            *canvas = mix_frames(canvas, &processed, res.opacity as f32, mask.as_ref())?;
            return Ok(());
        }
        let Some(source) = self.source(ctx, clip, rel_src, depth)? else {
            return Ok(());
        };
        let mut frame = source.frame;
        if clip.cutout {
            #[cfg(feature = "neural")]
            {
                let resolver = self
                    .cutout_resolver
                    .as_deref()
                    .ok_or(RenderError::CutoutUnavailable(clip.id.0))?;
                frame = Arc::new(cutout_frame(resolver, clip.id.0, &frame)?);
            }
            #[cfg(not(feature = "neural"))]
            return Err(RenderError::CutoutUnavailable(clip.id.0));
        }
        if let Some(deflicker) = &clip.deflicker
            && let Some(gain) = deflicker.gain_at(self.query_time(clip, rel_src)?)
        {
            frame = Arc::new(gain_frame(&frame, gain)?);
        }
        if let Some(key) = &clip.chroma_key {
            frame = Arc::new(reframe_engine::chroma_key(
                &frame,
                &convert::chroma_key(key),
            )?);
        }
        frame = self.grade(ctx, clip, &res, rel_vis, frame)?;
        let (fw, fh) = (frame.width(), frame.height());
        if let Some(m) = &res.mask {
            let mask = convert::mask_spec(m, fw, fh).render(fw, fh)?;
            frame = Arc::new(apply_alpha(&frame, &mask)?);
        }
        let extra = if source.native {
            let (cw, ch) = match &clip.kind {
                ClipKind::Text(_) => (ctx.w, ctx.h),
                _ => (ctx.project.canvas.width, ctx.project.canvas.height),
            };
            (f64::from(fw) / f64::from(cw)).max(f64::from(fh) / f64::from(ch))
        } else {
            1.0
        };
        let scale = f64::from(ctx.w) / f64::from(ctx.project.canvas.width);
        let transform = convert::engine_transform(&res.transform, scale, extra, FitMode::Fit);
        let layer = transform_frame(&frame, &transform, ctx.w, ctx.h)?;
        composite(
            canvas,
            &layer,
            convert::blend_mode(clip.blend),
            res.opacity as f32,
            None,
        )?;
        Ok(())
    }

    fn animation_delta(&self, clip: &Clip, rel: Ticks, neighbour: bool) -> Result<Delta> {
        let mut delta = Delta::NEUTRAL;
        let id = clip.id.0;
        for (slot, animation) in [
            (Slot::In, clip.animation_in.as_ref().filter(|_| !neighbour)),
            (
                Slot::Out,
                clip.animation_out.as_ref().filter(|_| !neighbour),
            ),
            (Slot::Loop, clip.animation_loop.as_ref()),
        ] {
            if let Some(a) = animation.filter(|a| anim::is_known(slot, &a.id)) {
                delta = delta.then(anim::delta(a, slot, id, rel, clip.duration)?);
            }
        }
        Ok(delta)
    }

    /// Filter, adjustments (with HSL, curves and LUT) and effects, in that order.
    fn grade(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        res: &convert::Resolved,
        rel: Ticks,
        mut frame: Arc<Frame>,
    ) -> Result<Arc<Frame>> {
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
                Some(source::lut(&self.state, &asset)?)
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
            convert::scale_pixel_effect_params(def, &mut params, self.options.preview_scale);
            frame = Arc::new(def.apply(&frame, &params, &Context::at(rel.as_secs_f64()))?);
        }
        Ok(frame)
    }

    /// The source time to ask a media file for; see [`Clip::shown_source_time`].
    pub(crate) fn query_time(&self, clip: &Clip, rel: Ticks) -> Result<Ticks> {
        let map = clip.time_map()?;
        Ok(clip.shown_source_time(&map, rel)?)
    }

    /// The number of a new render.
    fn next_render(&self) -> u64 {
        self.render_seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// A reader for the video pictures of render `frame`.
    fn reader(&self, frame: u64) -> VideoReader<'_> {
        VideoReader {
            root: &self.root,
            state: &self.state,
            pool: &self.pool,
            hardware: self.options.hardware,
            hdr_to_sdr: self.options.hdr_to_sdr,
            use_proxies: self.options.use_proxies,
            frame,
        }
    }

    /// Decodes the video pictures of the visible clips in parallel, so two layers of one file, or
    /// layers from many files, do not decode one after another. The results go to the picture cache
    /// and are not returned: the normal pass reads them from there, so the output does not depend
    /// on this step.
    fn prefetch(&self, ctx: &Ctx<'_>, t: Ticks) {
        let timeline = &ctx.project.timeline;
        let tracks = std::iter::once(&timeline.main).chain(timeline.overlay.iter().rev());
        let mut wanted: Vec<(Resolved, Ticks)> = Vec::new();
        for track in tracks.filter(|track| !track.hidden) {
            let Some(idx) = active(track, t) else {
                continue;
            };
            let clip = &track.clips[idx];
            let ClipKind::Media { asset } = &clip.kind else {
                continue;
            };
            if clip.slowmo || clip.transition_in.is_some() || clip.transition_out.is_some() {
                continue;
            }
            let rel = Ticks(t.0 - clip.start.0);
            let (Ok(time), Ok(resolved)) = (
                self.query_time(clip, rel),
                source::resolve(&self.root, &self.state, ctx.project, clip.id.0, *asset),
            ) else {
                continue;
            };
            if !matches!(resolved.kind, AssetKind::Video) {
                continue;
            }
            if !wanted
                .iter()
                .any(|(seen, at)| seen.path == resolved.path && *at == time)
            {
                wanted.push((resolved, time));
            }
        }
        let reader = self.reader(ctx.frame);
        wanted.retain(|(asset, time)| !reader.is_cached(asset, *time));
        if wanted.len() < 2 {
            return;
        }
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some((asset, time)) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                // The normal pass finds the picture in the cache, and reports any error.
                let _ = reader.frame(asset, *time);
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

    fn decode(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        asset: reframe_core::project::Id,
        t: Ticks,
    ) -> Result<Option<Arc<Frame>>> {
        let a = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, asset)?;
        match a.kind {
            AssetKind::Video => Ok(Some(self.reader(ctx.frame).frame(&a, t)?)),
            AssetKind::Image => Ok(Some(source::image_frame(&self.state, &a, t)?)),
            AssetKind::Audio => Ok(None),
            AssetKind::Lut => Err(RenderError::WrongAsset {
                clip: clip.id.0,
                asset: asset.0,
                expected: "a picture or video",
            }),
        }
    }

    /// The upright pixel size of the original video behind `clip` (never a proxy's).
    fn source_size(&self, ctx: &Ctx<'_>, clip: &Clip) -> Result<Option<(f64, f64)>> {
        let Some(asset) = clip.asset() else {
            return Ok(None);
        };
        let asset = source::resolve(&self.root, &self.state, ctx.project, clip.id.0, asset)?;
        let probe = source::probe(&self.state, &asset)?;
        Ok(probe
            .video
            .as_ref()
            .map(|v| (f64::from(v.width), f64::from(v.height))))
    }

    fn slowmo_frame(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        asset: reframe_core::project::Id,
        rel: Ticks,
    ) -> Result<Option<Arc<Frame>>> {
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
            return self.decode(ctx, clip, asset, start);
        }
        let Some(first) = self.decode(ctx, clip, asset, start)? else {
            return Ok(None);
        };
        let Some(second) = self.decode(ctx, clip, asset, end)? else {
            return Ok(Some(first));
        };
        Ok(Some(Arc::new(interpolate_frame(
            &first,
            &second,
            progress,
            &InterpConfig::default(),
        )?)))
    }

    /// The raw picture of a clip at `rel_src`, `None` when the clip has nothing to draw.
    fn source(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_src: Ticks,
        depth: usize,
    ) -> Result<Option<Source>> {
        let placed =
            |frame: Option<Arc<Frame>>, native: bool| frame.map(|frame| Source { frame, native });
        match &clip.kind {
            ClipKind::Media { asset } => {
                let t = self.query_time(clip, rel_src)?;
                let frame = self
                    .slowmo_frame(ctx, clip, *asset, rel_src)?
                    .or(self.decode(ctx, clip, *asset, t)?);
                Ok(placed(frame, false))
            }
            ClipKind::Freeze { asset, source_time } => {
                Ok(placed(self.decode(ctx, clip, *asset, *source_time)?, false))
            }
            ClipKind::Sticker { asset } => {
                let t = self.query_time(clip, rel_src)?;
                Ok(placed(self.decode(ctx, clip, *asset, t)?, true))
            }
            ClipKind::Text(content) => {
                let scale = f64::from(ctx.w) / f64::from(ctx.project.canvas.width);
                Ok(placed(
                    self.text_picture(clip, content, scale, ctx.w, rel_src)?,
                    true,
                ))
            }
            ClipKind::Compound { timeline } => {
                let t = self.query_time(clip, rel_src)?;
                let transparent = Frame::new(ctx.w, ctx.h)?;
                let inner = self.render_timeline(ctx, timeline, t, transparent, depth + 1)?;
                Ok(Some(Source {
                    frame: Arc::new(inner),
                    native: false,
                }))
            }
            ClipKind::Effect => Ok(None),
        }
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
        let mut style = text::style(content, scale, canvas_w);
        if let Some(color) = clip
            .key_value_at(&reframe_core::property::PropertyPath::TextColor, rel)
            .and_then(|value| value.color())
        {
            style.color = text::rgba(color);
        }
        let animation = text::animation(clip.id.0, content, clip.duration, rel);
        let key = format!("{style:?}|{}|{animation:?}", content.text);
        if let Some(hit) = lock(&self.state).text.get(&key) {
            return Ok(Some(Arc::clone(hit)));
        }
        let frame = match animation {
            Some((anim, progress)) => {
                reframe_fx::text::render_text_animated(&style, &content.text, &anim, progress)?
            }
            None => reframe_fx::text::render_text(&style, &content.text)?,
        };
        let frame = Arc::new(frame);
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
        let (w, h) = self.canvas_size(project);
        let ctx = Ctx {
            project,
            w,
            h,
            frame: self.next_render(),
        };
        let clip = project
            .timeline
            .clip(clip)
            .ok_or(RenderError::NoSuchClip(clip.0))?;
        let mut canvas = Frame::new(w, h)?;
        let rel = Ticks(t.0 - clip.start.0);
        if rel >= Ticks::ZERO && rel < clip.duration {
            self.draw_clip(&ctx, clip, rel, rel, &mut canvas, 0, false)?;
        }
        Ok(canvas)
    }

    /// A clip's own picture (no effects, transform or neighbours) at clip-relative `rel`: what
    /// a timeline thumbnail shows. `None` for clips without a picture (audio, effect layers).
    pub(crate) fn clip_picture(
        &self,
        project: &Project,
        clip: &Clip,
        rel: Ticks,
    ) -> Result<Option<Arc<Frame>>> {
        let (w, h) = self.canvas_size(project);
        let ctx = Ctx {
            project,
            w,
            h,
            frame: self.next_render(),
        };
        Ok(self.source(&ctx, clip, rel, 0)?.map(|s| s.frame))
    }
}
