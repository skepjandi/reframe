//! The preview: pictures of the project at the playhead, rendered on a worker thread.
//!
//! Every request carries a generation number. A request that a newer one overtook is dropped
//! before it renders, and one that was overtaken while rendering is dropped before it is
//! published, so a fast scrub never shows an old picture after a new one. QML reads the latest
//! picture through `image://frames/<generation>` (the generation in the URL makes `Image` reload).
//!
//! [`ProviderHub`] is the Qt-free half of the QML image providers: it turns an image id
//! (`frames/<generation>`, `thumbs/clip/...`, `thumbs/asset/...`) into pixels.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use reframe_core::{Id, Project, Ticks};
use reframe_frame::Frame;
use reframe_media::Peak;
use reframe_render::{RenderOptions, Renderer};

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::media::Analysis;
use crate::waveform::{self, Pyramid, Slice};

/// The preview is never rendered above this scale of the canvas.
pub const MAX_PREVIEW_SCALE: f64 = 1.0;
pub const MIN_PREVIEW_SCALE: f64 = 0.05;

/// A picture the worker finished, or why it could not.
#[derive(Debug, Clone)]
pub struct Published {
    pub generation: u64,
    pub time: Ticks,
    pub frame: std::result::Result<Arc<Frame>, String>,
}

struct Request {
    generation: u64,
    project: Arc<Project>,
    root: PathBuf,
    time: Ticks,
    scale: f64,
    use_proxies: bool,
    cutout: Option<Arc<dyn reframe_render::CutoutResolver>>,
}

enum Message {
    Render(Request),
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
}

#[derive(Default)]
struct Shared {
    latest_requested: AtomicU64,
    /// Requests up to this generation belong to a project that is gone.
    cancelled: AtomicU64,
    published: Mutex<Option<Published>>,
    ready: Condvar,
    stats: Mutex<PreviewStats>,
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
    renderer: Renderer,
    root: PathBuf,
    scale: f64,
    use_proxies: bool,
    cutout: Option<Arc<dyn reframe_render::CutoutResolver>>,
}

fn render(cached: &mut Option<Cached>, request: &Request) -> std::result::Result<Frame, String> {
    let stale = cached.as_ref().is_none_or(|c| {
        c.root != request.root
            || c.scale != request.scale
            || c.use_proxies != request.use_proxies
            || match (&c.cutout, &request.cutout) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            }
    });
    if stale {
        let options = RenderOptions {
            preview_scale: request.scale,
            use_proxies: request.use_proxies,
            ..RenderOptions::default()
        };
        let renderer = match &request.cutout {
            Some(resolver) => {
                Renderer::with_cutout_resolver(&request.root, options, Arc::clone(resolver))
            }
            None => Renderer::new(&request.root, options),
        }
        .map_err(|e| e.to_string())?;
        *cached = Some(Cached {
            renderer,
            root: request.root.clone(),
            scale: request.scale,
            use_proxies: request.use_proxies,
            cutout: request.cutout.clone(),
        });
    }
    match cached {
        Some(c) => c
            .renderer
            .render_frame(&request.project, request.time)
            .map_err(|e| e.to_string()),
        None => Err("no renderer".to_owned()),
    }
}

fn worker(rx: Receiver<Message>, shared: Arc<Shared>, sink: EventSink) {
    let mut cached: Option<Cached> = None;
    while let Ok(first) = rx.recv() {
        let mut newest = match first {
            Message::Render(r) => r,
            Message::Stop => return,
        };
        // Only the newest queued request is worth rendering.
        while let Ok(next) = rx.try_recv() {
            match next {
                Message::Render(r) => {
                    lock(&shared.stats).skipped += 1;
                    newest = r;
                }
                Message::Stop => return,
            }
        }
        if newest.generation != shared.latest_requested.load(Ordering::Acquire) {
            lock(&shared.stats).skipped += 1;
            continue;
        }
        let result = render(&mut cached, &newest);
        // A picture that a newer request overtook is still newer than the one on screen: showing it
        // keeps playback and scrubbing moving when a frame takes longer to render than to play.
        if newest.generation <= shared.cancelled.load(Ordering::Acquire) {
            lock(&shared.stats).discarded += 1;
            continue;
        }
        lock(&shared.stats).rendered += 1;
        *lock(&shared.published) = Some(Published {
            generation: newest.generation,
            time: newest.time,
            frame: result.map(Arc::new),
        });
        shared.ready.notify_all();
        sink.send(Event::PreviewReady(newest.generation));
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

    /// Asks for the picture at `time` (project time) at `scale` of the canvas. Returns the
    /// request's generation; earlier requests still queued or rendering are now stale.
    pub fn request(
        &self,
        project: Arc<Project>,
        root: PathBuf,
        time: Ticks,
        scale: f64,
        use_proxies: bool,
        cutout: Option<Arc<dyn reframe_render::CutoutResolver>>,
    ) -> Result<u64> {
        if !scale.is_finite() || !(MIN_PREVIEW_SCALE..=MAX_PREVIEW_SCALE).contains(&scale) {
            return Err(AppError::invalid(format!(
                "preview scale must be {MIN_PREVIEW_SCALE} to {MAX_PREVIEW_SCALE}, got {scale}"
            )));
        }
        let generation = self.shared.latest_requested.fetch_add(1, Ordering::AcqRel) + 1;
        lock(&self.shared.stats).requested += 1;
        self.tx
            .send(Message::Render(Request {
                generation,
                project,
                root,
                time,
                scale,
                use_proxies,
                cutout,
            }))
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
}

/// What the image providers need besides the preview: the project, to cut thumbnails from.
#[derive(Clone, Default)]
pub struct MediaContext {
    pub root: PathBuf,
    pub project: Option<Arc<Project>>,
    pub analyses: Arc<Mutex<std::collections::HashMap<Id, Analysis>>>,
}

/// Turns an image id into pixels. Cheap to clone; every clone sees the session's current state.
#[derive(Clone)]
pub struct ProviderHub {
    frames: FrameReader,
    context: Arc<Mutex<MediaContext>>,
    pyramids: Arc<Mutex<std::collections::HashMap<Id, Arc<Pyramid>>>>,
}

/// An image request that parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageId {
    Frame(u64),
    ClipStrip {
        clip: Id,
        count: usize,
        height: u32,
    },
    AssetPoster(Id),
    Waveform {
        clip: Id,
        asset_duration: Ticks,
        slice: Slice,
        height: u32,
        color: [u8; 3],
    },
}

/// Parses `frames/<generation>`, `thumbs/clip/<id>/<count>/<height>[/<anything>]`,
/// `thumbs/asset/<id>[/<anything>]` and
/// `waveforms/clip/<id>/<key>/<duration>/<from>/<bars>/<clip width>/<height>/<rrggbb>`.
/// The trailing segment of a thumbnail URL and the key of a waveform URL are cache-busters.
pub fn parse_image_id(id: &str) -> Result<ImageId> {
    let bad = || AppError::invalid(format!("unknown image id {id:?}"));
    let id = id.split('?').next().unwrap_or(id);
    let parts: Vec<&str> = id.split('/').collect();
    let number = |s: &str| s.parse::<u64>().map_err(|_| bad());
    match parts.as_slice() {
        ["frames", generation] => Ok(ImageId::Frame(number(generation)?)),
        ["thumbs", "clip", clip, count, height, ..] => Ok(ImageId::ClipStrip {
            clip: Id(number(clip)?),
            count: usize::try_from(number(count)?).map_err(|_| bad())?,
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
    let stride = out.row_bytes();
    let mut x = 0usize;
    for frame in frames {
        let row = frame.row_bytes();
        for y in 0..frame.height() as usize {
            let src = &frame.data()[y * row..(y + 1) * row];
            let at = y * stride + x * 4;
            out.data_mut()[at..at + row].copy_from_slice(src);
        }
        x += frame.width() as usize;
    }
    Ok(out)
}

impl ProviderHub {
    pub fn new(frames: FrameReader, context: Arc<Mutex<MediaContext>>) -> ProviderHub {
        ProviderHub {
            frames,
            context,
            pyramids: Arc::default(),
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

    /// The pixels for `id` (RGBA8, straight alpha).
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
                let renderer = Renderer::new(&root, RenderOptions::default())?;
                let frames = renderer.clip_thumbnails(&project, clip, count, height)?;
                if frames.is_empty() {
                    return Err(AppError::missing(format!("clip {} has no picture", clip.0)));
                }
                Ok(Arc::new(hstack(&frames)?))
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
            parse_image_id("thumbs/clip/5/8/60/7?x").unwrap(),
            ImageId::ClipStrip {
                clip: Id(5),
                count: 8,
                height: 60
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
            "thumbs/clip/1/2",
            "thumbs/clip/a/2/3",
            "thumbs/asset/x",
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

    #[test]
    fn bad_scales_are_rejected_without_queueing() {
        let events = crate::events::Events::new();
        let provider = FrameProvider::start(events.sink());
        let project = Arc::new(Project::untitled());
        for scale in [0.0, 0.01, 1.5, f64::NAN, f64::INFINITY, -1.0] {
            assert!(
                provider
                    .request(
                        Arc::clone(&project),
                        PathBuf::from("."),
                        Ticks::ZERO,
                        scale,
                        false,
                        None,
                    )
                    .is_err()
            );
        }
        assert_eq!(provider.stats().requested, 0);
        assert!(provider.latest().is_none());
    }
}
