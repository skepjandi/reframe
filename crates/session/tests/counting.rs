#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Work counters for the editor's published JSON. These are ordinary tests, not timings: they
//! count bytes the editor publishes for one playhead step on fixed timelines and assert against
//! the values measured on the current code. The constants are today's behaviour plus a tenth, for a new field here and there.
//! An improvement passes; a regression fails. When an issue lowers a count, lower its constant in
//! the same change.

use std::path::{Path, PathBuf};

use reframe_core::clip::ClipKind;
use reframe_core::{FrameRate, Id, Operation, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::{Container, Encoder, ExportSettings, HwPolicy, VideoCodec};
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;

/// Bytes of `timeline_json()` published for one playhead step on a 50-clip timeline. #137 lowers
/// this by publishing only what a playhead step changes.
const TIMELINE_BYTES_50_MAX: usize = 27_000;
/// The same on a 500-clip timeline. Must scale no worse than the 50-clip count. #137.
const TIMELINE_BYTES_500_MAX: usize = 268_000;
/// Bytes of `inspector_json()` published for one playhead step on a 500-clip timeline with
/// nothing selected. #137.
const INSPECTOR_BYTES_MAX: usize = 400;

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
/// track, and the playhead at zero.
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
    state
}

/// Bytes published by one playhead step: the timeline JSON and the inspector JSON.
fn step_bytes(state: &mut EditorState) -> (usize, usize) {
    state.step_frames(1).unwrap();
    assert!(
        state.take_changed().playhead,
        "a playhead step marks the playhead changed"
    );
    (state.timeline_json().len(), state.inspector_json().len())
}

#[test]
fn playhead_step_publishes_bounded_timeline_json_on_50_clips() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = timeline_with(dir.path(), 50);
    let (timeline, _) = step_bytes(&mut state);
    assert!(
        timeline <= TIMELINE_BYTES_50_MAX,
        "timeline JSON {timeline} bytes > {TIMELINE_BYTES_50_MAX}"
    );
}

#[test]
fn playhead_step_publishes_bounded_json_on_500_clips() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = timeline_with(dir.path(), 500);
    let (timeline, inspector) = step_bytes(&mut state);
    assert!(
        timeline <= TIMELINE_BYTES_500_MAX,
        "timeline JSON {timeline} bytes > {TIMELINE_BYTES_500_MAX}"
    );
    assert!(
        inspector <= INSPECTOR_BYTES_MAX,
        "inspector JSON {inspector} bytes > {INSPECTOR_BYTES_MAX}"
    );
}
