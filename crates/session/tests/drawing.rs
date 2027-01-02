//! Working inside of a graphic, as a person does it on the player.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_core::graphic::{Graphic, Node, NodeKind, Outline, Paint};
use reframe_core::{ClipKind, Id, Operation, Project, Rgba, Ticks};
use reframe_session::audio_engine::silent_factory;
use reframe_session::schema::{ActionResult, InspectorJson};
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    let result = call(state, name, args.clone());
    assert!(result.ok, "{name} {args}: {:?}", result.error);
    result
}

fn editor() -> EditorState {
    let mut state = EditorState::with_audio(silent_factory());
    let new = json!({ "name": "Drawing", "width": 1000, "height": 1000 });
    must(&mut state, "new_project", new);
    state
}

fn draw(state: &mut EditorState, tool: &str, from: [f64; 2], to: [f64; 2]) -> Id {
    let args = json!({ "tool": tool, "x": from[0], "y": from[1], "x2": to[0], "y2": to[1] });
    must(state, "draw_node", args);
    state.selected_nodes()[0]
}

fn graphic(project: &Project) -> &Graphic {
    let clips = project.timeline.overlay.iter().flat_map(|t| &t.clips);
    let mut graphics = clips.filter_map(|clip| match &clip.kind {
        ClipKind::Graphic(graphic) => Some(&**graphic),
        _ => None,
    });
    graphics.next().unwrap()
}

fn shown(state: &EditorState) -> reframe_session::drawing::GraphicJson {
    let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
    inspector.graphic.expect("a graphic is open")
}

fn place(state: &EditorState) -> [f64; 4] {
    let around = shown(state).around.unwrap();
    [around.x, around.y, around.width, around.height].map(|v| (v * 100.0).round() / 100.0)
}

fn drag(state: &mut EditorState, start: Value, steps: &[Value]) {
    must(state, "start_drag", start);
    for step in steps {
        must(state, "drag_to", step.clone());
    }
    must(state, "end_drag", json!({}));
}

#[test]
fn drawing_makes_a_graphic_and_one_undo_takes_it_back() {
    let mut state = editor();
    let first = draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 200.0]);
    assert_eq!(place(&state), [200.0, 150.0, 200.0, 100.0]);
    assert_eq!(graphic(state.project()).nodes[0].id, first);
    for tool in ["ellipse", "triangle", "star", "line", "arrow", "text"] {
        draw(&mut state, tool, [400.0, 400.0], [600.0, 500.0]);
    }
    assert_eq!(graphic(state.project()).nodes.len(), 7);
    // A click draws the usual size about it.
    draw(&mut state, "rectangle", [500.0, 500.0], [500.0, 500.0]);
    assert_eq!(place(&state), [500.0, 500.0, 250.0, 250.0]);
    for _ in 0..8 {
        must(&mut state, "undo", json!({}));
    }
    assert_eq!(state.project().timeline.clip_count(), 0);
}

#[test]
fn a_pen_path_is_where_it_was_drawn() {
    let mut state = editor();
    let points = json!([{ "at": [100, 100] }, { "at": [300, 100], "after": [350, 150], "before": [250, 50] }, { "at": [300, 300] }]);
    must(
        &mut state,
        "draw_path",
        json!({ "points": points, "closed": true }),
    );
    let node = &graphic(state.project()).nodes[0];
    let NodeKind::Path { data, .. } = &node.kind else {
        panic!("a path");
    };
    assert!(
        data.starts_with('M') && data.ends_with('Z') && data.contains('C'),
        "{data}"
    );
    assert!(node.fill.is_some() && node.stroke.is_none());
    let [x, _, width, _] = place(&state);
    assert!(
        (x - width / 2.0 - 100.0).abs() < 0.1,
        "its left side is where it was drawn"
    );
    let far = json!([{ "at": [1, 1] }]);
    assert!(!call(&mut state, "draw_path", json!({ "points": far })).ok);
}

#[test]
fn a_drag_is_one_step_and_ends_where_the_pointer_is() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    let before = state.project().clone();
    let start = json!({ "grip": "move", "x": 150, "y": 150 });
    // There and back again adds nothing up.
    let mut steps: Vec<Value> = (0..50)
        .map(|i| json!({ "x": 150 + i * 7, "y": 150 + i * 3 }))
        .collect();
    steps.push(json!({ "x": 162, "y": 173 }));
    drag(&mut state, start.clone(), &steps);
    assert_eq!(place(&state), [162.0, 173.0, 100.0, 100.0]);
    must(&mut state, "undo", json!({}));
    assert_eq!(state.project().timeline, before.timeline);
    // Back where it began.
    drag(
        &mut state,
        start,
        &[json!({ "x": 400, "y": 400 }), json!({ "x": 150, "y": 150 })],
    );
    assert_eq!(state.project().timeline, before.timeline);
}

#[test]
fn handles_turn_size_and_catch() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [300.0, 200.0]);
    let corner = json!({ "grip": "resize", "side_x": 1, "side_y": 1, "x": 300, "y": 200 });
    drag(&mut state, corner.clone(), &[json!({ "x": 400, "y": 250 })]);
    assert_eq!(place(&state), [250.0, 175.0, 300.0, 150.0]);
    must(&mut state, "undo", json!({}));
    let held = json!({ "x": 400, "y": 250, "centered": true });
    drag(&mut state, corner, &[held]);
    assert_eq!(place(&state), [200.0, 150.0, 400.0, 200.0]);
    must(&mut state, "undo", json!({}));

    let turn = json!({ "grip": "rotate", "x": 200, "y": 50 });
    drag(
        &mut state,
        turn,
        &[json!({ "x": 290, "y": 155, "uniform": true })],
    );
    let turned = shown(&state).boxes[0].rotation;
    assert!((turned - 90.0).abs() < 1e-6, "{turned}");
    must(&mut state, "undo", json!({}));

    must(
        &mut state,
        "start_drag",
        json!({ "grip": "move", "x": 200, "y": 150 }),
    );
    let caught = must(
        &mut state,
        "drag_to",
        json!({ "x": 497, "y": 150, "snap": 5 }),
    )
    .data;
    assert_eq!(place(&state)[0], 500.0, "the middle of the picture");
    let guide: Vec<f64> = serde_json::from_value(caught["guides"][0].clone()).unwrap();
    assert_eq!([guide[0], guide[2]], [500.0, 500.0]);
    must(&mut state, "end_drag", json!({}));
}

#[test]
fn groups_are_entered_and_left() {
    let mut state = editor();
    let a = draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    let b = draw(&mut state, "rectangle", [300.0, 100.0], [400.0, 200.0]);
    must(&mut state, "select_nodes", json!({ "all": true }));
    must(&mut state, "arrange_nodes", json!({ "how": "group" }));
    let group = state.selected_nodes()[0];
    assert_eq!(place(&state), [250.0, 150.0, 300.0, 100.0]);
    let inside = |enter: bool| json!({ "x": 150, "y": 150, "enter": enter });
    must(&mut state, "pick_node", inside(false));
    assert_eq!(state.selected_nodes(), [group]);
    must(&mut state, "pick_node", inside(true));
    assert_eq!(state.selected_nodes(), [a]);
    assert_eq!(shown(&state).group, Some(group.0));
    // What is drawn or pasted now goes into the group.
    must(&mut state, "arrange_nodes", json!({ "how": "duplicate" }));
    assert_eq!(place(&state), [170.0, 170.0, 100.0, 100.0]);
    let parents: Vec<_> = shown(&state).layers.iter().map(|l| l.parent).collect();
    assert_eq!(parents, [None, Some(group.0), Some(group.0), Some(group.0)]);
    must(&mut state, "step_node", json!({}));
    assert_eq!(state.selected_nodes(), [a]);
    must(&mut state, "step_node", json!({}));
    assert_eq!(state.selected_nodes(), [b]);
    must(&mut state, "leave_group", json!({}));
    assert_eq!(state.selected_nodes(), [group]);
    must(&mut state, "arrange_nodes", json!({ "how": "ungroup" }));
    assert_eq!(state.selected_nodes().len(), 3);
    must(&mut state, "leave_group", json!({}));
    let left = must(&mut state, "leave_group", json!({})).data;
    assert_eq!(left["open"], false);
}

#[test]
fn an_area_selects_and_locked_layers_do_not_answer() {
    let mut state = editor();
    let a = draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    let b = draw(&mut state, "rectangle", [300.0, 100.0], [400.0, 200.0]);
    let area = json!({ "x": 50, "y": 50, "x2": 350, "y2": 120 });
    must(&mut state, "pick_nodes", area.clone());
    assert_eq!(state.selected_nodes(), [a, b]);
    let lock = json!({ "node": a.0, "set": { "locked": true, "name": "Back" } });
    must(&mut state, "set_layer", lock);
    must(&mut state, "pick_nodes", area);
    assert_eq!(state.selected_nodes(), [b]);
    let hit = must(&mut state, "pick_node", json!({ "x": 150, "y": 150 })).data;
    assert_eq!(hit["node"], Value::Null);
    assert_eq!(shown(&state).layers[1].name, "Back");
    assert!(
        !call(
            &mut state,
            "set_layer",
            json!({ "node": a.0, "set": { "x": 5 } })
        )
        .ok
    );
    must(&mut state, "move_layer", json!({ "node": b.0, "index": 0 }));
    assert_eq!(graphic(state.project()).nodes[0].id, b);
}

#[test]
fn every_row_of_every_kind_takes_what_it_offers() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    draw(&mut state, "star", [300.0, 100.0], [400.0, 200.0]);
    draw(&mut state, "arrow", [300.0, 300.0], [400.0, 400.0]);
    draw(&mut state, "text", [500.0, 500.0], [800.0, 600.0]);
    let ids: Vec<Id> = graphic(state.project())
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    must(&mut state, "select_nodes", json!({ "nodes": [ids[0].0] }));
    must(&mut state, "arrange_nodes", json!({ "how": "duplicate" }));
    must(&mut state, "arrange_nodes", json!({ "how": "group" }));
    let mut all: Vec<Id> = ids;
    all.push(state.selected_nodes()[0]);
    // Those that no tool draws.
    let clip = state.project().timeline.overlay[0].clips[0].id;
    for node in [
        json!({ "kind": { "type": "mark", "on": all[1].0, "shape": "circle" },
                "stroke": Outline::new(Rgba::WHITE, 4.0) }),
        json!({ "kind": { "type": "particles", "look": "snow", "count": 50 },
                "width": 200.0, "height": 200.0 }),
        json!({ "kind": { "type": "device", "model": "phone" }, "width": 300.0, "height": 400.0 }),
    ] {
        let node: Box<Node> = serde_json::from_value(node).unwrap();
        let made = Operation::AddNode {
            clip,
            parent: None,
            index: None,
            node,
        };
        all.push(state.apply(made).unwrap().created[0]);
    }
    for id in all {
        must(&mut state, "select_nodes", json!({ "nodes": [id.0] }));
        // Switches first: they bring rows of their own.
        for round in 0..2 {
            let rows = shown(&state).sections;
            for row in rows.into_iter().flat_map(|section| section.properties) {
                let values: Vec<Value> = match row.kind.as_str() {
                    "bool" => vec![json!(false), json!(true)],
                    "choice" => row.options.iter().map(|option| json!(option)).collect(),
                    "color" => vec![json!("#11223344 accent"), json!("#112233FF")],
                    "number" => vec![json!(row.min), json!(row.max), row.value.clone()],
                    _ => vec![json!("Words")],
                };
                for value in values {
                    let now = shown(&state).sections;
                    let mut now = now.iter().flat_map(|section| &section.properties);
                    if !now.any(|other| other.path == row.path) {
                        continue;
                    }
                    let set = json!({ "path": row.path, "value": value });
                    must(&mut state, "set_node", set);
                    let after = shown(&state).sections;
                    let mut after = after.iter().flat_map(|section| &section.properties);
                    let Some(after) = after.find(|other| other.path == row.path) else {
                        continue;
                    };
                    // Without its look a fill is gone, and the next one has its place.
                    let list = row.path.starts_with("fills.") || row.path.starts_with("strokes.");
                    let moves = list && (value == "none" || row.path.ends_with(".more"));
                    if round == 1 && row.kind != "color" && !moves {
                        let same = match (after.value.as_f64(), value.as_f64()) {
                            (Some(a), Some(b)) => (a - b).abs() < 0.11,
                            _ => after.value == value,
                        };
                        assert!(same, "{}: {} is not {value}", row.path, after.value);
                    }
                }
                let wrong = json!({ "path": row.path, "value": { "a": 1 } });
                assert!(!call(&mut state, "set_node", wrong).ok, "{}", row.path);
            }
        }
    }
}

#[test]
fn a_gradient_is_made_from_a_colour_and_animated_values_get_keys() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    let set = |state: &mut EditorState, path: &str, value: Value| {
        must(state, "set_node", json!({ "path": path, "value": value }));
    };
    set(&mut state, "fill.color", json!("#FF0000FF"));
    set(&mut state, "fill.kind", json!("linear"));
    set(&mut state, "fill.color2", json!("#0000FFFF"));
    set(&mut state, "fill.angle", json!(0.0));
    let Some(Paint::Linear { from, to, stops }) = &graphic(state.project()).nodes[0].fill else {
        panic!("a gradient");
    };
    assert_eq!((*from, *to), ([0.0, 0.5], [1.0, 0.5]));
    assert_eq!((stops[0].color.r, stops[1].color.b), (255, 255));

    must(&mut state, "toggle_node_key", json!({ "path": "opacity" }));
    must(&mut state, "seek", json!({ "time": "705600000" }));
    set(&mut state, "opacity", json!(0.25));
    let rows = shown(&state).sections;
    let mut rows = rows.iter().flat_map(|section| &section.properties);
    let row = rows.find(|row| row.path == "opacity").unwrap();
    assert!(row.key_here && row.value == json!(0.25));
    assert_eq!(graphic(state.project()).nodes[0].opacity, 1.0);
    must(&mut state, "toggle_node_key", json!({ "path": "opacity" }));
    assert!(
        !call(
            &mut state,
            "toggle_node_key",
            json!({ "path": "fill.kind" })
        )
        .ok
    );
}

#[test]
fn single_words_get_a_look_that_stays_when_the_text_changes() {
    let mut state = editor();
    draw(&mut state, "text", [100.0, 100.0], [900.0, 200.0]);
    let text = |state: &mut EditorState, words: &str| {
        let set = json!({ "path": "kind.content.text", "value": words });
        must(state, "set_node", set);
    };
    text(&mut state, "One big word");
    let look = |from: usize, to: usize, set: Value| json!({ "from": from, "to": to, "set": set });
    must(
        &mut state,
        "style_words",
        look(4, 7, json!({ "weight": 800, "color": "#FF0000FF" })),
    );
    must(
        &mut state,
        "style_words",
        look(6, 12, json!({ "italic": true })),
    );
    let spans = |state: &EditorState| {
        let NodeKind::Text { content, .. } = &graphic(state.project()).nodes[0].kind else {
            panic!("a text");
        };
        let spans = content.spans.iter();
        spans
            .map(|s| (s.from, s.to, s.weight, s.italic))
            .collect::<Vec<_>>()
    };
    let both = [
        (4, 6, Some(800), None),
        (6, 7, Some(800), Some(true)),
        (7, 12, None, Some(true)),
    ];
    assert_eq!(spans(&state), both);
    text(&mut state, "The one big word");
    assert_eq!(spans(&state)[0].0, 8);
    let plain = json!({ "weight": null, "italic": null, "color": null });
    must(&mut state, "style_words", look(0, 99, plain));
    assert!(spans(&state).is_empty());
    assert!(
        !call(
            &mut state,
            "style_words",
            look(3, 3, json!({ "weight": 100 }))
        )
        .ok
    );
}

#[test]
fn motion_is_tried_added_and_dragged_in_time() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    let before = (state.project().clone(), state.revision());
    let tried = json!({ "preset": "pop", "slot": "in", "part": 0.5 });
    must(&mut state, "try_motion", tried);
    must(&mut state, "try_motion", json!({}));
    assert_eq!((state.project(), state.revision()), (&before.0, before.1));

    must(
        &mut state,
        "add_motion",
        json!({ "preset": "pop", "slot": "in" }),
    );
    must(
        &mut state,
        "add_motion",
        json!({ "preset": "fade", "slot": "out" }),
    );
    let bars = shown(&state).animations;
    let second = 705_600_000_i64;
    assert_eq!([bars[0].from, bars[0].to], [0, second / 2]);
    assert_eq!(
        [bars[1].from, bars[1].to],
        [5 * second - second / 2, 5 * second]
    );
    let set =
        |id: u64, from: i64, to: i64| json!({ "animation": id, "set": { "from": from, "to": to } });
    must(
        &mut state,
        "set_motion",
        set(bars[0].id, second, 3 * second),
    );
    must(
        &mut state,
        "set_motion",
        set(bars[1].id, 3 * second, 4 * second),
    );
    let bars = shown(&state).animations;
    assert_eq!([bars[0].from, bars[0].to], [second, 3 * second]);
    assert_eq!([bars[1].from, bars[1].to], [3 * second, 4 * second]);
    let ease = json!({ "ease": { "cubic": { "x1": 0.1, "y1": 0.2, "x2": 0.3, "y2": 1.4 } }, "strength": 2.0 });
    must(
        &mut state,
        "set_motion",
        json!({ "animation": bars[0].id, "set": ease }),
    );
    let bar = &shown(&state).animations[0];
    assert_eq!((bar.ease, bar.strength), (Some([0.1, 0.2, 0.3, 1.4]), 2.0));
    must(
        &mut state,
        "remove_motion",
        json!({ "animation": bars[0].id }),
    );
    assert_eq!(shown(&state).animations.len(), 1);
    assert!(
        !call(
            &mut state,
            "add_motion",
            json!({ "preset": "path", "slot": "in" })
        )
        .ok
    );
}

#[test]
fn a_text_clip_opens_as_a_graphic_and_another_selection_closes_it() {
    let mut state = editor();
    must(&mut state, "add_text", json!({ "text": "Title" }));
    let text = state.selection().primary().unwrap();
    must(&mut state, "open_graphic", json!({}));
    let NodeKind::Text { content, .. } = &graphic(state.project()).nodes[0].kind else {
        panic!("a text");
    };
    assert_eq!(content.text, "Title");
    let hit = must(
        &mut state,
        "pick_node",
        json!({ "x": 500, "y": 500, "enter": true }),
    )
    .data;
    assert_eq!(hit["type"], true);
    assert_eq!(shown(&state).words.unwrap().text, "Title");
    must(&mut state, "clear_selection", json!({}));
    must(&mut state, "select", json!({ "clips": [text.0] }));
    let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
    assert!(inspector.graphic.is_none());
}

#[test]
fn copies_go_to_another_graphic_and_a_look_to_another_shape() {
    let mut state = editor();
    draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    let red = json!({ "path": "fill.color", "value": "#FF0000FF" });
    must(&mut state, "set_node", red);
    for how in ["copy", "copy_style"] {
        must(&mut state, "arrange_nodes", json!({ "how": how }));
    }
    must(&mut state, "close_graphic", json!({}));
    must(&mut state, "clear_selection", json!({}));
    draw(&mut state, "ellipse", [500.0, 500.0], [600.0, 600.0]);
    must(&mut state, "arrange_nodes", json!({ "how": "paste_style" }));
    must(&mut state, "arrange_nodes", json!({ "how": "paste" }));
    assert_eq!(place(&state), [170.0, 170.0, 100.0, 100.0]);
    let clips = state
        .project()
        .timeline
        .overlay
        .iter()
        .flat_map(|t| &t.clips);
    let last = clips.max_by_key(|clip| clip.id).unwrap();
    let ClipKind::Graphic(second) = &last.kind else {
        panic!("a graphic");
    };
    assert_eq!(second.nodes.len(), 2);
    let red = |i: usize| match second.nodes[i].fill {
        Some(Paint::Solid { color }) => (color.r, color.g, color.b) == (255, 0, 0),
        _ => false,
    };
    assert!(red(0) && red(1));
}

/// The budget of a frame at 60 per second, of which the picture needs most.
#[test]
fn a_step_of_a_drag_among_two_hundred_nodes_is_quick() {
    let mut state = editor();
    draw(&mut state, "rectangle", [0.0, 0.0], [40.0, 40.0]);
    while graphic(state.project()).nodes.len() < 200 {
        must(&mut state, "select_nodes", json!({ "all": true }));
        must(&mut state, "arrange_nodes", json!({ "how": "duplicate" }));
    }
    must(&mut state, "pick_node", json!({ "x": 20, "y": 20 }));
    must(
        &mut state,
        "start_drag",
        json!({ "grip": "move", "x": 20, "y": 20 }),
    );
    let started = std::time::Instant::now();
    const STEPS: u32 = 20;
    for i in 0..STEPS {
        must(
            &mut state,
            "drag_to",
            json!({ "x": 20 + i, "y": 20 + i, "snap": 5 }),
        );
        shown(&state);
    }
    let step = started.elapsed() / STEPS;
    // Without optimizations it is many times slower than what is shipped.
    let most = if cfg!(debug_assertions) { 150 } else { 8 };
    println!("a step takes {step:?}");
    assert!(step.as_millis() < most, "{step:?}");
}

#[test]
fn a_click_on_the_picture_selects_the_topmost_clip_there() {
    let mut state = editor();
    let under = |state: &mut EditorState, x: f64, y: f64| {
        let hit = must(state, "select_under", json!({ "x": x, "y": y })).data;
        assert_eq!(
            state.selection().primary().map(|id| id.0),
            hit["clip"].as_u64()
        );
        hit["clip"].as_u64()
    };
    let add = json!({ "text": "Below it all", "start": 0 });
    let below = *must(&mut state, "add_text", add).created.last().unwrap();
    let add = json!({ "text": "Above it all", "start": 0 });
    let above = *must(&mut state, "add_text", add).created.last().unwrap();
    assert_eq!(under(&mut state, 500.0, 500.0), Some(above));
    assert_eq!(under(&mut state, 5.0, 5.0), None);

    // Turned by a quarter it is higher than wide.
    must(&mut state, "select", json!({ "clips": [above] }));
    let at = |state: &EditorState| {
        let shown: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
        shown.stage.unwrap().clip.unwrap()
    };
    let wide = at(&state).width;
    let turn = json!({ "path": "transform.rotation", "value": 90.0 });
    must(&mut state, "set_property", turn);
    let end = wide / 4.0;
    assert_eq!(under(&mut state, 500.0, 500.0 + end), Some(above));
    assert_eq!(under(&mut state, 500.0 + end, 500.0), Some(below));

    // A graphic covers the picture, but only what is drawn can be hit.
    must(&mut state, "clear_selection", json!({}));
    draw(&mut state, "rectangle", [100.0, 100.0], [200.0, 200.0]);
    must(&mut state, "close_graphic", json!({}));
    let shape = state.selection().primary().unwrap().0;
    assert_eq!(under(&mut state, 150.0, 150.0), Some(shape));
    assert_eq!(under(&mut state, 500.0, 500.0), Some(above));

    // At the end the player keeps the last picture: it can be clicked, and worked in where it is.
    let end = state.duration();
    state.seek(end).unwrap();
    assert_eq!(under(&mut state, 150.0, 150.0), Some(shape));
    must(&mut state, "open_graphic", json!({ "clip": shape }));
    assert_eq!(state.playhead(), end);
    must(&mut state, "close_graphic", json!({}));
    state.seek(Ticks::ZERO).unwrap();

    let track = |state: &EditorState, clip: u64| {
        let place = state.project().timeline.find_clip(Id(clip)).unwrap();
        place.track.0
    };
    let switch = json!({ "track": track(&state, above), "switch": "locked", "on": true });
    must(&mut state, "set_track_switch", switch);
    assert_eq!(under(&mut state, 500.0, 500.0), Some(below));
    let switch = json!({ "track": track(&state, below), "switch": "hidden", "on": true });
    must(&mut state, "set_track_switch", switch);
    assert_eq!(under(&mut state, 500.0, 500.0), None);
}
