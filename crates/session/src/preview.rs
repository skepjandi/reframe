//! The preview: pictures of the project at the playhead, rendered on a worker thread.
//!
//! Every request carries a generation number. A request that a newer one overtook is dropped
//! before it renders, and one that was overtaken while rendering is dropped before it is
//! published, so a fast scrub never shows an old picture after a new one. QML reads the latest
//! picture through `image://frames/<generation>` (the generation in the URL makes `Image` reload).
//!
//! Playback and scrubbing use the chosen preview quality. Once the picture stands still, the same
//! moment is rendered again as the export would, so what is judged on screen is what is written.
//! When playback cannot keep up, the worker lowers the quality step by step until it pauses.
//!
//! [`ProviderHub`] is the Qt-free half of the QML image providers: it turns an image id
//! (`frames/<generation>`, `thumbs/clip/...`, `thumbs/asset/...`) into pixels.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use reframe_core::{Id, Project, Ticks};
use reframe_engine::{Scope, Scopes};
use reframe_frame::{Frame, HdrFrame, Picture};
use reframe_media::Peak;
use reframe_render::{Quality, RenderOptions, Renderer};

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::media::Analysis;
use crate::versions::Loops;
use crate::waveform::{self, Pyramid, Slice};

/// The preview is never rendered above this scale of the canvas.
pub const MAX_PREVIEW_SCALE: f64 = 1.0;
pub const MIN_PREVIEW_SCALE: f64 = 0.05;

/// How long the picture must stand still before it is rendered in full. Longer than the pause
/// between two steps of a scrub or two presses of an arrow key.
const REFINE_AFTER: Duration = Duration::from_millis(250);

/// How well playback keeps up.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PreviewLoad {
    /// At the chosen quality.
    #[default]
    Smooth,
    /// Only at a lower quality than chosen.
    Reduced,
    /// Not even at the lowest quality: the media needs proxies.
    Behind,
}

impl PreviewLoad {
    pub fn name(self) -> &'static str {
        match self {
            PreviewLoad::Smooth => "smooth",
            PreviewLoad::Reduced => "reduced",
            PreviewLoad::Behind => "behind",
        }
    }
}

/// A picture the worker finished, or why it could not.
#[derive(Debug, Clone)]
pub struct Published {
    pub generation: u64,
    pub load: PreviewLoad,
    pub time: Ticks,
    pub frame: std::result::Result<Arc<Frame>, String>,
    /// When the request asked for them.
    pub scopes: Option<Arc<Scopes>>,
    /// The picture with its light, when the request asked for it and the project is HDR.
    pub hdr: Option<Arc<HdrFrame>>,
}

/// What to show.
pub struct Request {
    pub project: Arc<Project>,
    pub root: PathBuf,
    /// Project time.
    pub time: Ticks,
    /// Of the canvas.
    pub scale: f64,
    pub use_proxies: bool,
    /// Pictures follow each other at the project's frame rate.
    pub playing: bool,
    /// Measure the picture too.
    pub scopes: bool,
    /// Keep the light of an HDR picture, for `frames/hdr/<generation>`.
    pub hdr: bool,
    /// Stripes where an HDR picture is brighter than a normal screen shows.
    pub marks: bool,
    pub cutout: Option<Arc<dyn reframe_render::CutoutResolver>>,
}

enum Message {
    Render(u64, Request),
    Stop,
}

/// Counters for tests and diagnostics.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PreviewStats {
    pub requested: u64,
    pub rendered: u64,
    /// Dropped before rendering: a newer request was already waiting.
    pub skipped: u64,
    /// Rendered but dropped: the request was cancelled meanwhile.
    pub discarded: u64,
    /// Rendered a second time in full, after the picture stood still.
    pub refined: u64,
}

#[derive(Default)]
struct Shared {
    latest_requested: AtomicU64,
    /// Requests up to this generation belong to a project that is gone.
    cancelled: AtomicU64,
    published: Mutex<Option<Published>>,
    ready: Condvar,
    stats: Mutex<PreviewStats>,
    /// What draws the pictures, for giving back its memory.
    renderer: Mutex<Weak<Renderer>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct FrameProvider {
    tx: Sender<Message>,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

struct Cached {
    renderer: Arc<Renderer>,
    root: PathBuf,
    cutout: Option<Arc<dyn reframe_render::CutoutResolver>>,
}

/// The renderer for `request`: the last one, unless the project or the cutout model changed.
fn renderer(
    cached: &mut Option<Cached>,
    request: &Request,
) -> std::result::Result<Arc<Renderer>, String> {
    let fits = |c: &&Cached| {
        c.root == request.root
            && match (&c.cutout, &request.cutout) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    };
    if let Some(known) = cached.as_ref().filter(fits) {
        return Ok(Arc::clone(&known.renderer));
    }
    let options = RenderOptions {
        graphics_card: true,
        ..RenderOptions::default()
    };
    let made = match &request.cutout {
        Some(resolver) => {
            Renderer::with_cutout_resolver(&request.root, options, Arc::clone(resolver))
        }
        None => Renderer::new(&request.root, options),
    };
    let renderer = Arc::new(made.map_err(|e| e.to_string())?);
    *cached = Some(Cached {
        renderer: Arc::clone(&renderer),
        root: request.root.clone(),
        cutout: request.cutout.clone(),
    });
    Ok(renderer)
}

/// Lowers the quality while playback cannot keep up.
#[derive(Default)]
struct Pace {
    step: usize,
    /// Frames that took too long, less those that did not.
    late: u32,
}

impl Pace {
    /// Of the chosen scale. Each step draws about half the pixels of the one before.
    const STEPS: [f64; 4] = [1.0, 0.7, 0.5, 0.35];
    /// A quarter of a second at 30 frames per second.
    const PATIENCE: u32 = 8;

    fn scale(&self, chosen: f64) -> f64 {
        let step = Self::STEPS.get(self.step).copied().unwrap_or(1.0);
        (chosen * step).max(MIN_PREVIEW_SCALE)
    }

    fn note(&mut self, took: Duration, frame: Duration) {
        if took <= frame {
            self.late = self.late.saturating_sub(1);
            return;
        }
        self.late = (self.late + 1).min(Self::PATIENCE);
        if self.late == Self::PATIENCE && self.step + 1 < Self::STEPS.len() {
            self.step += 1;
            self.late = 0;
        }
    }

    fn load(&self) -> PreviewLoad {
        match self.step {
            0 => PreviewLoad::Smooth,
            step if step + 1 == Self::STEPS.len() && self.late == Self::PATIENCE => {
                PreviewLoad::Behind
            }
            _ => PreviewLoad::Reduced,
        }
    }
}

impl Shared {
    /// Makes a finished picture the one to show, unless its project is gone. It is counted first:
    /// who sees the picture also sees it counted.
    fn publish(
        &self,
        picture: Published,
        sink: &EventSink,
        counter: fn(&mut PreviewStats) -> &mut u64,
    ) -> bool {
        if picture.generation <= self.cancelled.load(Ordering::Acquire) {
            lock(&self.stats).discarded += 1;
            return false;
        }
        *counter(&mut lock(&self.stats)) += 1;
        let generation = picture.generation;
        *lock(&self.published) = Some(picture);
        self.ready.notify_all();
        sink.send(Event::PreviewReady(generation));
        true
    }
}

/// A picture for the screen, and what is only known before it is made ready for a normal one.
#[derive(Default)]
struct Extras {
    scopes: Option<Arc<Scopes>>,
    hdr: Option<Arc<HdrFrame>>,
}

fn drawn(renderer: &Renderer, request: &Request, quality: Quality) -> Result<(Arc<Frame>, Extras)> {
    let (project, time) = (&request.project, request.time);
    if !(request.scopes || request.hdr || request.marks) {
        let frame = renderer.render_frame_with(project, time, quality)?;
        return Ok((Arc::new(frame), Extras::default()));
    }
    let invalid = |e: reframe_frame::FrameError| AppError::invalid(e.to_string());
    let picture = renderer.render_picture_with(project, time, quality)?;
    let scopes = request.scopes.then(|| Scopes::of(&picture)).transpose();
    let scopes = scopes.map_err(invalid)?.map(Arc::new);
    let mut frame = picture.to_normal().map_err(invalid)?;
    let Picture::Hdr(light) = picture else {
        return Ok((frame, Extras { scopes, hdr: None }));
    };
    if request.marks {
        light.mark_highlights(Arc::make_mut(&mut frame));
    }
    let hdr = request.hdr.then_some(light);
    Ok((frame, Extras { scopes, hdr }))
}

fn worker(rx: Receiver<Message>, shared: Arc<Shared>, sink: EventSink) {
    let mut cached: Option<Cached> = None;
    let mut pace = Pace::default();
    let mut waiting = None;
    loop {
        let Some(first) = waiting.take().or_else(|| rx.recv().ok()) else {
            return;
        };
        let Message::Render(mut generation, mut newest) = first else {
            return;
        };
        // Only the newest queued request is worth rendering.
        while let Ok(next) = rx.try_recv() {
            match next {
                Message::Render(number, request) => {
                    lock(&shared.stats).skipped += 1;
                    (generation, newest) = (number, request);
                }
                Message::Stop => return,
            }
        }
        if generation != shared.latest_requested.load(Ordering::Acquire) {
            lock(&shared.stats).skipped += 1;
            continue;
        }
        if !newest.playing {
            pace = Pace::default();
        }
        let started = Instant::now();
        let renderer = renderer(&mut cached, &newest);
        if let Ok(renderer) = &renderer {
            *lock(&shared.renderer) = Arc::downgrade(renderer);
        }
        let quality = Quality {
            scale: pace.scale(newest.scale),
            use_proxies: newest.use_proxies,
        };
        let draw = |generation, quality, load| {
            let picture = renderer.clone().and_then(|renderer| {
                drawn(&renderer, &newest, quality).map_err(|error| error.to_string())
            });
            let (frame, Extras { scopes, hdr }) = match picture {
                Ok((frame, extras)) => (Ok(frame), extras),
                Err(error) => (Err(error), Extras::default()),
            };
            Published {
                generation,
                load,
                time: newest.time,
                frame,
                scopes,
                hdr,
            }
        };
        // A picture that a newer request overtook is still newer than the one on screen: showing it
        // keeps playback and scrubbing moving when a frame takes longer to render than to play.
        let mut picture = draw(generation, quality, PreviewLoad::Smooth);
        if newest.playing {
            let step = newest.project.canvas.frame_rate.ticks_per_frame();
            pace.note(
                started.elapsed(),
                Duration::from_secs_f64(step.as_secs_f64()),
            );
            picture.load = pace.load();
        }
        let failed = picture.frame.is_err();
        if !shared.publish(picture, &sink, |stats| &mut stats.rendered) {
            continue;
        }
        let Ok(renderer) = &renderer else { continue };
        if newest.playing {
            renderer.decode_ahead(&newest.project, newest.time, quality);
            continue;
        }
        let full = Quality {
            scale: MAX_PREVIEW_SCALE,
            use_proxies: false,
        };
        if failed || quality == full {
            continue;
        }
        match rx.recv_timeout(REFINE_AFTER) {
            Ok(message) => waiting = Some(message),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // A number of its own, so that the picture is loaded again.
                let next = generation + 1;
                let newer = &shared.latest_requested;
                let order = (Ordering::AcqRel, Ordering::Acquire);
                if newer
                    .compare_exchange(generation, next, order.0, order.1)
                    .is_ok()
                {
                    let picture = draw(next, full, PreviewLoad::Smooth);
                    // If the originals cannot be read, the picture made from proxies stays.
                    if picture.frame.is_ok() {
                        shared.publish(picture, &sink, |stats| &mut stats.refined);
                    }
                }
            }
        }
    }
}

impl FrameProvider {
    pub fn start(sink: EventSink) -> FrameProvider {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("reframe-preview".into())
            .spawn(move || worker(rx, worker_shared, sink))
            .ok();
        FrameProvider { tx, shared, handle }
    }

    /// Asks for a picture. Returns the request's generation; earlier requests still queued or
    /// rendering are now stale.
    pub fn request(&self, request: Request) -> Result<u64> {
        let scale = request.scale;
        if !scale.is_finite() || !(MIN_PREVIEW_SCALE..=MAX_PREVIEW_SCALE).contains(&scale) {
            return Err(AppError::invalid(format!(
                "preview scale must be {MIN_PREVIEW_SCALE} to {MAX_PREVIEW_SCALE}, got {scale}"
            )));
        }
        let generation = self.shared.latest_requested.fetch_add(1, Ordering::AcqRel) + 1;
        lock(&self.shared.stats).requested += 1;
        self.tx
            .send(Message::Render(generation, request))
            .map_err(|_| AppError::state("the preview worker is not running"))?;
        Ok(generation)
    }

    /// Makes every request so far stale without asking for a new picture.
    pub fn cancel_pending(&self) {
        let next = self.shared.latest_requested.fetch_add(1, Ordering::AcqRel) + 1;
        self.shared.cancelled.store(next, Ordering::Release);
    }

    /// The generation of the newest request.
    pub fn latest_generation(&self) -> u64 {
        self.shared.latest_requested.load(Ordering::Acquire)
    }

    /// The newest published picture.
    pub fn latest(&self) -> Option<Published> {
        lock(&self.shared.published).clone()
    }

    /// Waits until a picture of at least `generation` is published (tests and shutdown).
    pub fn wait_for(&self, generation: u64, timeout: Duration) -> Option<Published> {
        let deadline = Instant::now() + timeout;
        let mut guard = lock(&self.shared.published);
        loop {
            if let Some(p) = guard.as_ref()
                && p.generation >= generation
            {
                return Some(p.clone());
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            guard = self
                .shared
                .ready
                .wait_timeout(guard, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    pub fn stats(&self) -> PreviewStats {
        *lock(&self.shared.stats)
    }

    /// The handle the image providers read pictures through.
    pub fn reader(&self) -> FrameReader {
        FrameReader {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl Drop for FrameProvider {
    fn drop(&mut self) {
        self.shared.latest_requested.fetch_add(1, Ordering::AcqRel);
        let _ = self.tx.send(Message::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Read access to the newest preview picture, shareable with the Qt image provider.
#[derive(Clone)]
pub struct FrameReader {
    shared: Arc<Shared>,
}

impl FrameReader {
    pub fn latest(&self) -> Option<Published> {
        lock(&self.shared.published).clone()
    }

    /// The next picture makes again what this gives back.
    fn release_memory(&self) {
        let renderer = lock(&self.shared.renderer).upgrade();
        if let Some(renderer) = renderer {
            renderer.release_memory();
        }
    }
}

/// What the image providers need besides the preview: the project, to cut thumbnails from.
#[derive(Clone, Default)]
pub struct MediaContext {
    pub root: PathBuf,
    pub project: Option<Arc<Project>>,
    pub analyses: Arc<Mutex<std::collections::HashMap<Id, Analysis>>>,
    pub versions: Loops,
}

/// Turns an image id into pixels. Cheap to clone; every clone sees the session's current state.
#[derive(Clone)]
pub struct ProviderHub {
    frames: FrameReader,
    context: Arc<Mutex<MediaContext>>,
    pyramids: Arc<Mutex<std::collections::HashMap<Id, Arc<Pyramid>>>>,
    /// Rendered option pictures, bounded because each image can occupy tile-sized RGBA memory.
    look_previews: Arc<Mutex<LookPreviewCache>>,
    /// Draws the thumbnails of the project in the folder beside it.
    thumbnails: Arc<Mutex<Option<ProjectRenderer>>>,
}

type ProjectRenderer = (PathBuf, Arc<Renderer>);
const LOOK_PREVIEW_CAPACITY: usize = 128;

#[derive(Default)]
struct LookPreviewCache {
    order: VecDeque<String>,
    frames: HashMap<String, Arc<Frame>>,
}

impl LookPreviewCache {
    fn get(&self, id: &str) -> Option<Arc<Frame>> {
        self.frames.get(id).cloned()
    }

    fn insert(&mut self, id: String, frame: Arc<Frame>) {
        if self.frames.contains_key(&id) {
            self.frames.insert(id, frame);
            return;
        }
        if self.frames.len() == LOOK_PREVIEW_CAPACITY {
            if let Some(oldest) = self.order.pop_front() {
                self.frames.remove(&oldest);
            }
        }
        self.order.push_back(id.clone());
        self.frames.insert(id, frame);
    }
}

/// An image request that parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageId {
    Frame(u64),
    /// The signal of the newest picture of an HDR project ([`HdrFrame::to_signal_bytes`]).
    HdrFrame,
    /// Of the newest picture.
    Scope(Scope),
    ClipStrip {
        clip: Id,
        count: usize,
        height: u32,
    },
    /// A small rendered option tile. `phase` is used by motion previews.
    Look {
        clip: Id,
        kind: String,
        look: String,
        height: u32,
        cache_key: String,
        phase: Option<u8>,
    },
    /// A still, or a moment of the video without its words.
    Still {
        still: Id,
        height: u32,
    },
    Moment {
        at: Ticks,
        height: u32,
    },
    AssetPoster(Id),
    Version {
        draft: u32,
        picture: usize,
    },
    /// A background of the library.
    Stock(String),
    Waveform {
        clip: Id,
        asset_duration: Ticks,
        slice: Slice,
        height: u32,
        color: [u8; 3],
    },
}

/// Parses frame, scope, thumbnail, look-preview and waveform image ids.
/// Look previews use `thumbs/look/<clip or 0>/<filter|lut|effect|transition|animation>/<id>/<height>/<cache key>[/<phase>]`.
/// The cache key is supplied by the session and the optional phase is a small animation sample.
pub fn parse_image_id(id: &str) -> Result<ImageId> {
    let bad = || AppError::invalid(format!("unknown image id {id:?}"));
    let id = id.split('?').next().unwrap_or(id);
    let parts: Vec<&str> = id.split('/').collect();
    let number = |s: &str| s.parse::<u64>().map_err(|_| bad());
    let make_look = |clip: &str, kind: &str, look: &str, height: &str, key: &str, phase: Option<&str>| {
        let clip = Id(number(clip)?);
        let height = u32::try_from(number(height)?).map_err(|_| bad())?;
        if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_') {
            return Err(bad());
        }
        let known = match kind {
            "filter" => reframe_fx::filters::get(look).is_some(),
            "effect" => reframe_fx::effects::get(look).is_some(),
            "lut" => look.parse::<u64>().is_ok() || crate::bundled::asset_path(&format!("luts/{look}"))
                .is_some_and(|(_, asset_kind)| asset_kind == "lut"),
            "transition" => reframe_engine::TransitionKind::catalog()
                .into_iter()
                .any(|transition| transition.name() == look),
            "animation" => reframe_core::motion::is_known(reframe_core::motion::AnimationSlot::In, look)
                || reframe_core::motion::is_known(reframe_core::motion::AnimationSlot::Whole, look),
            _ => false,
        };
        if !known {
            return Err(bad());
        }
        let phase = phase
            .map(|value| value.parse::<u8>().ok().filter(|phase| *phase < 8).ok_or_else(bad))
            .transpose()?;
        Ok(ImageId::Look {
            clip,
            kind: kind.to_owned(),
            look: look.to_owned(),
            height,
            cache_key: key.to_owned(),
            phase,
        })
    };
    match parts.as_slice() {
        ["frames", generation] => Ok(ImageId::Frame(number(generation)?)),
        ["frames", "hdr", generation] => {
            number(generation)?;
            Ok(ImageId::HdrFrame)
        }
        ["scopes", scope, generation] => {
            number(generation)?;
            Ok(ImageId::Scope(match *scope {
                "waveform" => Scope::Waveform,
                "vectorscope" => Scope::Vectorscope,
                "histogram" => Scope::Histogram,
                _ => return Err(bad()),
            }))
        }
        ["thumbs", "clip", clip, count, height, ..] => Ok(ImageId::ClipStrip {
            clip: Id(number(clip)?),
            count: usize::try_from(number(count)?).map_err(|_| bad())?,
            height: u32::try_from(number(height)?).map_err(|_| bad())?,
        }),
        ["thumbs", "look", clip, kind, look, height, key] => {
            make_look(clip, kind, look, height, key, None)
        }
        ["thumbs", "look", clip, kind, look, height, key, phase] => {
            make_look(clip, kind, look, height, key, Some(phase))
        }
        ["thumbs", "version", draft, picture, ..] => Ok(ImageId::Version {
            draft: u32::try_from(number(draft)?).map_err(|_| bad())?,
            picture: usize::try_from(number(picture)?).map_err(|_| bad())?,
        }),
        ["thumbs", "stock", name] => Ok(ImageId::Stock((*name).to_owned())),
        ["thumbs", "still", still, height, ..] => Ok(ImageId::Still {
            still: Id(number(still)?),
            height: u32::try_from(number(height)?).map_err(|_| bad())?,
        }),
        ["thumbs", "moment", time, height, ..] => Ok(ImageId::Moment {
            at: Ticks(i64::try_from(number(time)?).map_err(|_| bad())?),
            height: u32::try_from(number(height)?).map_err(|_| bad())?,
        }),
        ["thumbs", "asset", asset, ..] => Ok(ImageId::AssetPoster(Id(number(asset)?))),
        [
            "waveforms",
            "clip",
            clip,
            _key,
            asset_duration,
            from,
            bars,
            width,
            height,
            color,
        ] => {
            let columns = |s: &str| usize::try_from(number(s)?).map_err(|_| bad());
            Ok(ImageId::Waveform {
                clip: Id(number(clip)?),
                asset_duration: Ticks(i64::try_from(number(asset_duration)?).map_err(|_| bad())?),
                slice: Slice {
                    from: columns(from)?,
                    bars: columns(bars)?,
                    clip: columns(width)?,
                },
                height: u32::try_from(number(height)?).map_err(|_| bad())?,
                color: parse_color(color).ok_or_else(bad)?,
            })
        }
        _ => Err(bad()),
    }
}

/// Parses six hex digits (`rrggbb`).
fn parse_color(hex: &str) -> Option<[u8; 3]> {
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |at: usize| -> Option<u8> { u8::from_str_radix(hex.get(at..at + 2)?, 16).ok() };
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// Lays `frames` side by side into one picture (all frames of a strip share a height).
pub fn hstack(frames: &[Frame]) -> Result<Frame> {
    let Some(first) = frames.first() else {
        return Err(AppError::invalid("nothing to stack"));
    };
    let height = frames
        .iter()
        .map(Frame::height)
        .max()
        .unwrap_or(first.height());
    let width: u64 = frames.iter().map(|f| u64::from(f.width())).sum();
    let width = u32::try_from(width).map_err(|_| AppError::invalid("strip too wide"))?;
    let mut out = Frame::new(width, height).map_err(|e| AppError::invalid(e.to_string()))?;
    let stride = out.row_len();
    let mut x = 0usize;
    for frame in frames {
        let row = frame.row_len();
        for y in 0..frame.height() as usize {
            let src = &frame.data()[y * row..(y + 1) * row];
            let at = y * stride + x * 4;
            out.data_mut()[at..at + row].copy_from_slice(src);
        }
        x += frame.width() as usize;
    }
    Ok(out)
}
fn builtin_look_picture(kind: &str, look: &str, phase: Option<u8>, height: u32) -> Result<Frame> {
    let mut frame = crate::stock::picture("gradient")?;
    match kind {
        "filter" => {
            let filter = reframe_fx::filters::get(look)
                .ok_or_else(|| AppError::invalid(format!("unknown filter {look:?}")))?;
            frame = filter
                .apply_with_strength(&frame, 1.0)
                .map_err(|error| AppError::invalid(error.to_string()))?;
        }
        "effect" => {
            let effect = reframe_fx::effects::get(look)
                .ok_or_else(|| AppError::invalid(format!("unknown effect {look:?}")))?;
            frame = effect
                .apply_default(
                    &frame,
                    &reframe_fx::effects::Context::at(f64::from(phase.unwrap_or(0)) / 8.0),
                )
                .map_err(|error| AppError::invalid(error.to_string()))?;
        }
        "lut" => {
            let (path, _) = crate::bundled::asset_path(&format!("luts/{look}"))
                .ok_or_else(|| AppError::missing(format!("look {look:?} is unavailable")))?;
            let bytes = std::fs::read(&path)
                .map_err(|error| AppError::io(path.display().to_string(), error))?;
            let lut = reframe_fx::Lut::parse_cube_bytes(&bytes)
                .map_err(|error| AppError::invalid(error.to_string()))?;
            let mut grade = reframe_fx::Look::default();
            grade.lut = Some(reframe_fx::LutLayer::new(lut, 1.0));
            frame = grade
                .apply(&frame)
                .map_err(|error| AppError::invalid(error.to_string()))?;
        }
        "transition" | "animation" => {}
        _ => return Err(AppError::invalid(format!("unknown look kind {kind:?}"))),
    }
    resize_preview(frame, height)
}

fn resize_preview(frame: Frame, height: u32) -> Result<Frame> {
    let height = height.clamp(16, 256);
    let width = ((u64::from(frame.width()) * u64::from(height)) / u64::from(frame.height()))
        .max(1) as u32;
    let mut resized = Frame::new(width, height).map_err(|error| AppError::invalid(error.to_string()))?;
    for y in 0..height {
        let source_y = y * frame.height() / height;
        for x in 0..width {
            let source_x = x * frame.width() / width;
            let source = (source_y * frame.width() + source_x) as usize * 4;
            let target = (y * width + x) as usize * 4;
            resized.data_mut()[target..target + 4].copy_from_slice(&frame.data()[source..source + 4]);
        }
    }
    Ok(resized)
}

impl ProviderHub {
    pub fn new(frames: FrameReader, context: Arc<Mutex<MediaContext>>) -> ProviderHub {
        ProviderHub {
            frames,
            context,
            pyramids: Arc::default(),
            look_previews: Arc::default(),
            thumbnails: Arc::default(),
        }
    }

    /// The pyramid for `asset`'s peaks. It is rebuilt only when the worker replaces the peaks.
    fn pyramid(&self, asset: Id, peaks: Arc<Vec<Peak>>) -> Arc<Pyramid> {
        let mut cache = lock(&self.pyramids);
        if let Some(known) = cache.get(&asset).filter(|known| known.made_from(&peaks)) {
            return Arc::clone(known);
        }
        // Those that nobody else has peaks of belong to a closed project.
        cache.retain(|_, known| known.is_in_use());
        let made = Arc::new(Pyramid::new(peaks));
        cache.insert(asset, Arc::clone(&made));
        made
    }

    /// Gives back the memory of the thumbnails' pictures and decoders, and of the preview's.
    pub fn release_memory(&self) {
        self.frames.release_memory();
        self.clear_look_previews();
        let known = lock(&self.thumbnails);
        if let Some((_, renderer)) = &*known {
            renderer.release_memory();
        }
    }

    /// One renderer for all thumbnails of a project, so that a file is opened once and not for
    /// every strip.
    fn thumbnail_renderer(&self, root: &Path) -> Result<Arc<Renderer>> {
        let mut known = lock(&self.thumbnails);
        if let Some((_, renderer)) = known.as_ref().filter(|(of, _)| of == root) {
            return Ok(Arc::clone(renderer));
        }
        let renderer = Arc::new(Renderer::new(root, RenderOptions::default())?);
        *known = Some((root.to_owned(), Arc::clone(&renderer)));
        Ok(renderer)
    }

    /// The pixels for `id` (RGBA8, straight alpha).
    fn open_project(&self) -> Result<(Arc<Project>, PathBuf)> {
        let context = lock(&self.context);
        let project = context.project.clone();
        let project = project.ok_or_else(|| AppError::state("no project is open"))?;
        Ok((project, context.root.clone()))
    }

    fn small_picture(
        &self,
        root: &Path,
        project: &Project,
        at: Ticks,
        height: u32,
    ) -> Result<Arc<Frame>> {
        let whole = f64::from(project.canvas.height.max(1));
        let scale = f64::from(height.clamp(16, 1024)) / whole;
        let quality = Quality {
            scale: scale.clamp(reframe_render::options::MIN_PREVIEW_SCALE, 1.0),
            use_proxies: true,
        };
        let renderer = self.thumbnail_renderer(root)?;
        Ok(Arc::new(renderer.render_frame_with(project, at, quality)?))
    }
    fn look_picture(
        &self,
        image_id: &str,
        clip_id: Id,
        kind: &str,
        look: &str,
        height: u32,
        phase: Option<u8>,
    ) -> Result<Arc<Frame>> {
        if let Some(picture) = lock(&self.look_previews).get(image_id) {
            return Ok(picture);
        }
        if clip_id.0 == 0 {
            let picture = Arc::new(builtin_look_picture(kind, look, phase, height)?);
            lock(&self.look_previews).insert(image_id.to_owned(), Arc::clone(&picture));
            return Ok(picture);
        }
        let (project, root) = self.open_project()?;
        let mut shown = (*project).clone();
        let loc = shown.timeline.find_clip(clip_id)
            .ok_or_else(|| AppError::missing(format!("clip {} is gone", clip_id.0)))?;
        let Some((track, _)) = shown.timeline.track(loc.track) else {
            return Err(AppError::missing(format!("clip {} is gone", clip_id.0)));
        };
        let Some(source) = track.clips.get(loc.index) else {
            return Err(AppError::missing(format!("clip {} is gone", clip_id.0)));
        };
        let start = source.start;
        let duration = source.duration;
        let effect_uid = (kind == "effect").then(|| shown.alloc_id());
        let lut_asset_id = if kind == "lut" {
            Some(if let Ok(id) = look.parse::<u64>() {
                Id(id)
            } else {
                let (path, asset_kind) = crate::bundled::asset_path(&format!("luts/{look}"))
                    .ok_or_else(|| AppError::missing(format!("look {look:?} is unavailable")))?;
                if asset_kind != "lut" {
                    return Err(AppError::missing(format!("look {look:?} is unavailable")));
                }
                let id = shown.alloc_id();
                shown.assets.push(Asset::new(id, AssetKind::Lut, path.to_string_lossy().into_owned()));
                id
            })
        } else {
            None
        };
        let mut at = Ticks(start.0.saturating_add(duration.0 / 2));
        let target = shown.timeline.track_mut(loc.track)
            .and_then(|(track, _)| track.clips.get_mut(loc.index))
            .ok_or_else(|| AppError::missing(format!("clip {} is gone", clip_id.0)))?;
        match kind {
            "filter" => {
                target.filter = Some(reframe_core::visual::Filter { id: look.to_owned(), intensity: 1.0 });
            }
            "effect" => {
                if let Some(uid) = effect_uid {
                    target.effects.push(reframe_core::effects::EffectInstance {
                        uid, id: look.to_owned(), version: 1, params: Default::default(), enabled: true,
                    });
                }
            }
            "lut" => target.lut = lut_asset_id,
            "transition" => {
                target.transition_in = Some(reframe_core::visual::Transition {
                    kind: look.to_owned(), duration: Ticks((duration.0 / 3).max(1)),
                    ease: reframe_core::visual::Interpolation::Linear,
                });
                at = Ticks(start.0.saturating_add(duration.0.saturating_mul(i64::from(phase.unwrap_or(0))) / 7));
            }
            "animation" => {
                target.animations.push(reframe_core::motion::Animation::new(
                    look, reframe_core::motion::AnimationSlot::In, Ticks((duration.0 / 3).max(1)),
                ));
                at = Ticks(start.0.saturating_add(duration.0.saturating_mul(i64::from(phase.unwrap_or(0))) / 7));
            }
            _ => return Err(AppError::invalid(format!("unknown look kind {kind:?}"))),
        }
        let picture = self.small_picture(&root, &shown, at, height)?;
        lock(&self.look_previews).insert(image_id.to_owned(), Arc::clone(&picture));
        Ok(picture)
    }
    fn clear_look_previews(&self) {
        *lock(&self.look_previews) = LookPreviewCache::default();
    }

    pub fn image(&self, id: &str) -> Result<Arc<Frame>> {
        match parse_image_id(id)? {
            ImageId::Frame(_) => {
                // The newest picture, whatever generation the URL names: QML asks for the
                // generation it was told about, and a newer picture is never worse.
                let published = self
                    .frames
                    .latest()
                    .ok_or_else(|| AppError::state("no preview picture yet"))?;
                published.frame.map_err(AppError::State)
            }
            ImageId::HdrFrame => {
                let light = self.frames.latest().and_then(|published| published.hdr);
                let light = light.ok_or_else(|| AppError::state("no HDR picture"))?;
                let bytes = light.to_signal_bytes();
                Ok(Arc::new(
                    bytes.map_err(|e| AppError::invalid(e.to_string()))?,
                ))
            }
            ImageId::Scope(scope) => {
                let scopes = self.frames.latest().and_then(|published| published.scopes);
                let scopes = scopes.ok_or_else(|| AppError::state("no scopes yet"))?;
                Ok(Arc::new(scopes.diagram(scope).clone()))
            }
            ImageId::ClipStrip {
                clip,
                count,
                height,
            } => {
                let (root, project) = {
                    let ctx = lock(&self.context);
                    (ctx.root.clone(), ctx.project.clone())
                };
                let project = project.ok_or_else(|| AppError::state("no project"))?;
                let renderer = self.thumbnail_renderer(&root)?;
                let frames = renderer.clip_thumbnails(&project, clip, count, height)?;
                if frames.is_empty() {
                    return Err(AppError::missing(format!("clip {} has no picture", clip.0)));
                }
                Ok(Arc::new(hstack(&frames)?))
            }
            ImageId::Look {
                clip,
                kind,
                look,
                height,
                phase,
                ..
            } => self.look_picture(id, clip, &kind, &look, height, phase),
            ImageId::Version { draft, picture } => {
                let versions = lock(&self.context).versions.clone();
                let picture = versions.picture(draft, picture);
                picture.ok_or_else(|| AppError::missing("this version is not drawn yet"))
            }
            ImageId::Stock(name) => Ok(Arc::new(crate::stock::picture(&name)?)),
            ImageId::Still { still, height } => {
                let (project, root) = self.open_project()?;
                let still = project.still(still);
                let still = still.ok_or_else(|| AppError::missing("this still is gone"))?;
                let shown = still.as_project(&project, None);
                self.small_picture(&root, &shown, Ticks::ZERO, height)
            }
            ImageId::Moment { at, height } => {
                let (project, root) = self.open_project()?;
                let shown = crate::stills::without_words(&project);
                self.small_picture(&root, &shown, at, height)
            }
            ImageId::AssetPoster(asset) => {
                let analyses = Arc::clone(&lock(&self.context).analyses);
                let poster = lock(&analyses).get(&asset).and_then(|a| a.poster.clone());
                poster.ok_or_else(|| AppError::missing(format!("asset {} has no poster", asset.0)))
            }
            ImageId::Waveform {
                clip,
                asset_duration,
                slice,
                height,
                color,
            } => {
                let (project, analyses) = {
                    let ctx = lock(&self.context);
                    (ctx.project.clone(), Arc::clone(&ctx.analyses))
                };
                let project = project.ok_or_else(|| AppError::state("no project"))?;
                let clip_ref = project
                    .clip(clip)
                    .ok_or_else(|| AppError::missing(format!("clip {} is gone", clip.0)))?;
                let asset = clip_ref
                    .asset()
                    .ok_or_else(|| AppError::missing(format!("clip {} has no media", clip.0)))?;
                let peaks = lock(&analyses)
                    .get(&asset)
                    .and_then(|a| a.peaks.clone())
                    .ok_or_else(|| {
                        AppError::missing(format!("asset {} has no waveform yet", asset.0))
                    })?;
                let pyramid = self.pyramid(asset, peaks);
                let picture =
                    waveform::render(&pyramid, clip_ref, asset_duration, slice, height, color)?;
                Ok(Arc::new(picture))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_ids_parse() {
        assert_eq!(parse_image_id("frames/12").unwrap(), ImageId::Frame(12));
        assert_eq!(
            parse_image_id("scopes/histogram/12").unwrap(),
            ImageId::Scope(Scope::Histogram)
        );
        assert_eq!(
            parse_image_id("thumbs/clip/5/8/60/7?x").unwrap(),
            ImageId::ClipStrip {
                clip: Id(5),
                count: 8,
                height: 60
            }
        );
        assert_eq!(
            parse_image_id("thumbs/version/3/12/7").unwrap(),
            ImageId::Version {
                draft: 3,
                picture: 12
            }
        );
        assert_eq!(
            parse_image_id("thumbs/asset/3").unwrap(),
            ImageId::AssetPoster(Id(3))
        );
        assert_eq!(
            parse_image_id("waveforms/clip/5/9/1000/1024/120/5000/40/ff8800").unwrap(),
            ImageId::Waveform {
                clip: Id(5),
                asset_duration: Ticks(1000),
                slice: Slice {
                    from: 1024,
                    bars: 120,
                    clip: 5000,
                },
                height: 40,
                color: [0xff, 0x88, 0x00],
            }
        );
        for bad in [
            "",
            "frames",
            "frames/x",
            "frames/-1",
            "scopes/waveform",
            "scopes/parade/1",
            "thumbs/clip/1/2",
            "thumbs/clip/a/2/3",
            "thumbs/asset/x",
            "thumbs/version/3",
            "other/1",
            "thumbs/clip/1/99999999999999999999/3",
            "thumbs/clip/1/2/99999999999",
            "waveforms/clip/1/2/3/4/5",
            "waveforms/clip/1/2/3/4/5/6/7/zzzzzz",
            "waveforms/clip/1/2/3/-4/5/6/7/ffffff",
        ] {
            assert!(parse_image_id(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn look_previews_validate_ids_and_phases() {
        let filter = reframe_fx::filters::all()[0].id;
        assert_eq!(
            parse_image_id(&format!("thumbs/look/0/filter/{filter}/56/cache-key")).unwrap(),
            ImageId::Look {
                clip: Id(0),
                kind: "filter".to_owned(),
                look: filter.to_owned(),
                height: 56,
                cache_key: "cache-key".to_owned(),
                phase: None,
            }
        );
        assert!(parse_image_id("thumbs/look/0/filter/not-a-filter/56/key").is_err());
        assert!(parse_image_id("thumbs/look/0/animation/fade/56/key/8").is_err());
        assert_eq!(
            parse_image_id("thumbs/look/0/animation/fade/56/key/3")
                .unwrap(),
            ImageId::Look {
                clip: Id(0),
                kind: "animation".to_owned(),
                look: "fade".to_owned(),
                height: 56,
                cache_key: "key".to_owned(),
                phase: Some(3),
            }
        );
    }

    #[test]
    fn filter_preview_changes_the_builtin_picture() {
        let id = reframe_fx::filters::all()[0].id;
        let plain = resize_preview(crate::stock::picture("gradient").unwrap(), 56).unwrap();
        let graded = builtin_look_picture("filter", id, None, 56).unwrap();
        assert_ne!(plain.data(), graded.data());
    }

    #[test]
    fn look_preview_cache_evicts_oldest_entry_at_its_bound() {
        let mut cache = LookPreviewCache::default();
        for index in 0..=LOOK_PREVIEW_CAPACITY {
            cache.insert(
                index.to_string(),
                Arc::new(Frame::filled(1, 1, [index as u8, 0, 0, 255]).unwrap()),
            );
        }
        assert_eq!(cache.frames.len(), LOOK_PREVIEW_CAPACITY);
        assert!(cache.get("0").is_none());
        assert!(cache.get("128").is_some());
    }

    #[test]
    fn hstack_places_frames_side_by_side() {
        let a = Frame::filled(2, 2, [1, 2, 3, 255]).unwrap();
        let b = Frame::filled(3, 2, [9, 8, 7, 255]).unwrap();
        let strip = hstack(&[a, b]).unwrap();
        assert_eq!((strip.width(), strip.height()), (5, 2));
        assert_eq!(strip.pixel(1, 1), Some([1, 2, 3, 255]));
        assert_eq!(strip.pixel(2, 0), Some([9, 8, 7, 255]));
        assert_eq!(strip.pixel(4, 1), Some([9, 8, 7, 255]));
        assert!(hstack(&[]).is_err());
    }

    #[test]
    fn hstack_pads_shorter_frames_with_transparent_pixels() {
        let a = Frame::filled(1, 1, [5, 5, 5, 255]).unwrap();
        let b = Frame::filled(1, 3, [9, 9, 9, 255]).unwrap();
        let strip = hstack(&[a, b]).unwrap();
        assert_eq!(strip.height(), 3);
        assert_eq!(strip.pixel(0, 2), Some([0, 0, 0, 0]));
    }

    fn still(project: &Arc<Project>, scale: f64) -> Request {
        Request {
            project: Arc::clone(project),
            root: PathBuf::from("."),
            time: Ticks::ZERO,
            scale,
            use_proxies: false,
            playing: false,
            scopes: false,
            hdr: false,
            marks: false,
            cutout: None,
        }
    }

    /// The newest picture once `when` holds for the worker's counters.
    fn wait(provider: &FrameProvider, when: impl Fn(PreviewStats) -> bool) -> Published {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !when(provider.stats()) {
            assert!(Instant::now() < deadline, "{:?}", provider.stats());
            std::thread::sleep(Duration::from_millis(5));
        }
        provider.latest().unwrap()
    }

    #[test]
    fn scopes_measure_the_picture_before_it_is_made_normal() {
        let provider = FrameProvider::start(crate::events::Events::new().sink());
        let reader = provider.reader();
        let hub = ProviderHub::new(reader, Arc::default());
        let mut project = Project::untitled();
        project.canvas.background = reframe_core::Background::Solid(reframe_core::Rgba::WHITE);
        let show = |project: &Project, scopes| {
            let request = Request {
                scopes,
                ..still(&Arc::new(project.clone()), 0.1)
            };
            let generation = provider.request(request).unwrap();
            let limit = Duration::from_secs(20);
            provider.wait_for(generation, limit).unwrap()
        };
        assert!(show(&project, false).scopes.is_none());
        assert!(hub.image("scopes/waveform/1").is_err());
        let normal = show(&project, true);
        assert!(!normal.scopes.unwrap().hdr);
        // White is the top line of a normal project, and 203 nits of 10,000 in HDR.
        let top = |hub: &ProviderHub| {
            let waveform = hub.image("scopes/waveform/1").unwrap();
            let lit = |row: &u32| waveform.pixel(0, *row).unwrap()[3] > 0;
            (0..waveform.height()).find(lit).unwrap()
        };
        assert_eq!(top(&hub), 0);
        project.canvas.color.range = reframe_core::ColorRange::Hdr;
        let hdr = show(&project, true);
        assert!(hdr.scopes.unwrap().hdr);
        assert!(top(&hub).abs_diff(107) <= 2, "{}", top(&hub));
    }

    #[test]
    fn the_light_of_an_hdr_picture_is_kept_when_asked_for() {
        let provider = FrameProvider::start(crate::events::Events::new().sink());
        let hub = ProviderHub::new(provider.reader(), Arc::default());
        let mut project = Project::untitled();
        project.canvas.background = reframe_core::Background::Solid(reframe_core::Rgba::WHITE);
        let show = |project: &Project, hdr| {
            let request = Request {
                hdr,
                marks: true,
                ..still(&Arc::new(project.clone()), 0.1)
            };
            let generation = provider.request(request).unwrap();
            let limit = Duration::from_secs(20);
            provider.wait_for(generation, limit).unwrap()
        };
        assert!(show(&project, true).hdr.is_none(), "not an HDR project");
        assert!(hub.image("frames/hdr/1").is_err());
        project.canvas.color.range = reframe_core::ColorRange::Hdr;
        assert!(show(&project, false).hdr.is_none(), "nobody looks at it");
        let shown = show(&project, true);
        // White is not a highlight, so nothing is marked.
        let normal = shown.frame.unwrap();
        assert_eq!(normal.pixel(0, 0), normal.pixel(9, 9));
        let signal = hub.image("frames/hdr/1").unwrap();
        assert_eq!(signal.width(), 2 * normal.width());
        // 203 nits are 58% of PQ.
        assert!((147..=149).contains(&signal.pixel(0, 0).unwrap()[0]));
    }

    #[test]
    fn a_still_picture_is_shown_at_once_and_then_as_it_is_exported() {
        let events = crate::events::Events::new();
        let provider = FrameProvider::start(events.sink());
        let project = Arc::new(Project::untitled());
        let first = provider.request(still(&project, 0.1)).unwrap();
        let shown = wait(&provider, |stats| stats.refined == 1);
        assert_eq!(shown.generation, first + 1);
        let full = Renderer::new(".", RenderOptions::default()).unwrap();
        let expected = full.render_frame(&project, Ticks::ZERO).unwrap();
        assert_eq!(*shown.frame.unwrap(), expected);
        // Not while it plays, and not for pictures that pass by.
        for time in 0..3 {
            let playing = Request {
                time: Ticks(time),
                playing: true,
                ..still(&project, 0.1)
            };
            let generation = provider.request(playing).unwrap();
            let shown = provider
                .wait_for(generation, Duration::from_secs(20))
                .unwrap();
            assert_eq!(shown.frame.unwrap().width(), 108);
        }
        std::thread::sleep(REFINE_AFTER * 2);
        assert_eq!(provider.stats().refined, 1);
        // A cancelled request is not refined either.
        let gone = provider.request(still(&project, 0.1)).unwrap();
        provider.wait_for(gone, Duration::from_secs(20)).unwrap();
        provider.cancel_pending();
        std::thread::sleep(REFINE_AFTER * 2);
        assert_eq!(provider.stats().refined, 1);
    }

    #[test]
    fn quality_falls_while_frames_are_late_and_returns_after_a_pause() {
        let frame = Duration::from_millis(33);
        let (late, fine) = (frame * 2, frame / 2);
        let mut pace = Pace::default();
        // One slow frame now and then is not a reason.
        for _ in 0..100 {
            pace.note(late, frame);
            pace.note(fine, frame);
        }
        assert_eq!((pace.scale(0.5), pace.load()), (0.5, PreviewLoad::Smooth));
        let mut seen = Vec::new();
        for _ in 0..4 * Pace::PATIENCE {
            pace.note(late, frame);
            if seen.last() != Some(&pace.scale(0.5)) {
                seen.push(pace.scale(0.5));
            }
        }
        assert_eq!(seen, [0.5, 0.35, 0.25, 0.175]);
        assert_eq!(pace.load(), PreviewLoad::Behind);
        pace.note(fine, frame);
        assert_eq!(pace.load(), PreviewLoad::Reduced);
        assert!(pace.scale(MIN_PREVIEW_SCALE) >= MIN_PREVIEW_SCALE);
    }

    #[test]
    fn bad_scales_are_rejected_without_queueing() {
        let events = crate::events::Events::new();
        let provider = FrameProvider::start(events.sink());
        let project = Arc::new(Project::untitled());
        for scale in [0.0, 0.01, 1.5, f64::NAN, f64::INFINITY, -1.0] {
            assert!(provider.request(still(&project, scale)).is_err());
        }
        assert_eq!(provider.stats().requested, 0);
        assert!(provider.latest().is_none());
    }
}
