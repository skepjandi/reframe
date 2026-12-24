//! Kits as a person uses them: choosing, changing, keeping, sharing and undoing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;

use reframe_core::clip::ClipKind;
use reframe_core::time::FrameRate;
use reframe_session::audio_engine::silent_factory;
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn state(config: &Path) -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(config.to_path_buf()));
    state
}

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    let result = call(state, name, args);
    assert!(result.ok, "{name}: {:?}", result.error);
    result
}

fn title(state: &EditorState) -> (String, String, u16) {
    let mut clips = state
        .project()
        .timeline
        .overlay
        .iter()
        .flat_map(|t| &t.clips);
    let ClipKind::Text(text) = &clips.next().unwrap().kind else {
        panic!("a title");
    };
    (
        text.color.to_string(),
        text.font_family.clone(),
        text.weight,
    )
}

fn set(state: &mut EditorState, path: &str, value: Value) {
    must(
        state,
        "set_property",
        json!({ "path": path, "value": value }),
    );
}

#[test]
fn a_title_follows_the_kit_until_it_gets_its_own_look() {
    let config = tempfile::tempdir().unwrap();
    let mut state = state(config.path());
    must(&mut state, "add_text", json!({ "text": "Title" }));
    must(&mut state, "use_kit", json!({ "kit": "poster" }));
    set(&mut state, "text.role", json!("heading"));
    set(&mut state, "text.color", json!("#000000FF accent"));
    assert_eq!(
        title(&state),
        ("#C2150CFF accent".into(), "Anton".into(), 400)
    );
    must(&mut state, "use_kit", json!({ "kit": "toybox" }));
    assert_eq!(
        title(&state),
        ("#D6336CFF accent".into(), "Fredoka".into(), 600)
    );
    must(&mut state, "undo", json!({}));
    assert_eq!(
        title(&state),
        ("#C2150CFF accent".into(), "Anton".into(), 400)
    );
    set(&mut state, "text.weight", json!(900));
    set(&mut state, "text.color", json!("#123456FF"));
    must(&mut state, "use_kit", json!({ "kit": "studio" }));
    assert_eq!(title(&state), ("#123456FF".into(), "Anton".into(), 900));
}

#[test]
fn kits_are_kept_shared_and_used_for_new_projects() {
    let config = tempfile::tempdir().unwrap();
    let mut state = state(config.path());
    assert!(!call(&mut state, "save_kit", json!({})).ok, "there is none");
    must(&mut state, "use_kit", json!({ "kit": "night" }));
    let mut brand = serde_json::to_value(&state.project().brand).unwrap();
    brand["name"] = json!("../My Kit");
    brand["colors"]["accent"] = json!("#00AAFFFF");
    must(&mut state, "set_brand", json!({ "brand": brand }));
    let id = must(&mut state, "save_kit", json!({})).data["id"].clone();
    assert_eq!(id, "own:my-kit");
    assert!(config.path().join("brand-kits/my-kit.json").is_file());

    let file = config.path().join("shared.json");
    must(&mut state, "export_kit", json!({ "path": file }));
    must(&mut state, "set_default_kit", json!({ "kit": id }));
    let listed = must(&mut state, "kits", json!({})).data;
    assert_eq!(listed["kits"].as_array().unwrap().len(), 9);
    assert_eq!(listed["default"], id);

    state
        .new_project(
            "Next",
            1920,
            1080,
            FrameRate::new(30, 1).unwrap(),
            None,
            true,
        )
        .unwrap();
    assert_eq!(state.project().brand.as_ref().unwrap().name, "../My Kit");
    must(&mut state, "set_brand", json!({ "brand": null }));
    assert!(state.project().brand.is_none());
    must(&mut state, "import_kit", json!({ "path": file }));
    assert_eq!(state.project().brand.as_ref().unwrap().name, "../My Kit");

    must(&mut state, "delete_kit", json!({ "kit": id }));
    let listed = must(&mut state, "kits", json!({})).data;
    assert_eq!(listed["default"], Value::Null);
    let before = state.project().clone();
    fs::write(&file, "[".repeat(100_000)).unwrap();
    for (name, args) in [
        ("import_kit", json!({ "path": file })),
        ("use_kit", json!({ "kit": "own:../shared" })),
        ("delete_kit", json!({ "kit": "own:../shared" })),
        ("delete_kit", json!({ "kit": "studio" })),
        ("set_brand", json!({ "brand": { "name": "x" } })),
    ] {
        assert!(!call(&mut state, name, args).ok, "{name}");
    }
    assert_eq!(*state.project(), before);
    assert!(file.is_file());
}
