#![allow(clippy::unwrap_used, clippy::panic)]
//! Lottie files as graphics: where things are at which moment, and what hostile files get.

use std::io::Write as _;

use proptest::prelude::*;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::{Graphic, MatteBy, Node, NodeKind, NodeProperty as P, Paint};
use reframe_core::keyframe::{Interpolation, KeyValue};
use reframe_core::{Canvas, ClipKind, FrameRate, Id, Operation, Project, Ticks, TrackKind};
use reframe_vector::{Imported, VectorError, lottie};
use serde_json::{Value, json};

fn file(layers: Value) -> Value {
    json!({ "v": "5.7.0", "fr": 60, "ip": 0, "op": 120, "w": 200, "h": 100, "layers": layers })
}

fn read(file: &Value) -> Imported {
    lottie::read(file.to_string().as_bytes()).unwrap_or_else(|error| panic!("{error}"))
}

/// A shape layer named `name` with a square of 20 about its origin.
fn square(name: &str, transform: Value) -> Value {
    json!({ "ty": 4, "nm": name, "ip": 0, "op": 120, "st": 0, "ks": transform, "shapes": [
        { "ty": "rc", "nm": "box", "p": { "k": [0, 0] }, "s": { "k": [20, 20] }, "r": { "k": 0 } },
        { "ty": "fl", "c": { "k": [1, 0, 0, 1] }, "o": { "k": 100 } }] })
}

fn all(graphic: &Graphic) -> Vec<&Node> {
    let mut nodes = Vec::new();
    graphic.visit(&mut |node| nodes.push(node));
    nodes
}

fn named<'a>(made: &'a Imported, name: &str) -> &'a Node {
    let mut nodes = all(&made.graphic).into_iter();
    nodes
        .find(|node| node.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

const SECOND: f64 = 705_600_000.0;

fn at(made: &Imported, node: &Node, property: P, seconds: f64) -> Option<KeyValue> {
    let mut tracks = made.keyframes.iter();
    let track = tracks.find(|(id, of, _)| *id == node.id && *of == property);
    track?.2.sample(Ticks((seconds * SECOND).round() as i64))
}

fn number(made: &Imported, node: &Node, property: P, seconds: f64, still: f64) -> f64 {
    match at(made, node, property, seconds) {
        Some(KeyValue::Number(value)) => value,
        None => still,
        other => panic!("{other:?}"),
    }
}

/// The map from inside of `node` to its parent, as the core lays it out.
fn local(made: &Imported, node: &Node, seconds: f64) -> Affine {
    let number = |property, still| number(made, node, property, seconds, still);
    let [x, y] = match at(made, node, P::Position, seconds) {
        Some(KeyValue::Point { point }) => point,
        _ => [node.x, node.y],
    };
    let width = number(P::Width, node.width.unwrap());
    let height = number(P::Height, node.height.unwrap());
    let turn = Affine::rotate(number(P::Rotation, node.rotation)).after(Affine::scale(
        number(P::ScaleX, node.scale_x),
        number(P::ScaleY, node.scale_y),
    ));
    let pivot = [node.pivot_x * width, node.pivot_y * height];
    Affine::translate(x, y).after(turn.about(pivot))
}

/// Where the middle of the node `name` is on the picture, and how visible it is.
fn middle(made: &Imported, name: &str, seconds: f64) -> ([f64; 2], f64) {
    fn way<'a>(nodes: &'a [Node], name: &str, found: &mut Vec<&'a Node>) -> bool {
        nodes.iter().any(|node| {
            found.push(node);
            let here = node.name == name && node.children().is_empty();
            let inside = here || way(node.children(), name, found);
            if !inside {
                found.pop();
            }
            inside
        })
    }
    let mut found = Vec::new();
    assert!(way(&made.graphic.nodes, name, &mut found), "no {name}");
    let last = found.last().unwrap();
    let size = [last.width.unwrap() / 2.0, last.height.unwrap() / 2.0];
    let map = found.iter().rev().fold(Affine::IDENTITY, |map, node| {
        local(made, node, seconds).after(map)
    });
    let seen = found
        .iter()
        .map(|node| number(made, node, P::Opacity, seconds, node.opacity));
    (map.apply(size), seen.product())
}

fn near(made: &Imported, name: &str, seconds: f64, [x, y]: [f64; 2]) {
    let ([a, b], _) = middle(made, name, seconds);
    assert!(
        (a - x).abs() < 0.01 && (b - y).abs() < 0.01,
        "{name} at {seconds}: {a}, {b}, not {x}, {y}"
    );
}

/// The core takes it, with its keyframes.
fn accepted(made: &Imported) {
    let canvas = Canvas::new(200, 100, FrameRate::FPS_60);
    let mut project = Project::new("Test", canvas).unwrap();
    let track = Operation::AddTrack {
        kind: TrackKind::Overlay,
        index: None,
    };
    let track = reframe_core::apply(&mut project, track).unwrap().created[0];
    let clip = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(made.graphic.clone())),
        start: Ticks::ZERO,
        duration: made.duration.unwrap(),
        trim_in: Ticks::ZERO,
    };
    let created = reframe_core::apply(&mut project, clip).unwrap().created;
    let clip = created
        .iter()
        .find_map(|id| project.timeline.clip(*id))
        .unwrap();
    let ClipKind::Graphic(placed) = &clip.kind else {
        panic!("no graphic")
    };
    let ids = |graphic: &Graphic| all(graphic).iter().map(|node| node.id).collect::<Vec<Id>>();
    let (clip, before, after) = (clip.id, ids(&made.graphic), ids(placed));
    let mut keys = Vec::new();
    for (node, property, track) in &made.keyframes {
        let place = before.iter().position(|id| id == node).unwrap();
        keys.extend(track.keys().iter().map(|key| {
            Operation::SetKeyframe {
                clip,
                path: format!("node.{}.{property}", after[place].0)
                    .parse()
                    .unwrap(),
                time: key.time,
                value: key.value,
                interpolation: key.interpolation,
            }
        }));
    }
    if !keys.is_empty() {
        reframe_core::apply(&mut project, Operation::Batch { ops: keys }).unwrap();
    }
    project.validate().unwrap();
}

#[test]
fn layers_move_as_in_the_file() {
    let ease = json!({ "x": [0.5], "y": [0.5] });
    let slide = json!({ "a": 1, "k": [
        { "t": 0, "s": [20, 50], "o": ease, "i": ease }, { "t": 60, "s": [120, 50] }] });
    let made = read(&file(json!([
        square("slides", json!({ "p": slide })),
        square(
            "turns",
            json!({ "a": { "k": [10, 0] }, "p": { "k": [100, 50] }, "r": { "k": 90 },
            "s": { "k": [200, 200] } })
        ),
    ])));
    assert_eq!(made.duration, Some(Ticks(2 * 705_600_000)));
    accepted(&made);
    let first = named(&made, "slides");
    assert_eq!(first.children().len(), 1);
    // Names of layers; the middle of the square is where the layer is.
    let boxes = |seconds| {
        let only = Imported {
            graphic: Graphic {
                nodes: vec![first.clone()],
                ..made.graphic.clone()
            },
            ..made.clone()
        };
        near(
            &only,
            "box",
            seconds,
            [20.0 + 100.0 * seconds.min(1.0), 50.0],
        );
    };
    boxes(0.0);
    boxes(0.25);
    boxes(1.5);
    // Ten to the left of the anchor, twice as large, turned: twenty above it.
    let turned = named(&made, "turns").clone();
    let only = Imported {
        graphic: Graphic {
            nodes: vec![turned],
            ..made.graphic.clone()
        },
        ..made.clone()
    };
    near(&only, "box", 0.0, [100.0, 30.0]);
}

#[test]
fn a_child_goes_with_its_parent_and_an_anchor_may_move() {
    let turn = json!({ "a": 1, "k": [{ "t": 0, "s": [0] }, { "t": 60, "s": [90] }] });
    let mut child = square("child", json!({ "p": { "k": [30, 0] } }));
    child["parent"] = json!(7);
    let parent = json!({ "ty": 3, "ind": 7, "nm": "arm", "ip": 0, "op": 120, "ks": {
        "p": { "k": [100, 50] }, "r": turn } });
    let made = read(&file(json!([child, parent])));
    accepted(&made);
    near(&made, "box", 0.0, [130.0, 50.0]);
    near(&made, "box", 1.0, [100.0, 80.0]);

    let anchor = json!({ "a": 1, "k": [{ "t": 0, "s": [0, 0] }, { "t": 60, "s": [10, 0] }] });
    let made = read(&file(json!([square(
        "x",
        json!({ "a": anchor, "p": { "k": [100, 50] },
        "r": { "k": 90 }, "s": { "k": [300, 300] } })
    )])));
    accepted(&made);
    near(&made, "box", 0.0, [100.0, 50.0]);
    near(&made, "box", 0.5, [100.0, 35.0]);
    near(&made, "box", 1.0, [100.0, 20.0]);
}

#[test]
fn a_curved_way_and_an_ease_for_each_axis_are_right_at_every_frame() {
    // A quarter of a circle, nearly: from the left to the top.
    let bend = json!({ "a": 1, "k": [
        { "t": 0, "s": [50, 50], "to": [0, -27.614], "ti": [-27.614, 0] }, { "t": 60, "s": [100, 0] }] });
    let made = read(&file(json!([square("x", json!({ "p": bend }))])));
    accepted(&made);
    let ([x, y], _) = middle(&made, "box", 0.5);
    let far = (100.0 - x).hypot(50.0 - y);
    assert!((far - 50.0).abs() < 0.1, "{x}, {y}");
    assert!((x - 64.64).abs() < 0.2, "even along the way: {x}");

    let axes = json!({ "a": 1, "k": [{ "t": 0, "s": [0, 0], "o": { "x": [1, 0], "y": [0, 0] },
        "i": { "x": [1, 1], "y": [0, 1] } }, { "t": 60, "s": [100, 100] }] });
    let made = read(&file(json!([square("x", json!({ "p": axes }))])));
    let ([x, y], _) = middle(&made, "box", 0.5);
    assert!(x < 15.0 && (y - 50.0).abs() < 0.5, "{x}, {y}");
}

#[test]
fn times_are_exact_for_film_rates_and_inside_of_compositions() {
    let mut film = file(json!([square(
        "x",
        json!({ "p": { "a": 1, "k": [
        { "t": 0, "s": [0, 0], "h": 1 }, { "t": 1000, "s": [9, 0] }] } })
    )]));
    (film["fr"], film["op"]) = (json!(29.97), json!(30_000));
    let made = read(&film);
    // 30,000 frames of 1001/30000 s.
    assert_eq!(made.duration, Some(Ticks(1_001 * 705_600_000)));
    let keys = made
        .keyframes
        .iter()
        .find(|(_, of, _)| *of == P::Position)
        .unwrap()
        .2
        .keys()
        .to_vec();
    assert_eq!(keys[1].time, Ticks(1_000 * 23_543_520));
    assert_eq!(keys[0].interpolation, Interpolation::Hold);

    // Begins at frame 30 and runs half as fast: its frame 30 is at 90.
    let slide = json!({ "a": 1, "k": [{ "t": 0, "s": [0, 50] }, { "t": 30, "s": [60, 50] }] });
    let mut outer = file(
        json!([{ "ty": 0, "refId": "in", "nm": "scene", "ip": 30, "op": 90,
        "st": 30, "sr": 2, "w": 200, "h": 100, "ks": { "p": { "k": [10, 0] } } }]),
    );
    outer["assets"] = json!([{ "id": "in", "layers": [square("x", json!({ "p": slide }))] }]);
    let made = read(&outer);
    accepted(&made);
    near(&made, "box", 0.5, [10.0, 50.0]);
    near(&made, "box", 1.0, [40.0, 50.0]);
    let seen = |seconds| middle(&made, "box", seconds).1;
    assert_eq!(
        (seen(0.49), seen(0.5), seen(1.49), seen(1.5)),
        (0.0, 1.0, 1.0, 0.0)
    );
}

#[test]
fn a_layer_is_cut_by_the_one_above() {
    let mut above = square("cutter", json!({ "p": { "k": [50, 50] } }));
    above["td"] = json!(1);
    let mut below = square("shown", json!({ "p": { "k": [50, 50] } }));
    below["tt"] = json!(4);
    let made = read(&file(json!([above, below, square("free", json!({}))])));
    accepted(&made);
    let matte = named(&made, "shown").matte.unwrap();
    assert_eq!(matte.node, named(&made, "cutter").id);
    assert!(matte.by == MatteBy::Brightness && matte.invert);
    // What is first in the file is on top.
    let names: Vec<_> = made.graphic.nodes[0]
        .children()
        .iter()
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(names, ["free", "shown", "cutter"]);
}

#[test]
fn lines_gradients_and_holes() {
    let shapes = json!([
        { "ty": "gr", "nm": "ring", "it": [
            { "ty": "el", "p": { "k": [50, 50] }, "s": { "k": [80, 80] } },
            { "ty": "el", "p": { "k": [50, 50] }, "s": { "k": [40, 40] } },
            { "ty": "gf", "t": 1, "r": 2, "s": { "k": [10, 50] }, "e": { "k": [90, 50] }, "o": { "k": 50 },
              "g": { "p": 2, "k": { "k": [0, 1, 0, 0, 1, 0, 0, 1] } } },
            { "ty": "tr", "p": { "k": [0, 0] }, "a": { "k": [0, 0] }, "s": { "k": [100, 100] }, "r": { "k": 0 }, "o": { "k": 100 } }] },
        { "ty": "sh", "nm": "way", "ks": { "k": { "c": false, "v": [[0, 0], [100, 0]], "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]] } } },
        { "ty": "st", "c": { "k": [0, 0, 1, 1] }, "o": { "k": 100 }, "w": { "k": 4 }, "lc": 2, "lj": 2,
          "d": [{ "n": "d", "v": { "k": 6 } }, { "n": "g", "v": { "k": 3 } }] },
        { "ty": "tm", "s": { "k": 0 }, "e": { "a": 1, "k": [{ "t": 0, "s": [0] }, { "t": 60, "s": [100] }] }, "o": { "k": 90 } }
    ]);
    let made = read(&file(
        json!([{ "ty": 4, "nm": "x", "ip": 0, "op": 120, "ks": {}, "shapes": shapes }]),
    ));
    accepted(&made);
    let ring = named(&made, "ring");
    assert_eq!((ring.x, ring.y, ring.width), (10.0, 10.0, Some(80.0)));
    assert!(
        matches!(&ring.kind, NodeKind::Path { data, rule: reframe_core::graphic::FillRule::EvenOdd, .. }
        if data.matches('M').count() == 2)
    );
    let Some(Paint::Linear { from, to, stops }) = &ring.fill else {
        panic!("{:?}", ring.fill)
    };
    assert_eq!((*from, *to), ([0.0, 0.5], [1.0, 0.5]));
    assert_eq!(
        (stops[0].color.r, stops[0].color.a, stops[1].color.b),
        (255, 128, 255)
    );
    let way = named(&made, "way");
    let line = way.stroke.as_ref().unwrap();
    assert_eq!(
        (line.width, &line.dash[..], line.trim_offset),
        (4.0, &[6.0, 3.0][..], 0.25)
    );
    assert_eq!(number(&made, way, P::TrimEnd, 0.5, 9.0), 0.5);
}

#[test]
fn what_cannot_be_shown_is_said() {
    let mut layer = square(
        "x",
        json!({ "p": { "k": [5, 5], "x": "var $bm_rt = steal();" } }),
    );
    layer["ef"] = json!([{ "ty": 5 }]);
    let picture = json!({ "ty": 2, "refId": "p", "ip": 0, "op": 120, "ks": {} });
    let mut file = file(json!([layer, picture, { "ty": 13 }]));
    file["assets"] =
        json!([{ "id": "p", "u": "https://example.com/", "p": "a.png", "w": 9, "h": 9 }]);
    let made = read(&file);
    let notes = made.notes.join(" ");
    for word in ["Expressions", "Effects", "not in the file", "camera"] {
        assert!(notes.contains(word), "{word}: {notes}");
    }
    assert!(made.pictures.is_empty() && !notes.contains("example.com"));
}

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn an_archive_brings_its_pictures_and_cannot_grow() {
    let mut inside = file(json!([{ "ty": 2, "refId": "p", "ip": 0, "op": 120, "ks": {} }]));
    inside["assets"] = json!([{ "id": "p", "u": "/images/", "p": "a.png", "w": 9, "h": 9 }]);
    let inside = inside.to_string();
    let picture = b"\x89PNG\r\n\x1a\n....";
    let made = lottie::read(&archive(&[
        ("animations/a.json", inside.as_bytes()),
        ("images/a.png", picture),
    ]));
    let made = made.unwrap();
    assert_eq!(made.pictures, [picture.to_vec()]);
    accepted_image(&made);

    let bomb = vec![b' '; reframe_vector::MAX_BYTES + 1];
    let made = lottie::read(&archive(&[("animations/a.json", &bomb)]));
    assert_eq!(made, Err(VectorError::TooLarge));
    let outside = archive(&[
        ("../a.json", b"{}"),
        ("animations/a.json", inside.as_bytes()),
    ]);
    assert!(matches!(
        lottie::read(&outside),
        Err(VectorError::Refused(_))
    ));
}

fn accepted_image(made: &Imported) {
    let images = all(&made.graphic)
        .into_iter()
        .filter_map(|node| match node.kind {
            NodeKind::Image { asset, .. } => Some(asset),
            _ => None,
        });
    assert_eq!(images.collect::<Vec<_>>(), [Id(1)]);
}

#[test]
fn hostile_files_are_refused() {
    let scene =
        |id: &str| json!({ "ty": 0, "refId": id, "ip": 0, "op": 9, "ks": {}, "w": 9, "h": 9 });
    let mut circle = file(json!([scene("a")]));
    circle["assets"] = json!([{ "id": "a", "layers": [scene("b"), scene("b")] }, { "id": "b", "layers": [scene("a"), scene("a")] }]);
    let mut chain =
        json!([{ "ty": "rc", "s": { "k": [1, 1] } }, { "ty": "fl", "c": { "k": [0, 0, 0] } }]);
    for _ in 0..20 {
        chain = json!([{ "ty": "gr", "it": chain }]);
    }
    let layer = |shapes: Value| json!([{ "ty": 4, "ip": 0, "op": 9, "ks": {}, "shapes": shapes }]);
    let many: Vec<Value> = (0..3_000).map(|_| square("x", json!({}))).collect();
    let loops = json!([{ "ty": 3, "ind": 1, "parent": 2, "ks": {} }, { "ty": 3, "ind": 2, "parent": 1, "ks": {} },
        { "ty": 1, "parent": 1, "sw": 9, "sh": 9, "ks": {} }]);
    let keys: Vec<Value> = (0..5_000).map(|t| json!({ "t": t, "s": [t] })).collect();
    let with = |name: &str, value: Value| {
        let mut changed = file(json!([square("x", json!({}))]));
        changed[name] = value;
        changed
    };
    let broken = json!([{ "ty": "sh", "ks": { "k": { "v": [[0, 0]], "i": [], "o": [] } } }, { "ty": "fl", "c": { "k": [0, 0, 0] } }]);
    let cases = [
        ("a circle", circle),
        ("groups", file(layer(chain))),
        ("layers", file(json!(many))),
        ("parents", file(loops)),
        (
            "keys",
            file(json!([square("x", json!({ "r": { "k": keys } }))])),
        ),
        ("no rate", with("fr", json!(0))),
        ("a negative rate", with("fr", json!(-30))),
        ("the end first", with("op", json!(-1))),
        ("days", with("op", json!(1e12))),
        ("no size", with("w", json!(0))),
        ("a huge size", with("h", json!(1e9))),
        ("no layers", with("layers", json!(5))),
        ("nothing in it", with("layers", json!([]))),
        (
            "words for numbers",
            file(json!([square("x", json!({ "p": { "k": ["a", "b"] } }))])),
        ),
        ("half a path", file(layer(broken))),
        (
            "time backwards",
            file(json!([square(
                "x",
                json!({ "r": { "k": [{ "t": 9, "s": [1] }, { "t": 3, "s": [2] }] } })
            )])),
        ),
    ];
    for (name, file) in cases {
        let made = lottie::read(file.to_string().as_bytes());
        assert!(made.is_err(), "{name}");
    }
    // A key with neither a value of its own nor one that was handed on keeps the one before.
    let short = json!({ "a": 1, "k": [{ "t": 0, "s": [30] }, { "t": 9 }] });
    accepted(&read(&file(json!([square("x", json!({ "r": short }))]))));
    for text in ["", "{", "[]", "null", "{\"layers\":[]}", "PK\u{3}\u{4}"] {
        assert!(lottie::read(text.as_bytes()).is_err(), "{text}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1_000,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]
    /// Whatever is done to a file: an answer, and one that the core takes.
    #[test]
    fn a_damaged_file_does_no_harm(at in 0_usize..3_000, byte in any::<u8>(), cut in 0_usize..3_000) {
        let slide = json!({ "a": 1, "k": [{ "t": 0, "s": [20, 50], "to": [1, 2], "ti": [3, 4] }, { "t": 60, "s": [120, 50] }] });
        let mut outer = file(json!([square("a", json!({ "p": slide, "o": { "k": 50 } })),
            { "ty": 0, "refId": "in", "ip": 30, "op": 90, "st": 30, "sr": 2, "w": 200, "h": 100, "ks": {} }]));
        outer["assets"] = json!([{ "id": "in", "layers": [square("x", json!({}))] }]);
        let mut bytes = outer.to_string().into_bytes();
        let length = bytes.len();
        bytes[at % length] = byte;
        if cut % 3 == 0 {
            bytes.truncate(cut % length);
        }
        if let Ok(made) = lottie::read(&bytes) {



            accepted(&made);
        }
    }
}
