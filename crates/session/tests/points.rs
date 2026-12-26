//! Changing the points of a path by hand, on the player.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_core::graphic::path::Path;
use reframe_core::graphic::{Node, NodeKind};
use reframe_core::{ClipKind, Id, Operation};
use reframe_session::audio_engine::silent_factory;
use reframe_session::drawing::{GraphicJson, PointsJson};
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

fn draw(state: &mut EditorState, tool: &str, from: [f64; 2], to: [f64; 2]) -> Id {
    let args = json!({ "tool": tool, "x": from[0], "y": from[1], "x2": to[0], "y2": to[1] });
    must(state, "draw_node", args);
    state.selected_nodes()[0]
}

fn shown(state: &EditorState) -> GraphicJson {
    state.inspector_snapshot().graphic.unwrap()
}

fn points(state: &EditorState) -> PointsJson {
    shown(state).points.expect("the points are open")
}

fn node(state: &EditorState, id: Id) -> Node {
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    graphic.node(id).unwrap().clone()
}

fn drag(state: &mut EditorState, grip: Value, to: [f64; 2], more: Value) -> Value {
    must(state, "start_drag", grip);
    let mut args = json!({ "x": to[0], "y": to[1] });
    args.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let data = must(state, "drag_to", args);
    must(state, "end_drag", json!({}));
    data
}

fn dot(state: &EditorState, index: usize) -> [f64; 2] {
    let [x, y, ..] = points(state).dots[index];
    [x, y]
}

fn near(a: [f64; 2], b: [f64; 2]) {
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.01, "{a:?} {b:?}");
}

#[test]
fn looking_at_the_points_changes_nothing() {
    let mut state = editor();
    let square = draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 200.0]);
    let before = (state.project().clone(), state.revision());
    must(&mut state, "open_points", json!({}));
    assert!(points(&state).is_shape);
    assert_eq!(points(&state).dots.len(), 4);
    must(
        &mut state,
        "pick_point",
        json!({ "x": 101, "y": 101, "reach": 5 }),
    );
    assert_eq!(points(&state).chosen, 1);
    must(&mut state, "leave_group", json!({}));
    assert_eq!(points(&state).chosen, 0);
    must(&mut state, "leave_group", json!({}));
    assert!(shown(&state).points.is_none());
    assert_eq!(shown(&state).nodes, [square.0]);
    assert_eq!((state.project().clone(), state.revision()), before);
}

#[test]
fn a_dragged_point_moves_alone_and_is_one_step_back() {
    let mut state = editor();
    let square = draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 200.0]);
    // Turned and in another size, so that its box is not the picture's.
    must(
        &mut state,
        "set_node",
        json!({ "path": "rotation", "value": 30 }),
    );
    must(
        &mut state,
        "set_node",
        json!({ "path": "scale_x", "value": 1.5 }),
    );
    let before = state.project().clone();
    must(&mut state, "open_points", json!({}));
    let was: Vec<[f64; 2]> = (0..4).map(|i| dot(&state, i)).collect();
    let [x, y] = was[2];
    let found = must(
        &mut state,
        "pick_point",
        json!({ "x": x, "y": y, "reach": 4 }),
    );
    assert_eq!(found["found"], "point");
    let grip = json!({ "grip": "points", "x": x, "y": y });
    must(&mut state, "start_drag", grip);
    for step in 1..=5 {
        let by = f64::from(step) * 20.0;
        must(&mut state, "drag_to", json!({ "x": x + by, "y": y - by }));
    }
    must(&mut state, "end_drag", json!({}));
    assert!(matches!(node(&state, square).kind, NodeKind::Path { .. }));
    for (i, was) in was.iter().enumerate() {
        let to = if i == 2 { [x + 100.0, y - 100.0] } else { *was };
        near(dot(&state, i), to);
    }
    must(&mut state, "undo", json!({}));
    assert_eq!(state.project(), &before);
}

#[test]
fn points_catch_on_each_other_and_on_guides() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 200.0]);
    must(&mut state, "open_points", json!({}));
    must(
        &mut state,
        "pick_point",
        json!({ "x": 300, "y": 200, "reach": 4 }),
    );
    let grip = json!({ "grip": "points", "x": 300, "y": 200 });
    // Over the first corner across, and near a guide down.
    let still = state.project().stills[0].id.0;
    let guides = json!({ "still": still, "guides": { "y": [350] } });
    must(&mut state, "set_still", guides);
    let data = drag(&mut state, grip, [97.0, 347.0], json!({ "snap": 5 }));
    near(dot(&state, 2), [100.0, 350.0]);
    assert_eq!(data["guides"].as_array().unwrap().len(), 2);
    let grip = json!({ "grip": "points", "x": 100, "y": 350 });
    drag(&mut state, grip, [200.0, 440.0], json!({ "uniform": true }));
    near(dot(&state, 2), [195.0, 445.0]);
}

#[test]
fn handles_are_pulled_parted_and_moved_by_keys() {
    let mut state = editor();
    draw(&mut state, "ellipse", [100.0, 100.0], [300.0, 300.0]);
    must(&mut state, "open_points", json!({}));
    must(
        &mut state,
        "pick_point",
        json!({ "x": 200, "y": 100, "reach": 4 }),
    );
    assert_eq!(points(&state).kind, "symmetric");
    let arm = |state: &EditorState, side: &str| {
        let arms = points(state).arms.into_iter();
        arms.filter(|arm| arm.side == side)
            .map(|arm| arm.at)
            .next()
            .unwrap()
    };
    let [x, y] = arm(&state, "after");
    let found = must(
        &mut state,
        "pick_point",
        json!({ "x": x, "y": y, "reach": 4 }),
    );
    assert_eq!(
        (&found["found"], &found["side"]),
        (&json!("handle"), &json!("after"))
    );
    let grip = json!({ "grip": "handle", "side": "after", "x": x, "y": y });
    drag(&mut state, grip, [260.0, 80.0], json!({}));
    near(arm(&state, "before"), [140.0, 120.0]);
    let grip = json!({ "grip": "handle", "side": "after", "x": 260, "y": 80 });
    drag(
        &mut state,
        grip,
        [260.0, 140.0],
        json!({ "centered": true }),
    );
    near(arm(&state, "before"), [140.0, 120.0]);
    assert_eq!(points(&state).kind, "corner");
    must(
        &mut state,
        "nudge_handle",
        json!({ "side": "after", "dx": 0, "dy": 10 }),
    );
    near(arm(&state, "after"), [260.0, 150.0]);
    // A corner gets both by pulling at it.
    must(&mut state, "edit_points", json!({ "how": "corner" }));
    assert!(points(&state).arms.is_empty());
    let grip = json!({ "grip": "handle", "x": 200, "y": 100 });
    drag(&mut state, grip, [240.0, 100.0], json!({}));
    near(arm(&state, "before"), [160.0, 100.0]);
    must(&mut state, "nudge_nodes", json!({ "dx": 0, "dy": 5 }));
    near(dot(&state, 0), [200.0, 105.0]);
}

#[test]
fn points_are_added_deleted_cut_joined_and_closed() {
    let mut state = editor();
    let square = draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 200.0]);
    must(&mut state, "open_points", json!({}));
    must(
        &mut state,
        "add_point",
        json!({ "x": 201, "y": 98, "reach": 5 }),
    );
    near(dot(&state, 1), [201.0, 100.0]);
    assert_eq!(points(&state).chosen, 1);
    let far = json!({ "x": 201, "y": 150, "reach": 5 });
    assert!(!call(&mut state, "add_point", far).ok);
    must(&mut state, "arrange_nodes", json!({ "how": "delete" }));
    assert_eq!(points(&state).dots.len(), 4);
    must(&mut state, "step_node", json!({}));
    must(&mut state, "edit_points", json!({ "how": "add" }));
    near(dot(&state, 1), [200.0, 100.0]);
    must(&mut state, "edit_points", json!({ "how": "cut" }));
    assert!(!points(&state).closed);
    assert_eq!(points(&state).dots.len(), 6);
    must(&mut state, "edit_points", json!({ "how": "close" }));
    assert!(points(&state).closed);
    assert_eq!(points(&state).dots.len(), 5);
    // All of them: the shape itself is gone.
    must(&mut state, "select_nodes", json!({ "all": true }));
    must(&mut state, "arrange_nodes", json!({ "how": "delete" }));
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    assert!(graphic.node(square).is_none());
}

#[test]
fn the_pen_goes_on_from_an_end_and_closes() {
    let mut state = editor();
    let at = |x: f64, y: f64| json!({ "at": [x, y] });
    let line = json!({ "points": [at(100.0, 100.0), at(200.0, 100.0)] });
    must(&mut state, "draw_path", line);
    let path = state.selected_nodes()[0];
    assert!(
        must(
            &mut state,
            "pen_end",
            json!({ "x": 150, "y": 100, "reach": 5 })
        )["end"]
            .is_null()
    );
    let found = must(
        &mut state,
        "pen_end",
        json!({ "x": 102, "y": 99, "reach": 5 }),
    );
    assert_eq!(found["at"], json!([100.0, 100.0]));
    let more = json!({ "from": found["end"], "points": [at(100.0, 100.0), at(100.0, 200.0), at(200.0, 200.0)] });
    must(&mut state, "draw_path", more);
    assert_eq!(state.selected_nodes(), [path], "it is the same path");
    must(&mut state, "open_points", json!({}));
    let all: Vec<_> = (0..4).map(|i| dot(&state, i)).collect();
    for (is, was) in all.iter().zip([
        [200.0, 100.0],
        [100.0, 100.0],
        [100.0, 200.0],
        [200.0, 200.0],
    ]) {
        near(*is, was);
    }
    let end = must(
        &mut state,
        "pen_end",
        json!({ "x": 200, "y": 200, "reach": 5 }),
    );
    let close = json!({ "from": end["end"], "closed": true, "points": [at(200.0, 200.0), at(250.0, 150.0)] });
    must(&mut state, "draw_path", close);
    must(&mut state, "open_points", json!({}));
    assert!(points(&state).closed);
    assert_eq!(points(&state).dots.len(), 5);
}

#[test]
fn text_becomes_a_path_in_its_place() {
    let mut state = editor();
    let text = draw(&mut state, "text", [200.0, 200.0], [700.0, 400.0]);
    must(
        &mut state,
        "set_node",
        json!({ "path": "kind.content.text", "value": "Hello" }),
    );
    let whole = |state: &EditorState| {
        let project = state.project();
        let still = project.stills[0].as_project(project, None);
        let renderer = reframe_render::Renderer::new(".", Default::default()).unwrap();
        renderer
            .render_frame(&still, reframe_core::Ticks::ZERO)
            .unwrap()
    };
    let still = state.project().stills[0].id.0;
    must(
        &mut state,
        "set_still",
        json!({ "still": still, "background": "#000000" }),
    );
    let before = whole(&state);
    must(&mut state, "to_path", json!({}));
    assert!(matches!(node(&state, text).kind, NodeKind::Path { .. }));
    let after = whole(&state);
    let ink = |frame: &reframe_frame::Frame| {
        let level = frame.data().chunks(4).map(|px| u64::from(px[1]));
        level.sum::<u64>() as f64 / 255.0
    };
    assert!(
        (ink(&before) / ink(&after) - 1.0).abs() < 0.05,
        "{} {}",
        ink(&before),
        ink(&after)
    );
    let off = reframe_engine::testing::mean_abs_error(&before, &after).unwrap();
    assert!(off < 1.0, "{off}");
    must(&mut state, "undo", json!({}));
    let shadow = json!({ "path": "kind.content.shadow", "value": { "color": "#000000", "dx": 0, "dy": 4, "blur": 4 } });
    if call(&mut state, "set_node", shadow).ok {
        assert!(!call(&mut state, "to_path", json!({})).ok);
    }
}

#[test]
fn shapes_are_combined_changed_flattened_and_back() {
    let mut state = editor();
    let square = draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 300.0]);
    let round = draw(&mut state, "ellipse", [200.0, 200.0], [400.0, 400.0]);
    let one = json!({ "nodes": [round.0] });
    must(&mut state, "select_nodes", one);
    assert!(!call(&mut state, "arrange_nodes", json!({ "how": "unite" })).ok);
    let before = state.project().clone();
    let both = json!({ "nodes": [square.0, round.0] });
    must(&mut state, "select_nodes", both);
    must(&mut state, "arrange_nodes", json!({ "how": "subtract" }));
    let group = state.selected_nodes()[0];
    assert_eq!(shown(&state).layers[0].combine, "subtract");
    assert!(node(&state, group).fill.is_some());
    assert!(
        state.project().min_version.is_none(),
        "older builds cannot read it"
    );
    must(
        &mut state,
        "set_node",
        json!({ "path": "kind.combine", "value": "intersect" }),
    );
    must(&mut state, "arrange_nodes", json!({ "how": "subtract" }));

    // It is taken where it is seen, and not where it was cut.
    let pick = |state: &mut EditorState, x: f64, y: f64| {
        let args = json!({ "x": x, "y": y, "reach": 3 });
        must(state, "pick_node", args)["node"].as_u64()
    };
    assert_eq!(pick(&mut state, 150.0, 150.0), Some(group.0));
    assert_eq!(pick(&mut state, 350.0, 350.0), None);
    // Opened, the parts are taken one by one, the hole too.
    pick(&mut state, 150.0, 150.0);
    must(&mut state, "select_nodes", json!({ "nodes": [round.0] }));
    assert_eq!(pick(&mut state, 350.0, 350.0), Some(round.0));
    must(&mut state, "select_nodes", json!({ "nodes": [group.0] }));
    must(&mut state, "arrange_nodes", json!({ "how": "flatten" }));
    assert!(matches!(node(&state, group).kind, NodeKind::Path { .. }));
    must(&mut state, "open_points", json!({}));
    assert!(points(&state).dots.len() < 16);
    must(&mut state, "undo", json!({}));
    assert_eq!(node(&state, group).children().len(), 2);
    for _ in 0..4 {
        call(&mut state, "undo", json!({}));
        if state.project() == &before {
            return;
        }
    }
    panic!("undo did not bring the shapes back");
}

/// `cargo test --release -p reframe-session --test points -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn how_long_a_step_with_4000_segments_takes() {
    let mut state = editor();
    let mut data = "M0 500".to_owned();
    for i in 1..3990 {
        let x = f64::from(i) / 4.0;
        data += &format!("L{x} {:.2}", 500.0 + 300.0 * (x / 20.0).sin());
    }
    Path::parse(&data).unwrap();
    let kind = NodeKind::Path {
        data,
        view: None,
        rule: Default::default(),
    };
    let node = Box::new(Node::new(kind).at(0.0, 0.0, 1000.0, 1000.0));
    let clip = state.project().stills[0].clip.id;
    let add = Operation::AddNode {
        clip,
        parent: None,
        index: None,
        node,
    };
    let made = state.apply(add).unwrap().created[0];
    must(&mut state, "select_nodes", json!({ "nodes": [made.0] }));
    must(&mut state, "open_points", json!({}));
    must(&mut state, "step_node", json!({}));
    must(
        &mut state,
        "start_drag",
        json!({ "grip": "points", "x": 0, "y": 500 }),
    );
    let started = std::time::Instant::now();
    for step in 1..=60 {
        must(
            &mut state,
            "drag_to",
            json!({ "x": step, "y": 500, "snap": 5 }),
        );
        std::hint::black_box(state.inspector_json());
    }
    println!("{:.1} ms", started.elapsed().as_secs_f64() * 1000.0 / 60.0);
}
