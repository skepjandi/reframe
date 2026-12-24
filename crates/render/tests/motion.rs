//! Animations, as they are drawn. Where a node or clip goes is compared with one that is put there
//! by hand.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::{Graphic, Node, NodeKind, Outline, Paint};
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{Animation, AnimationSlot, Heard, Listen, Order, Parts, Spread};
use reframe_core::project::Id;
use reframe_core::text::TextContent;
use reframe_core::time::Ticks;
use reframe_core::{Operation, Rgba, apply};
use reframe_engine::testing::{max_abs_diff, mean_abs_error};
use reframe_frame::{Audio, Frame};
use reframe_render::{RenderOptions, Renderer};

use AnimationSlot::{In, Loop, Once, Out};

const RED: Rgba = Rgba::new(230, 40, 20, 255);
const BLUE: Rgba = Rgba::new(20, 60, 220, 255);
/// Frames in every clip here.
const LENGTH: i64 = 20;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Node {
    Node {
        fill: Some(Paint::solid(RED)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(x, y, w, h)
    }
}

fn words(text: &str, size: f64) -> TextContent {
    TextContent {
        size,
        ..TextContent::new(text)
    }
}

fn animation(preset: &str, slot: AnimationSlot, frames: i64) -> Animation {
    Animation {
        ease: Some(Interpolation::Linear),
        ..Animation::new(preset, slot, at(frames))
    }
}

struct Scene {
    fx: Fixture,
    clip: Id,
    /// The ids of the nodes, in the order of the graphic.
    ids: Vec<Id>,
}

fn scene_in(mut fx: Fixture, kind: ClipKind) -> Scene {
    let track = fx.overlay_track();
    let op = Operation::AddClip {
        track,
        kind,
        start: Ticks::ZERO,
        duration: at(LENGTH),
        trim_in: Ticks::ZERO,
    };
    let made = apply(&mut fx.project, op).unwrap().created;
    Scene {
        fx,
        clip: made[0],
        ids: made[1..].to_vec(),
    }
}

/// On a black canvas of 200 by 100.
fn scene(kind: ClipKind) -> Scene {
    scene_in(Fixture::sized(200, 100), kind)
}

fn graphic(nodes: Vec<Node>) -> ClipKind {
    ClipKind::Graphic(Box::new(Graphic {
        nodes,
        ..Graphic::new(200.0, 100.0)
    }))
}

impl Scene {
    fn animate(mut self, animations: Vec<Animation>) -> Scene {
        let clip = self.clip;
        let add = Operation::AddAnimations { clip, animations };
        apply(&mut self.fx.project, add).unwrap();
        self
    }

    /// Puts animations on the first node.
    fn animate_first(self, animations: Vec<Animation>) -> Scene {
        let node = Some(self.ids[0]);
        let on = animations.into_iter().map(|a| Animation { node, ..a });
        let on = on.collect();
        self.animate(on)
    }

    fn renderer(&self, scale: f64) -> Renderer {
        let options = RenderOptions {
            preview_scale: scale,
            ..RenderOptions::default()
        };
        Renderer::new(self.fx.root(), options).unwrap()
    }

    fn scaled(&self, scale: f64, n: i64) -> Frame {
        let renderer = self.renderer(scale);
        renderer.render_frame(&self.fx.project, at(n)).unwrap()
    }

    fn frame(&self, n: i64) -> Frame {
        self.scaled(1.0, n)
    }
}

fn close(name: &str, a: &Frame, b: &Frame, most: u8, mean: f64) {
    let worst = max_abs_diff(a, b).unwrap();
    let average = mean_abs_error(a, b).unwrap();
    assert!(
        worst <= most && average <= mean,
        "{name}: {worst} {average:.3}"
    );
}

fn light(frame: &Frame, columns: std::ops::Range<u32>) -> f64 {
    let mut sum = 0.0;
    for y in 0..frame.height() {
        for x in columns.clone() {
            sum += f64::from(frame.pixel(x, y).unwrap()[0]);
        }
    }
    sum
}

#[test]
fn a_moved_node_is_where_the_offset_says() {
    let there = |change: &dyn Fn(&mut Node)| {
        let mut node = rect(60.0, 30.0, 40.0, 20.0);
        change(&mut node);
        scene(graphic(vec![node])).frame(0)
    };
    let cases: [(&str, i64, Frame); 6] = [
        // Half of the way left: a quarter of 200 pixels, and half as strong.
        ("slide_left", 5, there(&|n| (n.x, n.opacity) = (10.0, 0.5))),
        ("rise", 5, there(&|n| (n.y, n.opacity) = (33.0, 0.5))),
        (
            "grow",
            5,
            there(&|n| (n.scale_x, n.scale_y, n.opacity) = (1.25, 1.25, 0.5)),
        ),
        (
            "spin",
            5,
            there(&|n| {
                (n.scale_x, n.scale_y, n.opacity) = (0.75, 0.75, 0.5);
                n.rotation = -90.0;
            }),
        ),
        ("wipe_left", 5, there(&|n| n.width = Some(20.0))),
        (
            "wipe_down",
            5,
            there(&|n| (n.y, n.height) = (40.0, Some(10.0))),
        ),
    ];
    for (preset, frame, expected) in cases {
        let scene = scene(graphic(vec![rect(60.0, 30.0, 40.0, 20.0)]));
        let scene = scene.animate_first(vec![animation(preset, In, 10)]);
        close(preset, &scene.frame(frame), &expected, 2, 0.05);
        assert_eq!(scene.frame(12), there(&|_| {}), "{preset} rests");
    }
}

#[test]
fn the_same_presets_move_whole_clips() {
    let mut fx = Fixture::sized(200, 100);
    let picture = Frame::from_rgba(100, 100, [230, 40, 20, 255].repeat(10_000)).unwrap();
    let image = fx.image("red.png", &picture);
    let clip = fx.main_clip(image, 0, LENGTH, 0);
    let mut scene = Scene {
        fx,
        clip,
        ids: Vec::new(),
    };
    scene = scene.animate(vec![
        animation("wipe_right", In, 10),
        animation("blur", Out, 5),
    ]);
    let half = scene.frame(5);
    assert!(light(&half, 0..99) == 0.0);
    assert_eq!(half.pixel(101, 50).unwrap(), [230, 40, 20, 255]);
    assert_eq!(scene.frame(10).pixel(51, 50).unwrap(), [230, 40, 20, 255]);
    let going = scene.frame(17);
    let red = |x| going.pixel(x, 50).unwrap()[0];
    let (outside, edge, middle) = (red(48), red(51), red(100));
    assert!(
        0 < outside && outside < edge && edge < middle && middle < 230,
        "{outside} {edge} {middle}"
    );
}

#[test]
fn an_outline_is_drawn_along_its_line() {
    let kind = NodeKind::Path {
        data: "M0 0 H100".into(),
        view: None,
        rule: Default::default(),
    };
    let line = Node {
        stroke: Some(Outline::new(RED, 10.0)),
        ..Node::new(kind).at(50.0, 50.0, 100.0, 1.0)
    };
    let scene = scene(graphic(vec![line])).animate_first(vec![animation("draw", In, 10)]);
    for (frame, share) in [(1, 0.1), (5, 0.5), (9, 0.9), (10, 1.0)] {
        let drawn = light(&scene.frame(frame), 0..200) / (230.0 * 1000.0);
        assert!((drawn - share).abs() < 0.01, "{frame}: {drawn}");
    }
}

#[test]
fn a_shape_turns_into_another() {
    let mut morph = animation("morph", Once, 10);
    morph.path = Some("M0 0 H80 V40 H0 Z".into());
    let scene = scene(graphic(vec![rect(20.0, 20.0, 40.0, 20.0)]));
    let scene = scene.animate_first(vec![morph]);
    // All of the way in the middle of the animation.
    let expected = self::scene(graphic(vec![rect(20.0, 20.0, 80.0, 40.0)]));
    close("morph", &scene.frame(5), &expected.frame(0), 2, 0.05);
    // A quarter of the time is about 0.707 of the way.
    let part = std::f64::consts::FRAC_PI_4.sin();
    let (w, h) = (40.0 + 40.0 * part, 20.0 + 20.0 * part);
    let mut quarter = animation("morph", Once, 8);
    quarter.path = Some("M0 0 H80 V40 H0 Z".into());
    let scene = self::scene(graphic(vec![rect(20.0, 20.0, 40.0, 20.0)]));
    let scene = scene.animate_first(vec![quarter]);
    let expected = self::scene(graphic(vec![rect(20.0, 20.0, w, h)]));
    close("on its way", &scene.frame(2), &expected.frame(0), 2, 0.05);
}

#[test]
fn a_glow_is_outside_of_what_glows_and_not_in_it() {
    let node = rect(80.0, 30.0, 40.0, 40.0);
    let scene = scene(graphic(vec![node])).animate_first(vec![animation("highlight", Once, 10)]);
    let (rest, lit) = (scene.frame(0), scene.frame(5));
    let outside = |frame: &Frame| frame.pixel(76, 50).unwrap()[0];
    assert_eq!(outside(&rest), 0);
    assert!(outside(&lit) > 20, "{}", outside(&lit));
    let inside = |frame: &Frame| frame.pixel(100, 50).unwrap()[0];
    assert!(inside(&lit) >= inside(&rest));
    assert_eq!(scene.frame(10), rest);
}

#[test]
fn children_follow_one_another() {
    let bars = (0..4u32).map(|i| rect(f64::from(i) * 50.0, 0.0, 50.0, 100.0));
    let mut fade = animation("fade", In, 2);
    fade.spread = Some(Spread {
        over: Parts::Children,
        time: at(6),
        from: Order::Last,
    });
    let scene = scene(graphic(bars.collect())).animate(vec![fade]);
    let seen = |frame: i64| {
        let picture = scene.frame(frame);
        [25, 75, 125, 175].map(|x| picture.pixel(x, 50).unwrap()[0])
    };
    assert_eq!(seen(0), [0, 0, 0, 0]);
    assert_eq!(seen(2), [0, 0, 0, 230]);
    assert_eq!(seen(5), [0, 115, 230, 230]);
    assert_eq!(seen(8), [230; 4]);
}

#[test]
fn a_group_fades_as_one_thing() {
    let group = Node::group(vec![
        rect(20.0, 20.0, 60.0, 60.0),
        rect(50.0, 20.0, 60.0, 60.0),
    ]);
    let group = group.at(0.0, 0.0, 200.0, 100.0);
    let scene = scene(graphic(vec![group])).animate_first(vec![animation("fade", In, 10)]);
    let half = scene.frame(5);
    // Where both lie on each other it is not denser.
    assert_eq!(half.pixel(65, 50), half.pixel(30, 50));
}

#[test]
fn letters_come_one_after_the_other_in_a_clip_and_in_a_graphic() {
    let content = words("HHHH", 40.0);
    let node = Node::text(content.clone()).at(20.0, 20.0, 160.0, 60.0);
    let kinds = [ClipKind::Text(Box::new(content)), graphic(vec![node])];
    for (i, kind) in kinds.into_iter().enumerate() {
        let mut letters = animation("type", In, 1);
        letters.spread = Some(Spread {
            over: Parts::Letters,
            time: at(9),
            from: Order::First,
        });
        let scene = scene(kind);
        let still = scene.frame(0);
        let scene = match i {
            0 => scene.animate(vec![letters]),
            _ => scene.animate_first(vec![letters]),
        };
        let all = light(&still, 0..200);
        for (frame, count) in [(0, 0.0), (1, 1.0), (4, 2.0), (7, 3.0), (10, 4.0)] {
            let part = light(&scene.frame(frame), 0..200) / all;
            assert!((part - count / 4.0).abs() < 0.01, "{i} {frame}: {part}");
        }
        assert_eq!(scene.frame(11), still);
    }
}

#[test]
fn a_text_does_not_jump_when_its_letters_come_to_rest() {
    // The letters come from outside of the picture that the resting text has.
    let scene = scene(ClipKind::Text(Box::new(words("Hi there", 30.0))));
    let still = scene.frame(0);
    let mut fall = animation("slide_up", In, 10);
    fall.spread = Some(Spread {
        over: Parts::Words,
        time: Ticks::ZERO,
        from: Order::First,
    });
    fall.strength = 0.001;
    let scene = scene.animate(vec![fall]);
    let last = scene.frame(9);
    // Nine tenths there; a tenth of the strength is lost in opacity.
    let ratio = light(&last, 0..200) / light(&still, 0..200);
    assert!((ratio - 0.9).abs() < 0.02, "{ratio}");
    let mean = |frame: &Frame| {
        let (mut x_sum, mut y_sum, mut sum) = (0.0, 0.0, 0.0);
        for y in 0..100 {
            for x in 0..200 {
                let value = f64::from(frame.pixel(x, y).unwrap()[0]);
                x_sum += value * f64::from(x);
                y_sum += value * f64::from(y);
                sum += value;
            }
        }
        [x_sum / sum, y_sum / sum]
    };
    let (a, b) = (mean(&last), mean(&still));
    let off = (a[0] - b[0]).hypot(a[1] - b[1]);
    assert!(off < 0.1, "{a:?} {b:?}");
}

#[test]
fn text_moves_smoothly_and_rests_where_it_was() {
    let node = Node::text(words("Title", 40.0)).at(40.0, 20.0, 160.0, 60.0);
    let scene = scene(graphic(vec![node]));
    let still = scene.frame(0);
    let mut rise = animation("path", In, 10);
    rise.path = Some("M0 0 V8".into());
    let scene = scene.animate_first(vec![rise]);
    let height = |frame: &Frame| {
        let (mut weight, mut sum) = (0.0, 0.0);
        for y in 0..100 {
            for x in 0..200 {
                let value = f64::from(frame.pixel(x, y).unwrap()[0]);
                weight += value * f64::from(y);
                sum += value;
            }
        }
        weight / sum
    };
    let rest = height(&still);
    for frame in 0..=10 {
        let expected = rest - 8.0 + 0.8 * frame as f64;
        let now = height(&scene.frame(frame));
        assert!((now - expected).abs() < 0.12, "{frame}: {now} {expected}");
    }
    assert_eq!(scene.frame(10), still);
}

#[test]
fn any_frame_can_be_drawn_first() {
    let nodes = vec![
        rect(10.0, 10.0, 60.0, 30.0),
        Node::text(words("Any order", 20.0)).at(20.0, 60.0, 160.0, 30.0),
    ];
    let mut letters = animation("pop", In, 5);
    letters.spread = Some(Spread {
        over: Parts::Letters,
        time: at(5),
        from: Order::Random,
    });
    let make = || {
        let scene = scene(graphic(nodes.clone()));
        let text = Some(scene.ids[1]);
        let letters = Animation {
            node: text,
            ..letters.clone()
        };
        let fall = Animation {
            node: text,
            ..animation("blur", Out, 5)
        };
        let first = Some(scene.ids[0]);
        let wiggle = Animation {
            node: first,
            ..animation("wiggle", Loop, 7)
        };
        scene.animate(vec![letters, fall, wiggle])
    };
    let scene = make();
    let renderer = scene.renderer(1.0);
    let draw = |n: i64| renderer.render_frame(&scene.fx.project, at(n)).unwrap();
    let forward: Vec<Frame> = (0..LENGTH).map(draw).collect();
    for n in (0..LENGTH).rev() {
        assert_eq!(draw(n), forward[n as usize], "{n} again");
        assert_eq!(make().frame(n), forward[n as usize], "{n} alone");
    }
    // The preview is the same picture, smaller.
    for n in [3, 8, 17] {
        let half = reframe_engine::resize(
            &forward[n as usize],
            100,
            50,
            reframe_engine::ResizeFilter::Area,
        );
        let mean = mean_abs_error(&scene.scaled(0.5, n), &half.unwrap()).unwrap();
        assert!(mean < 4.0, "{n}: {mean}");
    }
}

#[test]
fn a_node_grows_with_the_sound_it_listens_to() {
    let mut fx = Fixture::sized(200, 100);
    // Silent first, loud from the tenth frame on.
    let rate = 48_000;
    let quiet = (Ticks(at(10).0).as_secs_f64() * f64::from(rate)) as usize;
    let tone = sine(rate, 1, rate as usize * 2, 440.0, 0.9);
    let mut samples = tone.samples().to_vec();
    samples[..quiet].fill(0.0);
    let sound = Audio::from_interleaved(rate, 1, samples).unwrap();
    let asset = fx.audio_file("tone.wav", &sound);
    let track = fx.audio_track();
    let music = fx.clip(track, ClipKind::Media { asset }, 0, LENGTH, 0);
    let mut scene = scene_in(fx, graphic(vec![rect(80.0, 30.0, 40.0, 40.0)]));
    let mut size = animation("sound_size", Loop, 1);
    size.listen = Some(Listen {
        clip: music,
        to: Heard::Loudness,
    });
    scene = scene.animate_first(vec![size]);
    let width = |scene: &Scene, n| light(&scene.frame(n), 0..200) / 230.0;
    assert_eq!(width(&scene, 3), 1600.0);
    let loud = width(&scene, 15);
    assert!(loud > 1600.0 * 1.4 && loud < 1600.0 * 1.6, "{loud}");
    // Without the clip there is nothing to hear.
    let gone = Operation::DeleteClip {
        clip: music,
        ripple: false,
    };
    apply(&mut scene.fx.project, gone).unwrap();
    assert_eq!(width(&scene, 15), 1600.0);
}

#[test]
fn unknown_presets_and_wild_numbers_draw_something() {
    let nodes = vec![Node {
        stroke: Some(Outline::new(BLUE, 3.0)),
        ..rect(10.0, 10.0, 60.0, 30.0)
    }];
    let presets = reframe_core::motion::IN_OUT;
    for preset in presets
        .into_iter()
        .chain(["draw", "type", "from_the_future"])
    {
        for strength in [-10.0, 0.0, 10.0] {
            let wild = Animation {
                strength,
                duration: Ticks(1),
                ..animation(preset, In, 1)
            };
            let long = Animation {
                strength,
                duration: Ticks(i64::MAX),
                delay: Ticks(i64::MAX),
                ..animation(preset, Out, 1)
            };
            let scene = scene(graphic(nodes.clone())).animate_first(vec![wild, long]);
            scene.fx.project.validate().unwrap();
            let clip: &Clip = scene.fx.project.clip(scene.clip).unwrap();
            assert_eq!(clip.animations.len(), 2);
            scene.frame(0);
            scene.frame(LENGTH - 1);
        }
    }
}
