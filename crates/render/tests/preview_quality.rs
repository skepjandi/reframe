#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A smaller preview is the export scaled down, whatever is done to a clip, and it decodes no more
//! than it shows.

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::effects::ParamValue;
use reframe_core::text::TextContent;
use reframe_core::visual::{Mask, MaskShape};
use reframe_core::{Id, Operation};
use reframe_engine::ResizeFilter;
use reframe_frame::Frame;
use reframe_render::{Quality, Renderer};

const WIDE: (u32, u32) = (640, 360);

/// Colour fields with hard edges and a slow gradient, moving with `n`.
fn detailed(w: u32, h: u32, n: u32) -> Frame {
    let mut frame = Frame::new(w, h).unwrap();
    for (i, px) in frame
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let field = if ((x + 4 * n) / 40 + y / 40).is_multiple_of(2) {
            170
        } else {
            60
        };
        let slope = (x * 80 / w) as u8;
        *px = [field + slope, 200 - slope, (y * 200 / h) as u8 + 20, 255];
    }
    frame
}

/// A project of 640x360 with one video of `size` on the main track.
fn project(size: (u32, u32)) -> (Fixture, Id) {
    let mut fx = Fixture::sized(WIDE.0, WIDE.1);
    let (w, h) = size;
    let video = fx.video_with("v.mkv", w, h, 12, move |n| detailed(w, h, n));
    let clip = fx.main_clip(video, 0, 12, 0);
    (fx, clip)
}

fn scaled(scale: f64) -> Quality {
    Quality {
        scale,
        use_proxies: false,
    }
}

/// The likeness (PSNR, dB) of the preview at `scale` to the full frame resized to it.
fn likeness(fx: &Fixture, renderer: &Renderer, scale: f64) -> f64 {
    let full = renderer.render_frame(&fx.project, at(3)).unwrap();
    let small = renderer
        .render_frame_with(&fx.project, at(3), scaled(scale))
        .unwrap();
    let (w, h) = (small.width(), small.height());
    let expected = reframe_engine::resize(&full, w, h, ResizeFilter::Area).unwrap();
    psnr(&small, &expected)
}

fn blur(fx: &mut Fixture, clip: Id) {
    let add = Operation::AddEffect {
        clip,
        id: "gaussian_blur".into(),
        params: [("radius".to_owned(), ParamValue::Float(12.0))].into(),
        index: None,
    };
    reframe_core::apply(&mut fx.project, add).unwrap();
}

#[test]
fn a_smaller_preview_looks_like_the_export() {
    type Change = fn(&mut Fixture, Id);
    let cases: [(&str, Change); 6] = [
        ("plain", |_, _| {}),
        ("blurred", blur),
        ("masked", |fx, id| {
            let mut mask = Mask::new(MaskShape::Circle);
            mask.feather = 20.0;
            fx.clip_mut(id).mask = Some(mask);
        }),
        ("cropped and enlarged", |fx, id| {
            let transform = &mut fx.clip_mut(id).transform;
            transform.crop.left = 0.3;
            transform.scale_x = 1.5;
            transform.scale_y = 1.5;
            transform.rotation = 20.0;
        }),
        ("sticker and title", |fx, _| {
            let sticker = fx.video_with("s.mkv", 320, 180, 12, |n| detailed(320, 180, n));
            let track = fx.overlay_track();
            let kind = ClipKind::Sticker { asset: sticker };
            let placed = fx.clip(track, kind, 0, 12, 0);
            fx.clip_mut(placed).transform.position_x = 100.0;
            let track = fx.overlay_track();
            let mut title = TextContent::new("Title");
            title.size = 90.0;
            fx.clip(track, ClipKind::Text(Box::new(title)), 0, 12, 0);
        }),
        ("blurred behind", |fx, id| {
            fx.project.canvas.background = reframe_core::Background::BlurMain { radius: 5.0 };
            fx.clip_mut(id).transform.scale_x = 0.5;
            fx.clip_mut(id).transform.scale_y = 0.5;
        }),
    ];
    for (name, change) in cases {
        let (mut fx, clip) = project((1280, 720));
        change(&mut fx, clip);
        fx.check();
        let renderer = fx.renderer();
        for scale in [0.5, 0.25] {
            let db = likeness(&fx, &renderer, scale);
            assert!(db > 26.0, "{name} at {scale}: {db:.1} dB");
        }
    }
}

/// A blur of so many pixels is as strong with a proxy or a small preview as in the export.
#[test]
fn effects_measured_in_pixels_keep_their_strength() {
    let (mut fx, clip) = project((1280, 720));
    blur(&mut fx, clip);
    fx.check();
    let renderer = fx.renderer();
    // How much of a hard edge is left: the largest step between neighbours in a row.
    let step = |frame: &Frame| {
        let y = frame.height() / 2;
        let red = |x: u32| i32::from(px(frame, x, y)[0]);
        let steps = (1..frame.width()).map(|x| (red(x) - red(x - 1)).abs());
        f64::from(steps.max().unwrap()) * f64::from(frame.width())
    };
    let full = step(&renderer.render_frame(&fx.project, at(3)).unwrap());
    let half = renderer
        .render_frame_with(&fx.project, at(3), scaled(0.5))
        .unwrap();
    let ratio = step(&half) / full;
    assert!(
        (0.7..1.4).contains(&ratio),
        "the edge is {ratio:.2} times as steep"
    );
}

#[test]
fn a_preview_decodes_no_more_than_it_shows_and_never_opens_the_file_again() {
    let (mut fx, clip) = project((1280, 720));
    fx.check();
    let renderer = fx.renderer();
    let bytes = |renderer: &Renderer| renderer.cache_stats().bytes;
    let quarter = 1280 * 720 / 16 * 4;
    renderer
        .render_frame_with(&fx.project, at(0), scaled(0.5))
        .unwrap();
    assert_eq!(bytes(&renderer), quarter);
    // Twice as large on the canvas needs twice the picture.
    fx.clip_mut(clip).transform.scale_x = 1.9;
    renderer
        .render_frame_with(&fx.project, at(1), scaled(0.5))
        .unwrap();
    assert_eq!(bytes(&renderer), quarter + 4 * quarter);
    // At full scale nothing is lost.
    renderer.render_frame(&fx.project, at(2)).unwrap();
    assert_eq!(bytes(&renderer), quarter + 4 * quarter + 16 * quarter);
    assert_eq!(renderer.counters().decoders_opened, 1);
    assert_eq!(renderer.counters().seeks, 1);
}

#[test]
fn decoding_ahead_opens_the_next_clip_and_leaves_the_playing_one_alone() {
    let mut fx = Fixture::new();
    let video = fx.video("a.mkv", 120);
    fx.main_clip(video, 0, 10, 0);
    // A jump cut inside one recording, five frames ahead at 10 frames per second.
    fx.main_clip(video, 10, 10, 80);
    fx.check();
    let renderer = fx.renderer();
    let quality = scaled(1.0);
    let expected = fx.renderer();
    for n in 0..20 {
        let before = renderer.counters();
        let frame = renderer
            .render_frame_with(&fx.project, at(n), quality)
            .unwrap();
        if n == 10 {
            let now = renderer.counters();
            assert_eq!(now, before, "the first picture after the cut was ready");
        }
        assert_eq!(frame, expected.render_frame(&fx.project, at(n)).unwrap());
        renderer.decode_ahead(&fx.project, at(n), quality);
    }
    let counters = renderer.counters();
    assert_eq!(counters.decoders_opened, 2);
    assert!(counters.seeks <= 2, "{} seeks", counters.seeks);
}
