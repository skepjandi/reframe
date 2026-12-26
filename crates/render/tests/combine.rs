#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Combined shapes as they are drawn: with their own fill and line, moving parts, text and shadows.

mod common;

use reframe_core::graphic::combine::Combine;
use reframe_core::graphic::{Graphic, Node, NodeKind, NodeProperty, Outline, Paint};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::still::Still;
use reframe_core::text::TextContent;
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::{Operation, Project, Rgba, Ticks, apply};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer, Window};

const RED: Rgba = Rgba::new(220, 30, 30, 255);
const BLUE: Rgba = Rgba::new(20, 40, 220, 255);

fn shape(kind: NodeKind, x: f64, y: f64, w: f64, h: f64) -> Node {
    Node {
        fill: Some(Paint::solid(BLUE)),
        ..Node::new(kind).at(x, y, w, h)
    }
}

fn square(x: f64, y: f64, side: f64) -> Node {
    shape(NodeKind::Rectangle { corner_radius: 0.0 }, x, y, side, side)
}

fn combined(how: Combine, children: Vec<Node>) -> Node {
    let kind = NodeKind::Group {
        stack: None,
        clip: false,
        combine: Some(how),
        children,
    };
    Node {
        fill: Some(Paint::solid(RED)),
        ..Node::new(kind).at(0.0, 0.0, 200.0, 200.0)
    }
}

fn project(nodes: Vec<Node>) -> Project {
    let mut project = Project::untitled();
    let graphic = Graphic {
        nodes,
        ..Graphic::new(200.0, 200.0)
    };
    let mut still = Still::new("Shapes", 200, 200, graphic);
    still.background = Rgba::WHITE;
    let still = Box::new(still);
    apply(&mut project, Operation::AddStill { still }).unwrap();
    project.stills[0].as_project(&project, None)
}

fn draw(project: &Project, at: Ticks) -> Frame {
    let renderer = Renderer::new(".", RenderOptions::default()).unwrap();
    renderer.render_frame(project, at).unwrap()
}

fn is_red(frame: &Frame, x: u32, y: u32) -> bool {
    frame.pixel(x, y).unwrap() == [RED.r, RED.g, RED.b, 255]
}

#[test]
fn the_group_is_drawn_as_one_shape_in_its_own_colour() {
    let pair = || vec![square(20.0, 20.0, 100.0), square(80.0, 80.0, 100.0)];
    // In the first alone, in both, in the second alone, and beside them.
    let cases = [
        (Combine::Unite, [true, true, true]),
        (Combine::Subtract, [true, false, false]),
        (Combine::Intersect, [false, true, false]),
        (Combine::Exclude, [true, false, true]),
    ];
    for (how, seen) in cases {
        let frame = draw(&project(vec![combined(how, pair())]), Ticks::ZERO);
        let is = [(40, 40), (100, 100), (160, 160)].map(|(x, y)| is_red(&frame, x, y));
        assert_eq!(is, seen, "{how:?}");
        assert_eq!(frame.pixel(180, 40), Some([255; 4]));
        let blue = frame.data().chunks(4).any(|px| px[2] > 200 && px[0] < 100);
        assert!(!blue, "{how:?}: the shapes in it are not seen themselves");
    }
}

#[test]
fn a_line_goes_around_the_result_and_half_strength_shows_no_seam() {
    let mut group = combined(
        Combine::Unite,
        vec![square(20.0, 60.0, 80.0), square(80.0, 60.0, 80.0)],
    );
    group.stroke = Some(Outline::new(Rgba::new(0, 0, 0, 255), 6.0));
    let frame = draw(&project(vec![group.clone()]), Ticks::ZERO);
    assert_eq!(frame.pixel(60, 60), Some([0, 0, 0, 255]));
    // Where the two edges were inside of the other one.
    assert!(is_red(&frame, 80, 100) && is_red(&frame, 100, 100));
    group.opacity = 0.5;
    let frame = draw(&project(vec![group]), Ticks::ZERO);
    let middle = frame.pixel(90, 100).unwrap();
    assert_eq!(middle, frame.pixel(40, 100).unwrap());
    assert!((240..=250).contains(&middle[0].midpoint(255)), "{middle:?}");
}

#[test]
fn a_hole_moves_with_the_shape_that_makes_it() {
    let mut hole = shape(NodeKind::Ellipse {}, 20.0, 80.0, 40.0, 40.0);
    hole.name = "hole".into();
    let mut project = project(vec![combined(
        Combine::Subtract,
        vec![square(0.0, 0.0, 200.0), hole],
    )]);
    let clip = &mut project.timeline.main.clips[0];
    let reframe_core::ClipKind::Graphic(graphic) = &clip.kind else {
        panic!("no graphic");
    };
    let mut id = Id(0);
    graphic.visit(&mut |node| {
        if node.name == "hole" {
            id = node.id;
        }
    });
    let key = |second: f64, x: f64| Keyframe {
        time: Ticks((second * TICKS_PER_SECOND as f64) as i64),
        value: KeyValue::Point { point: [x, 80.0] },
        interpolation: Interpolation::Linear,
    };
    let track = KeyframeTrack::new(vec![key(0.0, 20.0), key(0.5, 140.0)]).unwrap();
    let path = PropertyPath::Node {
        node: id,
        property: NodeProperty::Position,
    };
    clip.keyframes.insert(path, track);
    let first = draw(&project, Ticks::ZERO);
    let later = draw(&project, Ticks(TICKS_PER_SECOND / 2));
    assert!(!is_red(&first, 40, 100) && is_red(&first, 160, 100));
    assert!(is_red(&later, 40, 100) && !is_red(&later, 160, 100));
}

#[test]
fn letters_are_cut_out_and_nothing_left_draws_nothing() {
    let mut content = TextContent::new("I");
    content.size = 160.0;
    let kind = NodeKind::Text {
        content: Box::new(content),
        fit: Default::default(),
        vertical: Default::default(),
    };
    let letter = Node::new(kind).at(20.0, 0.0, 160.0, 200.0);
    let sign = combined(Combine::Subtract, vec![square(0.0, 0.0, 200.0), letter]);
    let frame = draw(&project(vec![sign]), Ticks::ZERO);
    let paper = frame.data().chunks(4).filter(|px| *px == [255; 4]).count();
    assert!((1_000..8_000).contains(&paper), "{paper}");
    let same = vec![square(20.0, 20.0, 60.0), square(20.0, 20.0, 60.0)];
    let frame = draw(
        &project(vec![combined(Combine::Subtract, same)]),
        Ticks::ZERO,
    );
    assert!(frame.data().iter().all(|v| *v == 255));
}

#[test]
fn it_is_round_however_close_one_looks() {
    let bite = vec![
        shape(NodeKind::Ellipse {}, 20.0, 20.0, 160.0, 160.0),
        square(100.0, 100.0, 100.0),
    ];
    let project = project(vec![combined(Combine::Subtract, bite)]);
    let renderer = Renderer::new(".", RenderOptions::default()).unwrap();
    let scale = 64.0;
    let close = Window {
        x: 19.0,
        y: 95.0,
        scale,
        width: 320,
        height: 320,
    };
    let frame = renderer.render_window(&project, &close).unwrap();
    for y in [10, 100, 200, 310] {
        let seen = (0..320).find(|x| is_red(&frame, *x, y)).unwrap();
        let down = 95.0 + (f64::from(y) + 0.5) / scale - 100.0;
        let edge = 100.0 - (80.0f64 * 80.0 - down * down).sqrt();
        let expected = (edge - 19.0) * scale;
        assert!(
            (f64::from(seen) - expected).abs() < 2.0,
            "{y}: {seen} {expected}"
        );
    }
}
