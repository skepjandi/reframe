#![allow(clippy::unwrap_used, clippy::panic)]
//! Things drawn as if by hand: they stay what they are, the same every time, and go along.

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::hand::{Hand, Mark, MarkShape, Particles, Shading, Tool, Weather};
use reframe_core::graphic::{Graphic, Node, NodeKind, Outline, Paint};
use reframe_core::project::Id;
use reframe_core::text::TextContent;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_core::{Operation, Rgba, apply};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const INK: Rgba = Rgba::new(240, 240, 240, 255);

struct Page {
    fx: Fixture,
    clip: Id,
}

impl Page {
    fn new(nodes: Vec<Node>) -> Page {
        let mut fx = Fixture::sized(WIDTH, HEIGHT);
        let track = fx.overlay_track();
        let graphic = Graphic {
            nodes,
            ..Graphic::new(f64::from(WIDTH), f64::from(HEIGHT))
        };
        let op = Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(graphic)),
            start: Ticks::ZERO,
            duration: Ticks(5 * TICKS_PER_SECOND),
            trim_in: Ticks::ZERO,
        };
        let clip = apply(&mut fx.project, op).unwrap().created[0];
        fx.project.validate().unwrap();
        Page { fx, clip }
    }

    /// Drawn without anything from before.
    fn at(&self, seconds: f64) -> Frame {
        let renderer = Renderer::new(self.fx.root(), RenderOptions::default()).unwrap();
        let time = Ticks((seconds * TICKS_PER_SECOND as f64) as i64);
        renderer.render_frame(&self.fx.project, time).unwrap()
    }

    fn update(&mut self, node: usize, changes: serde_json::Value) {
        let clip = self.fx.project.clip(self.clip).unwrap();
        let ClipKind::Graphic(graphic) = &clip.kind else {
            panic!("no graphic");
        };
        let op = Operation::UpdateNode {
            clip: self.clip,
            node: graphic.nodes[node].id,
            changes: changes.as_object().unwrap().clone(),
        };
        apply(&mut self.fx.project, op).unwrap();
    }
}

fn hand(tool: Tool) -> Hand {
    Hand {
        tool,
        rough: 1.0,
        seed: 3,
        ..Hand::default()
    }
}

fn square(hand: Option<Hand>) -> Node {
    Node {
        id: Id(1),
        stroke: Some(Outline::new(INK, 3.0)),
        hand,
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(80.0, 40.0, 160.0, 100.0)
    }
}

fn title(text: &str) -> Node {
    let content = TextContent {
        size: 40.0,
        ..TextContent::new(text)
    };
    Node {
        id: Id(1),
        x: 160.0,
        y: 90.0,
        ..Node::text(content)
    }
}

fn mark(shape: MarkShape, words: Option<[u16; 2]>) -> Node {
    Node {
        id: Id(2),
        stroke: Some(Outline::new(Rgba::new(255, 0, 0, 255), 3.0)),
        ..Node::new(NodeKind::Mark(Mark {
            on: Id(1),
            shape,
            words,
            gap: 2.0,
        }))
    }
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 150 && p[1] < 90 && p[2] < 90
}

/// Around every pixel that `is` finds: left, top, right, bottom.
fn around(frame: &Frame, is: impl Fn([u8; 4]) -> bool) -> [u32; 4] {
    let mut found = [u32::MAX, u32::MAX, 0, 0];
    for y in 0..frame.height() {
        for x in 0..frame.width() {
            if is(frame.pixel(x, y).unwrap()) {
                found = [
                    found[0].min(x),
                    found[1].min(y),
                    found[2].max(x),
                    found[3].max(y),
                ];
            }
        }
    }
    found
}

fn lit(frame: &Frame) -> usize {
    let pixels = frame.data().as_chunks::<4>().0.iter();
    pixels.filter(|p| p[0] > 60).count()
}

#[test]
fn every_tool_draws_near_the_shape_and_the_same_every_time() {
    let plain = Page::new(vec![square(None)]).at(1.0);
    for tool in [Tool::Pen, Tool::Marker, Tool::Pencil, Tool::Chalk] {
        let page = Page::new(vec![square(Some(hand(tool)))]);
        let drawn = page.at(1.0);
        assert_ne!(drawn, plain, "{tool:?} looks like a ruler");
        assert_eq!(drawn, page.at(1.0), "{tool:?}");
        assert_eq!(drawn, page.at(4.0), "{tool:?} stands still");
        let [left, top, right, bottom] = around(&drawn, |p| p[0] > 60);
        let near = |a: u32, b: u32| a.abs_diff(b) <= 7;
        assert!(near(left, 80) && near(top, 40), "{tool:?}: {left} {top}");
        assert!(near(right, 240) && near(bottom, 140), "{tool:?}");
    }
}

#[test]
fn lines_that_boil_change_and_come_back() {
    let boils = Hand {
        boil: Ticks(TICKS_PER_SECOND / 10),
        ..hand(Tool::Pen)
    };
    let page = Page::new(vec![square(Some(boils))]);
    assert_ne!(page.at(0.05), page.at(0.15));
    assert_eq!(page.at(0.05), page.at(0.55));
}

#[test]
fn hatching_covers_less_than_a_fill() {
    let filled = |shading| {
        let hand = Hand {
            shading,
            ..hand(Tool::Pen)
        };
        let node = Node {
            fill: Some(Paint::solid(INK)),
            stroke: None,
            ..square(Some(hand))
        };
        lit(&Page::new(vec![node]).at(1.0))
    };
    let solid = filled(Shading::Solid);
    let lines = filled(Shading::Hachure);
    let cross = filled(Shading::Cross);
    assert!(
        lines * 10 < solid * 7 && lines * 20 > solid,
        "{lines} of {solid}"
    );
    assert!(cross > lines && cross < solid, "{cross}");
}

#[test]
fn letters_are_shaken_but_stay_where_they_are() {
    let plain = Page::new(vec![title("Hello")]).at(1.0);
    let shaken = Page::new(vec![Node {
        hand: Some(hand(Tool::Pen)),
        ..title("Hello")
    }])
    .at(1.0);
    assert_ne!(plain, shaken);
    let (a, b) = (
        around(&plain, |p| p[0] > 60),
        around(&shaken, |p| p[0] > 60),
    );
    assert!(
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 4),
        "{a:?} {b:?}"
    );
}

#[test]
fn a_mark_lies_on_the_word_it_marks_and_goes_along() {
    let mut page = Page::new(vec![
        title("one two"),
        mark(MarkShape::Underline, Some([1, 1])),
    ]);
    let frame = page.at(1.0);
    let line = around(&frame, is_red);
    let text = around(&frame, |p| p[1] > 120);
    // Under the second word only.
    assert!(line[0] > (text[0] + text[2]) / 2 - 12, "{line:?} {text:?}");
    assert!(
        line[2].abs_diff(text[2]) < 10 && line[1] > text[3] - 6,
        "{line:?} {text:?}"
    );
    page.update(0, serde_json::json!({ "x": 130.0, "y": 60.0 }));
    let moved = around(&page.at(1.0), is_red);
    assert_eq!([line[0] - moved[0], line[1] - moved[1]], [30, 30]);
    // Longer words push it on.
    page.update(
        0,
        serde_json::json!({ "kind": { "content": { "text": "longer two" } } }),
    );
    assert!(around(&page.at(1.0), is_red)[0] > moved[0]);
}

#[test]
fn a_mark_is_gone_with_what_it_marks() {
    let mut page = Page::new(vec![title("one"), mark(MarkShape::Circle, None)]);
    assert_ne!(around(&page.at(1.0), is_red)[2], 0);
    let ClipKind::Graphic(graphic) = &page.fx.project.clip(page.clip).unwrap().kind else {
        panic!("no graphic");
    };
    let node = graphic.nodes[0].id;
    let delete = Operation::DeleteNode {
        clip: page.clip,
        node,
    };
    apply(&mut page.fx.project, delete).unwrap();
    page.fx.project.validate().unwrap();
    assert_eq!(lit(&page.at(1.0)), 0);
}

#[test]
fn any_frame_of_a_snowfall_can_be_drawn_on_its_own() {
    let snow = Particles {
        look: Weather::Snow,
        count: 150,
        speed: 1.0,
        size: 1.0,
        wind: 0.0,
        colors: Vec::new(),
        seed: 1,
    };
    let node = Node::new(NodeKind::Particles(snow)).at(0.0, 0.0, 320.0, 180.0);
    let page = Page::new(vec![node]);
    // One renderer that saw everything before, and one that did not.
    let renderer = Renderer::new(page.fx.root(), RenderOptions::default()).unwrap();
    let frames = [0, 1, 2, 30].map(|n| {
        let time = Ticks(n * TICKS_PER_SECOND / 30);
        renderer.render_frame(&page.fx.project, time).unwrap()
    });
    assert_eq!(frames[3], page.at(1.0));
    assert_ne!(frames[0], frames[1]);
    assert!(
        (100..6_000).contains(&lit(&frames[0])),
        "{}",
        lit(&frames[0])
    );
}

#[test]
fn a_layer_that_runs_by_has_no_seam_and_comes_round() {
    let post = Node {
        fill: Some(Paint::solid(INK)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(10.0, 40.0, 20.0, 60.0)
    };
    let layer = Node {
        scroll: Some([64.0, 0.0]),
        ..Node::group(vec![post]).at(0.0, 0.0, 320.0, 180.0)
    };
    let page = Page::new(vec![layer]);
    let start = page.at(0.0);
    assert_eq!(around(&start, |p| p[0] > 60)[0], 10);
    assert_eq!(around(&page.at(1.0), |p| p[0] > 60)[0], 74);
    // Half of it has left on the right and is back on the left.
    let half = page.at(300.0 / 64.0);
    assert_eq!(lit(&half), lit(&start));
    assert_eq!(around(&half, |p| p[0] > 60), [0, 40, 319, 99]);
}
