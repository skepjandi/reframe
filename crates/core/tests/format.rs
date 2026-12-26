//! Project formats from v7 on: files from newer versions, data of other programs, and the copy of the
//! older file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;

use reframe_core::op::Operation;
use reframe_core::store::ProjectStore;
use reframe_core::{FORMAT_VERSION, Project, ProjectError, ProjectKind, Ticks, TrackKind, apply};
use serde_json::{Value, json};

const FIXTURES: [(u32, &str); 7] = [
    (1, include_str!("fixtures/project_v1.json")),
    (2, include_str!("fixtures/project_v2.json")),
    (3, include_str!("fixtures/project_v3.json")),
    (4, include_str!("fixtures/project_v4.json")),
    (5, include_str!("fixtures/project_v5.json")),
    (6, include_str!("fixtures/project_v6.json")),
    (7, include_str!("fixtures/project_v7.json")),
];

fn v6() -> Value {
    serde_json::from_str(FIXTURES[5].1).unwrap()
}

/// The v6 example with extensions on the project, an asset and a clip.
fn with_extensions() -> Value {
    let mut file = v6();
    let note = json!({ "com.example.review": { "stars": 4, "by": ["a", "b"] } });
    file["extensions"] = note.clone();
    file["assets"][0]["extensions"] = note.clone();
    file["timeline"]["main"]["clips"][0]["extensions"] = note;
    file
}

fn parse(file: &Value) -> Result<Project, ProjectError> {
    Project::from_json(&file.to_string())
}

#[test]
fn a_newer_file_opens_when_it_says_this_version_is_enough() {
    let mut file: Value = serde_json::from_str(&parse(&v6()).unwrap().to_json().unwrap()).unwrap();
    file["format_version"] = json!(FORMAT_VERSION + 2);
    file["min_version"] = json!(FORMAT_VERSION);
    let project = parse(&file).unwrap();
    let saved: Value = serde_json::from_str(&project.to_json().unwrap()).unwrap();
    assert_eq!(saved["format_version"], FORMAT_VERSION + 2);
    assert_eq!(saved["min_version"], FORMAT_VERSION);
}

#[test]
fn a_file_that_needs_a_newer_version_says_so_whatever_else_is_in_it() {
    let mut file = v6();
    file["format_version"] = json!(FORMAT_VERSION + 2);
    file["a_field_from_the_future"] = json!(true);
    assert_eq!(
        parse(&file).unwrap_err(),
        ProjectError::UnsupportedVersion {
            found: FORMAT_VERSION + 2,
            needs: FORMAT_VERSION + 2
        }
    );
    file["min_version"] = json!(FORMAT_VERSION + 1);
    let message = parse(&file).unwrap_err().to_string();
    assert!(
        message.contains("needs a newer version of reframe"),
        "{message}"
    );
}

#[test]
fn a_minimum_version_above_the_files_own_or_zero_is_refused() {
    let mut file: Value = serde_json::from_str(&parse(&v6()).unwrap().to_json().unwrap()).unwrap();
    for min in [0, FORMAT_VERSION + 1] {
        file["min_version"] = json!(min);
        assert!(
            matches!(parse(&file), Err(ProjectError::Malformed(_))),
            "{min}"
        );
    }
}

#[test]
fn extensions_survive_opening_editing_undo_and_saving() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("media")).unwrap();
    fs::write(
        dir.path().join("project.json"),
        with_extensions().to_string(),
    )
    .unwrap();
    let (mut store, _) = ProjectStore::open(dir.path()).unwrap();
    let clip = store.project().timeline.main.clips[0].id;
    let half = Ticks(store.project().timeline.main.clips[0].duration.0 / 2);
    store
        .apply(Operation::SplitClip { clip, at: half }, None)
        .unwrap();
    store
        .apply(
            Operation::AddTrack {
                kind: TrackKind::Overlay,
                index: None,
            },
            None,
        )
        .unwrap();
    store.undo().unwrap();
    store.save().unwrap();

    let saved = fs::read_to_string(dir.path().join("project.json")).unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    let expected = &with_extensions()["extensions"];
    assert_eq!(&saved["extensions"], expected);
    assert_eq!(&saved["assets"][0]["extensions"], expected);
    let clips = &saved["timeline"]["main"]["clips"];
    assert_eq!(&clips[0]["extensions"], expected, "left half");
    assert_eq!(&clips[1]["extensions"], expected, "right half");
}

#[test]
fn hostile_extensions_are_refused() {
    let refused = |place: &str, value: &Value| {
        let mut file = with_extensions();
        *file.pointer_mut(place).unwrap() = value.clone();
        parse(&file).is_err()
    };
    let mut deep = json!(1);
    for _ in 0..40 {
        deep = json!([deep]);
    }
    for value in [
        json!({ "no-namespace": 1 }),
        json!({ "a.b": deep }),
        json!([1]),
        json!({ "a.b": "x".repeat(1024 * 1024) }),
    ] {
        assert!(refused("/extensions", &value));
        assert!(refused("/timeline/main/clips/0/extensions", &value));
    }
    // Each is small enough alone; together they are not.
    let mut file = with_extensions();
    let half = json!({ "a.b": "x".repeat(600 * 1024) });
    file["extensions"] = half.clone();
    assert!(parse(&file).is_ok());
    file["assets"][0]["extensions"] = half;
    assert!(parse(&file).is_err());
}

#[test]
fn the_older_file_is_kept_once_before_the_first_save() {
    for (version, text) in FIXTURES {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("media")).unwrap();
        fs::write(dir.path().join("project.json"), text).unwrap();
        let copy = dir.path().join(format!("project.v{version}.json"));

        let (mut store, report) = ProjectStore::open(dir.path()).unwrap();
        assert_eq!(report.migrated_from, Some(version));
        assert!(!copy.exists(), "opening writes nothing");
        store.save().unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), text, "v{version}");

        // A later save, or another old file in the same place, never replaces it.
        store.save().unwrap();
        drop(store);
        fs::write(dir.path().join("project.json"), text.replace('\n', "\n ")).unwrap();
        let (mut store, _) = ProjectStore::open(dir.path()).unwrap();
        store.save().unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), text, "v{version}");
        let files = fs::read_dir(dir.path()).unwrap();
        assert!(
            files
                .flatten()
                .all(|f| !f.file_name().to_string_lossy().ends_with(".part"))
        );
    }
}

#[test]
fn a_current_project_gets_no_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ProjectStore::create(dir.path(), Project::untitled()).unwrap();
    store.save().unwrap();
    let copies = fs::read_dir(dir.path()).unwrap().flatten();
    assert!(
        copies
            .map(|f| f.file_name())
            .all(|name| name != "project.v7.json")
    );
}

/// 1.1.3 shipped with v7 and refuses what it does not know, so only what uses v8 may ask for it.
#[test]
fn a_file_asks_for_v8_only_when_it_uses_something_of_it() {
    let written =
        |project: &Project| -> Value { serde_json::from_str(&project.to_json().unwrap()).unwrap() };
    for (version, file) in FIXTURES {
        let project = Project::from_json(file).unwrap();
        assert_eq!(project.kind, ProjectKind::Video, "v{version}");
        let saved = written(&project);
        assert_eq!(
            (&saved["format_version"], &saved["min_version"]),
            (&json!(8), &json!(7))
        );
        assert!(saved.get("kind").is_none());
    }
    let mut project = Project::untitled();
    let kind = ProjectKind::Design;
    let done = apply(&mut project, Operation::SetProjectKind { kind }).unwrap();
    let saved = written(&project);
    assert_eq!(
        (&saved["kind"], saved.get("min_version")),
        (&json!("design"), None)
    );
    assert_eq!(
        Project::from_json(&project.to_json().unwrap()).unwrap(),
        project
    );
    apply(&mut project, done.inverse).unwrap();
    assert_eq!(project, Project::untitled());
}
