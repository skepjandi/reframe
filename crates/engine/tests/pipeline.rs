//! End-to-end checks through the public API only.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use reframe_engine::generate::{checkerboard, linear_gradient, noise, solid};
use reframe_engine::testing::{max_abs_diff, mean_abs_error, psnr};
use reframe_engine::{
    Background, BlendMode, ChromaKey, Ease, Layer, MaskShape, MaskSpec, ResizeFilter, Sampling,
    Transform, TransitionKind, chroma_key, composite, letterbox, render_layers, resize, transition,
};

fn opaque_noise(w: u32, h: u32, seed: u64) -> reframe_frame::Frame {
    let mut f = noise(w, h, seed).unwrap();
    for px in f.data_mut().as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    f
}

#[test]
fn every_transition_hits_both_endpoints_exactly() {
    let a = opaque_noise(31, 17, 1);
    let b = opaque_noise(31, 17, 2);
    let kinds = TransitionKind::catalog();
    assert!(kinds.len() >= 24, "only {} kinds", kinds.len());
    for kind in kinds {
        assert_eq!(
            transition(&a, &b, kind, 0.0, Ease::Linear).unwrap(),
            a,
            "{kind:?}"
        );
        assert_eq!(
            transition(&a, &b, kind, 1.0, Ease::Linear).unwrap(),
            b,
            "{kind:?}"
        );
    }
}

#[test]
fn render_layers_is_identical_on_one_and_many_threads() {
    let base = opaque_noise(97, 61, 3);
    let top = noise(40, 30, 4).unwrap();
    let mask = MaskSpec::new(MaskShape::Circle {
        center: [0.5, 0.5],
        radius: 0.35,
    })
    .render(97, 61)
    .unwrap();
    let layers = [
        Layer::new(&base, Transform::default()),
        Layer {
            opacity: 0.7,
            blend: BlendMode::SoftLight,
            mask: Some(&mask),
            ..Layer::new(
                &top,
                Transform {
                    rotation_deg: 33.0,
                    scale: [1.7, 1.2],
                    sampling: Sampling::Bicubic,
                    ..Transform::default()
                },
            )
        },
    ];
    let bg = Background::Solid([10, 20, 30, 255]);
    let render = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| render_layers(97, 61, &bg, &layers).unwrap())
    };
    let one = render(1);
    assert_eq!(one, render(2));
    assert_eq!(one, render(7));
}

#[test]
fn green_screen_composite_replaces_green_and_keeps_subject() {
    let mut fg = solid(40, 40, [0, 255, 0, 255]).unwrap();
    for y in 10..30 {
        for x in 10..30 {
            let i = (y * 40 + x) * 4;
            fg.data_mut()[i..i + 4].copy_from_slice(&[200, 40, 40, 255]);
        }
    }
    let keyed = chroma_key(&fg, &ChromaKey::green()).unwrap();
    let mut out = solid(40, 40, [20, 20, 220, 255]).unwrap();
    composite(&mut out, &keyed, BlendMode::Normal, 1.0, None).unwrap();
    assert_eq!(out.pixel(2, 2).unwrap(), [20, 20, 220, 255]);
    assert!(out.pixel(20, 20).unwrap()[0] > 190);
}

#[test]
fn letterbox_fills_bars_and_resize_round_trip_is_close() {
    let src = checkerboard(64, 36, 4, [255, 255, 255, 255], [0, 0, 0, 255]).unwrap();
    let out = letterbox(&src, 64, 64, &Background::Solid([9, 9, 9, 255])).unwrap();
    assert_eq!(out.pixel(0, 0).unwrap(), [9, 9, 9, 255]);
    assert_eq!(out.pixel(63, 63).unwrap(), [9, 9, 9, 255]);

    let smooth = linear_gradient(64, 64, [0, 0, 0, 255], [255, 255, 255, 255], 0.0).unwrap();
    let small = resize(&smooth, 32, 32, ResizeFilter::Lanczos3).unwrap();
    let back = resize(&small, 64, 64, ResizeFilter::Lanczos3).unwrap();
    assert!(psnr(&smooth, &back).unwrap() > 30.0);
    assert!(mean_abs_error(&smooth, &back).unwrap() < 4.0);
    assert!(max_abs_diff(&smooth, &smooth).unwrap() == 0);
}
