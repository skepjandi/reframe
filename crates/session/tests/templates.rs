//! Templates as a person uses them: added, changed, kept, shared, and filled from a table.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use reframe_core::graphic::NodeKind;
use reframe_core::{Canvas, ClipKind, FrameRate, Id, Project};
use reframe_media::{CancelToken, MediaError};
use reframe_session::audio_engine::silent_factory;
use reframe_session::batch::{Batch, Report, Target, table_for};
use reframe_session::error::{AppError, Result};
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    let result = call(state, name, args);
    assert!(result.ok, "{name}: {:?}", result.error);
    result
}

fn editor(config: &Path) -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(config.to_path_buf()));
    state
}

fn control(state: &mut EditorState, name: &str) -> Value {
    let data = must(state, "controls", json!({})).data;
    let mut all = data["controls"].as_array().unwrap().iter();
    let found = all.find(|control| control["name"] == name);
    found.unwrap()["value"].clone()
}

#[test]
fn a_template_is_added_changed_and_detached() {
    let config = tempfile::tempdir().unwrap();
    let mut state = editor(config.path());
    let listed = must(&mut state, "templates", json!({})).data;
    assert_eq!(listed["templates"].as_array().unwrap().len(), 15);
    let values = json!({ "Name": "Ada", "Role": "Engineer" });
    let add = json!({ "template": "lower-third", "values": values });
    must(&mut state, "add_template", add);
    assert_eq!(control(&mut state, "Name"), "Ada");
    must(
        &mut state,
        "set_control",
        json!({ "name": "Role", "value": "Mathematician" }),
    );
    assert_eq!(control(&mut state, "Role"), "Mathematician");
    must(&mut state, "undo", json!({}));
    assert_eq!(control(&mut state, "Role"), "Engineer");
    must(&mut state, "detach_template", json!({}));
    let data = must(&mut state, "controls", json!({})).data;
    assert_eq!(data["controls"], json!([]));
    assert!(
        !call(
            &mut state,
            "set_control",
            json!({ "name": "Name", "value": "x" })
        )
        .ok
    );
}

#[test]
fn own_templates_are_kept_shared_and_deleted() {
    let (config, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut state = editor(config.path());
    must(&mut state, "add_template", json!({ "template": "title" }));
    must(
        &mut state,
        "set_control",
        json!({ "name": "Headline", "value": "Ours" }),
    );
    let kept = must(&mut state, "save_template", json!({ "name": "Our title" })).data;
    assert_eq!(kept["id"], "own:our-title");
    let file = other.path().join("shared.json");
    must(&mut state, "export_template", json!({ "path": file }));

    let mut friend = editor(other.path());
    let taken = must(&mut friend, "import_template", json!({ "path": file })).data;
    must(
        &mut friend,
        "add_template",
        json!({ "template": taken["id"] }),
    );
    assert_eq!(control(&mut friend, "Headline"), "Ours");
    must(
        &mut friend,
        "delete_template",
        json!({ "template": taken["id"] }),
    );
    assert!(
        !call(
            &mut friend,
            "add_template",
            json!({ "template": taken["id"] })
        )
        .ok
    );
    for id in ["own:../../x", "own:", "title "] {
        assert!(
            !call(&mut friend, "delete_template", json!({ "template": id })).ok,
            "{id}"
        );
    }
    fs::write(&file, "{ \"template_version\": 1, \"run\": \"me\" }").unwrap();
    assert!(!call(&mut friend, "import_template", json!({ "path": file })).ok);
}

/// A project with a lower third and a progress bar.
fn filled() -> Project {
    let mut state = EditorState::with_audio(silent_factory());
    must(
        &mut state,
        "add_template",
        json!({ "template": "lower-third" }),
    );
    must(
        &mut state,
        "add_template",
        json!({ "template": "progress" }),
    );
    state.project().clone()
}

fn said(project: &Project) -> Vec<String> {
    let mut all = Vec::new();
    for clip in project.timeline.overlay.iter().flat_map(|t| &t.clips) {
        if let ClipKind::Graphic(graphic) = &clip.kind {
            graphic.visit(&mut |node| match &node.kind {
                NodeKind::Text { content, .. } => all.push(content.text.clone()),
                NodeKind::Chart { chart } => all.push(format!("{:?}", chart.series[0].values[0])),
                _ => {}
            });
        }
    }
    all.sort();
    all
}

/// Runs a batch that writes the words of a project instead of a video.
fn run(batch: &Batch, folder: &Path, settings: &str, stop_after: usize) -> (Report, usize) {
    let to = Target {
        root: folder,
        folder,
        extension: "txt",
        settings,
    };
    let cancel = CancelToken::new();
    let written = RefCell::new(0);
    let mut write = |project: &Project, path: &Path, _: &mut dyn FnMut(f64)| -> Result<()> {
        if *written.borrow() == stop_after {
            cancel.cancel();
            return Err(AppError::Media(MediaError::Cancelled));
        }
        *written.borrow_mut() += 1;
        fs::write(path, said(project).join("\n")).unwrap();
        Ok(())
    };
    let report = batch.run(&to, &cancel, &mut |_| {}, &mut write);
    (report.unwrap(), written.into_inner())
}

#[test]
fn a_batch_of_fifty_rows_can_be_stopped_and_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let project = filled();
    let before = project.clone();
    let mut table = "file,Name,Role,Percent\n".to_owned();
    for i in 0..50 {
        let percent = if i == 20 {
            "a lot".to_owned()
        } else {
            i.to_string()
        };
        table += &format!("video {i},Person {i},\"Role, {i}\",{percent}\n");
    }
    let batch = Batch::read(&project, &table).unwrap();
    let (first, wrote) = run(&batch, folder.path(), "small", 30);
    assert!(first.cancelled);
    assert_eq!((wrote, first.failed.len()), (30, 1));
    let (second, wrote) = run(&batch, folder.path(), "small", usize::MAX);
    assert_eq!(
        (wrote, second.kept.len(), second.cancelled),
        (19, 30, false)
    );
    let [(line, why)] = second.failed.as_slice() else {
        panic!("one row is wrong");
    };
    assert_eq!(*line, 22, "as a spreadsheet counts");
    assert!(why.contains("Percent") && why.contains("a lot"), "{why}");
    assert!(!folder.path().join("video-20.txt").exists());
    let text = fs::read_to_string(folder.path().join("video-7.txt")).unwrap();
    assert!(text.contains("Person 7") && text.contains("Role, 7") && text.contains("7.0"));
    assert_eq!(project, before);

    // Other settings and other values are written again, and so is a file that is gone.
    assert_eq!(run(&batch, folder.path(), "large", usize::MAX).1, 49);
    fs::remove_file(folder.path().join("video-3.txt")).unwrap();
    assert_eq!(run(&batch, folder.path(), "large", usize::MAX).1, 1);
    let table = table
        .replace("Person 9\n", "Nobody\n")
        .replace("Person 9,", "Nobody,");
    let changed = Batch::read(&project, &table).unwrap();
    assert_eq!(run(&changed, folder.path(), "large", usize::MAX).1, 1);
}

#[test]
fn a_row_with_something_wrong_makes_no_video() {
    let project = filled();
    let rows = [
        ("Ada,Engineer,50", None),
        (",Engineer,50", Some("Name: the cell is empty")),
        ("Ada,Engineer", Some("Percent: the cell is empty")),
        ("Ada,Engineer,101", Some("is not between")),
        ("Ada,Engineer,50,more", Some("4 cells for 3 columns")),
    ];
    for (row, problem) in rows {
        let batch = Batch::read(&project, &format!("Name,Role,Percent\n{row}\n")).unwrap();
        match (batch.project(0), problem) {
            (Ok(_), None) => {}
            (Err(why), Some(part)) => assert!(why.contains(part), "{row}: {why}"),
            (got, _) => panic!("{row}: {:?}", got.map(drop)),
        }
    }
    for table in ["", "Name\n", "Name,Price\nAda,5\n", "Name,name\nA,B\n"] {
        assert!(Batch::read(&project, table).is_err(), "{table:?}");
    }
    let long = |rows: usize| format!("Name\n{}", "Ada\n".repeat(rows));
    assert_eq!(Batch::read(&project, &long(5_000)).unwrap().len(), 5_000);
    assert!(Batch::read(&project, &long(5_001)).is_err());
    let folder = tempfile::tempdir().unwrap();
    let batch = Batch::read(&project, "file,Name\nsame,A\n\nsame,B\n").unwrap();
    let (report, wrote) = run(&batch, folder.path(), "", usize::MAX);
    assert_eq!(wrote, 1);
    assert_eq!(report.failed[0].0, 4, "empty lines count");
}

#[test]
fn the_table_to_fill_in_makes_the_same_video_again() {
    let canvas = Canvas::new(1080, 1080, FrameRate::FPS_30);
    assert!(table_for(&Project::new("Empty", canvas).unwrap()).is_err());
    let mut state = EditorState::with_audio(silent_factory());
    for template in [
        "list",
        "callout",
        "highlight-box",
        "end-card",
        "title",
        "title",
    ] {
        must(&mut state, "add_template", json!({ "template": template }));
    }
    let project = state.project().clone();
    let table = table_for(&project).unwrap();
    assert!(
        table.contains("Headline #"),
        "two titles are told apart: {table}"
    );
    let again = Batch::read(&project, &table).unwrap().project(0).unwrap();
    assert_eq!(said(&again), said(&project));

    // Both titles by their name, or one by its number.
    let titles = |project: &Project| {
        let all: BTreeMap<String, usize> =
            said(project)
                .into_iter()
                .fold(BTreeMap::new(), |mut all, text| {
                    *all.entry(text).or_default() += 1;
                    all
                });
        all.get("New").copied().unwrap_or(0)
    };
    let both = Batch::read(&project, "Headline\nNew\n").unwrap();
    assert_eq!(titles(&both.project(0).unwrap()), 2);
    let last: Id = project
        .timeline
        .overlay
        .iter()
        .flat_map(|track| &track.clips)
        .map(|clip| clip.id)
        .max()
        .unwrap();
    let one = Batch::read(&project, &format!("Headline #{last}\nNew\n")).unwrap();
    assert_eq!(titles(&one.project(0).unwrap()), 1);
}
