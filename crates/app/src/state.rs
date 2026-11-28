//! The editor's state and actions without Qt, so they are unit-tested without a window. The
//! `Editor` QObject forwards to this and publishes the snapshot; QML never touches the project.

use reframe_core::{Canvas, FrameRate, Project, ProjectError};
use serde::Serialize;

pub struct EditorState {
    project: Project,
}

#[derive(Serialize)]
struct Snapshot<'a> {
    name: &'a str,
    width: u32,
    height: u32,
    fps: f64,
    duration_secs: f64,
    main_clips: usize,
    overlay_tracks: usize,
    audio_tracks: usize,
}

impl EditorState {
    /// A new empty 1080x1920 (vertical) project at 30 fps, the shape most short-form video has.
    pub fn new() -> EditorState {
        EditorState {
            project: Project::untitled(),
        }
    }

    pub fn new_project(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        fps: FrameRate,
    ) -> Result<(), ProjectError> {
        self.project = Project::new(
            name,
            Canvas {
                width,
                height,
                frame_rate: fps,
            },
        )?;
        Ok(())
    }

    pub fn snapshot_json(&self) -> String {
        let project = &self.project;
        let snapshot = Snapshot {
            name: &project.name,
            width: project.canvas.width,
            height: project.canvas.height,
            fps: project.canvas.frame_rate.as_f64(),
            duration_secs: project.duration().as_secs_f64(),
            main_clips: project.timeline.main.clips.len(),
            overlay_tracks: project.timeline.overlay.len(),
            audio_tracks: project.timeline.audio.len(),
        };
        serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_owned())
    }
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_editor_has_an_empty_vertical_project() {
        let state = EditorState::new();
        let snapshot: serde_json::Value = serde_json::from_str(&state.snapshot_json()).unwrap();
        assert_eq!(snapshot["name"], "Untitled");
        assert_eq!(snapshot["width"], 1080);
        assert_eq!(snapshot["height"], 1920);
        assert_eq!(snapshot["fps"], 30.0);
        assert_eq!(snapshot["main_clips"], 0);
    }

    #[test]
    fn new_project_rejects_a_bad_canvas_and_keeps_the_old_project() {
        let mut state = EditorState::new();
        assert!(
            state
                .new_project("Wide", 1081, 1920, FrameRate::FPS_24)
                .is_err()
        );
        let snapshot: serde_json::Value = serde_json::from_str(&state.snapshot_json()).unwrap();
        assert_eq!(snapshot["name"], "Untitled");

        state
            .new_project("Wide", 1920, 1080, FrameRate::FPS_24)
            .unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(&state.snapshot_json()).unwrap();
        assert_eq!(snapshot["name"], "Wide");
        assert_eq!(snapshot["fps"], 24.0);
    }
}
