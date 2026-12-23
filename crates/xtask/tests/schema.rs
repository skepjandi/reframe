#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The published schema against the examples: every one is accepted once upgraded, and what the
//! reader refuses for its shape the schema refuses too.

use std::path::{Path, PathBuf};

use jsonschema::Validator;
use reframe_core::Project;
use serde_json::{Value, json};

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn published() -> Validator {
    let text = std::fs::read_to_string(repo(reframe_xtask::SCHEMA_PATH)).unwrap();
    jsonschema::validator_for(&serde_json::from_str(&text).unwrap()).unwrap()
}

fn examples() -> Vec<(String, Value)> {
    let dir = std::fs::read_dir(repo("crates/core/tests/fixtures")).unwrap();
    let mut examples: Vec<_> = dir
        .map(|entry| {
            let path = entry.unwrap().path();
            let project = Project::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, serde_json::to_value(&project).unwrap())
        })
        .collect();
    examples.sort_by(|a, b| a.0.cmp(&b.0));
    examples
}

#[test]
fn the_published_schema_is_the_one_the_types_give() {
    let published = std::fs::read_to_string(repo(reframe_xtask::SCHEMA_PATH)).unwrap();
    assert_eq!(
        published,
        reframe_xtask::schema_text(),
        "run `cargo xtask schema`"
    );
}

#[test]
fn every_example_is_accepted_after_its_upgrade() {
    let schema = published();
    let examples = examples();
    assert!(examples.len() >= 6);
    for (name, value) in examples {
        let errors: Vec<_> = schema
            .iter_errors(&value)
            .map(|e| format!("{}: {e}", e.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:#?}");
    }
}

#[test]
fn what_the_reader_refuses_for_its_shape_the_schema_refuses() {
    let schema = published();
    let (_, good) = examples().pop().unwrap();
    let edits: [(&str, Value); 6] = [
        ("/surprise", json!(1)),
        ("/name", json!(7)),
        ("/timeline/main/clips/0/surprise", json!(1)),
        ("/timeline/main/clips/0/start", json!(0.5)),
        (
            "/timeline/main/clips/0/keyframes",
            json!({ "nonsense": [] }),
        ),
        (
            "/timeline/main/clips/0/keyframes",
            json!({ "opacity": [{ "time": 0, "value": "half", "interpolation": "linear" }] }),
        ),
    ];
    for (at, value) in edits {
        let (parent, key) = at.rsplit_once('/').unwrap();
        let mut bad = good.clone();
        let parent = bad.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        parent.insert(key.to_owned(), value);
        assert!(
            Project::from_json(&bad.to_string()).is_err(),
            "{at}: reader"
        );
        assert!(!schema.is_valid(&bad), "{at}: schema");
    }
}
