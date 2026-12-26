//! Fills, lines, corners and rows as they are changed in the inspector.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_core::graphic::{LineAlign, Node, NodeKind, Paint};
use reframe_core::{ClipKind, Id};
use reframe_session::audio_engine::silent_factory;
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args.clone());
    assert!(result.ok, "{name} {args}: {:?}", result.error);
    result.data
}

fn editor() -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    let new = json!({ "kind": "design", "width": 1000, "height": 1000 });
    must(&mut state, "new_project", new);
    state
}

fn draw(state: &mut EditorState, from: [f64; 2], to: [f64; 2]) -> Id {
    let args = json!({ "tool": "rectangle", "x": from[0], "y": from[1], "x2": to[0], "y2": to[1] });
    must(state, "draw_node", args);
    state.selected_nodes()[0]
}

fn node(state: &EditorState, id: Id) -> Node {
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    graphic.node(id).unwrap().clone()
}

/// The paths of the rows of what is selected.
fn rows(state: &EditorState) -> Vec<String> {
    let graphic = state.inspector_snapshot().graphic.unwrap();
    let sections = graphic.sections.into_iter();
    let rows = sections.flat_map(|section| section.properties);
    rows.map(|row| row.path).collect()
}

fn set(state: &mut EditorState, path: &str, value: Value) {
    must(state, "set_node", json!({ "path": path, "value": value }));
}

#[test]
fn a_second_fill_and_line_come_and_go() {
    let mut state = editor();
    let id = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    let before = state.project().stills.clone();
    set(&mut state, "fills.more", json!("linear"));
    set(&mut state, "fills.0.look.color2", json!("#FF0000FF"));
    set(&mut state, "fills.0.opacity", json!(0.5));
    set(&mut state, "fills.0.blend", json!("multiply"));
    let now = node(&state, id);
    assert_eq!(now.fills.len(), 1);
    assert_eq!(now.fills[0].opacity, 0.5);
    let last = now.fills[0].look.stops().unwrap().last().unwrap().color;
    assert_eq!(last.to_string(), "#FF0000FF");
    set(&mut state, "stroke.paint.kind", json!("solid"));
    set(&mut state, "stroke.align", json!("inside"));
    set(&mut state, "strokes.more", json!("solid"));
    set(&mut state, "strokes.0.look.width", json!(9.0));
    set(&mut state, "strokes.0.look.align", json!("outside"));
    set(&mut state, "strokes.0.look.dash", json!(3.0));
    let now = node(&state, id);
    let line = &now.strokes[0].look;
    assert_eq!((line.width, line.align), (9.0, LineAlign::Outside));
    assert_eq!(line.dash, [3.0, 3.0]);
    assert_eq!(now.stroke.unwrap().align, LineAlign::Inside);
    set(&mut state, "fills.0.look.kind", json!("none"));
    set(&mut state, "strokes.0.look.paint.kind", json!("none"));
    let now = node(&state, id);
    assert!(now.fills.is_empty() && now.strokes.is_empty());
    while state.project().stills != before {
        must(&mut state, "undo", json!({}));
    }
}

#[test]
fn eight_fills_are_the_most() {
    let mut state = editor();
    draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    for _ in 0..7 {
        set(&mut state, "fills.more", json!("solid"));
    }
    assert!(!rows(&state).contains(&"fills.more".to_owned()));
    let more = json!({ "path": "fills.more", "value": "solid" });
    assert!(!call(&mut state, "set_node", more).ok);
}

#[test]
fn a_gradient_keeps_its_colours_when_it_becomes_another() {
    let mut state = editor();
    let id = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    set(&mut state, "fill.kind", json!("linear"));
    let stops = node(&state, id).fill.unwrap().stops().unwrap().to_vec();
    set(&mut state, "fill.kind", json!("angular"));
    set(&mut state, "fill.angle", json!(45.0));
    let Some(Paint::Angular {
        angle, stops: now, ..
    }) = node(&state, id).fill
    else {
        panic!("no angular gradient");
    };
    assert_eq!((angle, now), (45.0, stops));
}

#[test]
fn corners_part_and_come_together() {
    let mut state = editor();
    let id = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    set(&mut state, "kind.corner_radius", json!(12.0));
    set(&mut state, "corners.on", json!(true));
    assert!(!rows(&state).contains(&"kind.corner_radius".to_owned()));
    set(&mut state, "corners.2", json!(40.0));
    assert_eq!(node(&state, id).corners, Some([12.0, 12.0, 40.0, 12.0]));
    set(&mut state, "corners.0", json!(5.0));
    set(&mut state, "corners.on", json!(false));
    let now = node(&state, id);
    assert_eq!(now.corners, None);
    assert_eq!(now.kind, NodeKind::Rectangle { corner_radius: 5.0 });
}

#[test]
fn a_row_has_room_around_it_and_parts_that_grow() {
    let mut state = editor();
    let first = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    let second = draw(&mut state, [400.0, 100.0], [500.0, 200.0]);
    assert!(!rows(&state).contains(&"grow.x".to_owned()));
    let both = json!({ "nodes": [first.0, second.0] });
    must(&mut state, "select_nodes", both);
    must(&mut state, "arrange_nodes", json!({ "how": "group" }));
    let group = state.selected_nodes()[0];
    set(&mut state, "kind.stack.direction", json!("row"));
    set(&mut state, "kind.stack.padding.3", json!(20.0));
    set(&mut state, "kind.stack.wrap", json!(true));
    let NodeKind::Group {
        stack: Some(stack), ..
    } = node(&state, group).kind
    else {
        panic!("no row");
    };
    assert_eq!((stack.padding, stack.wrap), ([0.0, 0.0, 0.0, 20.0], true));
    must(&mut state, "select_nodes", json!({ "nodes": [first.0] }));
    set(&mut state, "grow.x", json!(true));
    assert!(node(&state, first).grow.x);
}

fn gradients(state: &EditorState) -> Vec<reframe_session::drawing::GradientJson> {
    state.inspector_snapshot().graphic.unwrap().gradients
}

#[test]
fn a_gradient_is_dragged_on_the_picture() {
    let mut state = editor();
    // 200 wide and 100 high, from 100, 100.
    let id = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    assert!(gradients(&state).is_empty());
    set(&mut state, "fill.kind", json!("linear"));
    let shown = &gradients(&state)[0];
    assert_eq!(
        (shown.path.as_str(), shown.kind.as_str()),
        ("fill", "linear")
    );
    let near = |a: [f64; 2], b: [f64; 2]| {
        assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.1, "{a:?} {b:?}");
    };
    near(shown.from, [200.0, 100.0]);
    near(shown.to, [200.0, 200.0]);
    let edit = |state: &mut EditorState, more: Value| {
        let mut args = json!({ "path": "fill" });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        must(state, "edit_gradient", args)
    };
    edit(&mut state, json!({ "how": "start", "x": 100, "y": 150 }));
    edit(&mut state, json!({ "how": "end", "x": 300, "y": 150 }));
    near(gradients(&state)[0].from, [100.0, 150.0]);
    // On the line, in the colour that is there.
    let added = edit(&mut state, json!({ "how": "add", "x": 200, "y": 190 }));
    assert_eq!(added["index"], 1);
    near(gradients(&state)[0].stops[1].place, [200.0, 150.0]);
    // It does not go past the one after it.
    edit(
        &mut state,
        json!({ "how": "stop", "index": 1, "x": 900, "y": 150 }),
    );
    assert_eq!(gradients(&state)[0].stops[1].at, 1.0);
    edit(&mut state, json!({ "how": "stop", "index": 1, "at": 0.25 }));
    edit(
        &mut state,
        json!({ "how": "color", "index": 1, "color": "#00FF00FF" }),
    );
    assert_eq!(gradients(&state)[0].stops[1].color, "#00FF00FF");
    edit(&mut state, json!({ "how": "remove", "index": 1 }));
    let last = json!({ "path": "fill", "how": "remove", "index": 1 });
    assert!(
        !call(&mut state, "edit_gradient", last).ok,
        "two are the least"
    );
    // A start on its end would have no direction.
    edit(&mut state, json!({ "how": "start", "x": 300, "y": 150 }));
    near(gradients(&state)[0].from, [100.0, 150.0]);

    set(&mut state, "fill.kind", json!("angular"));
    edit(&mut state, json!({ "how": "end", "x": 200, "y": 190 }));
    let Some(Paint::Angular { angle, .. }) = node(&state, id).fill else {
        panic!("no angular gradient");
    };
    assert!((angle - 90.0).abs() < 0.1, "{angle}");
    edit(
        &mut state,
        json!({ "how": "stop", "index": 0, "x": 100, "y": 150 }),
    );
    assert!((gradients(&state)[0].stops[0].at - 0.25).abs() < 0.01);
}

#[test]
fn the_gradient_of_another_fill_and_of_a_line_is_reached() {
    let mut state = editor();
    let id = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    set(&mut state, "fills.more", json!("radial"));
    set(&mut state, "stroke.paint.kind", json!("linear"));
    let paths: Vec<_> = gradients(&state).into_iter().map(|own| own.path).collect();
    assert_eq!(paths, ["fills.0.look", "stroke.paint"]);
    for path in paths {
        let args = json!({ "path": path, "how": "color", "index": 0, "color": "#010203FF" });
        must(&mut state, "edit_gradient", args);
    }
    let now = node(&state, id);
    for paint in [&now.fills[0].look, &now.stroke.as_ref().unwrap().paint] {
        assert_eq!(paint.stops().unwrap()[0].color.to_string(), "#010203FF");
    }
    assert_eq!(now.stroke.unwrap().width, 4.0);
}

#[test]
fn the_upper_layer_cuts_the_others_until_it_is_released() {
    let mut state = editor();
    let lower = draw(&mut state, [100.0, 100.0], [300.0, 200.0]);
    let upper = draw(&mut state, [150.0, 120.0], [250.0, 180.0]);
    assert!(!call(&mut state, "arrange_nodes", json!({ "how": "mask" })).ok);
    must(
        &mut state,
        "select_nodes",
        json!({ "nodes": [upper.0, lower.0] }),
    );
    must(&mut state, "arrange_nodes", json!({ "how": "mask" }));
    assert_eq!(node(&state, lower).matte.unwrap().node, upper);
    let layers = state.inspector_snapshot().graphic.unwrap().layers;
    assert!(layers[0].cuts && layers[0].cut_by.is_none());
    assert_eq!(layers[1].cut_by, Some(upper.0));
    must(&mut state, "select_nodes", json!({ "nodes": [upper.0] }));
    must(
        &mut state,
        "arrange_nodes",
        json!({ "how": "release_mask" }),
    );
    assert_eq!(node(&state, lower).matte, None);
    assert!(
        !call(
            &mut state,
            "arrange_nodes",
            json!({ "how": "release_mask" })
        )
        .ok
    );
}

#[test]
fn colours_are_read_from_the_drawn_picture_and_from_the_project() {
    let mut state = editor();
    draw(&mut state, [0.0, 0.0], [500.0, 1000.0]);
    set(&mut state, "fill.color", json!("#336699FF"));
    draw(&mut state, [600.0, 0.0], [700.0, 100.0]);
    set(&mut state, "fill.color", json!("#336699FF"));
    let used = must(&mut state, "used_colors", json!({}));
    assert_eq!(used["colors"][0], "#336699FF");
    let picked = must(&mut state, "pick_color", json!({ "x": 0.25, "y": 0.5 }));
    assert_eq!(picked["color"], "#336699FF");
    let around = must(
        &mut state,
        "colors_around",
        json!({ "x": 0.0, "y": 0.5, "reach": 1 }),
    );
    let around = around["colors"].as_array().unwrap();
    assert_eq!(around.len(), 9);
    assert!(around[0].is_null() && around[4] == "#336699FF");
    // Looked at closely, only a part of the picture is drawn.
    let part = json!({ "scale": 4, "x": 100, "y": 200, "width": 400, "height": 400 });
    let _ = call(&mut state, "look_at", part);
    let picked = must(&mut state, "pick_color", json!({ "x": 0.12, "y": 0.22 }));
    assert_eq!(picked["color"], "#336699FF");
}
