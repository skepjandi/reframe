#![allow(clippy::unwrap_used, clippy::panic)]
//! SVG and Lottie files on the timeline, through the actions the interface uses.

use reframe_core::{ClipKind, TICKS_PER_SECOND, Ticks};
use reframe_session::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">
  <g id="wheel" opacity="0.5"><circle id="left-wheel" cx="50" cy="50" r="40" fill="#ff0000"/></g>
  <path id="line" d="M100 20 L190 80" stroke="#0000ff" stroke-width="4" fill="none"/>
</svg>"##;

/// A square that goes 100 to the right in one second.
const MOVING: &str = r#"{"v":"5.7.0","fr":30,"ip":0,"op":60,"w":200,"h":100,"layers":[
  {"ty":4,"nm":"box","ip":0,"op":60,"st":0,"ks":{"o":{"k":100},"r":{"k":0},"s":{"k":[100,100]},"a":{"k":[0,0]},
    "p":{"a":1,"k":[{"t":0,"s":[20,50],"i":{"x":[1],"y":[1]},"o":{"x":[0],"y":[0]}},{"t":30,"s":[120,50]}]}},
   "shapes":[{"ty":"gr","nm":"g","it":[{"ty":"rc","p":{"k":[0,0]},"s":{"k":[20,20]},"r":{"k":0}},
     {"ty":"fl","c":{"k":[1,0,0,1]},"o":{"k":100}},{"ty":"tr","p":{"k":[0,0]},"a":{"k":[0,0]},"s":{"k":[100,100]},"r":{"k":0},"o":{"k":100}}]}]}]}"#;

fn call(state: &mut EditorState, name: &str, arguments: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &arguments.to_string())).unwrap()
}

fn import(state: &mut EditorState, name: &str, text: &str) -> ActionResult {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(name);
    std::fs::write(&file, text).unwrap();
    let arguments = json!({ "path": file.display().to_string(), "credit": "Ann, CC BY 4.0" });
    call(state, "import_vector", arguments)
}

#[test]
fn a_logo_comes_in_with_its_names_and_goes_out_again() {
    let mut state = EditorState::new();
    let made = import(&mut state, "logo.svg", LOGO);
    assert!(made.ok, "{:?}", made.error);
    let clip = state
        .project()
        .timeline
        .clip(reframe_core::Id(made.created[0]))
        .unwrap();
    let ClipKind::Graphic(graphic) = &clip.kind else {
        panic!("{:?}", clip.kind);
    };
    assert_eq!((graphic.width, graphic.height), (200.0, 100.0));
    let source = graphic.source.as_ref().unwrap();
    assert_eq!(
        (source.file.as_str(), source.credit.as_str()),
        ("logo.svg", "Ann, CC BY 4.0")
    );
    let mut names = Vec::new();
    graphic.visit(&mut |node| names.push(node.name.clone()));
    assert!(names.iter().any(|name| name == "left-wheel"), "{names:?}");
    state.project().validate().unwrap();

    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("again.svg");
    let clip = made.created[0];
    let arguments = json!({ "clip": clip, "path": out.display().to_string() });
    let saved = call(&mut state, "save_vector", arguments);
    assert!(saved.ok, "{:?}", saved.error);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(import(&mut state, "again.svg", &text).ok);

    // Each came in as one step.
    assert!(state.undo().unwrap() && state.undo().unwrap());
    assert_eq!(state.project().clip_count(), 0);
}

#[test]
fn an_animation_moves_with_its_clip() {
    let mut state = EditorState::new();
    let made = import(&mut state, "box.json", MOVING);
    assert!(made.ok, "{:?}", made.error);
    let clip = state
        .project()
        .timeline
        .clip(reframe_core::Id(made.created[0]))
        .unwrap();
    assert_eq!(clip.duration, Ticks(2 * TICKS_PER_SECOND));
    assert!(!clip.keyframes.is_empty());
    // The keys belong to nodes that are there.
    state.project().validate().unwrap();
    assert!(state.undo().unwrap());
    assert_eq!(state.project().clip_count(), 0);
}

#[test]
fn a_file_that_is_refused_changes_nothing() {
    let mut state = EditorState::new();
    let revision = state.revision();
    for (name, text) in [
        (
            "a.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>x</script></svg>",
        ),
        ("b.svg", "not a picture"),
        ("c.json", "{\"layers\": 5}"),
    ] {
        let made = import(&mut state, name, text);
        assert!(!made.ok && made.error.is_some(), "{name}");
    }
    assert_eq!(state.revision(), revision);
}
