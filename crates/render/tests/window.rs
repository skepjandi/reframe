#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A part of a still picture, against the whole of it.

mod common;

use reframe_core::graphic::{Graphic, Node, NodeKind, Outline, Paint};
use reframe_core::project::{AssetKind, Id};
use reframe_core::still::{Still, everywhere};
use reframe_core::text::{Shadow, TextContent};
use reframe_core::{Operation, Project, Rgba, Ticks, apply};
use reframe_engine::testing::{max_abs_diff, mean_abs_error};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer, Window};

const RED: Rgba = Rgba::new(230, 40, 20, 255);

fn renderer(root: &std::path::Path) -> Renderer {
    Renderer::new(root, RenderOptions::default()).unwrap()
}

fn shape(kind: NodeKind, x: f64, y: f64, w: f64, h: f64) -> Node {
    Node {
        fill: Some(Paint::solid(RED)),
        ..Node::new(kind).at(x, y, w, h)
    }
}

fn text(words: &str, size: f64) -> TextContent {
    let mut content = TextContent::new(words);
    content.size = size;
    content.color = Rgba::new(20, 30, 90, 255);
    content
}

fn words(content: TextContent, x: f64, y: f64, w: f64, h: f64) -> Node {
    let kind = NodeKind::Text {
        content: Box::new(content),
        fit: Default::default(),
        vertical: Default::default(),
    };
    Node::new(kind).at(x, y, w, h)
}

fn design(nodes: Vec<Node>) -> Project {
    let mut project = Project::untitled();
    let graphic = Graphic {
        nodes,
        ..Graphic::new(400.0, 300.0)
    };
    let mut still = Still::new("Design", 400, 300, graphic);
    still.background = Rgba::new(240, 240, 230, 255);
    let still = Box::new(still);
    apply(&mut project, Operation::AddStill { still }).unwrap();
    project.stills[0].as_project(&project, None)
}

fn busy() -> Project {
    let mut circle = shape(NodeKind::Ellipse {}, 40.0, 30.0, 150.0, 150.0);
    circle.stroke = Some(Outline::new(Rgba::new(0, 0, 0, 255), 6.0));
    let mut soft = shape(
        NodeKind::Rectangle {
            corner_radius: 12.0,
        },
        220.0,
        150.0,
        160.0,
        100.0,
    );
    soft.shadow = Some(Shadow {
        color: Rgba::new(0, 0, 0, 160),
        dx: 4.0,
        dy: 8.0,
        blur: 6.0,
    });
    soft.rotation = 12.0;
    let beyond = shape(NodeKind::Ellipse {}, 340.0, -40.0, 120.0, 120.0);
    let title = words(text("Jazz night", 40.0), 20.0, 230.0, 200.0, 60.0);
    design(vec![circle, soft, beyond, title])
}

fn window(x: f64, y: f64, scale: f64, width: u32, height: u32) -> Window {
    Window {
        x,
        y,
        scale,
        width,
        height,
    }
}

fn part(frame: &Frame, x: u32, y: u32, w: u32, h: u32) -> Frame {
    let mut data = Vec::new();
    for row in y..y + h {
        for column in x..x + w {
            data.extend(frame.pixel(column, row).unwrap());
        }
    }
    Frame::from_rgba(w, h, data).unwrap()
}

#[test]
fn a_part_is_the_same_as_in_the_whole_picture() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = renderer(dir.path());
    let project = busy();
    let whole = renderer.render_frame(&project, Ticks::ZERO).unwrap();
    let all = window(0.0, 0.0, 1.0, 400, 300);
    let all = renderer.render_window(&project, &all).unwrap();
    assert!(
        max_abs_diff(&whole, &all).unwrap() <= 2,
        "{}",
        max_abs_diff(&whole, &all).unwrap()
    );
    let some = window(200.0, 120.0, 1.0, 180, 150);
    let some = renderer.render_window(&project, &some).unwrap();
    let same = part(&whole, 200, 120, 180, 150);
    assert!(mean_abs_error(&same, &some).unwrap() < 0.2);
}

#[test]
fn beside_the_picture_there_is_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let frame = window(-50.0, -50.0, 1.0, 500, 400);
    let frame = renderer(dir.path()).render_window(&busy(), &frame).unwrap();
    for (x, y) in [(10, 10), (49, 200), (460, 60), (200, 360)] {
        assert_eq!(frame.pixel(x, y).unwrap()[3], 0, "{x}, {y}");
    }
    assert_eq!(frame.pixel(52, 340), Some([240, 240, 230, 255]));
}

/// How many pixels a dark edge takes to become light along a row.
fn softness(frame: &Frame, y: u32) -> u32 {
    let level = |x: u32| frame.pixel(x, y).unwrap()[1];
    let row: Vec<u8> = (0..frame.width()).map(level).collect();
    let (dark, light) = (*row.iter().min().unwrap(), *row.iter().max().unwrap());
    assert!(light - dark > 100, "there is no edge");
    let between = |v: &&u8| **v > dark + 10 && **v < light - 10;
    row.iter().filter(between).count() as u32
}

#[test]
fn outlines_and_letters_are_sharp_at_6400_percent() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = renderer(dir.path());
    let circle = shape(NodeKind::Ellipse {}, 100.0, 100.0, 100.0, 100.0);
    let project = design(vec![circle]);
    // Its left edge, half way down.
    let close = window(97.0, 149.0, 64.0, 640, 128);
    let frame = renderer.render_window(&project, &close).unwrap();
    assert!(softness(&frame, 64) <= 2);

    // The stem of an I, with and without an outline of its own.
    let mut project = design(vec![words(text("I", 100.0), 100.0, 100.0, 100.0, 120.0)]);
    let all = window(0.0, 0.0, 1.0, 400, 300);
    let all = renderer.render_window(&project, &all).unwrap();
    let dark = |x: &u32| all.pixel(*x, 160).unwrap()[1] < 100;
    let stem = (0..400).find(dark).expect("the letter is there");
    let close = window(f64::from(stem) - 3.0, 159.0, 64.0, 320, 64);
    let frame = renderer.render_window(&project, &close).unwrap();
    assert!(softness(&frame, 32) <= 2);

    let reframe_core::ClipKind::Graphic(graphic) = &mut project.timeline.main.clips[0].kind else {
        panic!("no graphic");
    };
    let mut lined = text("I", 100.0);
    lined.stroke = Some(reframe_core::text::Stroke {
        color: RED,
        width: 2.0,
    });
    graphic.nodes = vec![words(lined, 100.0, 100.0, 100.0, 120.0)];
    let frame = renderer.render_window(&project, &close).unwrap();
    let reds = (0..320).filter(|x| frame.pixel(*x, 32).unwrap()[..3] == [230, 40, 20]);
    let wide = reds.count();
    assert!((120..=136).contains(&wide), "2 pixels at 64 times: {wide}");
}

#[test]
fn a_photo_shows_its_pixels() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    let mut data = Vec::new();
    for y in 0..300u32 {
        for x in 0..400u32 {
            let on = (x + y) % 2 == 0;
            data.extend(if on {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            });
        }
    }
    let photo = Frame::from_rgba(400, 300, data).unwrap();
    let png = reframe_media::encode_png(&photo).unwrap();
    std::fs::write(dir.path().join("media/a.png"), png).unwrap();
    let mut project = design(Vec::new());
    let asset = reframe_core::Asset::new(Id(90), AssetKind::Image, "media/a.png".to_owned());
    project.assets.push(asset);
    if let reframe_core::ClipKind::Graphic(graphic) = &mut project.timeline.main.clips[0].kind {
        graphic.nodes.push(everywhere(Id(90), 400.0, 300.0));
    }
    let close = window(100.0, 100.0, 8.0, 80, 80);
    let frame = renderer(dir.path())
        .render_window(&project, &close)
        .unwrap();
    for y in 0..80 {
        for x in 0..80 {
            let on = (x / 8 + y / 8) % 2 == 0;
            let level = if on { 255 } else { 0 };
            assert_eq!(frame.pixel(x, y).unwrap()[0], level, "{x}, {y}");
        }
    }
}

#[test]
fn a_picture_with_an_effect_on_all_of_it_is_shown_from_the_whole() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = renderer(dir.path());
    let mut project = busy();
    project.timeline.main.clips[0].opacity = 0.5;
    let whole = renderer.render_frame(&project, Ticks::ZERO).unwrap();
    let some = window(40.0, 20.0, 1.0, 200, 200);
    let some = renderer.render_window(&project, &some).unwrap();
    assert!(max_abs_diff(&part(&whole, 40, 20, 200, 200), &some).unwrap() <= 1);
}

/// `cargo test --release -p reframe-render --test window -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn how_long_a_design_of_200_parts_takes() {
    let dir = tempfile::tempdir().unwrap();
    let renderer = renderer(dir.path());
    let nodes = (0..200).map(|i| {
        let (x, y) = (f64::from(i % 20) * 20.0, f64::from(i / 20) * 30.0);
        match i % 4 {
            0 => words(text("Word", 9.0), x, y, 30.0, 14.0),
            1 => shape(NodeKind::Ellipse {}, x, y, 18.0, 18.0),
            _ => shape(NodeKind::Rectangle { corner_radius: 3.0 }, x, y, 18.0, 24.0),
        }
    });
    let project = design(nodes.collect());
    for scale in [4.0, 8.0, 64.0] {
        let started = std::time::Instant::now();
        for step in 0..60 {
            let at = window(f64::from(step) * 0.5, 10.0, scale, 1600, 1200);
            renderer.render_window(&project, &at).unwrap();
        }
        let each = started.elapsed().as_secs_f64() * 1000.0 / 60.0;
        println!("{scale}: {each:.1} ms");
    }
}
