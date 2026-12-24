//! Export: the same frame graph as preview, written to a file.
//!
//! Frame `i` of a video export is `Renderer::render_frame(project, range.start + frame_start(i))`
//! at full scale from the original media: nothing in this module draws a pixel. Audio is mixed by
//! [`AudioPlan`] in one-second chunks (heard once before when a master loudness target is set) and
//! interleaved with the video. Output goes to `<file>.part` and is renamed when complete;
//! cancelling or failing removes the part file and leaves any existing destination alone.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reframe_ai::upscale::{UpscaleConfig, upscale_to};
use reframe_audio::loudness::{LoudnessMeter, gain_for_target};
use reframe_core::ColorRange;
use reframe_core::project::Project;
use reframe_core::store::{AUTOSAVE_DIR, MEDIA_DIR, PROJECT_FILE};
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_engine::{ResizeFilter, resize};
use reframe_frame::{Audio, Frame, Picture, PictureSample, Raster};
pub use reframe_media::ExportSummary;
use reframe_media::{
    AudioCodec, AudioExport, AudioFileSettings, AudioFormat, CancelToken, Container, Encoder,
    ExportSettings, GifEncoder, GifRepeat, GifSettings, HwPolicy, RateControl, VideoCodec,
    VideoColors,
};

use crate::audio::{AudioPlan, MixOptions, NORMALIZE_CEILING_DBTP};
use crate::error::{RenderError, Result};
use crate::in_order::{Frames, default_workers};
use crate::options::RenderOptions;
use crate::renderer::Renderer;

/// Longest GIF side when no resolution is given.
pub const GIF_MAX_SIDE: u32 = 480;
/// GIF frame rate cap when none is given.
pub const GIF_MAX_FPS: u32 = 15;

/// A ready-made set of export settings, named as on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// H.264 in MP4 with AAC.
    Mp4H264,
    /// H.264 in MOV with AAC.
    MovH264,
    /// HEVC in MP4 with AAC (hardware encoders only).
    Mp4Hevc,
    /// VP9 in WebM with Opus.
    WebmVp9,
    /// AV1 in WebM with Opus.
    WebmAv1,
    /// Lossless FFV1 in Matroska with FLAC.
    MkvFfv1,
    Mp3,
    Wav,
    Flac,
    M4a,
    Ogg,
    Gif,
}

impl Preset {
    pub const ALL: [Preset; 12] = [
        Preset::Mp4H264,
        Preset::MovH264,
        Preset::Mp4Hevc,
        Preset::WebmVp9,
        Preset::WebmAv1,
        Preset::MkvFfv1,
        Preset::Mp3,
        Preset::Wav,
        Preset::Flac,
        Preset::M4a,
        Preset::Ogg,
        Preset::Gif,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Mp4H264 => "mp4-h264",
            Preset::MovH264 => "mov-h264",
            Preset::Mp4Hevc => "mp4-hevc",
            Preset::WebmVp9 => "webm-vp9",
            Preset::WebmAv1 => "webm-av1",
            Preset::MkvFfv1 => "mkv-ffv1",
            Preset::Mp3 => "mp3",
            Preset::Wav => "wav",
            Preset::Flac => "flac",
            Preset::M4a => "m4a",
            Preset::Ogg => "ogg",
            Preset::Gif => "gif",
        }
    }

    pub fn parse(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The conventional file extension.
    pub fn extension(self) -> &'static str {
        match self {
            Preset::Mp4H264 | Preset::Mp4Hevc => "mp4",
            Preset::MovH264 => "mov",
            Preset::WebmVp9 | Preset::WebmAv1 => "webm",
            Preset::MkvFfv1 => "mkv",
            Preset::Mp3 => "mp3",
            Preset::Wav => "wav",
            Preset::Flac => "flac",
            Preset::M4a => "m4a",
            Preset::Ogg => "ogg",
            Preset::Gif => "gif",
        }
    }

    /// The preset whose extension matches `path` (`mp4` selects H.264).
    pub fn from_extension(path: &Path) -> Option<Preset> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "mp4" => Some(Preset::Mp4H264),
            "mov" => Some(Preset::MovH264),
            "webm" => Some(Preset::WebmVp9),
            "mkv" => Some(Preset::MkvFfv1),
            other => Preset::ALL.into_iter().find(|p| p.extension() == other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoExport {
    pub codec: VideoCodec,
    /// How the file stores colours. HDR needs an HDR project.
    pub colors: VideoColors,
    pub container: Container,
    pub rate_control: RateControl,
    /// The audio codec; the stream is written only when the project has sound.
    pub audio: Option<AudioCodec>,
    pub audio_bitrate: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioOnly {
    pub format: AudioFormat,
    pub bitrate: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GifExport {
    pub dither: bool,
    pub repeat: GifRepeat,
    /// Defaults to the project's rate, at most [`GIF_MAX_FPS`].
    pub frame_rate: Option<FrameRate>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExportKind {
    Video(VideoExport),
    Audio(AudioOnly),
    Gif(GifExport),
}

#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub output: PathBuf,
    pub kind: ExportKind,
    /// Output size; `None` is the canvas size (GIFs: the canvas fitted to [`GIF_MAX_SIDE`]).
    /// A different size uses Lanczos; when `upscale` is set, enlarging uses the classical
    /// Lanczos-3 plus edge-aware sharpening upscaler.
    pub resolution: Option<(u32, u32)>,
    /// Output frame rate; `None` is the project's.
    pub frame_rate: Option<FrameRate>,
    /// The timeline range to export; `None` is the whole timeline. The end is clamped to the
    /// end of the timeline.
    pub range: Option<Range<Ticks>>,
    pub sample_rate: u32,
    pub channels: u16,
    /// Normalize the final mix to this integrated loudness (LUFS) with a -1 dBTP ceiling.
    pub loudness_target: Option<f64>,
    pub hardware: HwPolicy,
    pub title: Option<String>,
    /// Output scale factor for the classical upscaler, 1.0 to 4.0: the output is the canvas
    /// scaled by this factor (unless `resolution` says otherwise), and enlarging goes through
    /// the classical upscaler (Lanczos-3 plus edge-aware sharpening, `reframe_ai::upscale`)
    /// instead of the plain resize. No learned model is involved.
    pub upscale: Option<f64>,
    /// Embed a cover picture (the MP4 attached-picture stream) rendered at `cover_time`, or at
    /// the first frame of the exported range when `cover_time` is `None`.
    pub cover: bool,
    pub cover_time: Option<Ticks>,
    /// Threads that draw frames; `None` chooses by the device. The result is the same for any.
    pub workers: Option<usize>,
}

impl ExportRequest {
    pub fn new(output: impl Into<PathBuf>, kind: ExportKind) -> ExportRequest {
        ExportRequest {
            output: output.into(),
            kind,
            resolution: None,
            frame_rate: None,
            range: None,
            sample_rate: 48_000,
            channels: 2,
            loudness_target: None,
            hardware: HwPolicy::Auto,
            title: None,
            upscale: None,
            cover: false,
            cover_time: None,
            workers: None,
        }
    }

    pub fn from_preset(preset: Preset, output: impl Into<PathBuf>) -> ExportRequest {
        let video = |codec, container, rate_control, audio| {
            ExportKind::Video(VideoExport {
                codec,
                colors: VideoColors::Normal,
                container,
                rate_control,
                audio: Some(audio),
                audio_bitrate: 192_000,
            })
        };
        let audio = |format| {
            ExportKind::Audio(AudioOnly {
                format,
                bitrate: 192_000,
            })
        };
        let kind = match preset {
            Preset::MovH264 => video(
                VideoCodec::H264,
                Container::Mov,
                RateControl::Crf(23),
                AudioCodec::Aac,
            ),
            Preset::Mp4H264 => video(
                VideoCodec::H264,
                Container::Mp4,
                RateControl::Crf(23),
                AudioCodec::Aac,
            ),
            Preset::Mp4Hevc => video(
                VideoCodec::Hevc,
                Container::Mp4,
                RateControl::Crf(26),
                AudioCodec::Aac,
            ),
            Preset::WebmVp9 => video(
                VideoCodec::Vp9,
                Container::Webm,
                RateControl::Crf(32),
                AudioCodec::Opus,
            ),
            Preset::WebmAv1 => video(
                VideoCodec::Av1,
                Container::Webm,
                RateControl::Crf(34),
                AudioCodec::Opus,
            ),
            Preset::MkvFfv1 => video(
                VideoCodec::Ffv1,
                Container::Mkv,
                RateControl::Crf(0),
                AudioCodec::Flac,
            ),
            Preset::Mp3 => audio(AudioFormat::Mp3),
            Preset::Wav => audio(AudioFormat::Wav),
            Preset::Flac => audio(AudioFormat::Flac),
            Preset::M4a => audio(AudioFormat::M4a),
            Preset::Ogg => audio(AudioFormat::Ogg),
            Preset::Gif => ExportKind::Gif(GifExport {
                dither: true,
                repeat: GifRepeat::Forever,
                frame_rate: None,
            }),
        };
        ExportRequest::new(output, kind)
    }
}

/// How far an export has come: frames for video and GIF, seconds of audio for audio files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportProgress {
    pub done: u64,
    pub total: u64,
}

impl ExportProgress {
    /// 0.0 to 1.0.
    pub fn fraction(self) -> f64 {
        if self.total == 0 {
            1.0
        } else {
            (self.done as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }
}

/// How many frames of `rate` cover `duration` (the last may be partial).
fn frame_count(rate: FrameRate, duration: Ticks) -> u64 {
    let per = rate.ticks_per_frame().0.max(1);
    ((duration.0 + per - 1) / per).max(0) as u64
}

fn resolve_range(project: &Project, request: &ExportRequest) -> Result<(Ticks, Ticks)> {
    let duration = project.timeline.duration();
    let range = match &request.range {
        Some(r) => r.start..Ticks(r.end.0.min(duration.0)),
        None => Ticks::ZERO..duration,
    };
    if range.start < Ticks::ZERO {
        return Err(RenderError::InvalidRequest(
            "the range starts before the timeline".to_owned(),
        ));
    }
    if range.end <= range.start {
        return Err(RenderError::InvalidRequest(
            "the range is empty (is the timeline empty?)".to_owned(),
        ));
    }
    Ok((range.start, Ticks(range.end.0 - range.start.0)))
}

fn check_request(project: &Project, request: &ExportRequest) -> Result<()> {
    if let ExportKind::Video(video) = &request.kind
        && video.colors.is_hdr()
        && project.canvas.color.range != ColorRange::Hdr
    {
        return Err(RenderError::InvalidRequest(
            "an HDR file needs an HDR project: switch it on in the canvas settings".to_owned(),
        ));
    }
    if let Some((w, h)) = request.resolution
        && (w == 0 || h == 0)
    {
        return Err(RenderError::InvalidRequest(
            "resolution must be at least 1x1".to_owned(),
        ));
    }
    if let Some(target) = request.loudness_target
        && !(target.is_finite() && (-70.0..=0.0).contains(&target))
    {
        return Err(RenderError::InvalidRequest(format!(
            "loudness target {target} is outside -70 to 0 LUFS"
        )));
    }
    if let Some(factor) = request.upscale
        && !(factor.is_finite() && (1.0..=4.0).contains(&factor))
    {
        return Err(RenderError::InvalidRequest(format!(
            "upscale factor {factor} is outside 1.0 to 4.0"
        )));
    }
    if request.upscale.is_some() && !matches!(request.kind, ExportKind::Video(_)) {
        return Err(RenderError::InvalidRequest(
            "classical upscaling needs a video export".to_owned(),
        ));
    }
    if request.cover && !matches!(request.kind, ExportKind::Video(_)) {
        return Err(RenderError::InvalidRequest(
            "cover pictures need a video export".to_owned(),
        ));
    }
    Ok(())
}

fn cancelled(cancel: &CancelToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(RenderError::Cancelled)
    } else {
        Ok(())
    }
}

fn sized(frame: Frame, size: (u32, u32)) -> Result<Frame> {
    if (frame.width(), frame.height()) == size {
        Ok(frame)
    } else {
        Ok(resize(&frame, size.0, size.1, ResizeFilter::Lanczos3)?)
    }
}

/// The canvas size scaled by `factor`, each side rounded with a 1-pixel floor.
fn upscaled_size(width: u32, height: u32, factor: f64) -> (u32, u32) {
    let scaled = |side: u32| (f64::from(side) * factor).round().max(1.0) as u32;
    (scaled(width), scaled(height))
}

/// Frames the full-scale picture to `size` for a video export: the classical upscaler
/// (Lanczos-3 plus edge-aware sharpening) when `upscale` enlarges, otherwise the plain
/// Lanczos resize.
fn export_sized<S: PictureSample>(
    frame: Raster<S>,
    size: (u32, u32),
    upscale: bool,
) -> Result<Raster<S>> {
    if (frame.width(), frame.height()) == size {
        return Ok(frame);
    }
    if upscale && (size.0 > frame.width() || size.1 > frame.height()) {
        Ok(upscale_to(
            &frame,
            size.0,
            size.1,
            &UpscaleConfig::default(),
        )?)
    } else {
        Ok(resize(&frame, size.0, size.1, ResizeFilter::Lanczos3)?)
    }
}

/// [`export_sized`] for a picture of any kind.
fn picture_sized(picture: Picture, size: (u32, u32), upscale: bool) -> Result<Picture> {
    fn one<S: PictureSample>(
        picture: Arc<Raster<S>>,
        size: (u32, u32),
        upscale: bool,
    ) -> Result<Picture> {
        let picture = Arc::unwrap_or_clone(picture);
        Ok(S::picture(Arc::new(export_sized(picture, size, upscale)?)))
    }
    if picture.size() == size {
        return Ok(picture);
    }
    match picture {
        Picture::Normal(picture) => one(picture, size, upscale),
        Picture::Deep(picture) => one(picture, size, upscale),
        Picture::Hdr(picture) => one(picture, size, upscale),
    }
}

/// What a video export would tell the encoder, without cover and sound.
fn video_settings(
    project: &Project,
    request: &ExportRequest,
    video: VideoExport,
) -> ExportSettings {
    let rate = request.frame_rate.unwrap_or(project.canvas.frame_rate);
    let size = request.resolution.unwrap_or_else(|| match request.upscale {
        Some(factor) => upscaled_size(project.canvas.width, project.canvas.height, factor),
        None => (project.canvas.width, project.canvas.height),
    });
    let mut settings = ExportSettings::new(size.0, size.1, rate, video.codec, video.container);
    settings.colors = video.colors;
    settings.rate_control = video.rate_control;
    settings.hardware = request.hardware;
    settings
}

/// Whether this device can write what `request` asks for, before anything is drawn or written.
pub fn check_export(project: &Project, request: &ExportRequest) -> Result<()> {
    check_request(project, request)?;
    if let ExportKind::Video(video) = request.kind {
        reframe_media::check_encoder(&video_settings(project, request, video))?;
    }
    Ok(())
}

/// Pushes the audio between `from` and `to` (clip-relative ticks) in one-second pieces.
struct AudioFeed {
    plan: AudioPlan,
    start: Ticks,
    total: Ticks,
    pos: Ticks,
    gain: f32,
}

impl AudioFeed {
    fn new(plan: AudioPlan, start: Ticks, total: Ticks, target: Option<f64>) -> Result<AudioFeed> {
        let mut feed = AudioFeed {
            plan,
            start,
            total,
            pos: Ticks::ZERO,
            gain: 1.0,
        };
        if let Some(lufs) = target {
            feed.gain = feed.gain_for(lufs)?;
        }
        Ok(feed)
    }

    /// Listens to the whole mix to find the gain that brings it to `lufs`.
    fn gain_for(&mut self, lufs: f64) -> Result<f32> {
        let config = self.plan.config();
        let mut meter = LoudnessMeter::new(config.sample_rate, config.channels)?;
        self.feed_to(self.total, &mut |piece| Ok(meter.push(piece.samples())?))?;
        self.pos = Ticks::ZERO;
        match gain_for_target(&meter.report(), lufs, Some(NORMALIZE_CEILING_DBTP)) {
            Ok((db, _)) => Ok(10f64.powf(db / 20.0) as f32),
            Err(reframe_audio::AudioError::Silent) => Ok(1.0),
            Err(e) => Err(e.into()),
        }
    }

    fn chunk(&self, from: Ticks, to: Ticks) -> Result<Audio> {
        let range = Ticks(self.start.0 + from.0)..Ticks(self.start.0 + to.0);
        let mut audio = self.plan.mix(range)?;
        if self.gain != 1.0 {
            audio.samples_mut().iter_mut().for_each(|s| *s *= self.gain);
        }
        Ok(audio)
    }

    fn feed_to(&mut self, until: Ticks, push: &mut dyn FnMut(&Audio) -> Result<()>) -> Result<()> {
        let until = Ticks(until.0.min(self.total.0));
        while self.pos < until {
            let end = Ticks((self.pos.0 + TICKS_PER_SECOND).min(until.0));
            let piece = self.chunk(self.pos, end)?;
            push(&piece)?;
            self.pos = end;
        }
        Ok(())
    }
}

/// Refuses to write over the project itself: its file, its media, or its autosave journal.
fn check_output(root: &Path, project: &Project, output: &Path) -> Result<()> {
    let folder = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // A folder that does not exist yet holds nothing to protect.
    let (Ok(root), Ok(folder)) = (root.canonicalize(), folder.canonicalize()) else {
        return Ok(());
    };
    let Some(name) = output.file_name() else {
        return Ok(());
    };
    let target = folder.join(name);
    let same = |path: &Path| {
        path == target
            || match (path.canonicalize(), target.canonicalize()) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            }
    };
    let reserved = [MEDIA_DIR, AUTOSAVE_DIR].map(|dir| root.join(dir));
    let inside = reserved.iter().any(|dir| folder.starts_with(dir));
    let overwrites =
        same(&root.join(PROJECT_FILE)) || project.assets.iter().any(|a| same(&root.join(&a.path)));
    if inside || overwrites {
        return Err(RenderError::InvalidRequest(format!(
            "{} belongs to the project; choose another place for the export",
            output.display()
        )));
    }
    Ok(())
}

/// Exports `project` (whose folder is `root`) as described by `request`.
///
/// `progress` is called after every frame (or second of audio). Setting `cancel` stops the export
/// at the next frame boundary with [`RenderError::Cancelled`]; no output file is left behind.
pub fn export(
    root: &Path,
    project: &Project,
    request: &ExportRequest,
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &CancelToken,
) -> Result<ExportSummary> {
    check_request(project, request)?;
    check_output(root, project, &request.output)?;
    let (start, total) = resolve_range(project, request)?;
    cancelled(cancel)?;
    let renderer = Renderer::new(
        root,
        RenderOptions {
            hardware: request.hardware,
            graphics_card: request.hardware != HwPolicy::Off,
            ..RenderOptions::default()
        },
    )?;
    export_rendered(&renderer, project, request, start, total, progress, cancel)
}

#[cfg(feature = "neural")]
pub fn export_with_cutout_resolver(
    root: &Path,
    project: &Project,
    request: &ExportRequest,
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &CancelToken,
    resolver: Arc<dyn crate::CutoutResolver>,
) -> Result<ExportSummary> {
    check_request(project, request)?;
    check_output(root, project, &request.output)?;
    let (start, total) = resolve_range(project, request)?;
    cancelled(cancel)?;
    let renderer = Renderer::with_cutout_resolver(
        root,
        RenderOptions {
            hardware: request.hardware,
            graphics_card: request.hardware != HwPolicy::Off,
            ..RenderOptions::default()
        },
        resolver,
    )?;
    export_rendered(&renderer, project, request, start, total, progress, cancel)
}

fn export_rendered(
    renderer: &Renderer,
    project: &Project,
    request: &ExportRequest,
    start: Ticks,
    total: Ticks,
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &CancelToken,
) -> Result<ExportSummary> {
    let mix = MixOptions {
        sample_rate: request.sample_rate,
        channels: request.channels,
    };
    match request.kind {
        ExportKind::Video(video) => export_video(
            renderer,
            project,
            request,
            video,
            mix,
            (start, total),
            progress,
            cancel,
        ),
        ExportKind::Audio(audio) => export_audio_file(
            renderer,
            project,
            request,
            audio,
            mix,
            (start, total),
            progress,
            cancel,
        ),
        ExportKind::Gif(gif) => export_gif(
            renderer,
            project,
            request,
            gif,
            (start, total),
            progress,
            cancel,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn export_video(
    renderer: &Renderer,
    project: &Project,
    request: &ExportRequest,
    video: VideoExport,
    mix: MixOptions,
    (start, total): (Ticks, Ticks),
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &CancelToken,
) -> Result<ExportSummary> {
    let mut settings = video_settings(project, request, video);
    let (rate, size) = (settings.frame_rate, (settings.width, settings.height));
    let upscale = request.upscale.is_some();
    let plan = renderer.audio_plan(project, mix)?;
    let with_audio = video.audio.is_some() && plan.source_count() > 0;
    settings.title = Some(
        request
            .title
            .clone()
            .unwrap_or_else(|| project.name.clone()),
    );
    if let (Some(codec), true) = (video.audio, with_audio) {
        let mut a = AudioExport::new(codec, mix.sample_rate, mix.channels);
        a.bitrate = video.audio_bitrate;
        settings.audio = Some(a);
    }
    if request.cover {
        let t = request.cover_time.unwrap_or(start);
        settings.cover = Some(export_sized(
            renderer.render_frame(project, t)?,
            size,
            upscale,
        )?);
    }
    let mut encoder = Encoder::create(&request.output, &settings)?.with_cancel(cancel.clone());
    let mut feed = if with_audio {
        Some(AudioFeed::new(plan, start, total, request.loudness_target)?)
    } else {
        None
    };
    let frames = frame_count(rate, total);
    let result = (|| -> Result<()> {
        let draw = |time| {
            // A normal file gets the picture that the player shows.
            let picture = if video.colors == VideoColors::Normal {
                Picture::Normal(Arc::new(renderer.render_frame(project, time)?))
            } else {
                renderer.render_picture(project, time)?
            };
            picture_sized(picture, size, upscale)
        };
        let samples = 4 * settings.width as usize * settings.height as usize;
        let deep = video.colors != VideoColors::Normal;
        let drawing = Frames {
            renderer,
            project,
            count: frames,
            time: &|i| Ok(Ticks(start.0 + rate.frame_start(i as i64)?.0)),
            draw: &draw,
            bytes: samples * if deep { 2 } else { 1 },
            workers: request.workers.unwrap_or_else(default_workers).max(1),
        };
        drawing.for_each(|i, frame| {
            cancelled(cancel)?;
            if let Some(feed) = &mut feed {
                let frame_end = rate.frame_start(i as i64 + 1)?;
                feed.feed_to(frame_end, &mut |a| Ok(encoder.push_audio(a)?))?;
            }
            encoder.push_picture(frame, i as i64)?;
            progress(ExportProgress {
                done: i + 1,
                total: frames,
            });
            Ok(())
        })?;
        if let Some(feed) = &mut feed {
            feed.feed_to(total, &mut |a| Ok(encoder.push_audio(a)?))?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(encoder.finish()?),
        Err(e) => {
            encoder.cancel();
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn export_audio_file(
    renderer: &Renderer,
    project: &Project,
    request: &ExportRequest,
    audio: AudioOnly,
    mix: MixOptions,
    (start, total): (Ticks, Ticks),
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &CancelToken,
) -> Result<ExportSummary> {
    let plan = renderer.audio_plan(project, mix)?;
    let mut settings = AudioFileSettings::new(audio.format, mix.sample_rate, mix.channels);
    settings.bitrate = audio.bitrate;
    settings.title = Some(
        request
            .title
            .clone()
            .unwrap_or_else(|| project.name.clone()),
    );
    let mut encoder =
        Encoder::create_audio(&request.output, &settings)?.with_cancel(cancel.clone());
    let mut feed = AudioFeed::new(plan, start, total, request.loudness_target)?;
    let seconds = (total.0 + TICKS_PER_SECOND - 1) / TICKS_PER_SECOND;
    let result = (|| -> Result<()> {
        let mut done = 0;
        while feed.pos < total {
            cancelled(cancel)?;
            let until = Ticks((feed.pos.0 + TICKS_PER_SECOND).min(total.0));
            feed.feed_to(until, &mut |a| Ok(encoder.push_audio(a)?))?;
            done += 1;
            progress(ExportProgress {
                done,
                total: seconds as u64,
            });
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(encoder.finish()?),
        Err(e) => {
            encoder.cancel();
            Err(e)
        }
    }
}

fn export_gif(
    renderer: &Renderer,
    project: &Project,
    request: &ExportRequest,
    gif: GifExport,
    (start, total): (Ticks, Ticks),
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &CancelToken,
) -> Result<ExportSummary> {
    let project_rate = request.frame_rate.unwrap_or(project.canvas.frame_rate);
    let rate = match gif.frame_rate {
        Some(r) => r,
        None if project_rate.as_f64() > f64::from(GIF_MAX_FPS) => FrameRate::new(GIF_MAX_FPS, 1)?,
        None => project_rate,
    };
    let (cw, ch) = (project.canvas.width, project.canvas.height);
    let size = request.resolution.unwrap_or_else(|| {
        let longest = cw.max(ch);
        if longest <= GIF_MAX_SIDE {
            (cw, ch)
        } else {
            let k = f64::from(GIF_MAX_SIDE) / f64::from(longest);
            (
                ((f64::from(cw) * k).round() as u32).max(1),
                ((f64::from(ch) * k).round() as u32).max(1),
            )
        }
    });
    let mut settings = GifSettings::new(size.0, size.1, rate);
    settings.dither = gif.dither;
    settings.repeat = gif.repeat;
    let mut encoder = GifEncoder::create(&request.output, settings)?.with_cancel(cancel.clone());
    let frames = frame_count(rate, total);
    let result = (|| -> Result<()> {
        for i in 0..frames {
            cancelled(cancel)?;
            let t = Ticks(start.0 + rate.frame_start(i as i64)?.0);
            let frame = sized(renderer.render_frame(project, t)?, size)?;
            encoder.push_frame(&frame, i as i64)?;
            progress(ExportProgress {
                done: i + 1,
                total: frames,
            });
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(encoder.finish()?),
        Err(e) => {
            drop(encoder);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_names_round_trip_and_are_unique() {
        let mut names: Vec<_> = Preset::ALL.iter().map(|p| p.name()).collect();
        for p in Preset::ALL {
            assert_eq!(Preset::parse(p.name()), Some(p));
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Preset::ALL.len());
        assert_eq!(Preset::parse("nope"), None);
        assert_eq!(Preset::parse(""), None);
    }

    #[test]
    fn extensions_select_presets() {
        let at = |s: &str| Preset::from_extension(Path::new(s));
        assert_eq!(at("a.mp4"), Some(Preset::Mp4H264));
        assert_eq!(at("a.MP4"), Some(Preset::Mp4H264));
        assert_eq!(at("a.mov"), Some(Preset::MovH264));
        assert_eq!(at("a.webm"), Some(Preset::WebmVp9));
        assert_eq!(at("a.mkv"), Some(Preset::MkvFfv1));
        assert_eq!(at("a.gif"), Some(Preset::Gif));
        assert_eq!(at("a.wav"), Some(Preset::Wav));
        assert_eq!(at("a.mp3"), Some(Preset::Mp3));
        assert_eq!(at("a.flac"), Some(Preset::Flac));
        assert_eq!(at("a.m4a"), Some(Preset::M4a));
        assert_eq!(at("a.ogg"), Some(Preset::Ogg));
        assert_eq!(at("a.xyz"), None);
        assert_eq!(at("noext"), None);
        for p in Preset::ALL {
            let name = format!("x.{}", p.extension());
            assert!(at(&name).is_some(), "{name}");
        }
    }

    #[test]
    fn presets_build_matching_requests() {
        for p in Preset::ALL {
            let r = ExportRequest::from_preset(p, "out");
            let ok = match (p, r.kind) {
                (Preset::Mp4H264, ExportKind::Video(v)) => {
                    v.codec == VideoCodec::H264 && v.container == Container::Mp4
                }
                (Preset::MovH264, ExportKind::Video(v)) => {
                    v.codec == VideoCodec::H264 && v.container == Container::Mov
                }
                (Preset::Mp4Hevc, ExportKind::Video(v)) => v.codec == VideoCodec::Hevc,
                (Preset::WebmVp9, ExportKind::Video(v)) => {
                    v.codec == VideoCodec::Vp9 && v.container == Container::Webm
                }
                (Preset::WebmAv1, ExportKind::Video(v)) => v.codec == VideoCodec::Av1,
                (Preset::MkvFfv1, ExportKind::Video(v)) => {
                    v.codec == VideoCodec::Ffv1 && v.container == Container::Mkv
                }
                (Preset::Mp3, ExportKind::Audio(a)) => a.format == AudioFormat::Mp3,
                (Preset::Wav, ExportKind::Audio(a)) => a.format == AudioFormat::Wav,
                (Preset::Flac, ExportKind::Audio(a)) => a.format == AudioFormat::Flac,
                (Preset::M4a, ExportKind::Audio(a)) => a.format == AudioFormat::M4a,
                (Preset::Ogg, ExportKind::Audio(a)) => a.format == AudioFormat::Ogg,
                (Preset::Gif, ExportKind::Gif(_)) => true,
                _ => false,
            };
            assert!(ok, "{p:?}");
            assert_eq!(r.sample_rate, 48_000);
            assert_eq!(r.channels, 2);
            assert!(r.range.is_none() && r.resolution.is_none());
        }
    }

    #[test]
    fn frame_counts_round_up() {
        let r = FrameRate::FPS_30;
        let tpf = r.ticks_per_frame().0;
        assert_eq!(frame_count(r, Ticks(0)), 0);
        assert_eq!(frame_count(r, Ticks(1)), 1);
        assert_eq!(frame_count(r, Ticks(tpf)), 1);
        assert_eq!(frame_count(r, Ticks(tpf + 1)), 2);
        assert_eq!(frame_count(r, Ticks(30 * tpf)), 30);
    }

    #[test]
    fn progress_fraction() {
        assert_eq!(ExportProgress { done: 1, total: 4 }.fraction(), 0.25);
        assert_eq!(ExportProgress { done: 0, total: 0 }.fraction(), 1.0);
        assert_eq!(ExportProgress { done: 9, total: 4 }.fraction(), 1.0);
    }

    #[test]
    fn request_checks() {
        let canvas = reframe_core::Canvas::new(64, 48, FrameRate::FPS_30);
        let mut project = Project::new("p", canvas).unwrap();
        let mut r = ExportRequest::from_preset(Preset::Wav, "x");
        assert!(check_request(&project, &r).is_ok());
        r.resolution = Some((0, 4));
        assert!(matches!(
            check_request(&project, &r),
            Err(RenderError::InvalidRequest(_))
        ));
        r.resolution = None;
        for bad in [f64::NAN, 1.0, -71.0, f64::INFINITY] {
            r.loudness_target = Some(bad);
            assert!(check_request(&project, &r).is_err(), "{bad}");
        }
        r.loudness_target = Some(-14.0);
        assert!(check_request(&project, &r).is_ok());

        // The upscaler factor and the cover flag are validated on video requests too.
        r.cover = true;
        assert!(matches!(
            check_request(&project, &r),
            Err(RenderError::InvalidRequest(_))
        ));
        let mut v = ExportRequest::from_preset(Preset::Mp4H264, "x");
        for bad in [f64::NAN, 0.5, 4.5, f64::INFINITY] {
            v.upscale = Some(bad);
            assert!(check_request(&project, &v).is_err(), "{bad}");
        }
        v.upscale = Some(1.0);
        v.cover = true;
        assert!(check_request(&project, &v).is_ok());

        // An HDR file of a normal project would only look like HDR to a player.
        let mut hdr = ExportRequest::from_preset(Preset::WebmVp9, "x");
        let ExportKind::Video(video) = &mut hdr.kind else {
            panic!("not a video");
        };
        video.colors = VideoColors::Hlg;
        assert!(check_request(&project, &hdr).is_err());
        project.canvas.color.range = ColorRange::Hdr;
        assert!(check_request(&project, &hdr).is_ok());
    }

    #[test]
    fn upscaled_sides_round_with_a_one_pixel_floor() {
        assert_eq!(upscaled_size(64, 48, 2.0), (128, 96));
        assert_eq!(upscaled_size(63, 47, 1.5), (95, 71));
        assert_eq!(upscaled_size(1, 1, 4.0), (4, 4));
        assert_eq!(upscaled_size(1, 1, 0.999), (1, 1));
    }
}
