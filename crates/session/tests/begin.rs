#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Starting a video, a photo or a design.

use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::graphic::NodeKind;
use reframe_core::{Id, ProjectKind};
use reframe_frame::Frame;
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn editor() -> EditorState {
    EditorState::with_audio(silent_factory())
}

fn call(state: &mut EditorState, name: &str, args: Value) -> Value {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let out = call(state, name, args);
    assert_eq!(out["ok"], true, "{name}: {out}");
    out
}

fn photo(folder: &Path, (width, height): (u32, u32)) -> PathBuf {
    let frame = Frame::filled(width, height, [200, 80, 20, 255]).unwrap();
    let path = folder.join("Beach.jpg");
    fs::write(&path, reframe_media::encode_jpeg(&frame, 90).unwrap()).unwrap();
    path
}

fn open_still(state: &EditorState) -> Option<Id> {
    state
        .project_snapshot()
        .open_still
        .map(|still| Id(still.still.id))
}

#[test]
fn a_design_begins_with_an_empty_picture_that_is_open() {
    let mut state = editor();
    must(
        &mut state,
        "new_project",
        json!({ "kind": "design", "width": 1081, "height": 1350 }),
    );
    let project = state.project();
    assert_eq!(project.kind, ProjectKind::Design);
    assert_eq!(project.clip_count(), 0);
    let still = &project.stills[0];
    // A video cannot be 1081 pixels wide, a picture can.
    assert_eq!((still.width, still.height), (1081, 1350));
    assert_eq!((project.canvas.width, project.canvas.height), (1080, 1350));
    assert_eq!(open_still(&state), Some(still.id));
    assert!(!state.is_dirty(), "nothing was made yet that could be lost");
    assert!(!state.history_snapshot().can_undo);
    // By what it is for.
    must(
        &mut state,
        "new_project",
        json!({ "kind": "design", "purpose": "youtube" }),
    );
    let still = &state.project().stills[0];
    assert_eq!(still.purpose.as_deref(), Some("youtube"));
    for wrong in [
        json!({ "kind": "design" }),
        json!({ "kind": "design", "width": 100_000, "height": 100_000 }),
        json!({ "kind": "design", "purpose": "nothing" }),
        json!({ "kind": "poster", "width": 100, "height": 100 }),
        json!({ "kind": "video", "width": 100 }),
        json!({ "kind": "photo" }),
    ] {
        let before = state.project().clone();
        assert_eq!(
            call(&mut state, "new_project", wrong.clone())["ok"],
            false,
            "{wrong}"
        );
        assert_eq!(state.project(), &before, "the open project stays");
    }
}

#[test]
fn a_photo_project_has_the_size_of_its_photo_and_opens_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let file = photo(dir.path(), (333, 500));
    let bytes = fs::read(&file).unwrap();
    let mut state = editor();
    state.set_config_dir(Some(config));
    let folder = dir.path().join("project");
    let args = json!({ "kind": "photo", "photo": file, "folder": folder });
    must(&mut state, "new_project", args.clone());
    let project = state.project();
    assert_eq!(
        (project.kind, project.name.as_str()),
        (ProjectKind::Photo, "Beach")
    );
    let still = &project.stills[0];
    assert_eq!((still.width, still.height), (333, 500));
    let reframe_core::ClipKind::Graphic(graphic) = &still.clip.kind else {
        panic!("no graphic");
    };
    assert!(
        matches!(graphic.nodes[0].kind, NodeKind::Image { asset, .. } if asset == project.assets[0].id)
    );
    let still = still.id;
    assert_eq!(open_still(&state), Some(still));
    assert!(
        !state.history_snapshot().can_undo,
        "the photo is where it begins"
    );
    assert_eq!(fs::read(&file).unwrap(), bytes);

    // The list of projects tells what it is and shows it.
    let recent: Value = serde_json::from_str(&state.recent_json()).unwrap();
    assert_eq!(recent[0]["kind"], "photo");
    assert!(Path::new(recent[0]["poster"].as_str().unwrap()).is_file());

    drop(state);

    // Opened again it shows the photo; with something on the timeline it is a video like any other.
    let mut state = editor();
    must(&mut state, "open_project", json!({ "folder": folder }));
    assert_eq!(open_still(&state), Some(still));
    let asset = state.project().assets[0].id;
    must(&mut state, "add_to_timeline", json!({ "asset": asset.0 }));
    must(&mut state, "set_project_kind", json!({ "kind": "video" }));
    must(&mut state, "undo", json!({}));
    assert_eq!(state.project().kind, ProjectKind::Photo);
    must(&mut state, "save_project", json!({}));
    drop(state);
    let mut state = editor();
    must(&mut state, "open_project", json!({ "folder": folder }));
    assert_eq!(open_still(&state), None);
}

#[test]
fn a_photo_that_cannot_be_used_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = editor();
    let broken = dir.path().join("broken.jpg");
    fs::write(&broken, b"no picture").unwrap();
    let small = photo(dir.path(), (8, 8));
    let folder = dir.path().join("project");
    for file in [broken, small, dir.path().join("missing.jpg")] {
        let args = json!({ "kind": "photo", "photo": file, "folder": folder });
        let out = call(&mut state, "new_project", args);
        assert_eq!(out["ok"], false, "{out}");
        assert!(!folder.exists(), "{out}");
    }
    // Without a folder there is no place for the photo.
    let file = photo(dir.path(), (40, 40));
    let out = call(
        &mut state,
        "new_project",
        json!({ "kind": "photo", "photo": file }),
    );
    assert!(out["error"].as_str().unwrap().contains("folder"), "{out}");
}
