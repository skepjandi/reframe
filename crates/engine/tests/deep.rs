//! The compositor on half-float pictures: the same picture as on bytes, with highlights intact.

#![allow(clippy::unwrap_used)]

use reframe_engine::generate::noise;
use reframe_engine::{
    BlendMode, BlurKind, ChromaKey, Ease, ResizeFilter, Sampling, Transform, TransitionKind, blur,
    chroma_key, composite, composite_in, resize, transform_frame, transition,
};
use reframe_frame::{Bright, DeepFrame, Fine, Frame, HdrFrame, Light, Sample};

fn deep(frame: &Frame) -> DeepFrame {
    let data = frame.data().iter().map(|v| Fine::from_byte(*v)).collect();
    DeepFrame::from_rgba(frame.width(), frame.height(), data).unwrap()
}

fn opaque(seed: u64) -> Frame {
    let mut frame = noise(24, 16, seed).unwrap();
    for pixel in frame.data_mut().as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    frame
}

fn assert_close(normal: &Frame, precise: &DeepFrame, what: &str) {
    for (i, (a, b)) in normal.data().iter().zip(precise.data()).enumerate() {
        let difference = (a.level() - b.level()).abs();
        assert!(
            difference <= 1.01,
            "{what}, sample {i}: {a} and {}",
            b.level()
        );
    }
}

fn grey(value: f32) -> HdrFrame {
    let value = Bright::from_unit(value);
    HdrFrame::filled(1, 1, [value, value, value, Bright::FULL]).unwrap()
}

fn red(frame: &HdrFrame) -> f32 {
    frame.pixel(0, 0).unwrap()[0].unit()
}

#[test]
fn every_blend_mode_agrees_with_bytes() {
    let (below, above) = (opaque(1), opaque(2));
    for mode in BlendMode::ALL {
        let mut normal = below.clone();
        composite(&mut normal, &above, mode, 0.7, None).unwrap();
        let mut precise = deep(&below);
        composite(&mut precise, &deep(&above), mode, 0.7, None).unwrap();
        assert_close(&normal, &precise, mode.as_str());
    }
}

#[test]
fn every_transition_agrees_with_bytes() {
    let (a, b) = (opaque(3), opaque(4));
    for kind in TransitionKind::catalog() {
        let normal = transition(&a, &b, kind, 0.4, Ease::Linear).unwrap();
        let precise = transition(&deep(&a), &deep(&b), kind, 0.4, Ease::Linear).unwrap();
        assert_close(&normal, &precise, kind.name());
    }
}

#[test]
fn placing_scaling_blurring_and_keying_agree_with_bytes() {
    let frame = opaque(5);
    let precise = deep(&frame);
    for sampling in [Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic] {
        let placed = Transform {
            rotation_deg: 20.0,
            scale: [1.3, 0.8],
            sampling,
            ..Transform::default()
        };
        assert_close(
            &transform_frame(&frame, &placed, 30, 20).unwrap(),
            &transform_frame(&precise, &placed, 30, 20).unwrap(),
            "transform",
        );
    }
    assert_close(
        &resize(&frame, 11, 7, ResizeFilter::Area).unwrap(),
        &resize(&precise, 11, 7, ResizeFilter::Area).unwrap(),
        "resize",
    );
    assert_close(
        &blur(&frame, 3.0, BlurKind::Gaussian).unwrap(),
        &blur(&precise, 3.0, BlurKind::Gaussian).unwrap(),
        "blur",
    );
    assert_close(
        &chroma_key(&frame, &ChromaKey::green()).unwrap(),
        &chroma_key(&precise, &ChromaKey::green()).unwrap(),
        "chroma key",
    );
}

#[test]
fn no_blend_mode_clips_or_inverts_a_highlight_under_a_neutral_layer() {
    // The colour each mode leaves the backdrop alone with.
    let neutral = [
        (BlendMode::Multiply, 1.0),
        (BlendMode::Screen, 0.0),
        (BlendMode::Darken, 4.0),
        (BlendMode::Lighten, 0.0),
        (BlendMode::Difference, 0.0),
        (BlendMode::Exclusion, 0.0),
        (BlendMode::Add, 0.0),
        (BlendMode::ColorDodge, 0.0),
    ];
    for (mode, value) in neutral {
        let mut canvas = grey(3.0);
        composite(&mut canvas, &grey(value), mode, 1.0, None).unwrap();
        assert!(
            (red(&canvas) - 3.0).abs() < 0.01,
            "{mode:?}: {}",
            red(&canvas)
        );
    }
}

#[test]
fn highlights_survive_scaling_and_transitions() {
    let three = Bright::from_unit(3.0);
    let bright = HdrFrame::filled(8, 8, [three, three, three, Bright::FULL]).unwrap();
    for sampling in [Sampling::Bilinear, Sampling::Bicubic] {
        let placed = Transform {
            scale: [1.7, 1.7],
            sampling,
            ..Transform::default()
        };
        let out = transform_frame(&bright, &placed, 8, 8).unwrap();
        assert!((out.pixel(4, 4).unwrap()[0].unit() - 3.0).abs() < 0.01);
    }
    let small = resize(&bright, 3, 3, ResizeFilter::Area).unwrap();
    assert!((small.pixel(1, 1).unwrap()[0].unit() - 3.0).abs() < 0.01);
}

#[test]
fn opacity_mixes_light_in_linear_projects() {
    let half_white = |light| {
        let mut canvas = grey(0.0);
        composite_in(light, &mut canvas, &grey(1.0), BlendMode::Normal, 0.5, None).unwrap();
        red(&canvas)
    };
    assert!((half_white(Light::Encoded) - 0.5).abs() < 0.001);
    assert!((half_white(Light::Linear) - 0.7354).abs() < 0.001);

    let multiplied = |light| {
        let mut canvas = grey(0.5);
        composite_in(
            light,
            &mut canvas,
            &grey(0.5),
            BlendMode::Multiply,
            1.0,
            None,
        )
        .unwrap();
        red(&canvas)
    };
    assert_eq!(multiplied(Light::Linear), multiplied(Light::Encoded));
}
