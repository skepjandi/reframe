//! Scenes in HTML and CSS as a person uses them: added, changed by name, filled from a table.
#![allow(clippy::unwrap_used, clippy::panic)]

use reframe_core::{ClipKind, Ticks};
use reframe_session::audio_engine::silent_factory;
use reframe_session::batch::{Batch, table_for};
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const PAGE: &str = r#"<!doctype html>
<html>
<head>
<meta name="size" content="1920x1080">
<style>
:root { --accent: #ffcc00; }
@keyframes rise { from { opacity: 0; } to { opacity: 1; } }
#title { color: var(--accent); animation: rise 2s both; }
</style>
</head>
<body>
<h1 id="title" data-control="Price">10 euros</h1>
</body>
</html>
"#;

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args);
    assert!(result.ok, "{name}: {:?}", result.error);
    result.data
}

fn html(state: &EditorState) -> String {
    let project = state.project();
    let mut clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    let page = clips.find_map(|clip| match &clip.kind {
        ClipKind::Page(page) => Some(page.html().to_owned()),
        _ => None,
    });
    page.unwrap()
}

#[test]
fn a_page_is_added_changed_and_undone() {
    let mut state = EditorState::with_audio(silent_factory());
    must(&mut state, "add_page", json!({ "html": PAGE }));
    let clip = state.selection().primary().unwrap();
    let clip = state.project().timeline.clip(clip).unwrap();
    assert_eq!(clip.duration, Ticks::from_secs(2).unwrap(), "as it moves");

    let data = must(&mut state, "controls", json!({}));
    assert_eq!(data["problem"], Value::Null);
    assert_eq!(data["controls"][0]["name"], "Price");
    assert_eq!(data["controls"][1]["name"], "Accent");
    assert_eq!(data["controls"][1]["kind"], "color");

    let price = json!({ "name": "Price", "value": "12 < 15 euros" });
    must(&mut state, "set_control", price);
    assert!(html(&state).contains(">12 &lt; 15 euros</h1>"));
    let element = json!({ "element": "title", "html": "<p id=\"title\">New</p>" });
    must(&mut state, "set_page_element", element);
    assert!(html(&state).contains("<p id=\"title\">New</p>"));
    for _ in 0..2 {
        must(&mut state, "undo", json!({}));
    }
    assert_eq!(html(&state), PAGE);

    let script = PAGE.replace("<body>", "<body><script>1</script>");
    let refused = call(&mut state, "set_page", json!({ "html": script }));
    assert!(refused.error.unwrap().contains("line 11"));
    assert_eq!(html(&state), PAGE);
}

#[test]
fn a_table_makes_a_video_for_every_price() {
    let mut state = EditorState::with_audio(silent_factory());
    must(&mut state, "add_page", json!({ "html": PAGE }));
    let table = table_for(state.project()).unwrap();
    assert_eq!(table, "file,Price,Accent\nfirst,10 euros,#ffcc00\n");
    let rows = "file,Price,Accent\nde,10 Euro,#FF0000\npl,45 zł,#00FF00\n";
    let batch = Batch::read(state.project(), rows).unwrap();
    let polish = batch.project(1).unwrap();
    let text = polish.to_json().unwrap();
    assert!(text.contains("45 zł") && text.contains("#00FF00"));
}
