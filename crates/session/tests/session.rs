//! Integration tests for the Qt-free editor session: `EditorState` plus the JSON dispatch.
//!
//! The binary links the whole `reframe_app` library (generated Qt glue included) but never
//! creates a window: every test drives the session through `invoke_json` or the state's own
//! methods and asserts on the JSON snapshots. Every media file is generated at test time with
//! reframe-media's own encoder, in the test's own tempdir; nothing touches user media or the
//! network. Playback uses `silent_factory`, so no audio device is needed either.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::f32::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reframe_core::keyframe::Interpolation;
use reframe_core::motion::AnimationSlot;
use reframe_core::property::PropertyPath;
use reframe_core::{FrameRate, Id, Operation, TICKS_PER_SECOND, Ticks};
use reframe_frame::{Audio, Frame};
use reframe_media::{AudioCodec, AudioExport, ExportSettings as EncodeSettings};
use reframe_media::{
    AudioFileSettings, AudioFormat, Container, DecodeOptions, Encoder, HwPolicy, RateControl,
    VideoCodec, VideoDecoder, export_audio, probe,
};
use reframe_session::audio_engine::silent_factory;
use reframe_session::dispatch::ACTIONS;
use reframe_session::export_job::{ExportSettings, ExportState};
use reframe_session::preview::{ImageId, parse_image_id};
use reframe_session::schema::{
    ActionResult, AssetsJson, ExportJson, HistoryJson, InspectorJson, PlayheadJson, ProjectJson,
    RegistriesJson, SelectionJson, TimelineJson,
};
use reframe_session::state::{EditorState, MAX_PPS, MIN_PPS};
use serde_json::{Value, json};

/// Ticks of one 30 fps frame; every project and fixture here runs at exactly 30 fps.
const FRAME: i64 = TICKS_PER_SECOND / 30;
/// The exact frame rate of every fixture and project in this file.
const FPS_30: FrameRate = FrameRate::FPS_30;
/// Bits of the frame counter burned into the top row of a pattern frame.
const INDEX_BITS: u32 = 12;

// ---------------------------------------------------------------------------------------------- helpers

/// A fresh session on the silent audio clock (no sound device is touched).
fn new_state() -> EditorState {
    EditorState::with_audio(silent_factory())
}

/// `invoke_json`, parsed back into the typed result every QML caller receives.
fn call(state: &mut EditorState, name: &str, args: &str) -> ActionResult {
    let out = state.invoke_json(name, args);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{name} returned invalid JSON: {e}"))
}

/// Like [`call`], asserting the action succeeded.
fn must(state: &mut EditorState, name: &str, args: &str) -> ActionResult {
    let result = call(state, name, args);
    assert!(result.ok, "{name} failed: {:?}", result.error);
    result
}

/// Float equality for the few published floats (frame rates, zoom), with room for representation.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// A picture with a diagonal gradient background and `index` burned into the top row as
/// [`INDEX_BITS`] black/white cells (the pattern the media crate's own tests use).
fn pattern_frame(width: u32, height: u32, index: u32) -> Frame {
    let mut frame = Frame::new(width, height).expect("frame");
    let cell_w = (width / INDEX_BITS).max(1);
    let cell_h = (height / 4).max(1);
    for y in 0..height {
        for x in 0..width {
            let bit = (x / cell_w).min(INDEX_BITS - 1);
            let pixel = if y < cell_h && x < cell_w * INDEX_BITS {
                if (index >> bit) & 1 == 1 {
                    [235, 235, 235, 255]
                } else {
                    [20, 20, 20, 255]
                }
            } else {
                let r = (x * 255 / width.max(1)) as u8;
                let g = (y * 255 / height.max(1)) as u8;
                [r / 2 + 60, g / 2 + 60, 128, 255]
            };
            frame.set_pixel(x, y, pixel);
        }
    }
    frame
}

/// A sine tone of `hz` at `amplitude`, identical on every channel.
fn sine(sample_rate: u32, channels: u16, frames: usize, hz: f32, amplitude: f32) -> Audio {
    let mut samples = Vec::with_capacity(frames * usize::from(channels));
    for n in 0..frames {
        let v = amplitude * (TAU * hz * n as f32 / sample_rate as f32).sin();
        for _ in 0..channels {
            samples.push(v);
        }
    }
    Audio::from_interleaved(sample_rate, channels, samples).expect("audio")
}

/// Writes `frames` pattern pictures as a software-encoded 64x36 H.264 MP4 at exactly 30 fps.
fn write_test_video(dir: &Path, name: &str, frames: u32) -> PathBuf {
    let path = dir.join(name);
    let mut settings = EncodeSettings::new(64, 36, FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(10);
    let mut encoder = Encoder::create(&path, &settings).expect("create encoder");
    for index in 0..frames {
        encoder
            .push_video(&pattern_frame(64, 36, index), i64::from(index))
            .expect("frame");
    }
    encoder.finish().expect("finish");
    path
}

fn write_shifted_video(dir: &Path, name: &str, frames: u32, offset: u32) -> PathBuf {
    let path = dir.join(name);
    let mut settings = EncodeSettings::new(64, 36, FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(10);
    let mut encoder = Encoder::create(&path, &settings).expect("create shifted encoder");
    for index in 0..frames {
        encoder
            .push_video(&pattern_frame(64, 36, index + offset), i64::from(index))
            .expect("shifted frame");
    }
    encoder.finish().expect("finish shifted video");
    path
}

fn write_long_video_with_audio(dir: &Path) -> PathBuf {
    let path = dir.join("long.mp4");
    let mut settings = EncodeSettings::new(64, 36, FPS_30, VideoCodec::H264, Container::Mp4);
    settings.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 1));
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(10);
    let mut encoder = Encoder::create(&path, &settings).expect("create long-video encoder");
    encoder
        .push_audio(&sine(48_000, 1, 15 * 48_000, 220.0, 0.5))
        .expect("encode audio");
    for index in 0..450 {
        encoder
            .push_video(&pattern_frame(64, 36, index), i64::from(index))
            .expect("encode frame");
    }
    encoder.finish().expect("finish");
    path
}

/// Writes a 440 Hz stereo tone as a PCM WAV of `seconds`.
fn write_test_audio(dir: &Path, name: &str, seconds: f64) -> PathBuf {
    let samples = (seconds * 48_000.0).round() as usize;
    let tone = sine(48_000, 2, samples, 440.0, 0.5);
    let path = dir.join(name);
    export_audio(
        &path,
        &tone,
        &AudioFileSettings::new(AudioFormat::Wav, 48_000, 2),
    )
    .expect("audio");
    path
}

/// A stored 64x36 30 fps project in `folder`, ready for imports.
fn stored_project(state: &mut EditorState, name: &str, folder: &Path) {
    state
        .new_project(name, 64, 36, FPS_30, Some(folder), false)
        .expect("new_project");
}

/// Imports `frames` of generated video and puts the asset on the main track at 0.
/// Returns the asset id and the clip id.
fn import_video_clip(state: &mut EditorState, dir: &Path, frames: u32) -> (Id, Id) {
    let video = write_test_video(dir, "video.mp4", frames);
    let report = state.import_media(&[video]).expect("import");
    assert!(
        report.failed.is_empty(),
        "import failed: {:?}",
        report.failed
    );
    let asset = report.imported[0];
    let result = must(
        state,
        "add_to_timeline",
        &json!({ "asset": asset.0 }).to_string(),
    );
    assert_eq!(result.created.len(), 1);
    (asset, Id(result.created[0]))
}

// ---------------------------------------------------------------------------------------------- 1

/// A whole editing session through the JSON dispatch: create, import, cut, trim, filter,
/// keyframe, text, transport and save, with every published snapshot deserialized into its
/// typed form.
#[test]
fn full_editing_session() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let config = tmp.path().join("config");
    fs::create_dir(&config).unwrap();
    let mut state = new_state();
    state.set_config_dir(Some(config));

    // new_project: a stored project the imports below need.
    must(
        &mut state,
        "new_project",
        &json!({
            "name": "Session",
            "width": 64,
            "height": 36,
            "fps_num": 30,
            "fps_den": 1,
            "folder": folder.display().to_string(),
        })
        .to_string(),
    );
    assert_eq!(state.folder(), Some(folder.as_path()));

    // import_media: one generated video and one generated tone, in one call.
    let video = write_test_video(tmp.path(), "video.mp4", 5);
    let audio = write_test_audio(tmp.path(), "tone.wav", 1.0);
    let result = must(
        &mut state,
        "import_media",
        &json!({ "paths": [video.display().to_string(), audio.display().to_string()] }).to_string(),
    );
    assert_eq!(result.created.len(), 2, "both files import");
    assert!(result.data["failed"].as_array().unwrap().is_empty());
    let (asset_video, asset_audio) = (Id(result.created[0]), Id(result.created[1]));

    // add_to_timeline: the video on the main track, the sound on a new audio track.
    let result = must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": asset_video.0 }).to_string(),
    );
    assert_eq!(result.created.len(), 1);
    let clip_a = Id(result.created[0]);
    let result = must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": asset_audio.0 }).to_string(),
    );
    assert_eq!(
        result.created.len(),
        2,
        "a sound needs a new track and a clip"
    );

    // Cut at the playhead, trim the right half, filter the left half.
    must(
        &mut state,
        "seek",
        &json!({ "time": 2 * FRAME }).to_string(),
    );
    assert_eq!(state.playhead(), Ticks(2 * FRAME));
    let result = must(
        &mut state,
        "split_at_playhead",
        &json!({ "clip": clip_a.0 }).to_string(),
    );
    assert_eq!(result.created.len(), 1);
    let clip_b = Id(result.created[0]);
    must(
        &mut state,
        "trim_clip",
        &json!({ "clip": clip_b.0, "edge": "tail", "delta": -FRAME }).to_string(),
    );
    must(
        &mut state,
        "apply_filter",
        &json!({ "clip": clip_a.0, "filter": "mono", "intensity": 0.5 }).to_string(),
    );

    // A keyframe of opacity inside the right half (the playhead sits at its start).
    must(
        &mut state,
        "set_keyframe",
        &json!({
            "clip": clip_b.0,
            "path": "opacity",
            "value": 0.25,
            "interpolation": "linear",
        })
        .to_string(),
    );

    // A text clip lands on a new overlay track: one batch, two created ids.
    let result = must(
        &mut state,
        "add_text",
        &json!({ "text": "Session", "start": 0, "duration": 3 * FRAME }).to_string(),
    );
    assert_eq!(
        result.created.len(),
        2,
        "an overlay track and the text clip"
    );

    // The inspector shows the filter of the left half and the keyframe of the right half.
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip_a.0], "mode": "replace" }).to_string(),
    );
    let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
    assert_eq!(inspector.clip, Some(clip_a.0));
    assert_eq!(
        inspector.filter.as_ref().map(|f| f.id.as_str()),
        Some("mono")
    );
    assert!(
        inspector
            .filter
            .as_ref()
            .is_some_and(|f| close(f.amount, 0.5))
    );
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip_b.0], "mode": "replace" }).to_string(),
    );
    let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
    assert_eq!(inspector.keyframes.len(), 1);
    assert_eq!(inspector.keyframes[0].path, "opacity");
    assert_eq!(inspector.keyframes[0].keys.len(), 1);
    assert!(close(
        inspector.keyframes[0].keys[0].value.as_f64().unwrap(),
        0.25
    ));

    // Transport and snapping, back at the start of the timeline.
    must(&mut state, "seek", &json!({ "time": 0 }).to_string());
    let timeline: TimelineJson = serde_json::from_str(&state.timeline_json()).unwrap();
    let playhead: PlayheadJson = serde_json::from_str(&state.playhead_json()).unwrap();
    assert_eq!(playhead.playhead, 0);
    assert!(timeline.header.snapping);
    let main = timeline
        .tracks
        .iter()
        .find(|t| t.row.kind == "main")
        .expect("the main track");
    assert_eq!(main.clips.len(), 2);
    assert_eq!(
        timeline
            .tracks
            .iter()
            .filter(|t| t.row.kind == "overlay")
            .count(),
        1
    );
    assert_eq!(
        timeline
            .tracks
            .iter()
            .filter(|t| t.row.kind == "audio")
            .count(),
        1
    );
    let selection: SelectionJson = serde_json::from_str(&state.selection_json()).unwrap();
    assert_eq!(selection.clips, vec![clip_b.0]);
    let clip_json = main
        .clips
        .iter()
        .find(|c| c.id == clip_b.0)
        .expect("the right half");
    assert!(clip_json.has_keyframes);
    // The split point is an exact frame boundary both halves snap to.
    assert_eq!(
        state.snapped(Ticks(2 * FRAME - 1_000_000), &[]),
        Ticks(2 * FRAME)
    );

    // History: import x2, add x2, split, trim, filter, keyframe, text = nine undo steps.
    let history: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
    assert!(history.can_undo);
    assert_eq!(history.undo_count, 9);

    // The assets snapshot: the video is probed, the tone is a sound.
    let assets: AssetsJson = serde_json::from_str(&state.assets_json()).unwrap();
    assert_eq!(assets.assets.len(), 2);
    assert_eq!(assets.assets[0].kind, "video");
    assert!(assets.assets[0].has_video);
    assert!(close(assets.assets[0].fps.unwrap(), 30.0));
    assert_eq!((assets.assets[0].width, assets.assets[0].height), (64, 36));
    assert_eq!(assets.assets[0].uses, 2, "both halves use the asset");
    assert_eq!(assets.assets[1].kind, "audio");
    assert!(assets.assets[1].has_audio);
    assert!(!assets.assets[1].has_video);
    assert!(
        assets
            .assets
            .iter()
            .all(|a| a.error.is_none() && !a.missing)
    );

    // The project snapshot before saving.
    let project: ProjectJson = serde_json::from_str(&state.project_json()).unwrap();
    assert_eq!(project.name, "Session");
    assert_eq!((project.width, project.height), (64, 36));
    assert!(close(project.fps, 30.0));
    assert_eq!(project.clip_count, 4);
    assert_eq!(project.asset_count, 2);
    assert_eq!(project.marker_count, 0);
    assert!(project.dirty, "edits are not in project.json yet");
    assert_eq!(project.recovery_pending, 0);
    assert_eq!(project.missing_media.len(), 0);

    // The small summary the first shell skeleton binds to.
    let snapshot: Value = serde_json::from_str(&state.snapshot_json()).unwrap();
    assert_eq!(snapshot["name"], json!("Session"));
    assert_eq!(snapshot["fps"], json!(30.0));
    assert_eq!(snapshot["main_clips"], json!(2));
    assert_eq!(snapshot["overlay_tracks"], json!(1));
    assert_eq!(snapshot["audio_tracks"], json!(1));

    // The registries carry the real ids the actions above accepted.
    let registries: RegistriesJson = serde_json::from_str(state.registries_json()).unwrap();
    assert!(registries.filters.iter().any(|f| f.id == "mono"));
    assert!(registries.effects.iter().any(|e| e.id == "gaussian_blur"));
    assert!(registries.transitions.iter().any(|t| t.id == "fade"));
    assert!(registries.animations_in_out.iter().any(|a| a == "fade"));
    assert!(!registries.text_presets.is_empty());
    assert!(registries.export_presets.iter().any(|p| p.id == "mp4-h264"));
    assert!(registries.mask_shapes.iter().any(|m| m == "circle"));
    assert!(registries.interpolations.iter().any(|i| i == "linear"));
    assert!(!registries.caption_formats.is_empty());

    // No export has run, and the recent list has the project at its front.
    let export: ExportJson = serde_json::from_str(&state.export_json()).unwrap();
    assert_eq!(export.state, "idle");
    assert!(close(export.fraction, 0.0));
    let recent: Value = serde_json::from_str(&state.recent_json()).unwrap();
    assert_eq!(recent[0]["path"], json!(folder.display().to_string()));
    assert_eq!(recent[0]["name"], json!("Session"));
    assert_eq!(recent[0]["exists"], json!(true));

    // The image-provider hub serves the preview picture the playhead asked for:
    // a 64x36 canvas at the default 0.5 preview scale renders 32x18.
    let generation = state.request_preview().expect("a preview generation");
    let published = state
        .preview()
        .wait_for(generation, Duration::from_secs(10))
        .expect("the preview picture");
    assert!(
        published.frame.is_ok(),
        "preview render failed: {:?}",
        published.frame.as_ref().err()
    );
    let hub = state.provider_hub();
    let image = hub
        .image(&format!("frames/{generation}"))
        .expect("the image provider serves the newest picture");
    assert_eq!((image.width(), image.height()), (32, 18));
    assert_eq!(
        parse_image_id("thumbs/clip/7/2/56").unwrap(),
        ImageId::ClipStrip {
            clip: Id(7),
            count: 2,
            height: 56
        }
    );
    assert!(parse_image_id("thumbs/asset/9?cache-buster").is_ok());
    assert!(parse_image_id("nonsense").is_err());

    // save_project writes project.json and clears the dirty flag.
    must(&mut state, "save_project", "");
    assert!(folder.join("project.json").is_file());
    let project: ProjectJson = serde_json::from_str(&state.project_json()).unwrap();
    assert!(!project.dirty);
    assert_eq!(
        project.folder.as_deref(),
        Some(folder.display().to_string().as_str())
    );
    assert!(project.revision > 0);
}

#[test]
fn colours_and_switches_take_keyframes_like_numbers_do() {
    let mut state = new_state();
    let title = json!({ "text": "Title" }).to_string();
    let clip = Id(*must(&mut state, "add_text", &title).created.last().unwrap());
    let seek = |state: &mut EditorState, frame: i64| {
        must(state, "seek", &json!({ "time": frame * FRAME }).to_string());
    };
    let row = |state: &EditorState, path: &str| -> Value {
        let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
        let sections = inspector["sections"].as_array().unwrap().iter();
        let mut rows = sections.flat_map(|s| s["properties"].as_array().unwrap());
        rows.find(|p| p["path"] == path).unwrap().clone()
    };
    for (path, first, second) in [
        ("text.color", json!("#FF0000FF"), json!("#0000FFFF")),
        ("transform.flip_h", json!(false), json!(true)),
    ] {
        // As a person does it: a first key, then a change made elsewhere on the clip.
        seek(&mut state, 0);
        let set = |value: &Value| json!({ "path": path, "value": value }).to_string();
        must(&mut state, "set_property", &set(&first));
        must(
            &mut state,
            "toggle_keyframe",
            &json!({ "path": path }).to_string(),
        );
        seek(&mut state, 10);
        must(&mut state, "set_property", &set(&second));
        assert_eq!(row(&state, path)["value"], second);
        assert_eq!(row(&state, path)["key_here"], true);
        seek(&mut state, 0);
        assert_eq!(row(&state, path)["value"], first);

        let wrong = json!({ "path": path, "value": 0.5 }).to_string();
        let before = state.project().clone();
        assert!(!call(&mut state, "set_keyframe", &wrong).ok);
        assert_eq!(*state.project(), before);
    }
    // Half way the colour is a blend of both, the mirror still off.
    seek(&mut state, 5);
    let middle = row(&state, "text.color")["value"].clone();
    assert!(middle != json!("#FF0000FF") && middle != json!("#0000FFFF"));
    assert_eq!(row(&state, "transform.flip_h")["value"], false);
    let clip = state.project().timeline.clip(clip).unwrap();
    assert_eq!(clip.keyframes.len(), 2);
}

#[test]
fn a_camera_move_is_one_undo_step_and_replaces_the_last_one() {
    let mut state = new_state();
    let text = json!({"text": "camera"}).to_string();
    let added = must(&mut state, "add_text", &text);
    let clip = Id(*added.created.last().unwrap());
    let current = |state: &EditorState| {
        let clip = state.project().timeline.clip(clip).unwrap();
        clip.animation(AnimationSlot::Whole)
            .map(|animation| animation.preset.clone())
    };
    let push = json!({"clip": clip.0, "preset": "push_in"}).to_string();
    must(&mut state, "set_camera_move", &push);
    assert_eq!(current(&state).as_deref(), Some("push_in"));
    must(&mut state, "undo", "{}");
    assert_eq!(current(&state), None);
    must(&mut state, "redo", "{}");
    let pan = json!({"clip": clip.0, "preset": "pan_left"}).to_string();
    must(&mut state, "set_camera_move", &pan);
    assert_eq!(current(&state).as_deref(), Some("pan_left"));
    let remove = json!({"clip": clip.0}).to_string();
    must(&mut state, "remove_camera_move", &remove);
    assert_eq!(current(&state), None);

    let revision = state.revision();
    for (preset, to) in [
        ("warp", None),
        ("travel", None),
        ("travel", Some(1)),
        ("push_in", Some(1)),
    ] {
        let args = json!({"clip": clip.0, "preset": preset, "to": to}).to_string();
        assert!(
            !call(&mut state, "set_camera_move", &args).ok,
            "{preset} {to:?}"
        );
    }
    assert_eq!(state.revision(), revision);
}

#[test]
fn a_clip_goes_on_a_device_with_its_sound_beside_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Device", &tmp.path().join("project"));
    import_video_clip(&mut state, tmp.path(), 12);
    let clip = state.project().timeline.main.clips[0].id;
    let before = state.project().timeline.clone();
    let put = json!({"clip": clip.0}).to_string();
    must(&mut state, "put_on_device", &put);
    let value = |state: &mut EditorState, path: &str| {
        let args = json!({"clip": clip.0, "path": path}).to_string();
        must(state, "get_property", &args).data
    };
    assert_eq!(
        value(&mut state, "device.model"),
        "laptop",
        "it is a wide video"
    );
    let had_sound = before.main.clips[0]
        .asset()
        .is_some_and(|asset| state.asset_info(asset).is_some_and(|info| info.has_audio));
    let sounds: usize = state
        .project()
        .timeline
        .audio
        .iter()
        .map(|t| t.clips.len())
        .sum();
    assert_eq!(sounds, usize::from(had_sound));

    let sets = [
        ("device.turn", json!(12.5)),
        ("device.model", json!("tablet")),
        ("device.flat", json!(true)),
        ("device.finish", json!("#FF8800FF")),
        ("device.entrance", json!("reveal")),
        ("device.movement", json!("turntable")),
    ];
    for (path, wanted) in &sets {
        let args = json!({"clip": clip.0, "path": path, "value": wanted}).to_string();
        must(&mut state, "set_property", &args);
        assert_eq!(value(&mut state, path), *wanted, "{path}");
    }
    let none = json!({"clip": clip.0, "path": "device.entrance", "value": "none"}).to_string();
    must(&mut state, "set_property", &none);
    let left = &state.project().timeline.clip(clip).unwrap().animations;
    assert_eq!(left.len(), 1);
    for (path, wrong) in [
        ("device.model", json!("toaster")),
        ("device.exit", json!("turntable")),
        ("device.turn", json!("far")),
        ("device.brand", json!("x")),
    ] {
        let args = json!({"clip": clip.0, "path": path, "value": wrong}).to_string();
        assert!(!call(&mut state, "set_property", &args).ok, "{path}");
    }
    for _ in 0..=sets.len() + 1 {
        must(&mut state, "undo", "{}");
    }
    assert_eq!(state.project().timeline, before);
}

/// The sound of a recording stays with its picture when that goes on a device.
#[test]
fn a_recording_on_a_device_keeps_its_sound_beside_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Sound", &tmp.path().join("project"));
    let video = write_long_video_with_audio(tmp.path());
    let asset = state.import_media(&[video]).unwrap().imported[0];
    let add = json!({ "asset": asset.0 }).to_string();
    let clip = Id(must(&mut state, "add_to_timeline", &add).created[0]);
    let before = state.project().timeline.clone();
    let put = json!({ "clip": clip.0 }).to_string();
    let starts = |state: &EditorState| {
        let timeline = &state.project().timeline;
        let sound = timeline.audio.iter().flat_map(|track| &track.clips).next();
        let picture = timeline.clip(clip).unwrap();
        (
            picture.start,
            sound.unwrap().start,
            picture.duration,
            sound.unwrap().duration,
        )
    };

    // On the main track: something inserted before it pushes both.
    must(&mut state, "put_on_device", &put);
    let (picture, sound, long, heard) = starts(&state);
    assert_eq!((picture, long), (sound, heard));
    let text = json!({ "asset": asset.0, "start": 0 }).to_string();
    must(&mut state, "add_to_timeline", &text);
    let (picture, sound, ..) = starts(&state);
    assert!(picture > Ticks::ZERO, "it was pushed");
    assert_eq!(picture, sound);
    must(&mut state, "undo", "{}");
    must(&mut state, "undo", "{}");
    assert_eq!(state.project().timeline, before);

    // On another track they are moved together.
    let add_track = Operation::AddTrack {
        kind: reframe_core::TrackKind::Overlay,
        index: None,
    };
    let track = state.apply(add_track).unwrap().created[0];
    let lift = Operation::MoveClip {
        clip,
        track,
        start: Ticks(30 * FRAME),
    };
    state.apply(lift).unwrap();
    must(&mut state, "put_on_device", &put);
    let (picture, sound, ..) = starts(&state);
    assert_eq!(picture, sound);
    let on = Operation::MoveClip {
        clip,
        track,
        start: Ticks(90 * FRAME),
    };
    state.apply(on).unwrap();
    assert_eq!(starts(&state).0, Ticks(90 * FRAME));
    assert_eq!(starts(&state).1, Ticks(90 * FRAME));
}

/// Projects from before hold the move as keyframes.
#[test]
fn a_camera_move_made_of_keyframes_can_be_taken_away() {
    let mut state = new_state();
    let text = json!({"text": "camera"}).to_string();
    let clip = Id(*must(&mut state, "add_text", &text).created.last().unwrap());
    let ops = [(0, 1.0), (30 * FRAME, 1.25)].map(|(time, value)| Operation::SetKeyframe {
        clip,
        path: PropertyPath::ScaleX,
        time: Ticks(time),
        value: value.into(),
        interpolation: Interpolation::EaseInOut,
    });
    state.apply(Operation::Batch { ops: ops.to_vec() }).unwrap();
    let remove = json!({"clip": clip.0}).to_string();
    must(&mut state, "remove_camera_move", &remove);
    let clip = state.project().timeline.clip(clip).unwrap();
    assert!(clip.keyframes.is_empty());
}

// ---------------------------------------------------------------------------------------------- 2

/// Exports a short project, waits for the job through the event loop, and decodes the file
/// back with reframe-media: the frame count, duration and size must match the project.
#[test]
fn export_and_decode() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let out_dir = tmp.path().join("export");
    fs::create_dir(&out_dir).unwrap();
    let out = out_dir.join("session.mp4");

    let mut state = new_state();
    stored_project(&mut state, "Export", &folder);
    import_video_clip(&mut state, tmp.path(), 12);
    let duration = state.duration();
    // A 12-frame clip at 30 fps: 0.4 s, on the tick grid.
    assert!(
        (duration.0 - 12 * FRAME).abs() <= FRAME / 2,
        "the clip is {} ticks",
        duration.0
    );

    let settings = ExportSettings::new(&out);
    state.start_export(&settings).expect("start_export");
    assert_eq!(state.export_status().state, ExportState::Running);

    // Bounded event loop, no wall-clock sleeps: generous for a shared machine.
    for _ in 0..4000 {
        state.poll();
        if state.export_status().state == ExportState::Finished {
            break;
        }
        state.wait_for_event(Duration::from_millis(50));
    }
    let status = state.export_status();
    assert_eq!(status.state, ExportState::Finished, "{:?}", status.error);
    assert!(status.error.is_none());
    assert_eq!(status.done, status.total);
    assert!(status.total > 0);
    assert!(status.output.is_some());
    assert!(out.is_file(), "the export wrote no file");

    // Probe the container: 64x36 at 30 fps, the project's length within one frame.
    let probed = probe(&out).expect("probe");
    let video = probed.video.as_ref().expect("a video stream");
    assert_eq!((video.width, video.height), (64, 36));
    assert!(close(
        video.frame_rate.expect("a frame rate").as_f64(),
        30.0
    ));
    assert!(
        (probed.duration.0 - duration.0).abs() <= FRAME,
        "probed {} ticks, project is {}",
        probed.duration.0,
        duration.0
    );

    // Decode every frame: exactly the 12 the project has.
    let mut decoder = VideoDecoder::open(&out, DecodeOptions::default()).expect("decode");
    assert_eq!(decoder.output_size(), (64, 36));
    assert!(
        (decoder.duration().0 - duration.0).abs() <= FRAME,
        "decoder duration {}",
        decoder.duration().0
    );
    let mut frames = 0;
    for frame in decoder.frames(Ticks::ZERO..decoder.duration()).unwrap() {
        frame.expect("decoded frame");
        frames += 1;
    }
    assert_eq!(frames, 12);
}

/// The session's export settings reach the encoder: classical upscale, bitrate and cover
/// attachment are verified by probing and decoding the generated file.
#[test]
fn export_options_reach_the_encoder_and_decode() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let out = tmp.path().join("options.mp4");
    let mut state = new_state();
    stored_project(&mut state, "Options", &folder);
    import_video_clip(&mut state, tmp.path(), 12);

    must(
        &mut state,
        "start_export",
        &json!({
            "output": out.display().to_string(),
            "preset": "mp4-h264",
            "software": true,
            "upscale": 2.0,
            "bitrate_kbps": 6000,
            "cover": true,
            "cover_time": (3 * FRAME).to_string()
        })
        .to_string(),
    );
    for _ in 0..4000 {
        state.poll();
        if state.export_status().state != ExportState::Running {
            break;
        }
        state.wait_for_event(Duration::from_millis(50));
    }
    let status = state.export_status();
    assert_eq!(status.state, ExportState::Finished, "{:?}", status.error);

    let probed = probe(&out).expect("probe");
    let video = probed.video.as_ref().expect("video stream");
    assert_eq!((video.width, video.height), (128, 72));
    assert!(probed.streams.iter().any(|stream| stream.attached_picture));
    let mut decoder = VideoDecoder::open(&out, DecodeOptions::default()).expect("decoder");
    assert_eq!(decoder.output_size(), (128, 72));
    let mut frames = 0;
    for frame in decoder.frames(Ticks::ZERO..decoder.duration()).unwrap() {
        frame.expect("decoded frame");
        frames += 1;
    }
    assert_eq!(frames, 12);
}

// ---------------------------------------------------------------------------------------------- 3

/// Cancelling an export: after the first progress event the job stops, reports Cancelled and
/// leaves no file behind.
#[test]
fn export_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let out = tmp.path().join("cancelled.mp4");

    // A 30-second clip: long enough that the export cannot finish before the first progress.
    let mut state = new_state();
    stored_project(&mut state, "Cancel", &folder);
    let video = write_test_video(tmp.path(), "long.mp4", 900);
    let report = state.import_media(&[video]).expect("import");
    assert!(report.failed.is_empty());
    must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": report.imported[0] }).to_string(),
    );

    state
        .start_export(&ExportSettings::new(&out))
        .expect("start_export");

    // Wait for the first progress event (bounded; the export is running meanwhile).
    let mut saw_progress = false;
    for _ in 0..2000 {
        state.poll();
        let status = state.export_status();
        if status.state == ExportState::Running && status.done > 0 && status.total > 0 {
            saw_progress = true;
            break;
        }
        if status.state != ExportState::Running {
            break;
        }
        state.wait_for_event(Duration::from_millis(50));
    }
    assert!(
        saw_progress,
        "the export finished before it could be cancelled"
    );

    state.cancel_export().expect("cancel_export");
    for _ in 0..2000 {
        state.poll();
        if state.export_status().state != ExportState::Running {
            break;
        }
        state.wait_for_event(Duration::from_millis(50));
    }
    let status = state.export_status();
    assert_eq!(status.state, ExportState::Cancelled, "{:?}", status.error);
    assert!(
        !out.exists(),
        "a cancelled export must leave no file behind"
    );
}

// ---------------------------------------------------------------------------------------------- 4

/// Undoing every edit restores the project exactly: the summary snapshot and the counts are
/// those captured before the edits, and history reports nothing left to undo.
#[test]
fn undo_all_restores_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");

    let mut state = new_state();
    stored_project(&mut state, "Undo", &folder);
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 5);
    let before = state.snapshot_json();
    let baseline: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
    assert_eq!(state.project().clip_count(), 1);
    assert_eq!(state.project().markers.len(), 0);

    // Five edits: split, trim, filter, text and a marker.
    must(
        &mut state,
        "seek",
        &json!({ "time": 2 * FRAME }).to_string(),
    );
    let result = must(
        &mut state,
        "split_at_playhead",
        &json!({ "clip": clip.0 }).to_string(),
    );
    let right = Id(result.created[0]);
    must(
        &mut state,
        "trim_clip",
        &json!({ "clip": right.0, "edge": "tail", "delta": -FRAME }).to_string(),
    );
    must(
        &mut state,
        "apply_filter",
        &json!({ "clip": clip.0, "filter": "mono" }).to_string(),
    );
    must(
        &mut state,
        "add_text",
        &json!({ "text": "Doomed" }).to_string(),
    );
    must(
        &mut state,
        "add_marker",
        &json!({ "label": "doomed", "time": FRAME, "color": "#3366ff" }).to_string(),
    );
    assert_eq!(state.project().clip_count(), 3);
    assert_eq!(state.project().markers.len(), 1);

    // Each of the five edits is exactly one history step; undoing them (and only them, the
    // import before them stays) restores the project.
    let edited: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
    assert_eq!(edited.undo_count - baseline.undo_count, 5);
    for _ in 0..5 {
        assert!(state.undo().unwrap());
    }
    let history: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
    assert_eq!(history.undo_count, baseline.undo_count);
    assert_eq!(history.redo_count, 5, "the edits are redoable again");

    assert_eq!(
        state.snapshot_json(),
        before,
        "undo did not restore the project"
    );
    assert_eq!(state.project().clip_count(), 1);
    assert_eq!(state.project().markers.len(), 0);
    assert_eq!(state.project().assets.len(), 1);
}

// ---------------------------------------------------------------------------------------------- 5

/// The playhead moves on exact frame boundaries at 30 fps, dragging snaps to clip edges only
/// while snapping is on, and zoom clamps to its limits.
#[test]
fn playhead_and_snapping() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");

    let mut state = new_state();
    stored_project(&mut state, "Snapping", &folder);
    import_video_clip(&mut state, tmp.path(), 12);

    // seek and step_frames are exact frame arithmetic, never float seconds.
    state.seek_frame(7).unwrap();
    assert_eq!(state.playhead(), Ticks(7 * FRAME));
    state.step_frames(3).unwrap();
    assert_eq!(state.playhead(), Ticks(10 * FRAME));
    state.step_frames(-4).unwrap();
    assert_eq!(state.playhead(), Ticks(6 * FRAME));
    state.seek(Ticks(-1)).unwrap();
    assert_eq!(state.playhead(), Ticks::ZERO, "negative time clamps to 0");

    // Jumping lands on the clip's edges.
    let end = state.duration();
    state.seek(Ticks::ZERO).unwrap();
    state.jump_to_edge(true).unwrap();
    assert_eq!(state.playhead(), end);
    state.jump_to_edge(false).unwrap();
    assert_eq!(state.playhead(), Ticks::ZERO);
    state.seek(Ticks(end.0 * 4)).unwrap();
    assert_eq!(state.playhead(), end, "time beyond the timeline clamps");

    // The snap tolerance is zoom-dependent: 8 screen pixels at 100 pps.
    state.set_zoom(100.0).unwrap();
    assert_eq!(state.snap_tolerance(), Ticks(56_448_000));

    // A drag near an edge is pulled to it; mid-timeline and snapping-off are untouched.
    state.set_snapping(true);
    assert_eq!(state.snapped(Ticks(end.0 - 1_000_000), &[]), end);
    assert_eq!(state.snapped(Ticks(3_000_000), &[]), Ticks::ZERO);
    assert_eq!(state.snapped(Ticks(60_000_000), &[]), Ticks(60_000_000));
    state.set_snapping(false);
    assert_eq!(state.snapped(Ticks(3_000_000), &[]), Ticks(3_000_000));
    state.set_snapping(true);

    // Zoom clamps to its limits and refuses nonsense.
    state.set_zoom(0.001).unwrap();
    assert!(close(state.pps(), MIN_PPS));
    state.set_zoom(1.0e12).unwrap();
    assert!(close(state.pps(), MAX_PPS));
    assert!(state.set_zoom(f64::NAN).is_err());
    assert!(
        close(state.pps(), MAX_PPS),
        "the failed zoom changed nothing"
    );

    // Playback runs on the silent clock: play and pause only flip the transport.
    state.play().expect("play");
    assert!(state.is_playing());
    state.pause();
    assert!(!state.is_playing());
}

// ---------------------------------------------------------------------------------------------- 6

/// Requesting two pictures back to back: the first is stale by the time the worker sees it.
/// Whichever way the race resolves, only the newest generation can be the published one, and
/// both requests are accounted for in the preview's stats.
#[test]
fn frame_provider_cancellation() {
    let mut state = new_state();

    let first = state.request_preview().expect("a generation");
    let second = state.request_preview().expect("a generation");
    assert!(second > first, "generations advance");
    assert_eq!(state.preview().latest_generation(), second);

    // Waiting for the stale generation returns quickly: either it won the race and published,
    // or the newest one did (wait_for answers with any picture of at least that generation).
    let stale = state
        .preview()
        .wait_for(first, Duration::from_secs(10))
        .expect("a picture covers the stale generation");
    assert!(stale.generation >= first);

    let newest = state
        .preview()
        .wait_for(second, Duration::from_secs(10))
        .expect("the newest picture");
    assert!(newest.generation >= second);
    assert!(
        newest.frame.is_ok(),
        "preview render failed: {:?}",
        newest.frame.as_ref().err()
    );
    assert_eq!(
        state.preview().latest().unwrap().generation,
        newest.generation
    );

    // Both requests settled: the stale one was rendered, skipped (dropped before rendering) or
    // discarded (rendered but overtaken); the newest one was always rendered.
    let stats = state.preview().stats();
    assert_eq!(stats.requested, 2);
    assert!(stats.rendered >= 1);
    assert_eq!(
        stats.rendered + stats.skipped + stats.discarded,
        2,
        "every request is accounted for exactly once"
    );
}

// ---------------------------------------------------------------------------------------------- 7

/// A crash is a session that dies without saving: the journal in `autosave/` still holds every
/// applied operation, a fresh session on the same folder reports it, and recovery replays the
/// edits. Discarding instead leaves the saved file untouched.
#[test]
fn autosave_and_recover() {
    let tmp = tempfile::tempdir().unwrap();

    // A session that edits and "crashes" (is dropped without save_project).
    let make_crash = |folder: &Path, name: &str| {
        let mut state = new_state();
        stored_project(&mut state, name, folder);
        import_video_clip(&mut state, tmp.path(), 5);
        must(
            &mut state,
            "add_marker",
            &json!({ "label": "note", "time": FRAME }).to_string(),
        );
        assert!(state.is_dirty(), "the edits never reached project.json");
        // Dropped here without save_project: the lock goes, the journal stays.
    };

    // Recovering: three journal operations (import, add to timeline, marker).
    let folder = tmp.path().join("recover");
    make_crash(&folder, "Recover");
    let mut state = new_state();
    let summary = state
        .open_project(&folder, false)
        .expect("open the crashed folder");
    assert_eq!(summary.recoverable_ops, 3);
    assert_eq!(state.recovery_pending(), 3);
    assert!(summary.missing_media.is_empty());
    assert!(!summary.journal_damaged);

    // While the journal waits, the store refuses edits (they could not be replayed).
    let refused = call(
        &mut state,
        "add_marker",
        &json!({ "label": "pending" }).to_string(),
    );
    assert!(!refused.ok, "edits must wait for recover or discard");

    let report = state.recover_project().expect("recover");
    assert_eq!(report.applied, 3);
    assert!(!report.journal_damaged);
    assert!(!report.stopped_early);
    assert_eq!(state.recovery_pending(), 0);
    assert_eq!(state.project().assets.len(), 1);
    assert_eq!(state.project().timeline.main.clips.len(), 1);
    assert_eq!(state.project().markers.len(), 1);
    assert_eq!(state.project().markers[0].label, "note");
    assert_eq!(state.project().markers[0].time, Ticks(FRAME));
    // The session is editable again.
    must(
        &mut state,
        "add_marker",
        &json!({ "label": "after" }).to_string(),
    );
    assert_eq!(state.project().markers.len(), 2);

    // Discarding: the same crash, the journal thrown away, the saved file untouched.
    let folder = tmp.path().join("discard");
    make_crash(&folder, "Discard");
    let mut state = new_state();
    let summary = state
        .open_project(&folder, false)
        .expect("open the crashed folder");
    assert_eq!(summary.recoverable_ops, 3);
    state.discard_recovery().expect("discard");
    assert_eq!(state.recovery_pending(), 0);
    assert_eq!(state.project().assets.len(), 0);
    assert_eq!(state.project().clip_count(), 0);
    assert_eq!(state.project().markers.len(), 0);
    must(
        &mut state,
        "add_marker",
        &json!({ "label": "fresh" }).to_string(),
    );
    assert_eq!(state.project().markers.len(), 1);
}

// ---------------------------------------------------------------------------------------------- 8

/// Every action answers a typed error for hostile arguments, and a failed action never
/// changes the project. One row per action family; the actions that take no arguments and
/// cannot fail (nothing to validate, no state to refuse) are asserted to succeed instead.
#[test]
fn every_action_errors_typed() {
    let tmp = tempfile::tempdir().unwrap();

    // A folder that already holds a project, for save_project_as to collide with.
    let taken = tmp.path().join("taken");
    {
        let mut other = new_state();
        stored_project(&mut other, "Taken", &taken);
    }

    let mut state = new_state(); // a scratch project: no folder yet, empty timeline.

    // A config directory whose recent-list cannot be written back: the seeded entry makes
    // forget_recent call store(), and the `.part` path being a directory makes it fail.
    let config = tmp.path().join("cfg");
    fs::create_dir(&config).unwrap();
    let forget_me = tmp.path().join("old");
    fs::write(
        config.join("recent-projects.json"),
        json!({ "projects": [{ "path": forget_me.display().to_string(), "name": "Old" }] })
            .to_string(),
    )
    .unwrap();
    fs::create_dir(config.join("recent-projects.json.part")).unwrap();
    state.set_config_dir(Some(config));

    let missing = tmp.path().join("definitely-not-here");
    let bogus_out = tmp.path().join("out.bogus");
    let rows: Vec<(&str, String)> = vec![
        // session
        ("new_project", json!({}).to_string()), // missing width
        (
            "open_project",
            json!({ "folder": missing.display().to_string() }).to_string(),
        ),
        ("save_project", String::new()), // a scratch project has no folder
        (
            "save_project_as",
            json!({ "folder": taken.display().to_string() }).to_string(),
        ),
        ("undo_turn", json!({ "turn": "never" }).to_string()),
        (
            "restore_version",
            json!({ "version": "../project" }).to_string(),
        ),
        ("look_at_draft", json!({ "draft": 5 }).to_string()), // there are no drafts
        ("accept_draft", json!({ "draft": 5 }).to_string()),
        ("discard_draft", json!({ "draft": 5 }).to_string()),
        ("recover_project", String::new()),  // nothing to recover
        ("discard_recovery", String::new()), // nothing to discard
        (
            "forget_recent",
            json!({ "folder": forget_me.display().to_string() }).to_string(),
        ),
        // selection
        (
            "select",
            json!({ "clips": [1], "mode": "sideways" }).to_string(),
        ),
        ("select_track", json!({ "track": 999_999 }).to_string()),
        // transport and view
        ("play", String::new()), // the timeline is empty
        ("toggle_play", String::new()),
        ("seek", json!({ "time": "abc" }).to_string()), // a string where ticks go
        ("seek", json!({ "time": 1.5 }).to_string()),   // fractional ticks
        ("seek_frame", json!({ "frame": "x" }).to_string()),
        ("step_frames", json!({ "frames": "x" }).to_string()),
        ("jump_to_edge", json!({ "forward": "maybe" }).to_string()),
        (
            "set_loop",
            json!({ "enabled": true, "start": -1, "end": 1 }).to_string(),
        ), // < 0
        ("set_snapping", json!({ "on": "maybe" }).to_string()),
        ("set_zoom", json!({ "pps": 0 }).to_string()),
        ("zoom_by", json!({ "factor": -1 }).to_string()),
        ("zoom_to_fit", json!({ "width": -5 }).to_string()),
        ("set_preview_scale", json!({ "scale": 5 }).to_string()),
        // project
        ("rename_project", json!({ "name": 7 }).to_string()), // a number where text goes
        ("set_project_kind", json!({ "kind": "poster" }).to_string()),
        ("look_at", json!({ "x": 0 }).to_string()), // no still is open
        (
            "set_canvas",
            json!({ "width": "a", "height": 10 }).to_string(),
        ),
        (
            "set_color",
            json!({ "color": { "range": "brightest" } }).to_string(),
        ),
        ("try_color", json!({ "color": 5 }).to_string()),
        ("set_scopes", json!({ "on": 5 }).to_string()),
        ("set_hdr_view", json!({ "window": 5 }).to_string()),
        ("set_aspect", json!({ "preset": "bogus" }).to_string()),
        (
            "set_background",
            json!({ "background": "nope" }).to_string(),
        ),
        ("set_magnet", json!({ "on": 3 }).to_string()),
        // assets
        (
            "licence_text",
            json!({ "file": "../../etc/passwd" }).to_string(),
        ), // not in the index
        ("import_media", json!({ "paths": [42] }).to_string()),
        (
            "import_bundled",
            json!({ "key": "unknown/key" }).to_string(),
        ),
        ("remove_asset", json!({ "asset": -1 }).to_string()), // a negative id
        ("asset_waveform", json!({ "asset": 999_999 }).to_string()),
        ("clip_waveform", json!({ "clip": 999_999 }).to_string()),
        // tracks
        ("add_track", json!({ "kind": "sideways" }).to_string()),
        ("remove_track", json!({ "track": 999_999 }).to_string()),
        (
            "reorder_track",
            json!({ "track": 999_999, "index": 0 }).to_string(),
        ),
        (
            "set_track_switch",
            json!({ "track": 999_999, "switch": "locked", "on": true }).to_string(),
        ),
        // clips
        ("add_to_timeline", json!({ "asset": 999_999 }).to_string()),
        ("add_text", json!({ "preset": "bogus" }).to_string()),
        ("add_sticker", json!({ "asset": 999_999 }).to_string()),
        ("split_at_playhead", String::new()), // no clip under the playhead
        ("delete_clips", json!({ "clips": [] }).to_string()), // an empty ids array
        ("duplicate_clips", json!({ "clips": [] }).to_string()),
        (
            "trim_clip",
            json!({ "clip": 999_999, "edge": "tail", "delta": 1 }).to_string(),
        ),
        (
            "move_clip",
            json!({ "clip": 999_999, "start": 0 }).to_string(),
        ),
        // properties
        (
            "set_property",
            json!({ "clip": 999_999, "path": "opacity", "value": 1 }).to_string(),
        ),
        ("get_property", json!({ "path": "not-a-path" }).to_string()),
        ("set_keyframe", json!({ "path": "bogus" }).to_string()),
        ("remove_keyframe", json!({ "path": "bogus" }).to_string()),
        ("toggle_keyframe", json!({ "path": "bogus" }).to_string()),
        (
            "move_clips",
            json!({ "clips": [999_999], "delta": 1 }).to_string(),
        ),
        ("group_clips", String::new()), // nothing is selected
        ("ungroup_clip", json!({ "clip": 999_999 }).to_string()),
        // looks
        (
            "set_lut",
            json!({ "clip": 999_999, "lut": 999_999 }).to_string(),
        ),
        (
            "set_lut_colors",
            json!({ "lut": 999_999, "colors": { "input": "hlg" } }).to_string(),
        ),
        ("set_curves", json!({ "curves": { "hue": [] } }).to_string()),
        (
            "set_hsl",
            json!({ "shift": { "range": "beige" } }).to_string(),
        ),
        ("pick_color", json!({ "x": "left", "y": 0 }).to_string()),
        ("colors_around", json!({ "x": "left", "y": 0 }).to_string()),
        ("start_color_pick", String::new()), // nothing is selected
        ("apply_filter", json!({ "filter": "bogus" }).to_string()),
        ("remove_filter", String::new()), // nothing is selected
        ("add_effect", json!({ "effect": "bogus" }).to_string()),
        ("remove_effect", json!({ "uid": 1 }).to_string()),
        (
            "reorder_effect",
            json!({ "uid": 1, "index": 0 }).to_string(),
        ),
        (
            "set_transition",
            json!({ "edge": "sideways", "kind": "fade" }).to_string(),
        ),
        (
            "remove_transition",
            json!({ "edge": "sideways" }).to_string(),
        ),
        (
            "set_animation",
            json!({ "slot": "bogus", "animation": "fade" }).to_string(),
        ),
        ("remove_animation", json!({ "slot": "bogus" }).to_string()),
        (
            "set_camera_move",
            json!({ "preset": "push_in" }).to_string(),
        ),
        ("remove_camera_move", String::new()),
        ("set_mask", json!({ "shape": "bogus" }).to_string()),
        ("remove_mask", String::new()),
        ("set_chroma_key", json!({ "color": "nope" }).to_string()),
        ("remove_chroma_key", String::new()),
        // speed, audio
        ("set_speed", json!({ "rate": "fast" }).to_string()),
        ("reverse", json!({ "on": "maybe" }).to_string()),
        ("freeze_frame", String::new()), // no clip under the playhead
        ("extract_audio", String::new()), // nothing is selected
        // markers
        ("add_marker", json!({ "time": "abc" }).to_string()),
        ("add_pin", json!({ "text": " " }).to_string()),
        ("set_pin", json!({ "pin": 999_999 }).to_string()),
        ("remove_pin", json!({ "pin": 999_999 }).to_string()),
        // stills
        ("add_still", json!({ "purpose": "nobody" }).to_string()),
        ("copy_still", json!({ "still": 999_999 }).to_string()),
        ("set_still", json!({ "still": 999_999 }).to_string()),
        (
            "translate_still",
            json!({ "still": 999_999, "language": "de", "words": [] }).to_string(),
        ),
        ("remove_still", json!({ "still": 999_999 }).to_string()),
        ("open_still", json!({ "still": 999_999 }).to_string()),
        ("find_moments", String::new()), // the timeline is empty
        ("export_stills", json!({ "folder": "/x" }).to_string()), // there are none
        (
            "move_marker",
            json!({ "marker": 999_999, "time": 0 }).to_string(),
        ),
        ("remove_marker", json!({ "marker": 999_999 }).to_string()),
        // captions
        ("import_captions", json!({}).to_string()), // neither text nor path
        ("export_captions", json!({ "format": "bogus" }).to_string()),
        ("export_timeline", String::new()), // no path
        // library
        ("search_library", json!({ "kind": 5 }).to_string()),
        (
            "add_from_library",
            json!({ "key": "sfx/bogus" }).to_string(),
        ),
        (
            "listen_to_library",
            json!({ "key": "sfx/bogus" }).to_string(),
        ),
        ("set_favourite", String::new()),
        ("set_library_folder", String::new()),
        ("suggest_sounds", String::new()), // nothing happens anywhere
        ("set_credit", json!({ "asset": 999_999 }).to_string()),
        ("add_cue", json!({ "text": "x", "lane": 999 }).to_string()), // lane out of range
        (
            "update_cue",
            json!({ "cue": 999_999, "text": "x" }).to_string(),
        ),
        ("remove_all_captions", String::new()), // there are no captions
        ("attach_captions", "{}".to_owned()),   // none to attach
        ("link_clips", String::new()),          // nothing is selected
        ("unlink_clips", json!({ "clips": [999_999] }).to_string()),
        ("sync_link", json!({ "clip": 999_999 }).to_string()),
        ("make_group", json!({ "clips": [999_999] }).to_string()),
        ("release_group", String::new()),
        ("set_follow", json!({ "marker": 999_999 }).to_string()),
        // prompter
        ("set_brief", json!({ "aspect": "7:3" }).to_string()),
        // brand kit
        ("use_kit", json!({ "kit": "no such" }).to_string()),
        ("set_brand", json!({ "brand": { "name": 1 } }).to_string()),
        ("save_kit", String::new()), // the project has none
        ("delete_kit", json!({ "kit": "own:../x" }).to_string()),
        ("import_kit", json!({ "path": "/no/such" }).to_string()),
        ("export_kit", json!({ "path": "/no/such/x" }).to_string()),
        ("set_default_kit", json!({ "kit": "no such" }).to_string()),
        ("suggest_palette", json!({ "asset": 999_999 }).to_string()),
        ("add_chart", json!({ "data": "no numbers" }).to_string()),
        ("chart", String::new()), // nothing is selected
        ("set_chart", json!({ "set": { "colour": 1 } }).to_string()),
        ("set_teleprompter", json!({ "speed": 2_001 }).to_string()), // faster than the cap
        ("run_teleprompter", json!({ "play": "yes" }).to_string()),
        ("set_project_library", String::new()),
        (
            "delete_project",
            json!({ "folder": "/nowhere" }).to_string(),
        ),
        // smart
        (
            "start_smart",
            json!({ "tool": "stabilize", "clip": 999_999 }).to_string(),
        ),
        ("cancel_smart", String::new()), // nothing is running
        ("follow_motion", json!({ "overlay": 999_999 }).to_string()),
        ("auto_cut", json!({ "music": 999_999 }).to_string()),
        ("beat_markers", json!({ "clip": 999_999 }).to_string()),
        ("remove_silences", json!({ "clip": 999_999 }).to_string()),
        ("mark_silences", json!({ "clip": 999_999 }).to_string()),
        ("mark_scenes", json!({ "clip": 999_999 }).to_string()),
        ("attach_track", json!({}).to_string()),
        ("stabilize", json!({ "clip": 999_999 }).to_string()),
        ("start_import", json!({ "paths": [] }).to_string()),
        ("cancel_import", "{}".to_owned()),
        ("deflicker", json!({ "clip": 999_999 }).to_string()),
        ("slowmo", json!({ "clip": 999_999 }).to_string()),
        (
            "color_match",
            json!({ "clip": 999_999, "reference": 999_999 }).to_string(),
        ),
        ("auto_reframe", json!({ "clip": 999_999 }).to_string()),
        ("living_photo", json!({ "clip": 999_999 }).to_string()),
        ("put_on_device", json!({ "clip": 999_999 }).to_string()),
        ("find_shorts", json!({ "asset": 999_999 }).to_string()),
        (
            "add_short",
            json!({ "asset": 999_999, "start": 0, "end": 1 }).to_string(),
        ),
        (
            "set_cutout",
            json!({ "clip": 999_999, "on": false }).to_string(),
        ),
        ("transcribe", json!({ "asset": 999_999 }).to_string()),
        ("cancel_transcription", String::new()),
        // inside of a graphic: none is open
        ("open_graphic", String::new()),
        ("select_under", String::new()),
        ("pick_node", json!({ "x": 1, "y": 1 }).to_string()),
        (
            "pick_nodes",
            json!({ "x": 1, "y": 1, "x2": 2, "y2": 2 }).to_string(),
        ),
        ("select_nodes", json!({ "nodes": [1] }).to_string()),
        ("step_node", String::new()),
        ("leave_group", String::new()),
        (
            "start_drag",
            json!({ "grip": "move", "x": 1, "y": 1 }).to_string(),
        ),
        ("drag_to", json!({ "x": 1, "y": 1 }).to_string()),
        ("nudge_nodes", json!({ "dx": 1, "dy": 1 }).to_string()),
        ("arrange_nodes", json!({ "how": "left" }).to_string()),
        ("move_layer", json!({ "node": 1 }).to_string()),
        ("set_layer", json!({ "node": 1, "set": {} }).to_string()),
        ("add_picture", json!({ "asset": 1 }).to_string()),
        ("open_mark", String::new()),
        ("mark", json!({ "with": "frame" }).to_string()),
        ("mark_back", String::new()),
        ("show_result", json!({ "node": 1, "asset": 1 }).to_string()),
        (
            "draw_node",
            json!({ "tool": "teapot", "x": 1, "y": 1, "x2": 2, "y2": 2 }).to_string(),
        ),
        ("draw_path", json!({ "points": [] }).to_string()),
        ("pen_end", json!({ "x": 1 }).to_string()),
        ("open_points", json!({}).to_string()),
        ("pick_point", json!({ "x": 1, "y": 1 }).to_string()),
        (
            "pick_points",
            json!({ "x": 1, "y": 1, "x2": 2, "y2": 2 }).to_string(),
        ),
        ("add_point", json!({ "x": 1, "y": 1 }).to_string()),
        (
            "nudge_handle",
            json!({ "side": "up", "dx": 1, "dy": 1 }).to_string(),
        ),
        ("edit_points", json!({ "how": "delete" }).to_string()),
        ("open_crop", String::new()), // no graphic is open
        ("crop_photo", json!({ "left": 0.1 }).to_string()),
        ("turn_photo", String::new()),
        ("flip_photo", String::new()),
        ("level_photo", json!({ "degrees": 1 }).to_string()),
        (
            "place_part",
            json!({ "part": 0, "x": 1, "y": 1 }).to_string(),
        ),
        ("open_brush", json!({ "for": "layer" }).to_string()),
        ("open_pick", String::new()), // no model, and nothing is open
        ("pick_at", json!({ "x": 1, "y": 1 }).to_string()),
        (
            "pick_in",
            json!({ "x": 1, "y": 1, "to_x": 9, "to_y": 9 }).to_string(),
        ),
        ("pick_back", String::new()),
        ("use_pick", json!({ "as": "layer" }).to_string()),
        ("copy_as", json!({ "format": "svg" }).to_string()),
        ("still_to_video", String::new()),
        ("paste_svg", json!({ "text": "" }).to_string()),
        ("add_page", json!({ "html": "<script>" }).to_string()),
        ("page_words_at", json!({ "x": 1, "y": 1 }).to_string()),
        ("set_page", json!({ "html": "<p>" }).to_string()),
        ("add_ready_page", json!({ "page": "none" }).to_string()),
        ("paste_page", json!({ "text": "" }).to_string()),
        ("page_to_layers", json!({ "clip": 999_999 }).to_string()),
        (
            "save_page",
            json!({ "clip": 999_999, "path": bogus_out.display().to_string() }).to_string(),
        ),
        (
            "import_page",
            json!({ "path": missing.display().to_string() }).to_string(),
        ),
        (
            "set_page_element",
            json!({ "element": "title", "html": "" }).to_string(),
        ),
        ("brush_stroke", json!({ "points": [[1, 1, 1]] }).to_string()),
        ("take_from", json!({ "x": 1, "y": 1 }).to_string()),
        ("clear_brush", String::new()),
        ("turn_brush_over", String::new()),
        (
            "edit_gradient",
            json!({ "path": "fill", "how": "remove" }).to_string(),
        ),
        ("to_path", json!({}).to_string()),
        ("set_node", json!({ "path": "x", "value": 1 }).to_string()),
        ("toggle_node_key", json!({ "path": "x" }).to_string()),
        ("style_words", json!({ "from": 0, "to": 1 }).to_string()),
        (
            "add_motion",
            json!({ "preset": "fade", "slot": "in" }).to_string(),
        ),
        ("set_motion", json!({ "animation": 1 }).to_string()),
        ("remove_motion", json!({ "animation": 1 }).to_string()),
        ("add_template", json!({ "template": "no such" }).to_string()),
        ("controls", String::new()),
        ("set_control", json!({ "name": "Headline" }).to_string()),
        ("detach_template", String::new()),
        ("save_template", json!({ "name": "" }).to_string()),
        (
            "delete_template",
            json!({ "template": "own:../x" }).to_string(),
        ),
        ("import_template", json!({ "path": "/no/such" }).to_string()),
        (
            "export_template",
            json!({ "path": "/no/such/x" }).to_string(),
        ),
        (
            "start_batch",
            json!({ "table": "/no/such", "output": "/no/such" }).to_string(),
        ),
        (
            "save_batch_table",
            json!({ "path": "/no/such/x" }).to_string(),
        ),
        ("generate_proxies", String::new()),
        ("cancel_proxies", String::new()),
        ("check_edit", String::new()),      // the timeline is empty
        ("start_dictation", String::new()), // no speech model
        ("stop_dictation", String::new()),
        ("start_voiceover", String::new()),
        ("stop_voiceover", String::new()),
        ("cancel_voiceover", String::new()),
        // models
        ("model_offer", json!({ "models": ["none"] }).to_string()),
        (
            "save_vector",
            json!({ "clip": 999_999, "path": bogus_out.display().to_string() }).to_string(),
        ),
        (
            "import_vector",
            json!({ "path": missing.display().to_string() }).to_string(),
        ),
        (
            "download_models",
            json!({ "models": ["u2netp"], "bytes": 1, "hosts": [] }).to_string(),
        ),
        ("cancel_download", json!({ "model": "u2netp" }).to_string()),
        ("delete_model", json!({ "model": "u2netp" }).to_string()),
        // export
        (
            "start_export",
            json!({ "output": bogus_out.display().to_string() }).to_string(),
        ),
        ("cancel_export", String::new()), // no export is running
        // dispatch itself
        ("definitely_not_an_action", String::new()), // unknown action name
        ("seek", "{not json".to_owned()),            // arguments are not valid JSON
        ("seek", "[1, 2]".to_owned()),               // arguments are not an object
        // shortcuts
        (
            "rebind_shortcut",
            json!({ "action": "definitely_not_an_action", "keys": ["Ctrl+G"] }).to_string(),
        ),
        (
            "rebind_shortcut",
            json!({ "action": "split", "keys": ["Not+A+Key"] }).to_string(),
        ),
        (
            "rebind_shortcut",
            json!({ "action": "split", "keys": [5] }).to_string(),
        ),
        // caption cue operations
        ("add_cue", json!({ "start": "abc" }).to_string()),
        ("update_cue", json!({ "cue": 999_999 }).to_string()),
        ("remove_cue", json!({ "cue": 999_999 }).to_string()),
        ("split_cue", json!({ "cue": 999_999 }).to_string()),
        ("merge_cues", json!({ "cue": 999_999 }).to_string()),
        ("style_cues", String::new()),
    ];

    for (name, args) in &rows {
        let revision = state.revision();
        let result = call(&mut state, name, args);
        assert!(!result.ok, "{name} with {args} unexpectedly succeeded");
        assert!(
            result.error.as_ref().is_some_and(|e| !e.is_empty()),
            "{name} with {args} returned no error message"
        );
        assert!(
            result.created.is_empty(),
            "{name} with {args} created something anyway"
        );
        assert_eq!(
            state.revision(),
            revision,
            "the failed {name} changed the project"
        );
        assert!(state.last_error().is_some_and(|e| !e.is_empty()));
    }
    // The actions that take no arguments and have no failure path cannot produce a typed
    // error; they are covered by asserting they succeed on the same state.
    let never_fails = [
        "close_check",
        "close_moments",
        "still_purposes",
        "pages",
        "versions",
        "drafts",
        "undo",
        "redo",
        "begin_gesture",
        "end_gesture",
        "clear_selection",
        "select_all",
        "pause",
        "recent_projects",
        "bundled_assets",
        "licences",
        "discard_changes",
        "fonts",
        "shortcuts",
        "reset_shortcuts",
        "set_use_proxies",
        "close_dictation",
        "export_colors",
        "used_colors",
        "close_brush",
        "close_pick",
        "close_mark",
        "unused_results",
        "delete_unused_results",
        "close_crop",
        "show_original",
        "kits",
        "credits",
        "templates",
        "close_graphic",
        "close_points",
        "end_drag",
        "try_motion",
    ];
    for action in ACTIONS {
        assert!(
            rows.iter().any(|(name, _)| name == action) || never_fails.contains(action),
            "{action} is not covered"
        );
    }
    for name in never_fails {
        must(&mut state, name, "");
    }
}
/// The Included-library catalog resolves generated assets through the regular import path;
/// imports are registered as project assets and are undoable like user-selected media.
#[test]
fn bundled_assets_import_through_the_validated_undoable_path() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Included assets", &folder);

    let catalog = must(&mut state, "bundled_assets", "");
    assert_eq!(catalog.data["installed"], true);
    assert_eq!(catalog.data["packs"].as_array().unwrap().len(), 2);

    for (key, kind) in [
        ("luts/warm-gold", reframe_core::AssetKind::Lut),
        ("sfx/ding", reframe_core::AssetKind::Audio),
        ("stickers/star", reframe_core::AssetKind::Image),
    ] {
        let imported = must(
            &mut state,
            "import_bundled",
            &json!({ "key": key }).to_string(),
        );
        assert_eq!(imported.created.len(), 1, "{key}");
        let asset = state.project().assets.last().unwrap();
        assert_eq!(asset.kind, kind, "{key}");
        assert!(folder.join(&asset.path).is_file(), "{key} was not copied");
        let id = asset.id;
        assert!(state.undo().unwrap(), "{key} import was not undoable");
        assert!(!state.project().assets.iter().any(|a| a.id == id));
        assert!(state.redo().unwrap(), "{key} import was not redoable");
    }

    let template = call(
        &mut state,
        "import_bundled",
        &json!({ "key": "templates/title-centre" }).to_string(),
    );
    assert!(!template.ok, "templates must not be treated as media");
}

// ---------------------------------------------------------------------------------------------- 9

/// Hostile imports never panic and never stop the good ones: a missing path, a folder and files
/// that hold no media are refused with a reason and leave nothing in the project, and a song in a
/// video container is imported as what it is.
#[test]
fn hostile_imports() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");

    let mut state = new_state();
    stored_project(&mut state, "Hostile", &folder);

    let good = write_test_video(tmp.path(), "good.mp4", 5);
    let garbage = tmp.path().join("garbage.mp4");
    fs::write(&garbage, b"this is definitely not an mp4 file").unwrap();
    let empty = tmp.path().join("empty.mp4");
    fs::write(&empty, b"").unwrap();
    let missing = tmp.path().join("missing.mp4");
    let a_dir = tmp.path().join("a-directory");
    fs::create_dir(&a_dir).unwrap();
    let song = tmp.path().join("song.mp4");
    export_audio(
        tmp.path().join("song.m4a"),
        &sine(48_000, 2, 24_000, 440.0, 0.5),
        &AudioFileSettings::new(AudioFormat::M4a, 48_000, 2),
    )
    .unwrap();
    fs::rename(tmp.path().join("song.m4a"), &song).unwrap();

    let bad = [missing, garbage, a_dir, empty];
    let mut sources = bad.to_vec();
    sources.extend([song, good]);
    let report = state
        .import_media(&sources)
        .expect("import_media never panics");
    let failed: Vec<&PathBuf> = report.failed.iter().map(|(p, _)| p).collect();
    assert_eq!(failed, bad.iter().collect::<Vec<_>>());
    for (path, message) in &report.failed {
        assert!(!message.is_empty(), "{path:?} failed without a message");
    }
    assert_eq!(report.imported.len(), 2, "the song and the video");
    let song = state.asset_info(report.imported[0]).expect("the song");
    assert_eq!(song.kind, reframe_core::AssetKind::Audio);
    assert!(song.error.is_none() && song.duration.0 > 0);
    let good = state.asset_info(report.imported[1]).expect("the video");
    assert!(good.error.is_none() && good.has_video && good.duration.0 > 0);
    assert_eq!(
        fs::read_dir(folder.join("media")).unwrap().count(),
        2,
        "refused files are not copied into the project"
    );
}

/// A font comes into the project like other media, unless its licence says it must not be copied.
#[test]
fn fonts_are_imported_when_their_licence_allows_it() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Fonts", &folder);
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../fx/tests/fonts/sinhala.ttf");
    let good = tmp.path().join("good.ttf");
    fs::copy(source, &good).unwrap();
    let mut bytes = fs::read(source).unwrap();
    let table = bytes.windows(4).position(|tag| tag == b"OS/2").unwrap();
    let at = u32::from_be_bytes(bytes[table + 8..table + 12].try_into().unwrap()) as usize;
    bytes[at + 9] = 2;
    let forbidden = tmp.path().join("forbidden.ttf");
    fs::write(&forbidden, bytes).unwrap();
    let garbage = tmp.path().join("garbage.ttf");
    fs::write(&garbage, b"not a font").unwrap();

    let report = state.import_media(&[forbidden, garbage, good]).unwrap();
    assert_eq!(report.failed.len(), 2);
    assert!(
        report.failed[0].1.contains("licence"),
        "{:?}",
        report.failed
    );
    assert_eq!(report.imported.len(), 1);
    assert_eq!(fs::read_dir(folder.join("media")).unwrap().count(), 1);

    let fonts = must(&mut state, "fonts", "{}").data;
    let families = fonts["families"].as_array().unwrap();
    assert!(families.contains(&json!("Noto Sans Sinhala")));
    let place = json!({ "asset": report.imported[0].0 }).to_string();
    assert!(!call(&mut state, "add_to_timeline", &place).ok);
}

#[test]
fn a_text_gets_a_box_and_a_weight() {
    let mut state = new_state();
    let title = json!({ "text": "Title" }).to_string();
    let clip = Id(*must(&mut state, "add_text", &title).created.last().unwrap());
    let set = |path: &str, value: Value| json!({ "path": path, "value": value }).to_string();
    // A height or smaller letters mean nothing without a width.
    for (path, value) in [
        ("text.box_height", json!(100)),
        ("text.box_shrink", json!(true)),
    ] {
        assert!(!call(&mut state, "set_property", &set(path, value)).ok);
    }
    for (path, value) in [
        ("text.box_width", json!(300)),
        ("text.box_height", json!(100)),
        ("text.box_shrink", json!(true)),
        ("text.weight", json!(550)),
        ("text.max_lines", json!(2)),
        ("text.balance", json!(true)),
    ] {
        must(&mut state, "set_property", &set(path, value));
    }
    let content = |state: &EditorState| {
        let clip = state.project().timeline.clip(clip).unwrap();
        let reframe_core::clip::ClipKind::Text(content) = &clip.kind else {
            panic!("a text");
        };
        content.clone()
    };
    let text = content(&state);
    let area = text.area.unwrap();
    assert_eq!((area.width, area.height), (300.0, Some(100.0)));
    assert_eq!(area.fit, reframe_core::graphic::TextFit::Shrink);
    assert_eq!(
        (text.weight, text.max_lines, text.balance),
        (550, Some(2), true)
    );
    must(&mut state, "set_property", &set("text.bold", json!(true)));
    assert_eq!(content(&state).weight, 700);
    must(&mut state, "set_property", &set("text.box_width", json!(0)));
    assert!(content(&state).area.is_none());
}

// ---------------------------------------------------------------------------------------------- 10

/// The recent-projects list: creating and opening projects moves them to the front, in a
/// config directory the caller chose; forget_recent drops an entry.
#[test]
fn recent_projects_flow() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    fs::create_dir(&config).unwrap();
    let alpha = tmp.path().join("alpha");
    let beta = tmp.path().join("beta");

    let mut state = new_state();
    state.set_config_dir(Some(config));
    assert!(state.recent_projects().is_empty());

    stored_project(&mut state, "Alpha", &alpha);
    stored_project(&mut state, "Beta", &beta);
    let recent = state.recent_projects();
    assert_eq!(recent.len(), 2, "both projects are remembered");
    assert_eq!(recent[0].path, beta, "most recent first");
    assert_eq!(recent[0].name, "Beta");
    assert_eq!(recent[1].path, alpha);
    assert_eq!(recent[1].name, "Alpha");

    // Opening a project puts it back at the front.
    state.open_project(&alpha, false).expect("reopen alpha");
    let recent = state.recent_projects();
    assert_eq!(recent[0].path, alpha);
    assert_eq!(recent.len(), 2);

    // Forgetting removes exactly that entry and returns what is left.
    let left = state.forget_recent(&beta).expect("forget");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].path, alpha);
    let recent = state.recent_projects();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].path, alpha);

    // A renamed project shows its new name once it is saved.
    must(
        &mut state,
        "rename_project",
        &json!({ "name": "Alpha 2" }).to_string(),
    );
    must(&mut state, "save_project", "{}");
    assert_eq!(state.recent_projects()[0].name, "Alpha 2");
    must(
        &mut state,
        "rename_project",
        &json!({ "name": "Alpha" }).to_string(),
    );
    must(&mut state, "save_project", "{}");

    // The published form carries the existence flag the UI greys entries with.
    let recent: Value = serde_json::from_str(&state.recent_json()).unwrap();
    assert_eq!(recent[0]["name"], json!("Alpha"));
    assert_eq!(recent[0]["exists"], json!(true));
}

#[test]
fn auto_duck_and_classical_vocal_modes_are_settable_and_undoable() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let mut state = new_state();
    must(
        &mut state,
        "new_project",
        &json!({
            "name": "Audio",
            "width": 64,
            "height": 36,
            "fps_num": 30,
            "fps_den": 1,
            "folder": folder.display().to_string(),
        })
        .to_string(),
    );
    let path = write_test_audio(tmp.path(), "tone.wav", 1.0);
    let imported = must(
        &mut state,
        "import_media",
        &json!({ "paths": [path.display().to_string()] }).to_string(),
    );
    let asset = imported.created[0];
    let added = must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": asset }).to_string(),
    );
    let clip = *added.created.last().unwrap();

    must(
        &mut state,
        "set_property",
        &json!({ "clip": clip, "path": "audio.duck", "value": true }).to_string(),
    );
    must(
        &mut state,
        "set_property",
        &json!({ "clip": clip, "path": "audio.duck.amount_db", "value": 18.0 }).to_string(),
    );
    must(
        &mut state,
        "set_property",
        &json!({ "clip": clip, "path": "audio.duck.attack", "value": 0.1 }).to_string(),
    );
    must(
        &mut state,
        "set_property",
        &json!({ "clip": clip, "path": "audio.duck.release", "value": 0.8 }).to_string(),
    );
    let audio = &state.project().clip(Id(clip)).unwrap().audio;
    let duck = audio.duck.unwrap();
    assert_eq!(duck.amount_db, 18.0);
    assert_eq!(duck.attack, Ticks(TICKS_PER_SECOND / 10));
    assert_eq!(duck.release, Ticks(TICKS_PER_SECOND * 8 / 10));
    must(&mut state, "undo", "{}");
    assert_eq!(
        state
            .project()
            .clip(Id(clip))
            .unwrap()
            .audio
            .duck
            .unwrap()
            .release,
        Ticks(TICKS_PER_SECOND * 2 / 5),
        "undo restores the previous release value"
    );

    must(
        &mut state,
        "set_property",
        &json!({ "clip": clip, "path": "audio.vocal_isolation", "value": "remove" }).to_string(),
    );
    assert_eq!(
        state
            .project()
            .clip(Id(clip))
            .unwrap()
            .audio
            .vocal_isolation,
        reframe_core::audio::VocalIsolation::Remove
    );
    must(&mut state, "undo", "{}");
    assert_eq!(
        state
            .project()
            .clip(Id(clip))
            .unwrap()
            .audio
            .vocal_isolation,
        reframe_core::audio::VocalIsolation::Off
    );
}

#[test]
fn a_track_switch_is_unsaved_work_and_undo_takes_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Switches", dir.path());
    import_video_clip(&mut state, dir.path(), 60);
    state.save_project().unwrap();
    assert!(!state.is_dirty());
    let track = state.project().timeline.main.id.0;
    must(
        &mut state,
        "set_track_switch",
        &format!(r#"{{"track":"{track}","switch":"hidden","on":true}}"#),
    );
    assert!(state.is_dirty());
    assert!(state.project().timeline.main.hidden);
    must(&mut state, "undo", "{}");
    assert!(!state.project().timeline.main.hidden);
    assert_eq!(state.project().timeline.main.clips.len(), 1);
}

#[test]
fn locked_track_refuses_trim_and_split_until_unlocked() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Locked", dir.path());
    let (_, clip) = import_video_clip(&mut state, dir.path(), 60);
    let track = state.project().timeline.main.id;
    must(
        &mut state,
        "set_track_switch",
        &format!(r#"{{"track":"{}","switch":"locked","on":true}}"#, track.0),
    );
    let trim = call(
        &mut state,
        "trim_clip",
        &format!(
            r#"{{"clip":"{}","edge":"tail","delta":"{}"}}"#,
            clip.0, -FRAME
        ),
    );
    assert!(!trim.ok);
    assert!(trim.error.unwrap().contains("locked"));
    must(
        &mut state,
        "seek",
        &format!(r#"{{"time":"{}"}}"#, FRAME * 20),
    );
    let split = call(
        &mut state,
        "split_at_playhead",
        &format!(r#"{{"clip":"{}"}}"#, clip.0),
    );
    assert!(!split.ok);
    assert!(split.error.unwrap().contains("locked"));
    must(
        &mut state,
        "set_track_switch",
        &format!(r#"{{"track":"{}","switch":"locked","on":false}}"#, track.0),
    );
    assert!(
        call(
            &mut state,
            "trim_clip",
            &format!(
                r#"{{"clip":"{}","edge":"tail","delta":"{}"}}"#,
                clip.0, -FRAME
            ),
        )
        .ok
    );
}

#[test]
fn analyzed_asset_waveform_is_published_on_timeline_clips() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Waveform", dir.path());
    let audio = write_test_audio(dir.path(), "tone.wav", 1.0);
    let imported = state.import_media(&[audio]).unwrap();
    let asset = imported.imported[0];
    must(
        &mut state,
        "add_to_timeline",
        &format!(r#"{{"asset":"{}","start":"0"}}"#, asset.0),
    );
    let mut ink = 0_u64;
    for _ in 0..20 {
        let snapshot: Value = serde_json::from_str(&state.timeline_json()).unwrap();
        // The audio clip lands on an audio track, not on the (first) main track.
        let clip = snapshot["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|track| track["clips"].as_array().cloned().unwrap_or_default())
            .find(|clip| clip["asset"].as_u64() == Some(asset.0))
            .expect("the imported asset has no timeline clip");
        if let Some(url) = clip["waveform"].as_str() {
            let id = format!("{}/0/64/64/32/ffffff", url.trim_start_matches("image://"));
            if let Ok(frame) = state.provider_hub().image(&id) {
                ink = frame
                    .data()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|px| u64::from(px[3]))
                    .sum();
                break;
            }
        }
        state.wait_for_event(Duration::from_millis(500));
        state.poll();
    }
    assert!(ink > 0, "the worker's waveform was not drawn");
}

#[test]
fn teleprompter_scroll_and_bilingual_caption_tracks_flow_through_session() {
    let mut state = new_state();
    must(
        &mut state,
        "add_text",
        &json!({"text": "timeline"}).to_string(),
    );
    must(
        &mut state,
        "set_teleprompter",
        &json!({
            "script": "Opening line\nSecond line\nThird line",
            "speed": 200,
            "font_size": 72.0,
            "mirror": true,
            "countdown_seconds": 0
        })
        .to_string(),
    );
    must(
        &mut state,
        "run_teleprompter",
        &json!({"time": (2 * TICKS_PER_SECOND).to_string(), "lines": 6}).to_string(),
    );
    let live: Value = serde_json::from_str(&state.teleprompter_live_json()).unwrap();
    assert_eq!(live["position_lines"], json!(4.0));
    assert_eq!(live["countdown_seconds"], json!(0));
    // Six lines on the screen at two a second: over after three seconds, whatever the timeline holds.
    assert_eq!(live["duration"], json!(3 * TICKS_PER_SECOND));
    must(
        &mut state,
        "run_teleprompter",
        &json!({"play": true, "time": (29 * TICKS_PER_SECOND / 10).to_string()}).to_string(),
    );
    assert!(state.prompter_playing());
    assert!(!state.is_playing(), "the timeline stands still");
    std::thread::sleep(Duration::from_millis(150));
    assert!(state.poll().teleprompter);
    assert!(!state.prompter_playing(), "it stops at the end");
    assert_eq!(state.prompter_time(), Ticks(3 * TICKS_PER_SECOND));
    must(
        &mut state,
        "run_teleprompter",
        &json!({"play": true}).to_string(),
    );
    assert!(
        state.prompter_time() < Ticks(TICKS_PER_SECOND),
        "and starts over"
    );
    assert!(state.project().teleprompter.mirror);
    assert_eq!(state.project().teleprompter.line_count(), 3);

    let srt = "1\n00:00:00,000 --> 00:00:01,000\nFirst language\n";
    must(
        &mut state,
        "import_captions",
        &json!({"text": srt, "format": "srt", "lane": 0, "language": "en"}).to_string(),
    );
    let srt_second = "1\n00:00:00,000 --> 00:00:01,000\nSegunda lengua\n";
    must(
        &mut state,
        "import_captions",
        &json!({"text": srt_second, "format": "srt", "lane": 1, "language": "es"}).to_string(),
    );
    assert_eq!(state.project().captions.cues.len(), 2);
    assert_eq!(state.project().captions.cues[0].lane, 0);
    assert_eq!(state.project().captions.cues[1].lane, 1);
    assert_eq!(
        state.project().captions.cues[1].language.as_deref(),
        Some("es")
    );
    assert!(state.project().captions.cues[1].style.is_some());

    let exports = tempfile::tempdir().unwrap();
    for lane in [0, 1] {
        let path = exports.path().join(format!("lane-{lane}.srt"));
        must(
            &mut state,
            "export_captions",
            &json!({"format": "srt", "lane": lane, "path": path.display().to_string()}).to_string(),
        );
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains(if lane == 0 {
            "First language"
        } else {
            "Segunda lengua"
        }));
        assert!(!text.contains(if lane == 0 {
            "Segunda lengua"
        } else {
            "First language"
        }));
    }

    must(&mut state, "undo", &json!({}).to_string());
    assert_eq!(state.project().captions.cues.len(), 1);
    must(&mut state, "redo", &json!({}).to_string());
    assert_eq!(state.project().captions.cues.len(), 2);

    let folder = tempfile::tempdir().unwrap();
    must(
        &mut state,
        "save_project_as",
        &json!({"folder": folder.path().display().to_string()}).to_string(),
    );
    let saved = fs::read_to_string(folder.path().join("project.json")).unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["format_version"], json!(reframe_core::FORMAT_VERSION));
    assert_eq!(
        saved["teleprompter"]["script"],
        json!("Opening line\nSecond line\nThird line")
    );
    assert_eq!(saved["captions"]["cues"][1]["lane"], json!(1));

    must(&mut state, "undo", &json!({}).to_string());
    assert_eq!(state.project().captions.cues.len(), 1);
    must(&mut state, "undo", &json!({}).to_string());
    assert!(state.project().captions.cues.is_empty());
    must(&mut state, "undo", &json!({}).to_string());
    assert_eq!(state.project().teleprompter.script, "");
}
fn write_tracking_video(dir: &Path, name: &str, frames: u32) -> PathBuf {
    let path = dir.join(name);
    let mut settings = EncodeSettings::new(64, 36, FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(10);
    let mut encoder = Encoder::create(&path, &settings).expect("create tracking video");
    for index in 0..frames {
        let cx = 16.0 + 18.0 * f64::from(index) / f64::from(frames - 1);
        let mut frame = Frame::new(64, 36).expect("tracking frame");
        for y in 0..36 {
            for x in 0..64 {
                let inside =
                    f64::from(x) >= cx - 7.0 && f64::from(x) < cx + 7.0 && (11..25).contains(&y);
                let pixel = if inside {
                    let value = if (x + y) % 2 == 0 { 145 } else { 85 };
                    [value, value, value, 255]
                } else {
                    [20, 20, 20, 255]
                };
                frame.set_pixel(x, y, pixel);
            }
        }
        encoder
            .push_video(&frame, i64::from(index))
            .expect("tracking frame");
    }
    encoder.finish().expect("finish tracking video");
    path
}

#[test]
fn attach_track_session_action_tracks_text_and_undoes() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("tracked-project");
    let mut state = new_state();
    stored_project(&mut state, "Tracking", &folder);
    let path = write_tracking_video(tmp.path(), "tracking.mp4", 30);
    let report = state.import_media(&[path]).expect("import tracking video");
    assert!(report.failed.is_empty());
    let target = must(
        &mut state,
        "add_to_timeline",
        &json!({"asset": report.imported[0].0}).to_string(),
    );
    let overlay = must(
        &mut state,
        "add_text",
        &json!({"text":"X","start":0,"duration":30 * FRAME}).to_string(),
    );
    assert_eq!(overlay.created.len(), 2);
    let overlay_id = overlay.created[1];
    let result = must(
        &mut state,
        "attach_track",
        &json!({
            "target": target.created[0],
            "overlay": overlay_id,
            "region": [9.0, 11.0, 14.0, 14.0],
            "start": 0,
        })
        .to_string(),
    );
    assert_eq!(result.data["keyframes"], 30);
    let project = serde_json::to_value(state.project()).expect("project JSON");
    let text_clip = project["timeline"]["overlay"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .find(|clip| clip["id"].as_u64() == Some(overlay_id))
        .unwrap();
    let keys = text_clip["keyframes"]["transform.position_x"]
        .as_array()
        .unwrap();
    assert_eq!(keys.len(), 30);
    for (index, key) in keys.iter().enumerate() {
        let expected = 18.0 * index as f64 / 29.0;
        assert_eq!(key["time"].as_i64(), Some(index as i64 * FRAME));
        assert!(
            (key["value"].as_f64().unwrap() - expected).abs() < 2.5,
            "frame {index} did not follow the moving square"
        );
    }
    assert!(state.undo().unwrap(), "attach_track must be one undo step");
    let project = serde_json::to_value(state.project()).expect("project after undo");
    let text_clip = project["timeline"]["overlay"][0]["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|clip| clip["id"].as_u64() == Some(overlay_id))
        .unwrap();
    assert!(
        text_clip.get("keyframes").is_none(),
        "undo must restore the text clip's original keyframe state"
    );
    let hostile = call(
        &mut state,
        "attach_track",
        &json!({
            "target": target.created[0],
            "overlay": overlay_id,
            "region": [-1.0, 11.0, 14.0, 14.0],
            "start": 0,
        })
        .to_string(),
    );
    assert!(!hostile.ok, "out-of-canvas tracking region was accepted");
}
// ---------------------------------------------------------------------------------------------- 11

/// The keyboard keymap through the session: rebinding and resetting as actions, the conflict
/// report naming the action that lost its key, the customization persisted to the config
/// directory, and a damaged file falling back to the defaults.
#[test]
fn keymap_rebinding_persists_and_survives_damage() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    fs::create_dir(&config).unwrap();

    let mut state = new_state();
    state.set_config_dir(Some(config.clone()));

    // The defaults are published as the snapshot QML dispatches against.
    let shortcuts: Value = serde_json::from_str(&state.shortcuts_json()).unwrap();
    assert_eq!(shortcuts["bindings"]["split"], json!(["Ctrl+B", "S"]));
    assert_eq!(shortcuts["bindings"]["play"], json!(["Space"]));
    let groups = shortcuts["groups"].as_array().unwrap();
    assert_eq!(
        groups.len(),
        5,
        "Playback, Editing, Timeline, Canvas and Project"
    );
    assert!(
        groups
            .iter()
            .all(|g| !g["items"].as_array().unwrap().is_empty())
    );

    // Rebinding without a conflict clears nothing and moves the keys.
    let result = must(
        &mut state,
        "rebind_shortcut",
        r#"{ "action": "split", "keys": ["Ctrl+G"] }"#,
    );
    assert_eq!(result.data["cleared"], json!([]));
    assert_eq!(state.shortcuts().sequences("split"), ["Ctrl+G"]);
    assert!(
        state.shortcuts().action_for("Ctrl+B").is_none(),
        "the old key is unbound"
    );

    // A conflict is stolen and the loser is named with its sheet label.
    let result = must(
        &mut state,
        "rebind_shortcut",
        r#"{ "action": "marker", "keys": ["Ctrl+Z"] }"#,
    );
    assert_eq!(result.data["cleared"][0]["id"], json!("undo"));
    assert_eq!(result.data["cleared"][0]["label"], json!("Undo"));
    assert!(state.shortcuts().sequences("undo").is_empty());

    // The customization persists; a fresh session loads it.
    let mut reopened = new_state();
    reopened.set_config_dir(Some(config.clone()));
    assert_eq!(reopened.shortcuts().sequences("split"), ["Ctrl+G"]);
    assert!(
        reopened.shortcuts().sequences("undo").is_empty(),
        "the stolen binding stays stolen"
    );

    // Resetting restores the defaults and a new session sees them.
    must(&mut state, "reset_shortcuts", "");
    assert_eq!(
        state.shortcuts(),
        &reframe_session::shortcuts::Keymap::defaults()
    );
    let mut reopened = new_state();
    reopened.set_config_dir(Some(config.clone()));
    assert_eq!(reopened.shortcuts().sequences("split"), ["Ctrl+B", "S"]);

    // A damaged keymap never stops the editor: the defaults hold.
    fs::write(config.join("keymap.json"), "{ definitely not json").unwrap();
    let mut hostile = new_state();
    hostile.set_config_dir(Some(config));
    assert_eq!(
        hostile.shortcuts(),
        &reframe_session::shortcuts::Keymap::defaults()
    );
}

// ---------------------------------------------------------------------------------------------- 11

/// Inspector workflows edit project state through the session dispatch and remain undoable,
/// render-affecting, and saveable without the Qt shell.
#[test]
fn clip_editing_panels_round_trip_render_and_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("clip-editing");
    let mut state = new_state();
    must(
        &mut state,
        "new_project",
        &json!({
            "name": "Clip editing",
            "width": 64,
            "height": 36,
            "fps_num": 30,
            "fps_den": 1,
            "folder": folder.display().to_string(),
        })
        .to_string(),
    );
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 8);
    must(
        &mut state,
        "select",
        &json!({"clips": [clip.0]}).to_string(),
    );

    must(&mut state, "set_aspect", r#"{"preset":"square1x1"}"#);
    must(
        &mut state,
        "set_background",
        r##"{"background":{"blur_main":{"radius":20}}}"##,
    );
    let project: Value = serde_json::from_str(&state.project_json()).unwrap();
    assert_eq!(
        (project["width"].as_u64(), project["height"].as_u64()),
        (Some(64), Some(64))
    );
    assert_eq!(project["background"]["blur_main"]["radius"], json!(20.0));

    must(
        &mut state,
        "set_transition",
        r#"{"edge":"tail","kind":"fade"}"#,
    );
    must(
        &mut state,
        "set_animation",
        r#"{"slot":"in","animation":"zoom"}"#,
    );
    let inspector: reframe_session::schema::InspectorJson =
        serde_json::from_str(&state.inspector_json()).unwrap();
    assert_eq!(
        inspector.transition_out.as_ref().map(|t| t.id.as_str()),
        Some("fade")
    );
    assert_eq!(
        inspector.animation_in.as_ref().map(|a| a.id.as_str()),
        Some("zoom")
    );
    let stage = inspector.stage.as_ref().unwrap();
    let clip_box = stage.clip.as_ref().unwrap();
    assert_eq!(
        (clip_box.x, clip_box.y, clip_box.width, clip_box.height),
        (32.0, 32.0, 64.0, 36.0)
    );
    must(
        &mut state,
        "set_property",
        r#"{"path":"transform.scale_x","value":2}"#,
    );
    must(
        &mut state,
        "set_property",
        r#"{"path":"transform.position_x","value":10}"#,
    );
    let transformed: Value = serde_json::from_str(&state.inspector_json()).unwrap();
    assert_eq!(transformed["stage"]["clip"]["x"], json!(42.0));
    assert_eq!(transformed["stage"]["clip"]["width"], json!(128.0));
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");
    let inspector: reframe_session::schema::InspectorJson =
        serde_json::from_str(&state.inspector_json()).unwrap();
    assert!(inspector.transition_out.is_none());
    assert!(inspector.animation_in.is_none());

    must(
        &mut state,
        "set_chroma_key",
        r##"{"color":"#00FF00","intensity":60,"shadow":12}"##,
    );
    must(&mut state, "set_mask", r#"{"shape":"circle"}"#);
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.feather","value":18}"#,
    );
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.expansion","value":7}"#,
    );
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.invert","value":true}"#,
    );
    let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
    assert_eq!(inspector["chroma_key"], json!(true));
    assert_eq!(inspector["mask"]["shape"], json!("circle"));
    assert_eq!(inspector["mask"]["invert"], json!(true));
    for (path, value) in [("mask.feather", 18.0), ("mask.expansion", 7.0)] {
        let property = inspector["sections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|section| section["properties"].as_array().unwrap())
            .find(|property| property["path"] == path)
            .unwrap();
        assert_eq!(property["value"], json!(value));
    }
    for _ in 0..5 {
        must(&mut state, "undo", "");
    }
    let inspector: reframe_session::schema::InspectorJson =
        serde_json::from_str(&state.inspector_json()).unwrap();
    assert!(!inspector.chroma_key);
    assert!(inspector.mask.is_none());
    must(&mut state, "set_mask", r#"{"shape":"rectangle"}"#);
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.roundness","value":0.4}"#,
    );
    let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
    assert_eq!(inspector["mask"]["roundness"], json!(0.4));
    let roundness = must(&mut state, "get_property", r#"{"path":"mask.roundness"}"#);
    assert_eq!(roundness.data, json!(0.4));
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");

    must(&mut state, "add_effect", r#"{"effect":"gaussian_blur"}"#);
    let inspector: reframe_session::schema::InspectorJson =
        serde_json::from_str(&state.inspector_json()).unwrap();
    let effect = inspector.effects.first().unwrap();
    let radius = effect
        .properties
        .iter()
        .find(|property| property.label == "Radius")
        .unwrap();
    let radius_path = radius.path.clone();
    assert_eq!(radius.value, json!(4.0), "start from the registry default");
    let default_frame = render_preview(&mut state);
    must(
        &mut state,
        "set_property",
        &json!({"path": radius_path, "value": 0}).to_string(),
    );
    let edited_frame = render_preview(&mut state);
    assert_eq!((default_frame.width(), default_frame.height()), (32, 32));
    let pixel = |frame: &Frame| -> [u8; 4] {
        let offset = (9 * frame.width() as usize + 16) * 4;
        frame.data()[offset..offset + 4].try_into().unwrap()
    };
    assert_ne!(
        pixel(&default_frame),
        pixel(&edited_frame),
        "the Gaussian radius changes the known near-edge pixel (16, 9)"
    );

    must(
        &mut state,
        "set_chroma_key",
        r##"{"color":"#00FF00","intensity":60}"##,
    );
    must(&mut state, "set_mask", r#"{"shape":"rectangle"}"#);
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.feather","value":12}"#,
    );
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.invert","value":true}"#,
    );
    must(
        &mut state,
        "set_property",
        r#"{"path":"mask.roundness","value":0.35}"#,
    );

    must(
        &mut state,
        "add_cue",
        r#"{"text":"Original cue","start":0.5,"end":2.5}"#,
    );
    let cues: Value = serde_json::from_str(&state.timeline_json()).unwrap();
    let cue = cues["captions"][0]["id"].as_u64().unwrap();
    must(
        &mut state,
        "update_cue",
        &json!({"cue": cue, "text": "Edited cue", "start": 0.25, "end": 2.75}).to_string(),
    );
    must(
        &mut state,
        "style_cues",
        &json!({"cues":[cue],"style":{"color":"#FF0000FF","size":64.0,"bold":true}}).to_string(),
    );
    must(
        &mut state,
        "split_cue",
        &json!({"cue": cue, "at": 1.5}).to_string(),
    );
    let cues: Value = serde_json::from_str(&state.timeline_json()).unwrap();
    assert_eq!(cues["captions"].as_array().unwrap().len(), 2);
    must(&mut state, "merge_cues", &json!({"cue": cue}).to_string());
    must(&mut state, "save_project", "");
    drop(state);

    let mut reopened = new_state();
    reopened
        .open_project(&folder, false)
        .expect("reopen edited project");
    must(
        &mut reopened,
        "select",
        &json!({"clips": [clip.0]}).to_string(),
    );
    let inspector: Value = serde_json::from_str(&reopened.inspector_json()).unwrap();
    assert_eq!(inspector["chroma_key"], json!(true));
    assert_eq!(inspector["mask"]["shape"], json!("rectangle"));
    assert_eq!(inspector["mask"]["invert"], json!(true));
    assert_eq!(inspector["mask"]["roundness"], json!(0.35));
    let cues: Value = serde_json::from_str(&reopened.timeline_json()).unwrap();
    assert_eq!(cues["captions"].as_array().unwrap().len(), 1);
    assert_eq!(cues["captions"][0]["text"], json!("Edited cue"));
    assert_eq!(cues["captions"][0]["start_secs"], json!(0.25));
    assert_eq!(cues["captions"][0]["end_secs"], json!(2.75));
    assert_eq!(cues["captions"][0]["style"]["bold"], json!(true));
}

fn render_preview(state: &mut EditorState) -> std::sync::Arc<Frame> {
    let generation = state.request_preview().expect("request preview");
    state
        .preview()
        .wait_for(generation, Duration::from_secs(10))
        .expect("preview result")
        .frame
        .expect("rendered frame")
}

// ---------------------------------------------------------------------------------------------- Smart tools

#[test]
fn smart_clip_actions_store_undoable_results() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Smart session", &project);
    let (asset, clip) = import_video_clip(&mut state, tmp.path(), 12);

    must(
        &mut state,
        "deflicker",
        &json!({"clip": clip.0}).to_string(),
    );
    assert!(
        !state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .deflicker
            .unwrap()
            .analysis
            .is_none()
    );
    assert!(state.undo().unwrap());
    assert!(
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .deflicker
            .is_none()
    );

    must(&mut state, "slowmo", &json!({"clip": clip.0}).to_string());
    assert!(state.project().timeline.clip(clip).unwrap().slowmo);
    assert!(state.undo().unwrap());
    assert!(!state.project().timeline.clip(clip).unwrap().slowmo);
    must(
        &mut state,
        "stabilize",
        &json!({"clip": clip.0}).to_string(),
    );
    assert!(
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .stabilization
            .is_some(),
        "the session stores the analysed transform"
    );
    assert!(state.undo().unwrap());
    assert!(
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .stabilization
            .is_none()
    );

    must(
        &mut state,
        "auto_reframe",
        &json!({"clip": clip.0, "aspect": 0.5625}).to_string(),
    );
    assert!(
        !state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .keyframes
            .is_empty()
    );
    assert!(state.undo().unwrap());
    assert!(
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .keyframes
            .is_empty()
    );

    let reference = write_shifted_video(tmp.path(), "reference.mp4", 12, 7);
    let report = state.import_media(&[reference]).unwrap();
    let reference = report.imported[0];
    must(
        &mut state,
        "color_match",
        &json!({"clip": clip.0, "reference": reference.0}).to_string(),
    );
    assert_ne!(
        state.project().timeline.clip(clip).unwrap().adjustments,
        Default::default()
    );
    assert!(state.undo().unwrap());
    assert_eq!(
        state.project().timeline.clip(clip).unwrap().adjustments,
        Default::default()
    );

    assert_eq!(state.project().asset(asset).unwrap().id, asset);
}

#[test]
fn cutout_and_transcription_refuse_missing_models_with_typed_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    let config = tmp.path().join("config");
    fs::create_dir(&config).unwrap();
    let mut state = new_state();
    state.set_config_dir(Some(config));
    stored_project(&mut state, "Missing models", &project);
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 3);
    let cutout = state.set_cutout(Some(clip), true).unwrap_err();
    assert!(matches!(
        cutout,
        reframe_session::error::AppError::ModelMissing { ref model, .. }
            if model == "u2netp"
    ));

    let audio = write_test_audio(tmp.path(), "speech.wav", 1.0);
    let report = state.import_media(&[audio]).unwrap();
    let whisper = state
        .start_transcription(
            report.imported[0],
            Ticks::ZERO..Ticks(TICKS_PER_SECOND),
            None,
        )
        .unwrap_err();
    assert!(matches!(
        whisper,
        reframe_session::error::AppError::ModelMissing { ref model, .. }
            if model == "whisper-tiny-q5_1"
    ));
}

#[test]
fn proxy_job_and_fake_voiceover_create_project_media() {
    use reframe_audio::playback::{InputBackend, NullInput};
    use std::sync::{Arc, Mutex};

    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Workers", &project);
    let (asset, _) = import_video_clip(&mut state, tmp.path(), 3);
    must(
        &mut state,
        "generate_proxies",
        &json!({"scale": 0.5}).to_string(),
    );
    let proxy = reframe_render::proxy_path(&project, asset, false);
    for _ in 0..500 {
        state.poll();
        if proxy.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(proxy.exists(), "proxy generation produced an encoded file");

    let fake = NullInput::new(48_000, 1).unwrap();
    let feed = Arc::new(Mutex::new(fake.clone()));
    state.set_input_factory(Arc::new(move || {
        Ok(Box::new(fake.clone()) as Box<dyn InputBackend>)
    }));
    must(&mut state, "start_voiceover", "{}");
    assert!(feed.lock().unwrap().feed(&vec![0.25; 4_800]));
    let recorded = must(&mut state, "stop_voiceover", "{}");
    assert_eq!(
        recorded.created.len(),
        3,
        "recording imports, adds a track and places the take"
    );
    assert!(!state.project().timeline.audio[0].clips.is_empty());
    let clips_before_cancel = state.project().timeline.audio[0].clips.len();
    must(&mut state, "start_voiceover", "{}");
    assert!(feed.lock().unwrap().feed(&vec![0.25; 2_400]));
    must(&mut state, "cancel_voiceover", "{}");
    assert_eq!(
        state.project().timeline.audio[0].clips.len(),
        clips_before_cancel,
        "cancel discards the unfinished take"
    );
}

#[test]
fn shorts_candidates_are_shown_for_acceptance_as_an_undoable_clip() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Shorts session", &project);
    let video = write_long_video_with_audio(tmp.path());
    let asset = state.import_media(&[video]).unwrap().imported[0];
    let found = must(
        &mut state,
        "find_shorts",
        &json!({"asset": asset.0}).to_string(),
    );
    let candidates = found.data["candidates"].as_array().unwrap();
    assert!(
        !candidates.is_empty(),
        "analysis found at least one acceptable span"
    );
    let candidate = &candidates[0];
    let old_count = state.project().timeline.main.clips.len();
    must(
        &mut state,
        "add_short",
        &json!({
            "asset": asset.0,
            "start": candidate["start"].to_string(),
            "end": candidate["end"].to_string()
        })
        .to_string(),
    );
    assert_eq!(state.project().timeline.main.clips.len(), old_count + 1);
    assert!(state.undo().unwrap());
    assert_eq!(state.project().timeline.main.clips.len(), old_count);
}

/// The clips of the published timeline.
fn timeline_clips(state: &EditorState) -> Vec<reframe_session::schema::ClipJson> {
    let timeline: TimelineJson = serde_json::from_str(&state.timeline_json()).unwrap();
    timeline.tracks.into_iter().flat_map(|t| t.clips).collect()
}

/// Polls until `done`, for half a minute at most: every event wakes it, and a busy machine is slow.
fn poll_until(state: &mut EditorState, mut done: impl FnMut(&EditorState) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        state.poll();
        if done(state) {
            return;
        }
        state.wait_for_event(Duration::from_millis(100));
    }
    panic!("the session did not get there in time");
}

/// Discarding the edits really ends them: the next opening has nothing to recover.
#[test]
fn discarded_edits_do_not_come_back_as_a_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let (first, second) = (tmp.path().join("first"), tmp.path().join("second"));
    let mut state = new_state();
    stored_project(&mut state, "First", &first);
    must(&mut state, "add_marker", &json!({ "time": 0 }).to_string());
    assert!(state.is_dirty());
    let open = |state: &mut EditorState, folder: &Path| state.open_project(folder, true).unwrap();
    state
        .new_project("Second", 64, 36, FPS_30, Some(&second), true)
        .unwrap();
    let summary = open(&mut state, &first);
    assert_eq!(summary.recoverable_ops, 0);
    assert!(state.project().markers.is_empty());

    // A replacement that fails keeps the edits.
    must(&mut state, "add_marker", &json!({ "time": 0 }).to_string());
    assert!(
        state
            .open_project(&tmp.path().join("nowhere"), true)
            .is_err()
    );
    assert_eq!(state.project().markers.len(), 1);
    drop(state);
    let summary = new_state().open_project(&first, false).unwrap();
    assert_eq!(summary.recoverable_ops, 1);
}

/// A project opened again shows its pictures and waveforms, and each half of a split clip shows its
/// own part of the sound.
#[test]
fn reopened_projects_have_posters_and_each_clip_its_own_waveform() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Reopen", &folder);
    // A second of tone, then a second of silence.
    let mut samples = sine(48_000, 1, 48_000, 440.0, 0.5).samples().to_vec();
    samples.resize(96_000, 0.0);
    let sound = tmp.path().join("half.wav");
    export_audio(
        &sound,
        &Audio::from_interleaved(48_000, 1, samples).unwrap(),
        &AudioFileSettings::new(AudioFormat::Wav, 48_000, 1),
    )
    .unwrap();
    import_video_clip(&mut state, tmp.path(), 5);
    let sound = state.import_media(&[sound]).unwrap().imported[0];
    must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": sound.0, "start": 0 }).to_string(),
    );
    must(
        &mut state,
        "seek",
        &json!({ "time": TICKS_PER_SECOND }).to_string(),
    );
    must(&mut state, "split_at_playhead", "{}");
    must(&mut state, "save_project", "{}");
    drop(state);

    let mut state = new_state();
    state.open_project(&folder, false).unwrap();
    let picture = |state: &EditorState, clip: &reframe_session::schema::ClipJson| {
        let url = clip.waveform.as_deref()?;
        let id = format!("{}/0/64/64/32/ffffff", url.trim_start_matches("image://"));
        state.provider_hub().image(&id).ok()
    };
    poll_until(&mut state, |s| {
        let assets: AssetsJson = serde_json::from_str(&s.assets_json()).unwrap();
        assets
            .assets
            .iter()
            .any(|a| a.has_video && a.poster.is_some())
            && timeline_clips(s)
                .iter()
                .filter(|c| c.asset == Some(sound.0))
                .all(|c| picture(s, c).is_some())
    });
    let halves: Vec<_> = timeline_clips(&state)
        .into_iter()
        .filter(|c| c.asset == Some(sound.0))
        .collect();
    assert_eq!(halves.len(), 2);
    // Ink is the drawn alpha: a loud half fills its columns, a silent half is a flat line.
    let ink = |clip: &reframe_session::schema::ClipJson| {
        let frame = picture(&state, clip).expect("the waveform renders");
        frame
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| u64::from(px[3]))
            .sum::<u64>()
    };
    let (loud, quiet) = (ink(&halves[0]), ink(&halves[1]));
    assert!(
        loud > 4 * quiet,
        "the tone's half ({loud}) is drawn louder than the silent half ({quiet})"
    );
    // How far each half can be drawn out again.
    assert_eq!(halves[1].source_offset, Some(TICKS_PER_SECOND));
    assert_eq!(halves[0].source_duration, Some(2 * TICKS_PER_SECOND));

    // The start page tells projects apart by a picture and the time of the last save.
    state.set_config_dir(Some(tmp.path().to_path_buf()));
    must(&mut state, "save_project", "{}");
    let recent: Value = serde_json::from_str(&state.recent_json()).unwrap();
    assert!(recent[0]["modified"].as_u64().unwrap() > 0);
    let picture = fs::read(recent[0]["poster"].as_str().unwrap()).unwrap();
    assert!(picture.starts_with(&[0xFF, 0xD8]), "a JPEG");
}

/// Clips side by side move together, and clips of the packed main track change places.
#[test]
fn several_clips_move_as_one_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Moves", &tmp.path().join("project"));
    let (asset, a) = import_video_clip(&mut state, tmp.path(), 5);
    let add = |state: &mut EditorState| {
        let end = state.duration().0;
        let args = json!({ "asset": asset.0, "start": end }).to_string();
        Id(must(state, "add_to_timeline", &args).created[0])
    };
    let (b, c) = (add(&mut state), add(&mut state));
    let order = |state: &EditorState| -> Vec<Id> {
        state
            .project()
            .timeline
            .main
            .clips
            .iter()
            .map(|c| c.id)
            .collect()
    };
    let moved = |state: &mut EditorState, clips: &[Id], delta: i64| {
        let ids: Vec<u64> = clips.iter().map(|c| c.0).collect();
        must(
            state,
            "move_clips",
            &json!({ "clips": ids, "delta": delta }).to_string(),
        );
    };
    moved(&mut state, &[a, b], 5 * FRAME);
    assert_eq!(order(&state), [c, a, b]);
    assert!(state.undo().unwrap());
    assert_eq!(order(&state), [a, b, c], "one undo step");
    moved(&mut state, &[b, c], -5 * FRAME);
    assert_eq!(order(&state), [b, c, a]);
    assert!(state.undo().unwrap());

    must(
        &mut state,
        "set_magnet",
        &json!({ "on": false }).to_string(),
    );
    moved(&mut state, &[a, b, c], 3 * FRAME);
    let starts: Vec<i64> = state
        .project()
        .timeline
        .main
        .clips
        .iter()
        .map(|c| c.start.0 / FRAME)
        .collect();
    assert_eq!(starts, [3, 8, 13]);
    // A group is made of the selection and is itself selected, so it can be taken apart at once.
    must(
        &mut state,
        "select",
        &json!({ "clips": [b.0, c.0] }).to_string(),
    );
    must(&mut state, "group_clips", "{}");
    assert_eq!(state.selection().clips().len(), 1);
    must(&mut state, "ungroup_clip", "{}");
    assert_eq!(state.selection().clips().len(), 2);
    assert!(state.undo().unwrap() && state.undo().unwrap());
    let refused = call(
        &mut state,
        "move_clips",
        &json!({ "clips": [a.0], "delta": FRAME }).to_string(),
    );
    assert!(!refused.ok, "there is no room behind the first clip");
}

/// A copy goes to the first free place, whatever stands right behind the original.
#[test]
fn duplicates_find_room() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Copies", &tmp.path().join("project"));
    for start in [0, 2, 6] {
        must(
            &mut state,
            "add_text",
            &json!({ "text": "x", "start": start * FRAME, "duration": 2 * FRAME }).to_string(),
        );
    }
    must(&mut state, "select_all", "{}");
    must(&mut state, "duplicate_clips", "{}");
    assert_eq!(
        state.selection().clips().len(),
        3,
        "the copies are selected"
    );
    assert_eq!(state.project().timeline.overlay.len(), 1);
    let starts: Vec<i64> = state.project().timeline.overlay[0]
        .clips
        .iter()
        .map(|c| c.start.0 / FRAME)
        .collect();
    assert_eq!(starts, [0, 2, 4, 6, 8, 10]);
}

/// Dropping media onto the middle of a clip puts it at the nearest cut of the packed main track.
#[test]
fn media_dropped_on_a_clip_goes_to_the_nearest_cut() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Drop", &tmp.path().join("project"));
    let (asset, first) = import_video_clip(&mut state, tmp.path(), 10);
    for (at, place) in [(2, 0), (8, 2)] {
        let args = json!({ "asset": asset.0, "start": at * FRAME }).to_string();
        must(&mut state, "add_to_timeline", &args);
        let clips = &state.project().timeline.main.clips;
        let first_at = clips.iter().position(|c| c.id == first).unwrap();
        assert_eq!(clips.len(), 2);
        assert_eq!(first_at, usize::from(place == 0));
        assert!(state.undo().unwrap());
    }
}

/// The handles on the player sit where the picture is at the playhead, keyframes included.
#[test]
fn the_stage_box_follows_keyframes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Stage", &tmp.path().join("project"));
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 10);
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip.0] }).to_string(),
    );
    let x_at = |state: &mut EditorState, frame: i64| {
        must(state, "seek", &json!({ "time": frame * FRAME }).to_string());
        let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
        inspector["stage"]["clip"]["x"].as_f64().unwrap()
    };
    for (frame, value) in [(0, 0.0), (8, 16.0)] {
        x_at(&mut state, frame);
        must(
            &mut state,
            "set_keyframe",
            &json!({ "path": "transform.position_x", "value": value, "interpolation": "linear" })
                .to_string(),
        );
    }
    let start = x_at(&mut state, 0);
    assert!(close(x_at(&mut state, 4) - start, 8.0));
    assert!(close(x_at(&mut state, 8) - start, 16.0));
}

/// The boxes on the player match the pixels the renderer draws: a sticker at its own size, a title
/// around its words, a mask inside a cropped, flipped and turned picture.
#[test]
fn stage_boxes_match_the_rendered_picture() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    let folder = tmp.path().join("project");
    state
        .new_project("Boxes", 320, 240, FPS_30, Some(&folder), false)
        .unwrap();
    let video = write_test_video(tmp.path(), "v.mp4", 3);
    let asset = state.import_media(&[video]).unwrap().imported[0];
    let sticker = json!({ "asset": asset.0, "start": 0 }).to_string();
    let title = json!({ "text": "MMMM", "start": 0 }).to_string();
    let set = |state: &mut EditorState, path: &str, value: Value| {
        must(
            state,
            "set_property",
            &json!({ "path": path, "value": value }).to_string(),
        );
    };
    let check = |state: &mut EditorState, what: &str, part: &str, slack: f64| {
        let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
        let clip = Id(inspector["clip"].as_u64().unwrap());
        let b = &inspector["stage"][part];
        let n = |key: &str| b[key].as_f64().unwrap();
        let (sin, cos) = n("rotation").to_radians().sin_cos();
        let half_w = (n("width") * cos.abs() + n("height") * sin.abs()) / 2.0;
        let half_h = (n("width") * sin.abs() + n("height") * cos.abs()) / 2.0;
        let renderer = reframe_render::Renderer::new(state.root(), Default::default()).unwrap();
        let f = renderer
            .clip_layer(state.project(), clip, Ticks::ZERO)
            .unwrap();
        let lit = |x: u32, y: u32| f.pixel(x, y).unwrap()[3] > 100;
        let xs: Vec<u32> = (0..320).filter(|&x| (0..240).any(|y| lit(x, y))).collect();
        let ys: Vec<u32> = (0..240).filter(|&y| (0..320).any(|x| lit(x, y))).collect();
        for (edge, drawn, boxed) in [
            ("left", f64::from(xs[0]), n("x") - half_w),
            ("right", f64::from(xs[xs.len() - 1] + 1), n("x") + half_w),
            ("top", f64::from(ys[0]), n("y") - half_h),
            ("bottom", f64::from(ys[ys.len() - 1] + 1), n("y") + half_h),
        ] {
            assert!(
                (drawn - boxed).abs() <= slack,
                "{what}: {edge} is drawn at {drawn}, the box says {boxed}"
            );
        }
    };
    must(&mut state, "add_sticker", &sticker);
    check(&mut state, "sticker", "clip", 1.5);
    set(&mut state, "transform.scale_x", json!(2.0));
    set(&mut state, "transform.position_y", json!(-30.0));
    set(&mut state, "transform.rotation", json!(90.0));
    check(&mut state, "moved sticker", "clip", 1.5);
    must(&mut state, "undo", "");

    must(&mut state, "add_text", &title);
    // Letters are smaller than their line: only the sides must agree closely.
    check(&mut state, "title", "clip", 8.0);

    must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": asset.0, "start": 0 }).to_string(),
    );
    let clip = state.project().timeline.main.clips[0].id;
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip.0] }).to_string(),
    );
    check(&mut state, "picture", "clip", 1.5);
    set(&mut state, "crop.left", json!(0.25));
    set(&mut state, "transform.flip_h", json!(true));
    set(&mut state, "transform.scale_x", json!(0.5));
    set(&mut state, "transform.scale_y", json!(0.5));
    check(&mut state, "cropped picture", "clip", 1.5);
    must(
        &mut state,
        "set_mask",
        &json!({ "shape": "rectangle" }).to_string(),
    );
    for (path, value) in [
        ("mask.width", 0.3),
        ("mask.height", 0.4),
        ("mask.center_x", 0.6),
        ("mask.center_y", 0.4),
    ] {
        set(&mut state, path, json!(value));
    }
    check(&mut state, "mask", "mask", 2.5);
}

/// Several files picked or dropped together keep their order and are undone together.
#[test]
fn assets_added_one_by_one_follow_one_another() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "One by one", &tmp.path().join("project"));
    let add = |state: &mut EditorState, name: &str| {
        let video = write_test_video(tmp.path(), name, 15);
        let asset = state.import_media(&[video]).unwrap().imported[0];
        let args = json!({ "asset": asset.0 }).to_string();
        Id(must(state, "add_to_timeline", &args).created[0])
    };
    let clips = |state: &EditorState| {
        let main = &state.project().timeline.main.clips;
        main.iter().map(|clip| clip.id).collect::<Vec<_>>()
    };
    let first = add(&mut state, "first.mp4");
    assert_eq!(state.playhead(), Ticks::ZERO);
    let second = add(&mut state, "second.mp4");
    let third = add(&mut state, "third.mp4");
    assert_eq!(clips(&state), [first, second, third]);
    let start = |state: &EditorState, id: Id| state.project().clip(id).unwrap().start;
    assert_eq!(state.playhead(), start(&state, third));

    // Behind the clip that is shown, wherever in it the playhead stands.
    let inside = start(&state, second).0 + FRAME;
    must(&mut state, "seek", &json!({ "time": inside }).to_string());
    let fourth = add(&mut state, "fourth.mp4");
    assert_eq!(clips(&state), [first, second, fourth, third]);

    // A sound goes to the playhead and leaves it there.
    let before = state.playhead();
    let tone = write_test_audio(tmp.path(), "tone.wav", 1.0);
    let sound = state.import_media(&[tone]).unwrap().imported[0];
    let made = must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": sound.0 }).to_string(),
    );
    let placed = made
        .created
        .iter()
        .find_map(|id| state.project().clip(Id(*id)));
    assert_eq!(placed.unwrap().start, before);
    assert_eq!(state.playhead(), before);
}

#[test]
fn assets_added_together_follow_one_another() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Many", &tmp.path().join("project"));
    let files = [
        write_test_video(tmp.path(), "a.mp4", 3),
        write_test_video(tmp.path(), "b.mp4", 6),
        write_test_video(tmp.path(), "c.mp4", 9),
    ];
    let assets = state.import_media(&files).unwrap().imported;
    let ids: Vec<u64> = assets.iter().map(|id| id.0).collect();
    for magnet in [true, false] {
        must(
            &mut state,
            "set_magnet",
            &json!({ "on": magnet }).to_string(),
        );
        must(
            &mut state,
            "add_to_timeline",
            &json!({ "assets": ids }).to_string(),
        );
        let clips = &state.project().timeline.main.clips;
        let order: Vec<_> = clips.iter().filter_map(|c| c.asset()).collect();
        assert_eq!(order, assets, "magnet {magnet}");
        assert!(clips.windows(2).all(|w| w[0].end().unwrap() == w[1].start));
        must(&mut state, "undo", "");
        assert!(state.project().timeline.main.clips.is_empty());
    }
}

fn shows_a_picture(state: &mut EditorState) -> bool {
    let generation = state.request_preview().unwrap();
    let picture = state
        .preview()
        .wait_for(generation, Duration::from_secs(10));
    picture.is_some_and(|p| p.frame.is_ok())
}

/// Where the app keeps the projects, each gets its own folder, all are found again, whatever path
/// the storage has by then, and one can be deleted.
#[test]
fn a_project_library_names_finds_and_deletes_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let library = tmp.path().join("before/Projects");
    let config = tmp.path().join("config");
    let mut state = new_state();
    state.set_config_dir(Some(config.clone()));
    let new = json!({ "width": 64, "height": 36 }).to_string();
    let in_library = |path: &Path| json!({ "folder": path }).to_string();
    must(&mut state, "set_project_library", &in_library(&library));
    must(&mut state, "new_project", &new);
    must(&mut state, "new_project", &new);
    assert_eq!(state.project().name, "Untitled 2");
    assert_eq!(state.folder(), Some(library.join("Untitled 2").as_path()));
    must(&mut state, "save_project_as", "{}");
    assert_eq!(state.recent_projects().len(), 3);

    let open = in_library(state.folder().unwrap());
    assert!(!call(&mut state, "delete_project", &open).ok, "it is open");
    let outside = tmp.path().join("outside");
    drop(reframe_core::store::ProjectStore::create(&outside, state.project().clone()).unwrap());
    assert!(!call(&mut state, "delete_project", &in_library(&outside)).ok);
    assert!(outside.exists());
    must(
        &mut state,
        "delete_project",
        &in_library(&library.join("Untitled")),
    );
    assert!(!library.join("Untitled").exists());
    assert_eq!(state.recent_projects().len(), 2);

    drop(state);
    let moved = tmp.path().join("after");
    fs::rename(tmp.path().join("before"), &moved).unwrap();
    let mut state = new_state();
    state.set_config_dir(Some(config));
    must(
        &mut state,
        "set_project_library",
        &in_library(&moved.join("Projects")),
    );
    let found = state.recent_projects();
    assert_eq!(found.len(), 2);
    must(&mut state, "open_project", &in_library(&found[0].path));
}

/// "Save as" on a stored project copies it, unsaved edits and media included, and leaves the
/// original at its last save with nothing to recover.
#[test]
fn save_as_copies_a_stored_project_and_goes_on_in_the_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let (first, second) = (tmp.path().join("first"), tmp.path().join("second"));
    let mut state = new_state();
    stored_project(&mut state, "Original", &first);
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 5);
    must(&mut state, "save_project", "");
    must(
        &mut state,
        "add_text",
        &json!({ "text": "later" }).to_string(),
    );
    must(
        &mut state,
        "save_project_as",
        &json!({ "folder": second }).to_string(),
    );
    assert_eq!(state.folder(), Some(second.as_path()));
    assert!(!state.is_dirty());
    assert_eq!(state.project().timeline.overlay.len(), 1);
    assert!(shows_a_picture(&mut state), "the copy has its own media");
    must(&mut state, "undo", "");
    assert!(
        state.project().timeline.overlay.is_empty(),
        "undo reaches back past the copy"
    );
    must(&mut state, "save_project", "");
    // Windows deletes no file that a session still holds open.
    drop(state);
    fs::remove_dir_all(second.join("media")).unwrap();

    let mut original = new_state();
    must(
        &mut original,
        "open_project",
        &json!({ "folder": first }).to_string(),
    );
    assert_eq!(original.recovery_pending(), 0);
    assert!(original.project().timeline.overlay.is_empty());
    assert_eq!(original.project().timeline.main.clips[0].id, clip);
    assert!(
        shows_a_picture(&mut original),
        "the original keeps its media"
    );
}

/// The colour to key out is picked from the picture as it is without the key.
#[test]
fn the_key_colour_is_picked_from_the_unkeyed_picture() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Pick", &tmp.path().join("project"));
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 5);
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip.0] }).to_string(),
    );
    let pick = json!({ "x": 0.5, "y": 0.75 }).to_string();
    let plain = must(&mut state, "pick_color", &pick).data["color"].clone();
    must(
        &mut state,
        "set_chroma_key",
        &json!({ "color": plain, "intensity": 100 }).to_string(),
    );
    let keyed = must(&mut state, "pick_color", &pick).data["color"].clone();
    assert_ne!(keyed, plain, "the key removed that colour from the picture");
    // The key works on the clip's own colours, so a look on top must not change what is picked.
    must(
        &mut state,
        "set_property",
        &json!({ "path": "adjust.exposure", "value": 60 }).to_string(),
    );
    must(
        &mut state,
        "add_text",
        &json!({ "text": "██████████", "start": 0 }).to_string(),
    );
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip.0] }).to_string(),
    );
    must(&mut state, "start_color_pick", "{}");
    assert_eq!(must(&mut state, "pick_color", &pick).data["color"], plain);
    let after = must(&mut state, "pick_color", &pick).data["color"].clone();
    assert_eq!(after, keyed, "the player shows the key again");
}

/// The long analyses run in the background, report progress, land as one undo step, and stop when
/// told to.
#[test]
fn smart_tools_run_in_the_background() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Background", &tmp.path().join("project"));
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 30);
    let status =
        |state: &EditorState| -> Value { serde_json::from_str(&state.smart_json()).unwrap() };
    let stabilized = |state: &EditorState| {
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .stabilization
            .is_some()
    };
    let start = json!({ "tool": "stabilize", "clip": clip.0 }).to_string();
    must(&mut state, "start_smart", &start);
    assert_eq!(status(&state)["state"], "running");
    assert!(!call(&mut state, "start_smart", &start).ok, "one at a time");
    poll_until(&mut state, |s| status(s)["state"] != "running");
    assert_eq!(status(&state)["state"], "finished");
    assert!(stabilized(&state));
    assert!(state.undo().unwrap());
    assert!(!stabilized(&state));

    must(&mut state, "start_smart", &start);
    must(&mut state, "cancel_smart", "{}");
    std::thread::sleep(Duration::from_millis(500));
    state.poll();
    assert!(!stabilized(&state), "a cancelled analysis changes nothing");
}

/// Microphones come in the format they have: here one input of a four-channel 44.1 kHz interface.
#[test]
fn a_voiceover_from_an_interface_is_one_full_level_channel() {
    use reframe_audio::playback::{InputBackend, NullInput};

    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    let folder = tmp.path().join("project");
    stored_project(&mut state, "Take", &folder);
    let mic = NullInput::new(44_100, 4).unwrap();
    let fake = mic.clone();
    state.set_input_factory(std::sync::Arc::new(move || {
        Ok(Box::new(fake.clone()) as Box<dyn InputBackend>)
    }));
    must(&mut state, "start_voiceover", "{}");
    let take: Vec<f32> = (0..4_410).flat_map(|_| [0.0, 0.5, 0.0, 0.0]).collect();
    assert!(mic.feed(&take));
    must(&mut state, "stop_voiceover", "{}");
    let asset = state.project().assets.last().unwrap();
    let audio = reframe_media::decode_audio(
        folder.join(&asset.path),
        Ticks::ZERO..Ticks(TICKS_PER_SECOND / 10),
        44_100,
        1,
    )
    .unwrap();
    assert_eq!(audio.frames(), 4_410);
    assert!(audio.samples().iter().all(|s| (s - 0.5).abs() < 1e-3));
}

/// A take longer than the recorder's own buffer is kept whole.
#[test]
fn a_long_voiceover_is_not_cut_short() {
    use reframe_audio::playback::{InputBackend, NullInput};
    use std::sync::{Arc, Mutex};

    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Take", &tmp.path().join("project"));
    let fake = NullInput::new(48_000, 1).unwrap();
    let feed = Arc::new(Mutex::new(fake.clone()));
    state.set_input_factory(Arc::new(move || {
        Ok(Box::new(fake.clone()) as Box<dyn InputBackend>)
    }));
    import_video_clip(&mut state, tmp.path(), 30);
    must(
        &mut state,
        "seek",
        &json!({ "time": 5 * FRAME }).to_string(),
    );
    must(&mut state, "start_voiceover", "{}");
    must(
        &mut state,
        "seek",
        &json!({ "time": 20 * FRAME }).to_string(),
    );
    for _ in 0..15 {
        assert!(feed.lock().unwrap().feed(&vec![0.25; 48_000]));
        state.poll();
    }
    must(&mut state, "stop_voiceover", "{}");
    let take = &state.project().timeline.audio[0].clips[0];
    assert_eq!(
        take.start,
        Ticks(5 * FRAME),
        "it starts where recording began"
    );
    let seconds = take.duration.0 as f64 / TICKS_PER_SECOND as f64;
    assert!((14.9..=15.1).contains(&seconds), "kept {seconds} s of 15");
}

/// Speed curves, looks, tone curves and colour ranges reach the clip and come back in the inspector.
#[test]
fn colour_and_speed_tools_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Looks", &tmp.path().join("project"));
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 30);
    must(
        &mut state,
        "select",
        &json!({ "clips": [clip.0] }).to_string(),
    );
    let lut = must(
        &mut state,
        "import_bundled",
        &json!({ "key": "luts/noir" }).to_string(),
    )
    .created[0];
    let inspect = |state: &EditorState| -> InspectorJson {
        serde_json::from_str(&state.inspector_json()).unwrap()
    };
    let speed_curve = |state: &EditorState| {
        inspect(state)
            .sections
            .into_iter()
            .flat_map(|s| s.properties)
            .find(|p| p.path == "speed.curve")
            .unwrap()
            .value
    };
    must(&mut state, "set_lut", &json!({ "lut": lut }).to_string());
    must(
        &mut state,
        "set_curves",
        &json!({ "curves": { "red": [{ "x": 0.0, "y": 0.1 }, { "x": 1.0, "y": 1.0 }] } })
            .to_string(),
    );
    let shift = |hue: f64| {
        json!({ "shift": { "range": "blue", "hue": hue, "saturation": 0.0, "luminance": 0.0 } })
            .to_string()
    };
    must(&mut state, "set_hsl", &shift(40.0));
    let shown = inspect(&state);
    assert_eq!(shown.lut, Some(lut));
    let colors = |state: &EditorState| {
        let assets: serde_json::Value = serde_json::from_str(&state.assets_json()).unwrap();
        let look = assets["assets"].as_array().unwrap().iter();
        look.clone().find(|a| a["id"] == lut).unwrap()["lut_colors"].clone()
    };
    let hlg = json!({ "input": "hlg", "output": "normal" });
    let args = json!({ "lut": lut, "colors": { "input": "hlg" } }).to_string();
    must(&mut state, "set_lut_colors", &args);
    assert_eq!(colors(&state), hlg);
    must(&mut state, "undo", "");
    assert_eq!(colors(&state)["input"], "normal");
    assert_eq!(shown.curves["red"][0]["y"], json!(0.1));
    assert_eq!(shown.hsl[0]["hue"], json!(40.0));
    must(&mut state, "set_hsl", &shift(0.0));
    must(&mut state, "set_lut", "{}");
    assert_eq!(inspect(&state).lut, None);
    assert_eq!(inspect(&state).hsl, json!([]));

    assert_eq!(speed_curve(&state), json!("none"));
    let curve = |name: &str| json!({ "path": "speed.curve", "value": name }).to_string();
    let length = state.duration();
    for name in [
        "montage",
        "hero",
        "bullet",
        "jump_cut",
        "flash_in",
        "flash_out",
        "none",
    ] {
        must(&mut state, "set_property", &curve(name));
        assert_eq!(speed_curve(&state), json!(name));
    }
    let drift = (state.duration().0 - length.0).abs();
    assert!(
        drift < FRAME,
        "trying curves moved the end by {drift} ticks"
    );
    assert!(!call(&mut state, "set_property", &curve("warp")).ok);
}

/// What was measured lives beside the project and comes back by itself: after the folder was
/// deleted, after the clip was made longer, and the export waits for it.
#[test]
fn missing_measurements_are_made_again_in_the_background() {
    use reframe_core::analysis;
    let tenths = |n: i64| Ticks(n * reframe_core::TICKS_PER_SECOND / 10);
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let mut state = new_state();
    stored_project(&mut state, "Measured", &folder);
    let video = write_test_video(tmp.path(), "long.mp4", 30 * 8);
    let report = state.import_media(&[video]).unwrap();
    let place = json!({ "asset": report.imported[0].0 }).to_string();
    let clip = must(&mut state, "add_to_timeline", &place).created[0];
    let named = json!({ "clip": clip });
    must(
        &mut state,
        "trim_clip",
        &json!({ "clip": clip, "edge": "tail", "delta": tenths(-70).0 }).to_string(),
    );
    must(&mut state, "stabilize", &named.to_string());
    must(&mut state, "deflicker", &named.to_string());
    let key = |state: &EditorState| {
        let clip = state.project().timeline.clip(Id(clip)).unwrap();
        clip.stabilization.unwrap().analysis.unwrap()
    };
    let missing = |state: &EditorState| analysis::unmeasured(state.project(), &folder).len();
    assert_eq!(missing(&state), 0);
    must(&mut state, "save_project", "{}");
    let text = fs::read_to_string(folder.join("project.json")).unwrap();
    assert!(text.contains(&key(&state).to_string()) && !text.contains("translate_x"));

    // Both halves of a cut share the measurement.
    let first = key(&state);
    must(
        &mut state,
        "seek",
        &json!({ "time": tenths(5).0 }).to_string(),
    );
    must(&mut state, "split_at_playhead", &named.to_string());
    assert_eq!(missing(&state), 0);
    must(&mut state, "undo", "");

    must(&mut state, "save_project", "{}");
    fs::remove_dir_all(folder.join("analysis")).unwrap();
    drop(state);
    let mut state = new_state();
    must(
        &mut state,
        "open_project",
        &json!({ "folder": folder }).to_string(),
    );
    assert_eq!(missing(&state), 2);
    let export =
        json!({ "output": tmp.path().join("out.mp4"), "preset": "mp4-h264", "software": true })
            .to_string();
    let refused = call(&mut state, "start_export", &export);
    assert!(
        refused.error.unwrap().contains("still being"),
        "the export waits"
    );
    poll_until(&mut state, |state| missing(state) == 0);
    assert_eq!(key(&state), first, "the same measurement as before");
    assert!(!state.is_dirty(), "measuring is not an edit");

    must(
        &mut state,
        "trim_clip",
        &json!({ "clip": clip, "edge": "tail", "delta": tenths(50).0 }).to_string(),
    );
    assert_eq!(missing(&state), 2, "more is shown than was measured");
    poll_until(&mut state, |state| missing(state) == 0);
    assert!(key(&state).covers((Ticks::ZERO, tenths(60))));
    must(&mut state, "undo", "");
    assert_eq!(missing(&state), 0);
    assert!(call(&mut state, "start_export", &export).ok);
}

#[test]
fn a_project_whose_media_is_gone_still_knows_its_length_and_size() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("trip");
    let video = write_test_video(dir.path(), "walk.mp4", 12);
    let mut state = new_state();
    state
        .new_project("Trip", 64, 36, FPS_30, Some(&folder), true)
        .unwrap();
    let asset = state.import_media(&[video]).unwrap().imported[0];
    let known = state.project().asset(asset).unwrap().facts.clone().unwrap();
    assert_eq!(
        (known.width, known.height, known.has_audio),
        (64, 36, false)
    );
    assert_eq!(known.frame_rate, Some(FPS_30));
    assert!(known.bytes > 0);
    state.save_project().unwrap();
    assert!(!state.is_dirty());
    let path = folder.join(&state.project().asset(asset).unwrap().path);
    drop(state);

    fs::remove_file(path).unwrap();
    let mut state = new_state();
    let opened = state.open_project(&folder, false).unwrap();
    assert_eq!(opened.missing_media.len(), 1);
    assert!(!state.is_dirty(), "looking at a project does not change it");
    assert_eq!(
        state.project().asset(asset).unwrap().facts,
        Some(known.clone())
    );
    let assets: Value = serde_json::from_str(&state.assets_json()).unwrap();
    assert_eq!(assets["assets"][0]["missing"], true);
    assert_eq!(assets["assets"][0]["width"], 64);
    assert_eq!(assets["assets"][0]["duration"], known.duration.0);
}

#[test]
fn an_effect_from_a_newer_version_is_named_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("future");
    fs::create_dir_all(folder.join("media")).unwrap();
    let v6 = include_str!("../../core/tests/fixtures/project_v6.json");
    let mut file: Value = serde_json::from_str(v6).unwrap();
    file["timeline"]["main"]["clips"][0]["effects"] =
        json!([{ "uid": 5, "id": "from.the.future" }]);
    file["next_id"] = json!(6);
    fs::write(folder.join("project.json"), file.to_string()).unwrap();

    let mut state = new_state();
    let opened = must(
        &mut state,
        "open_project",
        &json!({ "folder": folder }).to_string(),
    );
    assert_eq!(
        opened.data["unavailable"],
        json!([{ "clip": 3, "what": "effect", "id": "from.the.future" }])
    );
    must(&mut state, "select", &json!({ "clips": [3] }).to_string());
    let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
    assert!(!inspector.effects[0].available);
    must(&mut state, "save_project", "{}");
    let saved = fs::read_to_string(folder.join("project.json")).unwrap();
    assert!(saved.contains("from.the.future"));
}

/// The captions on the timeline as (clip, start in frames, text).
fn captions(state: &EditorState) -> Vec<(Option<u64>, i64, String)> {
    let timeline: Value = serde_json::from_str(&state.timeline_json()).unwrap();
    let cues = timeline["captions"].as_array().unwrap().iter();
    cues.map(|cue| {
        let text = cue["text"].as_str().unwrap().to_owned();
        (
            cue["clip"].as_u64(),
            cue["start"].as_i64().unwrap() / FRAME,
            text,
        )
    })
    .collect()
}

/// Captions imported for a finished cut are tied to its clips on request, after saying what that
/// will do, and follow them from then on.
#[test]
fn captions_can_be_attached_to_the_clips_they_are_heard_on() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Attach", &tmp.path().join("project"));
    let sound = write_test_audio(tmp.path(), "voice.wav", 4.0);
    let voice = state.import_media(&[sound]).unwrap().imported[0];
    must(
        &mut state,
        "add_to_timeline",
        &json!({ "asset": voice.0 }).to_string(),
    );
    let (_, clip) = state
        .project()
        .timeline
        .tracks()
        .find_map(|(track, _)| track.clips.first().map(|clip| (track.id, clip.id)))
        .unwrap();

    let srt = "1\n00:00:01,000 --> 00:00:02,000\ninside\n\n\
               2\n00:00:03,000 --> 00:00:04,900\nlonger\n\n\
               3\n00:00:09,000 --> 00:00:10,000\nnobody\n";
    must(
        &mut state,
        "import_captions",
        &json!({ "text": srt, "format": "srt" }).to_string(),
    );
    let before = captions(&state);
    assert!(before.iter().all(|cue| cue.0.is_none()));
    let plan = must(&mut state, "attach_captions", r#"{"preview":true}"#).data;
    assert_eq!(
        plan,
        json!({ "attached": 2, "shortened": 1, "left": 1, "clips": 1 })
    );
    assert_eq!(captions(&state), before, "a preview changes nothing");
    must(&mut state, "attach_captions", "{}");
    let owners: Vec<Option<u64>> = captions(&state).iter().map(|cue| cue.0).collect();
    assert_eq!(owners, [Some(clip.0), Some(clip.0), None]);

    // A caption written while a clip sounds belongs to it, one written elsewhere does not.
    let add = |text: &str, start: f64| json!({ "text": text, "start": start, "end": start + 0.5 });
    must(&mut state, "add_cue", &add("typed", 2.2).to_string());
    must(&mut state, "add_cue", &add("alone", 7.0).to_string());
    let owner = |state: &EditorState, text: &str| {
        let cues = captions(state);
        cues.into_iter().find(|cue| cue.2 == text).unwrap().0
    };
    assert_eq!(owner(&state, "typed"), Some(clip.0));
    assert_eq!(owner(&state, "alone"), None);
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");
    assert_eq!(captions(&state).len(), 3, "each took one step to undo");

    let exported = must(&mut state, "export_captions", r#"{"format":"srt"}"#);
    let exported = exported.data["text"].as_str().unwrap().to_owned();
    for (_, _, text) in captions(&state) {
        assert!(
            exported.contains(&text),
            "{text} is on screen but not in the file"
        );
    }
    must(&mut state, "remove_all_captions", "");
    assert!(captions(&state).is_empty());
    must(&mut state, "undo", "");
    assert_eq!(captions(&state).len(), 3);
}

/// A clip cut inside a caption shows a part of it. Editing that part keeps the rest.
#[test]
fn editing_a_cut_caption_keeps_what_the_clip_hides() {
    use reframe_core::Operation;
    use reframe_core::caption::{Cue, Word};
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Cut", &tmp.path().join("project"));
    let (_, left) = import_video_clip(&mut state, tmp.path(), 40);
    let at = |frame: i64| Ticks(frame * FRAME);
    let word = |start, end, text: &str| Word {
        start: at(start),
        end: at(end),
        text: text.into(),
    };
    let mut said = Cue::new(at(10), at(30), "good morning");
    said.words = vec![word(10, 20, "good"), word(20, 30, "morning")];
    let (clips, cues) = (vec![left], vec![said]);
    state
        .apply(Operation::CaptionClips { clips, cues })
        .unwrap();
    let split = Operation::SplitClip {
        clip: left,
        at: at(20),
    };
    let right = state.apply(split).unwrap().created[0];
    let rows = |state: &EditorState| -> Vec<(i64, String)> {
        captions(state)
            .into_iter()
            .map(|(_, start, text)| (start, text))
            .collect()
    };
    assert_eq!(rows(&state), [(10, "good".into()), (20, "morning".into())]);

    let cue = state.project().captions.sets[0].cues[0].id.0;
    let edit = json!({ "cue": cue, "clip": right.0, "text": "evening" });
    must(&mut state, "update_cue", &edit.to_string());
    assert_eq!(rows(&state), [(10, "good".into()), (20, "evening".into())]);
    // Only the start moves; the end stays where it is stored, which the left clip does not show.
    let edit = json!({ "cue": cue, "clip": left.0, "start": 12.0 * FRAME as f64 / TICKS_PER_SECOND as f64,
        "end": 20.0 * FRAME as f64 / TICKS_PER_SECOND as f64 });
    must(&mut state, "update_cue", &edit.to_string());
    let stored = &state.project().captions.sets[0].cues[0];
    assert_eq!((stored.start, stored.end), (at(12), at(30)));
    assert_eq!(rows(&state), [(12, "good".into()), (20, "evening".into())]);
    // The timeline says it in ticks, as text, because a number there may lose the last ones.
    let edit = json!({ "cue": cue, "clip": left.0, "start_ticks": at(11).0.to_string(), "end_ticks": at(20).0.to_string() });
    must(&mut state, "update_cue", &edit.to_string());
    let stored = &state.project().captions.sets[0].cues[0];
    assert_eq!((stored.start, stored.end), (at(11), at(30)));
}

/// Every clip of a timeline snapshot.
fn clips_of(timeline: &Value) -> Vec<Value> {
    let tracks = timeline["tracks"].as_array().unwrap().iter();
    tracks
        .flat_map(|track| track["clips"].as_array().unwrap().clone())
        .collect()
}

/// Separated sound stays with its picture through every kind of edit made in the window, whichever
/// of the two is selected, and an edit "alone" leaves the other in place.
#[test]
fn separated_sound_and_groups_are_edited_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Linked", &tmp.path().join("project"));
    let (_, picture) = import_video_clip(&mut state, tmp.path(), 40);
    let clip = |state: &EditorState, id: u64| -> Option<Value> {
        let timeline: Value = serde_json::from_str(&state.timeline_json()).unwrap();
        let clips = clips_of(&timeline);
        clips.into_iter().find(|clip| clip["id"] == json!(id))
    };
    let extract = json!({ "clip": picture.0 }).to_string();
    let made = must(&mut state, "extract_audio", &extract).created;
    let sound = made.into_iter().find(|id| clip(&state, *id).is_some());
    let (picture, sound) = (picture.0, sound.unwrap());
    let frames = |state: &EditorState, id: u64| {
        let clip = clip(state, id).unwrap();
        let get = |key: &str| (clip[key].as_i64().unwrap() + FRAME / 2) / FRAME;
        (get("start"), get("end"))
    };
    let both = json!({ "clips": [picture, sound] }).to_string();
    let ticks = |frames: i64| frames * FRAME;

    // Both are under the playhead and both are named, which is one cut and one deletion.
    must(
        &mut state,
        "seek",
        &json!({ "time": ticks(10) }).to_string(),
    );
    must(&mut state, "split_at_playhead", "");
    assert_eq!(
        (frames(&state, picture), frames(&state, sound)),
        ((0, 10), (0, 10))
    );
    must(&mut state, "duplicate_clips", &both);
    must(&mut state, "undo", "");
    must(&mut state, "delete_clips", &both);
    assert!(clip(&state, sound).is_none());
    must(&mut state, "undo", "");
    let trim = json!({ "clip": sound, "edge": "tail", "delta": -ticks(4) });
    must(&mut state, "trim_clip", &trim.to_string());
    assert_eq!(frames(&state, picture), (0, 6));
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");

    let mut later = json!({ "clip": sound, "start": ticks(2) });
    let refused = state.invoke("move_clip", &later).error.unwrap();
    assert!(refused.contains("alone"), "{refused}");
    later["alone"] = json!(true);
    must(&mut state, "move_clip", &later.to_string());
    assert_eq!(
        (frames(&state, picture), frames(&state, sound)),
        ((0, 40), (2, 42))
    );
    assert_eq!(
        clip(&state, sound).unwrap()["out_of_sync"],
        json!(2 * FRAME)
    );
    must(
        &mut state,
        "sync_link",
        &json!({ "clip": picture }).to_string(),
    );
    assert_eq!(frames(&state, sound), (0, 40));
    must(&mut state, "unlink_clips", &both);
    assert!(clip(&state, sound).unwrap()["link"].is_null());
    must(&mut state, "link_clips", &both);

    // A title holds on to the picture under it, and a group is selected and moved as one.
    let title = |start: i64| json!({ "text": "T", "start": ticks(start), "duration": ticks(5) });
    let follows = |state: &EditorState, id: &u64| {
        clip(state, *id).is_some_and(|clip| clip["follow"] == json!(true))
    };
    let mut ids = Vec::new();
    for start in [10, 20] {
        let made = must(&mut state, "add_text", &title(start).to_string()).created;
        ids.extend(made.into_iter().filter(|id| follows(&state, id)));
    }
    assert_eq!(ids.len(), 2, "both titles follow");
    let named = json!({ "clips": ids }).to_string();
    must(&mut state, "make_group", &named);
    must(
        &mut state,
        "select",
        &json!({ "clips": [ids[0]] }).to_string(),
    );
    let selected: Value = serde_json::from_str(&state.selection_json()).unwrap();
    assert_eq!(selected["clips"], json!([ids[1], ids[0]]));
    assert_eq!(selected["primary"], json!(ids[0]));
    must(
        &mut state,
        "move_clips",
        &json!({ "clips": ids, "delta": ticks(3) }).to_string(),
    );
    let starts = |state: &EditorState| (frames(state, ids[0]).0, frames(state, ids[1]).0);
    assert_eq!(starts(&state), (13, 23));
    must(&mut state, "duplicate_clips", &named);
    let timeline: Value = serde_json::from_str(&state.timeline_json()).unwrap();
    let clips = clips_of(&timeline);
    let mut groups: Vec<u64> = clips
        .iter()
        .filter_map(|clip| clip["group"].as_u64())
        .collect();
    groups.sort_unstable();
    assert_eq!(groups.len(), 4);
    groups.dedup();
    assert_eq!(groups.len(), 2, "the copies are a group of their own");
    must(&mut state, "undo", "");
    must(
        &mut state,
        "release_group",
        &json!({ "clip": ids[0] }).to_string(),
    );
    must(
        &mut state,
        "set_follow",
        &json!({ "clips": [ids[1]], "on": false }).to_string(),
    );
    let speed = json!({ "clip": sound, "path": "speed", "value": 2.0 });
    must(&mut state, "set_property", &speed.to_string());
    assert_eq!(frames(&state, picture), (0, 20));
    assert_eq!(
        starts(&state),
        (7, 23),
        "one title goes with the picture, one stays"
    );
}

/// An HDR video is recognised, shown converted, and the conversion can be switched off for one clip.
/// A HEIC photo is imported like any other picture.
#[test]
fn hdr_videos_offer_their_conversion_and_heic_photos_open() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures");
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "HDR", &tmp.path().join("project"));
    let files = [
        "hdr/hlg-bt2020-10bit.mkv",
        "hdr/bt709-sdr-8bit.mkv",
        "tiled.heic",
    ];
    let report = state
        .import_media(&files.map(|file| fixtures.join(file)))
        .unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let mut switches = Vec::new();
    for asset in &report.imported {
        let place = json!({ "asset": asset.0 }).to_string();
        let clips = must(&mut state, "add_to_timeline", &place).created;
        must(&mut state, "select", &json!({ "clips": clips }).to_string());
        let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
        let sections = inspector["sections"].as_array().unwrap().iter();
        switches.push(sections.filter(|s| s["id"] == "source_color").count());
    }
    assert_eq!(switches, [1, 0, 0], "only the HDR video has the switch");

    let facts = state
        .project()
        .asset(report.imported[0])
        .unwrap()
        .facts
        .clone();
    let color = facts.unwrap().color.unwrap();
    assert_eq!((color.primaries, color.transfer, color.matrix), (9, 18, 9));
    assert_eq!(color.bit_depth, 10);

    let clips = &state.project().timeline.main.clips;
    let hdr = |clip: &&reframe_core::Clip| clip.asset() == Some(report.imported[0]);
    let (clip, start) = clips.iter().find(hdr).map(|c| (c.id, c.start)).unwrap();
    let set = json!({ "clip": clip.0, "path": "source_color", "value": false });
    let renderer =
        reframe_render::Renderer::new(state.root(), reframe_render::RenderOptions::exact())
            .unwrap();
    let light = |state: &EditorState| -> u64 {
        let frame = renderer.render_frame(state.project(), start).unwrap();
        frame.data().iter().map(|value| u64::from(*value)).sum()
    };
    let converted = light(&state);
    must(&mut state, "set_property", &set.to_string());
    assert_ne!(light(&state), converted);
    must(&mut state, "undo", "");
    assert_eq!(light(&state), converted);
}

/// Files arrive in the background: several in one batch, the bad one named, the same one twice
/// only once, edits and undo in between, and stopping leaves nothing half done.
#[test]
fn files_are_imported_in_the_background() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("project");
    let mut state = new_state();
    let status =
        |state: &EditorState| -> Value { serde_json::from_str(&state.import_json()).unwrap() };
    let walk = write_test_video(tmp.path(), "walk.mp4", 12);
    let start =
        |paths: &[&PathBuf], picked: bool| json!({ "paths": paths, "picked": picked }).to_string();
    let refused = call(&mut state, "start_import", &start(&[&walk], false));
    assert!(refused.error.unwrap().contains("folder"));

    stored_project(&mut state, "Import", &folder);
    let swim = write_test_video(tmp.path(), "swim.mp4", 6);
    let notes = tmp.path().join("notes.mp4");
    fs::write(&notes, "not a video").unwrap();
    let batch = must(
        &mut state,
        "start_import",
        &start(&[&walk, &notes, &swim], false),
    );
    assert_eq!(status(&state)["state"], "running");
    must(&mut state, "add_marker", "{}");
    poll_until(&mut state, |state| status(state)["state"] == "finished");
    let done = status(&state);
    assert_eq!(done["batch"], batch.data["batch"]);
    assert_eq!(done["created"].as_array().unwrap().len(), 2);
    assert!(
        done["failed"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("notes.mp4")
    );
    let assets = |state: &EditorState| state.project().assets.len();
    assert_eq!((assets(&state), state.project().markers.len()), (2, 1));
    let shown: Value = serde_json::from_str(&state.assets_json()).unwrap();
    assert!(
        shown["assets"][0]["duration"].as_i64().unwrap() > 0,
        "{shown}"
    );
    must(&mut state, "undo", "");
    must(&mut state, "undo", "");
    assert_eq!(assets(&state), 0, "each file is one step");
    must(&mut state, "redo", "");
    must(&mut state, "redo", "");

    // What a phone's picker copied for us is moved, and what the project has already is used again.
    let staged = tmp.path().join("reframe-imports/1/again.mp4");
    fs::create_dir_all(staged.parent().unwrap()).unwrap();
    fs::copy(&walk, &staged).unwrap();
    must(&mut state, "start_import", &start(&[&staged], true));
    poll_until(&mut state, |state| status(state)["state"] == "finished");
    assert_eq!(status(&state)["created"][0], state.project().assets[0].id.0);
    assert!(!staged.exists() && walk.exists());
    assert_eq!(assets(&state), 2);
    must(&mut state, "start_import", &start(&[&swim], true));
    poll_until(&mut state, |state| status(state)["state"] == "finished");
    assert!(swim.exists(), "a file of the user's is never moved");

    let third = write_test_video(tmp.path(), "third.mp4", 9);
    let fourth = write_test_video(tmp.path(), "fourth.mp4", 8);
    must(&mut state, "start_import", &start(&[&third], false));
    must(&mut state, "start_import", &start(&[&fourth], false));
    must(&mut state, "cancel_import", "");
    state.poll();
    assert_eq!(status(&state)["state"], "cancelled");
    let files = fs::read_dir(folder.join("media")).unwrap().count();
    assert_eq!(
        (assets(&state), files),
        (2, 2),
        "nothing is left of what was stopped"
    );
    assert!(!call(&mut state, "cancel_import", "").ok);
}

/// The window goes on while a clip is stabilized: seeking, editing, trimming the very clip. Its
/// result is one undo step, and there is none for a clip or a project that is gone.
#[test]
fn work_goes_on_while_a_clip_is_stabilized() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "Busy", &tmp.path().join("project"));
    let (asset, clip) = import_video_clip(&mut state, tmp.path(), 30);
    let status =
        |state: &EditorState| -> Value { serde_json::from_str(&state.smart_json()).unwrap() };
    let stabilized = |state: &EditorState| {
        let clip = state.project().timeline.clip(clip);
        clip.is_some_and(|clip| clip.stabilization.is_some())
    };
    let start = |state: &mut EditorState, clip: Id| {
        let args = json!({ "tool": "stabilize", "clip": clip.0 }).to_string();
        must(state, "start_smart", &args);
        assert_eq!(status(state)["state"], "running");
    };
    state.set_job_limit(1);
    start(&mut state, clip);
    let refused = call(&mut state, "generate_proxies", "{}").error.unwrap();
    assert!(refused.contains("a smart tool"), "{refused}");
    must(
        &mut state,
        "seek",
        &json!({ "time": 5 * FRAME }).to_string(),
    );
    assert_eq!(state.playhead(), Ticks(5 * FRAME));
    must(&mut state, "add_marker", "{}");
    let trim = json!({ "clip": clip.0, "edge": "tail", "delta": -10 * FRAME }).to_string();
    must(&mut state, "trim_clip", &trim);
    poll_until(&mut state, |s| status(s)["state"] != "running");
    assert_eq!(status(&state)["state"], "finished");
    assert!(stabilized(&state));
    must(&mut state, "undo", "");
    assert!(!stabilized(&state));
    let duration = |state: &EditorState| state.project().timeline.clip(clip).unwrap().duration;
    assert_eq!(
        duration(&state),
        Ticks(20 * FRAME),
        "the trim is a step of its own"
    );

    start(&mut state, clip);
    must(
        &mut state,
        "delete_clips",
        &json!({ "clips": [clip.0] }).to_string(),
    );
    poll_until(&mut state, |s| status(s)["state"] != "running");
    assert_eq!(status(&state)["state"], "failed");
    assert!(
        status(&state)["error"]
            .as_str()
            .unwrap()
            .contains("removed")
    );

    let place = json!({ "asset": asset.0 }).to_string();
    let again = Id(must(&mut state, "add_to_timeline", &place).created[0]);
    start(&mut state, again);
    must(&mut state, "save_project", "");
    stored_project(&mut state, "Next", &tmp.path().join("next"));
    assert_eq!(status(&state)["state"], "idle");
    std::thread::sleep(Duration::from_millis(300));
    state.poll();
    assert!(state.project().timeline.main.clips.is_empty());
    assert!(!state.is_dirty(), "a late result reaches no other project");
}

/// Playing opens no file on this thread, and an edit while it plays does not stop the sound: the
/// device keeps getting what it asks for, first the old mix and then the new one.
#[test]
fn an_edit_while_playing_makes_no_gap() {
    use reframe_audio::playback::NullBackend;
    use reframe_audio::playback::backend::OutputBackend;
    let device = NullBackend::new(48_000, 2).unwrap();
    let opened = device.clone();
    let factory =
        std::sync::Arc::new(move |_, _| Ok(Box::new(opened.clone()) as Box<dyn OutputBackend>));
    let tmp = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_audio(factory);
    stored_project(&mut state, "Sound", &tmp.path().join("project"));
    let file = write_test_audio(tmp.path(), "tone.wav", 6.0);
    let asset = state.import_media(&[file]).unwrap().imported[0];
    let place = json!({ "asset": asset.0 }).to_string();
    must(&mut state, "add_to_timeline", &place);
    let clip = state.project().timeline.audio[0].clips[0].id.0;

    must(&mut state, "play", "");
    let mut heard: Vec<f32> = Vec::new();
    // The device asks no faster than a real one: 480 frames take it 10 ms.
    let mut run = |state: &mut EditorState, seconds: f64| {
        for _ in 0..(seconds * 100.0) as usize {
            std::thread::sleep(Duration::from_millis(10));
            heard.extend(device.run(480));
            state.poll();
        }
    };
    run(&mut state, 1.0);
    let quieter = json!({ "clip": clip, "path": "audio.volume", "value": -6.0206 }).to_string();
    must(&mut state, "set_property", &quieter);
    run(&mut state, 1.0);
    let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
    // How soon it begins depends on the machine; that it does not wait for ever is what counts.
    let begins = left.iter().position(|s| s.abs() > 0.01).unwrap();
    assert!(
        begins < 48_000 / 2,
        "the first sound came after {begins} frames"
    );
    // Loudest sample of each 5 ms: never silence, then half as loud.
    let levels: Vec<f32> = left[begins..]
        .as_chunks::<240>()
        .0
        .iter()
        .map(|part| part.iter().fold(0.0, |most: f32, s| most.max(s.abs())))
        .collect();
    assert!(levels.iter().all(|level| *level > 0.2), "{levels:?}");
    assert!((levels[0] - 0.5).abs() < 0.02);
    assert!((levels.last().unwrap() - 0.25).abs() < 0.02);
    let position = state.playhead().as_secs_f64();
    let played = (left.len() - begins) as f64 / 48_000.0;
    assert!((position - played).abs() < 0.03, "{position} and {played}");
}

/// No clip is there any more at the end. The player keeps the last picture, and whatever is done with
/// the picture in the player means that one.
#[test]
fn the_last_picture_stays_at_the_end() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = new_state();
    stored_project(&mut state, "End", &tmp.path().join("project"));
    let (_, clip) = import_video_clip(&mut state, tmp.path(), 10);
    // At full scale a picture that stands still is not made again in another size.
    state.set_preview_scale(1.0).unwrap();
    // The file may end a little before its last frame would.
    let end = state.duration();
    assert!((9 * FRAME + 1..=10 * FRAME).contains(&end.0), "{end:?}");
    let picture = |state: &mut EditorState, time: i64| {
        state.seek(Ticks(time)).unwrap();
        render_preview(state)
    };
    let last = picture(&mut state, 9 * FRAME);
    assert_ne!(picture(&mut state, 8 * FRAME), last);
    assert_eq!(picture(&mut state, end.0), last);
    assert_eq!(state.playhead(), end);
    assert_eq!(state.clip_under([32.0, 18.0]), Some(clip));

    state.seek(Ticks(7 * FRAME)).unwrap();
    must(&mut state, "play", "");
    poll_until(&mut state, |state| !state.is_playing());
    assert_eq!(state.playhead(), end);
    let newest = state.preview().latest_generation();
    let shown = state.preview().wait_for(newest, Duration::from_secs(10));
    assert_eq!(shown.unwrap().frame.unwrap(), last);

    let still = |at: i64| json!({ "at": at.to_string() }).to_string();
    assert!(!call(&mut state, "add_still", &still(end.0 + 1)).ok);
    must(&mut state, "add_still", &still(end.0));
}
