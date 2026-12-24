#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! Export: preview == export, atomic output, cancellation, every format.

mod common;

use std::cell::RefCell;
use std::path::Path;

use common::*;
use reframe_core::Rgba;
use reframe_core::audio::Duck;
use reframe_core::canvas::Background as CanvasBackground;
use reframe_core::clip::ClipKind;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioDecoder, CancelToken, DecodeOptions, HwPolicy, ImageSource, RateControl, StreamKind,
    VideoDecoder, probe,
};
use reframe_render::{
    ExportKind, ExportProgress, ExportRequest, Preset, RenderError, RenderOptions, Renderer, export,
};

fn request(preset: Preset, out: &Path) -> ExportRequest {
    let mut r = ExportRequest::from_preset(preset, out);
    r.hardware = HwPolicy::Off;
    r
}

fn run(fx: &Fixture, r: &ExportRequest) -> Result<reframe_media::ExportSummary, RenderError> {
    export(fx.root(), &fx.project, r, &mut |_| {}, &CancelToken::new())
}

fn open(path: &Path) -> VideoDecoder {
    VideoDecoder::open(
        path,
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Off,
            ..DecodeOptions::default()
        },
    )
    .unwrap()
}

/// A project with a video, a rotated half-transparent overlay and a grade, 8 frames long.
fn rich() -> Fixture {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 8);
    let c = fx.main_clip(v, 0, 8, 0);
    fx.clip_mut(c).adjustments.contrast = 20.0;
    let img = fx.image("o.png", &marked_frame(32, 24, 6));
    let t = fx.overlay_track();
    let o = fx.clip(t, ClipKind::Media { asset: img }, 2, 5, 0);
    fx.clip_mut(o).transform.rotation = 15.0;
    fx.clip_mut(o).opacity = 0.7;
    fx.check();
    fx
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn lossless_export_frames_equal_the_preview() {
    let fx = rich();
    let out = fx.root().join("out.mkv");
    let summary = run(&fx, &request(Preset::MkvFfv1, &out)).unwrap();
    assert_eq!(summary.video_frames, 8);
    let r = fx.renderer();
    let mut dec = open(&out);
    for n in 0..8 {
        let want = r.render_frame(&fx.project, at(n)).unwrap();
        let got = dec.frame_at(at(n)).unwrap();
        assert_eq!(
            max_diff(&want, &got),
            0,
            "frame {n} differs from the preview"
        );
    }
}

#[test]
fn lossy_export_is_close_to_the_preview() {
    let fx = rich();
    let out = fx.root().join("out.mp4");
    run(&fx, &request(Preset::Mp4H264, &out)).unwrap();
    let r = fx.renderer();
    let mut dec = open(&out);
    for n in 0..8 {
        let want = r.render_frame(&fx.project, at(n)).unwrap();
        let got = dec.frame_at(at(n)).unwrap();
        assert!(
            psnr(&want, &got) > 28.0,
            "frame {n}: {:.1} dB",
            psnr(&want, &got)
        );
    }
}

#[test]
fn export_progress_reports_every_frame() {
    let fx = rich();
    let out = fx.root().join("out.mkv");
    let seen = RefCell::new(Vec::new());
    export(
        fx.root(),
        &fx.project,
        &request(Preset::MkvFfv1, &out),
        &mut |p| seen.borrow_mut().push(p),
        &CancelToken::new(),
    )
    .unwrap();
    let seen = seen.into_inner();
    assert_eq!(seen.len(), 8);
    assert!(seen.windows(2).all(|w| w[0].done + 1 == w[1].done));
    assert_eq!(seen[7], ExportProgress { done: 8, total: 8 });
    assert_eq!(seen[7].fraction(), 1.0);
    assert!(seen[0].fraction() < 0.2);
}

#[test]
fn a_range_exports_only_that_part() {
    let fx = rich();
    let out = fx.root().join("part.mkv");
    let mut req = request(Preset::MkvFfv1, &out);
    req.range = Some(at(2)..at(5));
    let s = run(&fx, &req).unwrap();
    assert_eq!(s.video_frames, 3);
    let r = fx.renderer();
    let mut dec = open(&out);
    for k in 0..3 {
        let want = r.render_frame(&fx.project, at(2 + k)).unwrap();
        assert_eq!(
            max_diff(&want, &dec.frame_at(at(k)).unwrap()),
            0,
            "frame {k}"
        );
    }
}

#[test]
fn another_frame_rate_samples_the_timeline_at_that_rate() {
    let fx = rich();
    let out = fx.root().join("slow.mkv");
    let mut req = request(Preset::MkvFfv1, &out);
    req.frame_rate = Some(reframe_core::time::FrameRate::new(5, 1).unwrap());
    let s = run(&fx, &req).unwrap();
    assert_eq!(s.video_frames, 4);
    let r = fx.renderer();
    let mut dec = open(&out);
    let half_second = Ticks(2 * tpf());
    for i in 0..4 {
        let want = r
            .render_frame(&fx.project, Ticks(i * half_second.0))
            .unwrap();
        let got = dec.frame_at(Ticks(i * half_second.0)).unwrap();
        assert_eq!(max_diff(&want, &got), 0, "frame {i}");
    }
}

#[test]
fn another_resolution_resizes_the_full_scale_frame() {
    let fx = rich();
    let out = fx.root().join("small.mkv");
    let mut req = request(Preset::MkvFfv1, &out);
    req.resolution = Some((32, 24));
    run(&fx, &req).unwrap();
    let r = fx.renderer();
    let mut dec = open(&out);
    let got = dec.frame_at(at(3)).unwrap();
    assert_eq!((got.width(), got.height()), (32, 24));
    let want = reframe_engine::resize(
        &r.render_frame(&fx.project, at(3)).unwrap(),
        32,
        24,
        reframe_engine::ResizeFilter::Lanczos3,
    )
    .unwrap();
    assert_eq!(max_diff(&want, &got), 0);
}

#[test]
fn exporting_twice_gives_the_same_pictures() {
    let fx = rich();
    let (a, b) = (fx.root().join("a.mkv"), fx.root().join("b.mkv"));
    run(&fx, &request(Preset::MkvFfv1, &a)).unwrap();
    run(&fx, &request(Preset::MkvFfv1, &b)).unwrap();
    let (mut da, mut db) = (open(&a), open(&b));
    for n in 0..8 {
        assert_eq!(
            da.frame_at(at(n)).unwrap(),
            db.frame_at(at(n)).unwrap(),
            "frame {n}"
        );
    }
}

#[test]
fn export_ignores_preview_options() {
    let mut fx = rich();
    let out = fx.root().join("out.mkv");
    run(&fx, &request(Preset::MkvFfv1, &out)).unwrap();
    let half = Renderer::new(
        fx.root(),
        RenderOptions {
            preview_scale: 0.5,
            ..RenderOptions::exact()
        },
    )
    .unwrap();
    assert_eq!(half.canvas_size(&fx.project), (32, 24));
    let got = open(&out).frame_at(at(1)).unwrap();
    assert_eq!((got.width(), got.height()), (W, H));
    fx.project.name = "x".to_owned();
}

#[test]
fn cancel_before_starting_writes_nothing() {
    let fx = rich();
    let out = fx.root().join("never.mkv");
    let token = CancelToken::new();
    token.cancel();
    let e = export(
        fx.root(),
        &fx.project,
        &request(Preset::MkvFfv1, &out),
        &mut |_| {},
        &token,
    )
    .unwrap_err();
    assert!(matches!(e, RenderError::Cancelled));
    assert!(!out.exists() && !out.with_extension("mkv.part").exists());
}

#[test]
fn cancel_midway_removes_the_part_and_keeps_an_existing_file() {
    let fx = rich();
    let out = fx.root().join("keep.mkv");
    std::fs::write(&out, b"previous export").unwrap();
    let token = CancelToken::new();
    let t2 = token.clone();
    let e = export(
        fx.root(),
        &fx.project,
        &request(Preset::MkvFfv1, &out),
        &mut |p| {
            if p.done == 3 {
                t2.cancel();
            }
        },
        &token,
    )
    .unwrap_err();
    assert!(matches!(e, RenderError::Cancelled), "{e:?}");
    assert_eq!(std::fs::read(&out).unwrap(), b"previous export");
    assert_eq!(
        files_in(fx.root())
            .iter()
            .filter(|f| f.contains(".part"))
            .count(),
        0
    );
}

#[test]
fn a_failure_midway_leaves_no_output() {
    let mut fx = Fixture::new();
    let a = fx.image("a.png", &index_frame(W, H, 1));
    fx.main_clip(a, 0, 4, 0);
    let ghost = fx.asset(reframe_core::project::AssetKind::Image, "ghost.png");
    fx.main_clip(ghost, 4, 4, 0);
    let out = fx.root().join("fail.mkv");
    let e = run(&fx, &request(Preset::MkvFfv1, &out)).unwrap_err();
    assert!(
        matches!(e, RenderError::MissingMedia { asset, .. } if asset == ghost.0),
        "{e:?}"
    );
    assert!(!out.exists());
    assert_eq!(
        files_in(fx.root())
            .iter()
            .filter(|f| f.contains(".part"))
            .count(),
        0
    );
}

#[test]
fn an_empty_timeline_cannot_be_exported() {
    let fx = Fixture::new();
    let out = fx.root().join("e.mkv");
    let e = run(&fx, &request(Preset::MkvFfv1, &out)).unwrap_err();
    assert!(matches!(e, RenderError::InvalidRequest(_)), "{e:?}");
    assert!(!out.exists());
}

#[test]
fn bad_requests_are_typed() {
    let fx = rich();
    let out = fx.root().join("x.mkv");
    let mut r = request(Preset::MkvFfv1, &out);
    r.range = Some(at(5)..at(5));
    assert!(matches!(run(&fx, &r), Err(RenderError::InvalidRequest(_))));
    r.range = Some(Ticks(-1)..at(5));
    assert!(matches!(run(&fx, &r), Err(RenderError::InvalidRequest(_))));
    r.range = None;
    r.resolution = Some((0, 10));
    assert!(matches!(run(&fx, &r), Err(RenderError::InvalidRequest(_))));
    r.resolution = None;
    r.loudness_target = Some(5.0);
    assert!(matches!(run(&fx, &r), Err(RenderError::InvalidRequest(_))));
    assert!(!out.exists());
}

/// An export is never written over the project it reads from.
#[test]
fn the_project_itself_is_not_an_export_target() {
    let fx = rich();
    let media = fx.root().join(&fx.project.assets[0].path);
    let before = std::fs::read(&media).unwrap();
    std::fs::create_dir_all(fx.root().join("media")).unwrap();
    for out in [
        media.clone(),
        fx.root().join("media/new.mkv"),
        fx.root().join("project.json"),
        fx.root().join("sub/../project.json"),
    ] {
        std::fs::create_dir_all(fx.root().join("sub")).unwrap();
        let r = request(Preset::MkvFfv1, &out);
        assert!(
            matches!(run(&fx, &r), Err(RenderError::InvalidRequest(_))),
            "{out:?} was accepted"
        );
    }
    assert_eq!(std::fs::read(&media).unwrap(), before);
}

#[test]
fn encoder_setting_errors_surface_and_clean_up() {
    let fx = rich();
    let out = fx.root().join("odd.mp4");
    let mut r = request(Preset::Mp4H264, &out);
    r.resolution = Some((33, 25));
    let e = run(&fx, &r).unwrap_err();
    assert!(matches!(e, RenderError::Export(_)), "{e:?}");
    assert!(!out.exists());
    assert_eq!(
        files_in(fx.root())
            .iter()
            .filter(|f| f.contains(".part"))
            .count(),
        0
    );

    let missing_dir = fx.root().join("no/such/dir/x.mkv");
    assert!(run(&fx, &request(Preset::MkvFfv1, &missing_dir)).is_err());
}

fn with_sound() -> Fixture {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 10);
    fx.main_clip(v, 0, 10, 0);
    let tone = fx.audio_file("tone.wav", &sine(48_000, 2, 48_000, 440.0, 0.5));
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: tone }, 0, 10, 0);
    fx.check();
    fx
}

#[test]
fn video_export_carries_the_mixed_audio() {
    let fx = with_sound();
    let out = fx.root().join("av.mkv");
    let s = run(&fx, &request(Preset::MkvFfv1, &out)).unwrap();
    assert_eq!(s.video_frames, 10);
    let p = probe(&out).unwrap();
    let a = p.audio.expect("an audio stream");
    assert_eq!((a.sample_rate, a.channels), (48_000, 2));
    let secs = p.duration.as_secs_f64();
    assert!((secs - 1.0).abs() < 0.12, "duration {secs}");
    let decoded = AudioDecoder::open(&out)
        .unwrap()
        .decode(Ticks(0)..at(10), 48_000, 2)
        .unwrap();
    let want = fx
        .renderer()
        .audio_mix(&fx.project, Ticks(0)..at(10))
        .unwrap();
    assert_eq!(decoded.frames(), want.frames());
    let err = decoded
        .samples()
        .iter()
        .zip(want.samples())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(err < 1e-3, "FLAC round trip of the mix, max error {err}");
}

#[test]
fn a_silent_project_has_no_audio_stream() {
    let fx = rich();
    let out = fx.root().join("v.mkv");
    run(&fx, &request(Preset::MkvFfv1, &out)).unwrap();
    assert!(probe(&out).unwrap().audio.is_none());
}

#[test]
fn audio_only_exports_match_the_mix() {
    let fx = with_sound();
    for (preset, tolerance) in [(Preset::Wav, 1e-3_f32), (Preset::Flac, 1e-3)] {
        let out = fx.root().join(format!("a.{}", preset.extension()));
        let s = run(&fx, &request(preset, &out)).unwrap();
        assert!(s.audio_samples > 0);
        let p = probe(&out).unwrap();
        assert!(p.video.is_none());
        assert!(
            (p.duration.as_secs_f64() - 1.0).abs() < 0.02,
            "{preset:?} {:?}",
            p.duration
        );
        let got = AudioDecoder::open(&out)
            .unwrap()
            .decode(Ticks(0)..at(10), 48_000, 2)
            .unwrap();
        let want = fx
            .renderer()
            .audio_mix(&fx.project, Ticks(0)..at(10))
            .unwrap();
        let err = got
            .samples()
            .iter()
            .zip(want.samples())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < tolerance, "{preset:?}: {err}");
    }
    for preset in [Preset::Mp3, Preset::M4a, Preset::Ogg] {
        let out = fx.root().join(format!("a.{}", preset.extension()));
        run(&fx, &request(preset, &out)).unwrap();
        let d = probe(&out).unwrap().duration.as_secs_f64();
        assert!((d - 1.0).abs() < 0.15, "{preset:?}: {d}");
    }
}

#[test]
fn auto_duck_audio_export_matches_preview_mix() {
    let rate = 48_000_u32;
    let frames = rate as usize * 2;
    let music = sine(rate, 2, frames, 440.0, 0.3);
    let mut voice_samples = vec![0.0_f32; frames * 2];
    for frame in rate as usize / 4..rate as usize {
        let sample = 0.5 * (std::f32::consts::TAU * 1000.0 * frame as f32 / rate as f32).sin();
        voice_samples[frame * 2] = sample;
        voice_samples[frame * 2 + 1] = sample;
    }
    let voice = Audio::from_interleaved(rate, 2, voice_samples).unwrap();
    let mut fx = Fixture::new();
    let music_asset = fx.audio_file("music.wav", &music);
    let voice_asset = fx.audio_file("voice.wav", &voice);
    let music_track = fx.audio_track();
    let voice_track = fx.audio_track();
    let music_clip = fx.clip(
        music_track,
        ClipKind::Media { asset: music_asset },
        0,
        20,
        0,
    );
    fx.clip(
        voice_track,
        ClipKind::Media { asset: voice_asset },
        0,
        20,
        0,
    );
    fx.clip_mut(music_clip).audio.duck = Some(Duck {
        amount_db: 15.0,
        attack: Ticks(TICKS_PER_SECOND / 100),
        release: Ticks(TICKS_PER_SECOND / 4),
    });
    fx.check();

    let preview = fx
        .renderer()
        .audio_mix(&fx.project, Ticks::ZERO..at(20))
        .unwrap();
    let out = fx.root().join("ducked.wav");
    run(&fx, &request(Preset::Wav, &out)).unwrap();
    let exported = AudioDecoder::open(&out)
        .unwrap()
        .decode(Ticks::ZERO..at(20), rate, 2)
        .unwrap();
    assert_eq!(exported.frames(), preview.frames());
    let max_error = exported
        .samples()
        .iter()
        .zip(preview.samples())
        .map(|(actual, expected)| (actual - expected).abs())
        .fold(0.0_f32, f32::max);
    assert!(max_error < 1e-3, "preview/export max error {max_error}");
}

#[test]
fn audio_export_progress_counts_seconds() {
    let mut fx = Fixture::new();
    let tone = fx.audio_file("t.wav", &sine(48_000, 2, 48_000 * 3 / 2, 330.0, 0.4));
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: tone }, 0, 15, 0);
    let out = fx.root().join("a.wav");
    let seen = RefCell::new(Vec::new());
    export(
        fx.root(),
        &fx.project,
        &request(Preset::Wav, &out),
        &mut |p| seen.borrow_mut().push(p),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(
        seen.into_inner(),
        vec![
            ExportProgress { done: 1, total: 2 },
            ExportProgress { done: 2, total: 2 }
        ]
    );
}

#[test]
fn audio_export_can_be_cancelled() {
    let fx = with_sound();
    let out = fx.root().join("c.wav");
    let token = CancelToken::new();
    token.cancel();
    let e = export(
        fx.root(),
        &fx.project,
        &request(Preset::Wav, &out),
        &mut |_| {},
        &token,
    )
    .unwrap_err();
    assert!(matches!(e, RenderError::Cancelled));
    assert!(!out.exists());
}

#[test]
fn a_loudness_target_normalizes_the_master() {
    let mut fx = Fixture::new();
    let quiet = fx.audio_file("q.wav", &sine(48_000, 2, 48_000 * 3, 997.0, 0.05));
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: quiet }, 0, 30, 0);
    let out = fx.root().join("n.wav");
    let mut req = request(Preset::Wav, &out);
    req.loudness_target = Some(-16.0);
    run(&fx, &req).unwrap();
    let got = AudioDecoder::open(&out)
        .unwrap()
        .decode(Ticks(0)..at(30), 48_000, 2)
        .unwrap();
    let lufs = reframe_audio::loudness::measure(&got)
        .unwrap()
        .integrated_lufs
        .unwrap();
    assert!((lufs + 16.0).abs() < 0.3, "{lufs}");
    let plain_out = fx.root().join("p.wav");
    run(&fx, &request(Preset::Wav, &plain_out)).unwrap();
    let plain = AudioDecoder::open(&plain_out)
        .unwrap()
        .decode(Ticks(0)..at(30), 48_000, 2)
        .unwrap();
    assert!(
        peak(&plain) < 0.06 && (peak(&got) - 0.1585).abs() < 0.01,
        "{} {}",
        peak(&plain),
        peak(&got)
    );
}

#[test]
fn gif_export_samples_frames_and_fits_the_size() {
    let fx = rich();
    let out = fx.root().join("a.gif");
    let s = run(&fx, &request(Preset::Gif, &out)).unwrap();
    assert_eq!(s.video_frames, 8, "10 fps project keeps its rate");
    let img = ImageSource::open(&out).unwrap();
    assert_eq!(img.frame_count(), 8);
    assert!(img.is_animated());
    assert_eq!((img.width(), img.height()), (W, H));
    let want = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert!(psnr(&img.frames()[0].frame, &want) > 20.0);
}

#[test]
fn big_canvases_fit_gif_limits_and_fast_projects_cap_the_rate() {
    let mut fx = Fixture::sized(960, 540);
    fx.project.canvas.frame_rate = reframe_core::time::FrameRate::new(60, 1).unwrap();
    let img = fx.image(
        "i.png",
        &Frame::filled(960, 540, [10, 200, 90, 255]).unwrap(),
    );
    let c = fx.project.alloc_id();
    fx.project
        .timeline
        .main
        .clips
        .push(reframe_core::Clip::media(
            c,
            img,
            Ticks(0),
            Ticks(705_600_000 / 5),
            Ticks(0),
        ));
    let out = fx.root().join("big.gif");
    let s = run(&fx, &request(Preset::Gif, &out)).unwrap();
    assert_eq!(s.video_frames, 3, "0.2 s at 15 fps");
    let g = ImageSource::open(&out).unwrap();
    assert_eq!((g.width(), g.height()), (480, 270));
    let mut r = request(Preset::Gif, fx.root().join("sized.gif").as_path());
    r.resolution = Some((100, 60));
    run(&fx, &r).unwrap();
    let g = ImageSource::open(fx.root().join("sized.gif")).unwrap();
    assert_eq!((g.width(), g.height()), (100, 60));
    if let ExportKind::Gif(mut gif) = r.kind {
        gif.frame_rate = Some(reframe_core::time::FrameRate::new(10, 1).unwrap());
        gif.dither = false;
        r.kind = ExportKind::Gif(gif);
    }
    r.output = fx.root().join("rate.gif");
    assert_eq!(run(&fx, &r).unwrap().video_frames, 2);
}

#[test]
fn gif_export_cancels_cleanly() {
    let fx = rich();
    let out = fx.root().join("c.gif");
    let token = CancelToken::new();
    let t2 = token.clone();
    let e = export(
        fx.root(),
        &fx.project,
        &request(Preset::Gif, &out),
        &mut |p| {
            if p.done == 2 {
                t2.cancel();
            }
        },
        &token,
    )
    .unwrap_err();
    assert!(matches!(e, RenderError::Cancelled));
    assert!(!out.exists());
    assert_eq!(
        files_in(fx.root())
            .iter()
            .filter(|f| f.contains(".part"))
            .count(),
        0
    );
}

#[test]
fn other_codecs_and_containers_export() {
    let fx = rich();
    for preset in [Preset::WebmVp9, Preset::WebmAv1] {
        let out = fx.root().join(format!("v.{}", preset.extension()));
        let s = run(&fx, &request(preset, &out)).unwrap();
        assert_eq!(s.video_frames, 8, "{preset:?}");
        let mut dec = open(&out);
        let got = dec.frame_at(at(4)).unwrap();
        let want = fx.renderer().render_frame(&fx.project, at(4)).unwrap();
        assert!(psnr(&got, &want) > 24.0, "{preset:?}");
    }
}

#[test]
fn the_background_and_title_make_it_into_the_file() {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(40, 80, 120, 255));
    let img = fx.image("i.png", &Frame::filled(8, 8, [255, 255, 255, 255]).unwrap());
    let t = fx.overlay_track();
    fx.clip(t, ClipKind::Sticker { asset: img }, 0, 3, 0);
    let out = fx.root().join("t.mkv");
    let mut r = request(Preset::MkvFfv1, &out);
    r.title = Some("My cut".to_owned());
    run(&fx, &r).unwrap();
    let f = open(&out).frame_at(at(1)).unwrap();
    assert_px(&f, 2, 2, [40, 80, 120, 255], 0, "background");
    assert_px(&f, 32, 24, [255, 255, 255, 255], 0, "sticker");
}

#[test]
fn audio_only_export_cancels_midway_and_cleans_up() {
    let mut fx = Fixture::new();
    let tone = fx.audio_file("t.wav", &sine(48_000, 2, 48_000 * 3, 330.0, 0.4));
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: tone }, 0, 30, 0);
    let out = fx.root().join("c.wav");
    let token = CancelToken::new();
    let t2 = token.clone();
    let e = export(
        fx.root(),
        &fx.project,
        &request(Preset::Wav, &out),
        &mut |p| {
            if p.done == 1 {
                t2.cancel();
            }
        },
        &token,
    )
    .unwrap_err();
    assert!(matches!(e, RenderError::Cancelled), "{e:?}");
    assert!(!out.exists());
    assert_eq!(
        files_in(fx.root())
            .iter()
            .filter(|f| f.contains(".part"))
            .count(),
        0
    );
}

#[test]
fn normalizing_silence_leaves_it_silent() {
    let mut fx = Fixture::new();
    let quiet = fx.audio_file("s.wav", &Audio::silence(48_000, 2, 48_000).unwrap());
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: quiet }, 0, 10, 0);
    let out = fx.root().join("s.wav.out.wav");
    let mut req = request(Preset::Wav, &out);
    req.loudness_target = Some(-16.0);
    run(&fx, &req).unwrap();
    let got = AudioDecoder::open(&out)
        .unwrap()
        .decode(Ticks(0)..at(10), 48_000, 2)
        .unwrap();
    assert_eq!(peak(&got), 0.0);
}

#[test]
fn a_range_past_the_end_is_clamped_to_the_timeline() {
    let fx = rich();
    let out = fx.root().join("clamped.mkv");
    let mut req = request(Preset::MkvFfv1, &out);
    req.range = Some(at(6)..at(10_000));
    assert_eq!(run(&fx, &req).unwrap().video_frames, 2);
    req.range = Some(at(8)..at(10_000));
    assert!(matches!(
        run(&fx, &req),
        Err(RenderError::InvalidRequest(_))
    ));
}

/// A black-and-white checkerboard with an 8-pixel cell: plenty of hard edges for the
/// upscaler's sharpening to steepen.
fn checkerboard(w: u32, h: u32) -> Frame {
    let mut frame = Frame::new(w, h).unwrap();
    for y in 0..h {
        for x in 0..w {
            let value = if ((x / 8) + (y / 8)) % 2 == 0 {
                40
            } else {
                200
            };
            frame.set_pixel(x, y, [value, value, value, 255]);
        }
    }
    frame
}

#[test]
fn an_upscaled_export_reaches_the_target_size_deterministically() {
    let mut fx = Fixture::new();
    let v = fx.video_with("board.mkv", W, H, 8, |_| checkerboard(W, H));
    fx.main_clip(v, 0, 8, 0);
    fx.check();

    // The classical upscaler: 2x the canvas, lossless container so the decode is exact.
    let out = fx.root().join("up.mkv");
    let mut req = request(Preset::MkvFfv1, &out);
    req.upscale = Some(2.0);
    run(&fx, &req).unwrap();
    let mut dec = open(&out);
    assert_eq!(dec.output_size(), (2 * W, 2 * H));
    let r = fx.renderer();
    for n in 0..8 {
        let got = dec.frame_at(at(n)).unwrap();
        let want = reframe_ai::upscale::upscale_to(
            &r.render_frame(&fx.project, at(n)).unwrap(),
            2 * W,
            2 * H,
            &reframe_ai::upscale::UpscaleConfig::default(),
        )
        .unwrap();
        assert_eq!(max_diff(&want, &got), 0, "upscaled frame {n} differs");
    }
}

#[test]
fn a_cover_picture_is_embedded_or_refused_clearly() {
    let fx = rich();
    let out = fx.root().join("cover.mp4");
    let mut req = request(Preset::Mp4H264, &out);
    req.cover = true;
    req.cover_time = Some(at(3));
    run(&fx, &req).unwrap();
    let probed = probe(&out).unwrap();
    assert!(
        probed
            .streams
            .iter()
            .any(|s| s.kind == StreamKind::Video && s.attached_picture),
        "the cover picture stream is missing"
    );

    // Without the flag there is no attached picture.
    let bare = fx.root().join("bare.mp4");
    run(&fx, &request(Preset::Mp4H264, &bare)).unwrap();
    assert!(
        !probe(&bare)
            .unwrap()
            .streams
            .iter()
            .any(|s| s.attached_picture)
    );

    // Containers without attached pictures refuse, and so do non-video exports.
    for preset in [Preset::WebmVp9, Preset::MovH264] {
        let mut req = request(preset, &fx.root().join("unsupported"));
        req.cover = true;
        let e = run(&fx, &req).unwrap_err();
        assert!(e.to_string().contains("MP4"), "{e:?}");
    }
    let mut req = request(Preset::Gif, &fx.root().join("c.gif"));
    req.cover = true;
    assert!(matches!(
        run(&fx, &req),
        Err(RenderError::InvalidRequest(_))
    ));
}

#[test]
fn rate_control_moves_the_file_size_in_the_requested_direction() {
    // A large noisy canvas keeps the CRF-derived bitrates away from the 100 kbps floor.
    let mut fx = Fixture::sized(640, 480);
    let noise = |_n: u32| {
        let mut frame = Frame::new(640, 480).unwrap();
        let mut state = 0x2545F4914F6CDD1Du64 ^ u64::from(_n);
        for y in 0..480 {
            for x in 0..640 {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let v = (state >> 33) as u8;
                frame.set_pixel(x, y, [v, v.rotate_left(3), 255 - v, 255]);
            }
        }
        frame
    };
    let v = fx.video_with("noise.mkv", 640, 480, 8, noise);
    fx.main_clip(v, 0, 8, 0);
    fx.check();
    let size = |crf: Option<u8>, bitrate: Option<u64>| {
        let out = fx.root().join("r.mp4");
        let mut req = request(Preset::Mp4H264, &out);
        if let ExportKind::Video(video) = &mut req.kind {
            if let Some(crf) = crf {
                video.rate_control = RateControl::Crf(crf);
            }
            if let Some(bps) = bitrate {
                video.rate_control = RateControl::Bitrate(bps);
            }
        }
        run(&fx, &req).unwrap();
        std::fs::metadata(&out).unwrap().len()
    };
    let (high, low) = (size(Some(16), None), size(Some(40), None));
    assert!(
        high > low,
        "higher quality should retain a larger file: crf 16 gave {high} bytes, crf 40 gave {low}"
    );
    let (rich, poor) = (size(None, Some(6_000_000)), size(None, Some(300_000)));
    assert!(
        rich > poor,
        "higher target bitrate should retain a larger file: 6 Mbps gave {rich} bytes, 300 kbps gave {poor}"
    );
}

/// Everything that is drawn differently: layers, a title that stands still, a hidden layer, slow
/// motion, a transition, a photo, captions that come and go.
fn busy() -> Fixture {
    use reframe_core::text::TextContent;
    use reframe_core::visual::Transition;
    let mut fx = rich();
    let v = fx.video("b.mkv", 30);
    let slow = fx.main_clip(v, 8, 12, 2);
    fx.clip_mut(slow).speed.rate = reframe_core::rational::Rational::new(1, 3).unwrap();
    fx.clip_mut(slow).slowmo = true;
    let next = fx.main_clip(v, 20, 10, 5);
    fx.clip_mut(next).transition_in = Some(Transition {
        kind: "dissolve".into(),
        duration: at(4),
        ease: reframe_core::keyframe::Interpolation::Linear,
    });
    let photo = fx.image("photo.png", &marked_frame(W, H, 3));
    fx.main_clip(photo, 30, 12, 0);
    let above = fx.overlay_track();
    // Hides everything under it for a while.
    fx.clip(above, ClipKind::Media { asset: v }, 25, 4, 9);
    let titles = fx.overlay_track();
    let title = ClipKind::Text(Box::new(TextContent::new("Still")));
    fx.clip(titles, title, 3, 36, 0);
    fx.check();
    fx
}

#[test]
fn any_number_of_threads_draws_the_same_frames() {
    let fx = busy();
    let renderer = fx.renderer();
    let expected: Vec<Frame> = (0..42)
        .map(|n| renderer.render_frame(&fx.project, at(n)).unwrap())
        .collect();
    for workers in [1, 2, 3, 8] {
        let out = fx.dir.path().join(format!("w{workers}.mkv"));
        let mut r = request(Preset::MkvFfv1, &out);
        r.workers = Some(workers);
        run(&fx, &r).unwrap();
        let mut video = open(&out);
        for (n, want) in expected.iter().enumerate() {
            let got = video.frame_at(at(n as i64)).unwrap();
            assert!(
                max_diff(&got, want) <= 2,
                "frame {n} with {workers} threads"
            );
        }
    }
}

/// A video that fills the canvas hides what lies under it, so that is not drawn. Nobody can tell:
/// the same clip, made not plain by a constant keyframe, gives the same picture.
#[test]
fn leaving_out_hidden_layers_changes_no_pixel() {
    use reframe_core::property::PropertyPath;
    for (w, h) in [(W, H), (W * 2, H * 2), (W / 2, H / 2), (W, H / 2)] {
        let mut fx = Fixture::new();
        fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(255, 0, 0, 255));
        let below = fx.image("below.png", &Frame::filled(W, H, [0, 255, 0, 255]).unwrap());
        fx.main_clip(below, 0, 4, 0);
        let v = fx.video_with("cover.mkv", w, h, 4, |n| marked_frame(w, h, n));
        let track = fx.overlay_track();
        let cover = fx.clip(track, ClipKind::Media { asset: v }, 0, 4, 0);
        let short = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
        let mut constant = reframe_core::keyframe::KeyframeTrack::default();
        let one = reframe_core::keyframe::KeyValue::Number(1.0);
        let linear = reframe_core::keyframe::Interpolation::Linear;
        let key = reframe_core::keyframe::Keyframe {
            time: Ticks::ZERO,
            value: one,
            interpolation: linear,
        };
        constant.insert(key).unwrap();
        let keyframes = &mut fx.clip_mut(cover).keyframes;
        keyframes.insert(PropertyPath::Opacity, constant);
        fx.check();
        let long = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
        assert_eq!(max_diff(&short, &long), 0, "{w}x{h}");
    }
}

/// A soft red disc over nothing, on a white canvas: where it ends, a dark or white fringe would show.
fn disc() -> (Fixture, reframe_core::Id) {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(255, 255, 255, 255));
    let mut picture = Frame::new(32, 32).unwrap();
    for y in 0..32 {
        for x in 0..32 {
            let far = (f64::from(x) - 15.5).hypot(f64::from(y) - 15.5);
            let alpha = ((14.0 - far) / 6.0).clamp(0.0, 1.0) * 255.0;
            if alpha > 0.0 {
                picture.set_pixel(x, y, [230, 30, 40, alpha as u8]);
            }
        }
    }
    let image = fx.image("disc.png", &picture);
    let behind = fx.image(
        "behind.png",
        &Frame::filled(W, H, [0, 90, 200, 255]).unwrap(),
    );
    fx.main_clip(behind, 0, 6, 0);
    let track = fx.overlay_track();
    let id = fx.clip(track, ClipKind::Media { asset: image }, 1, 4, 0);
    fx.check();
    (fx, id)
}

/// Everything that is seen has the colour of the disc, and as much of it as was drawn.
fn is_the_disc(got: &Frame, drawn: &Frame, far: u8, what: &str) {
    let mut soft = 0;
    for (got, drawn) in got.data().chunks(4).zip(drawn.data().chunks(4)) {
        assert!(
            got[3].abs_diff(drawn[3]) <= far,
            "{what}: {got:?} {drawn:?}"
        );
        if (40..=215).contains(&drawn[3]) {
            soft += 1;
            let near = got
                .iter()
                .zip([230u8, 30, 40])
                .all(|(a, b)| a.abs_diff(b) <= 40);
            assert!(near, "{what}: a fringe {got:?}");
        }
    }
    assert!(soft > 50, "{what}: the edge is soft");
}

#[test]
fn one_clip_without_a_background_comes_back_as_it_was() {
    let (fx, id) = disc();
    let options = RenderOptions {
        no_background: true,
        ..RenderOptions::exact()
    };
    let renderer = Renderer::new(fx.root(), options).unwrap();
    let drawn = renderer.clip_layer(&fx.project, id, at(2)).unwrap();
    for (preset, file, far) in [
        (Preset::MovProRes, "a.mov", 3),
        (Preset::MkvFfv1, "a.mkv", 0),
        (Preset::WebmVp9, "a.webm", 24),
    ] {
        let out = fx.root().join(file);
        let mut wanted = request(preset, &out);
        (wanted.transparent, wanted.only) = (true, Some(id));
        if let ExportKind::Video(video) = &mut wanted.kind {
            video.rate_control = RateControl::Crf(8);
        }
        let summary = run(&fx, &wanted).unwrap();
        assert_eq!(summary.video_frames, 4, "{file}: as long as the clip");
        assert!(probe(&out).unwrap().video.unwrap().has_alpha, "{file}");
        is_the_disc(&open(&out).frame_at(at(1)).unwrap(), &drawn, far, file);
        // And as a clip of the next project, over its background.
        let mut next = Fixture::new();
        next.project.canvas.background = CanvasBackground::Solid(Rgba::new(230, 30, 40, 255));
        std::fs::copy(&out, next.media(file)).unwrap();
        let video = next.asset(reframe_core::AssetKind::Video, file);
        next.main_clip(video, 0, 4, 0);
        let shown = next.renderer().render_frame(&next.project, at(1)).unwrap();
        let mut pixels = shown.data().chunks(4);
        let red = |p: &[u8]| {
            p.iter()
                .zip([230u8, 30, 40])
                .all(|(a, b)| a.abs_diff(b) <= 14)
        };
        assert!(pixels.all(red), "{file}: something dark at the edge");
    }
    let folder = fx.root().join("pictures");
    std::fs::create_dir(&folder).unwrap();
    let mut wanted = request(Preset::Pngs, &folder.join("disc.png"));
    (wanted.transparent, wanted.only) = (true, Some(id));
    let summary = run(&fx, &wanted).unwrap();
    assert_eq!(summary.path, folder.join("disc"));
    let names = [
        "disc-00001.png",
        "disc-00002.png",
        "disc-00003.png",
        "disc-00004.png",
    ];
    assert_eq!(files_in(&summary.path), names);
    let first = ImageSource::open(summary.path.join(names[0])).unwrap();
    is_the_disc(first.frame_at(Ticks::ZERO), &drawn, 0, "png");
    assert_eq!(run(&fx, &wanted).unwrap().path, folder.join("disc-2"));

    let out = folder.join("disc.webp");
    wanted = request(Preset::Webp, &out);
    (wanted.transparent, wanted.only) = (true, Some(id));
    run(&fx, &wanted).unwrap();
    let webp = ImageSource::open(&out).unwrap();
    assert_eq!(
        webp.frame_count(),
        1,
        "a picture that stands still is written once"
    );
    assert_eq!(webp.duration().as_secs_f64(), 0.4);
    is_the_disc(webp.frame_at(Ticks::ZERO), &drawn, 0, "webp");
}

#[test]
fn a_transparent_export_that_does_not_end_leaves_nothing() {
    let (fx, id) = disc();
    let folder = fx.root().join("out");
    std::fs::create_dir(&folder).unwrap();
    for (preset, file) in [
        (Preset::MovProRes, "a.mov"),
        (Preset::Pngs, "a.png"),
        (Preset::Webp, "a.webp"),
        (Preset::Gif, "a.gif"),
    ] {
        let mut wanted = request(preset, &folder.join(file));
        wanted.transparent = true;
        let token = CancelToken::new();
        let stop = &mut |p: ExportProgress| {
            if p.done == 2 {
                token.cancel();
            }
        };
        let ended = export(fx.root(), &fx.project, &wanted, stop, &token);
        assert!(
            matches!(ended, Err(RenderError::Cancelled)),
            "{file}: {ended:?}"
        );
        assert_eq!(files_in(&folder), Vec::<String>::new(), "{file}");
    }
    let mut wanted = request(Preset::Mp4H264, &folder.join("a.mp4"));
    wanted.transparent = true;
    let refused = run(&fx, &wanted).unwrap_err().to_string();
    assert!(refused.contains("ProRes 4444"), "{refused}");
    wanted = request(Preset::Pngs, &folder.join("a"));
    wanted.only = Some(reframe_core::Id(id.0 + 1000));
    assert!(matches!(run(&fx, &wanted), Err(RenderError::NoSuchClip(_))));
    assert_eq!(files_in(&folder), Vec::<String>::new());
}
