//! Imported media as the editor sees it: probed facts about each asset (kept in memory, never in
//! the project file), and a background worker that makes each asset's poster picture and waveform
//! so import returns at once.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use reframe_core::{Asset, AssetFacts, AssetKind, Clip, ColorFacts, Id, Ticks};
use reframe_engine::{ResizeFilter, resize};
use reframe_frame::Frame;
use reframe_media::{ColourRange, ImageSource, Peak, probe, thumbnail_strip, waveform_peaks};

use crate::events::{Event, EventSink};

/// How long a still image or sticker lasts when it is dropped on the timeline.
pub const STILL_DURATION: Ticks = Ticks(5 * reframe_core::TICKS_PER_SECOND);
pub const POSTER_HEIGHT: u32 = 120;
/// A waveform has this many peaks per second of sound, within the limits below: enough to stay
/// sharp when a long file is cut into short clips.
const PEAKS_PER_SECOND: f64 = 100.0;
pub const MIN_WAVEFORM_BUCKETS: usize = 400;
pub const MAX_WAVEFORM_BUCKETS: usize = 1_000_000;

/// Facts about one asset, from probing its file.
#[derive(Debug, Clone, PartialEq)]
pub struct AssetInfo {
    pub id: Id,
    pub kind: AssetKind,
    /// Relative path under the project folder (`media/clip.mp4`).
    pub path: String,
    /// The file name, for display.
    pub name: String,
    /// The file is not in `media/` (deleted or moved); clips using it are kept.
    pub missing: bool,
    /// Length of the media; zero for a still image.
    pub duration: Ticks,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    pub has_video: bool,
    pub has_audio: bool,
    /// Why probing failed (a present but unreadable file).
    pub error: Option<String>,
    /// What was read, for the project file; `None` when the file is missing or unreadable.
    pub facts: Option<AssetFacts>,
}

impl AssetInfo {
    /// Fills in what the project remembers of a file that is missing.
    /// An asset about whose file nothing is known.
    fn unread(asset: &Asset) -> AssetInfo {
        AssetInfo {
            id: asset.id,
            kind: asset.kind,
            path: asset.path.clone(),
            name: file_name(&asset.path),
            missing: false,
            duration: Ticks::ZERO,
            width: 0,
            height: 0,
            fps: None,
            has_video: false,
            has_audio: false,
            error: None,
            facts: None,
        }
    }

    fn take_facts(&mut self, facts: &AssetFacts) {
        self.duration = facts.duration;
        (self.width, self.height) = (facts.width, facts.height);
        self.fps = facts.frame_rate.map(|rate| rate.as_f64());
        self.has_video = facts.width > 0;
        self.has_audio = facts.has_audio;
    }

    /// The part of `clip` after the end of this video, where the last picture stays.
    pub fn held_in(&self, clip: &Clip) -> Option<(Ticks, Ticks)> {
        let (_, to) = clip.source_range().ok()?;
        let over = self.kind == AssetKind::Video && self.duration > Ticks::ZERO;
        let longer = over && to > self.duration;
        longer.then(|| clip.place_source(self.duration, to))?
    }

    /// How long a new clip of this asset is by default.
    pub fn default_duration(&self) -> Ticks {
        match self.kind {
            AssetKind::Video | AssetKind::Audio if self.duration > Ticks::ZERO => self.duration,
            AssetKind::Image if self.duration > Ticks::ZERO => self.duration,
            _ => STILL_DURATION,
        }
    }
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_owned()
}

/// Probes `asset`'s file under `root`. Never fails: problems are recorded in the result.
pub fn probe_asset(root: &Path, asset: &Asset) -> AssetInfo {
    let mut info = AssetInfo::unread(asset);
    let file = root.join(&asset.path);
    let Ok(bytes) = std::fs::metadata(&file).and_then(|meta| {
        if meta.is_file() {
            Ok(meta.len())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    }) else {
        info.missing = true;
        if let Some(known) = &asset.facts {
            info.take_facts(known);
        }
        return info;
    };
    let mut facts = AssetFacts {
        bytes,
        ..AssetFacts::default()
    };
    match asset.kind {
        AssetKind::Lut | AssetKind::Font => {}
        AssetKind::Image => match ImageSource::open(&file) {
            Ok(image) => {
                info.width = image.width();
                info.height = image.height();
                info.has_video = true;
                if image.is_animated() {
                    info.duration = image.duration();
                }
                (facts.width, facts.height) = (info.width, info.height);
                facts.duration = info.duration;
            }
            Err(error) => info.error = Some(error.to_string()),
        },
        AssetKind::Video | AssetKind::Audio => match probe(&file) {
            Ok(probed) => {
                info.duration = probed.duration;
                if let Some(video) = &probed.video {
                    info.has_video = true;
                    info.width = video.width;
                    info.height = video.height;
                    info.fps = video.frame_rate.map(|r| r.as_f64());
                    (facts.width, facts.height) = (info.width, info.height);
                    facts.frame_rate = video.frame_rate;
                    facts.rotation = video.rotation.degrees();
                    let (primaries, transfer, matrix) = video.colour.numbers();
                    facts.color = Some(ColorFacts {
                        primaries,
                        transfer,
                        matrix,
                        full_range: video.colour.range == ColourRange::Full,
                        bit_depth: video.bit_depth,
                        dolby_vision: video.colour.dolby_vision.map(|dv| dv.profile),
                    });
                }
                info.has_audio = probed.audio.is_some();
                facts.duration = info.duration;
                facts.has_audio = info.has_audio;
            }
            Err(error) => info.error = Some(error.to_string()),
        },
    }
    info.facts = info.error.is_none().then_some(facts);
    info
}

/// Probed facts for every asset of the open project.
#[derive(Debug, Clone, Default)]
pub struct AssetCache {
    infos: HashMap<Id, AssetInfo>,
}

impl AssetCache {
    pub fn get(&self, id: Id) -> Option<&AssetInfo> {
        self.infos.get(&id)
    }

    /// The facts of every asset, for a worker that outlives this session's borrow.
    pub fn all(&self) -> &HashMap<Id, AssetInfo> {
        &self.infos
    }

    pub fn insert(&mut self, info: AssetInfo) {
        self.infos.insert(info.id, info);
    }

    pub fn clear(&mut self) {
        self.infos.clear();
    }

    /// The assets that left the project since the last [`AssetCache::sync`].
    pub fn gone(&self, assets: &[Asset]) -> Vec<Id> {
        let known = self.infos.keys().copied();
        known
            .filter(|id| assets.iter().all(|asset| asset.id != *id))
            .collect()
    }

    /// Learns about every asset that is not known yet and forgets assets that left the project.
    /// What the project noted about a file is used at once; those assets are returned, to be read
    /// on a worker. A file without notes is read here.
    pub fn sync(&mut self, root: &Path, assets: &[Asset]) -> Vec<Asset> {
        self.infos
            .retain(|id, _| assets.iter().any(|a| a.id == *id));
        let mut unread = Vec::new();
        for asset in assets {
            if self.infos.contains_key(&asset.id) {
                continue;
            }
            match asset.facts.clone() {
                Some(facts) if root.join(&asset.path).is_file() => {
                    let mut info = AssetInfo::unread(asset);
                    info.take_facts(&facts);
                    info.facts = Some(facts);
                    self.insert(info);
                    unread.push(asset.clone());
                }
                _ => self.insert(probe_asset(root, asset)),
            }
        }
        unread
    }

    /// Probes everything again (after missing media was relinked or a project was opened).
    pub fn refresh(&mut self, root: &Path, assets: &[Asset]) {
        self.infos.clear();
        for asset in assets {
            self.insert(probe_asset(root, asset));
        }
    }
}

/// What the worker made for one asset.
#[derive(Debug, Default, Clone)]
pub struct Analysis {
    pub poster: Option<Arc<Frame>>,
    pub peaks: Option<Arc<Vec<Peak>>>,
}

pub type Results = Arc<Mutex<HashMap<Id, Analysis>>>;

struct Job {
    epoch: u64,
    asset: Id,
    kind: AssetKind,
    file: PathBuf,
}

enum Task {
    /// Reads what is in a file.
    Read {
        epoch: u64,
        root: PathBuf,
        asset: Box<Asset>,
    },
    /// Makes its poster and waveform.
    Analyse(Job),
}

/// Peaks for `duration` of sound.
fn waveform_buckets(duration: Ticks) -> usize {
    ((duration.as_secs_f64() * PEAKS_PER_SECOND) as usize)
        .clamp(MIN_WAVEFORM_BUCKETS, MAX_WAVEFORM_BUCKETS)
}

/// One background thread that makes posters and waveforms, one asset at a time.
pub struct MediaWorker {
    jobs: Option<Sender<Task>>,
    results: Results,
    /// Bumped by [`MediaWorker::clear`]; a job from an older epoch belongs to a closed project.
    epoch: Arc<AtomicU64>,
    queued: Mutex<HashSet<Id>>,
    handle: Option<JoinHandle<()>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn poster(kind: AssetKind, file: &Path) -> Result<Option<Frame>, String> {
    match kind {
        AssetKind::Video => thumbnail_strip(file, 1, POSTER_HEIGHT)
            .map(|mut strip| strip.pop())
            .map_err(|e| e.to_string()),
        AssetKind::Image => {
            let image = ImageSource::open(file).map_err(|e| e.to_string())?;
            let frame = image.frame_at(Ticks::ZERO);
            if frame.height() <= POSTER_HEIGHT {
                return Ok(Some(Frame::clone(frame)));
            }
            let width = (u64::from(frame.width()) * u64::from(POSTER_HEIGHT)
                / u64::from(frame.height()))
            .max(1) as u32;
            resize(frame, width, POSTER_HEIGHT, ResizeFilter::Area)
                .map(Some)
                .map_err(|e| e.to_string())
        }
        AssetKind::Audio | AssetKind::Lut | AssetKind::Font => Ok(None),
    }
}

fn analyse(job: &Job) -> Result<Analysis, String> {
    let mut analysis = Analysis {
        poster: poster(job.kind, &job.file)?.map(Arc::new),
        peaks: None,
    };
    // A video without sound has no waveform; that is not a failure.
    if matches!(job.kind, AssetKind::Audio | AssetKind::Video)
        && let Ok(probed) = probe(&job.file)
        && let Ok(peaks) = waveform_peaks(&job.file, waveform_buckets(probed.duration))
        && !peaks.is_empty()
    {
        analysis.peaks = Some(Arc::new(peaks));
    }
    Ok(analysis)
}

impl MediaWorker {
    pub fn start(sink: EventSink) -> MediaWorker {
        let (tx, rx) = channel::<Task>();
        let results: Results = Results::default();
        let store = Arc::clone(&results);
        let epoch = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&epoch);
        let handle = std::thread::Builder::new()
            .name("reframe-media".into())
            .spawn(move || {
                for task in rx {
                    let job = match task {
                        Task::Analyse(job) => job,
                        Task::Read { epoch, root, asset } => {
                            if current.load(Ordering::Acquire) == epoch {
                                let info = Box::new(probe_asset(&root, &asset));
                                sink.send(Event::AssetProbed(info));
                            }
                            continue;
                        }
                    };
                    let stale = || current.load(Ordering::Acquire) != job.epoch;
                    if stale() {
                        continue;
                    }
                    let result = analyse(&job);
                    let mut results = lock(&store);
                    if stale() {
                        continue;
                    }
                    match result {
                        Ok(analysis) => {
                            results.insert(job.asset, analysis);
                            drop(results);
                            sink.send(Event::MediaReady(job.asset));
                        }
                        Err(message) => {
                            drop(results);
                            sink.send(Event::MediaFailed(job.asset, message));
                        }
                    }
                }
            })
            .ok();
        MediaWorker {
            jobs: Some(tx),
            results,
            epoch,
            queued: Mutex::default(),
            handle,
        }
    }

    /// Queues the poster and waveform of `asset` unless that already happened; returns false when
    /// there was nothing to queue.
    pub fn queue(&self, asset: Id, kind: AssetKind, file: PathBuf) -> bool {
        let Some(jobs) = &self.jobs else {
            return false;
        };
        let epoch = self.epoch.load(Ordering::Acquire);
        lock(&self.queued).insert(asset)
            && jobs
                .send(Task::Analyse(Job {
                    epoch,
                    asset,
                    kind,
                    file,
                }))
                .is_ok()
    }

    /// Reads the file of `asset`; the result comes as [`Event::AssetProbed`].
    pub fn read(&self, root: &Path, asset: Asset) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Task::Read {
                epoch: self.epoch.load(Ordering::Acquire),
                root: root.to_path_buf(),
                asset: Box::new(asset),
            });
        }
    }

    /// The shared result map the image providers read posters from.
    pub fn results(&self) -> Results {
        Arc::clone(&self.results)
    }

    pub fn analysis(&self, asset: Id) -> Option<Analysis> {
        lock(&self.results).get(&asset).cloned()
    }

    pub fn forget(&self, asset: Id) {
        lock(&self.queued).remove(&asset);
        lock(&self.results).remove(&asset);
    }

    /// Forgets every result and drops the jobs still waiting or running.
    pub fn clear(&self) {
        let mut results = lock(&self.results);
        self.epoch.fetch_add(1, Ordering::AcqRel);
        results.clear();
        lock(&self.queued).clear();
    }
}

impl Drop for MediaWorker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            // The worker exits when its queue closes; a job in flight finishes first.
            let _ = handle.join();
        }
    }
}
#[cfg(test)]
mod tests {
    //! Coverage for the media layer, on files generated at test time with reframe-media's own
    //! encoder: `probe_asset` on a real video, a missing file (flagged) and a garbage file
    //! (error recorded, never a panic); `AssetCache` insert/retain/refresh, including a file
    //! that disappears and comes back; `MediaWorker` producing the poster and waveform of a
    //! real file (bounded waits on its event sink, the only genuinely async API here), what
    //! `forget` removes, and its failure path for an unreadable file; and the exact-tick
    //! `STILL_DURATION` / `AssetInfo::default_duration` rules for stills versus timed media.

    use super::*;
    use crate::events::Events;
    use reframe_core::{FrameRate, TICKS_PER_SECOND};
    use reframe_frame::Audio;
    use reframe_media::{
        AudioCodec, AudioExport, Container, Encoder, ExportSettings, HwPolicy, RateControl,
        VideoCodec,
    };
    use std::time::Duration;
    use tempfile::TempDir;

    const TPS: i64 = TICKS_PER_SECOND;

    /// A 96x64 test pattern: a gradient with the frame index burned into the top row.
    fn pattern_frame(width: u32, height: u32, index: u32) -> Frame {
        let mut frame = Frame::new(width, height).expect("frame");
        let bits = 12;
        let cell_w = (width / bits).max(1);
        let cell_h = (height / 4).max(1);
        for y in 0..height {
            for x in 0..width {
                let bit = (x / cell_w).min(bits - 1);
                let pixel = if y < cell_h && x < cell_w * bits {
                    if (index >> bit) & 1 == 1 {
                        [235, 235, 235, 255]
                    } else {
                        [20, 20, 20, 255]
                    }
                } else {
                    [
                        (x * 255 / width.max(1)) as u8 / 2 + 60,
                        (y * 255 / height.max(1)) as u8 / 2 + 60,
                        128,
                        255,
                    ]
                };
                frame.set_pixel(x, y, pixel);
            }
        }
        frame
    }

    /// A one-second 96x64 H.264 MP4 with a 440 Hz tone, written at test time.
    fn tiny_video(path: &Path) {
        let mut settings =
            ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
        settings.hardware = HwPolicy::Off;
        settings.rate_control = RateControl::Crf(10);
        settings.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 1));
        let samples: Vec<f32> = (0..48_000)
            .map(|n| 0.5 * (std::f32::consts::TAU * 440.0 * n as f32 / 48_000.0).sin())
            .collect();
        let tone = Audio::from_interleaved(48_000, 1, samples).expect("audio");
        let mut encoder = Encoder::create(path, &settings).expect("encoder");
        encoder.push_audio(&tone).expect("audio");
        for index in 0..30u32 {
            encoder
                .push_video(&pattern_frame(96, 64, index), i64::from(index))
                .expect("frame");
        }
        encoder.finish().expect("finish");
    }

    /// An asset record as the project file stores it.
    fn asset(id: u64, kind: AssetKind, path: &str) -> Asset {
        Asset::new(Id(id), kind, path.to_owned())
    }

    #[test]
    fn probing_a_real_video_fills_the_facts() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("media/tiny.mp4");
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        tiny_video(&file);
        let info = probe_asset(dir.path(), &asset(9, AssetKind::Video, "media/tiny.mp4"));
        assert_eq!(info.id, Id(9));
        assert_eq!(info.kind, AssetKind::Video);
        assert_eq!(info.name, "tiny.mp4");
        assert_eq!(info.path, "media/tiny.mp4");
        assert!(!info.missing);
        assert_eq!(info.error, None);
        assert_eq!((info.width, info.height), (96, 64));
        assert!(info.has_video);
        assert!(info.has_audio);
        assert!((info.fps.expect("fps") - 30.0).abs() < 0.01);
        assert!(
            info.duration.0 > 9 * TPS / 10 && info.duration.0 < 11 * TPS / 10,
            "duration {}",
            info.duration.0
        );
        assert_eq!(info.default_duration(), info.duration);
    }

    #[test]
    fn a_missing_file_is_flagged_not_failed() {
        let dir = TempDir::new().expect("tempdir");
        let info = probe_asset(dir.path(), &asset(4, AssetKind::Video, "media/gone.mp4"));
        assert!(info.missing);
        assert_eq!(info.error, None);
        assert_eq!(info.duration.0, 0);
        assert_eq!((info.width, info.height), (0, 0));
        assert!(!info.has_video);
        assert!(!info.has_audio);
        assert_eq!(info.fps, None);
        assert_eq!(info.name, "gone.mp4");
        // A file with no length falls back to the still duration when placed.
        assert_eq!(info.default_duration(), STILL_DURATION);
    }

    #[test]
    fn a_garbage_file_records_an_error_instead_of_panicking() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("media/bad.mp4");
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&file, b"this is not a video, however you look at it").expect("write");
        let info = probe_asset(dir.path(), &asset(5, AssetKind::Video, "media/bad.mp4"));
        assert!(!info.missing);
        assert!(info.error.as_deref().is_some_and(|e| !e.is_empty()));
        assert_eq!(info.duration.0, 0);
        assert!(!info.has_video);
        assert!(!info.has_audio);
        assert_eq!(info.default_duration(), STILL_DURATION);
    }

    #[test]
    fn the_cache_syncs_inserts_and_drops_what_left_the_project() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("media/tiny.mp4");
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        tiny_video(&file);
        let present = asset(1, AssetKind::Video, "media/tiny.mp4");
        let absent = asset(2, AssetKind::Video, "media/other.mp4"); // never on disk
        let (present_id, absent_id) = (present.id, absent.id);

        let mut cache = AssetCache::default();
        cache.sync(dir.path(), std::slice::from_ref(&present));
        assert_eq!(cache.get(present_id).expect("probed").width, 96);

        // `present` left the project: sync forgets it and only probes the newcomer.
        cache.sync(dir.path(), std::slice::from_ref(&absent));
        assert_eq!(cache.get(present_id), None);
        assert!(cache.get(absent_id).expect("probed").missing);

        // A cache that has never seen either probes them both.
        let mut fresh = AssetCache::default();
        fresh.sync(dir.path(), &[present, absent]);
        assert!(fresh.get(present_id).is_some());
        assert!(fresh.get(absent_id).is_some());
    }

    #[test]
    fn refresh_reprobes_files_that_vanish_and_return() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("media/tiny.mp4");
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        tiny_video(&file);
        let present = asset(3, AssetKind::Video, "media/tiny.mp4");
        let present_id = present.id;

        let mut cache = AssetCache::default();
        cache.sync(dir.path(), std::slice::from_ref(&present));
        assert!(!cache.get(present_id).expect("present").missing);

        std::fs::remove_file(&file).expect("remove");
        cache.refresh(dir.path(), std::slice::from_ref(&present));
        assert!(cache.get(present_id).expect("re-probed").missing);

        tiny_video(&file); // the file is back (media relinked, say)
        cache.refresh(dir.path(), std::slice::from_ref(&present));
        let info = cache.get(present_id).expect("re-probed");
        assert!(!info.missing);
        assert_eq!(info.width, 96);
    }

    /// Waits (bounded) for the worker to report `want`; the worker is genuinely asynchronous.
    fn wait_for(events: &Events, want: &Event) {
        let mut seen = false;
        for _ in 0..200 {
            if let Some(event) = events.wait(Duration::from_millis(50))
                && &event == want
            {
                seen = true;
                break;
            }
        }
        assert!(seen, "the media worker never reported {want:?}");
    }

    #[test]
    fn the_worker_makes_a_poster_and_a_waveform() {
        let dir = TempDir::new().expect("tempdir");
        let file = dir.path().join("tiny.mp4");
        tiny_video(&file);
        let events = Events::new();
        let worker = MediaWorker::start(events.sink());

        assert!(worker.queue(Id(11), AssetKind::Video, file.clone()));
        wait_for(&events, &Event::MediaReady(Id(11)));
        let analysis = worker.analysis(Id(11)).expect("analysis");
        let poster = analysis.poster.expect("poster");
        assert_eq!(
            poster.height(),
            64,
            "posters are never upscaled past the 64 px source"
        );
        let peaks = analysis.peaks.expect("waveform");
        assert_eq!(peaks.len(), MIN_WAVEFORM_BUCKETS);
        assert!(peaks.iter().any(|p| p.max > 0.3));

        // A second asset analyses too, and forget() drops only what it is told to.
        assert!(worker.queue(Id(12), AssetKind::Video, file));
        wait_for(&events, &Event::MediaReady(Id(12)));
        worker.forget(Id(12));
        assert!(worker.analysis(Id(12)).is_none());
        assert!(worker.analysis(Id(11)).is_some());
    }

    #[test]
    fn the_worker_reports_an_unreadable_file_and_keeps_working() {
        let dir = TempDir::new().expect("tempdir");
        let garbage = dir.path().join("garbage.mp4");
        std::fs::write(&garbage, b"definitely not an mp4").expect("write");
        let events = Events::new();
        let worker = MediaWorker::start(events.sink());

        assert!(worker.queue(Id(21), AssetKind::Video, garbage));
        let mut failure = None;
        for _ in 0..200 {
            if let Some(Event::MediaFailed(id, message)) = events.wait(Duration::from_millis(50)) {
                failure = Some((id, message));
                break;
            }
        }
        let (id, message) = failure.expect("the worker reported the failure");
        assert_eq!(id, Id(21));
        assert!(!message.is_empty());
        assert!(worker.analysis(Id(21)).is_none());

        // The thread survived and still takes real work.
        let file = dir.path().join("tiny.mp4");
        tiny_video(&file);
        assert!(worker.queue(Id(22), AssetKind::Video, file));
        wait_for(&events, &Event::MediaReady(Id(22)));
        assert!(worker.analysis(Id(22)).expect("analysis").poster.is_some());
    }

    #[test]
    fn default_duration_is_exact_for_stills_and_timed_media() {
        assert_eq!(STILL_DURATION, Ticks(5 * TPS));
        let info = |kind: AssetKind, duration: Ticks| AssetInfo {
            id: Id(1),
            kind,
            path: "media/x".to_owned(),
            name: "x".to_owned(),
            missing: false,
            duration,
            width: 0,
            height: 0,
            fps: None,
            has_video: false,
            has_audio: false,
            error: None,
            facts: None,
        };
        // Timed media plays for exactly its own length.
        assert_eq!(
            info(AssetKind::Video, Ticks(2 * TPS)).default_duration(),
            Ticks(2 * TPS)
        );
        assert_eq!(
            info(AssetKind::Audio, Ticks(TPS / 2)).default_duration(),
            Ticks(TPS / 2)
        );
        assert_eq!(
            info(AssetKind::Image, Ticks(3 * TPS)).default_duration(),
            Ticks(3 * TPS)
        );
        // A still, a zero-length file and a LUT all last the still default.
        assert_eq!(
            info(AssetKind::Image, Ticks::ZERO).default_duration(),
            STILL_DURATION
        );
        assert_eq!(
            info(AssetKind::Video, Ticks::ZERO).default_duration(),
            STILL_DURATION
        );
        assert_eq!(
            info(AssetKind::Audio, Ticks::ZERO).default_duration(),
            STILL_DURATION
        );
        assert_eq!(
            info(AssetKind::Lut, Ticks(9 * TPS)).default_duration(),
            STILL_DURATION
        );
    }
}
