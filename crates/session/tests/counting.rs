#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Work counters for the editor's published JSON. These are ordinary tests, not timings: they
//! count bytes the editor publishes for one user action on fixed timelines and assert against the
//! values measured on the current code. Each constant is the measured count plus a tenth, for a
//! new field here and there. An improvement passes; a regression fails. When an issue lowers a
//! count, lower its constant in the same change.

use std::path::{Path, PathBuf};

use reframe_core::clip::ClipKind;
use reframe_core::{FrameRate, Id, Operation, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::{Container, Encoder, ExportSettings, HwPolicy, VideoCodec};
use reframe_session::audio_engine::silent_factory;
use reframe_session::selection::SelectMode;
use reframe_session::state::EditorState;

/// Bytes published for one playhead step on a 50-clip timeline: the playhead JSON and the
/// inspector JSON (the frame index moved), with the key of its tiles. The timeline is not republished. #137.
const PLAYHEAD_BYTES_50_MAX: usize = 560;
/// The same on a 500-clip timeline. #137.
const PLAYHEAD_BYTES_500_MAX: usize = 560;
/// Bytes of the timeline delta published when one clip changes on a 500-clip timeline: that clip
/// and nothing else. #137.
const ONE_CLIP_DELTA_BYTES_MAX: usize = 557;
/// Bytes of `selection_json()` published for a selection change on a 500-clip timeline. The
/// timeline is not republished. The inspector is republished too but not counted here: its size
/// is the selected clip's own content, outside #137. #137.
const SELECTION_BYTES_MAX: usize = 47;

const FPS: u32 = 10;

fn fps() -> FrameRate {
    FrameRate::new(FPS, 1).unwrap()
}

/// A two-second 64x36 H.264 MP4 written with the media crate's encoder.
fn write_clip(path: &Path) {
    let mut settings = ExportSettings::new(64, 36, fps(), VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(path, &settings).unwrap();
    for n in 0..20i64 {
        let mut frame = Frame::new(64, 36).unwrap();
        for px in frame.data_mut().as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[(n * 9) as u8, 80, 160, 255]);
        }
        encoder.push_video(&frame, n).unwrap();
    }
    encoder.finish().unwrap();
}

/// A new project with `clips` one-second clips of one imported file, back to back on the main
/// track, and the playhead at zero. The setup's pending changes are taken, so a test measures
/// only the action it makes.
fn timeline_with(dir: &Path, clips: i64) -> EditorState {
    let video = dir.join("clip.mp4");
    write_clip(&video);
    let project_dir = dir.join("project");
    let mut state = EditorState::with_audio(silent_factory());
    state
        .new_project(
            "counting",
            64,
            36,
            fps(),
            Some(project_dir.as_path()),
            false,
        )
        .unwrap();
    let report = state.import_media(&[PathBuf::from(&video)]).unwrap();
    let asset: Id = *report.imported.first().expect("imported");
    let track = state.project().timeline.main.id;
    for i in 0..clips {
        state
            .apply(Operation::AddClip {
                track,
                kind: ClipKind::Media { asset },
                start: Ticks(i * TICKS_PER_SECOND),
                duration: Ticks(TICKS_PER_SECOND),
                trim_in: Ticks(0),
            })
            .unwrap();
    }
    state.seek(Ticks::ZERO).unwrap();
    let _ = state.take_changed();
    state
}

/// Bytes published by one playhead step: the playhead JSON, plus the inspector JSON when the
/// frame index moved. The timeline is not republished.
fn playhead_step_bytes(state: &mut EditorState) -> usize {
    state.step_frames(1).unwrap();
    let changed = state.take_changed();
    assert!(
        changed.playhead,
        "a playhead step marks the playhead changed"
    );
    assert!(
        !changed.timeline,
        "a playhead step does not republish the timeline"
    );
    let inspector = if changed.inspector {
        state.inspector_json().len()
    } else {
        0
    };
    state.playhead_json().len() + inspector
}

#[test]
fn playhead_step_publishes_bounded_json_on_50_clips() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = timeline_with(dir.path(), 50);
    let bytes = playhead_step_bytes(&mut state);
    assert!(
        bytes <= PLAYHEAD_BYTES_50_MAX,
        "playhead step publishes {bytes} bytes > {PLAYHEAD_BYTES_50_MAX}"
    );
}

#[test]
fn playhead_step_publishes_bounded_json_on_500_clips() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = timeline_with(dir.path(), 500);
    let bytes = playhead_step_bytes(&mut state);
    assert!(
        bytes <= PLAYHEAD_BYTES_500_MAX,
        "playhead step publishes {bytes} bytes > {PLAYHEAD_BYTES_500_MAX}"
    );
}

#[test]
fn changing_one_clip_publishes_only_that_clip() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = timeline_with(dir.path(), 500);
    // The first delta is the full copy; the next one is relative to it.
    let _ = state.timeline_delta();
    let target = state.project().timeline.main.clips[250].id;
    state
        .apply(Operation::Reverse {
            clip: target,
            reverse: true,
        })
        .unwrap();
    let changed = state.take_changed();
    assert!(changed.timeline, "a clip edit marks the timeline changed");
    let delta = state.timeline_delta();
    let bytes = delta.len();
    let value: serde_json::Value = serde_json::from_str(&delta).unwrap();
    let clips = value["clips"].as_array().unwrap();
    assert_eq!(
        clips.len(),
        1,
        "one clip changed, so one clip is sent: {delta}"
    );
    assert_eq!(clips[0]["id"], target.0, "the clip sent is the one changed");
    assert!(
        value["removed"].as_array().unwrap().is_empty(),
        "no clip was removed"
    );
    assert!(value["tracks"].is_null(), "the track rows did not change");
    assert!(
        bytes <= ONE_CLIP_DELTA_BYTES_MAX,
        "one-clip delta is {bytes} bytes > {ONE_CLIP_DELTA_BYTES_MAX}"
    );
}

#[test]
fn selecting_a_clip_publishes_only_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = timeline_with(dir.path(), 500);
    let target = state.project().timeline.main.clips[250].id;
    state.select(&[target], SelectMode::Replace);
    let changed = state.take_changed();
    assert!(changed.selection, "a selection marks the selection changed");
    assert!(
        !changed.timeline,
        "a selection does not republish the timeline"
    );
    let bytes = state.selection_json().len();
    assert!(
        bytes <= SELECTION_BYTES_MAX,
        "selection publishes {bytes} bytes > {SELECTION_BYTES_MAX}"
    );
}
