#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Turns of the agent in an open project.

use reframe_core::{Id, Operation, Project, Ticks};
use reframe_session::audio_engine::silent_factory;
use reframe_session::error::{AppError, Result};
use reframe_session::state::EditorState;
use reframe_session::turns::{AgentEdits, EditReceipt};

const SECOND: i64 = 705_600_000;

fn session(folder: Option<&std::path::Path>) -> (EditorState, [Id; 2]) {
    let mut state = EditorState::with_audio(silent_factory());
    state
        .new_project("P", 64, 36, reframe_core::FrameRate::FPS_30, folder, false)
        .unwrap();
    let mut title = |at: i64| {
        let args = serde_json::json!({ "start": at * SECOND, "text": "Hello" });
        let done = state.invoke("add_text", &args);
        assert!(done.ok, "{:?}", done.error);
        Id(*done.created.last().unwrap())
    };
    let clips = [title(0), title(20)];
    (state, clips)
}

fn shift(state: &EditorState, clip: Id, seconds: i64) -> Operation {
    Operation::MoveClip {
        clip,
        track: state.project().timeline.find_clip(clip).unwrap().track,
        start: Ticks(seconds * SECOND),
    }
}

fn edits(turn: &str, base_revision: u64) -> AgentEdits {
    AgentEdits {
        turn: turn.to_owned(),
        label: Some("Move the title".to_owned()),
        base_revision,
        dry_run: false,
    }
}

fn run(state: &mut EditorState, edits: AgentEdits, moves: &[(Id, i64)]) -> Result<EditReceipt> {
    let edit = |state: &mut EditorState| {
        moves.iter().try_for_each(|(clip, seconds)| {
            let clip = state.project().clip(*clip).map(|clip| clip.id);
            let clip = clip.ok_or_else(|| AppError::missing("no such clip"))?;
            state.apply(shift(state, clip, *seconds)).map(|_| ())
        })
    };
    Ok(state.agent_edit(edits, edit)?.1)
}

fn start(project: &Project, clip: Id) -> i64 {
    project.timeline.clip(clip).unwrap().start.0 / SECOND
}

#[test]
fn a_turn_is_one_thing_to_take_back() {
    let (mut state, [one, two]) = session(None);
    let before = state.project().clone();
    let turn = state.begin_turn("Reframe", "Move things");
    let base = state.revision();
    let done = run(&mut state, edits(&turn, base), &[(one, 5)]).unwrap();
    assert!(done.revision > base);
    // The second edit still names the first revision: the agent's own change is no conflict.
    run(&mut state, edits(&turn, base), &[(one, 6), (two, 30)]).unwrap();
    let shown = state.history_snapshot().turn.unwrap();
    assert_eq!((shown.steps, shown.can_undo), (2, true));
    assert_eq!(shown.label, "Move the title");
    assert!(shown.clips.contains(&one.0) && shown.clips.contains(&two.0));
    assert_eq!(state.undo_turn(&turn).unwrap(), 2);
    assert_eq!(state.project(), &before);
    assert!(matches!(state.undo_turn(&turn), Err(AppError::NotFound(_))));
}

#[test]
fn an_edit_of_the_user_on_the_same_clip_is_never_overwritten() {
    let (mut state, [one, two]) = session(None);
    let turn = state.begin_turn("Reframe", "Move things");
    let base = state.revision();
    state.apply(shift(&state, one, 7)).unwrap();
    let after_user = state.project().clone();

    let refused = run(&mut state, edits(&turn, base), &[(two, 40), (one, 3)]);
    let Err(AppError::Stale(reason)) = refused else {
        panic!("{refused:?}");
    };
    assert!(
        reason.contains("move_clip") && reason.contains(&one.to_string()),
        "{reason}"
    );
    assert_eq!(state.project(), &after_user);

    // Another clip is no conflict, and after reading again the same edit is allowed.
    run(&mut state, edits(&turn, base), &[(two, 40)]).unwrap();
    let base = state.revision();
    run(&mut state, edits(&turn, base), &[(one, 3)]).unwrap();
    assert_eq!(start(state.project(), one), 3);
}

#[test]
fn a_clip_deleted_meanwhile_is_a_conflict_and_not_an_unknown_id() {
    let (mut state, [one, _]) = session(None);
    let turn = state.begin_turn("Reframe", "Move things");
    let base = state.revision();
    let delete = Operation::DeleteClip {
        clip: one,
        ripple: false,
    };
    state.apply(delete).unwrap();
    let refused = run(&mut state, edits(&turn, base), &[(one, 3)]);
    assert!(matches!(refused, Err(AppError::Stale(_))), "{refused:?}");
}

#[test]
fn a_trial_changes_nothing() {
    let (mut state, [one, _]) = session(None);
    let turn = state.begin_turn("Reframe", "Move things");
    let (before, base) = (state.project().clone(), state.revision());
    let mut trial = edits(&turn, base);
    trial.dry_run = true;
    let receipt = run(&mut state, trial, &[(one, 90)]).unwrap();
    assert!(receipt.duration > Ticks(90 * SECOND));
    assert_eq!((state.project(), state.revision()), (&before, base));
}

#[test]
fn undo_stops_the_running_turn() {
    let (mut state, [one, _]) = session(None);
    let turn = state.begin_turn("Reframe", "Move things");
    let base = state.revision();
    run(&mut state, edits(&turn, base), &[(one, 5)]).unwrap();
    assert!(!state.turn_stopped(&turn));
    state.undo().unwrap();
    assert!(state.turn_stopped(&turn));
    let now = state.revision();
    let refused = run(&mut state, edits(&turn, now), &[(one, 5)]);
    assert!(matches!(refused, Err(AppError::State(_))));
    // Neither may a turn that is over, or one that never was.
    let next = state.begin_turn("Reframe", "Another");
    assert!(run(&mut state, edits(&turn, now), &[(one, 5)]).is_err());
    assert!(run(&mut state, edits(&next, now + 9), &[(one, 5)]).is_err());
    assert!(run(&mut state, edits(&next, now), &[(one, 5)]).is_ok());
}

#[test]
fn the_version_before_a_turn_comes_back_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("p");
    let (mut state, [one, two]) = session(Some(&folder));
    let before = state.project().clone();
    let turn = state.begin_turn("Reframe", "Move things");
    // A turn that edits nothing keeps nothing.
    assert!(state.versions().is_empty());
    let base = state.revision();
    for seconds in [5, 6] {
        run(&mut state, edits(&turn, base), &[(one, seconds)]).unwrap();
    }
    state.end_turn(&turn);
    state.apply(shift(&state, two, 50)).unwrap();
    assert!(matches!(state.undo_turn(&turn), Err(AppError::State(_))));
    state.save_project().unwrap();
    drop(state);

    let mut state = EditorState::with_audio(silent_factory());
    state.open_project(&folder, false).unwrap();
    let versions = state.versions();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].label, "Move things");
    assert_eq!(state.version(&versions[0].id).unwrap(), before);
    let args = serde_json::json!({ "version": versions[0].id });
    assert!(state.invoke("restore_version", &args).ok);
    assert_eq!(state.project(), &before);
    assert!(state.undo().unwrap());
    assert_eq!(start(state.project(), two), 50);
}

#[test]
fn an_agent_that_read_the_project_long_ago_reads_it_again() {
    let (mut state, [one, two]) = session(None);
    let turn = state.begin_turn("Reframe", "Move things");
    let base = state.revision();
    for n in 0..600 {
        state.apply(shift(&state, two, 30 + n % 2)).unwrap();
    }
    let refused = run(&mut state, edits(&turn, base), &[(one, 5)]);
    assert!(matches!(refused, Err(AppError::Stale(_))));
}
