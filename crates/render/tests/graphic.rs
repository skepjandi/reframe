//! Graphic clips against pictures worked out independently: every shape, paint, stroke and effect
//! is sampled 16 times 16 per pixel from its definition, and the drawing has to agree at two sizes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]

mod common;

use std::f64::consts::{PI, TAU};

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::{
    Cap, FillRule, Fit, Graphic, Hold, ImageFit, Join, Matte, MatteBy, Node, NodeKind,
    NodeProperty, Outline, Paint, Pin, Stop,
};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::text::{Align, CharAnimation, Shadow, TextContent};
use reframe_core::time::Ticks;
use reframe_core::visual::BlendMode;
use reframe_core::{
    ColorBlending, ColorPrecision, ColorRange, ColorSettings, Operation, Rgba, apply,
};
use reframe_engine::testing::{assert_frames_close, max_abs_diff, mean_abs_error};
use reframe_engine::{BlurKind, blur};
use reframe_frame::Frame;
use reframe_render::{RenderError, RenderOptions, Renderer};

const SIDE: f64 = 100.0;
const RED: Rgba = Rgba::new(230, 40, 20, 255);
const BLUE: Rgba = Rgba::new(20, 60, 220, 255);

fn shape(kind: NodeKind, x: f64, y: f64, w: f64, h: f64) -> Node {
    Node {
        fill: Some(Paint::solid(RED)),
        ..Node::new(kind).at(x, y, w, h)
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Node {
    shape(NodeKind::Rectangle { corner_radius: 0.0 }, x, y, w, h)
}

fn line(node: Node, change: impl FnOnce(&mut Outline)) -> Node {
    let mut stroke = Outline::new(BLUE, 8.0);
    change(&mut stroke);
    Node {
        fill: None,
        stroke: Some(stroke),
        ..node
    }
}

struct Scene {
    fx: Fixture,
    clip: Id,
    ids: Vec<Id>,
}

/// The nodes on a black square canvas, in a graphic of its size.
fn scene(nodes: Vec<Node>) -> Scene {
    scene_in(Fixture::sized(SIDE as u32, SIDE as u32), nodes)
}

fn scene_in(mut fx: Fixture, nodes: Vec<Node>) -> Scene {
    let track = fx.overlay_track();
    let canvas = &fx.project.canvas;
    let graphic = Graphic {
        nodes,
        ..Graphic::new(f64::from(canvas.width), f64::from(canvas.height))
    };
    let op = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(graphic)),
        start: Ticks::ZERO,
        duration: at(20),
        trim_in: Ticks::ZERO,
    };
    let made = apply(&mut fx.project, op).unwrap().created;
    Scene {
        fx,
        clip: made[0],
        ids: made[1..].to_vec(),
    }
}

impl Scene {
    fn graphic(&mut self) -> &mut Graphic {
        match &mut self.clip_mut().kind {
            ClipKind::Graphic(graphic) => graphic,
            _ => panic!("not a graphic"),
        }
    }

    fn clip_mut(&mut self) -> &mut reframe_core::Clip {
        &mut self.fx.project.timeline.overlay[0].clips[0]
    }

    fn renderer(&self, scale: f64) -> Renderer {
        let options = RenderOptions {
            preview_scale: scale,
            ..RenderOptions::default()
        };
        Renderer::new(self.fx.root(), options).unwrap()
    }

    fn frame(&self, scale: f64, n: i64) -> Frame {
        self.fx.project.validate().unwrap();
        let renderer = self.renderer(scale);
        renderer.render_frame(&self.fx.project, at(n)).unwrap()
    }

    fn key(&mut self, node: usize, property: NodeProperty, keys: &[(i64, KeyValue)]) {
        let node = self.ids[node];
        let keys = keys.iter().map(|(n, value)| Keyframe {
            time: at(*n),
            value: *value,
            interpolation: Interpolation::Linear,
        });
        let track = KeyframeTrack::new(keys.collect()).unwrap();
        let path = PropertyPath::Node { node, property };
        self.clip_mut().keyframes.insert(path, track);
    }
}

/// The colour at a point of the canvas, over black.
type Truth<'a> = &'a dyn Fn(f64, f64) -> [f64; 3];

fn over_black(color: Rgba, inside: bool) -> [f64; 3] {
    let part = f64::from(color.a) / 255.0 * f64::from(u8::from(inside));
    [color.r, color.g, color.b].map(|c| f64::from(c) * part)
}

fn sampled(truth: Truth<'_>, pixels: u32) -> Frame {
    const N: u32 = 16;
    let unit = SIDE / f64::from(pixels);
    let mut data = Vec::new();
    for y in 0..pixels {
        for x in 0..pixels {
            let mut sum = [0.0; 3];
            for i in 0..N * N {
                let (dx, dy) = (i % N, i / N);
                let at =
                    |p: u32, d: u32| (f64::from(p) + (f64::from(d) + 0.5) / f64::from(N)) * unit;
                let color = truth(at(x, dx), at(y, dy));
                for (sum, c) in sum.iter_mut().zip(color) {
                    *sum += c;
                }
            }
            data.extend(sum.map(|c| (c / f64::from(N * N)).round() as u8));
            data.push(255);
        }
    }
    Frame::from_rgba(pixels, pixels, data).unwrap()
}

/// Edges are smoothed in 16 steps by the rasterizer, so one pixel of an edge may be off by a bit
/// more than a step, and the whole picture by next to nothing.
fn agrees(name: &str, nodes: Vec<Node>, truth: Truth<'_>) {
    let scene = scene(nodes);
    for scale in [1.0, 0.5] {
        let drawn = scene.frame(scale, 0);
        let expected = sampled(truth, drawn.width());
        let worst = max_abs_diff(&drawn, &expected).unwrap();
        let mean = mean_abs_error(&drawn, &expected).unwrap();
        assert!(
            worst <= 48 && mean < 0.6,
            "{name} at {scale}: {worst} {mean:.3}"
        );
    }
}

fn in_box(x: f64, y: f64, b: [f64; 4]) -> bool {
    x >= b[0] && y >= b[1] && x < b[0] + b[2] && y < b[1] + b[3]
}

fn in_ellipse(x: f64, y: f64, b: [f64; 4]) -> bool {
    let (dx, dy) = ((x - b[0]) / b[2] * 2.0 - 1.0, (y - b[1]) / b[3] * 2.0 - 1.0);
    dx * dx + dy * dy <= 1.0
}

fn in_rounded(x: f64, y: f64, b: [f64; 4], r: f64) -> bool {
    let dx = (b[0] + r - x).max(x - (b[0] + b[2] - r)).max(0.0);
    let dy = (b[1] + r - y).max(y - (b[1] + b[3] - r)).max(0.0);
    in_box(x, y, b) && dx * dx + dy * dy <= r * r
}

fn in_polygon(x: f64, y: f64, corners: &[[f64; 2]]) -> bool {
    let mut inside = false;
    for i in 0..corners.len() {
        let ([ax, ay], [bx, by]) = (corners[i], corners[(i + 1) % corners.len()]);
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
            inside = !inside;
        }
    }
    inside
}

fn to_segment(x: f64, y: f64, a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - a[0] - t * dx).hypot(y - a[1] - t * dy)
}

fn path(data: &str, x: f64, y: f64, w: f64, h: f64) -> Node {
    let kind = NodeKind::Path {
        data: data.into(),
        view: None,
        rule: FillRule::NonZero,
    };
    shape(kind, x, y, w, h)
}

#[test]
fn shapes_have_their_form() {
    let b = [12.3, 20.7, 60.0, 40.5];
    let at = |kind| vec![shape(kind, b[0], b[1], b[2], b[3])];
    let is = |inside: bool| over_black(RED, inside);
    agrees(
        "rectangle",
        at(NodeKind::Rectangle { corner_radius: 0.0 }),
        &|x, y| is(in_box(x, y, b)),
    );
    let round = NodeKind::Rectangle {
        corner_radius: 12.0,
    };
    agrees("round corners", at(round), &|x, y| {
        is(in_rounded(x, y, b, 12.0))
    });
    let pill = NodeKind::Rectangle {
        corner_radius: 900.0,
    };
    agrees("pill", at(pill), &|x, y| is(in_rounded(x, y, b, 20.25)));
    agrees("ellipse", at(NodeKind::Ellipse {}), &|x, y| {
        is(in_ellipse(x, y, b))
    });
    for (points, inner) in [(3, None), (6, None), (5, Some(0.45))] {
        let kind = NodeKind::Polygon {
            points,
            inner_ratio: inner,
        };
        let count = i32::from(points) * if inner.is_some() { 2 } else { 1 };
        let corners: Vec<[f64; 2]> = (0..count)
            .map(|i| {
                let turn = TAU * f64::from(i) / f64::from(count) - PI / 2.0;
                let reach = if i % 2 == 1 {
                    inner.unwrap_or(1.0)
                } else {
                    1.0
                };
                [
                    b[0] + b[2] / 2.0 * (1.0 + reach * turn.cos()),
                    b[1] + b[3] / 2.0 * (1.0 + reach * turn.sin()),
                ]
            })
            .collect();
        agrees("polygon", at(kind), &|x, y| is(in_polygon(x, y, &corners)));
    }
}

#[test]
fn paths_are_stretched_and_filled_by_their_rule() {
    let rings = "M0 0H20V20H0Z M5 5H15V15H5Z";
    for (rule, hole) in [(FillRule::NonZero, true), (FillRule::EvenOdd, false)] {
        let kind = NodeKind::Path {
            data: rings.into(),
            view: Some([20.0, 20.0]),
            rule,
        };
        agrees(
            "rings",
            vec![shape(kind, 10.0, 10.0, 80.0, 40.0)],
            &|x, y| {
                let inner = in_box(x, y, [30.0, 20.0, 40.0, 20.0]);
                over_black(
                    RED,
                    in_box(x, y, [10.0, 10.0, 80.0, 40.0]) && (hole || !inner),
                )
            },
        );
    }
    let half = "M0 25 A25 25 0 0 1 50 25 Z";
    agrees("arc", vec![path(half, 20.0, 30.0, 50.0, 25.0)], &|x, y| {
        over_black(RED, y < 55.0 && (x - 45.0).hypot(y - 55.0) <= 25.0)
    });
}

#[test]
fn a_turned_and_scaled_node_turns_about_its_pivot() {
    let node = Node {
        rotation: 30.0,
        scale_x: 1.5,
        pivot_x: 0.0,
        pivot_y: 1.0,
        ..rect(30.0, 30.0, 30.0, 20.0)
    };
    agrees("turned", vec![node], &|x, y| {
        let (dx, dy) = (x - 30.0, y - 50.0);
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let (u, v) = ((dx * cos + dy * sin) / 1.5, -dx * sin + dy * cos);
        over_black(RED, in_box(u, v, [0.0, -20.0, 30.0, 20.0]))
    });
}

#[test]
fn gradients_run_through_the_box() {
    let stop = |at, color| Stop { at, color };
    let stops = vec![stop(0.0, RED), stop(1.0, BLUE)];
    let b = [10.0, 20.0, 80.0, 50.0];
    let mix = |t: f64| {
        let t = t.clamp(0.0, 1.0);
        let part = |a: u8, b: u8| f64::from(a) + (f64::from(b) - f64::from(a)) * t;
        [
            part(RED.r, BLUE.r),
            part(RED.g, BLUE.g),
            part(RED.b, BLUE.b),
        ]
    };
    let with = |paint| Node {
        fill: Some(paint),
        ..rect(b[0], b[1], b[2], b[3])
    };
    let linear = Paint::Linear {
        from: [0.25, 0.0],
        to: [0.75, 0.0],
        stops: stops.clone(),
    };
    agrees(
        "linear",
        vec![with(linear)],
        &|x, y| match in_box(x, y, b) {
            true => mix((x - 30.0) / 40.0),
            false => [0.0; 3],
        },
    );
    let radial = Paint::Radial {
        center: [0.5, 0.5],
        radius: 0.5,
        stops,
    };
    agrees("radial", vec![with(radial)], &|x, y| {
        let (dx, dy) = ((x - 50.0) / 40.0, (y - 45.0) / 25.0);
        match in_box(x, y, b) {
            true => mix(dx.hypot(dy)),
            false => [0.0; 3],
        }
    });
}

#[test]
fn strokes_have_their_width_ends_corners_and_dashes() {
    let is = |inside: bool| over_black(BLUE, inside);
    let level = || path("M0 0H60", 20.0, 50.0, 60.0, 1.0);
    agrees("butt", vec![line(level(), |_| {})], &|x, y| {
        is(in_box(x, y, [20.0, 46.0, 60.0, 8.0]))
    });
    let square = line(level(), |s| s.cap = Cap::Square);
    agrees("square", vec![square], &|x, y| {
        is(in_box(x, y, [16.0, 46.0, 68.0, 8.0]))
    });
    let round = line(level(), |s| s.cap = Cap::Round);
    agrees("round", vec![round], &|x, y| {
        is(to_segment(x, y, [20.0, 50.0], [80.0, 50.0]) <= 4.0)
    });
    let dashed = line(level(), |s| {
        s.dash = vec![10.0, 5.0];
        s.dash_offset = 5.0;
    });
    agrees("dashes", vec![dashed], &|x, y| {
        is(in_box(x, y, [20.0, 46.0, 60.0, 8.0]) && (x - 15.0).rem_euclid(15.0) < 10.0)
    });
    let corner = || path("M0 40V0H40", 30.0, 30.0, 40.0, 40.0);
    let elbow = |x: f64, y: f64| {
        in_box(x, y, [26.0, 30.0, 8.0, 40.0]) || in_box(x, y, [30.0, 26.0, 40.0, 8.0])
    };
    agrees("miter", vec![line(corner(), |_| {})], &|x, y| {
        is(elbow(x, y) || in_box(x, y, [26.0, 26.0, 4.0, 4.0]))
    });
    let bevel = line(corner(), |s| s.join = Join::Bevel);
    agrees("bevel", vec![bevel], &|x, y| {
        let cut = in_box(x, y, [26.0, 26.0, 4.0, 4.0]) && x + y >= 56.0;
        is(elbow(x, y) || cut)
    });
    let rounded = line(corner(), |s| s.join = Join::Round);
    agrees("round corner", vec![rounded], &|x, y| {
        is(elbow(x, y) || (x - 30.0).hypot(y - 30.0) <= 4.0)
    });
    let both = Node {
        stroke: Some(Outline::new(BLUE, 8.0)),
        ..rect(20.0, 20.0, 50.0, 50.0)
    };
    agrees("fill and stroke", vec![both], &|x, y| {
        if in_box(x, y, [24.0, 24.0, 42.0, 42.0]) {
            over_black(RED, true)
        } else {
            is(in_box(x, y, [16.0, 16.0, 58.0, 58.0]))
        }
    });
}

#[test]
fn a_trimmed_stroke_draws_that_part_of_the_line() {
    let square = |trim: [f64; 2], offset: f64| {
        vec![line(rect(20.0, 20.0, 60.0, 60.0), |s| {
            [s.trim_start, s.trim_end] = trim;
            s.trim_offset = offset;
        })]
    };
    let is = |inside: bool| over_black(BLUE, inside);
    // A rectangle begins at its upper left corner and goes round clockwise.
    let top = [20.0, 16.0, 60.0, 8.0];
    agrees("first quarter", square([0.0, 0.25], 0.0), &|x, y| {
        is(in_box(x, y, top))
    });
    agrees("moved on", square([0.0, 0.125], 0.25), &|x, y| {
        is(in_box(x, y, [76.0, 20.0, 8.0, 30.0]))
    });
    // Past the end it goes on at the beginning.
    agrees("round the end", square([0.0, 0.25], 0.875), &|x, y| {
        is(in_box(x, y, [16.0, 20.0, 8.0, 30.0]) || in_box(x, y, [20.0, 16.0, 30.0, 8.0]))
    });
    let none = scene(square([0.4, 0.4], 0.0)).frame(1.0, 0);
    assert_eq!(none, Frame::filled(100, 100, [0, 0, 0, 255]).unwrap());
}

#[test]
fn see_through_groups_show_no_overlaps() {
    let faint = |children| Node {
        opacity: 0.5,
        ..Node::group(children).at(0.0, 0.0, 100.0, 100.0)
    };
    let blue = Node {
        fill: Some(Paint::solid(BLUE)),
        ..rect(40.0, 40.0, 40.0, 40.0)
    };
    let nodes = vec![faint(vec![rect(20.0, 20.0, 40.0, 40.0), blue])];
    agrees("group", nodes, &|x, y| {
        let color = if in_box(x, y, [40.0, 40.0, 40.0, 40.0]) {
            over_black(BLUE, true)
        } else {
            over_black(RED, in_box(x, y, [20.0, 20.0, 40.0, 40.0]))
        };
        color.map(|c| c / 2.0)
    });
    // Half through half: the opacity of a single child goes through.
    let one = Node {
        opacity: 0.5,
        ..rect(20.0, 20.0, 40.0, 40.0)
    };
    agrees("nested", vec![faint(vec![one])], &|x, y| {
        over_black(RED, in_box(x, y, [20.0, 20.0, 40.0, 40.0])).map(|c| c / 4.0)
    });
}

#[test]
fn groups_cut_and_mattes_cut_by_shape_or_brightness() {
    let kind = NodeKind::Group {
        combine: None,
        stack: None,
        clip: true,
        children: vec![rect(-20.0, 10.0, 100.0, 20.0)],
    };
    let clipped = Node::new(kind).at(30.0, 30.0, 40.0, 40.0);
    agrees("clip", vec![clipped], &|x, y| {
        over_black(RED, in_box(x, y, [30.0, 40.0, 40.0, 20.0]))
    });

    let circle = [20.0, 20.0, 60.0, 60.0];
    let cutter = |color| Node {
        id: Id(1),
        fill: Some(Paint::solid(color)),
        ..shape(NodeKind::Ellipse {}, 20.0, 20.0, 60.0, 60.0)
    };
    let cut = |by, invert| Node {
        matte: Some(Matte {
            node: Id(1),
            by,
            invert,
        }),
        ..rect(10.0, 30.0, 80.0, 30.0)
    };
    let bar = [10.0, 30.0, 80.0, 30.0];
    let gray = Rgba::new(128, 128, 128, 255);
    agrees(
        "shape",
        vec![cutter(gray), cut(MatteBy::Alpha, false)],
        &|x, y| over_black(RED, in_box(x, y, bar) && in_ellipse(x, y, circle)),
    );
    agrees(
        "all but the shape",
        vec![cut(MatteBy::Alpha, true), cutter(gray)],
        &|x, y| over_black(RED, in_box(x, y, bar) && !in_ellipse(x, y, circle)),
    );
    agrees(
        "brightness",
        vec![cutter(gray), cut(MatteBy::Brightness, false)],
        &|x, y| {
            let shown = over_black(RED, in_box(x, y, bar) && in_ellipse(x, y, circle));
            shown.map(|c| c * 128.0 / 255.0)
        },
    );
}

#[test]
fn blend_modes_mix_with_what_is_below() {
    let below = Node {
        fill: Some(Paint::solid(Rgba::new(200, 100, 50, 255))),
        ..rect(0.0, 0.0, 100.0, 100.0)
    };
    let above = |blend| Node {
        blend,
        fill: Some(Paint::solid(Rgba::new(100, 200, 255, 255))),
        ..rect(30.0, 30.0, 40.0, 40.0)
    };
    for mode in BlendMode::ALL {
        let drawn = scene(vec![below.clone(), above(mode)]).frame(1.0, 0);
        let part = |c: u8| f32::from(c) / 255.0;
        let expected = reframe_engine::blend_rgb(
            reframe_render::convert::blend_mode(mode),
            [part(200), part(100), part(50)],
            [part(100), part(200), part(255)],
        );
        let found = drawn.pixel(50, 50).unwrap();
        for (found, expected) in found.iter().zip(expected) {
            let off = f32::from(*found) - expected * 255.0;
            assert!(off.abs() <= 2.0, "{mode:?}: {found} {}", expected * 255.0);
        }
        assert_eq!(drawn.pixel(10, 10), Some([200, 100, 50, 255]));
    }
}

/// Blurs are worked out small; at full size they have to look the same.
#[test]
fn blurs_and_shadows_match_ones_worked_out_at_full_size() {
    let square = || rect(120.0, 120.0, 160.0, 160.0);
    let big = |nodes| scene_in(Fixture::sized(400, 400), nodes);
    let sharp = big(vec![square()]);
    let clip = sharp.clip;
    let layer = |scene: &Scene| {
        let renderer = scene.renderer(1.0);
        renderer.clip_layer(&scene.fx.project, clip, at(0)).unwrap()
    };
    let sharp = layer(&sharp);
    for sigma in [3.0, 9.0, 40.0] {
        let blurred = big(vec![Node {
            blur: sigma,
            ..square()
        }]);
        let expected = blur(&sharp, sigma as f32, BlurKind::Gaussian).unwrap();
        for y in (0..400).step_by(7) {
            for x in (0..400).step_by(7) {
                let alpha = |f: &Frame| f.pixel(x, y).unwrap()[3];
                let (found, wanted) = (alpha(&layer(&blurred)), alpha(&expected));
                assert!(
                    found.abs_diff(wanted) <= 5,
                    "{sigma} at {x},{y}: {found} {wanted}"
                );
                if x % 49 != 0 {
                    break;
                }
            }
        }
    }
    let shadow = Shadow {
        color: Rgba::new(0, 0, 255, 128),
        dx: 30.0,
        dy: 0.0,
        blur: 0.0,
    };
    let with = Node {
        shadow: Some(shadow),
        ..square()
    };
    let drawn = big(vec![with]).frame(1.0, 0);
    assert_eq!(drawn.pixel(200, 200), Some([RED.r, RED.g, RED.b, 255]));
    assert_eq!(drawn.pixel(300, 200), Some([0, 0, 128, 255]));
    assert_eq!(drawn.pixel(110, 200), Some([0, 0, 0, 255]));
}

#[test]
fn images_fit_their_box_and_shrink_without_losing_detail() {
    let mut fx = Fixture::sized(100, 100);
    let mut checks = Frame::new(512, 256).unwrap();
    for y in 0..256 {
        for x in 0..512 {
            let on = (x + y) % 2 == 0;
            checks.set_pixel(x, y, if on { [255; 4] } else { [0, 0, 0, 255] });
        }
    }
    let asset = fx.image("checks.png", &checks);
    let image = |fit| {
        Node::new(NodeKind::Image {
            asset,
            fit,
            corner_radius: 0.0,
        })
        .at(20.0, 20.0, 60.0, 60.0)
    };
    let mut scene = scene_in(fx, vec![image(ImageFit::Contain)]);
    for (fit, seen) in [
        (ImageFit::Contain, [20.0, 35.0, 60.0, 30.0]),
        (ImageFit::Cover, [20.0, 20.0, 60.0, 60.0]),
        (ImageFit::Stretch, [20.0, 20.0, 60.0, 60.0]),
    ] {
        let id = scene.ids[0];
        scene.graphic().nodes = vec![Node { id, ..image(fit) }];
        // Half the light is 188 as a colour value.
        let expected = sampled(
            &|x, y| [if in_box(x, y, seen) { 188.0 } else { 0.0 }; 3],
            100,
        );
        assert_frames_close(&scene.frame(1.0, 0), &expected, 3);
    }
}

#[test]
fn text_looks_the_same_in_a_clip_and_in_a_graphic() {
    for (align, words) in [
        (Align::Center, "Reframe"),
        (Align::Left, "Two lines of\ntext"),
        (
            Align::Right,
            "A longer text that has to be broken into lines",
        ),
    ] {
        let mut fx = Fixture::sized(320, 180);
        let track = fx.overlay_track();
        let mut content = TextContent::new(words);
        content.size = 28.0;
        content.align = align;
        let kind = ClipKind::Text(Box::new(content));
        let clip = fx.clip(track, kind, 0, 10, 0);
        for scale in [1.0, 0.5] {
            let options = RenderOptions {
                preview_scale: scale,
                ..RenderOptions::default()
            };
            let renderer = Renderer::new(fx.root(), options).unwrap();
            let before = renderer.render_frame(&fx.project, at(0)).unwrap();
            let mut project = fx.project.clone();
            apply(&mut project, Operation::ConvertToGraphic { clip }).unwrap();
            let after = renderer.render_frame(&project, at(0)).unwrap();
            // A text clip is moved by parts of a pixel and gets softer by that, so its pixels differ.
            let ((a, light), (b, other)) = (ink(&before), ink(&after));
            let near = a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{words:?} at {scale}: {a:?} {b:?}");
            assert!(
                (light / other - 1.0).abs() < 0.02,
                "{words:?}: {light} {other}"
            );
        }
    }
}

/// Where the letters are, left, top, right and bottom, and how much light they give.
fn ink(frame: &Frame) -> ([u32; 4], f64) {
    let (mut edges, mut light) = ([u32::MAX, u32::MAX, 0, 0], 0.0);
    for y in 0..frame.height() {
        for x in 0..frame.width() {
            let value = frame.pixel(x, y).unwrap()[0];
            light += f64::from(value);
            if value > 100 {
                edges = [
                    edges[0].min(x),
                    edges[1].min(y),
                    edges[2].max(x),
                    edges[3].max(y),
                ];
            }
        }
    }
    (edges, light)
}

#[test]
fn a_converted_sticker_looks_the_same() {
    let mut fx = Fixture::sized(100, 100);
    let asset = fx.image("mark.png", &marked_frame(40, 30, 3));
    let track = fx.overlay_track();
    let clip = fx.clip(track, ClipKind::Sticker { asset }, 0, 10, 0);
    fx.project.assets[0].facts = Some(reframe_core::AssetFacts {
        width: 40,
        height: 30,
        ..Default::default()
    });
    let renderer = Renderer::new(fx.root(), RenderOptions::default()).unwrap();
    let before = renderer.render_frame(&fx.project, at(0)).unwrap();
    apply(&mut fx.project, Operation::ConvertToGraphic { clip }).unwrap();
    let after = renderer.render_frame(&fx.project, at(0)).unwrap();
    assert_frames_close(&after, &before, 1);
}

#[test]
fn an_enlarged_graphic_stays_sharp() {
    let mut scene = scene(vec![shape(NodeKind::Ellipse {}, 40.0, 40.0, 20.0, 20.0)]);
    let transform = &mut scene.clip_mut().transform;
    (transform.scale_x, transform.scale_y) = (4.0, 4.0);
    let expected = sampled(
        &|x, y| over_black(RED, in_ellipse(x, y, [10.0, 10.0, 80.0, 80.0])),
        100,
    );
    let drawn = scene.frame(1.0, 0);
    let worst = max_abs_diff(&drawn, &expected).unwrap();
    assert!(worst <= 60, "{worst}");
}

#[test]
fn a_graphic_of_its_own_shape_is_placed_like_a_sticker() {
    let mut scene = scene(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let graphic = scene.graphic();
    (graphic.width, graphic.height, graphic.fit) = (40.0, 20.0, Fit::Own);
    graphic.nodes[0].pin = Pin {
        x: Hold::Start,
        y: Hold::Start,
    };
    let expected = sampled(
        &|x, y| over_black(RED, in_box(x, y, [30.0, 40.0, 40.0, 20.0])),
        100,
    );
    assert_frames_close(&scene.frame(1.0, 0), &expected, 1);
}

fn point(x: f64, y: f64) -> KeyValue {
    KeyValue::Point { point: [x, y] }
}

/// Twenty dots that do not move, enough to be kept, below and above one that does.
fn busy() -> Scene {
    let dot = |i: u32| {
        shape(
            NodeKind::Ellipse {},
            f64::from(i % 5) * 20.0,
            f64::from(i / 5) * 20.0,
            15.0,
            15.0,
        )
    };
    let mut nodes: Vec<Node> = (0..20).map(dot).collect();
    nodes.push(Node {
        fill: Some(Paint::solid(BLUE)),
        ..rect(0.0, 0.0, 30.0, 30.0)
    });
    nodes.extend((0..20).map(|i| Node {
        opacity: 0.3,
        ..dot(i)
    }));
    let mut scene = scene(nodes);
    scene.key(
        20,
        NodeProperty::Position,
        &[(0, point(0.0, 0.0)), (10, point(70.0, 70.0))],
    );
    scene
}

#[test]
fn frames_in_any_order_and_from_kept_pictures_equal_fresh_ones() {
    let scene = busy();
    let fresh: Vec<Frame> = (0..10).map(|n| scene.frame(1.0, n)).collect();
    let renderer = scene.renderer(1.0);
    for n in [7, 2, 9, 2, 0, 5] {
        let frame = renderer.render_frame(&scene.fx.project, at(n)).unwrap();
        assert_eq!(frame, fresh[n as usize], "{n}");
    }
    assert_ne!(fresh[2], fresh[7]);
}

#[test]
fn a_change_is_seen_at_once() {
    let mut scene = busy();
    let renderer = scene.renderer(1.0);
    renderer.render_frame(&scene.fx.project, at(3)).unwrap();
    scene.graphic().nodes[0].fill = Some(Paint::solid(Rgba::GREEN));
    let after = renderer.render_frame(&scene.fx.project, at(3)).unwrap();
    assert_eq!(after, scene.frame(1.0, 3));
    assert!(
        after.pixel(1, 7).unwrap()[1] > 100,
        "{:?}",
        after.pixel(1, 7)
    );
}

#[test]
fn colours_sizes_and_strokes_follow_their_keyframes() {
    let node = Node {
        stroke: Some(Outline::new(BLUE, 0.0)),
        ..rect(20.0, 20.0, 20.0, 60.0)
    };
    let mut scene = scene(vec![node]);
    let (from, to) = (Rgba::new(255, 0, 0, 255), Rgba::new(0, 0, 0, 255));
    scene.key(
        0,
        NodeProperty::Width,
        &[(0, 20.0.into()), (10, 60.0.into())],
    );
    scene.key(
        0,
        NodeProperty::FillColor,
        &[(0, from.into()), (10, to.into())],
    );
    scene.key(
        0,
        NodeProperty::StrokeWidth,
        &[(0, 0.0.into()), (10, 10.0.into())],
    );
    let half = scene.frame(1.0, 5);
    let color = from.blend(to, 0.5);
    assert_eq!(half.pixel(50, 50), Some([color.r, 0, 0, 255]));
    assert_eq!(half.pixel(61, 50), Some([BLUE.r, BLUE.g, BLUE.b, 255]));
    assert_eq!(half.pixel(65, 50), Some([0, 0, 0, 255]));
}

#[test]
fn motion_blur_spreads_what_moves_and_leaves_the_rest() {
    let mut scene = scene(vec![
        rect(0.0, 40.0, 20.0, 20.0),
        rect(0.0, 80.0, 20.0, 10.0),
    ]);
    let speed = 16.0;
    scene.key(
        0,
        NodeProperty::Position,
        &[(0, point(0.0, 40.0)), (4, point(4.0 * speed, 40.0))],
    );
    let sharp = scene.frame(1.0, 2);
    scene.clip_mut().motion_blur = 1.0;
    let blurred = scene.frame(1.0, 2);
    let red = |x, y| f64::from(blurred.pixel(x, y).unwrap()[0]) / f64::from(RED.r);
    // The shutter is open while the left edge goes from 24 to 40.
    for (x, part) in [
        (20, 0.0),
        (28, 0.28),
        (36, 0.78),
        (42, 1.0),
        (52, 0.47),
        (62, 0.0),
    ] {
        assert!(
            (red(x, 50) - part).abs() < 0.08,
            "{x}: {} {part}",
            red(x, 50)
        );
    }
    let row = |f: &Frame| {
        (0..100)
            .map(|x| f.pixel(x, 85).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(row(&blurred), row(&sharp));
    // A clip that stands still at the moment is drawn as without motion blur.
    let later = scene.frame(1.0, 8);
    scene.clip_mut().motion_blur = 0.0;
    assert_eq!(later, scene.frame(1.0, 8));
}

#[test]
fn motion_blur_follows_the_colours_of_the_project() {
    let mut scene = scene(vec![rect(0.0, 40.0, 20.0, 20.0)]);
    let path = [(0, point(0.0, 40.0)), (4, point(64.0, 40.0))];
    scene.key(0, NodeProperty::Position, &path);
    scene.clip_mut().motion_blur = 1.0;
    let mut row = |color| {
        scene.fx.project.canvas.color = color;
        let frame = scene.frame(1.0, 2);
        let row: Vec<[u8; 4]> = (0..100).map(|x| frame.pixel(x, 50).unwrap()).collect();
        row
    };
    let normal = row(ColorSettings::default());
    let high = row(ColorSettings {
        precision: ColorPrecision::High,
        ..ColorSettings::default()
    });
    for (x, (a, b)) in normal.iter().zip(&high).enumerate() {
        let close = a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1);
        assert!(close, "{x}: {a:?} {b:?}");
    }
    // The same share of the time covered lets the same share of light through, which is brighter.
    let light = row(ColorSettings {
        blending: ColorBlending::Light,
        ..ColorSettings::default()
    });
    assert_eq!(light[42], normal[42]);
    assert!(light[32][0] > normal[32][0] + 30, "{:?}", light[32]);
    let hdr = row(ColorSettings {
        range: ColorRange::Hdr,
        ..ColorSettings::default()
    });
    assert!(hdr[32][0] > 0 && hdr[32][0] < hdr[42][0]);
}

#[test]
fn motion_blur_works_for_other_clips_and_their_animations() {
    let mut fx = Fixture::sized(100, 100);
    let video = fx.video("v.mkv", 10);
    let clip = fx.main_clip(video, 0, 10, 0);
    let slide = Animation {
        id: fx.project.alloc_id(),
        ..Animation::new("slide_left", AnimationSlot::In, at(5))
    };
    let clip_of = |fx: &mut Fixture| {
        let clips = &mut fx.project.timeline.main.clips;
        clips.iter().position(|c| c.id == clip).unwrap()
    };
    let index = clip_of(&mut fx);
    fx.project.timeline.main.clips[index].animations = vec![slide];
    let renderer = Renderer::new(fx.root(), RenderOptions::default()).unwrap();
    let sharp = renderer.render_frame(&fx.project, at(1)).unwrap();
    fx.project.timeline.main.clips[index].motion_blur = 0.5;
    let blurred = renderer.render_frame(&fx.project, at(1)).unwrap();
    assert_ne!(sharp, blurred);
    let still = renderer.render_frame(&fx.project, at(8)).unwrap();
    fx.project.timeline.main.clips[index].motion_blur = 0.0;
    assert_eq!(still, renderer.render_frame(&fx.project, at(8)).unwrap());
}

#[test]
fn moving_letters_play_in_a_graphic() {
    let mut content = TextContent::new("letters");
    content.size = 20.0;
    content.char_animation = Some(CharAnimation {
        id: "typewriter".into(),
        stagger: at(1),
    });
    let scene = scene(vec![Node {
        x: 50.0,
        y: 50.0,
        ..Node::text(content)
    }]);
    let ink = |n| {
        let frame = scene.frame(1.0, n);
        frame
            .data()
            .iter()
            .filter(|c| **c > 128 && **c < 255)
            .count()
            + frame.data().iter().filter(|c| **c == 255).count()
            - 10_000
    };
    assert!(
        ink(0) < ink(4) && ink(4) < ink(12),
        "{} {} {}",
        ink(0),
        ink(4),
        ink(12)
    );
}

#[test]
fn a_missing_picture_is_named() {
    let mut fx = Fixture::sized(100, 100);
    let asset = fx.asset(reframe_core::AssetKind::Image, "gone.png");
    let image = Node::new(NodeKind::Image {
        asset,
        fit: ImageFit::Contain,
        corner_radius: 0.0,
    });
    let scene = scene_in(fx, vec![image.at(0.0, 0.0, 10.0, 10.0)]);
    let renderer = scene.renderer(1.0);
    let error = renderer.render_frame(&scene.fx.project, at(0)).unwrap_err();
    assert!(matches!(error, RenderError::MissingMedia { .. }), "{error}");
}

/// Everything the format allows at its worst. The time is generous, for slow machines; without the
/// limits these take minutes or never end.
#[test]
fn hostile_graphics_are_drawn_in_bounded_time() {
    let start = std::time::Instant::now();
    let heavy = |i: u32| Node {
        blur: 500.0,
        shadow: Some(Shadow {
            color: BLUE,
            dx: 2000.0,
            dy: -2000.0,
            blur: 500.0,
        }),
        scale_x: 100.0,
        rotation: f64::from(i),
        ..rect(-50_000.0, -50_000.0, 100_000.0, 100_000.0)
    };
    scene((0..500).map(heavy).collect()).frame(1.0, 0);

    let nested = (0..15).fold(rect(0.0, 0.0, 10.0, 10.0), |node, _| Node {
        scale_x: 100.0,
        scale_y: -100.0,
        opacity: 0.9,
        ..Node::group(vec![node, rect(0.0, 0.0, 1.0, 1.0)])
    });
    scene(vec![nested]).frame(1.0, 0);

    let zigzag: String = (0..3_900)
        .map(|i| format!("L{} {}", (i % 2) * 900_000, i % 7))
        .collect();
    let dashes = |i: u32| {
        line(path(&format!("M0 0{zigzag}"), 0.0, 0.0, 10.0, 10.0), |s| {
            s.dash = vec![0.05, 0.05];
            s.trim_end = 0.3 + f64::from(i) / 100.0;
        })
    };
    scene((0..10).map(dashes).collect()).frame(1.0, 0);

    let mut content = TextContent::new(&"W".repeat(3_000));
    content.size = 4_000.0;
    // More letters than the text engine draws: an error or a picture, but soon.
    let wall = scene(vec![Node::text(content)]);
    let _ = wall.renderer(1.0).render_frame(&wall.fx.project, at(0));
    let took = start.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
}

#[test]
fn a_slow_move_does_not_jerk_from_pixel_to_pixel() {
    let picture = Frame::from_rgba(20, 20, [230, 40, 20, 255].repeat(400)).unwrap();
    let mut fx = Fixture::sized(SIDE as u32, SIDE as u32);
    let asset = fx.image("red.png", &picture);
    let image = NodeKind::Image {
        asset,
        fit: ImageFit::Stretch,
        corner_radius: 0.0,
    };
    let content = TextContent {
        size: 30.0,
        ..TextContent::new("Slow")
    };
    let nodes = vec![
        Node::new(image).at(10.0, 10.0, 20.0, 20.0),
        Node::text(content).at(10.0, 50.0, 80.0, 40.0),
    ];
    let mut scene = scene_in(fx, nodes);
    for (node, y) in [(0, 10.0), (1, 50.0)] {
        let keys = [(0, 10.0), (10, 12.0)];
        let keys = keys.map(|(n, x)| (n, KeyValue::Point { point: [x, y] }));
        scene.key(node, NodeProperty::Position, &keys);
    }
    let middle = |frame: &Frame, rows: std::ops::Range<u32>| {
        let (mut weight, mut sum) = (0.0, 0.0);
        for y in rows {
            for x in 0..frame.width() {
                let value = f64::from(frame.pixel(x, y).unwrap()[0]);
                weight += value * f64::from(x);
                sum += value;
            }
        }
        weight / sum
    };
    let first = scene.frame(1.0, 0);
    for n in 0..=10 {
        let now = scene.frame(1.0, n);
        for rows in [0..45, 45..100] {
            let gone = middle(&now, rows.clone()) - middle(&first, rows);
            // Edges are smoothed in quarters of a pixel. Whole pixels would be off by 0.4.
            assert!((gone - 0.2 * n as f64).abs() < 0.13, "{n}: {gone}");
        }
    }
}

#[test]
fn a_camera_moves_nodes_by_their_depth_and_nothing_is_kept_from_before() {
    let still = Node {
        depth: 0.0,
        ..rect(10.0, 10.0, 20.0, 20.0)
    };
    let mut s = scene(vec![rect(50.0, 50.0, 10.0, 10.0), still]);
    let before = s.frame(1.0, 0);
    let clip = s.clip_mut();
    let op = reframe_core::camera::set(clip, "push_in");
    apply(&mut s.fx.project, op).unwrap();
    let renderer = s.renderer(1.0);
    let frames: Vec<Frame> = [0, 10, 19]
        .map(|n| renderer.render_frame(&s.fx.project, at(n)).unwrap())
        .into();
    let red = |frame: &Frame, x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
        let pixels = y.flat_map(|y| x.clone().map(move |x| (x, y)));
        pixels.filter(|(x, y)| px(frame, *x, *y)[0] > 128).count()
    };
    assert_eq!(frames[0].data(), before.data(), "it starts at rest");
    let corner = |frame: &Frame| red(frame, 0..32, 0..32);
    assert_eq!([0, 1, 2].map(|i| corner(&frames[i])), [400; 3], "depth 0");
    let middle = |frame: &Frame| red(frame, 40..100, 40..100);
    let sizes = [0, 1, 2].map(|i| middle(&frames[i]));
    assert!(
        sizes[0] == 100 && sizes[1] > 110 && sizes[2] > 140,
        "{sizes:?}"
    );
}
