#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Drafts beside an open project: what reaches it, what does not, and what outlives the session.

use reframe_core::store::AUTOSAVE_DIR;
use reframe_core::{FrameRate, Id, Operation, Project, Rgba, Ticks};
use reframe_session::audio_engine::silent_factory;
use reframe_session::error::AppError;
use reframe_session::export_job::ExportSettings;
use reframe_session::state::EditorState;

const SECOND: i64 = reframe_core::TICKS_PER_SECOND;

fn editor(folder: Option<&std::path::Path>) -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    state
        .new_project("Beach", 128, 72, FrameRate::FPS_30, folder, false)
        .unwrap();
    state
}

fn mark(state: &mut EditorState, second: i64, label: &str) -> Id {
    let op = Operation::AddMarker {
        time: Ticks(second * SECOND),
        label: label.to_owned(),
        color: Rgba::WHITE,
        follow: false,
    };
    state.apply(op).unwrap().created[0]
}

fn labels(project: &Project) -> Vec<&str> {
    let markers = project.markers.iter();
    markers.map(|marker| marker.label.as_str()).collect()
}

#[test]
fn a_draft_reaches_the_project_as_one_step_beside_what_the_user_did() {
    let mut state = editor(None);
    mark(&mut state, 1, "start");
    let before = state.project().clone();
    let number = state.open_draft("writer", "Two more marks").unwrap();
    let draft = state.draft_editor(number).unwrap();
    mark(draft, 2, "a");
    mark(draft, 3, "b");
    assert!(draft.undo().unwrap() && draft.redo().unwrap());
    assert_eq!(state.project(), &before);
    mark(&mut state, 4, "mine");
    let own = state.project().clone();

    let look = |draft: serde_json::Value| serde_json::json!({ "draft": draft });
    assert!(state.invoke("look_at_draft", &look(number.into())).ok);
    assert!(state.invoke("look_at_draft", &look(().into())).ok);
    assert_eq!(state.project(), &own);
    let shown = state.draft_changes(number).unwrap();
    let turn = state.begin_turn("reframe", "Mark it");
    let receipt = state.apply_draft(number, &turn).unwrap();
    assert_eq!(receipt.changes, shown.changes);
    assert_eq!(labels(state.project()), ["start", "a", "b", "mine"]);
    assert!(state.drafts().is_empty());
    assert!(matches!(
        state.apply_draft(number, &turn),
        Err(AppError::NotFound(_))
    ));
    assert_eq!(state.undo_turn(&turn).unwrap(), 1);
    assert_eq!(state.project(), &own);
}

#[test]
fn two_drafts_that_change_the_same_thing_do_not_overwrite_each_other() {
    let mut state = editor(None);
    let marker = mark(&mut state, 1, "start");
    let mut drafts = [0; 2];
    for (draft, second) in drafts.iter_mut().zip([5, 6]) {
        *draft = state.open_draft("writer", "Move it").unwrap();
        let op = Operation::MoveMarker {
            marker,
            time: Ticks(second * SECOND),
        };
        state.draft_editor(*draft).unwrap().apply(op).unwrap();
    }
    let args = serde_json::json!({ "draft": drafts[0] });
    assert!(state.invoke("accept_draft", &args).ok);
    let after = state.project().clone();
    for refused in [
        state.draft_changes(drafts[1]).map(drop),
        state.accept_draft(drafts[1]).map(drop),
    ] {
        let error = refused.unwrap_err();
        assert!(matches!(error, AppError::Stale(_)));
        assert!(
            error.to_string().contains(&format!("marker {marker}")),
            "{error}"
        );
    }
    assert_eq!(state.project(), &after);
    // It is still there to look at, and goes when the user says so.
    assert_eq!(state.drafts().len(), 1);
    let args = serde_json::json!({ "draft": drafts[1] });
    assert!(state.invoke("discard_draft", &args).ok);
    assert!(state.draft_editor(drafts[1]).is_err());
}

#[test]
fn drafts_outlive_a_crash_and_leave_no_files_behind() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("beach");
    let mut state = editor(Some(&folder));
    let kept = state.open_draft("writer", "Unfinished").unwrap();
    mark(state.draft_editor(kept).unwrap(), 2, "a");
    let done = state.open_draft("scout", "Done").unwrap();
    mark(state.draft_editor(done).unwrap(), 3, "b");
    state.finish_draft(done).unwrap();
    let empty = state.open_draft("scout", "Nothing").unwrap();
    state.draft_editor(empty).unwrap();
    state.finish_draft(empty).unwrap();
    state.poll();
    drop(state);

    let mut state = EditorState::with_audio(silent_factory());
    state.open_project(&folder, false).unwrap();
    let finished: Vec<bool> = state.drafts().iter().map(|draft| draft.finished).collect();
    assert_eq!(finished, [false, true]);
    assert_eq!(labels(state.draft_project(kept).unwrap()), ["a"]);
    // Looking at one does not open it again.
    state.draft_view(done).unwrap();
    assert!(state.drafts()[1].finished);
    state.accept_draft(done).unwrap();
    mark(state.draft_editor(kept).unwrap(), 4, "c");
    state.poll();

    // A copy of the project takes its drafts along.
    let copy = dir.path().join("copy");
    state.save_project_as(Some(&copy)).unwrap();
    state.poll();
    let place = copy.join(AUTOSAVE_DIR).join("drafts");
    let files = || std::fs::read_dir(&place).unwrap().count();
    assert_eq!(files(), 1);
    state.accept_draft(kept).unwrap();
    assert_eq!(labels(state.project()), ["a", "b", "c"]);
    assert_eq!(files(), 0);
    state
        .new_project("Other", 128, 72, FrameRate::FPS_30, None, false)
        .unwrap();
    assert!(state.drafts().is_empty());
}

#[test]
fn a_draft_cannot_leave_the_editor_and_there_are_only_so_many() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("beach");
    let mut state = editor(Some(&folder));
    let first = state.open_draft("writer", "x").unwrap();
    let draft = state.draft_editor(first).unwrap();
    assert!(draft.is_draft());
    assert_eq!(draft.root(), folder);
    assert_eq!(draft.request_preview(), None);
    let elsewhere = dir.path().join("elsewhere");
    assert!(draft.open_draft("writer", "inside").is_err());
    assert!(draft.save_project_as(Some(&elsewhere)).is_err());
    assert!(
        draft
            .start_export(&ExportSettings::new(&elsewhere))
            .is_err()
    );
    assert!(draft.generate_proxies(0.5).is_err());
    assert!(draft.start_import(vec![elsewhere.clone()], false).is_err());
    assert!(draft.start_voiceover().is_err());
    assert!(!elsewhere.exists());
    while state.drafts().len() < 8 {
        state.open_draft("writer", "x").unwrap();
    }
    assert!(state.open_draft("writer", "x").is_err());
    state.discard_draft(first).unwrap();
    let next = state.open_draft("writer", "x").unwrap();
    assert_eq!(next, 9);
}
