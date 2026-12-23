//! `reframe smart` end to end: media generated with the `reframe-media` encoder, known analytic
//! answers, hostile input, and every change undone through the operations layer.

#![cfg(feature = "render")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_ai::stabilize::gaussian_smooth;
use reframe_core::{
    FrameRate, Operation, Project, Ticks, store::ProjectStore, visual::Adjustments,
};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioFileSettings, AudioFormat, Container, Encoder, ExportSettings, HwPolicy, VideoCodec,
};
use reframe_render::{RenderOptions, Renderer};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

/// Ticks per second; one frame at 10 fps.
const TICK: i64 = 705_600_000;
const FRAME: i64 = 70_560_000;

fn reframe(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_reframe"))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs the CLI expecting success and returns stdout.
fn ok(args: &[&str]) -> String {
    let out = reframe(args);
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

/// Runs the CLI expecting failure: exit code 2 and a non-empty typed message.
fn fails(args: &[&str]) -> String {
    let out = reframe(args);
    assert_eq!(out.status.code(), Some(2), "args: {args:?}");
    let message = text(&out.stderr);
    assert!(
        !message.is_empty() && message.starts_with("reframe: "),
        "{message}"
    );
    message
}

// ---- project scaffolding ----------------------------------------------------

fn new_project(tmp: &TempDir, name: &str, width: u32, height: u32) -> PathBuf {
    let folder = tmp.path().join(name);
    assert!(
        reframe(&[
            "new",
            folder.to_str().unwrap(),
            "--size",
            &format!("{width}x{height}"),
            "--fps",
            "10"
        ])
        .status
        .success()
    );
    folder
}

fn import(folder: &Path, file: &Path) -> u64 {
    let out = reframe(&["import", folder.to_str().unwrap(), file.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
        .split_whitespace()
        .next_back()
        .unwrap()
        .parse()
        .unwrap()
}

fn add_media_clip(folder: &Path, asset: u64, start: i64, duration: i64, extra: Value) -> u64 {
    let mut op = json!({"op":"add_clip","track":1,
        "kind":{"type":"media","asset":asset},"start":start,"duration":duration});
    if let Some(map) = op.as_object_mut() {
        for (key, value) in extra.as_object().into_iter().flatten() {
            map.insert(key.clone(), value.clone());
        }
    }
    let ops = json!([op]);
    let file = folder.with_file_name("clip-ops.json");
    std::fs::write(&file, ops.to_string()).unwrap();
    let out = reframe(&[
        "ops",
        "apply",
        folder.to_str().unwrap(),
        file.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let project = project_value(folder);
    project["timeline"]["main"]["clips"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["id"]
        .as_u64()
        .unwrap()
}

/// Puts a sound on a new audio track, from `trim` of the file on, and returns the clip.
fn add_sound_clip(folder: &Path, asset: u64, start: i64, duration: i64, trim: i64) -> u64 {
    let track = project_value(folder)["next_id"].as_u64().unwrap();
    let ops = json!([{"op":"add_track","kind":"audio"},
        {"op":"add_clip","track":track,"kind":{"type":"media","asset":asset},
         "start":start,"duration":duration,"trim_in":trim}]);
    let file = folder.with_file_name("sound-ops.json");
    std::fs::write(&file, ops.to_string()).unwrap();
    let folder_name = folder.to_str().unwrap();
    ok(&["ops", "apply", folder_name, file.to_str().unwrap()]);
    let project = project_value(folder);
    let tracks = project["timeline"]["audio"].as_array().unwrap();
    tracks.last().unwrap()["clips"][0]["id"].as_u64().unwrap()
}

fn add_text_clip(folder: &Path, start: i64, duration: i64, position_x: f64) -> u64 {
    let track_ops = folder.with_file_name("tracking-track.json");
    std::fs::write(
        &track_ops,
        json!([{"op":"add_track","kind":"overlay"}]).to_string(),
    )
    .unwrap();
    let out = reframe(&[
        "ops",
        "apply",
        folder.to_str().unwrap(),
        track_ops.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let overlay_track = project_value(folder)["timeline"]["overlay"][0]["id"]
        .as_u64()
        .unwrap();
    let text_ops = folder.with_file_name("tracking-text.json");
    std::fs::write(
        &text_ops,
        json!([{"op":"add_text","track":overlay_track,
            "content":{"text":"X","size":10},"start":start,"duration":duration}])
        .to_string(),
    )
    .unwrap();
    let out = reframe(&[
        "ops",
        "apply",
        folder.to_str().unwrap(),
        text_ops.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let id = project_value(folder)["timeline"]["overlay"][0]["clips"][0]["id"]
        .as_u64()
        .unwrap();
    let transform_ops = folder.with_file_name("tracking-transform.json");
    std::fs::write(
        &transform_ops,
        json!([{"op":"set_transform","clip":id,
            "transform":{"position_x":position_x}}])
        .to_string(),
    )
    .unwrap();
    let out = reframe(&[
        "ops",
        "apply",
        folder.to_str().unwrap(),
        transform_ops.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    id
}

fn project_value(folder: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(folder.join("project.json")).unwrap()).unwrap()
}

fn project_bytes(folder: &Path) -> Vec<u8> {
    std::fs::read(folder.join("project.json")).unwrap()
}

/// The project JSON without the id counter, which undo leaves alone, and without the facts the session
/// notes about each file. Undo must restore everything else.
fn normalized(folder: &Path) -> String {
    let mut value = project_value(folder);
    value.as_object_mut().unwrap().remove("next_id").unwrap();
    for asset in value["assets"].as_array_mut().unwrap() {
        asset.as_object_mut().unwrap().remove("facts");
    }
    serde_json::to_string(&value).unwrap()
}

/// Undoes a smart command by applying `ops` through the operations layer and requiring the
/// project to return to its pre-command state.
fn undo_via_ops(folder: &Path, ops: Value, before: String) {
    let file = folder.with_file_name("undo-ops.json");
    std::fs::write(&file, ops.to_string()).unwrap();
    let out = reframe(&[
        "ops",
        "apply",
        folder.to_str().unwrap(),
        file.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        normalized(folder),
        before,
        "undo did not restore the project"
    );
}

fn markers(value: &Value) -> Vec<(u64, i64, String)> {
    value["markers"]
        .as_array()
        .unwrap_or(&Vec::new())
        .iter()
        .map(|m| {
            (
                m["id"].as_u64().unwrap(),
                m["time"].as_i64().unwrap(),
                m["label"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn main_clip(value: &Value, id: u64) -> &Value {
    value["timeline"]["main"]["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_u64() == Some(id))
        .unwrap_or_else(|| panic!("clip {id} missing"))
}

fn secs(ticks: i64) -> f64 {
    ticks as f64 / TICK as f64
}

// ---- generated media --------------------------------------------------------

/// An FFV1/MKV video whose frame `i` is `paint(i, x, y)` per pixel (software encode, lossless).
fn write_video(
    path: &Path,
    width: u32,
    height: u32,
    frames: u32,
    paint: impl Fn(u32, u32, u32) -> [u8; 4],
) {
    let mut settings = ExportSettings::new(
        width,
        height,
        FrameRate::new(10, 1).unwrap(),
        VideoCodec::Ffv1,
        Container::Mkv,
    );
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(path, &settings).unwrap();
    for index in 0..frames {
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(&paint(index, x, y));
            }
        }
        encoder
            .push_video(
                &Frame::from_rgba(width, height, data).unwrap(),
                index as i64,
            )
            .unwrap();
    }
    encoder.finish().unwrap();
}

/// A PCM WAV written through the media encoder.
fn write_wav(path: &Path, samples: Vec<f32>) {
    let settings = AudioFileSettings::new(AudioFormat::Wav, 16_000, 1);
    let mut encoder = Encoder::create_audio(path, &settings).unwrap();
    encoder
        .push_audio(&Audio::from_interleaved(16_000, 1, samples).unwrap())
        .unwrap();
    encoder.finish().unwrap();
}

/// Decaying 1 kHz clicks every `60 / bpm` seconds over `secs` seconds of digital silence.
fn clicks(bpm: f64, secs: f64) -> Vec<f32> {
    let rate = 16_000usize;
    let mut samples = vec![0.0f32; (rate as f64 * secs) as usize];
    let step = 60.0 / bpm;
    let mut at = 0.0;
    while at < secs {
        let start = (at * rate as f64) as usize;
        for i in 0..(rate / 40) {
            let t = i as f32 / rate as f32;
            if start + i < samples.len() {
                samples[start + i] =
                    (t * 1000.0 * std::f32::consts::TAU).sin() * (-t * 80.0).exp() * 0.9;
            }
        }
        at += step;
    }
    samples
}

/// Harmonic voice-band tone with a 4 Hz syllabic envelope, present only inside `spans`.
fn speech(spans: &[(f64, f64)], total: f64) -> Vec<f32> {
    let rate = 16_000usize;
    let n = (rate as f64 * total) as usize;
    let mut samples = vec![0.0f32; n];
    for (i, slot) in samples.iter_mut().enumerate() {
        let t = i as f64 / rate as f64;
        let speaking = spans.iter().any(|&(a, b)| t >= a && t < b);
        if !speaking {
            continue;
        }
        let syllable = 0.65 + 0.35 * (std::f64::consts::TAU * 4.0 * t).sin();
        let mut value = 0.0;
        for harmonic in 1..=10 {
            value +=
                (std::f64::consts::TAU * 300.0 * harmonic as f64 * t).sin() / f64::from(harmonic);
        }
        *slot = (0.35 * syllable * value) as f32;
    }
    samples
}

// ---- rendering --------------------------------------------------------------

fn render(folder: &Path, ticks: i64) -> Frame {
    let project =
        Project::from_json(&std::fs::read_to_string(folder.join("project.json")).unwrap()).unwrap();
    let renderer = Renderer::new(folder, RenderOptions::exact()).unwrap();
    renderer.render_frame(&project, Ticks(ticks)).unwrap()
}

fn luma(frame: &Frame) -> Vec<f64> {
    frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
        .collect()
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn variance(values: &[f64]) -> f64 {
    let m = mean(values);
    values.iter().map(|v| (v - m).powi(2)).sum::<f64>() / values.len() as f64
}

/// Mean absolute per-pixel luma difference between two same-size frames.
fn frame_mad(a: &Frame, b: &Frame) -> f64 {
    let (la, lb) = (luma(a), luma(b));
    mean(
        &la.iter()
            .zip(&lb)
            .map(|(x, y)| (x - y).abs())
            .collect::<Vec<_>>(),
    )
}

/// Mean absolute luma difference between consecutive rendered frames.
fn motion(folder: &Path, frames: usize, step: i64) -> f64 {
    let rendered: Vec<Frame> = (0..frames)
        .map(|i| render(folder, i as i64 * step))
        .collect();
    mean(
        &(1..rendered.len())
            .map(|i| frame_mad(&rendered[i - 1], &rendered[i]))
            .collect::<Vec<_>>(),
    )
}

fn psnr(a: &Frame, b: &Frame) -> f64 {
    let mse = mean(
        &a.data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.data().as_chunks::<4>().0)
            .map(|(p, q)| {
                let d = |i: usize| f64::from(p[i]) - f64::from(q[i]);
                (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)) / 3.0
            })
            .collect::<Vec<_>>(),
    );
    if mse == 0.0 {
        100.0
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    }
}

// ---- behavioural tests ------------------------------------------------------

#[test]
fn beats_click_track_marks_known_beats_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let wav = tmp.path().join("clicks.wav");
    write_wav(&wav, clicks(120.0, 8.0));
    let asset = import(&folder, &wav);
    // From second 1 of the file on, at second 2 of the timeline.
    let clip = add_sound_clip(&folder, asset, 2 * TICK, 7 * TICK, TICK);
    let before = normalized(&folder);

    let out = ok(&["smart", f, "beats", &clip.to_string()]);
    assert!(out.contains("beats:"), "{out}");
    assert!(out.contains("tempo 120"), "{out}");

    let marks = markers(&project_value(&folder));
    assert!(marks.len() >= 10, "only {} markers: {marks:?}", marks.len());
    let mut times: Vec<i64> = marks.iter().map(|m| m.1).collect();
    times.sort_unstable();
    assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
    for (_, time, label) in &marks {
        assert!(["1", "2", "3", "4"].contains(&label.as_str()), "{label}");
        // Every marker sits within 60 ms of a known beat (a multiple of half a second).
        let beats = secs(*time) / 0.5;
        let nearest = beats.round();
        assert!(
            (beats - nearest).abs() < 0.12,
            "marker at {} is not on a 120 BPM grid",
            secs(*time)
        );
        assert!((4.0..18.0).contains(&nearest), "marker at {}", secs(*time));
    }

    undo_via_ops(
        &folder,
        json!(
            marks
                .iter()
                .map(|(id, _, _)| json!({"op":"remove_marker","marker":id}))
                .collect::<Vec<_>>()
        ),
        before,
    );
}

#[test]
fn silence_marks_known_gaps_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    // Speech [1, 2] and [3, 4] inside 5 s: gaps [0, ~0.95], [~2.05, ~2.95], [~4.05, 5].
    let wav = tmp.path().join("speech.wav");
    write_wav(&wav, speech(&[(1.0, 2.0), (3.0, 4.0)], 5.0));
    let asset = import(&folder, &wav);
    let clip = add_sound_clip(&folder, asset, 10 * TICK, 5 * TICK, 0);
    let before = normalized(&folder);

    // A threshold no gap reaches: typed success, no markers, no change.
    let none = ok(&[
        "smart",
        f,
        "silence",
        &clip.to_string(),
        "--min-seconds",
        "3",
    ]);
    assert!(none.contains("silence: 0 boundary markers"), "{none}");
    assert_eq!(normalized(&folder), before);

    let out = ok(&[
        "smart",
        f,
        "silence",
        &clip.to_string(),
        "--min-seconds",
        "0.5",
    ]);
    assert!(out.contains("silence: 6 boundary markers"), "{out}");
    let marks = markers(&project_value(&folder));
    let starts: Vec<f64> = marks
        .iter()
        .filter(|m| m.2 == "Silence start")
        .map(|m| secs(m.1))
        .collect();
    let ends: Vec<f64> = marks
        .iter()
        .filter(|m| m.2 == "Silence end")
        .map(|m| secs(m.1))
        .collect();
    assert_eq!(starts.len(), 3, "{marks:?}");
    assert_eq!(ends.len(), 3, "{marks:?}");
    // Speech is padded by 50 ms, so the boundaries sit at 0 / 0.95, 2.05 / 2.95, 4.05 / 5 of the
    // clip, which starts at second 10.
    for (actual, expected) in starts
        .iter()
        .zip([10.0, 12.05, 14.05])
        .chain(ends.iter().zip([10.95, 12.95, 15.0]))
    {
        assert!(
            (actual - expected).abs() < 0.2,
            "boundary {actual} is not the known gap edge {expected}"
        );
    }

    undo_via_ops(
        &folder,
        json!(
            marks
                .iter()
                .map(|(id, _, _)| json!({"op":"remove_marker","marker":id}))
                .collect::<Vec<_>>()
        ),
        before,
    );
}

#[test]
fn scenes_marks_known_scene_changes_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    // Four ten-frame scenes; hard cuts after frames 9, 19 and 29.
    let levels = [50u8, 130, 210, 90];
    let video = tmp.path().join("scenes.mkv");
    write_video(&video, 64, 48, 40, |i, _x, _y| {
        let level = levels[(i / 10) as usize];
        [level, level, level, 255]
    });
    let asset = import(&folder, &video);
    let clip = add_media_clip(
        &folder,
        asset,
        0,
        35 * FRAME,
        json!({ "trim_in": 5 * FRAME }),
    );
    let before = normalized(&folder);

    let out = ok(&["smart", f, "scenes", &clip.to_string()]);
    assert!(out.contains("scenes: 3 scene markers"), "{out}");
    let marks = markers(&project_value(&folder));
    assert_eq!(marks.len(), 3, "{marks:?}");
    for (_, time, label) in &marks {
        assert_eq!(label, "Scene cut");
        let expected = [0.5, 1.5, 2.5]
            .iter()
            .min_by(|a, b| {
                (secs(*time) - **a)
                    .abs()
                    .total_cmp(&(secs(*time) - **b).abs())
            })
            .unwrap();
        assert!(
            (secs(*time) - expected).abs() < 0.1,
            "cut at {} s, expected {expected} s",
            secs(*time)
        );
    }

    undo_via_ops(
        &folder,
        json!(
            marks
                .iter()
                .map(|(id, _, _)| json!({"op":"remove_marker","marker":id}))
                .collect::<Vec<_>>()
        ),
        before,
    );
}

/// The known shake: a whole-frame checkerboard translated along smooth sinusoids.
fn shake_offset(i: u32) -> (f64, f64) {
    let t = f64::from(i);
    let dx = 8.0 * (std::f64::consts::TAU * t / 25.0).sin();
    let dy = 5.0 * (std::f64::consts::TAU * t / 25.0 + std::f64::consts::FRAC_PI_3).sin();
    (dx, dy)
}

/// A 4 px 40/220 checkerboard bilinearly sampled at `(x + dx, y + dy)`.
fn checker_at(x: f64, y: f64) -> u8 {
    let cell = |cx: i64, cy: i64| -> f64 {
        if ((cx / 4) + (cy / 4)) & 1 == 0 {
            40.0
        } else {
            220.0
        }
    };
    let (x0, y0) = (x.floor() as i64, y.floor() as i64);
    let (tx, ty) = (x - x0 as f64, y - y0 as f64);
    let v = cell(x0, y0) * (1.0 - tx) * (1.0 - ty)
        + cell(x0 + 1, y0) * tx * (1.0 - ty)
        + cell(x0, y0 + 1) * (1.0 - tx) * ty
        + cell(x0 + 1, y0 + 1) * tx * ty;
    v.round() as u8
}

#[test]
fn stabilize_compensates_known_shake_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("shake.mkv");
    write_video(&video, 64, 48, 60, |i, x, y| {
        let (dx, dy) = shake_offset(i);
        let level = checker_at(f64::from(x) + dx, f64::from(y) + dy);
        [level, level, level, 255]
    });
    let asset = import(&folder, &video);
    let clip = add_media_clip(&folder, asset, 0, 60 * FRAME, json!({}));
    let before = normalized(&folder);
    let unstable = motion(&folder, 60, FRAME);

    let out = ok(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(out.contains("stabilize:"), "{out}");
    let project = project_value(&folder);
    let value = &main_clip(&project, clip)["stabilization"];
    let samples = value["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 60);
    let zoom = value["zoom"].as_f64().unwrap();
    assert!((1.0..=1.5).contains(&zoom), "zoom {zoom}");

    // The stored corrections must be the deviation of the known path from its
    // gaussian-smoothed self, up to estimation error and a global sign.
    let path: Vec<f64> = (0..60).map(|i| shake_offset(i).0).collect();
    let smoothed = gaussian_smooth(&path, 8.0);
    let matches_known_shake = [1.0, -1.0].iter().any(|&sign| {
        samples.iter().enumerate().all(|(i, s)| {
            (s["translate_x"].as_f64().unwrap() - sign * (smoothed[i] - path[i])).abs() < 1.5
        })
    });
    assert!(
        matches_known_shake,
        "corrections do not match the known shake path: {:?}",
        samples
            .iter()
            .map(|s| s["translate_x"].as_f64().unwrap())
            .take(10)
            .collect::<Vec<_>>()
    );

    let stabilized = motion(&folder, 60, FRAME);
    assert!(
        stabilized < unstable * 0.4,
        "frame-to-frame motion only fell from {unstable} to {stabilized}"
    );

    undo_via_ops(
        &folder,
        json!([{"op":"set_smart_processing","clip":clip,
            "stabilization":null,"deflicker":null,"slowmo":false,"cutout":false}]),
        before,
    );
}

#[test]
fn reframe_keeps_a_moving_subject_inside_the_crop_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 96, 64);
    let f = folder.to_str().unwrap();
    const W: u32 = 96;
    const H: u32 = 64;
    const HALF: u32 = 7; // subject half-size, plus one pixel of headroom
    // A bright 14x14 square whose centre sweeps from x=24 to x=72.
    let centre = |i: u32| 24.0 + 48.0 * f64::from(i) / 29.0;
    let video = tmp.path().join("subject.mkv");
    write_video(&video, W, H, 30, |i, x, y| {
        let cx = centre(i);
        let bright = x + 1 > (cx - 7.0) as u32
            && x < (cx + 7.0) as u32
            && y + 1 > (H / 2 - 7)
            && y < H / 2 + 7;
        if bright {
            [230, 230, 230, 255]
        } else {
            [30, 30, 30, 255]
        }
    });
    let asset = import(&folder, &video);
    let clip = add_media_clip(&folder, asset, 0, 30 * FRAME, json!({}));
    let before = normalized(&folder);

    let out = ok(&["smart", f, "reframe", &clip.to_string(), "--aspect", "1"]);
    assert!(out.contains("reframe:"), "{out}");
    let project = project_value(&folder);
    let keyframes = &main_clip(&project, clip)["keyframes"];
    let sides = ["left", "top", "right", "bottom"];
    let keys: Vec<Vec<(i64, f64)>> = sides
        .iter()
        .map(|s| {
            keyframes[&format!("transform.crop.{s}")]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| (k["time"].as_i64().unwrap(), k["value"].as_f64().unwrap()))
                .collect()
        })
        .collect();
    assert!(keys[0].len() >= 2, "crop is a single still keyframe");
    for side in &keys {
        assert_eq!(side.len(), keys[0].len(), "paths disagree on key times");
        assert!(side.iter().zip(&keys[0]).all(|(a, b)| a.0 == b.0));
    }
    for (time, left) in &keys[0] {
        let top = keys[1].iter().find(|k| &k.0 == time).unwrap().1;
        let right = keys[2].iter().find(|k| &k.0 == time).unwrap().1;
        let frame = time / FRAME;
        let subject = centre(frame as u32);
        let (x0, x1) = (left * f64::from(W), (1.0 - right) * f64::from(W));
        assert!(
            x0 <= subject - f64::from(HALF) && subject + f64::from(HALF) <= x1,
            "frame {frame}: crop [{x0}, {x1}] loses the subject at {subject}"
        );
        let bottom = keys[3].iter().find(|k| &k.0 == time).unwrap().1;
        let (y0, y1) = (top * f64::from(H), (1.0 - bottom) * f64::from(H));
        assert!(
            y0 <= f64::from(H / 2) - 8.0 && f64::from(H / 2) + 8.0 <= y1,
            "frame {frame}: vertical crop [{y0}, {y1}] loses the subject"
        );
    }

    undo_via_ops(
        &folder,
        json!(
            keys.iter()
                .zip(sides)
                .flat_map(|(side, s)| {
                    side.iter()
                        .map(|(t, _)| {
                            json!({"op":"remove_keyframe","clip":clip,
                        "path":format!("transform.crop.{s}"),"time":t})
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        ),
        before,
    );
}

#[test]
fn deflicker_stores_known_gains_and_stabilises_rendered_luma() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    // Alternating 60 / 180 grey: luma flicker with a known 120 target.
    let video = tmp.path().join("flicker.mkv");
    write_video(&video, 64, 48, 20, |i, _x, _y| {
        let level = if i % 2 == 0 { 60 } else { 180 };
        [level, level, level, 255]
    });
    let asset = import(&folder, &video);
    let clip = add_media_clip(&folder, asset, 0, 20 * FRAME, json!({}));
    let before = normalized(&folder);

    let before_luma: Vec<f64> = (0..20)
        .map(|i| mean(&luma(&render(&folder, i * FRAME))))
        .collect();
    assert!(variance(&before_luma) > 1000.0, "{before_luma:?}");

    let out = ok(&["smart", f, "deflicker", &clip.to_string()]);
    assert!(out.contains("deflicker: 20 gains"), "{out}");
    let project = project_value(&folder);
    let gains: Vec<f64> = main_clip(&project, clip)["deflicker"]["gains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["gain"].as_f64().unwrap())
        .collect();
    assert_eq!(gains.len(), 20);
    for (i, gain) in gains.iter().enumerate() {
        // Dark frames are boosted, bright frames dimmed, towards the smoothed level.
        if i % 2 == 0 {
            assert!(*gain > 1.5, "gain {gain} for dark frame {i}");
        } else {
            assert!(*gain < 0.8, "gain {gain} for bright frame {i}");
        }
    }

    let after_luma: Vec<f64> = (0..20)
        .map(|i| mean(&luma(&render(&folder, i * FRAME))))
        .collect();
    assert!(
        variance(&after_luma) < variance(&before_luma) * 0.25,
        "luma variance only fell to {}",
        variance(&after_luma)
    );
    assert!((mean(&after_luma) - 120.0).abs() < 12.0, "{after_luma:?}");

    undo_via_ops(
        &folder,
        json!([{"op":"set_smart_processing","clip":clip,
            "stabilization":null,"deflicker":null,"slowmo":false,"cutout":false}]),
        before,
    );
}

#[test]
fn colormatch_moves_a_dim_clip_towards_its_reference_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let dim = tmp.path().join("dim.mkv");
    write_video(&dim, 64, 48, 10, |_, _x, _y| [90, 90, 90, 255]);
    let bright = tmp.path().join("bright.mkv");
    write_video(&bright, 64, 48, 10, |_, _x, _y| [200, 200, 200, 255]);
    let target = import(&folder, &dim);
    let reference = import(&folder, &bright);
    let clip = add_media_clip(&folder, target, 0, 10 * FRAME, json!({}));
    let before = normalized(&folder);

    let dim_mean = mean(&luma(&render(&folder, 0)));
    assert!((dim_mean - 90.0).abs() < 3.0, "{dim_mean}");

    let out = ok(&[
        "smart",
        f,
        "colormatch",
        &clip.to_string(),
        &reference.to_string(),
    ]);
    assert!(out.contains("colormatch:"), "{out}");
    let project = project_value(&folder);
    let brightness = main_clip(&project, clip)["adjustments"]["brightness"]
        .as_f64()
        .unwrap();
    assert!(brightness > 10.0, "brightness {brightness}");

    let matched = mean(&luma(&render(&folder, 0)));
    assert!(
        matched - dim_mean > 0.25 * (200.0 - dim_mean),
        "mean only moved from {dim_mean} to {matched}"
    );

    undo_via_ops(
        &folder,
        json!([{"op":"set_adjustment","clip":clip,
            "adjustments":serde_json::to_value(Adjustments::default()).unwrap()}]),
        before,
    );
}

#[test]
fn slowmo_renders_the_analytic_in_between_frame_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    // A horizontal grey ramp translating one pixel per frame: the in-between frame at
    // progress p is exactly the ramp shifted by p pixels.
    let ramp = |shift: f64| {
        let mut data = Vec::with_capacity(64 * 48 * 4);
        for _y in 0..48u32 {
            for x in 0..64u32 {
                let t = ((f64::from(x) - shift) / 63.0).clamp(0.0, 1.0);
                let level = 30.0 + 195.0 * t;
                data.extend_from_slice(&[level as u8, level as u8, level as u8, 255]);
            }
        }
        Frame::from_rgba(64, 48, data).unwrap()
    };
    let video = tmp.path().join("ramp.mkv");
    write_video(&video, 64, 48, 20, |i, x, _y| {
        let level = 30.0 + 195.0 * ((f64::from(x) - f64::from(i)) / 63.0).clamp(0.0, 1.0);
        [level as u8, level as u8, level as u8, 255]
    });
    let asset = import(&folder, &video);
    let clip = add_media_clip(&folder, asset, 0, 20 * FRAME, json!({}));
    let before = normalized(&folder);

    let out = ok(&["smart", f, "slowmo", &clip.to_string()]);
    assert!(out.contains("slowmo:"), "{out}");
    let project = project_value(&folder);
    let value = main_clip(&project, clip);
    assert_eq!(value["speed"]["rate"]["num"].as_u64(), Some(1));
    assert_eq!(value["speed"]["rate"]["den"].as_u64(), Some(2));
    assert_eq!(value["slowmo"], json!(true));
    // Retiming keeps the source range, so the clip now spans 40 timeline frames.
    assert_eq!(value["duration"].as_i64(), Some(40 * FRAME));

    // Half a source frame in: the rendered frame is the flow-interpolated ramp at 0.5.
    let mid = render(&folder, FRAME);
    let mid_db = psnr(&mid, &ramp(0.5));
    assert!(mid_db > 30.0, "mid-frame PSNR {mid_db:.1} dB");
    // A whole timeline frame lands on a source frame exactly.
    let whole = render(&folder, 2 * FRAME);
    let whole_db = psnr(&whole, &ramp(1.0));
    assert!(whole_db > 50.0, "whole-frame PSNR {whole_db:.1} dB");

    undo_via_ops(
        &folder,
        json!([
            {"op":"set_smart_processing","clip":clip,
                "stabilization":null,"deflicker":null,"slowmo":false,"cutout":false},
            {"op":"set_speed","clip":clip,"rate":{"num":1,"den":1}}
        ]),
        before,
    );
}

// ---- hostile input ----------------------------------------------------------

/// A PCM WAV with an empty data chunk: decodes to a zero-duration asset.
fn write_empty_wav(path: &Path) {
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&36u32.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&0u32.to_le_bytes());
    std::fs::write(path, out).unwrap();
}

#[test]
fn smart_rejects_missing_folders_projects_and_pending_recovery() {
    let tmp = TempDir::new().unwrap();
    let nowhere = tmp.path().join("nothing");
    let missing = fails(&["smart", nowhere.to_str().unwrap(), "beats", "2"]);
    assert!(missing.contains("nothing"), "{missing}");

    let bare = tmp.path().join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    let corrupt = fails(&["smart", bare.to_str().unwrap(), "beats", "2"]);
    assert!(corrupt.contains("project.json"), "{corrupt}");

    // A crashed session blocks smart commands until it is recovered.
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    {
        let (mut store, _) = ProjectStore::open(&folder).unwrap();
        store
            .apply(
                Operation::RenameProject {
                    name: "Crashed".into(),
                },
                None,
            )
            .unwrap();
    }
    let blocked = fails(&["smart", f, "beats", "2"]);
    assert!(blocked.contains("pending recovery"), "{blocked}");
    assert!(reframe(&["recover", f]).status.success());
    // Unblocked: the command runs (and fails for its own typed reason).
    let after = fails(&["smart", f, "beats", "2"]);
    assert!(after.contains("clip 2 does not exist"), "{after}");
}

#[test]
fn smart_rejects_unknown_assets_clips_and_wrong_kinds() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let wav = tmp.path().join("speech.wav");
    write_wav(&wav, speech(&[(0.0, 1.0)], 2.0));
    let audio_asset = import(&folder, &wav);
    let sound = add_sound_clip(&folder, audio_asset, 0, TICK, 0);
    let video = tmp.path().join("still.mkv");
    write_video(&video, 64, 48, 10, |_, _x, _y| [100, 100, 100, 255]);
    let video_asset = import(&folder, &video);
    let clip = add_media_clip(&folder, video_asset, 0, 10 * FRAME, json!({}));
    // A text clip on a new overlay track: media analysis must refuse it.
    let overlay_track = project_value(&folder)["next_id"].as_u64().unwrap();
    let overlay_ops = json!([{"op":"add_track","kind":"overlay"},
        {"op":"add_text","track":overlay_track,"content":{"text":"Hi"},
         "start":0,"duration":10 * FRAME}]);
    let overlay_file = tmp.path().join("text.json");
    std::fs::write(&overlay_file, overlay_ops.to_string()).unwrap();
    assert!(
        reframe(&["ops", "apply", f, overlay_file.to_str().unwrap()])
            .status
            .success()
    );
    let text_clip = project_value(&folder)["timeline"]["overlay"][0]["clips"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["id"]
        .as_u64()
        .unwrap();

    let untouched = project_bytes(&folder);
    let audio_s = audio_asset.to_string();
    let video_s = video_asset.to_string();
    let clip_s = clip.to_string();
    let text_s = text_clip.to_string();
    let sound_s = sound.to_string();
    let gone = "clip 999 does not exist";
    for (args, expected) in [
        (vec!["smart", f, "beats", "999"], gone),
        (vec!["smart", f, "silence", "999"], gone),
        (vec!["smart", f, "remove-silences", "999"], gone),
        (vec!["smart", f, "scenes", "999"], gone),
        (vec!["smart", f, "stabilize", "999"], gone),
        (vec!["smart", f, "deflicker", "999"], gone),
        (vec!["smart", f, "reframe", "999"], gone),
        (vec!["smart", f, "slowmo", "999"], gone),
        (vec!["smart", f, "colormatch", "999", &video_s], gone),
        // A picture without sound, and a sound without a picture.
        (vec!["smart", f, "beats", &clip_s], "has no sound"),
        (vec!["smart", f, "silence", &clip_s], "has no sound"),
        (vec!["smart", f, "scenes", &sound_s], "is not a video"),
        // A text clip has no media to analyse.
        (
            vec!["smart", f, "beats", &text_s],
            "only a clip of a video or sound",
        ),
        (
            vec!["smart", f, "stabilize", &text_s],
            "has no video to analyse",
        ),
        (
            vec!["smart", f, "deflicker", &text_s],
            "has no video to analyse",
        ),
        (
            vec!["smart", f, "reframe", &text_s],
            "has no video to analyse",
        ),
        (
            vec!["smart", f, "colormatch", &text_s, &video_s],
            "no picture to match",
        ),
        // The reference must have a picture.
        (
            vec!["smart", f, "colormatch", &clip_s, &audio_s],
            "is not a video or picture",
        ),
        (
            vec!["smart", f, "colormatch", &clip_s, "999"],
            "asset 999 does not exist",
        ),
    ] {
        let message = fails(&args);
        assert!(message.contains(expected), "for {args:?}: {message}");
    }
    assert_eq!(project_bytes(&folder), untouched);
}

#[test]
fn smart_rejects_missing_and_unreadable_media() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let wav = tmp.path().join("speech.wav");
    write_wav(&wav, speech(&[(0.0, 1.0)], 2.0));
    let audio_asset = import(&folder, &wav);
    let sound = add_sound_clip(&folder, audio_asset, 0, TICK, 0);
    let video = tmp.path().join("still.mkv");
    write_video(&video, 64, 48, 10, |_, _x, _y| [100, 100, 100, 255]);
    let video_asset = import(&folder, &video);
    let clip = add_media_clip(&folder, video_asset, 0, 10 * FRAME, json!({}));

    // Gone from the media folder.
    std::fs::remove_file(folder.join("media").join("speech.wav")).unwrap();
    std::fs::remove_file(folder.join("media").join("still.mkv")).unwrap();
    let untouched = project_bytes(&folder);
    let missing = fails(&["smart", f, "beats", &sound.to_string()]);
    assert!(missing.contains("is missing"), "{missing}");
    let clip_missing = fails(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(clip_missing.contains("is missing"), "{clip_missing}");
    assert_eq!(project_bytes(&folder), untouched);

    // Present but unreadable.
    let video_path = folder.join("media").join("still.mkv");
    std::fs::write(&video_path, b"not really a video").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&video_path, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    let unreadable = fails(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(!unreadable.is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&video_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    assert_eq!(project_bytes(&folder), untouched);
}

#[test]
fn smart_rejects_hostile_parameters() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let wav = tmp.path().join("speech.wav");
    write_wav(&wav, speech(&[(0.0, 1.0)], 2.0));
    let asset = import(&folder, &wav);
    let sound = add_sound_clip(&folder, asset, 0, 2 * TICK, 0);
    let video = tmp.path().join("still.mkv");
    write_video(&video, 64, 48, 10, |_, _x, _y| [100, 100, 100, 255]);
    let video_asset = import(&folder, &video);
    let clip = add_media_clip(&folder, video_asset, 0, 10 * FRAME, json!({}));

    let untouched = project_bytes(&folder);
    let sound_s = sound.to_string();
    let clip_s = clip.to_string();
    for (args, expected) in [
        (
            vec!["smart", f, "silence", &sound_s, "--min-seconds", "nan"],
            "must be a finite number",
        ),
        (
            vec!["smart", f, "silence", &sound_s, "--min-seconds=-1"],
            "min_silence_secs",
        ),
        (
            vec!["smart", f, "silence", &sound_s, "--min-seconds", "inf"],
            "must be a finite number",
        ),
        (
            vec!["smart", f, "silence", &sound_s, "--min-seconds", "3601"],
            "min_silence_secs",
        ),
        (
            vec!["smart", f, "reframe", &clip_s, "--aspect=-1"],
            "target_aspect",
        ),
        (
            vec!["smart", f, "reframe", &clip_s, "--aspect=nan"],
            "must be a finite number",
        ),
        (
            vec!["smart", f, "reframe", &clip_s, "--aspect=0"],
            "target_aspect",
        ),
    ] {
        let message = fails(&args);
        assert!(message.contains(expected), "for {args:?}: {message}");
    }
    assert_eq!(project_bytes(&folder), untouched);
}

#[test]
fn smart_rejects_empty_media() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();

    // A zero-sample WAV is registered directly in the media folder (imports validate,
    // the operation layer does not): analysis must refuse it, not save garbage.
    let empty = folder.join("media").join("empty.wav");
    write_empty_wav(&empty);
    let register = json!([{"op":"import_asset","kind":"audio","path":"media/empty.wav"}]);
    let reg_file = tmp.path().join("reg.json");
    std::fs::write(&reg_file, register.to_string()).unwrap();
    assert!(
        reframe(&["ops", "apply", f, reg_file.to_str().unwrap()])
            .status
            .success()
    );
    let clip = add_sound_clip(&folder, 2, 0, TICK, 0);
    let untouched = project_bytes(&folder);
    let no_samples = fails(&["smart", f, "beats", &clip.to_string()]);
    assert!(no_samples.contains("no beats were found"), "{no_samples}");
    assert_eq!(project_bytes(&folder), untouched);
}

#[test]
#[cfg(unix)]
fn smart_fails_cleanly_when_the_autosave_journal_is_unwritable() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let wav = tmp.path().join("speech.wav");
    write_wav(&wav, speech(&[(0.0, 1.0)], 2.0));
    let asset = import(&folder, &wav);
    let clip = add_sound_clip(&folder, asset, 0, 2 * TICK, 0);
    // A journal that can be read but not written must fail the command at the
    // journaling step, before the project file is touched.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            folder.join("autosave").join("journal.log"),
            std::fs::Permissions::from_mode(0o444),
        )
        .unwrap();
    }
    let untouched = project_bytes(&folder);
    for args in [
        vec!["smart", f, "beats", &clip.to_string()],
        vec![
            "smart",
            f,
            "silence",
            &clip.to_string(),
            "--min-seconds",
            "0.1",
        ],
    ] {
        let message = fails(&args);
        assert!(message.contains("autosave journal"), "{args:?}: {message}");
        assert_eq!(project_bytes(&folder), untouched, "{args:?}");
    }
}

// ---- analysis follows what the clip shows ------------------------------------

/// A 60-frame 10 fps source whose first 30 frames are still and whose last 30
/// carry the known shake: only the shown window may be analysed.
fn shaken_second_half(path: &Path) {
    write_video(path, 64, 48, 60, |i, x, y| {
        let (dx, dy) = if i < 30 {
            (0.0, 0.0)
        } else {
            shake_offset(i - 30)
        };
        let level = checker_at(f64::from(x) + dx, f64::from(y) + dy);
        [level, level, level, 255]
    });
}

#[test]
fn smart_analysis_follows_the_clip_window_not_the_source_start() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("window.mkv");
    shaken_second_half(&video);
    let asset = import(&folder, &video);
    // trim_in 30: the clip shows exactly the shaken half.
    let clip = add_media_clip(
        &folder,
        asset,
        0,
        30 * FRAME,
        json!({"trim_in": 30 * FRAME}),
    );
    let unstable = motion(&folder, 30, FRAME);
    assert!(
        unstable > 10.0,
        "the shaken window must visibly move: {unstable}"
    );

    let out = ok(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(out.contains("stabilize:"), "{out}");
    let project = project_value(&folder);
    let samples = main_clip(&project, clip)["stabilization"]["samples"]
        .as_array()
        .unwrap();
    assert_eq!(samples.len(), 30, "one sample per shown timeline frame");
    let stabilized = motion(&folder, 30, FRAME);
    assert!(
        stabilized < unstable * 0.4,
        "trim: frame motion only fell from {unstable} to {stabilized}"
    );

    // The same window rule for deflicker gains: the flicker lives in the shown half.
    let flicker = tmp.path().join("flicker.mkv");
    write_video(&flicker, 64, 48, 60, |i, _x, _y| {
        let level = if i < 30 {
            128
        } else if i % 2 == 0 {
            60
        } else {
            180
        };
        [level, level, level, 255]
    });
    let fasset = import(&folder, &flicker);
    let fclip = add_media_clip(
        &folder,
        fasset,
        30 * FRAME,
        30 * FRAME,
        json!({"trim_in": 30 * FRAME}),
    );
    let before: Vec<f64> = (0..30)
        .map(|i| mean(&luma(&render(&folder, (30 + i) * FRAME))))
        .collect();
    assert!(variance(&before) > 1000.0, "{before:?}");
    let out = ok(&["smart", f, "deflicker", &fclip.to_string()]);
    assert!(out.contains("deflicker: 30 gains"), "{out}");
    let project = project_value(&folder);
    let gains: Vec<f64> = main_clip(&project, fclip)["deflicker"]["gains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["gain"].as_f64().unwrap())
        .collect();
    assert_eq!(gains.len(), 30);
    assert!(
        gains[0] > 1.5,
        "first shown frame is dark: {:?}",
        &gains[..4]
    );
    let after: Vec<f64> = (0..30)
        .map(|i| mean(&luma(&render(&folder, (30 + i) * FRAME))))
        .collect();
    assert!(
        variance(&after) < variance(&before) * 0.25,
        "trim deflicker: variance only fell to {}",
        variance(&after)
    );
}

#[test]
fn smart_analysis_follows_the_speed_retime() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("window.mkv");
    shaken_second_half(&video);
    let asset = import(&folder, &video);
    // 2x speed: 30 timeline frames show all 60 source frames, the shaken half
    // appearing from timeline frame 15.
    let clip = add_media_clip(&folder, asset, 0, 60 * FRAME, json!({}));
    let speed = tmp.path().join("speed.json");
    std::fs::write(
        &speed,
        format!(r#"[{{"op":"set_speed","clip":{clip},"rate":{{"num":2,"den":1}}}}]"#),
    )
    .unwrap();
    assert!(
        reframe(&["ops", "apply", f, speed.to_str().unwrap()])
            .status
            .success()
    );
    let unstable = motion(&folder, 30, FRAME);

    let out = ok(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(out.contains("stabilize:"), "{out}");
    let project = project_value(&folder);
    let samples = main_clip(&project, clip)["stabilization"]["samples"]
        .as_array()
        .unwrap();
    assert_eq!(samples.len(), 30, "one sample per shown timeline frame");
    let stabilized = motion(&folder, 30, FRAME);
    assert!(
        stabilized < unstable * 0.4,
        "speed: frame motion only fell from {unstable} to {stabilized}"
    );
}

#[test]
fn smart_analysis_follows_the_project_frame_rate() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("p");
    assert!(
        reframe(&[
            "new",
            folder.to_str().unwrap(),
            "--size",
            "64x48",
            "--fps",
            "30"
        ])
        .status
        .success()
    );
    let f = folder.to_str().unwrap();
    // A 4 s, 25 fps source: the first 2 s still, the second shaken.
    let video = tmp.path().join("rates.mkv");
    let mut settings = ExportSettings::new(
        64,
        48,
        FrameRate::new(25, 1).unwrap(),
        VideoCodec::Ffv1,
        Container::Mkv,
    );
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(&video, &settings).unwrap();
    for i in 0..100u32 {
        let mut data = Vec::with_capacity(64 * 48 * 4);
        for y in 0..48u32 {
            for x in 0..64u32 {
                // A 15-source-frame period: 18 timeline frames once shown at 30 fps.
                let k = f64::from(i) - 50.0;
                let (dx, dy) = if i < 50 {
                    (0.0, 0.0)
                } else {
                    (
                        5.0 * (std::f64::consts::TAU * k / 15.0).sin(),
                        3.0 * (std::f64::consts::TAU * k / 15.0 + std::f64::consts::FRAC_PI_3)
                            .sin(),
                    )
                };
                let level = checker_at(f64::from(x) + dx, f64::from(y) + dy);
                data.extend_from_slice(&[level, level, level, 255]);
            }
        }
        encoder
            .push_video(&Frame::from_rgba(64, 48, data).unwrap(), i as i64)
            .unwrap();
    }
    encoder.finish().unwrap();
    let asset = import(&folder, &video);
    // 4 s at the project's 30 fps: 120 timeline frames.
    let step30 = 705_600_000 / 30;
    let clip = add_media_clip(&folder, asset, 0, 120 * step30, json!({}));
    let unstable = motion(&folder, 120, step30);
    assert!(
        unstable > 5.0,
        "the shaken window must visibly move: {unstable}"
    );

    let out = ok(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(out.contains("stabilize:"), "{out}");
    let project = project_value(&folder);
    let samples = main_clip(&project, clip)["stabilization"]["samples"]
        .as_array()
        .unwrap();
    assert_eq!(samples.len(), 120, "one sample per shown timeline frame");
    let stabilized = motion(&folder, 120, step30);
    assert!(
        stabilized < unstable * 0.4,
        "frame rates: motion only fell from {unstable} to {stabilized}"
    );
}

#[test]
fn smart_analysis_follows_reverse_playback() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("window.mkv");
    shaken_second_half(&video);
    let asset = import(&folder, &video);
    // Reversed and trimmed to the shaken half: it plays backwards, frame 59 to 30.
    let clip = add_media_clip(
        &folder,
        asset,
        0,
        30 * FRAME,
        json!({"trim_in": 30 * FRAME}),
    );
    let reverse = tmp.path().join("reverse.json");
    std::fs::write(
        &reverse,
        format!(r#"[{{"op":"reverse","clip":{clip},"reverse":true}}]"#),
    )
    .unwrap();
    assert!(
        reframe(&["ops", "apply", f, reverse.to_str().unwrap()])
            .status
            .success()
    );
    let unstable = motion(&folder, 30, FRAME);

    let out = ok(&["smart", f, "stabilize", &clip.to_string()]);
    assert!(out.contains("stabilize:"), "{out}");
    let project = project_value(&folder);
    let samples = main_clip(&project, clip)["stabilization"]["samples"]
        .as_array()
        .unwrap();
    assert_eq!(samples.len(), 30, "one sample per shown timeline frame");
    let stabilized = motion(&folder, 30, FRAME);
    assert!(
        stabilized < unstable * 0.4,
        "reverse: frame motion only fell from {unstable} to {stabilized}"
    );
}

#[test]
fn reframe_refuses_a_crop_path_too_large_to_apply_atomically() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 64, 48);
    let f = folder.to_str().unwrap();
    // A 32x12 video whose only salient thing teleports between both ends every
    // frame: the crop path jumps too often to simplify below the atomic-batch
    // limit, so the command refuses instead of writing a gigantic batch.
    let video = tmp.path().join("teleport.mkv");
    write_video(&video, 32, 12, 2501, |i, x, y| {
        let centre: i32 = if i % 2 == 0 { 2 } else { 30 };
        let bright = x as i32 + 1 > centre - 3 && (x as i32) < centre + 3 && y + 1 > 3 && y < 9;
        if bright {
            [230, 230, 230, 255]
        } else {
            [25, 25, 25, 255]
        }
    });
    let asset = import(&folder, &video);
    let clip = add_media_clip(&folder, asset, 0, 2501 * FRAME, json!({}));
    let untouched = project_bytes(&folder);

    let message = fails(&["smart", f, "reframe", &clip.to_string(), "--aspect", "1"]);
    assert!(message.contains("too many keyframes"), "{message}");
    assert_eq!(project_bytes(&folder), untouched);
}

fn moving_checker(path: &Path, frames: u32, visible_until: u32) {
    write_video(path, 96, 64, frames, |i, x, y| {
        let cx = 24.0 + 24.0 * f64::from(i) / 29.0;
        let inside = i < visible_until
            && f64::from(x) >= cx - 7.0
            && f64::from(x) < cx + 7.0
            && (25..39).contains(&y);
        if inside {
            let value = if (x + y) % 2 == 0 { 145 } else { 85 };
            [value, value, value, 255]
        } else {
            [20, 20, 20, 255]
        }
    });
}

fn overlay_clip(value: &Value, id: u64) -> &Value {
    value["timeline"]["overlay"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .find(|clip| clip["id"].as_u64() == Some(id))
        .unwrap_or_else(|| panic!("overlay clip {id} missing"))
}

#[test]
fn smart_track_follows_a_known_path_renders_on_the_subject_and_undoes() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 96, 64);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("moving.mkv");
    moving_checker(&video, 30, 30);
    let asset = import(&folder, &video);
    let target = add_media_clip(&folder, asset, 0, 30 * FRAME, json!({}));
    // The square starts 24 px left of the canvas centre, and so does the text.
    let overlay = add_text_clip(&folder, 0, 30 * FRAME, -24.0);
    let before = normalized(&folder);

    let out = ok(&[
        "smart",
        f,
        "track",
        &target.to_string(),
        "--overlay",
        &overlay.to_string(),
        "--region",
        "17,25,14,14",
    ]);
    assert!(out.contains("track:"), "{out}");
    let project = project_value(&folder);
    let clip = overlay_clip(&project, overlay);
    let keys = clip["keyframes"]["transform.position_x"]
        .as_array()
        .unwrap();
    assert_eq!(keys.len(), 30, "the tracker must cover every shown frame");
    for (i, key) in keys.iter().enumerate() {
        let time = key["time"].as_i64().unwrap();
        let position = key["value"].as_f64().unwrap();
        let expected_x = -24.0 + 24.0 * i as f64 / 29.0;
        assert_eq!(time, i as i64 * FRAME, "frame {i}");
        assert!(
            (position - expected_x).abs() < 2.5,
            "frame {i}: overlay x {position}, expected {expected_x}"
        );
    }
    let frame = render(&folder, 15 * FRAME);
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    let mut white = 0usize;
    for (index, pixel) in frame.data().as_chunks::<4>().0.iter().enumerate() {
        if pixel[0] > 180 && pixel[1] > 180 && pixel[2] > 180 {
            sum_x += (index as u32 % 96) as f64;
            sum_y += (index as u32 / 96) as f64;
            white += 1;
        }
    }
    assert!(white > 0, "the rendered frame contains no text pixels");
    let expected_x = 24.0 + 24.0 * 15.0 / 29.0;
    assert!(
        (sum_x / white as f64 - expected_x).abs() < 5.0,
        "rendered text centroid {} misses square at {expected_x}",
        sum_x / white as f64
    );
    assert!(
        (sum_y / white as f64 - 32.0).abs() < 5.0,
        "rendered text centroid y {} misses the square",
        sum_y / white as f64
    );
    undo_via_ops(
        &folder,
        json!([{"op":"attach_track","clip":overlay,"keys":[]}]),
        before,
    );
}

#[test]
fn smart_track_truncates_cleanly_when_the_subject_disappears() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 96, 64);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("vanishing.mkv");
    moving_checker(&video, 30, 12);
    let asset = import(&folder, &video);
    let target = add_media_clip(&folder, asset, 0, 30 * FRAME, json!({}));
    let overlay = add_text_clip(&folder, 0, 30 * FRAME, -24.0);
    let out = ok(&[
        "smart",
        f,
        "track",
        &target.to_string(),
        "--overlay",
        &overlay.to_string(),
        "--region",
        "17,25,14,14",
    ]);
    assert!(
        out.contains("lost at") && out.contains("truncated"),
        "{out}"
    );
    let project = project_value(&folder);
    let clip = overlay_clip(&project, overlay);
    let keys = clip["keyframes"]["transform.position_x"]
        .as_array()
        .unwrap();
    assert!(
        keys.len() <= 12,
        "track continued beyond the visible subject"
    );
    assert!(keys.len() >= 2, "the track was truncated too early");
    assert!(keys.last().unwrap()["time"].as_i64().unwrap() < 12 * FRAME);
}

#[test]
fn smart_track_refuses_hostile_region_overlay_and_time_inputs() {
    let tmp = TempDir::new().unwrap();
    let folder = new_project(&tmp, "p", 96, 64);
    let f = folder.to_str().unwrap();
    let video = tmp.path().join("moving.mkv");
    moving_checker(&video, 30, 30);
    let asset = import(&folder, &video);
    let target = add_media_clip(&folder, asset, 0, 30 * FRAME, json!({}));
    let overlay = add_text_clip(&folder, 0, 30 * FRAME, -24.0);
    let target_s = target.to_string();
    let overlay_s = overlay.to_string();
    let bad_region = fails(&[
        "smart",
        f,
        "track",
        &target_s,
        "--overlay",
        &overlay_s,
        "--region=-1,0,14,14",
    ]);
    assert!(bad_region.contains("canvas"), "{bad_region}");
    let bad_overlay = fails(&[
        "smart",
        f,
        "track",
        &target_s,
        "--overlay",
        &target_s,
        "--region",
        "17,25,14,14",
    ]);
    assert!(bad_overlay.contains("text or sticker"), "{bad_overlay}");
    let bad_start = fails(&[
        "smart",
        f,
        "track",
        &target_s,
        "--overlay",
        &overlay_s,
        "--region",
        "17,25,14,14",
        "--start",
        "99",
    ]);
    assert!(bad_start.contains("inside the target clip"), "{bad_start}");
    let bad_shape = fails(&[
        "smart",
        f,
        "track",
        &target_s,
        "--overlay",
        &overlay_s,
        "--region",
        "1,2,3",
    ]);
    assert!(bad_shape.contains("four-number list"), "{bad_shape}");
}
