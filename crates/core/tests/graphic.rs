//! Graphic clips: their operations, what the file reader refuses, and how they follow clip edits.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use reframe_core::graphic::{Fit, Graphic, Matte, MatteBy, Node, NodeKind, NodeProperty, Paint};
use reframe_core::keyframe::{Interpolation, KeyValue};
use reframe_core::project::{Id, ProjectError, TrackKind};
use reframe_core::property::PropertyPath;
use reframe_core::text::TextContent;
use reframe_core::{AssetFacts, Clip, ClipKind, OpError, Operation, Project, Rgba, Ticks, apply};
use serde_json::{Value, json};

fn rect(name: &str) -> Node {
    Node {
        name: name.into(),
        fill: Some(Paint::solid(Rgba::WHITE)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 4.0 }).at(10.0, 20.0, 300.0, 100.0)
    }
}

struct Scene {
    project: Project,
    clip: Id,
    /// A rectangle, a group with a text and a rectangle, from the bottom up.
    back: Id,
    group: Id,
    text: Id,
    bar: Id,
}

fn graphic(nodes: Vec<Node>) -> ClipKind {
    ClipKind::Graphic(Box::new(Graphic {
        nodes,
        ..Graphic::new(1080.0, 1920.0)
    }))
}

fn scene() -> Scene {
    let mut project = fixture().project;
    let track = add_track(&mut project, TrackKind::Overlay);
    let text = Node {
        name: "words".into(),
        ..Node::text(TextContent::new("Hello"))
    };
    let made = ok(
        &mut project,
        Operation::AddClip {
            track,
            kind: graphic(vec![
                rect("back"),
                Node::group(vec![text, rect("bar")]).at(0.0, 0.0, 400.0, 300.0),
            ]),
            start: secs(1),
            duration: secs(6),
            trim_in: Ticks::ZERO,
        },
    )
    .created;
    let [clip, back, group, text, bar] = made[..] else {
        panic!("{made:?}");
    };
    Scene {
        project,
        clip,
        back,
        group,
        text,
        bar,
    }
}

fn shown(project: &Project, clip: Id) -> Graphic {
    match &project.clip(clip).unwrap().kind {
        ClipKind::Graphic(graphic) => (**graphic).clone(),
        other => panic!("{other:?}"),
    }
}

fn path(node: Id, property: NodeProperty) -> PropertyPath {
    PropertyPath::Node { node, property }
}

fn key(clip: Id, node: Id, property: NodeProperty, at: i64, value: KeyValue) -> Operation {
    Operation::SetKeyframe {
        clip,
        path: path(node, property),
        time: secs(at),
        value,
        interpolation: Interpolation::Linear,
    }
}

fn changes(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

/// Applies, saves, reads and takes back; the project must come out the same each time.
fn round_trip(project: &mut Project, op: Operation) -> Vec<Id> {
    let before = project.to_json().unwrap();
    // The way an operation reaches the journal, the command line and an agent.
    let op: Operation = serde_json::from_str(&serde_json::to_string(&op).unwrap()).unwrap();
    let applied = ok(project, op);
    let after = project.to_json().unwrap();
    assert_eq!(&Project::from_json(&after).unwrap(), project);
    let redo = ok(project, applied.inverse).inverse;
    assert_eq!(project.to_json().unwrap(), before);
    ok(project, redo);
    assert_eq!(project.to_json().unwrap(), after);
    applied.created
}

#[test]
fn every_node_operation_is_saved_and_undone_exactly() {
    let mut s = scene();
    let clip = s.clip;
    let added = round_trip(
        &mut s.project,
        Operation::AddNode {
            clip,
            parent: Some(s.group),
            index: Some(0),
            node: Box::new(rect("under the words")),
        },
    );
    let names = |p: &Project| -> Vec<String> {
        let children = shown(p, clip).node(s.group).unwrap().children().to_vec();
        children.into_iter().map(|node| node.name).collect()
    };
    assert_eq!(names(&s.project), ["under the words", "words", "bar"]);

    round_trip(
        &mut s.project,
        Operation::MoveNode {
            clip,
            node: added[0],
            parent: None,
            index: Some(0),
        },
    );
    assert_eq!(names(&s.project), ["words", "bar"]);
    assert_eq!(shown(&s.project, clip).nodes[0].id, added[0]);

    round_trip(
        &mut s.project,
        Operation::UpdateNode {
            clip,
            node: s.text,
            changes: changes(json!({ "x": 50, "kind": { "content": { "text": "Bye" } } })),
        },
    );
    let graphic = shown(&s.project, clip);
    let text = graphic.node(s.text).unwrap();
    let NodeKind::Text { content, .. } = &text.kind else {
        panic!("{text:?}");
    };
    assert_eq!((text.x, content.text.as_str()), (50.0, "Bye"));
    assert_eq!(text.name, "words", "fields that are not named stay");

    round_trip(
        &mut s.project,
        Operation::SetGraphicSize {
            clip,
            width: 800.0,
            height: 600.0,
            fit: Some(Fit::Own),
        },
    );
    round_trip(
        &mut s.project,
        Operation::DeleteNode {
            clip,
            node: s.group,
        },
    );
    let graphic = shown(&s.project, clip);
    assert!(graphic.node(s.bar).is_none() && graphic.node(s.back).is_some());
}

#[test]
fn a_change_replaces_what_has_another_type_and_null_is_the_default() {
    let mut s = scene();
    let (clip, node) = (s.clip, s.back);
    let mut update = |value: Value| {
        round_trip(
            &mut s.project,
            Operation::UpdateNode {
                clip,
                node,
                changes: changes(value),
            },
        );
        shown(&s.project, clip).node(node).unwrap().clone()
    };
    let stops = json!([{"at": 0, "color": "#FF0000"}, {"at": 1, "color": "#0000FF"}]);
    let fill = json!({"type": "linear", "from": [0, 0], "to": [1, 0], "stops": stops});
    let stroke = json!({"paint": {"type": "solid", "color": "#00FF00"}, "width": 3});
    let node = update(json!({ "fill": fill, "stroke": stroke }));
    assert!(matches!(node.fill, Some(Paint::Linear { .. })));
    let node = update(
        json!({ "fill": {"type": "solid", "color": "#123456"}, "stroke": {"trim_end": 0.5} }),
    );
    assert!(matches!(node.fill, Some(Paint::Solid { .. })));
    let stroke = node.stroke.unwrap();
    assert_eq!((stroke.width, stroke.trim_end), (3.0, 0.5));
    let node = update(json!({ "stroke": null, "name": null, "kind": {"type": "ellipse"} }));
    assert_eq!((node.stroke, node.name.as_str()), (None, ""));
    assert_eq!(node.kind, NodeKind::Ellipse {});
}

#[test]
fn operations_that_make_no_sense_change_nothing() {
    let mut s = scene();
    let (clip, gone) = (s.clip, Id(9999));
    let update = |node, value| Operation::UpdateNode {
        clip,
        node,
        changes: changes(value),
    };
    let relocate = |node, parent| Operation::MoveNode {
        clip,
        node,
        parent,
        index: None,
    };
    let add = |clip, parent, node| Operation::AddNode {
        clip,
        parent,
        index: None,
        node: Box::new(node),
    };
    let twice = |name| Node {
        id: Id(1),
        ..rect(name)
    };
    let media = s.project.timeline.main.clips[0].id;
    for (op, expected) in [
        (add(media, None, rect("x")), "is not a graphic"),
        (relocate(gone, None), "the graphic has no node 9999"),
        (relocate(s.group, Some(s.group)), "the graphic has no node"),
        (relocate(s.back, Some(s.bar)), "is not a group"),
        (add(clip, Some(gone), rect("x")), "the graphic has no node"),
        (
            add(clip, None, Node::group(vec![twice("a"), twice("b")])),
            "one is used twice",
        ),
        (update(s.back, json!({ "id": 5 })), "a node keeps its id"),
        (update(s.back, json!({ "colour": 5 })), "unknown field"),
        (update(s.back, json!({ "opacity": 5 })), "node.opacity"),
        (update(s.back, json!({ "width": null })), "node.size"),
        (
            update(s.group, json!({ "kind": {"children": []} })),
            "one by one",
        ),
        (
            update(s.group, json!({ "kind": {"type": "ellipse"} })),
            "a group with children",
        ),
        (
            update(
                s.text,
                json!({ "fill": {"type": "solid", "color": "#FFFFFF"} }),
            ),
            "node.fill",
        ),
        (
            key(clip, s.back, NodeProperty::TextColor, 0, Rgba::WHITE.into()),
            "does not apply",
        ),
        (
            key(clip, s.back, NodeProperty::Position, 0, 1.0.into()),
            "wrong kind",
        ),
    ] {
        let error = fails(&mut s.project, op.clone()).to_string();
        assert!(error.contains(expected), "{op:?}: {error}");
    }
}

#[test]
fn a_deleted_node_takes_its_keyframes_and_mattes_along() {
    let mut s = scene();
    let clip = s.clip;
    let keys = [
        key(clip, s.bar, NodeProperty::Opacity, 1, 0.5.into()),
        key(clip, s.back, NodeProperty::Opacity, 1, 0.5.into()),
        key(clip, s.back, NodeProperty::FillColor, 1, Rgba::BLACK.into()),
        Operation::UpdateNode {
            clip,
            node: s.back,
            changes: changes(json!({ "matte": { "node": s.group } })),
        },
    ];
    for op in keys {
        round_trip(&mut s.project, op);
    }
    let mattes = |p: &Project| shown(p, clip).node(s.back).unwrap().matte;
    assert!(mattes(&s.project).is_some());
    round_trip(
        &mut s.project,
        Operation::DeleteNode {
            clip,
            node: s.group,
        },
    );
    assert_eq!(mattes(&s.project), None);
    let left: Vec<_> = s.project.clip(clip).unwrap().keyframes.keys().collect();
    assert_eq!(left.len(), 2, "{left:?}");

    let gradient = json!({ "type": "radial", "center": [0.5, 0.5], "radius": 0.5,
        "stops": [{"at": 0, "color": "#FFFFFF"}, {"at": 1, "color": "#000000"}] });
    round_trip(
        &mut s.project,
        Operation::UpdateNode {
            clip,
            node: s.back,
            changes: changes(json!({ "fill": gradient })),
        },
    );
    let left: Vec<_> = s.project.clip(clip).unwrap().keyframes.keys().collect();
    assert_eq!(left, [&path(s.back, NodeProperty::Opacity)]);
}

#[test]
fn split_trim_and_duplicate_keep_the_picture_of_every_moment() {
    let mut s = scene();
    let clip = s.clip;
    let point = |x, y| KeyValue::Point { point: [x, y] };
    let position = NodeProperty::Position;
    for (at, value) in [(0, point(0.0, 0.0)), (6, point(600.0, 60.0))] {
        round_trip(&mut s.project, key(clip, s.bar, position, at, value));
    }
    ok(
        &mut s.project,
        Operation::UpdateNode {
            clip,
            node: s.text,
            changes: changes(json!({ "matte": { "node": s.bar, "by": "brightness" } })),
        },
    );
    // Where the bar is at a second of the timeline, in whichever clip plays then.
    let bar_at = |p: &Project, second: i64| -> KeyValue {
        let clips = &p.timeline.overlay[0].clips;
        let t = secs(second);
        let playing = |c: &&Clip| c.start <= t && t < c.end().unwrap();
        let clip = clips.iter().find(playing).unwrap();
        let ClipKind::Graphic(graphic) = &clip.kind else {
            panic!("{clip:?}");
        };
        let children = graphic.nodes[1].children();
        let matte = children[0].matte.unwrap();
        assert_eq!(
            (matte.node, matte.by),
            (children[1].id, MatteBy::Brightness)
        );
        let path = path(children[1].id, position);
        clip.key_value_at(&path, Ticks(t.0 - clip.start.0)).unwrap()
    };
    let expected = [2, 3, 4, 5].map(|second| bar_at(&s.project, second));
    assert_eq!(expected[0], point(100.0, 10.0));
    round_trip(&mut s.project, Operation::SplitClip { clip, at: secs(4) });
    round_trip(
        &mut s.project,
        Operation::TrimClip {
            clip,
            edge: reframe_core::op::Edge::Head,
            delta: secs(1),
            ripple: false,
        },
    );
    assert_eq!([2, 3, 4, 5].map(|t| bar_at(&s.project, t)), expected);

    let copy = round_trip(
        &mut s.project,
        Operation::DuplicateClip {
            clip,
            track: None,
            start: Some(secs(20)),
        },
    );
    assert_eq!(copy.len(), 5, "the clip and its four nodes get ids");
    assert_eq!(bar_at(&s.project, 20), expected[0]);
}

#[test]
fn text_and_stickers_become_graphics() {
    let mut f = fixture();
    let track = add_track(&mut f.project, TrackKind::Overlay);
    let color = KeyValue::from(Rgba::GREEN);
    let made = |p: &mut Project, op| ok(p, op).created[0];
    let text = made(
        &mut f.project,
        Operation::AddText {
            track,
            content: TextContent::new("Title"),
            start: secs(0),
            duration: secs(2),
        },
    );
    ok(
        &mut f.project,
        Operation::SetKeyframe {
            clip: text,
            path: PropertyPath::TextColor,
            time: secs(1),
            value: color,
            interpolation: Interpolation::Hold,
        },
    );
    let node = round_trip(&mut f.project, Operation::ConvertToGraphic { clip: text })[0];
    let graphic = shown(&f.project, text);
    assert_eq!((graphic.width, graphic.height), (1080.0, 1920.0));
    assert_eq!((graphic.nodes[0].x, graphic.nodes[0].y), (540.0, 960.0));
    let clip = f.project.clip(text).unwrap();
    let path = path(node, NodeProperty::TextColor);
    assert_eq!(clip.key_value_at(&path, secs(1)), Some(color));

    let sticker = made(
        &mut f.project,
        Operation::AddSticker {
            track,
            asset: f.image,
            start: secs(5),
            duration: secs(2),
        },
    );
    let convert = Operation::ConvertToGraphic { clip: sticker };
    let error = fails(&mut f.project, convert.clone()).to_string();
    assert!(error.contains("size of the picture"), "{error}");
    let image = f.image;
    let asset = f.project.assets.iter_mut().find(|a| a.id == image).unwrap();
    asset.facts = Some(AssetFacts {
        width: 640,
        height: 480,
        ..AssetFacts::default()
    });
    round_trip(&mut f.project, convert);
    let graphic = shown(&f.project, sticker);
    assert_eq!((graphic.fit, graphic.width), (Fit::Own, 640.0));
    assert_eq!(graphic.assets(), [image]);
    let remove = Operation::RemoveAsset { asset: image };
    let error = fails(&mut f.project, remove);
    assert!(matches!(
        error,
        OpError::Project(ProjectError::MissingAsset { .. })
    ));
    let media = f.a;
    fails(&mut f.project, Operation::ConvertToGraphic { clip: media });
}

#[test]
fn a_template_brings_its_graphics_and_their_pictures() {
    let mut s = scene();
    let asset = s.project.assets.iter().find(|a| a.path.ends_with(".png"));
    let asset = asset.unwrap().id;
    let picture = Node::new(NodeKind::Image {
        asset,
        fit: Default::default(),
        corner_radius: 0.0,
    });
    ok(
        &mut s.project,
        Operation::AddNode {
            clip: s.clip,
            parent: None,
            index: None,
            node: Box::new(picture.at(0.0, 0.0, 10.0, 10.0)),
        },
    );
    let template = reframe_core::template::Template {
        name: "t".into(),
        project: s.project,
        slots: Vec::new(),
    };
    let mut target = Project::untitled();
    import(&mut target, reframe_core::AssetKind::Video, "media/own.mp4");
    ok(
        &mut target,
        Operation::ApplyTemplate {
            template: Box::new(template),
            fills: Default::default(),
        },
    );
    let clip = target.timeline.overlay[0].clips[0].id;
    let used = shown(&target, clip).assets()[0];
    assert!(target.asset(used).unwrap().path.ends_with(".png"));
}

#[test]
fn hostile_graphics_are_refused() {
    let s = scene();
    let file: Value = serde_json::from_str(&s.project.to_json().unwrap()).unwrap();
    let place = "/timeline/overlay/0/clips/0/kind";
    let with = |change: &dyn Fn(&mut Value)| {
        let mut file = file.clone();
        change(file.pointer_mut(place).unwrap());
        file["next_id"] = json!(1_000_000);
        Project::from_json(&file.to_string())
    };
    assert!(with(&|_| {}).is_ok());
    let next = std::cell::Cell::new(100_000);
    let node = |kind: Value| {
        next.set(next.get() + 1);
        json!({ "id": next.get(), "kind": kind, "width": 10, "height": 10 })
    };
    let nested = |depth: usize| {
        (1..depth).fold(node(json!({ "type": "ellipse" })), |child, _| {
            node(json!({ "type": "group", "children": [child] }))
        })
    };
    let nodes = |list: Vec<Value>| with(&|kind| kind["nodes"] = json!(list.clone()));
    let path = |data: String| node(json!({ "type": "path", "data": data }));
    let ellipse = || node(json!({ "type": "ellipse" }));
    let with_field = |name: &str, value: Value| {
        let mut node = ellipse();
        node[name] = value;
        node
    };

    assert!(nodes(vec![nested(16)]).is_ok());
    assert!(nodes(vec![nested(17)]).is_err());
    // Written as text: building the tree would need as much stack as reading it must not.
    let open = r#"{"id":100000,"kind":{"type":"group","children":["#;
    let marked = {
        let mut file = file.clone();
        file.pointer_mut(place).unwrap()["nodes"] = json!("HERE");
        file.to_string()
    };
    let deep = format!("[{}{}]", open.repeat(5_000), "]}}".repeat(5_000));
    assert!(Project::from_json(&marked.replace("\"HERE\"", &deep)).is_err());
    assert!(nodes((0..2_000).map(|_| ellipse()).collect()).is_ok());
    assert!(nodes((0..2_001).map(|_| ellipse()).collect()).is_err());

    let long = |bytes: usize| format!("M0 0{}", "L1 1".repeat((bytes - 4) / 4));
    assert!(nodes(vec![path(long(12_000))]).is_ok());
    assert!(nodes(vec![path(long(17_000))]).is_err(), "segments");
    assert!(nodes((0..100).map(|_| path(long(12_000))).collect()).is_err());
    for data in ["", "javascript:alert(1)", "M0 0 L1e999 0", "M0 0 L"] {
        assert!(nodes(vec![path(data.into())]).is_err(), "{data:?}");
    }

    let stops: Vec<_> = (0..17)
        .map(|i| json!({ "at": f64::from(i) / 16.0, "color": "#FFFFFF" }))
        .collect();
    let gradient =
        |stops: &[Value]| json!({ "type": "linear", "from": [0, 0], "to": [1, 1], "stops": stops });
    assert!(nodes(vec![with_field("fill", gradient(&stops[..16]))]).is_ok());
    assert!(nodes(vec![with_field("fill", gradient(&stops))]).is_err());
    assert!(nodes(vec![with_field("fill", gradient(&stops[..1]))]).is_err());

    for (name, value) in [
        ("id", json!(0)),
        ("id", json!(s.back.0 + 2_000_000)),
        ("id", json!(s.clip.0)),
        ("x", json!(1e300)),
        ("width", json!(-1)),
        ("rotation", json!(1e9)),
        ("blur", json!(1e6)),
        ("onclick", json!("x")),
        ("matte", json!({ "node": 77 })),
        (
            "stroke",
            json!({ "width": 1, "dash": [0, 0], "paint": {"type": "solid", "color": "#FFFFFF"} }),
        ),
    ] {
        let result = nodes(vec![with_field(name, value.clone())]);
        assert!(result.is_err(), "{name}: {value}");
    }
    assert!(with(&|kind| kind["width"] = json!(0)).is_err());
    assert!(with(&|kind| kind["html"] = json!("<b>")).is_err());

    // Two nodes that cut each other would never end.
    let (mut a, mut b) = (ellipse(), ellipse());
    a["matte"] = json!({ "node": b["id"] });
    assert!(nodes(vec![a.clone(), b.clone()]).is_ok());
    b["matte"] = json!({ "node": a["id"] });
    assert!(nodes(vec![a, b]).is_err());

    // Pictures only, and only ones that are in the project.
    for asset in [json!(9_999), file["assets"][0]["id"].clone()] {
        let kind = json!({ "type": "image", "asset": asset });
        assert!(nodes(vec![node(kind)]).is_err());
    }
}

#[test]
fn a_matte_in_a_new_group_points_at_the_new_node() {
    let mut s = scene();
    let shape = Node {
        id: Id(1),
        ..rect("shape")
    };
    let cut = Node {
        id: Id(2),
        matte: Some(Matte {
            node: Id(1),
            by: MatteBy::Alpha,
            invert: true,
        }),
        ..rect("cut")
    };
    let made = round_trip(
        &mut s.project,
        Operation::AddNode {
            clip: s.clip,
            parent: None,
            index: None,
            node: Box::new(Node::group(vec![shape, cut]).at(0.0, 0.0, 9.0, 9.0)),
        },
    );
    let graphic = shown(&s.project, s.clip);
    let cut = graphic.node(made[2]).unwrap();
    assert_eq!(cut.matte.unwrap().node, made[1]);
}

/// The budget of the roadmap is 5 ms for one operation; `cargo test --release -- --ignored`.
#[test]
#[ignore = "measures time: run it alone, optimized"]
fn an_operation_on_500_nodes_stays_within_the_budget() {
    let mut project = Project::untitled();
    let track = add_track(&mut project, TrackKind::Overlay);
    let path = "M0 0 C10 20 30 40 50 60 S70 80 90 100 L5 5 Z";
    let nodes = (0..500).map(|i| {
        let kind = NodeKind::Path {
            data: path.into(),
            view: None,
            rule: Default::default(),
        };
        Node {
            fill: Some(Paint::solid(Rgba::WHITE)),
            name: format!("dot {i}"),
            ..Node::new(kind).at(f64::from(i), 0.0, 90.0, 100.0)
        }
    });
    let made = ok(
        &mut project,
        Operation::AddClip {
            track,
            kind: graphic(nodes.collect()),
            start: secs(0),
            duration: secs(5),
            trim_in: Ticks::ZERO,
        },
    )
    .created;
    let mut times: Vec<_> = (0..101)
        .map(|i| {
            let op = Operation::UpdateNode {
                clip: made[0],
                node: made[250],
                changes: changes(json!({ "x": i })),
            };
            let start = std::time::Instant::now();
            apply(&mut project, op).unwrap();
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("median {:?}, slowest {:?}", times[50], times[100]);
    assert!(times[50].as_micros() < 5_000, "{:?}", times[50]);
}

#[test]
fn motion_blur_is_a_part_of_one_frame() {
    let mut s = scene();
    let clip = s.clip;
    round_trip(
        &mut s.project,
        Operation::SetMotionBlur { clip, shutter: 0.5 },
    );
    assert_eq!(s.project.clip(clip).unwrap().motion_blur, 0.5);
    for shutter in [-0.1, 1.1, f64::NAN] {
        fails(&mut s.project, Operation::SetMotionBlur { clip, shutter });
    }
}
