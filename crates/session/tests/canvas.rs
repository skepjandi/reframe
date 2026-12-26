#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Looking at a part of a design, lines to put things along, and what an agent changed.

use std::time::Duration;

use reframe_core::{Operation, ProjectKind};
use reframe_session::audio_engine::silent_factory;
use reframe_session::drawing::GraphicJson;
use reframe_session::state::EditorState;
use reframe_session::turns::AgentEdits;
use serde_json::{Value, json};

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let out: Value = serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap();
    assert_eq!(out["ok"], true, "{name} {args}: {out}");
    out
}

/// A design of 400 by 300 with a rectangle from 100, 100 to 150, 140.
fn design() -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    let args = json!({ "kind": "design", "width": 400, "height": 300 });
    must(&mut state, "new_project", args);
    assert_eq!(state.project().kind, ProjectKind::Design);
    let args = json!({ "tool": "rectangle", "x": 100, "y": 100, "x2": 150, "y2": 140 });
    must(&mut state, "draw_node", args);
    state
}

fn graphic(state: &EditorState) -> GraphicJson {
    state
        .inspector_snapshot()
        .graphic
        .expect("the design is open")
}

fn shown(state: &EditorState) -> reframe_session::preview::Published {
    let newest = state.preview().latest_generation();
    let picture = state.preview().wait_for(newest, Duration::from_secs(20));
    picture.expect("a picture comes")
}

#[test]
fn looking_closer_changes_the_picture_and_nothing_else() {
    let mut state = design();
    // The rectangle is white.
    let still = state.project().stills[0].id.0;
    let dark = json!({ "still": still, "background": "#102030" });
    must(&mut state, "set_still", dark);
    let before = (state.project().clone(), state.revision());
    let window = json!({ "x": 98.0, "y": 98.0, "scale": 64.0, "width": 256, "height": 192 });
    must(&mut state, "look_at", window);
    let picture = shown(&state);
    let part = picture.window.expect("a part");
    assert_eq!((part.x, part.scale), (98.0, 64.0));
    let frame = picture.frame.unwrap();
    assert_eq!((frame.width(), frame.height()), (256, 192));
    // Two pixels of paper, then the rectangle.
    assert_eq!(frame.pixel(120, 160), Some([16, 32, 48, 255]));
    assert_eq!(frame.pixel(136, 160), Some([255, 255, 255, 255]));
    assert_eq!((state.project().clone(), state.revision()), before);

    // What is written is all of it, at its own size.
    let project = state.project();
    let still = &project.stills[0];
    let frame = reframe_render::Renderer::new(".", reframe_render::RenderOptions::default());
    let whole = frame
        .unwrap()
        .render_frame(&still.as_project(project, None), reframe_core::Ticks::ZERO)
        .unwrap();
    assert_eq!((whole.width(), whole.height()), (400, 300));

    must(&mut state, "look_at", json!({}));
    assert!(shown(&state).window.is_none());
    for wrong in [
        json!({ "x": 0, "y": 0, "scale": 0, "width": 10, "height": 10 }),
        json!({ "x": 0, "y": 0, "scale": 1, "width": 0, "height": 10 }),
        json!({ "x": 1e300, "y": 0, "scale": 1, "width": 10, "height": 10 }),
    ] {
        assert!(!state.invoke("look_at", &wrong).ok, "{wrong}");
    }
    must(&mut state, "open_still", json!({}));
    let window = json!({ "x": 0, "y": 0, "scale": 1, "width": 10, "height": 10 });
    assert!(
        !state.invoke("look_at", &window).ok,
        "a video has no such view"
    );
}

fn dragged(state: &mut EditorState, to: [f64; 2], more: Value) -> (f64, Value) {
    let from = json!({ "grip": "move", "x": 120, "y": 120 });
    must(state, "start_drag", from);
    let mut args = json!({ "x": to[0], "y": to[1], "snap": 4 });
    args.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let out = must(state, "drag_to", args);
    must(state, "end_drag", json!({}));
    let left = graphic(state).boxes[0].x - 25.0;
    must(state, "undo", json!({}));
    (left, out["data"]["guides"].clone())
}

#[test]
fn a_drag_catches_on_lines_and_on_the_grid() {
    let mut state = design();
    let still = state.project().stills[0].id.0;
    // Left of the rectangle at 233: nothing is near.
    assert_eq!(dragged(&mut state, [253.0, 120.0], json!({})).0, 233.0);
    let (left, guides) = dragged(&mut state, [253.0, 120.0], json!({ "grid": 16 }));
    assert_eq!(left, 231.0, "its middle is on 256");
    assert_eq!(guides, json!([]), "the grid can be seen already");
    let lines = json!({ "still": still, "guides": { "x": [231.5], "y": [] } });
    must(&mut state, "set_still", lines);
    let (left, guides) = dragged(&mut state, [253.0, 120.0], json!({ "grid": 16 }));
    assert_eq!(left, 231.5, "a line comes before the grid");
    assert_eq!(guides[0], json!([231.5, 0.0, 231.5, 300.0]));
    assert_eq!(
        state.project_snapshot().open_still.unwrap().still.guides.x,
        [231.5]
    );
    let wrong = json!({ "still": still, "guides": { "x": [1e12] } });
    assert!(!state.invoke("set_still", &wrong).ok);
}

#[test]
fn what_an_agent_changed_is_marked_and_the_view_stays() {
    let mut state = design();
    let window = json!({ "x": 10, "y": 10, "scale": 2, "width": 100, "height": 100 });
    must(&mut state, "look_at", window);
    let clip = state.project().stills[0].clip.id;
    let node = graphic(&state).layers[0].id;
    assert_eq!(graphic(&state).touches, 0);
    let turn = state.begin_turn("claude", "Move it");
    let edits = AgentEdits {
        turn: turn.clone(),
        label: None,
        base_revision: state.revision(),
        dry_run: false,
    };
    let changes = json!({ "x": 200.0 }).as_object().unwrap().clone();
    let update = Operation::UpdateNode {
        clip,
        node: reframe_core::Id(node),
        changes,
    };
    let done = state.agent_edit(edits, |copy| copy.apply(update).map(drop));
    done.unwrap();
    state.end_turn(&turn);
    let now = graphic(&state);
    assert_eq!((now.touches, now.touched.len()), (1, 1));
    assert!(now.layers[0].touched);
    assert_eq!(now.touched[0].x, 225.0);
    assert_eq!(shown(&state).window.unwrap().x, 10.0);
    // Edits by hand are not marked.
    must(&mut state, "nudge_nodes", json!({ "dx": 1, "dy": 0 }));
    assert_eq!(graphic(&state).touches, 1);
}

#[test]
fn a_picture_that_is_still_to_come_has_its_place_and_words() {
    let mut state = design();
    let clip = state.project().stills[0].clip.id;
    let kind = reframe_core::graphic::NodeKind::Image {
        asset: reframe_core::Id(0),
        fit: Default::default(),
        corner_radius: 0.0,
    };
    let node = reframe_core::graphic::Node {
        name: "A trumpet in blue light".to_owned(),
        ..reframe_core::graphic::Node::new(kind).at(50.0, 60.0, 100.0, 80.0)
    };
    let add = Operation::AddNode {
        clip,
        parent: None,
        index: None,
        node: Box::new(node),
    };
    state.apply(add).unwrap();
    let awaited = &graphic(&state).awaited[0];
    assert_eq!(awaited.name, "A trumpet in blue light");
    assert_eq!((awaited.place.x, awaited.place.width), (100.0, 100.0));
}
