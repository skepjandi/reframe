#![allow(clippy::unwrap_used, clippy::panic)]
//! The cut for other editors, with finished clips beside it.

use std::path::Path;
use std::time::{Duration, Instant};

use reframe_core::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_session::audio_engine::silent_factory;
use reframe_session::export_job::ExportState;
use reframe_session::state::EditorState;
use serde_json::{Value, json};
use tempfile::TempDir;

fn titled(folder: &Path) -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(folder.join("settings")));
    let project = folder.join("project");
    state
        .new_project("Trip", 160, 90, FrameRate::FPS_30, Some(&project), false)
        .unwrap();
    let (start, half) = (Ticks::ZERO, Ticks(TICKS_PER_SECOND / 2));
    state
        .add_text("Hello", None, None, Some(start), Some(half))
        .unwrap();
    state
}

fn wait(state: &mut EditorState) -> ExportState {
    let limit = Instant::now() + Duration::from_secs(60);
    while state.export_status().state == ExportState::Running {
        assert!(Instant::now() < limit);
        state.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    state.export_status().state
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_timeline_comes_after_its_clips_and_points_to_them() {
    let folder = TempDir::new().unwrap();
    let mut state = titled(folder.path());
    let out = folder.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let file = out.join("My cut.otio");
    let args = json!({ "path": file, "draw": "graphics" });
    let started = state.invoke("export_timeline", &args);
    assert!(started.ok, "{:?}", started.error);
    assert_eq!(
        (&started.data["drawing"], &started.data["lost"]),
        (&json!(1), &json!([]))
    );
    assert!(!file.exists(), "not before its clips are there");
    assert_eq!(wait(&mut state), ExportState::Finished);
    assert_eq!(names(&out), ["My cut clips", "My cut.otio"]);
    let clips = names(&out.join("My cut clips"));
    let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert!(
        written
            .to_string()
            .contains(&format!("My%20cut%20clips/{}", clips[0]))
    );
    let video = reframe_media::probe(out.join("My cut clips").join(&clips[0])).unwrap();
    assert!(video.audio.is_none() && video.video.unwrap().has_alpha);
}

#[test]
fn a_cancelled_one_takes_its_clips_away() {
    let folder = TempDir::new().unwrap();
    let mut state = titled(folder.path());
    let out = folder.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let args = json!({ "path": out.join("a.otio"), "draw": "graphics" });
    assert!(state.invoke("export_timeline", &args).ok);
    state.cancel_export().unwrap();
    assert_eq!(wait(&mut state), ExportState::Cancelled);
    assert!(names(&out).is_empty());
    // Without clips to draw it is there at once.
    let args = json!({ "path": out.join("a.otio") });
    assert!(state.invoke("export_timeline", &args).ok);
    assert_eq!(names(&out), ["a.otio"]);
}
