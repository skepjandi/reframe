//! Export jobs: `reframe_render::export` on a worker thread, with progress and cancel.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use reframe_core::{FrameRate, Id, Project, Ticks};
use reframe_media::{CancelToken, HwPolicy, RateControl, VideoColors};
use reframe_render::{
    CutoutResolver, ExportKind, ExportProgress, ExportRequest, Preset, export,
    export_with_cutout_resolver,
};
use std::sync::{Arc, OnceLock};

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::schema::ExportJson;
use crate::stills::Written;

/// Progress events are sent at most this often (the last one always is).
const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// What the user chose in the export dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSettings {
    /// A preset id from the registries (`mp4-h264`, `wav`, `gif`...). `None` picks by the
    /// output's file extension.
    pub preset: Option<String>,
    pub output: PathBuf,
    /// How a video file stores colours.
    pub colors: VideoColors,
    /// Write a second, normal file beside an HDR one.
    pub also_normal: bool,
    /// The shorter side of the output in pixels; `None` keeps the canvas size.
    pub short_side: Option<u32>,
    /// Output frame rate as `(num, den)`; `None` keeps the project's.
    pub frame_rate: Option<(u32, u32)>,
    pub start: Option<Ticks>,
    pub end: Option<Ticks>,
    /// Normalise the mix to this many LUFS.
    pub loudness: Option<f64>,
    /// Use software encoders only (identical output on every machine).
    pub software: bool,
    /// Explicit CRF, mutually exclusive with `bitrate_kbps`.
    pub crf: Option<u8>,
    /// Target video bitrate in kilobits per second, mutually exclusive with `crf`.
    pub bitrate_kbps: Option<u32>,
    /// Classical Lanczos-3 plus edge-aware sharpening scale factor (1.0 to 4.0).
    pub upscale: Option<f64>,
    /// Embed the first exported frame or `cover_time` as an attached cover picture.
    pub cover: bool,
    pub cover_time: Option<Ticks>,
    /// No canvas background; for formats that can be transparent.
    pub transparent: bool,
    /// Only this clip, where it lies on the canvas and as long as it is.
    pub clip: Option<Id>,
}

impl ExportSettings {
    pub fn new(output: impl Into<PathBuf>) -> ExportSettings {
        ExportSettings {
            preset: None,
            output: output.into(),
            colors: VideoColors::Normal,
            also_normal: false,
            short_side: None,
            frame_rate: None,
            start: None,
            end: None,
            loudness: None,
            software: false,
            crf: None,
            bitrate_kbps: None,
            upscale: None,
            cover: false,
            cover_time: None,
            transparent: false,
            clip: None,
        }
    }
}

/// The output size with its shorter side at `short_side`, both sides even (as the encoders
/// need), keeping the canvas aspect ratio.
pub fn size_for_short_side(width: u32, height: u32, short_side: u32) -> Result<(u32, u32)> {
    if !(16..=8192).contains(&short_side) {
        return Err(AppError::invalid(format!(
            "the resolution must be 16 to 8192 pixels, got {short_side}"
        )));
    }
    let short = width.min(height);
    let long = width.max(height);
    let scaled =
        (u64::from(long) * u64::from(short_side) + u64::from(short) / 2) / u64::from(short);
    let long_out =
        u32::try_from(scaled).map_err(|_| AppError::invalid("the output is too large"))?;
    let short_out = short_side & !1;
    let long_out = long_out & !1;
    if long_out > 8192 {
        return Err(AppError::invalid("the output is too large"));
    }
    Ok(if width >= height {
        (long_out, short_out)
    } else {
        (short_out, long_out)
    })
}

/// Turns the dialog's choices into a render request.
pub fn build_request(settings: &ExportSettings, project: &Project) -> Result<ExportRequest> {
    let preset = match &settings.preset {
        Some(name) => Preset::parse(name)
            .ok_or_else(|| AppError::missing(format!("there is no export preset {name:?}")))?,
        None => Preset::from_extension(&settings.output).ok_or_else(|| {
            AppError::invalid(format!(
                "cannot tell the format from {}; choose a preset",
                settings.output.display()
            ))
        })?,
    };
    let mut request = ExportRequest::from_preset(preset, &settings.output);
    if let Some(side) = settings.short_side {
        request.resolution = Some(size_for_short_side(
            project.canvas.width,
            project.canvas.height,
            side,
        )?);
    }
    if let Some((num, den)) = settings.frame_rate {
        request.frame_rate = Some(FrameRate::new(num, den)?);
    }
    match (settings.start, settings.end) {
        (None, None) => {}
        (start, end) => {
            let start = start.unwrap_or(Ticks::ZERO);
            let end = end.unwrap_or(project.duration());
            if start < Ticks::ZERO || end <= start {
                return Err(AppError::invalid("the export range is empty or negative"));
            }
            request.range = Some(Range { start, end });
        }
    }
    request.loudness_target = settings.loudness;
    request.upscale = settings.upscale;
    request.cover = settings.cover;
    request.cover_time = settings.cover_time;
    request.transparent = settings.transparent;
    request.only = settings.clip;
    if settings.colors != VideoColors::Normal {
        let ExportKind::Video(video) = &mut request.kind else {
            return Err(AppError::invalid(format!(
                "the {} preset has no colours to choose",
                preset.name()
            )));
        };
        video.colors = settings.colors;
    }
    match (settings.crf, settings.bitrate_kbps) {
        (Some(_), Some(_)) => {
            return Err(AppError::invalid("choose either CRF or bitrate, not both"));
        }
        (crf, bitrate) => {
            if let ExportKind::Video(video) = &mut request.kind {
                if crf.is_some_and(|value| value > 51) {
                    return Err(AppError::invalid("CRF must be from 0 to 51"));
                }
                if bitrate == Some(0) {
                    return Err(AppError::invalid("bitrate must be positive"));
                }
                if let Some(crf) = crf {
                    video.rate_control = RateControl::Crf(crf);
                }
                if let Some(kbps) = bitrate {
                    video.rate_control = RateControl::Bitrate(u64::from(kbps) * 1000);
                }
            } else if crf.is_some() || bitrate.is_some() {
                return Err(AppError::invalid(format!(
                    "the {} preset has no video stream to rate-control",
                    preset.name()
                )));
            }
        }
    }
    if settings.software {
        request.hardware = HwPolicy::Off;
    }
    if preset == Preset::AppPreview {
        reframe_render::fit_app_preview(project, &mut request)?;
    }
    Ok(request)
}

/// The same export with normal colours, in a file beside the one of `request`.
/// The files to write: one, or an HDR one and its normal version.
pub fn requests(settings: &ExportSettings, project: &Project) -> Result<Vec<ExportRequest>> {
    let mut requests = vec![build_request(settings, project)?];
    if settings.also_normal && settings.colors.is_hdr() {
        requests.push(normal_version(&requests[0]));
    }
    Ok(requests)
}

pub fn normal_version(request: &ExportRequest) -> ExportRequest {
    let mut normal = request.clone();
    if let ExportKind::Video(video) = &mut normal.kind {
        video.colors = VideoColors::Normal;
    }
    let part = |part: Option<&std::ffi::OsStr>| {
        let part = part.unwrap_or_default();
        part.to_string_lossy().into_owned()
    };
    let (stem, ending) = (
        part(request.output.file_stem()),
        part(request.output.extension()),
    );
    let named = |number: usize| match number {
        1 => format!("{stem}-normal.{ending}"),
        number => format!("{stem}-normal-{number}.{ending}"),
    };
    let mut paths = (1..).map(|number| request.output.with_file_name(named(number)));
    if let Some(free) = paths.find(|path| !path.exists()) {
        normal.output = free;
    }
    normal
}

/// The colours that this device can write for every video preset, by preset id. An encoder may be
/// there and still refuse 10 bits, so each one is opened once.
pub fn available_colors() -> &'static BTreeMap<&'static str, Vec<&'static str>> {
    static AVAILABLE: OnceLock<BTreeMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    AVAILABLE.get_or_init(|| {
        let mut available = BTreeMap::new();
        for preset in Preset::ALL {
            let ExportKind::Video(video) = ExportRequest::from_preset(preset, "x").kind else {
                continue;
            };
            let works = |colors: &VideoColors| {
                let rate = FrameRate::FPS_30;
                let (codec, container) = (video.codec, video.container);
                let mut settings =
                    reframe_media::ExportSettings::new(1280, 720, rate, codec, container);
                settings.colors = *colors;
                reframe_media::check_encoder(&settings).is_ok()
            };
            let colors = VideoColors::ALL.into_iter().filter(works);
            available.insert(preset.name(), colors.map(VideoColors::name).collect());
        }
        available
    })
}

/// Whether this device can write files of the preset at all.
pub fn can_export(preset: &str) -> bool {
    available_colors()
        .get(preset)
        .is_none_or(|colors| !colors.is_empty())
}

/// Writes the files of one project. One bar for all: they have the same frames.
pub(crate) fn write_all(
    root: &Path,
    project: &Project,
    requests: &[ExportRequest],
    cutout: Option<&Arc<dyn CutoutResolver>>,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf> {
    let files = requests.len() as u64;
    // One bar for all files, in frames of the first.
    let mut length = None;
    let mut first = None;
    for (file, request) in (0_u64..).zip(requests) {
        let progress = &mut |p: ExportProgress| {
            let length = *length.get_or_insert(p.total);
            let done = file * length + p.done * length / p.total.max(1);
            progress(done, files * length);
        };
        let written = match cutout {
            Some(resolver) => {
                let resolver = Arc::clone(resolver);
                export_with_cutout_resolver(root, project, request, progress, cancel, resolver)?
            }
            None => export(root, project, request, progress, cancel)?,
        };
        // A folder of pictures is named after the output, and has no ending.
        first.get_or_insert(written.path);
    }
    first.ok_or_else(|| AppError::invalid("there is nothing to export"))
}

/// A running (or finished, not yet collected) export.
pub struct ExportJob {
    cancel: CancelToken,
    handle: Option<JoinHandle<()>>,
}

impl ExportJob {
    pub fn start(
        root: PathBuf,
        project: Project,
        requests: Vec<ExportRequest>,
        sink: EventSink,
        cutout: Option<Arc<dyn CutoutResolver>>,
    ) -> Result<ExportJob> {
        ExportJob::run(sink, move |cancel, progress| {
            let cutout = cutout.as_ref();
            let first = write_all(&root, &project, &requests, cutout, cancel, progress)?;
            Ok(first.display().to_string().into())
        })
    }

    /// Runs `work` on a thread of its own. It reports what is done of how much, and gives the file or
    /// folder it wrote.
    pub fn run(
        sink: EventSink,
        work: impl FnOnce(&CancelToken, &mut dyn FnMut(u64, u64)) -> Result<Written> + Send + 'static,
    ) -> Result<ExportJob> {
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("reframe-export".into())
            .spawn(move || {
                let mut last = Instant::now()
                    .checked_sub(PROGRESS_INTERVAL)
                    .unwrap_or_else(Instant::now);
                let progress_sink = sink.clone();
                let mut progress = move |done: u64, total: u64| {
                    if done >= total || last.elapsed() >= PROGRESS_INTERVAL {
                        last = Instant::now();
                        progress_sink.send(Event::ExportProgress { done, total });
                    }
                };
                let result = work(&token, &mut progress).map_err(|error| {
                    if error.is_cancelled() {
                        "cancelled".to_owned()
                    } else {
                        error.to_string()
                    }
                });
                sink.send(Event::ExportFinished { result });
            })
            .map_err(|e| AppError::io("starting the export thread", e))?;
        Ok(ExportJob {
            cancel,
            handle: Some(handle),
        })
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Waits for the worker thread (it has already sent its last event).
    pub fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.join();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportState {
    Idle,
    Running,
    Finished,
    Failed,
    Cancelled,
}

impl ExportState {
    pub fn name(self) -> &'static str {
        match self {
            ExportState::Idle => "idle",
            ExportState::Running => "running",
            ExportState::Finished => "finished",
            ExportState::Failed => "failed",
            ExportState::Cancelled => "cancelled",
        }
    }
}

/// What QML shows about the export.
#[derive(Debug, Clone)]
pub struct ExportStatus {
    pub state: ExportState,
    pub done: u64,
    pub total: u64,
    pub output: Option<String>,
    pub error: Option<String>,
    /// What in the files is not as in the project.
    pub notes: Vec<String>,
}

impl ExportStatus {
    pub fn idle() -> ExportStatus {
        ExportStatus {
            state: ExportState::Idle,
            done: 0,
            total: 0,
            output: None,
            error: None,
            notes: Vec::new(),
        }
    }

    pub fn json(&self) -> ExportJson {
        let fraction = match self.state {
            ExportState::Finished => 1.0,
            _ if self.total == 0 => 0.0,
            _ => (self.done as f64 / self.total as f64).clamp(0.0, 1.0),
        };
        ExportJson {
            state: self.state.name().to_owned(),
            done: self.done,
            total: self.total,
            fraction,
            output: self.output.clone(),
            error: self.error.clone(),
            notes: self.notes.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::Canvas;

    fn project(w: u32, h: u32) -> Project {
        Project::new("p", Canvas::new(w, h, FrameRate::FPS_30)).unwrap()
    }

    #[test]
    fn short_side_sizes_keep_the_aspect_and_are_even() {
        assert_eq!(size_for_short_side(1920, 1080, 720).unwrap(), (1280, 720));
        assert_eq!(size_for_short_side(1080, 1920, 720).unwrap(), (720, 1280));
        assert_eq!(size_for_short_side(1000, 1000, 480).unwrap(), (480, 480));
        assert_eq!(size_for_short_side(1920, 1080, 1081).unwrap().1 % 2, 0);
        assert!(size_for_short_side(1920, 1080, 8).is_err());
        assert!(size_for_short_side(1920, 1080, 9000).is_err());
        assert!(size_for_short_side(8192, 16, 8192).is_err());
    }

    #[test]
    fn an_app_preview_is_made_to_apples_rules_or_refused_with_them() {
        let second = reframe_core::TICKS_PER_SECOND;
        let canvas = Canvas::new(1290, 2796, FrameRate::FPS_60);
        let mut p = Project::new("p", canvas).unwrap();
        let mut s = ExportSettings::new("/tmp/out.mp4");
        s.preset = Some("app-preview".into());
        let refused = build_request(&s, &p).unwrap_err().to_string();
        assert!(refused.contains("15 to 30 seconds"), "{refused}");
        let wide = build_request(&s, &project(1000, 1000)).unwrap_err();
        assert!(wide.to_string().contains("886 × 1920"), "{wide}");
        let add = reframe_core::Operation::AddTrack {
            kind: reframe_core::TrackKind::Overlay,
            index: None,
        };
        let track = reframe_core::apply(&mut p, add).unwrap().created[0];
        let clip = reframe_core::Operation::AddClip {
            track,
            kind: reframe_core::ClipKind::Effect,
            start: Ticks::ZERO,
            duration: Ticks(20 * second),
            trim_in: Ticks::ZERO,
        };
        reframe_core::apply(&mut p, clip).unwrap();
        let made = build_request(&s, &p).unwrap();
        assert_eq!(made.resolution, Some((886, 1920)));
        assert_eq!(made.frame_rate, Some(FrameRate::FPS_30));
    }

    #[test]
    fn requests_follow_the_settings() {
        let p = project(64, 48);
        let mut s = ExportSettings::new("/tmp/out.mp4");
        let r = build_request(&s, &p).unwrap();
        assert_eq!(r.output, PathBuf::from("/tmp/out.mp4"));
        assert!(r.resolution.is_none() && r.range.is_none() && r.frame_rate.is_none());
        s.preset = Some("webm-vp9".into());
        s.short_side = Some(96);
        s.frame_rate = Some((24, 1));
        s.start = Some(Ticks(10));
        // An explicit end: defaulting to an empty project's duration would be an empty range.
        s.end = Some(Ticks(100));
        s.software = true;
        s.loudness = Some(-14.0);
        let r = build_request(&s, &p).unwrap();
        assert_eq!(r.resolution, Some((128, 96)));
        assert_eq!(r.frame_rate, Some(FrameRate::FPS_24));
        assert_eq!(r.range, Some(Ticks(10)..Ticks(100)));
        assert_eq!(r.hardware, HwPolicy::Off);
        assert_eq!(r.loudness_target, Some(-14.0));
        s.preset = Some("mp4-h264".into());
        s.crf = Some(18);
        s.upscale = Some(2.0);
        s.cover = true;
        s.cover_time = Some(Ticks(42));
        let r = build_request(&s, &p).unwrap();
        assert_eq!(r.upscale, Some(2.0));
        assert!(r.cover);
        assert_eq!(r.cover_time, Some(Ticks(42)));
        let ExportKind::Video(video) = r.kind else {
            panic!("expected video export");
        };
        assert_eq!(video.rate_control, RateControl::Crf(18));
    }

    #[test]
    fn hdr_can_have_a_normal_version_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ExportSettings::new(dir.path().join("cut.webm"));
        s.colors = VideoColors::Hlg;
        let hdr = build_request(&s, &project(64, 48)).unwrap();
        let normal = normal_version(&hdr);
        assert_eq!(normal.output, dir.path().join("cut-normal.webm"));
        let colors = |request: &ExportRequest| match request.kind {
            ExportKind::Video(video) => video.colors,
            _ => panic!("expected video export"),
        };
        assert_eq!(colors(&hdr), VideoColors::Hlg);
        assert_eq!(colors(&normal), VideoColors::Normal);
        std::fs::write(&normal.output, "").unwrap();
        assert_eq!(
            normal_version(&hdr).output,
            dir.path().join("cut-normal-2.webm")
        );
        s.preset = Some("wav".into());
        assert!(build_request(&s, &project(64, 48)).is_err());
    }

    #[test]
    fn only_formats_with_room_for_them_offer_more_colours() {
        let available = available_colors();
        assert_eq!(available["mp4-h264"], ["normal"]);
        assert_eq!(available["webm-vp9"], ["normal", "deep", "hlg", "pq"]);
        assert!(!available.contains_key("wav"));
    }

    #[test]
    fn bad_settings_are_typed_errors() {
        let p = project(64, 48);
        let mut s = ExportSettings::new("/tmp/out.xyz");
        assert!(matches!(build_request(&s, &p), Err(AppError::Invalid(_))));
        s.preset = Some("nope".into());
        assert!(matches!(build_request(&s, &p), Err(AppError::NotFound(_))));
        s.preset = Some("wav".into());
        s.frame_rate = Some((0, 1));
        assert!(matches!(build_request(&s, &p), Err(AppError::Time(_))));
        s.frame_rate = None;
        s.start = Some(Ticks(-1));
        assert!(build_request(&s, &p).is_err());
        s.start = Some(Ticks(5));
        s.end = Some(Ticks(5));
        assert!(build_request(&s, &p).is_err());
        s.start = None;
        s.end = Some(Ticks(100));
        assert_eq!(
            build_request(&s, &p).unwrap().range,
            Some(Ticks::ZERO..Ticks(100))
        );
    }

    #[test]
    fn status_json() {
        let mut s = ExportStatus::idle();
        assert_eq!(s.json().state, "idle");
        assert_eq!(s.json().fraction, 0.0);
        s.state = ExportState::Running;
        s.done = 5;
        s.total = 10;
        assert_eq!(s.json().fraction, 0.5);
        s.done = 50;
        assert_eq!(s.json().fraction, 1.0);
        s.state = ExportState::Finished;
        assert_eq!(s.json().fraction, 1.0);
        for state in [
            ExportState::Idle,
            ExportState::Running,
            ExportState::Finished,
            ExportState::Failed,
            ExportState::Cancelled,
        ] {
            assert!(!state.name().is_empty());
        }
    }
}
