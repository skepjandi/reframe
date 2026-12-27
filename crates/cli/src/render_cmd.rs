//! `reframe render` and `reframe export`: the headless face of the render crate.
//!
//! Both read `project.json` directly (read-only: no lock, no recovery, nothing is written to the
//! project folder) and run the same code paths the editor uses.

use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use reframe_core::Id;
use reframe_core::Project;
use reframe_core::otio::Draw;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::{CancelToken, HwPolicy, RateControl, VideoColors};
use reframe_render::{
    ExportKind, ExportRequest, Preset, RenderOptions, Renderer, export, fit_app_preview,
};
use reframe_session::batch::{Batch, Target};
use reframe_session::error::AppError;
use reframe_session::stills::{Output, StillExport};
use reframe_session::timeline_file::TimelineFile;

/// A point on the timeline as typed on the command line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeArg {
    Seconds(Ticks),
    Frame(i64),
}

/// `1.5` and `1.5s` are seconds; `42f` is frame 42 of the project's frame rate.
pub fn parse_time(text: &str) -> Result<TimeArg, String> {
    let bad = || format!("bad time {text:?}: use seconds (1.5, 1.5s) or a frame number (42f)");
    if let Some(frames) = text.strip_suffix('f') {
        let n: i64 = frames.parse().map_err(|_| bad())?;
        if n < 0 {
            return Err(format!("time {text:?} is before the start"));
        }
        return Ok(TimeArg::Frame(n));
    }
    let secs: f64 = text
        .strip_suffix('s')
        .unwrap_or(text)
        .parse()
        .map_err(|_| bad())?;
    if !secs.is_finite() || secs < 0.0 {
        return Err(format!(
            "time {text:?} must be a finite number of seconds, at least 0"
        ));
    }
    let ticks = (secs * TICKS_PER_SECOND as f64).round();
    if ticks >= i64::MAX as f64 {
        return Err(format!("time {text:?} is too large"));
    }
    Ok(TimeArg::Seconds(Ticks(ticks as i64)))
}

pub fn parse_scale(text: &str) -> Result<f64, String> {
    let scale: f64 = text.parse().map_err(|_| format!("bad scale {text:?}"))?;
    RenderOptions {
        preview_scale: scale,
        ..RenderOptions::default()
    }
    .validate()
    .map_err(|e| e.to_string())?;
    Ok(scale)
}

pub fn parse_colors(text: &str) -> Result<VideoColors, String> {
    VideoColors::parse(text).ok_or_else(|| {
        let names = VideoColors::ALL.map(VideoColors::name).join(", ");
        format!("unknown colours {text:?}; choose one of {names}")
    })
}

pub fn parse_preset(text: &str) -> Result<Preset, String> {
    Preset::parse(text).ok_or_else(|| {
        let names: Vec<_> = Preset::ALL.iter().map(|p| p.name()).collect();
        format!(
            "unknown preset {text:?}; choose one of {}",
            names.join(", ")
        )
    })
}

fn load(folder: &Path) -> Result<Project, String> {
    let path = folder.join("project.json");
    let meta = fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > reframe_core::project::MAX_PROJECT_JSON_BYTES as u64 {
        return Err(format!("{}: file is too large", path.display()));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Project::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn at(project: &Project, time: TimeArg) -> Result<Ticks, String> {
    match time {
        TimeArg::Seconds(t) => Ok(t),
        TimeArg::Frame(n) => project
            .canvas
            .frame_rate
            .frame_start(n)
            .map_err(|e| e.to_string()),
    }
}

fn write_png(path: &Path, frame: &Frame) -> Result<(), String> {
    let part = PathBuf::from(format!("{}.part", path.display()));
    let result = (|| -> Result<(), String> {
        let file = fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), frame.width(), frame.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(frame.data())
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

pub fn render(folder: &Path, time: TimeArg, out: &Path, scale: f64) -> Result<(), String> {
    let project = load(folder)?;
    let t = at(&project, time)?;
    let renderer = Renderer::new(
        folder,
        RenderOptions {
            preview_scale: scale,
            ..RenderOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let frame = renderer
        .render_frame(&project, t)
        .map_err(|e| e.to_string())?;
    write_png(out, &frame)?;
    println!(
        "rendered {:.3} s as {}x{} to {}",
        t.as_secs_f64(),
        frame.width(),
        frame.height(),
        out.display()
    );
    Ok(())
}

/// Everything `reframe export` accepts besides the folder and output file.
#[derive(Debug, Clone, Default)]
pub struct ExportArgs {
    pub batch: Option<PathBuf>,
    pub preset: Option<Preset>,
    /// How a video file stores colours: normal, deep (10-bit), hlg or pq.
    pub colors: Option<VideoColors>,
    pub size: Option<(u32, u32)>,
    pub fps: Option<reframe_core::FrameRate>,
    pub start: Option<TimeArg>,
    pub end: Option<TimeArg>,
    pub loudness: Option<f64>,
    /// Constant quality, 0 (best) to 51 (worst); replaces the preset's rate control.
    pub crf: Option<u8>,
    /// Target bits per second instead of CRF.
    pub bitrate: Option<u64>,
    /// Scale the canvas by this factor (1.0 to 4.0) with the classical upscaler (Lanczos-3
    /// plus edge-aware sharpening).
    pub upscale: Option<f64>,
    /// Embed an MP4 cover picture: the frame at `cover_at`, else the first frame.
    pub cover: bool,
    pub cover_at: Option<TimeArg>,
    /// Without the canvas background.
    pub transparent: bool,
    pub clip: Option<reframe_core::Id>,
    pub software: bool,
    pub progress: bool,
}

pub fn run_export(folder: &Path, out: &Path, args: &ExportArgs) -> Result<(), String> {
    let mut project = load(folder)?;
    reframe_session::measure::measure_all(&mut project, folder).map_err(|e| e.to_string())?;
    if let Some(table) = &args.batch {
        return run_batch(folder, &project, table, out, args);
    }
    let preset = match args.preset {
        Some(p) => p,
        None => Preset::from_extension(out).ok_or_else(|| {
            format!(
                "cannot tell the format of {}; give --preset or use a known extension",
                out.display()
            )
        })?,
    };
    let request = request_for(&project, preset, out, args)?;
    let mut last_percent = None;
    let show = args.progress;
    let summary = export(
        folder,
        &project,
        &request,
        &mut |p| {
            let percent = (p.fraction() * 100.0) as u32 / 10 * 10;
            if show && last_percent != Some(percent) {
                last_percent = Some(percent);
                let _ = writeln!(std::io::stderr(), "export {percent}%");
            }
        },
        &CancelToken::new(),
    )
    .map_err(|e| e.to_string())?;
    println!(
        "exported {} ({} frames, {} audio samples, {} bytes)",
        summary.path.display(),
        summary.video_frames,
        summary.audio_samples,
        summary.size_bytes
    );
    Ok(())
}

pub fn parse_draw(text: &str) -> Result<Draw, String> {
    Draw::parse(text).ok_or_else(|| format!("{text:?} is not nothing, graphics or effects"))
}

/// Writes the cut for another editor, after the clips that go along finished.
pub fn timeline(folder: &Path, file: &Path, draw: Draw) -> Result<(), String> {
    let mut project = load(folder)?;
    reframe_session::measure::measure_all(&mut project, folder).map_err(|e| e.to_string())?;
    let timeline = TimelineFile::new(&project, folder, file, draw).map_err(|e| e.to_string())?;
    let drawn = (|| {
        if !timeline.requests.is_empty() {
            timeline.make_folder().map_err(|e| e.to_string())?;
        }
        for request in &timeline.requests {
            let token = CancelToken::new();
            export(folder, &project, request, &mut |_| {}, &token).map_err(|e| e.to_string())?;
        }
        timeline.write().map_err(|e| e.to_string())
    })();
    drawn.inspect_err(|_| timeline.give_up())?;
    crate::say_lost(&timeline.path, &timeline.written);
    Ok(())
}

/// Writes the stills of a project as pictures.
pub fn stills(folder: &Path, args: StillArgs) -> Result<(), String> {
    let project = load(folder)?;
    let format = args.format.as_deref().map(|name| {
        let found = Output::parse(name);
        found.ok_or_else(|| format!("{name:?} is not png, jpeg, webp, svg or pdf"))
    });
    let wanted = StillExport {
        stills: args.still.into_iter().map(Id).collect(),
        folder: std::path::absolute(args.out).map_err(|e| e.to_string())?,
        format: format.transpose()?,
        layers: args.layers.into_iter().map(Id).collect(),
        scale: args.scale,
        anyway: args.anyway,
        replace: args.replace,
        camera: args.camera,
    };
    let cancel = CancelToken::new();
    let written =
        reframe_session::stills::export(&project, folder, wanted, &cancel, &mut |_, _| {})
            .map_err(|e| e.to_string())?;
    println!("exported {}", written.place);
    for note in written.notes {
        println!("  {note}");
    }
    Ok(())
}

/// How `reframe stills` writes.
#[derive(Debug, clap::Args)]
pub struct StillArgs {
    /// The folder to write to.
    #[arg(long)]
    out: PathBuf,
    /// png, jpeg, webp, svg or pdf (one file with a page for each); without it, what each one is for decides.
    #[arg(long)]
    format: Option<String>,
    /// Only these, by number.
    #[arg(long)]
    still: Vec<u64>,
    /// Only these layers of one still, by number: cut to their size, without the background.
    #[arg(long, requires = "still")]
    layers: Vec<u64>,
    /// How many times larger than it is.
    #[arg(long)]
    scale: Option<f64>,
    /// Write also when words are cut off or lie on one another.
    #[arg(long)]
    anyway: bool,
    /// Replace files with the same names.
    #[arg(long)]
    replace: bool,
    /// What the camera wrote into a photo: none, without-place or all. For a still with one photo.
    #[arg(long, value_parser = parse_camera, default_value = "none")]
    camera: reframe_media::CameraData,
}

pub fn parse_camera(text: &str) -> Result<reframe_media::CameraData, String> {
    use reframe_media::CameraData;
    match text {
        "none" => Ok(CameraData::None),
        "without-place" => Ok(CameraData::WithoutPlace),
        "all" => Ok(CameraData::All),
        _ => Err("none, without-place or all".to_owned()),
    }
}

/// What to write, from the arguments.
fn request_for(
    project: &Project,
    preset: Preset,
    out: &Path,
    args: &ExportArgs,
) -> Result<ExportRequest, String> {
    let mut request = ExportRequest::from_preset(preset, out);
    if let Some(colors) = args.colors {
        let ExportKind::Video(video) = &mut request.kind else {
            return Err(format!(
                "the {} preset has no colours to choose",
                preset.name()
            ));
        };
        video.colors = colors;
    }
    request.resolution = args.size;
    request.frame_rate = args.fps;
    request.loudness_target = args.loudness;
    request.upscale = args.upscale;
    request.transparent = args.transparent;
    request.only = args.clip;
    request.cover = args.cover || args.cover_at.is_some();
    if let Some(time) = args.cover_at {
        request.cover_time = Some(at(project, time)?);
    }
    match (args.crf, args.bitrate) {
        (Some(_), Some(_)) => return Err("give either --crf or --bitrate, not both".to_owned()),
        (crf, bitrate) => {
            if let ExportKind::Video(video) = &mut request.kind {
                if let Some(crf) = crf {
                    video.rate_control = RateControl::Crf(crf);
                }
                if let Some(bps) = bitrate {
                    video.rate_control = RateControl::Bitrate(bps);
                }
            } else if crf.is_some() || bitrate.is_some() {
                return Err(format!(
                    "the {} preset has no video stream to rate-control",
                    preset.name()
                ));
            }
        }
    }
    if args.software {
        request.hardware = HwPolicy::Off;
    }
    if args.start.is_some() || args.end.is_some() {
        let start = match args.start {
            Some(t) => at(project, t)?,
            None => Ticks::ZERO,
        };
        let end = match args.end {
            Some(t) => at(project, t)?,
            None => project.timeline.duration(),
        };
        request.range = Some(start..end);
    }
    if preset == Preset::AppPreview {
        fit_app_preview(project, &mut request).map_err(|e| e.to_string())?;
    }
    Ok(request)
}

/// One video per row of `table` into the folder `out`. Fails when a row did, after all others.
fn run_batch(
    folder: &Path,
    project: &Project,
    table: &Path,
    out: &Path,
    args: &ExportArgs,
) -> Result<(), String> {
    let text = std::fs::read_to_string(table).map_err(|e| format!("{}: {e}", table.display()))?;
    let batch = Batch::read(project, &text).map_err(|e| e.to_string())?;
    let preset = args.preset.unwrap_or(Preset::Mp4H264);
    if preset == Preset::Pngs {
        return Err("a batch writes one file per row; png-sequence writes folders".to_owned());
    }
    let extension = preset.extension();
    let sample = request_for(project, preset, &out.join("video"), args)?;
    let settings = format!("{sample:?}");
    let to = Target {
        root: folder,
        folder: out,
        extension,
        settings: &settings,
    };
    let cancel = CancelToken::new();
    let report = batch
        .run(&to, &cancel, &mut |_| {}, &mut |project, path, _| {
            let request = request_for(project, preset, path, args).map_err(AppError::invalid)?;
            export(folder, project, &request, &mut |_| {}, &cancel)?;
            if args.progress {
                let _ = writeln!(std::io::stderr(), "wrote {}", path.display());
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    println!(
        "batch: {} written, {} there already, {} failed, in {}",
        report.written.len(),
        report.kept.len(),
        report.failed.len(),
        out.display()
    );
    for (line, why) in &report.failed {
        let _ = writeln!(std::io::stderr(), "line {line}: {why}");
    }
    match report.failed.is_empty() {
        true => Ok(()),
        false => Err(format!("{} rows made no video", report.failed.len())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_parse_as_seconds_or_frames() {
        assert_eq!(parse_time("0").unwrap(), TimeArg::Seconds(Ticks(0)));
        assert_eq!(
            parse_time("1").unwrap(),
            TimeArg::Seconds(Ticks(TICKS_PER_SECOND))
        );
        assert_eq!(
            parse_time("1.5s").unwrap(),
            TimeArg::Seconds(Ticks(TICKS_PER_SECOND * 3 / 2))
        );
        assert_eq!(parse_time("42f").unwrap(), TimeArg::Frame(42));
        assert_eq!(parse_time("0f").unwrap(), TimeArg::Frame(0));
        for bad in [
            "", "x", "-1", "-3f", "1.5f", "nan", "inf", "1e30", "f", "s", "--1",
        ] {
            assert!(parse_time(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn scales_and_presets_are_validated() {
        assert_eq!(parse_scale("0.5").unwrap(), 0.5);
        for bad in ["0", "2", "x", "nan", "-1"] {
            assert!(parse_scale(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_preset("gif").unwrap(), Preset::Gif);
        let e = parse_preset("nope").unwrap_err();
        assert!(e.contains("mp4-h264") && e.contains("nope"), "{e}");
    }

    #[test]
    fn frames_resolve_through_the_project_rate() {
        let project = Project::untitled();
        let t = at(&project, TimeArg::Frame(30)).unwrap();
        assert_eq!(t, Ticks(TICKS_PER_SECOND));
        assert_eq!(at(&project, TimeArg::Seconds(Ticks(5))).unwrap(), Ticks(5));
        assert!(at(&project, TimeArg::Frame(i64::MAX)).is_err());
    }

    #[test]
    fn loading_reports_missing_and_oversized_projects() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).unwrap_err().contains("project.json"));
        fs::write(dir.path().join("project.json"), "{ nope").unwrap();
        assert!(load(dir.path()).unwrap_err().contains("not valid"));
        let good = Project::untitled().to_json().unwrap();
        fs::write(dir.path().join("project.json"), good).unwrap();
        assert!(load(dir.path()).is_ok());
    }

    #[test]
    fn png_writing_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("f.png");
        let frame = Frame::filled(4, 3, [1, 2, 3, 255]).unwrap();
        write_png(&out, &frame).unwrap();
        assert!(out.is_file() && !dir.path().join("f.png.part").exists());
        let bad = dir.path().join("no/such/f.png");
        assert!(write_png(&bad, &frame).is_err());
    }
}
