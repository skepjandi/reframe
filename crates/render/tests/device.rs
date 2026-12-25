//! Devices in graphics: what is on their screens, when, and where.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::device::{Device, DeviceModel, Screen, Touch};
use reframe_core::graphic::{Graphic, ImageFit, Node, NodeKind, Paint};
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::op::Edge;
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::time::Ticks;
use reframe_core::{Operation, Rgba, apply};
use reframe_frame::Frame;

const W: u32 = 320;
const H: u32 = 180;

/// Facing the viewer, with nothing that changes colours.
fn plain(model: DeviceModel) -> Device {
    Device {
        model,
        glare: 0.0,
        shadow: 0.0,
        ..Device::default()
    }
}

fn frame(fx: &Fixture, n: i64) -> Frame {
    fx.project.validate().unwrap();
    fx.renderer().render_frame(&fx.project, at(n)).unwrap()
}

/// A video whose pictures are each of one colour, on the screen of `device`.
fn filmed(device: Device) -> (Fixture, Id) {
    let mut fx = Fixture::sized(W, H);
    let video = fx.video_with("v.mkv", 96, 54, 40, |n| index_frame(96, 54, n));
    let track = fx.overlay_track();
    let clip = fx.clip(track, ClipKind::Media { asset: video }, 0, 20, 5);
    apply(&mut fx.project, Operation::PutOnDevice { clip, device }).unwrap();
    (fx, clip)
}

fn device_of(fx: &mut Fixture, clip: Id) -> &mut Device {
    let ClipKind::Graphic(graphic) = &mut fx.clip_mut(clip).kind else {
        panic!("a graphic");
    };
    match &mut graphic.nodes[0].kind {
        NodeKind::Device(device) => device,
        _ => panic!("a device"),
    }
}

fn node_of(fx: &Fixture, clip: Id) -> Id {
    let ClipKind::Graphic(graphic) = &fx.project.clip(clip).unwrap().kind else {
        panic!("a graphic");
    };
    graphic.nodes.last().unwrap().id
}

fn shows(fx: &Fixture, n: i64, picture: u32) {
    let shown = frame(fx, n);
    // Not in the middle, where some screens have nothing but the picture as well.
    for (x, y) in [(W / 2, H / 2), (W / 2 - 20, H / 2 + 15)] {
        assert_px(&shown, x, y, palette(picture), 1, &format!("frame {n}"));
    }
}

#[test]
fn a_video_on_a_screen_is_frame_exact_and_has_its_colours() {
    for flat in [false, true] {
        for model in DeviceModel::ALL {
            let (fx, _) = filmed(Device {
                flat,
                ..plain(model)
            });
            for n in [0, 1, 7, 19] {
                shows(&fx, n, 5 + n as u32);
            }
        }
    }
}

#[test]
fn cutting_the_clip_does_not_move_what_is_on_the_screen() {
    let (mut fx, clip) = filmed(plain(DeviceModel::Monitor));
    apply(&mut fx.project, Operation::SplitClip { clip, at: at(8) }).unwrap();
    for n in [0, 7, 8, 9, 19] {
        shows(&fx, n, 5 + n as u32);
    }
    let (mut fx, clip) = filmed(plain(DeviceModel::Monitor));
    let trim = |delta| Operation::TrimClip {
        clip,
        edge: Edge::Head,
        delta: at(delta),
        ripple: false,
    };
    apply(&mut fx.project, trim(6)).unwrap();
    shows(&fx, 6, 11);
    apply(&mut fx.project, trim(-6)).unwrap();
    shows(&fx, 0, 5);
}

#[test]
fn a_fast_video_plays_fast_on_a_screen() {
    let (mut fx, clip) = filmed(plain(DeviceModel::Monitor));
    let Some(Screen::Media { speed, .. }) = &mut device_of(&mut fx, clip).screen else {
        panic!("a video");
    };
    *speed = 2.0;
    for n in [0, 3, 15] {
        shows(&fx, n, 5 + 2 * n as u32);
    }
    // After its end the last picture stays.
    shows(&fx, 19, 39);
}

#[test]
fn diving_in_ends_with_the_screen_and_nothing_else() {
    for flat in [false, true] {
        for model in DeviceModel::ALL {
            let device = Device {
                flat,
                turn: 35.0,
                tilt: -12.0,
                roll: 6.0,
                ..Device {
                    model,
                    ..Device::default()
                }
            };
            let (mut fx, clip) = filmed(device);
            let dive = Animation {
                node: Some(node_of(&fx, clip)),
                ..Animation::new("dive", AnimationSlot::In, at(10))
            };
            let animations = vec![dive];
            apply(
                &mut fx.project,
                Operation::AddAnimations { clip, animations },
            )
            .unwrap();
            let first = frame(&fx, 0);
            for (x, y) in [
                (0, 0),
                (W - 1, 0),
                (0, H - 1),
                (W - 1, H - 1),
                (W / 2, H / 2),
            ] {
                assert_px(&first, x, y, palette(5), 2, &format!("{model:?} {flat}"));
            }
            // On the way and at rest, there is something else to see.
            assert_ne!(px(&frame(&fx, 12), 0, 0), palette(17), "{model:?} {flat}");
        }
    }
}

#[test]
fn what_stands_still_is_the_same_picture_and_a_turn_is_not() {
    let mut fx = Fixture::sized(W, H);
    let image = fx.image("i.png", &marked_frame(120, 60, 4));
    let track = fx.overlay_track();
    let clip = fx.clip(track, ClipKind::Media { asset: image }, 0, 20, 0);
    let device = plain(DeviceModel::Phone);
    apply(&mut fx.project, Operation::PutOnDevice { clip, device }).unwrap();
    let renderer = fx.renderer();
    let draw = |fx: &Fixture, n| renderer.render_frame(&fx.project, at(n)).unwrap();
    assert_eq!(draw(&fx, 0).data(), draw(&fx, 15).data());
    let node = node_of(&fx, clip);
    let path: PropertyPath = format!("node.{}.device.turn", node.0).parse().unwrap();
    for (time, value) in [(0, 0.0), (19, 90.0)] {
        let key = Operation::SetKeyframe {
            clip,
            path: path.clone(),
            time: at(time),
            value: value.into(),
            interpolation: Interpolation::Linear,
        };
        apply(&mut fx.project, key).unwrap();
    }
    assert_ne!(draw(&fx, 0).data(), draw(&fx, 15).data());
}

/// Any node can be on a screen; it is not drawn beside the device as well.
#[test]
fn a_node_on_a_screen_fills_it() {
    let green = Rgba::new(20, 200, 90, 255);
    let mut fx = Fixture::sized(W, H);
    let track = fx.overlay_track();
    let card = Node {
        id: Id(1),
        fill: Some(Paint::solid(green)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(-500.0, 3.0, 160.0, 90.0)
    };
    let device = Device {
        screen: Some(Screen::Node { node: Id(1) }),
        ..plain(DeviceModel::Monitor)
    };
    let device = Node {
        id: Id(2),
        ..Node::new(NodeKind::Device(Box::new(device))).at(0.0, 0.0, 320.0, 180.0)
    };
    let graphic = Graphic {
        nodes: vec![card, device],
        ..Graphic::new(320.0, 180.0)
    };
    let add = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(graphic)),
        start: Ticks::ZERO,
        duration: at(10),
        trim_in: Ticks::ZERO,
    };
    let clip = apply(&mut fx.project, add).unwrap().created[0];
    let shown = frame(&fx, 0);
    assert_px(&shown, W / 2, H / 2, [20, 200, 90, 255], 1, "the screen");
    assert_eq!(px(&shown, 2, 50), [0, 0, 0, 255], "nothing beside it");

    let ClipKind::Graphic(graphic) = &fx.project.clip(clip).unwrap().kind else {
        panic!("a graphic");
    };
    let node = graphic.nodes[0].id;
    apply(&mut fx.project, Operation::DeleteNode { clip, node }).unwrap();
    let dark = px(&frame(&fx, 0), W / 2, H / 2);
    assert!(dark.iter().take(3).all(|v| *v < 60), "it is off: {dark:?}");
}

#[test]
fn a_tap_is_seen_only_while_it_happens() {
    let (mut fx, clip) = filmed(plain(DeviceModel::Monitor));
    let tap = Touch {
        at: at(5),
        x: 0.5,
        y: 0.5,
        to: None,
        duration: at(4),
    };
    device_of(&mut fx, clip).touches = vec![tap];
    shows(&fx, 2, 7);
    let (pressed, own) = (frame(&fx, 8), palette(13));
    let light = |y: &u32| (0..3).all(|i| px(&pressed, W / 2, *y)[i] > own[i] + 5);
    let high = (0..H).filter(light).count();
    assert!((10..40).contains(&high), "{high} pixels of a finger");
    shows(&fx, 19, 24);
}

#[test]
fn only_what_can_be_shown_goes_on_a_screen() {
    let mut fx = Fixture::sized(W, H);
    let sound = fx.audio_file("s.wav", &sine(48_000, 1, 48_000, 440.0, 0.2));
    let graphic = |screen| {
        let device = Device {
            screen: Some(screen),
            ..Device::default()
        };
        let node = Node::new(NodeKind::Device(Box::new(device))).at(0.0, 0.0, 10.0, 10.0);
        ClipKind::Graphic(Box::new(Graphic {
            nodes: vec![Node { id: Id(7), ..node }],
            ..Graphic::new(100.0, 100.0)
        }))
    };
    let track = fx.overlay_track();
    let mut refused = |kind| {
        let add = Operation::AddClip {
            track,
            kind,
            start: Ticks::ZERO,
            duration: at(5),
            trim_in: Ticks::ZERO,
        };
        apply(&mut fx.project, add).is_err()
    };
    let media = |asset| Screen::Media {
        asset,
        from: Ticks::ZERO,
        speed: 1.0,
        fit: ImageFit::Cover,
    };
    assert!(refused(graphic(media(sound))), "a sound");
    assert!(refused(graphic(Screen::Node { node: Id(7) })), "itself");
    assert!(refused(graphic(Screen::Node { node: Id(8) })), "nothing");
}

/// What only the topmost nodes may have does not stand in the way, and marks go along.
#[test]
fn a_whole_graphic_goes_on_a_screen() {
    let mut fx = Fixture::sized(W, H);
    let track = fx.overlay_track();
    let card = Node {
        safe: true,
        depth: 0.3,
        fill: Some(Paint::solid(Rgba::new(20, 200, 90, 255))),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(0.0, 0.0, 320.0, 180.0)
    };
    let add = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(Graphic {
            nodes: vec![card],
            ..Graphic::new(320.0, 180.0)
        })),
        start: Ticks::ZERO,
        duration: at(10),
        trim_in: Ticks::ZERO,
    };
    let clip = apply(&mut fx.project, add).unwrap().created[0];
    let device = plain(DeviceModel::Monitor);
    apply(&mut fx.project, Operation::PutOnDevice { clip, device }).unwrap();
    let shown = frame(&fx, 0);
    assert_px(&shown, W / 2, H / 2, [20, 200, 90, 255], 1, "the screen");
    let ends = fx.project.to_json().unwrap();
    assert_eq!(reframe_core::Project::from_json(&ends).unwrap(), fx.project);
}
