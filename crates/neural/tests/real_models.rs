#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Model-in-the-loop tests. They run for real when the model files exist in `vendor/models`
//! (`scripts/fetch-models.sh`) and otherwise print `SKIPPED` and pass.

mod common;

use common::model;
use reframe_frame::Frame;
use reframe_neural::faces::Faces;
use reframe_neural::matte::{Matte, U2NetpMatte, apply_alpha};
use reframe_neural::models::{ModelStatus, ModelStore};

/// Speech clip synthesised by macOS `say` at test time into a temp dir (local-only; skipped elsewhere).
#[test]
fn u2netp_mattes_a_disc() {
    let Some(path) = model("u2netp.onnx") else {
        return;
    };
    let matte = U2NetpMatte::load(path).expect("load u2netp");
    // Red disc on a grey ground, 200x160.
    let (w, h) = (200_u32, 160_u32);
    let mut frame = Frame::filled(w, h, [90, 90, 90, 255]).expect("frame");
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - 100.0, y as f32 - 80.0);
            if dx * dx + dy * dy < 50.0 * 50.0 {
                frame.set_pixel(x, y, [220, 30, 30, 255]);
            }
        }
    }
    let alpha = matte.matte(&frame).expect("matte");
    assert_eq!((alpha.width(), alpha.height()), (w, h));
    let at = |x: u32, y: u32| alpha.data()[(y * w + x) as usize];
    assert!(
        at(100, 80) > 160,
        "centre should be foreground, got {}",
        at(100, 80)
    );
    assert!(
        at(5, 5) < 90,
        "corner should be background, got {}",
        at(5, 5)
    );
    let cut = apply_alpha(&frame, &alpha).expect("apply");
    assert_eq!(cut.pixel(100, 80).map(|p| p[3]), Some(at(100, 80)));
}

/// The drawing has no lids, so this is about finding it and its place; what `open` is worth was measured
/// on real pictures (docs/wiki/model-research.md).
#[test]
fn a_drawn_face_is_found_and_a_wall_is_not() {
    let Some(path) = model("face_landmarker.task") else {
        return;
    };
    let faces = Faces::load(path).expect("load the face landmarker");
    let mut frame = Frame::filled(1920, 1080, [70, 90, 110, 255]).expect("frame");
    assert_eq!(faces.find(&frame).expect("a wall"), []);
    let mut oval = |x: f32, y: f32, across: f32, down: f32, colour: [u8; 3]| {
        for (px, py) in (0..1080).flat_map(|py| (0..1920).map(move |px| (px, py))) {
            let (dx, dy) = ((px as f32 - x) / across, (py as f32 - y) / down);
            if dx * dx + dy * dy < 1.0 {
                frame.set_pixel(px, py, [colour[0], colour[1], colour[2], 255]);
            }
        }
    };
    oval(1200.0, 500.0, 230.0, 310.0, [60, 40, 30]);
    oval(1200.0, 540.0, 200.0, 270.0, [222, 180, 150]);
    for x in [1120.0, 1280.0] {
        oval(x, 430.0, 48.0, 9.0, [70, 45, 35]);
        oval(x, 480.0, 36.0, 17.0, [245, 245, 245]);
        oval(x, 480.0, 15.0, 15.0, [40, 30, 25]);
    }
    oval(1200.0, 580.0, 26.0, 14.0, [185, 135, 110]);
    oval(1200.0, 680.0, 70.0, 18.0, [170, 70, 70]);
    let found = faces.find(&frame).expect("a face");
    let [face] = found[..] else {
        panic!("{found:?}")
    };
    let middle = (face.x + face.width / 2.0, face.y + face.height / 2.0);
    assert!((middle.0 - 1200.0).abs() < 60.0, "{face:?}");
    assert!((middle.1 - 560.0).abs() < 120.0, "{face:?}");
    assert!((250.0..650.0).contains(&face.width), "{face:?}");
}

#[test]
fn tract_runs_a_generic_onnx_model() {
    use tract_onnx::prelude::*;
    let Some(path) = model("mnist-8.onnx") else {
        return;
    };
    let plan = tract_onnx::onnx()
        .model_for_path(path)
        .and_then(|m| m.with_input_fact(0, f32::fact([1, 1, 28, 28]).into()))
        .and_then(|m| m.into_optimized())
        .and_then(|m| m.into_runnable())
        .expect("load mnist");
    let input = Tensor::from_shape(&[1, 1, 28, 28], &[0.0_f32; 784]).expect("tensor");
    let out = plan.run(tvec!(input.into())).expect("run");
    assert_eq!(out[0].len(), 10);
}

#[test]
fn installed_models_verify_against_the_manifest() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ModelStore::open(dir.path()).expect("store");
    let mut any = false;
    for (id, file) in [
        ("u2netp", "u2netp.onnx"),
        ("silero-vad-ggml", "ggml-silero-v6.2.0.bin"),
        ("whisper-tiny-q5_1", "ggml-tiny-q5_1.bin"),
        ("face-landmarker", "face_landmarker.task"),
    ] {
        let Some(path) = model(file) else { continue };
        any = true;
        store
            .install_from_file(id, &path)
            .expect("install real model");
        assert_eq!(store.status(id).expect("status"), ModelStatus::Installed);
        store.verify(id).expect("verify");
    }
    if !any {
        eprintln!("SKIPPED: no models present");
    }
}
