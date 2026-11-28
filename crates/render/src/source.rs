//! Media access for the renderer: asset resolution, per-file decoder cache, picture cache, still
//! images and LUT files.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reframe_core::project::{AssetKind, Id, Project};
use reframe_core::time::Ticks;
use reframe_frame::Frame;
use reframe_fx::lut::Lut;
use reframe_media::{DecodeOptions, HwPolicy, ImageSource, MediaError, Probe, VideoDecoder};

use crate::cache::FrameCache;
use crate::error::{RenderError, Result};

/// Pixel budget of the picture cache: 256 MiB.
pub const FRAME_CACHE_BYTES: usize = 256 * 1024 * 1024;
/// A LUT file larger than this is refused before reading it.
const MAX_LUT_BYTES: u64 = 33 * 1024 * 1024;
const TEXT_CACHE_ENTRIES: usize = 64;

/// A resolved asset: the file to read and what it is.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub id: Id,
    pub kind: AssetKind,
    pub path: PathBuf,
}

#[derive(Default)]
pub struct State {
    pub resolved: HashMap<String, PathBuf>,
    pub videos: HashMap<PathBuf, VideoDecoder>,
    pub images: HashMap<PathBuf, Arc<ImageSource>>,
    pub luts: HashMap<PathBuf, Arc<Lut>>,
    pub probes: HashMap<PathBuf, Arc<Probe>>,
    pub text: HashMap<String, Arc<Frame>>,
    pub frames: Option<FrameCache>,
}

pub fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    pub fn new() -> State {
        State {
            frames: Some(FrameCache::new(FRAME_CACHE_BYTES)),
            ..State::default()
        }
    }

    pub fn frame_cache(&mut self) -> &mut FrameCache {
        self.frames
            .get_or_insert_with(|| FrameCache::new(FRAME_CACHE_BYTES))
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

/// The picture of a video asset on screen at `t`, decoding as little as possible: a cache hit
/// costs nothing, a forward step continues the decoder.
pub fn video_frame(
    root: &Path,
    state: &Mutex<State>,
    hardware: HwPolicy,
    use_proxies: bool,
    asset: &Resolved,
    t: Ticks,
) -> Result<Arc<Frame>> {
    let path = proxy_or_original(root, use_proxies, asset);
    let mut guard = lock(state);
    let st = &mut *guard;
    if let Some(hit) = st.frame_cache().get(&path, t.0) {
        return Ok(hit);
    }
    let decoder = match st.videos.entry(path.clone()) {
        Entry::Occupied(open) => open.into_mut(),
        Entry::Vacant(slot) => slot.insert(
            VideoDecoder::open(
                &path,
                DecodeOptions {
                    max_dimension: None,
                    hardware,
                },
            )
            .map_err(|e| media_error(asset.id, &path, e))?,
        ),
    };
    let frame = match decoder.frame_at(t) {
        Ok(frame) => frame,
        Err(MediaError::OutOfRange(_)) => {
            let last = Ticks((decoder.duration().0 - 1).max(0));
            decoder
                .frame_at(last)
                .map_err(|e| media_error(asset.id, &path, e))?
        }
        Err(e) => return Err(media_error(asset.id, &path, e)),
    };
    let frame = Arc::new(frame);
    st.frame_cache().insert(path, t.0, Arc::clone(&frame));
    Ok(frame)
}

fn proxy_or_original(root: &Path, use_proxies: bool, asset: &Resolved) -> PathBuf {
    if use_proxies && asset.kind == AssetKind::Video {
        let proxy = root
            .join("cache")
            .join("proxies")
            .join(format!("{}.mp4", asset.id.0));
        if proxy.is_file() {
            return proxy;
        }
    }
    asset.path.clone()
}

/// A still or animated image asset at animation time `t`.
pub fn image_frame(state: &Mutex<State>, asset: &Resolved, t: Ticks) -> Result<Arc<Frame>> {
    let source = {
        let mut guard = lock(state);
        match guard.images.get(&asset.path) {
            Some(source) => Arc::clone(source),
            None => {
                let source = Arc::new(
                    ImageSource::open(&asset.path)
                        .map_err(|e| media_error(asset.id, &asset.path, e))?,
                );
                guard.images.insert(asset.path.clone(), Arc::clone(&source));
                source
            }
        }
    };
    Ok(Arc::new(source.frame_at(t).clone()))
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
