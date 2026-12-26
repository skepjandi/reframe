#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Several fills and lines, lines beside the edge, corners and angular gradients, pixel by pixel.

mod common;

use reframe_core::graphic::{Coat, Graphic, LineAlign, Node, NodeKind, Outline, Paint, Stop};
use reframe_core::still::Still;
use reframe_core::text::TextContent;
use reframe_core::visual::BlendMode;
use reframe_core::{Operation, Project, Rgba, Ticks, apply};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer};

const RED: Rgba = Rgba::new(220, 30, 30, 255);
const BLUE: Rgba = Rgba::new(20, 40, 220, 255);
const WHITE: [u8; 4] = [255; 4];

fn draw(node: Node) -> Frame {
    let mut project = Project::untitled();
    let graphic = Graphic {
        nodes: vec![node],
        ..Graphic::new(200.0, 200.0)
    };
    let mut still = Still::new("Looks", 200, 200, graphic);
    still.background = Rgba::WHITE;
    let still = Box::new(still);
    apply(&mut project, Operation::AddStill { still }).unwrap();
    let project = project.stills[0].as_project(&project, None);
    let renderer = Renderer::new(".", RenderOptions::default()).unwrap();
    renderer.render_frame(&project, Ticks::ZERO).unwrap()
}

/// From 50 to 150 both ways.
fn square() -> Node {
    Node {
        fill: Some(Paint::solid(BLUE)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(50.0, 50.0, 100.0, 100.0)
    }
}

fn bytes(color: Rgba) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

fn across(frame: &Frame, y: u32, xs: &[u32]) -> Vec<[u8; 4]> {
    xs.iter().map(|x| frame.pixel(*x, y).unwrap()).collect()
}

fn coat<T>(look: T) -> Coat<T> {
    Coat {
        look,
        opacity: 1.0,
        blend: BlendMode::Normal,
        hidden: false,
    }
}

fn lined(align: LineAlign) -> Outline {
    Outline {
        align,
        ..Outline::new(RED, 10.0)
    }
}

#[test]
fn a_line_lies_on_the_side_it_is_put_on() {
    let (r, b) = (bytes(RED), bytes(BLUE));
    for (align, expected) in [
        (LineAlign::Center, [WHITE, r, r, b]),
        (LineAlign::Inside, [WHITE, WHITE, r, r]),
        (LineAlign::Outside, [r, r, b, b]),
    ] {
        let node = Node {
            stroke: Some(lined(align)),
            ..square()
        };
        assert_eq!(
            across(&draw(node), 100, &[42, 47, 52, 57]),
            expected,
            "{align:?}"
        );
    }
}

#[test]
fn a_line_outside_is_not_cut_off_on_a_layer_and_its_corners_are_sharp() {
    let node = Node {
        stroke: Some(lined(LineAlign::Outside)),
        opacity: 0.999,
        blend: BlendMode::Darken,
        ..square()
    };
    let frame = draw(node);
    let [r, ..] = frame.pixel(41, 41).unwrap();
    let [_, g, ..] = frame.pixel(41, 41).unwrap();
    assert!(r > 200 && g < 60, "{:?}", frame.pixel(41, 41));
}

#[test]
fn an_open_line_stays_in_the_middle() {
    let data = "M0 50 L100 50".to_owned();
    let path = NodeKind::Path {
        data,
        view: None,
        rule: Default::default(),
    };
    let node = Node {
        fill: None,
        stroke: Some(lined(LineAlign::Outside)),
        kind: path,
        ..square()
    };
    let frame = draw(node);
    assert_eq!(frame.pixel(100, 97).unwrap(), bytes(RED));
    assert_eq!(frame.pixel(100, 103).unwrap(), bytes(RED));
    assert_eq!(frame.pixel(100, 107).unwrap(), WHITE);
}

#[test]
fn every_corner_has_its_own_radius() {
    let node = Node {
        corners: Some([40.0, 0.0, 20.0, 0.0]),
        ..square()
    };
    let frame = draw(node);
    let at = |x, y| frame.pixel(x, y).unwrap() == bytes(BLUE);
    let corners = [(54, 54), (146, 54), (147, 147), (53, 146)];
    assert_eq!(corners.map(|(x, y)| at(x, y)), [false, true, false, true]);
    assert!(at(140, 140), "the lower right one is smaller");
    // As large as one for all, it looks the same.
    let same = Node {
        corners: Some([30.0; 4]),
        ..square()
    };
    let one = Node {
        kind: NodeKind::Rectangle {
            corner_radius: 30.0,
        },
        ..square()
    };
    assert_eq!(draw(same).data(), draw(one).data());
}

#[test]
fn fills_and_lines_lie_over_each_other_with_their_own_strength() {
    let half = Coat {
        opacity: 0.5,
        ..coat(Paint::solid(RED))
    };
    let node = Node {
        fills: vec![half.clone()],
        ..square()
    };
    let [r, g, b, _] = draw(node).pixel(100, 100).unwrap();
    let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
    assert!(near(r, 120) && near(g, 35) && near(b, 125), "{r} {g} {b}");

    let hidden = Node {
        fills: vec![Coat {
            hidden: true,
            ..half
        }],
        ..square()
    };
    assert_eq!(draw(hidden).data(), draw(square()).data());

    let lines = Node {
        stroke: Some(Outline::new(RED, 30.0)),
        strokes: vec![coat(Outline::new(Rgba::BLACK, 10.0))],
        ..square()
    };
    let found = across(&draw(lines), 100, &[38, 50, 62]);
    assert_eq!(found, [bytes(RED), [0, 0, 0, 255], bytes(RED)]);
}

#[test]
fn a_fill_blends_with_the_shape_and_not_with_what_is_below() {
    let multiplied = Coat {
        blend: BlendMode::Multiply,
        ..coat(Paint::solid(RED))
    };
    let alone = Node {
        fill: None,
        fills: vec![multiplied.clone()],
        ..square()
    };
    assert_eq!(draw(alone).pixel(100, 100).unwrap(), bytes(RED));
    let over = Node {
        fills: vec![multiplied],
        ..square()
    };
    let [r, g, b, _] = draw(over).pixel(100, 100).unwrap();
    assert!(r < 25 && g < 10 && b < 35, "{r} {g} {b}");
}

fn round_and_round() -> Paint {
    let stop = |at, color| Stop { at, color };
    Paint::Angular {
        center: [0.5, 0.5],
        angle: 90.0,
        stops: vec![stop(0.0, RED), stop(1.0, BLUE)],
    }
}

#[test]
fn an_angular_gradient_runs_clockwise_from_where_it_starts() {
    let node = Node {
        fill: Some(round_and_round()),
        ..square()
    };
    let frame = draw(node);
    let red = |x, y| frame.pixel(x, y).unwrap()[0];
    // From below, over the left, the top and the right.
    let round = [
        red(98, 145),
        red(55, 100),
        red(100, 55),
        red(145, 100),
        red(102, 145),
    ];
    assert!(round.windows(2).all(|two| two[0] > two[1]), "{round:?}");
    assert!(round[0] > 210 && round[4] < 30, "{round:?}");
}

#[test]
fn letters_have_it_the_same_way() {
    let content = TextContent {
        fill: Some(round_and_round()),

        size: 150.0,
        ..TextContent::new("■")
    };
    let text = Node {
        width: Some(200.0),
        y: 0.0,
        ..Node::text(content)
    };
    let frame = draw(text);
    let mut left = 0;
    let mut right = 0;
    for y in 0..200 {
        for x in 0..200 {
            let [r, _, b, _] = frame.pixel(x, y).unwrap();
            if r > b.saturating_add(20) && b < 200 {
                match x < 100 {
                    true => left += 1,
                    false => right += 1,
                }
            }
        }
    }
    assert!(left > 5 * (right + 1), "{left} {right}");
}
