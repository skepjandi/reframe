//! Behavioural regression tests for session actions that are easy to miss in a long edit flow.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::f32::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::{FrameRate, Id, TICKS_PER_SECOND};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioFileSettings, AudioFormat, Container, Encoder, ExportSettings as EncodeSettings, HwPolicy,
    RateControl, VideoCodec, export_audio,
};
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, action: &str, args: Value) -> Value {
    serde_json::from_str(&state.invoke_json(action, &args.to_string())).expect("action JSON")
}

fn must(state: &mut EditorState, action: &str, args: Value) -> Value {
    let result = call(state, action, args);
    assert!(result["ok"].as_bool().unwrap(), "{action}: {result}");
    result
}

fn text_clip(state: &mut EditorState) -> Id {
    let result = must(state, "add_text", json!({"text": "coverage"}));
    Id(result["created"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_u64()
        .unwrap())
}

#[test]
fn caption_formats_round_trip_through_session_and_history() {
    let mut state = EditorState::with_audio(silent_factory());

    let mut path_state = EditorState::with_audio(silent_factory());
    let paths = tempfile::tempdir().unwrap();
    let input = paths.path().join("captions.srt");
    let output = paths.path().join("written.vtt");
    fs::write(&input, "1\n00:00:00,000 --> 00:00:01,000\nFile cue\n").unwrap();
    must(
        &mut path_state,
        "import_captions",
        json!({"path": input.display().to_string()}),
    );
    assert_eq!(path_state.project().captions.cues.len(), 1);
    must(
        &mut path_state,
        "export_captions",
        json!({"format": "vtt", "path": output.display().to_string()}),
    );
    assert!(fs::read_to_string(output).unwrap().contains("File cue"));

    let samples = [
        ("srt", "1\n00:00:00,000 --> 00:00:01,000\nHello\n"),
        ("vtt", "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nHello\n"),
        ("lrc", "[00:00.00]Hello\n"),
        (
            "ass",
            "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:00.00,0:00:01.00,Hello\n",
        ),
    ];

    for (format, text) in samples {
        let imported = must(
            &mut state,
            "import_captions",
            json!({"text": text, "format": format}),
        );
        assert_eq!(imported["data"]["cues"], 1);
        assert_eq!(state.project().captions.cues.len(), 1);

        let exported = must(&mut state, "export_captions", json!({"format": format}));
        assert_eq!(exported["data"]["format"], format);
        assert!(exported["data"]["text"].as_str().unwrap().contains("Hello"));

        let before_bad_import = state.project_json();
        let failed = call(
            &mut state,
            "import_captions",
            json!({"text": "not a caption", "format": format}),
        );
        assert_eq!(failed["ok"], false);
        assert_eq!(state.project_json(), before_bad_import);

        must(&mut state, "undo", json!({}));
        assert!(state.project().captions.cues.is_empty());
        must(&mut state, "redo", json!({}));
        assert_eq!(state.project().captions.cues.len(), 1);

        must(&mut state, "remove_all_captions", json!({}));
        assert!(state.project().captions.cues.is_empty());
        must(&mut state, "undo", json!({}));
        assert_eq!(state.project().captions.cues.len(), 1);
        must(&mut state, "remove_all_captions", json!({}));
    }
}

#[test]
fn property_and_keyframe_actions_preserve_history_and_reject_bad_values_atomically() {
    let mut state = EditorState::with_audio(silent_factory());
    let clip = text_clip(&mut state);
    must(
        &mut state,
        "apply_filter",
        json!({"clip": clip.0, "filter": "mono"}),
    );
    must(
        &mut state,
        "set_mask",
        json!({"clip": clip.0, "shape": "circle"}),
    );
    must(
        &mut state,
        "set_transition",
        json!({"clip": clip.0, "edge": "tail", "kind": "fade"}),
    );
    must(
        &mut state,
        "set_animation",
        json!({"clip": clip.0, "slot": "in", "animation": "fade"}),
    );
    must(
        &mut state,
        "set_animation",
        json!({"clip": clip.0, "slot": "loop", "animation": "pulse"}),
    );
    must(&mut state, "set_chroma_key", json!({"clip": clip.0}));
    let effect = must(
        &mut state,
        "add_effect",
        json!({"clip": clip.0, "effect": "gaussian_blur", "params": {"radius": 5.0}}),
    );
    let effect_uid = effect["created"][0].as_u64().unwrap();

    for (path, value) in [
        ("opacity", json!(0.75)),
        ("blend", json!("multiply")),
        ("transform.position_x", json!(12.0)),
        ("transform.flip_h", json!(true)),
        ("crop.left", json!(0.1)),
        ("adjust.contrast", json!(0.2)),
        ("filter.intensity", json!(0.4)),
        ("mask.feather", json!(0.15)),
        ("mask.invert", json!(true)),
        ("mask.shape", json!("star")),
        ("chroma.intensity", json!(55.0)),
        ("chroma.shadow", json!(10.0)),
        ("chroma.color", json!("#00FF00FF")),
        ("transition_out.duration", json!(0.25)),
        ("animation_in.duration", json!(0.25)),
        ("animation_loop.duration", json!(0.5)),
        ("text.size", json!(24.0)),
        ("text.align", json!("right")),
        ("text.bold", json!(true)),
        ("audio.fade_in", json!(0.25)),
        ("audio.mute", json!(true)),
    ] {
        must(
            &mut state,
            "set_property",
            json!({"clip": clip.0, "path": path, "value": value}),
        );
        let current = must(
            &mut state,
            "get_property",
            json!({"clip": clip.0, "path": path}),
        );
        assert_eq!(current["data"], value, "path: {path}");
    }
    for (path, value) in [
        (format!("effect.{effect_uid}.radius"), json!(5.0)),
        (format!("effect.{effect_uid}.enabled"), json!(false)),
    ] {
        must(
            &mut state,
            "set_property",
            json!({"clip": clip.0, "path": path, "value": value}),
        );
        let current = must(
            &mut state,
            "get_property",
            json!({"clip": clip.0, "path": path}),
        );
        assert_eq!(current["data"], value, "path: {path}");
    }

    let unchanged = state.project_json();
    let failed = call(
        &mut state,
        "set_property",
        json!({"clip": clip.0, "path": "opacity", "value": "NaN"}),
    );
    assert_eq!(failed["ok"], false);
    assert!(failed["error"].as_str().is_some());
    assert_eq!(state.project_json(), unchanged);
    let unchanged = state.project_json();
    let failed = call(
        &mut state,
        "add_effect",
        json!({"clip": clip.0, "effect": "gaussian_blur", "params": {"radius": 100.0}}),
    );
    assert_eq!(failed["ok"], false);
    assert_eq!(state.project_json(), unchanged);

    must(&mut state, "seek", json!({"time": TICKS_PER_SECOND}));
    must(
        &mut state,
        "set_keyframe",
        json!({"clip": clip.0, "path": "opacity", "value": 0.5, "interpolation": "ease_in_out"}),
    );
    must(
        &mut state,
        "set_property",
        json!({"clip": clip.0, "path": "opacity", "value": 0.25}),
    );
    assert_eq!(
        must(
            &mut state,
            "get_property",
            json!({"clip": clip.0, "path": "opacity"}),
        )["data"],
        json!(0.25)
    );
    assert_eq!(
        state.project().timeline.clip(clip).unwrap().keyframes.len(),
        1
    );
    must(
        &mut state,
        "remove_keyframe",
        json!({"clip": clip.0, "path": "opacity"}),
    );
    assert!(
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .keyframes
            .is_empty()
    );
    must(&mut state, "undo", json!({}));
    assert_eq!(
        state.project().timeline.clip(clip).unwrap().keyframes.len(),
        1
    );
    must(&mut state, "redo", json!({}));
    assert!(
        state
            .project()
            .timeline
            .clip(clip)
            .unwrap()
            .keyframes
            .is_empty()
    );
    round_trip(
        &mut state,
        "toggle_keyframe",
        json!({"clip": clip.0, "path": "opacity"}),
    );
    round_trip(
        &mut state,
        "toggle_keyframe",
        json!({"clip": clip.0, "path": "opacity"}),
    );

    let registries: Value = serde_json::from_str(state.registries_json()).unwrap();
    assert!(registries["export_presets"].as_array().unwrap().len() > 1);
    assert!(
        registries["export_presets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|preset| preset["id"] == "mp4-h264")
    );
}

#[test]
fn visual_action_families_round_trip_as_single_undo_steps() {
    let mut state = EditorState::with_audio(silent_factory());
    let clip = text_clip(&mut state);

    let cases = [
        (
            "apply_filter",
            json!({"clip": clip.0, "filter": "mono", "intensity": 0.6}),
        ),
        ("remove_filter", json!({"clip": clip.0})),
        (
            "add_effect",
            json!({"clip": clip.0, "effect": "gaussian_blur"}),
        ),
        (
            "set_transition",
            json!({"clip": clip.0, "edge": "tail", "kind": "fade"}),
        ),
        ("remove_transition", json!({"clip": clip.0, "edge": "tail"})),
        (
            "set_animation",
            json!({"clip": clip.0, "slot": "in", "animation": "fade"}),
        ),
        ("remove_animation", json!({"clip": clip.0, "slot": "in"})),
        ("set_mask", json!({"clip": clip.0, "shape": "circle"})),
        ("remove_mask", json!({"clip": clip.0})),
        ("set_chroma_key", json!({"clip": clip.0})),
        ("remove_chroma_key", json!({"clip": clip.0})),
        (
            "add_marker",
            json!({"label": "cut", "time": TICKS_PER_SECOND}),
        ),
    ];

    for (action, args) in cases {
        let before = state.project().clone();
        must(&mut state, action, args);
        let after = state.project().clone();
        assert_ne!(after, before, "{action} did not change project state");
        must(&mut state, "undo", json!({}));
        assert_eq!(*state.project(), before, "{action} undo");
        must(&mut state, "redo", json!({}));
        assert_eq!(*state.project(), after, "{action} redo");
        if action == "add_effect" {
            let uid = state.project().timeline.clip(clip).unwrap().effects[0].uid;
            round_trip(
                &mut state,
                "remove_effect",
                json!({"clip": clip.0, "uid": uid}),
            );
        }
        if action == "add_marker" {
            let marker = state.project().markers.last().unwrap().id;
            round_trip(
                &mut state,
                "move_marker",
                json!({"marker": marker.0, "time": 2 * TICKS_PER_SECOND}),
            );
            round_trip(&mut state, "remove_marker", json!({"marker": marker.0}));
        }
    }
    let first_effect = must(
        &mut state,
        "add_effect",
        json!({"clip": clip.0, "effect": "gaussian_blur"}),
    );
    let second_effect = must(
        &mut state,
        "add_effect",
        json!({"clip": clip.0, "effect": "box_blur"}),
    );
    let first_uid = first_effect["created"][0].as_u64().unwrap();
    let second_uid = second_effect["created"][0].as_u64().unwrap();
    round_trip(
        &mut state,
        "reorder_effect",
        json!({"clip": clip.0, "uid": second_uid, "index": 0}),
    );
    round_trip(
        &mut state,
        "remove_effect",
        json!({"clip": clip.0, "uid": first_uid}),
    );
    round_trip(
        &mut state,
        "remove_effect",
        json!({"clip": clip.0, "uid": second_uid}),
    );
}

fn round_trip(state: &mut EditorState, action: &str, args: Value) {
    let before = state.project().clone();
    must(state, action, args);
    let after = state.project().clone();
    assert_ne!(after, before, "{action} did not change project state");
    must(state, "undo", json!({}));
    assert_eq!(*state.project(), before, "{action} undo");
    must(state, "redo", json!({}));
    assert_eq!(*state.project(), after, "{action} redo");
}

#[test]
fn timeline_edit_actions_keep_their_state_on_undo_and_redo() {
    let mut state = EditorState::with_audio(silent_factory());
    let first = text_clip(&mut state);
    let original = state.project_json();
    assert_eq!(
        call(&mut state, "add_track", json!({"kind": "main"}))["ok"],
        false
    );
    assert_eq!(state.project_json(), original);
    let overlay = state.project().timeline.overlay[0].id;

    round_trip(
        &mut state,
        "add_text",
        json!({"text": "nearby", "track": overlay.0, "start": 8 * TICKS_PER_SECOND}),
    );
    let crowded = must(
        &mut state,
        "add_text",
        json!({"text": "stacked", "start": 0}),
    );
    assert_eq!(crowded["created"].as_array().unwrap().len(), 2);
    let second = Id(crowded["created"][1].as_u64().unwrap());

    round_trip(
        &mut state,
        "trim_clip",
        json!({
            "clip": first.0, "edge": "tail", "delta": -TICKS_PER_SECOND / 2
        }),
    );
    round_trip(
        &mut state,
        "trim_clip",
        json!({"clip": first.0, "edge": "tail", "delta": TICKS_PER_SECOND / 30, "snap": true}),
    );
    round_trip(
        &mut state,
        "move_clip",
        json!({
            "clip": second.0, "start": 5 * TICKS_PER_SECOND
        }),
    );
    round_trip(
        &mut state,
        "move_clip",
        json!({"clip": second.0, "start": 8 * TICKS_PER_SECOND - TICKS_PER_SECOND / 100, "snap": true}),
    );
    must(
        &mut state,
        "select",
        json!({"clips": [first.0], "mode": "replace"}),
    );
    round_trip(&mut state, "duplicate_clips", json!({}));
    round_trip(
        &mut state,
        "delete_clips",
        json!({"clips": [first.0], "ripple": false}),
    );

    must(&mut state, "seek", json!({"time": 9 * TICKS_PER_SECOND}));
    round_trip(&mut state, "split_at_playhead", json!({"clip": second.0}));

    let first_audio = must(&mut state, "add_track", json!({"kind": "audio"}));
    let first_audio_id = first_audio["created"][0].as_u64().unwrap();
    let second_audio = must(&mut state, "add_track", json!({"kind": "audio"}));
    let second_audio_id = second_audio["created"][0].as_u64().unwrap();
    round_trip(
        &mut state,
        "reorder_track",
        json!({"track": second_audio_id, "index": 0}),
    );
    round_trip(&mut state, "remove_track", json!({"track": first_audio_id}));
    round_trip(
        &mut state,
        "remove_track",
        json!({"track": second_audio_id}),
    );
    round_trip(&mut state, "rename_project", json!({"name": "Edited"}));
    round_trip(
        &mut state,
        "set_canvas",
        json!({"width": 720, "height": 1280}),
    );
    round_trip(
        &mut state,
        "set_aspect",
        json!({"preset": "landscape16x9", "long_side": 1280}),
    );
    round_trip(&mut state, "set_magnet", json!({"on": false}));
    round_trip(
        &mut state,
        "set_background",
        json!({"background": {"solid": "#123456"}}),
    );
    round_trip(
        &mut state,
        "set_color",
        json!({"color": {"range": "hdr", "blending": "light"}}),
    );
    // Trying a setting shows it and changes nothing.
    let stored = state.project().canvas.color;
    let revision = state.revision();
    must(&mut state, "try_color", json!({"color": {"range": "hdr"}}));
    assert_ne!(state.tried_color(), Some(stored));
    assert!(state.tried_color().is_some());
    assert_eq!(
        (state.project().canvas.color, state.revision()),
        (stored, revision)
    );
    must(&mut state, "try_color", json!({}));
    assert_eq!(state.tried_color(), None);
    must(&mut state, "try_color", json!({"color": {"range": "hdr"}}));
    must(&mut state, "set_color", json!({"color": {"range": "hdr"}}));
    assert_eq!(state.tried_color(), None);
    must(&mut state, "undo", json!({}));
    must(&mut state, "set_scopes", json!({"on": true}));
    must(&mut state, "set_scopes", json!({"on": false}));
    must(
        &mut state,
        "set_hdr_view",
        json!({"window": true, "marks": true}),
    );
    must(&mut state, "set_hdr_view", json!({}));
    must(&mut state, "set_zoom", json!({"pps": 125.0}));
    must(&mut state, "zoom_by", json!({"factor": 1.5}));
    must(&mut state, "zoom_to_fit", json!({"width": 900.0}));
    must(&mut state, "set_snapping", json!({"on": false}));
    must(&mut state, "set_preview_scale", json!({"scale": 0.75}));
    must(&mut state, "seek", json!({"time": TICKS_PER_SECOND}));
    must(&mut state, "seek_frame", json!({"frame": 2}));
    must(&mut state, "step_frames", json!({"frames": 1}));
    must(&mut state, "jump_to_edge", json!({"forward": false}));
    must(
        &mut state,
        "set_loop",
        json!({"enabled": true, "start": 0, "end": TICKS_PER_SECOND}),
    );
    let playhead: Value = serde_json::from_str(&state.playhead_json()).unwrap();
    assert_eq!(playhead["loop_enabled"], true);
    assert_eq!(playhead["loop_start"], 0);
    assert_eq!(playhead["loop_end"], TICKS_PER_SECOND);
    let timeline: Value = serde_json::from_str(&state.timeline_json()).unwrap();
    assert_eq!(timeline["snapping"], false);
    let zoom: Value = serde_json::from_str(&state.zoom_json()).unwrap();
    assert!(zoom["pps"].as_f64().unwrap() > 0.0);
}

#[test]
fn generated_media_actions_import_place_freeze_and_remove_reversibly() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("project");
    let video = write_video(&temp.path().join("source.mp4"));
    let audio = write_audio(&temp.path().join("tone.wav"));
    let mut state = EditorState::with_audio(silent_factory());
    must(
        &mut state,
        "new_project",
        json!({
            "name": "Generated",
            "width": 64,
            "height": 36,
            "fps_num": 30,
            "fps_den": 1,
            "folder": folder.display().to_string()
        }),
    );
    let imported = must(
        &mut state,
        "import_media",
        json!({"paths": [video.display().to_string(), audio.display().to_string()]}),
    );
    assert_eq!(imported["created"].as_array().unwrap().len(), 2);
    let video_asset = Id(imported["created"][0].as_u64().unwrap());
    let audio_asset = Id(imported["created"][1].as_u64().unwrap());
    let unchanged = state.project_json();
    let negative = call(
        &mut state,
        "add_to_timeline",
        json!({"asset": video_asset.0, "start": -1}),
    );
    assert_eq!(negative["ok"], false);
    assert_eq!(state.project_json(), unchanged);

    let added_video = must(
        &mut state,
        "add_to_timeline",
        json!({"asset": video_asset.0, "start": 0}),
    );
    let video_clip = Id(added_video["created"][0].as_u64().unwrap());
    let unchanged = state.project_json();
    let refused = call(&mut state, "remove_asset", json!({"asset": video_asset.0}));
    assert_eq!(refused["ok"], false);
    let told = refused["error"].as_str().unwrap();
    assert!(told.starts_with("that file is used"), "{told}");
    assert_eq!(state.project_json(), unchanged);

    let frame = TICKS_PER_SECOND / 30;
    must(&mut state, "seek", json!({"time": 2 * frame}));
    round_trip(
        &mut state,
        "freeze_frame",
        json!({"clip": video_clip.0, "duration": frame}),
    );
    round_trip(&mut state, "reverse", json!({"clip": video_clip.0}));
    round_trip(
        &mut state,
        "set_speed",
        json!({"clip": video_clip.0, "rate": 2.0}),
    );
    let sticker = must(
        &mut state,
        "add_sticker",
        json!({"asset": video_asset.0, "start": TICKS_PER_SECOND}),
    );
    assert_eq!(sticker["created"].as_array().unwrap().len(), 2);
    let sticker_clip = Id(sticker["created"][1].as_u64().unwrap());
    round_trip(
        &mut state,
        "delete_clips",
        json!({"clips": [sticker_clip.0], "ripple": false}),
    );

    let wave = must(
        &mut state,
        "asset_waveform",
        json!({"asset": audio_asset.0, "buckets": 8}),
    );
    assert_eq!(wave["data"]["peaks"].as_array().unwrap().len(), 8);
    let audio_result = must(
        &mut state,
        "add_to_timeline",
        json!({"asset": audio_asset.0, "start": 0}),
    );
    let audio_clip = Id(audio_result["created"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_u64()
        .unwrap());
    let clip_wave = must(
        &mut state,
        "clip_waveform",
        json!({"clip": audio_clip.0, "buckets": 4}),
    );
    assert_eq!(clip_wave["data"]["peaks"].as_array().unwrap().len(), 4);
    let free_audio = must(
        &mut state,
        "add_to_timeline",
        json!({"asset": audio_asset.0, "start": 2 * TICKS_PER_SECOND}),
    );
    assert_eq!(free_audio["created"].as_array().unwrap().len(), 1);
    let second_audio_clip = free_audio["created"][0].as_u64().unwrap();

    round_trip(
        &mut state,
        "delete_clips",
        json!({"clips": [audio_clip.0, second_audio_clip], "ripple": false}),
    );
    round_trip(&mut state, "remove_asset", json!({"asset": audio_asset.0}));
}

fn write_video(path: &Path) -> PathBuf {
    let mut settings =
        EncodeSettings::new(64, 36, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(10);
    let mut encoder = Encoder::create(path, &settings).unwrap();
    for frame_index in 0..8 {
        let mut frame = Frame::new(64, 36).unwrap();
        for y in 0..36 {
            for x in 0..64 {
                frame.set_pixel(
                    x,
                    y,
                    [
                        (x * 255 / 64) as u8,
                        (y * 255 / 36) as u8,
                        (frame_index * 20) as u8,
                        255,
                    ],
                );
            }
        }
        encoder.push_video(&frame, i64::from(frame_index)).unwrap();
    }
    encoder.finish().unwrap();
    path.to_path_buf()
}

fn write_audio(path: &Path) -> PathBuf {
    let samples = (0..44_100)
        .map(|n| 0.5 * (TAU * 440.0 * n as f32 / 44_100.0).sin())
        .collect();
    let audio = Audio::from_interleaved(44_100, 1, samples).unwrap();
    export_audio(
        path,
        &audio,
        &AudioFileSettings::new(AudioFormat::Wav, 44_100, 1),
    )
    .unwrap();
    path.to_path_buf()
}

#[test]
fn one_drag_of_a_slider_is_one_undo_step() {
    type Edit = (&'static str, fn(f64) -> Value);
    let drags: [Edit; 5] = [
        (
            "set_transition",
            |x| json!({"edge": "head", "kind": "fade", "duration": (x * 1e8) as i64}),
        ),
        (
            "set_animation",
            |x| json!({"slot": "in", "animation": "fade", "duration": (x * 1e8) as i64}),
        ),
        (
            "apply_filter",
            |x| json!({"filter": "noir", "intensity": x / 10.0}),
        ),
        (
            "set_background",
            |x| json!({"background": {"solid": format!("#0000{:02X}", x as u8)}}),
        ),
        ("set_teleprompter", |x| json!({"speed": 100 + x as u32})),
    ];
    for (action, args) in drags {
        let mut state = EditorState::with_audio(silent_factory());
        text_clip(&mut state);
        let before = state.history().undo_len();
        for x in 1..=8 {
            must(&mut state, action, args(f64::from(x)));
        }
        assert_eq!(state.history().undo_len(), before + 1, "{action}");
    }
}

#[test]
fn undoing_a_teleprompter_setting_keeps_the_script() {
    let mut state = EditorState::with_audio(silent_factory());
    must(&mut state, "set_teleprompter", json!({"script": "Hello"}));
    must(&mut state, "set_teleprompter", json!({"speed": 210}));
    must(&mut state, "set_teleprompter", json!({"speed": 220}));
    must(&mut state, "undo", json!({}));
    let prompter = &state.project().teleprompter;
    assert_eq!(prompter.script, "Hello");
    assert!(![210, 220].contains(&prompter.speed));
}

#[test]
fn an_edge_trimmed_past_the_other_one_leaves_a_frame() {
    let frame = FrameRate::FPS_30.ticks_per_frame();
    for (edge, delta) in [("head", 1), ("tail", -1)] {
        let mut state = EditorState::with_audio(silent_factory());
        let clip = text_clip(&mut state);
        let delta = (delta * 60 * TICKS_PER_SECOND).to_string();
        let args = json!({"clip": clip.0.to_string(), "edge": edge, "delta": delta});
        must(&mut state, "trim_clip", args);
        let left = &state.project().timeline.overlay[0].clips[0];
        assert_eq!(left.duration, frame, "{edge}");
    }
}

#[test]
fn what_is_added_goes_over_what_is_there() {
    let mut state = EditorState::with_audio(silent_factory());
    let lower = text_clip(&mut state);
    must(&mut state, "add_text", json!({"text": "over it"}));
    // The lower track is free now, and hidden under the upper one.
    must(
        &mut state,
        "delete_clips",
        json!({"clips": [lower.0.to_string()]}),
    );
    let added = text_clip(&mut state);
    let overlay = &state.project().timeline.overlay;
    assert_eq!(overlay[0].clips[0].id, added);

    let mut locked = EditorState::with_audio(silent_factory());
    must(&mut locked, "add_track", json!({"kind": "overlay"}));
    let track = locked.project().timeline.overlay[0].id.0.to_string();
    let lock = json!({"track": track, "switch": "locked", "on": true});
    must(&mut locked, "set_track_switch", lock);
    text_clip(&mut locked);
    assert_eq!(locked.project().timeline.overlay.len(), 2);
}

#[test]
fn a_compound_of_clips_on_two_tracks_says_what_is_wrong() {
    let mut state = EditorState::with_audio(silent_factory());
    let clips = [text_clip(&mut state), text_clip(&mut state)].map(|id| id.0.to_string());
    assert_eq!(state.project().timeline.overlay.len(), 2);
    let refused = call(&mut state, "group_clips", json!({"clips": clips}));
    assert!(refused["error"].as_str().unwrap().contains("one track"));
    must(&mut state, "group_clips", json!({"clips": clips[..1]}));
}

#[test]
fn a_second_marker_at_the_same_place_is_the_first() {
    let mut state = EditorState::with_audio(silent_factory());
    let first = must(&mut state, "add_marker", json!({}));
    let again = must(&mut state, "add_marker", json!({}));
    assert_eq!(first["created"], again["created"]);
    assert_eq!(state.project().markers.len(), 1);
    must(&mut state, "add_marker", json!({"label": "Chorus"}));
    assert_eq!(state.project().markers.len(), 2);
}

#[test]
fn a_file_with_the_id_of_an_undone_one_has_its_own_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    let folder = dir.path().join("project").display().to_string();
    must(&mut state, "save_project_as", json!({"folder": folder}));
    let mut strips = Vec::new();
    for (name, shade) in [("a.png", 0), ("b.png", 255)] {
        let path = dir.path().join(name);
        let frame = Frame::from_rgba(64, 64, vec![shade; 64 * 64 * 4]).unwrap();
        fs::write(&path, reframe_media::encode_png(&frame).unwrap()).unwrap();
        must(
            &mut state,
            "import_media",
            json!({"paths": [path.display().to_string()]}),
        );
        let asset = state.project().assets[0].id.0.to_string();
        must(&mut state, "add_to_timeline", json!({"assets": [asset]}));
        let clip = &state.timeline_snapshot().tracks[0].clips[0];
        strips.push((clip.id, clip.thumb.clone().unwrap()));
        must(&mut state, "undo", json!({}));
        must(&mut state, "undo", json!({}));
        assert!(state.project().assets.is_empty());
    }
    assert_eq!(strips[0].0, strips[1].0, "undo gives the id back");
    assert_ne!(strips[0].1, strips[1].1);
}

#[test]
fn a_refusal_names_what_the_user_sees() {
    let mut state = EditorState::with_audio(silent_factory());
    let clip = text_clip(&mut state).0.to_string();
    let error = |state: &mut EditorState, action: &str, args: Value| {
        let refused = call(state, action, args);
        refused["error"].as_str().unwrap().to_owned()
    };
    for path in ["crop.left", "crop.right"] {
        let half = json!({"clip": clip, "path": path, "value": 0.6});
        let result = call(&mut state, "set_property", half);
        if path == "crop.right" {
            let told = result["error"].as_str().unwrap();
            assert_eq!(told, "the crop has to leave some of the picture");
        }
    }
    let track = state.project().timeline.overlay[0].id.0.to_string();
    let lock = json!({"track": track, "switch": "locked", "on": true});
    must(&mut state, "set_track_switch", lock);
    let told = error(&mut state, "delete_clips", json!({"clips": [clip]}));
    assert_eq!(told, "the track Overlay 1 is locked; unlock it first");
}
