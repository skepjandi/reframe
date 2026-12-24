//! Whole projects on the graphics card against the processor. Without a card the renderer uses the
//! processor by itself and the pictures are the same.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::text::TextContent;
use reframe_core::{ColorBlending, ColorPrecision, ColorRange, ColorSettings};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer};

fn drawn(fx: &Fixture, graphics_card: bool) -> (Frame, bool) {
    let options = RenderOptions {
        graphics_card,
        ..RenderOptions::exact()
    };
    let renderer = Renderer::new(fx.root(), options).unwrap();
    let frame = renderer.render_frame(&fx.project, at(2)).unwrap();
    (frame, renderer.graphics_card().is_some())
}

/// Large enough that the card is used: a video, a turned and half transparent photo, one that moves with
/// blur, and a title.
fn composed() -> Fixture {
    let mut fx = Fixture::new();
    (fx.project.canvas.width, fx.project.canvas.height) = (1920, 1080);
    let video = fx.video("a.mkv", 6);
    fx.main_clip(video, 0, 6, 0);
    let photo = fx.image("b.png", &marked_frame(400, 300, 7));
    for blur in [0.0, 0.8] {
        let track = fx.overlay_track();
        let clip = fx.clip(track, ClipKind::Media { asset: photo }, 0, 6, 0);
        let clip = fx.clip_mut(clip);
        clip.opacity = 0.6;
        clip.transform.rotation = 12.0;
        clip.transform.scale_x = 0.7;
        clip.transform.position_x = 200.0 * blur;
        clip.motion_blur = blur;
    }
    let track = fx.overlay_track();
    let title = Box::new(TextContent::new("Hi"));
    fx.clip(track, ClipKind::Text(title), 0, 6, 0);
    fx.check();
    fx
}

#[test]
fn a_project_looks_the_same_on_the_card() {
    let mut fx = composed();
    let normal = ColorSettings::default();
    let light = ColorSettings {
        precision: ColorPrecision::High,
        blending: ColorBlending::Light,
        ..normal
    };
    let hdr = ColorSettings {
        range: ColorRange::Hdr,
        ..normal
    };
    for color in [normal, light, hdr] {
        fx.project.canvas.color = color;
        let (expected, used) = drawn(&fx, false);
        assert!(!used, "the option says no");
        let (card, used) = drawn(&fx, true);
        if !used {
            println!("no graphics card here");
        }
        let pairs = expected.data().iter().zip(card.data());
        let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        // One rounding step for each layer that lies on another.
        assert!(worst <= 4, "{color:?}: {worst}");
    }
}
