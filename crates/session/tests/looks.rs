#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The pictures on the tiles of filters, looks, effects, transitions, animations and text styles.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use reframe_core::Id;
use reframe_frame::Frame;
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let out: Value = serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap();
    assert_eq!(out["ok"], true, "{name}: {out}");
    out
}

fn photo(folder: &Path, name: &str, warm: bool) -> std::path::PathBuf {
    let mut frame = Frame::new(320, 180).unwrap();
    for y in 0..180 {
        for x in 0..320 {
            let (a, b) = ((x * 255 / 320) as u8, (y * 255 / 180) as u8);
            let line = if (x / 20 + y / 20) % 2 == 0 { 40 } else { 0 };
            let pixel = if warm {
                [255 - line, a, b, 255]
            } else {
                [a, 200 - line, 255, 255]
            };
            frame.set_pixel(x, y, pixel);
        }
    }
    let path = folder.join(name);
    fs::write(&path, reframe_media::encode_jpeg(&frame, 90).unwrap()).unwrap();
    path
}

/// Two photos beside each other, the second one selected.
fn bench(folder: &Path) -> (EditorState, u64) {
    let mut state = EditorState::with_audio(silent_factory());
    let to = folder.join("project");
    state
        .new_project(
            "Looks",
            320,
            180,
            reframe_core::FrameRate::FPS_30,
            Some(&to),
            false,
        )
        .unwrap();
    let files = [photo(folder, "a.jpg", true), photo(folder, "b.jpg", false)];
    let mut clip = 0;
    for asset in state.import_media(&files).unwrap().imported {
        let made = must(&mut state, "add_to_timeline", json!({ "asset": asset.0 }));
        clip = made["created"][0].as_u64().unwrap();
    }
    must(
        &mut state,
        "select",
        json!({ "clips": [clip], "mode": "replace" }),
    );
    (state, clip)
}

fn key(state: &EditorState) -> String {
    let inspector: Value = serde_json::from_str(&state.inspector_json()).unwrap();
    inspector["look_key"].as_str().unwrap().to_owned()
}

fn tile(state: &EditorState, clip: u64, what: &str, phase: &str) -> Arc<Frame> {
    let id = format!("thumbs/look/{clip}/{what}/64/{}{phase}", key(state));
    let picture = state.provider_hub().image(&id).expect(&id);
    if let Ok(folder) = std::env::var("REFRAME_KEEP_TILES") {
        let name = format!("{}{}.jpg", what.replace('/', "-"), phase.replace('/', "-"));
        let jpeg = reframe_media::encode_jpeg(&picture, 92).unwrap();
        fs::write(Path::new(&folder).join(name), jpeg).unwrap();
    }
    picture
}

#[test]
fn every_choice_has_a_picture_of_the_selected_clip() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, clip) = bench(dir.path());
    let registries: Value = serde_json::from_str(state.registries_json()).unwrap();
    let ids = |list: &str| -> Vec<String> {
        let entries = registries[list].as_array().unwrap().iter();
        entries
            .map(|e| e["id"].as_str().or(e.as_str()).unwrap().to_owned())
            .collect()
    };
    // No two filters or looks are the same picture.
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let filters = ids("filters").into_iter().map(|id| format!("filter/{id}"));
    let looks = ["lut/warm-gold", "lut/cool-mist"].map(str::to_owned);
    for what in filters.chain(looks) {
        let picture = tile(&state, clip, &what, "");
        assert_eq!(picture.height(), 64);
        assert!(!seen.contains(&picture.data().to_vec()), "{what}");
        seen.push(picture.data().to_vec());
    }
    for effect in ids("effects") {
        tile(&state, clip, &format!("effect/{effect}"), "");
    }

    // Something that moves goes from one picture to the other.
    for transition in ids("transitions") {
        let (first, last) = ("/0", "/7");
        let what = format!("head/{transition}");
        let round = [
            tile(&state, clip, &what, first),
            tile(&state, clip, &what, last),
        ];
        assert_ne!(round[0].data(), round[1].data(), "{transition}");
    }
    for what in ["tail/fade", "in/fade", "out/fade", "loop/pulse"] {
        let round = ["/0", "/5"].map(|phase| tile(&state, clip, what, phase));
        assert_ne!(round[0].data(), round[1].data(), "{what}");
    }
    for camera in ids("camera_presets") {
        tile(&state, clip, &format!("whole/{camera}"), "");
    }

    // The pictures are of the clip as it was, so a choice does not make them all anew.
    let before = key(&state);
    let filter = &ids("filters")[0];
    must(&mut state, "apply_filter", json!({ "filter": filter }));
    assert_eq!(key(&state), before);
    must(
        &mut state,
        "set_property",
        json!({ "path": "opacity", "value": 0.5 }),
    );
    assert_ne!(key(&state), before);

    for unknown in ["sort/x/64/k", "lut/none/64/k", "head/fade/64/k/1/2"] {
        let id = format!("thumbs/look/{clip}/{unknown}");
        assert!(state.provider_hub().image(&id).is_err(), "{unknown}");
    }
    must(&mut state, "delete_clips", json!({ "clips": [clip] }));
    assert!(state.project().clip(Id(clip)).is_none());
    let id = format!("thumbs/look/{clip}/filter/{filter}/64/later");
    assert_eq!(state.provider_hub().image(&id).unwrap().data(), [0; 4]);
}

#[test]
fn a_text_style_is_written_in_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (state, _) = bench(dir.path());
    let registries: Value = serde_json::from_str(state.registries_json()).unwrap();
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for preset in registries["text_presets"].as_array().unwrap() {
        let id = preset["id"].as_str().unwrap();
        let picture = tile(&state, 0, &format!("text/{id}"), "").data().to_vec();
        assert!(!seen.contains(&picture), "{id} looks like another style");
        seen.push(picture);
    }
}
