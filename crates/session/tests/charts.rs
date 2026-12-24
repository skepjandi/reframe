//! Charts as a person makes them: from a table, changed later, and undone.
#![allow(clippy::unwrap_used, clippy::panic)]

use reframe_core::clip::ClipKind;
use reframe_core::graphic::NodeKind;
use reframe_core::graphic::chart::{Chart, ChartKind};
use reframe_session::audio_engine::silent_factory;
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

fn chart(state: &EditorState) -> Chart {
    let mut clips = state
        .project()
        .timeline
        .overlay
        .iter()
        .flat_map(|t| &t.clips);
    let ClipKind::Graphic(graphic) = &clips.next().unwrap().kind else {
        panic!("a graphic");
    };
    let NodeKind::Chart { chart } = &graphic.nodes[0].kind else {
        panic!("a chart");
    };
    (**chart).clone()
}

#[test]
fn a_chart_is_made_from_a_table_and_changed_later() {
    let mut state = EditorState::with_audio(silent_factory());
    let data = "Month,Sales\nJan,10\n\"Feb, early\",\nMar,30.5";
    let set = json!({ "kind": "line", "title": "Sales" });
    must(&mut state, "add_chart", json!({ "data": data, "set": set }));
    let made = chart(&state);
    assert_eq!((made.kind, made.title.as_str()), (ChartKind::Line, "Sales"));
    assert_eq!(made.series[0].values, [Some(10.0), None, Some(30.5)]);
    let clip = &state.project().timeline.overlay[0].clips[0];
    assert_eq!(clip.animations.len(), 1, "it grows");
    assert!(clip.animations[0].node.is_some());

    // What is shown for editing can be given back as it is.
    let shown = must(&mut state, "chart", json!({})).data;
    must(
        &mut state,
        "set_chart",
        json!({ "data": shown["data"], "set": shown["set"] }),
    );
    assert_eq!(chart(&state), made);

    must(
        &mut state,
        "set_chart",
        json!({ "set": { "kind": "bar", "values": true } }),
    );
    must(&mut state, "set_chart", json!({ "data": "a,1\nb,2" }));
    let changed = chart(&state);
    assert_eq!((changed.kind, changed.values), (ChartKind::Bar, true));
    assert_eq!(changed.labels, ["a", "b"]);
    assert_eq!(changed.title, "Sales");
    for _ in 0..2 {
        must(&mut state, "undo", json!({}));
    }
    assert_eq!(chart(&state), made);

    let before = state.project().clone();
    for args in [
        json!({ "data": "" }),
        json!({ "data": "a,b\nc,d" }),
        json!({ "set": { "kind": "pie3d" } }),
        json!({ "set": { "series": [] } }),
        json!({ "set": { "range": [5, 1] } }),
    ] {
        assert!(!call(&mut state, "set_chart", args).ok);
    }
    assert_eq!(*state.project(), before);
}

#[test]
fn a_new_chart_takes_the_brand_kit_and_follows_it() {
    let mut state = EditorState::with_audio(silent_factory());
    let kits = must(&mut state, "kits", json!({})).data;
    let id = |i: usize| kits["kits"][i]["id"].clone();
    must(&mut state, "use_kit", json!({ "kit": id(0) }));
    must(&mut state, "add_chart", json!({ "data": "A,B,C\nx,1,2" }));
    let before = chart(&state);
    must(&mut state, "use_kit", json!({ "kit": id(1) }));
    let after = chart(&state);
    let accent = state.project().brand.as_ref().unwrap().colors.accent;
    let first = after.series[0].color.unwrap();
    assert_eq!((first.r, first.g, first.b), (accent.r, accent.g, accent.b));
    assert_ne!(before.style.color, after.style.color);
    assert_eq!(
        after.series[1].color, None,
        "the others keep colours that differ"
    );
}
