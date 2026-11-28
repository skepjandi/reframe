#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Model-in-the-loop tests. They run for real when the model files exist in `vendor/models`
//! (`scripts/fetch-models.sh`) and otherwise print `SKIPPED` and pass.

mod common;

use common::model;
use reframe_frame::Frame;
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
