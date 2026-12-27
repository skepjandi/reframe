//! Media access for the renderer: asset resolution, reads from the decoder pool, the picture
//! cache, still images and LUT files.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reframe_ai::interp::PairFlow;
use reframe_core::analysis::{self, AnalysisKey, Measured};
use reframe_core::project::{AssetKind, Id, Project};
use reframe_core::time::Ticks;
use reframe_frame::{Frame, Picture as AnyPicture, PictureKind, Raster};
use reframe_fx::lut::Lut;
use reframe_media::{
    DecodeOptions, HdrToSdr, HwPolicy, ImageSource, MediaError, Probe, VideoDecoder,
};

use crate::cache::{FrameCache, PictureKey};
use crate::error::{RenderError, Result};
use crate::graphic::Kept;
use crate::hearing::Ear;
use crate::kind::Draw;
use crate::pool::{BUDGET, Pool};

/// A LUT file larger than this is refused before reading it.
const MAX_LUT_BYTES: u64 = 33 * 1024 * 1024;
const TEXT_CACHE_ENTRIES: usize = 64;
/// One full-screen 4K picture in half floats has 66 MB.
const MAX_ENTERED_BYTES: usize = BUDGET.picture_bytes / 2;

/// A resolved asset: the file to read and what it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub id: Id,
    pub kind: AssetKind,
    pub path: PathBuf,
}

pub struct State {
    pub resolved: HashMap<String, PathBuf>,
    pub images: HashMap<PathBuf, Arc<ImageSource>>,
    pub luts: HashMap<PathBuf, Arc<Lut>>,
    pub probes: HashMap<PathBuf, Arc<Probe>>,
    pub text: HashMap<String, Arc<Frame>>,
    /// Made pictures as the kind the project is drawn in, newest last.
    pub entered: VecDeque<(Arc<Frame>, AnyPicture)>,
    /// How many font files were in use when text was drawn last.
    pub fonts: usize,
    pub measured: HashMap<AnalysisKey, Arc<dyn Any + Send + Sync>>,
    /// The movements worked out last, for slow motion.
    pub flows: VecDeque<Movement>,
    /// Decoded pictures for reuse. The decoders themselves live in the renderer's pool.
    pub frames: FrameCache,
    pub graphics: Kept,
    /// Pages that were drawn last, ready for their next moment.
    pub pages: crate::page::Stages,
    /// Pieces of files that were listened to; `None` for those that cannot be.
    pub ears: HashMap<(PathBuf, i64), Option<Arc<Ear>>>,
}

/// The values of a measurement, kept after the first use. A clip whose measurement is not there is
/// drawn without it.
pub fn measured<T: Measured + Send + Sync + 'static>(
    root: &Path,
    state: &Mutex<State>,
    key: &AnalysisKey,
) -> Option<Arc<T>> {
    if let Some(values) = lock(state).measured.get(key) {
        return Arc::clone(values).downcast().ok();
    }
    let values = Arc::new(analysis::load::<T>(root, key)?);
    let shared: Arc<dyn Any + Send + Sync> = Arc::<T>::clone(&values);
    lock(state).measured.insert(*key, shared);
    Some(values)
}

/// Two pictures and how one becomes the other.
pub type Movement = (AnyPicture, AnyPicture, Arc<PairFlow>);
/// An hour of sound in three small tables.
const MAX_EARS: usize = 180;
/// Several frames are drawn at once, and several clips can be slowed down.
pub const MAX_FLOWS: usize = 4;

pub fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    pub fn new() -> State {
        State {
            resolved: HashMap::new(),
            images: HashMap::new(),
            luts: HashMap::new(),
            probes: HashMap::new(),
            text: HashMap::new(),
            entered: VecDeque::new(),
            fonts: 0,
            measured: HashMap::new(),
            flows: VecDeque::new(),
            frames: FrameCache::new(BUDGET.picture_bytes),
            graphics: Kept::new(),
            pages: Default::default(),
            ears: HashMap::new(),
        }
    }

    pub fn remember_ear(&mut self, key: (PathBuf, i64), ear: Option<Arc<Ear>>) {
        if self.ears.len() >= MAX_EARS {
            self.ears.clear();
        }
        self.ears.insert(key, ear);
    }

    /// Forgets drawn text when there are new fonts, which may be the ones it was missing.
    pub fn use_fonts(&mut self, fonts: usize) {
        if self.fonts != fonts {
            self.fonts = fonts;
            self.text.clear();
            self.graphics = Kept::new();
            self.pages.clear();
        }
    }

    pub fn remember_text(&mut self, key: String, frame: Arc<Frame>) {
        if self.text.len() >= TEXT_CACHE_ENTRIES {
            self.text.clear();
        }
        self.text.insert(key, frame);
    }
}

fn media_error(asset: Id, path: &Path, source: MediaError) -> RenderError {
    RenderError::Media {
        asset: asset.0,
        path: path.to_path_buf(),
        source,
    }
}

/// Finds the asset in the project and checks that its file exists inside `root`.
pub fn resolve(
    root: &Path,
    state: &Mutex<State>,
    project: &Project,
    clip: u64,
    id: Id,
) -> Result<Resolved> {
    let asset = project.asset(id).ok_or_else(|| {
        RenderError::bad_clip(clip, format!("asset {} is not in the project", id.0))
    })?;
    if let Some(path) = lock(state).resolved.get(&asset.path) {
        return Ok(Resolved {
            id,
            kind: asset.kind,
            path: path.clone(),
        });
    }
    let joined = root.join(&asset.path);
    let canonical = std::fs::canonicalize(&joined).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => RenderError::MissingMedia {
            asset: id.0,
            path: joined.clone(),
        },
        _ => RenderError::io(&joined, e),
    })?;
    let canonical_root = std::fs::canonicalize(root).map_err(|e| RenderError::io(root, e))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(RenderError::PathEscape {
            asset: id.0,
            path: joined,
        });
    }
    lock(state)
        .resolved
        .insert(asset.path.clone(), canonical.clone());
    Ok(Resolved {
        id,
        kind: asset.kind,
        path: canonical,
    })
}

/// A picture of a video asset to read.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub asset: Resolved,
    pub time: Ticks,
    /// How many times smaller than the original it is wanted.
    pub shrink: u32,
    pub hdr_to_sdr: HdrToSdr,
}

/// What a video read needs from its renderer. It is `Copy`, so each thread of a parallel prefetch
/// takes its own copy.
#[derive(Clone, Copy)]
pub struct VideoReader<'a> {
    pub root: &'a Path,
    pub state: &'a Mutex<State>,
    pub pool: &'a Pool,
    pub hardware: HwPolicy,
    pub use_proxies: bool,
    /// The render this read belongs to. Decoders from older renders are closed first.
    pub frame: u64,
}

impl Picture {
    fn key(&self, path: PathBuf, kind: PictureKind) -> PictureKey {
        (path, self.time.0, self.hdr_to_sdr, self.shrink, kind)
    }
}

impl VideoReader<'_> {
    /// The file to read: the proxy when there is one and proxies are used.
    fn path(&self, wanted: &Picture, kind: PictureKind) -> Result<PathBuf> {
        if self.use_proxies {
            // The proxy of an HDR video has lost its highlights.
            let hdr_to_sdr = match kind {
                PictureKind::Hdr => HdrToSdr::Off,
                _ => wanted.hdr_to_sdr,
            };
            proxy_or_original(self.root, self.state, hdr_to_sdr, &wanted.asset)
        } else {
            Ok(wanted.asset.path.clone())
        }
    }

    /// Whether the picture is in the cache.
    pub fn is_cached(&self, wanted: &Picture, kind: PictureKind) -> bool {
        self.path(wanted, kind)
            .is_ok_and(|path| lock(self.state).frames.contains(&wanted.key(path, kind)))
    }

    /// A cached picture costs nothing; otherwise a decoder that reaches its time cheaply reads it.
    /// No lock is held while decoding, so other threads go on.
    ///
    /// A proxy that is no larger than the picture wanted comes as it is.
    pub fn frame<S: Draw>(&self, wanted: &Picture) -> Result<Arc<Raster<S>>> {
        let Picture {
            asset,
            time,
            shrink,
            hdr_to_sdr,
        } = wanted;
        let (t, shrink, hdr_to_sdr) = (*time, *shrink, *hdr_to_sdr);
        let picture = wanted.key(self.path(wanted, S::KIND)?, S::KIND);
        let cached = lock(self.state).frames.get(&picture);
        if let Some(hit) = cached.as_ref().and_then(S::of) {
            return Ok(Arc::clone(hit));
        }
        let key = (picture.0.clone(), hdr_to_sdr);
        let open = |hardware| {
            VideoDecoder::open(
                &key.0,
                DecodeOptions {
                    max_dimension: None,
                    hardware,
                    hdr_to_sdr,
                },
            )
        };
        let original = probe(self.state, asset)?;
        let original = original.video.as_ref().map_or(0, |video| video.width);
        let read = |decoder: &mut VideoDecoder| {
            let width = decoder.info().width;
            let smaller = f64::from(width) / f64::from(original.max(width));
            // A hair over, so that a proxy of rounded size still counts as a whole step.
            decoder.set_shrink((f64::from(shrink) * smaller + 0.05) as u32);
            match decoder.picture_at::<S>(t) {
                Err(MediaError::OutOfRange(_)) => {
                    decoder.picture_at::<S>(Ticks((decoder.duration().0 - 1).max(0)))
                }
                other => other,
            }
        };
        let frame = self
            .pool
            .read(
                &key,
                t,
                self.frame,
                || open(self.hardware),
                |decoder| match read(decoder) {
                    // A device has few hardware decoders and may take one away. This one goes on in
                    // software.
                    Err(MediaError::Ffmpeg { .. }) if self.hardware == HwPolicy::Auto => {
                        *decoder = open(HwPolicy::Off)?;
                        read(decoder)
                    }
                    other => other,
                },
            )
            .map_err(|e| media_error(asset.id, &key.0, e))?;
        let frame = Arc::new(frame);
        lock(self.state)
            .frames
            .insert(picture, S::picture(Arc::clone(&frame)));
        Ok(frame)
    }
}

/// Where the proxy of `asset` lies. The proxy of an HDR or wide-colour video holds converted pictures, which
/// its name says, so one made before the conversion existed is not mistaken for it.
pub fn proxy_path(root: &Path, asset: Id, converted: bool) -> PathBuf {
    let suffix = if converted { "-sdr" } else { "" };
    root.join("cache")
        .join("proxies")
        .join(format!("{}{suffix}.mp4", asset.0))
}

fn proxy_or_original(
    root: &Path,
    state: &Mutex<State>,
    hdr_to_sdr: HdrToSdr,
    asset: &Resolved,
) -> Result<PathBuf> {
    let probed = probe(state, asset)?;
    let converted = probed
        .video
        .as_ref()
        .is_some_and(|video| video.colour.needs_conversion());
    let proxy = proxy_path(root, asset.id, converted);
    // Proxies have no transparency.
    let seen_through = probed.video.as_ref().is_some_and(|video| video.has_alpha);
    let usable = !seen_through && !(converted && hdr_to_sdr == HdrToSdr::Off);
    Ok(if usable && proxy.is_file() {
        proxy
    } else {
        asset.path.clone()
    })
}

/// A made picture as the kind a project is drawn in. Titles and photos stay on screen for many
/// frames, so the last ones are kept, up to [`MAX_ENTERED_BYTES`].
pub fn entered<S: Draw>(state: &Mutex<State>, frame: Arc<Frame>) -> Result<Arc<Raster<S>>> {
    if S::KIND == PictureKind::Normal {
        return Ok(S::enter(frame)?);
    }
    let same = |(from, _): &&(Arc<Frame>, AnyPicture)| Arc::ptr_eq(from, &frame);
    let kept = lock(state)
        .entered
        .iter()
        .rev()
        .filter(same)
        .find_map(|(_, to)| S::of(to).cloned());
    if let Some(kept) = kept {
        return Ok(kept);
    }
    let picture = S::enter(Arc::clone(&frame))?;
    let new = S::picture(Arc::clone(&picture));
    let entered = &mut lock(state).entered;
    let mut bytes = new.bytes() + entered.iter().map(|(_, kept)| kept.bytes()).sum::<usize>();
    while bytes > MAX_ENTERED_BYTES
        && let Some((_, oldest)) = entered.pop_front()
    {
        bytes -= oldest.bytes();
    }
    entered.push_back((frame, new));
    Ok(picture)
}

/// A still or animated image asset at animation time `t`.
pub fn image_frame(state: &Mutex<State>, asset: &Resolved, t: Ticks) -> Result<Arc<Frame>> {
    Ok(Arc::clone(image(state, asset)?.frame_at(t)))
}

/// Whether the asset is a picture that never changes. One that cannot be read is not.
pub fn is_still_image(state: &Mutex<State>, asset: &Resolved) -> bool {
    image(state, asset).is_ok_and(|image| !image.is_animated())
}

fn image(state: &Mutex<State>, asset: &Resolved) -> Result<Arc<ImageSource>> {
    let mut guard = lock(state);
    if let Some(source) = guard.images.get(&asset.path) {
        return Ok(Arc::clone(source));
    }
    let source = ImageSource::open(&asset.path);
    let source = Arc::new(source.map_err(|e| media_error(asset.id, &asset.path, e))?);
    guard.images.insert(asset.path.clone(), Arc::clone(&source));
    Ok(source)
}

/// The parsed `.cube` LUT of an asset.
pub fn lut(state: &Mutex<State>, asset: &Resolved) -> Result<Arc<Lut>> {
    if let Some(hit) = lock(state).luts.get(&asset.path) {
        return Ok(Arc::clone(hit));
    }
    let io = |e| RenderError::io(&asset.path, e);
    let len = std::fs::metadata(&asset.path).map_err(io)?.len();
    if len > MAX_LUT_BYTES {
        return Err(RenderError::Fx(reframe_fx::FxError::Lut(
            reframe_fx::LutError::TooLarge(len as usize),
        )));
    }
    let bytes = std::fs::read(&asset.path).map_err(io)?;
    let parsed = Arc::new(Lut::parse_cube_bytes(&bytes).map_err(reframe_fx::FxError::from)?);
    lock(state)
        .luts
        .insert(asset.path.clone(), Arc::clone(&parsed));
    Ok(parsed)
}

/// Stream facts of a media file (cached): used to find which clips carry sound.
pub fn probe(state: &Mutex<State>, asset: &Resolved) -> Result<Arc<Probe>> {
    if let Some(hit) = lock(state).probes.get(&asset.path) {
        return Ok(Arc::clone(hit));
    }
    let probed = Arc::new(
        reframe_media::probe(&asset.path).map_err(|e| media_error(asset.id, &asset.path, e))?,
    );
    lock(state)
        .probes
        .insert(asset.path.clone(), Arc::clone(&probed));
    Ok(probed)
}

pub fn media_failure(asset: Id, path: &Path, source: MediaError) -> RenderError {
    media_error(asset, path, source)
}
