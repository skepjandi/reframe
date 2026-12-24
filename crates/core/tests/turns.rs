#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Edits that say who made them, whole turns taken back, and versions kept in the project folder.

mod common;

use common::*;
use reframe_core::Operation;
use reframe_core::history::{GestureId, History, TurnSteps};
use reframe_core::journal;
use reframe_core::origin::{Entered, Origin};
use reframe_core::store::{AUTOSAVE_DIR, JOURNAL_FILE, ProjectStore};
use tempfile::TempDir;

fn rename(name: &str) -> Operation {
    Operation::RenameProject { name: name.into() }
}

fn agent(turn: &str) -> Origin {
    Origin::agent(turn, "Reframe", Some("Name it"))
}

#[test]
fn the_steps_of_a_turn_are_found_until_somebody_else_edits() {
    let mut project = fixture().project;
    let mut history = History::default();
    let mut edit = |history: &mut History, name: &str, by: Entered| {
        history.apply(&mut project, rename(name), by).unwrap();
    };
    edit(&mut history, "a", None.into());
    edit(&mut history, "b", agent("one").into());
    edit(&mut history, "c", agent("one").into());
    assert_eq!(history.turn_steps("one"), TurnSteps::OnTop(2));
    assert_eq!(history.turn_steps("two"), TurnSteps::Gone);
    assert_eq!(history.undo_label().as_deref(), Some("Name it"));
    edit(&mut history, "d", None.into());
    assert_eq!(history.turn_steps("one"), TurnSteps::Buried);
    assert_eq!(history.undo_label().as_deref(), Some("rename_project"));
}

#[test]
fn a_gesture_never_joins_steps_of_different_authors() {
    let mut project = fixture().project;
    let mut history = History::default();
    let gesture: Option<GestureId> = Some(7);
    let by_agent = Entered {
        gesture,
        origin: agent("one"),
    };
    history.apply(&mut project, rename("a"), gesture).unwrap();
    history.apply(&mut project, rename("b"), by_agent).unwrap();
    history.apply(&mut project, rename("c"), gesture).unwrap();
    assert_eq!(history.undo_len(), 3);
}

#[test]
fn the_author_survives_undo_and_redo() {
    let mut project = fixture().project;
    let mut history = History::default();
    history
        .apply(&mut project, rename("a"), agent("one"))
        .unwrap();
    history.undo(&mut project).unwrap();
    assert_eq!(history.turn_steps("one"), TurnSteps::Gone);
    history.redo(&mut project).unwrap();
    assert_eq!(history.turn_steps("one"), TurnSteps::OnTop(1));
}

#[test]
fn the_journal_says_who_edited_and_reads_the_old_form() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
    store.apply(rename("by hand"), None).unwrap();
    store.apply(rename("by agent"), agent("one")).unwrap();
    let path = folder.join(AUTOSAVE_DIR).join(JOURNAL_FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    // An edit of the user is written as before there were authors, so old and new files are one.
    assert!(!text.lines().nth(1).unwrap().contains("origin"));
    let logged = journal::read(&path).unwrap().ops;
    assert_eq!(logged[0].origin, Origin::default());
    assert_eq!(logged[1].origin, agent("one"));
    drop(store);
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 2);
    assert_eq!(store.recover().unwrap().applied, 2);
    assert_eq!(store.project().name, "by agent");
}

#[test]
fn a_kept_version_is_there_after_the_project_was_closed() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
    let before = store.project().clone();
    let kept = store.checkpoint("one", "Shorten it").unwrap();
    store.apply(rename("changed"), agent("one")).unwrap();
    store.save().unwrap();
    drop(store);

    let (mut store, _) = ProjectStore::open(&folder).unwrap();
    assert_eq!(store.checkpoints(), std::slice::from_ref(&kept));
    let earlier = store.checkpoint_project(&kept.id).unwrap();
    assert_eq!(earlier, before);
    let changed = store.project().clone();
    let op = changed.change_into(&earlier);
    store.apply(op, None).unwrap();
    assert_eq!(store.project(), &before);
    store.undo().unwrap();
    assert_eq!(store.project(), &changed);
}

#[test]
fn versions_are_limited_and_their_ids_are_no_paths() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let store = ProjectStore::create(&folder, fixture().project).unwrap();
    for n in 0..35 {
        store.checkpoint(&format!("turn {n}"), "").unwrap();
    }
    let kept = store.checkpoints();
    assert_eq!(kept.len(), 30);
    assert_eq!(
        (kept[0].turn.as_str(), kept[29].turn.as_str()),
        ("turn 34", "turn 5")
    );

    for id in ["", "..", "../../project", "/etc/passwd", "a/b", "zz"] {
        assert!(store.checkpoint_project(id).is_err(), "{id}");
    }
    let versions = folder.join(AUTOSAVE_DIR).join("checkpoints");
    std::fs::write(versions.join("ab.json"), "not one").unwrap();
    assert_eq!(store.checkpoints().len(), 30);
    assert!(store.checkpoint_project("ab").is_err());
}
