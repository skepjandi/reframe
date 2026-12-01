//! `reframe render` and `reframe export` end to end on a generated project.
#![cfg(feature = "render")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_core::{FrameRate, Project, Ticks};
use reframe_frame::Frame;
use reframe_media::{Container, Encoder, ExportSettings, HwPolicy, StreamKind, VideoCodec, probe};
use reframe_render::{RenderOptions, Renderer};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FRAME: u64 = 70_560_000; // one frame at 10 fps, in ticks

fn reframe(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_reframe"))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn write_png(path: &Path, w: u32, h: u32, rgba: [u8; 4]) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    let data: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
    writer.write_image_data(&data).unwrap();
}

fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

fn write_wav(path: &Path, seconds: u32) {
    let rate = 48_000u32;
    let frames = rate * seconds;
    let mut data = Vec::new();
    for i in 0..frames {
        let v =
            ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5 * 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap();
}
fn write_click_wav(path: &Path) {
    let rate = 16_000u32;
    let frames = rate * 4;
    let mut data = Vec::new();
    for i in 0..frames {
        let phase = (i % (rate / 2)) as f32 / rate as f32;
        let v = if phase < 0.025 {
            ((phase * 1_000.0 * std::f32::consts::TAU).sin()
                * (-phase * 80.0).exp()
                * 0.9
                * 32767.0) as i16
        } else {
            0
        };
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap();
}

fn write_flicker_video(path: &Path) {
    let mut settings = ExportSettings::new(
        64,
        48,
        FrameRate::new(10, 1).unwrap(),
        VideoCodec::Ffv1,
        Container::Mkv,
    );
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(path, &settings).unwrap();
    for index in 0..20 {
        let level = if index % 2 == 0 { 60 } else { 180 };
        let frame = Frame::filled(64, 48, [level, level, level, 255]).unwrap();
        encoder.push_video(&frame, index).unwrap();
    }
    encoder.finish().unwrap();
}

fn rendered_luma(folder: &Path, start: i64, count: usize) -> Vec<f64> {
    let json = std::fs::read_to_string(folder.join("project.json")).unwrap();
    let project = Project::from_json(&json).unwrap();
    let renderer = Renderer::new(folder, RenderOptions::exact()).unwrap();
    (0..count)
        .map(|i| {
            let time = Ticks(start + i as i64 * FRAME as i64);
            let frame = renderer.render_frame(&project, time).unwrap();
            frame
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| {
                    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
                })
                .sum::<f64>()
                / f64::from(frame.width() * frame.height())
        })
        .collect()
}

fn variance(values: &[f64]) -> f64 {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64
}

#[test]
fn smart_deflicker_improves_rendered_luma_stability() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let video = tmp.path().join("flicker.mkv");
    write_flicker_video(&video);
    let f = folder.to_str().unwrap();
    let imported = reframe(&["import", f, video.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", text(&imported.stderr));
    let asset_id = text(&imported.stdout)
        .split_whitespace()
        .last()
        .unwrap()
        .to_owned();
    let ops = tmp.path().join("clip.json");
    std::fs::write(
        &ops,
        format!(
            r#"[{{"op":"add_clip","track":1,"kind":{{"type":"media","asset":{asset_id}}},"start":{},"duration":{}}}]"#,
            8 * FRAME,
            20 * FRAME
        ),
    )
    .unwrap();
    let added = reframe(&["ops", "apply", f, ops.to_str().unwrap()]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let json = std::fs::read_to_string(folder.join("project.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let clips = value["timeline"]["main"]["clips"].as_array().unwrap();
    let clip_id = clips.last().unwrap()["id"].as_u64().unwrap().to_string();

    let before = rendered_luma(&folder, (8 * FRAME) as i64, 20);
    let result = reframe(&["smart", f, "deflicker", &clip_id]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let json = std::fs::read_to_string(folder.join("project.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let clips = value["timeline"]["main"]["clips"].as_array().unwrap();
    assert_eq!(
        clips.last().unwrap()["deflicker"]["gains"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    let after = rendered_luma(&folder, (8 * FRAME) as i64, 20);
    assert!(
        variance(&after) < variance(&before) * 0.5,
        "before={}, after={}",
        variance(&before),
        variance(&after)
    );
    let stabilized = reframe(&["smart", f, "stabilize", &clip_id]);
    assert!(stabilized.status.success(), "{}", text(&stabilized.stderr));
    let reframed = reframe(&["smart", f, "reframe", &clip_id, "--aspect", "1"]);
    assert!(reframed.status.success(), "{}", text(&reframed.stderr));
    let slowed = reframe(&["smart", f, "slowmo", &clip_id]);
    assert!(slowed.status.success(), "{}", text(&slowed.stderr));
    let matched = reframe(&["smart", f, "colormatch", &clip_id, &asset_id]);
    assert!(matched.status.success(), "{}", text(&matched.stderr));
    let cut = reframe(&["smart", f, "autocut", &asset_id]);
    assert!(cut.status.success(), "{}", text(&cut.stderr));
}

/// A 64x48 10 fps project with one 8-frame still (asset 2) and a 1 s tone on an audio
/// track.
fn project(tmp: &tempfile::TempDir, with_audio: bool) -> PathBuf {
    let folder = tmp.path().join("p");
    let f = folder.to_str().unwrap();
    assert!(
        reframe(&["new", f, "--size", "64x48", "--fps", "10"])
            .status
            .success()
    );
    let png = tmp.path().join("red.png");
    write_png(&png, 64, 48, [200, 30, 40, 255]);
    assert!(
        reframe(&["import", f, png.to_str().unwrap()])
            .status
            .success()
    );
    let mut ops = format!(
        r#"[{{"op":"add_clip","track":1,"kind":{{"type":"media","asset":2}},"start":0,"duration":{}}}"#,
        8 * FRAME
    );
    if with_audio {
        let wav = tmp.path().join("tone.wav");
        write_wav(&wav, 1);
        let imported = reframe(&["import", f, wav.to_str().unwrap()]);
        assert!(imported.status.success(), "{}", text(&imported.stderr));
        ops.push_str(&format!(
            r#",{{"op":"add_track","kind":"audio"}},{{"op":"add_clip","track":5,"kind":{{"type":"media","asset":3}},"start":0,"duration":{}}}"#,
            10 * FRAME
        ));
    }
    ops.push(']');
    let ops_file = tmp.path().join("ops.json");
    std::fs::write(&ops_file, ops).unwrap();
    let applied = reframe(&["ops", "apply", f, ops_file.to_str().unwrap()]);
    assert!(applied.status.success(), "{}", text(&applied.stderr));
    folder
}

#[test]
fn render_writes_the_frame_as_png() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let out = tmp.path().join("f.png");
    for time in ["0", "0.3", "0.3s", "3f"] {
        let r = reframe(&[
            "render",
            folder.to_str().unwrap(),
            "--time",
            time,
            "--out",
            out.to_str().unwrap(),
        ]);
        assert!(r.status.success(), "{time}: {}", text(&r.stderr));
        let (w, h, data) = read_png(&out);
        assert_eq!((w, h), (64, 48));
        assert_eq!(&data[..4], &[200, 30, 40, 255], "{time}");
        assert!(text(&r.stdout).contains("64x48"));
    }
    assert!(!tmp.path().join("f.png.part").exists());
}

#[test]
fn render_after_the_end_shows_the_background_and_scale_shrinks() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let out = tmp.path().join("f.png");
    let late = reframe(&[
        "render",
        folder.to_str().unwrap(),
        "--time",
        "5",
        "--out",
        out.to_str().unwrap(),
        "--scale",
        "0.5",
    ]);
    assert!(late.status.success(), "{}", text(&late.stderr));
    let (w, h, data) = read_png(&out);
    assert_eq!((w, h), (32, 24));
    assert_eq!(&data[..4], &[0, 0, 0, 255]);
}

#[test]
fn render_errors_exit_with_code_2() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let f = folder.to_str().unwrap();
    let out = tmp.path().join("f.png");
    let o = out.to_str().unwrap();
    for args in [
        vec!["render", f, "--time", "abc", "--out", o],
        vec!["render", f, "--time", "-1", "--out", o],
        vec!["render", f, "--time", "0", "--out", o, "--scale", "9"],
        vec!["render", "/no/such/folder", "--time", "0", "--out", o],
        vec!["render", f, "--time", "0", "--out", "/no/such/dir/x.png"],
        vec!["render", f, "--out", o],
    ] {
        let r = reframe(&args);
        assert_eq!(r.status.code(), Some(2), "{args:?}: {}", text(&r.stderr));
        assert!(!text(&r.stderr).is_empty());
    }
    assert!(!out.exists());

    std::fs::remove_file(folder.join("media").join("red.png")).unwrap();
    let r = reframe(&["render", f, "--time", "0", "--out", o]);
    assert_eq!(r.status.code(), Some(2));
    let msg = text(&r.stderr);
    assert!(msg.contains("asset 2") && msg.contains("red.png"), "{msg}");
}

#[test]
fn export_picks_the_format_from_the_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let f = folder.to_str().unwrap();
    for (name, magic_at, magic) in [
        ("a.mp4", 4usize, &b"ftyp"[..]),
        ("a.mkv", 0, &[0x1A, 0x45, 0xDF, 0xA3][..]),
        ("a.gif", 0, &b"GIF89a"[..]),
    ] {
        let out = tmp.path().join(name);
        let r = reframe(&["export", f, "--out", out.to_str().unwrap(), "--software"]);
        assert!(r.status.success(), "{name}: {}", text(&r.stderr));
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[magic_at..magic_at + magic.len()], magic, "{name}");
        assert!(text(&r.stdout).contains("exported"), "{}", text(&r.stdout));
        assert!(text(&r.stdout).contains("8 frames"), "{}", text(&r.stdout));
    }
    assert!(!tmp.path().join("a.mp4.part").exists());
}

#[test]
fn export_options_shape_the_output() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let f = folder.to_str().unwrap();
    let out = tmp.path().join("small.gif");
    let r = reframe(&[
        "export",
        f,
        "--out",
        out.to_str().unwrap(),
        "--size",
        "32x24",
        "--fps",
        "5",
        "--start",
        "0.2",
        "--end",
        "0.6",
        "--progress",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 32);
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 24);
    assert!(
        text(&r.stdout).contains("2 frames"),
        "0.4 s at 5 fps: {}",
        text(&r.stdout)
    );
    assert!(
        text(&r.stderr).contains("export 100%"),
        "{}",
        text(&r.stderr)
    );

    let framed = tmp.path().join("framed.gif");
    let r = reframe(&[
        "export",
        f,
        "--out",
        framed.to_str().unwrap(),
        "--start",
        "2f",
        "--end",
        "5f",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    assert!(text(&r.stdout).contains("3 frames"), "{}", text(&r.stdout));
}

#[test]
fn export_audio_formats_and_loudness() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, true);
    let f = folder.to_str().unwrap();
    let wav = tmp.path().join("a.wav");
    let r = reframe(&[
        "export",
        f,
        "--out",
        wav.to_str().unwrap(),
        "--loudness",
        "-16",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    let bytes = std::fs::read(&wav).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert!(
        bytes.len() > 48_000 * 4 - 1_000,
        "one second of stereo 16-bit audio"
    );
    let video = tmp.path().join("av.mp4");
    let r = reframe(&[
        "export",
        f,
        "--out",
        video.to_str().unwrap(),
        "--preset",
        "mp4-h264",
        "--software",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    assert!(text(&r.stdout).contains("audio samples"));
}

#[test]
fn export_errors_exit_with_code_2_and_leave_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let f = folder.to_str().unwrap();
    let out = tmp.path().join("x.mp4");
    let o = out.to_str().unwrap();
    for args in [
        vec!["export", f, "--out", o, "--preset", "nope"],
        vec!["export", f, "--out", o, "--size", "33x25", "--software"],
        vec!["export", f, "--out", o, "--loudness", "7"],
        vec![
            "export",
            f,
            "--out",
            tmp.path().join("x.unknown").to_str().unwrap(),
        ],
        vec!["export", f, "--out", o, "--start", "5", "--end", "1"],
        vec!["export", "/no/such/folder", "--out", o],
    ] {
        let r = reframe(&args);
        assert_eq!(r.status.code(), Some(2), "{args:?}: {}", text(&r.stderr));
    }
    assert!(!out.exists());
    assert!(
        std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains(".part"))
    );

    std::fs::remove_file(folder.join("media").join("red.png")).unwrap();
    let r = reframe(&["export", f, "--out", o, "--software"]);
    assert_eq!(r.status.code(), Some(2));
    assert!(text(&r.stderr).contains("asset 2"), "{}", text(&r.stderr));
    assert!(!out.exists());
}

#[test]
fn an_empty_project_cannot_be_exported_but_renders_the_background() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("e");
    let f = folder.to_str().unwrap();
    assert!(
        reframe(&["new", f, "--size", "64x48", "--fps", "10"])
            .status
            .success()
    );
    let r = reframe(&[
        "export",
        f,
        "--out",
        tmp.path().join("e.mp4").to_str().unwrap(),
    ]);
    assert_eq!(r.status.code(), Some(2));
    assert!(text(&r.stderr).contains("empty"), "{}", text(&r.stderr));
    let png = tmp.path().join("e.png");
    assert!(
        reframe(&["render", f, "--time", "0", "--out", png.to_str().unwrap()])
            .status
            .success()
    );
}

#[test]
fn smart_beats_add_markers_from_generated_click_track() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let click = tmp.path().join("clicks.wav");
    write_click_wav(&click);
    let f = folder.to_str().unwrap();
    let imported = reframe(&["import", f, click.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", text(&imported.stderr));
    let asset_id = text(&imported.stdout)
        .split_whitespace()
        .last()
        .unwrap()
        .to_owned();

    let result = reframe(&["smart", f, "beats", &asset_id]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("beats:"));
    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("project.json")).unwrap()).unwrap();
    let markers = value["markers"].as_array().unwrap();
    assert!(markers.len() >= 4, "{markers:?}");
    let times: Vec<_> = markers.iter().filter_map(|m| m["time"].as_i64()).collect();
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn smart_rejects_bad_parameters_unknown_clips_and_missing_media() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let f = folder.to_str().unwrap();
    let invalid = reframe(&["smart", f, "silence", "2", "--min-seconds", "NaN"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(text(&invalid.stderr).contains("finite and non-negative"));

    let unknown = reframe(&["smart", f, "stabilize", "999"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(text(&unknown.stderr).contains("unknown clip 999"));

    let click = tmp.path().join("missing.wav");
    write_click_wav(&click);
    let imported = reframe(&["import", f, click.to_str().unwrap()]);
    assert!(imported.status.success());
    let asset_id = text(&imported.stdout)
        .split_whitespace()
        .last()
        .unwrap()
        .to_owned();
    std::fs::remove_file(folder.join("media").join("missing.wav")).unwrap();
    let missing = reframe(&["smart", f, "beats", &asset_id]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(text(&missing.stderr).contains("missing media"));
}

#[test]
fn render_rejects_oversized_projects_and_half_open_ranges_export() {
    let tmp = tempfile::tempdir().unwrap();
    // Over the format's size limit: refused before the file is read.
    let huge = tmp.path().join("huge");
    std::fs::create_dir_all(&huge).unwrap();
    std::fs::File::create(huge.join("project.json"))
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    let out = reframe(&[
        "render",
        huge.to_str().unwrap(),
        "--time",
        "0",
        "--out",
        tmp.path().join("never.png").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).contains("file is too large"),
        "{}",
        text(&out.stderr)
    );

    // A start without an end runs to the end of the timeline; an end without a
    // start runs from zero.
    let folder = project(&tmp, true);
    let f = folder.to_str().unwrap();
    let full = tmp.path().join("full.wav");
    assert!(
        reframe(&["export", f, "--out", full.to_str().unwrap()])
            .status
            .success()
    );
    let full_len = std::fs::metadata(&full).unwrap().len();
    for (flag, value) in [("--start", "4f"), ("--end", "4f")] {
        let out = tmp
            .path()
            .join(format!("{}.wav", flag.trim_start_matches('-')));
        assert!(
            reframe(&["export", f, "--out", out.to_str().unwrap(), flag, value])
                .status
                .success(),
            "{}",
            flag
        );
        let len = std::fs::metadata(&out).unwrap().len();
        assert!(
            len < full_len && len > 44,
            "{flag} export wrote {len} bytes against {full_len}"
        );
    }
}

/// A deterministic-noise video: content whose coded size follows the encoder's bit budget.
fn write_noise_video(path: &Path, w: u32, h: u32, frames: u32) {
    let mut settings = ExportSettings::new(
        w,
        h,
        FrameRate::new(10, 1).unwrap(),
        VideoCodec::Ffv1,
        Container::Mkv,
    );
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(path, &settings).unwrap();
    let mut state = 0x2545F4914F6CDD1Du64;
    for index in 0..frames {
        let mut frame = Frame::new(w, h).unwrap();
        for y in 0..h {
            for x in 0..w {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let v = (state >> 33) as u8;
                frame.set_pixel(x, y, [v, v.rotate_left(3), 255 - v, 255]);
            }
        }
        encoder.push_video(&frame, i64::from(index)).unwrap();
    }
    encoder.finish().unwrap();
}

#[test]
fn export_upscale_and_cover_flags_reach_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project(&tmp, false);
    let f = folder.to_str().unwrap();

    // The classical upscaler doubles the 64x48 canvas.
    let up = tmp.path().join("up.mp4");
    let r = reframe(&[
        "export",
        f,
        "--out",
        up.to_str().unwrap(),
        "--software",
        "--upscale",
        "2",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    let video = probe(&up).unwrap().video.unwrap();
    assert_eq!((video.width, video.height), (128, 96));

    // The cover picture is the frame at the given time, embedded as an attached picture.
    let cov = tmp.path().join("cov.mp4");
    let r = reframe(&[
        "export",
        f,
        "--out",
        cov.to_str().unwrap(),
        "--preset",
        "mp4-h264",
        "--software",
        "--cover",
        "--cover-at",
        "3f",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    assert!(
        probe(&cov)
            .unwrap()
            .streams
            .iter()
            .any(|s| s.kind == StreamKind::Video && s.attached_picture),
        "the cover picture stream is missing"
    );

    let mov = tmp.path().join("mov.mov");
    let r = reframe(&[
        "export",
        f,
        "--out",
        mov.to_str().unwrap(),
        "--preset",
        "mov-h264",
        "--software",
        "--cover",
    ]);
    assert_eq!(r.status.code(), Some(2));
    assert!(text(&r.stderr).contains("only supported in MP4"));

    // Containers and combinations that cannot honour the flags refuse clearly.
    let webm = tmp.path().join("c.webm");
    let r = reframe(&[
        "export",
        f,
        "--out",
        webm.to_str().unwrap(),
        "--software",
        "--cover",
    ]);
    assert_eq!(r.status.code(), Some(2));
    assert!(
        text(&r.stderr).contains("only supported in MP4"),
        "{}",
        text(&r.stderr)
    );
    let mp4 = tmp.path().join("x.mp4");
    let wav = tmp.path().join("x.wav");
    let gif = tmp.path().join("x.gif");
    for args in [
        vec![
            "export",
            f,
            "--out",
            mp4.to_str().unwrap(),
            "--crf",
            "18",
            "--bitrate",
            "500000",
        ],
        vec![
            "export",
            f,
            "--out",
            mp4.to_str().unwrap(),
            "--upscale",
            "9",
        ],
        vec!["export", f, "--out", wav.to_str().unwrap(), "--crf", "18"],
        vec!["export", f, "--out", gif.to_str().unwrap(), "--cover"],
    ] {
        let r = reframe(&args);
        assert_eq!(r.status.code(), Some(2), "{args:?}: {}", text(&r.stderr));
    }
    assert!(!mp4.exists() && !wav.exists() && !gif.exists());
}

#[test]
fn export_bitrate_flag_moves_the_file_size() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("p");
    let f = folder.to_str().unwrap();
    assert!(
        reframe(&["new", f, "--size", "320x240", "--fps", "10"])
            .status
            .success()
    );
    let video = tmp.path().join("noise.mkv");
    write_noise_video(&video, 320, 240, 20);
    let imported = reframe(&["import", f, video.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", text(&imported.stderr));
    let imported_stdout = text(&imported.stdout);
    let asset_id = imported_stdout.split_whitespace().last().unwrap();
    let ops = tmp.path().join("ops.json");
    std::fs::write(
        &ops,
        format!(
            r#"[{{"op":"add_clip","track":1,"kind":{{"type":"media","asset":{asset_id}}},"start":0,"duration":{}}}]"#,
            20 * FRAME
        ),
    )
    .unwrap();
    assert!(
        reframe(&["ops", "apply", f, ops.to_str().unwrap()])
            .status
            .success()
    );

    let export = |name: &str, bitrate: &str| {
        let out = tmp.path().join(name);
        let r = reframe(&[
            "export",
            f,
            "--out",
            out.to_str().unwrap(),
            "--software",
            "--bitrate",
            bitrate,
        ]);
        assert!(r.status.success(), "{}", text(&r.stderr));
        std::fs::metadata(&out).unwrap().len()
    };
    let (rich, poor) = (export("rich.mp4", "3000000"), export("poor.mp4", "300000"));
    assert!(
        rich > poor,
        "higher target bitrate should retain a larger file: 3 Mbps wrote {rich} bytes, 300 kbps wrote {poor}"
    );
}
