#![allow(clippy::expect_used)]

//! `cargo run --release -p reframe-engine --example bench`
//!
//! Reports median wall time of `render_layers` for three layers (background clip with a blend
//! mode, a rotated and scaled overlay, a masked picture) at 1080p and 4K.

use std::time::Instant;

use reframe_engine::generate::noise;
use reframe_engine::{
    Background, BlendMode, Layer, MaskShape, MaskSpec, Sampling, Transform, render_layers,
};
use reframe_frame::Frame;

fn opaque(width: u32, height: u32, seed: u64) -> Frame {
    let mut frame = noise(width, height, seed).expect("valid size");
    for pixel in frame.data_mut().as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    frame
}

fn bench(width: u32, height: u32, runs: usize) {
    let base = opaque(width, height, 1);
    let overlay = opaque(width / 2, height / 2, 2);
    let inset = opaque(width / 3, height / 3, 3);
    let mask = MaskSpec {
        feather: 8.0,
        ..MaskSpec::new(MaskShape::Circle {
            center: [0.5, 0.5],
            radius: 0.3,
        })
    }
    .render(width, height)
    .expect("mask");
    let layers = [
        Layer::new(&base, Transform::default()),
        Layer {
            opacity: 0.8,
            blend: BlendMode::Overlay,
            ..Layer::new(
                &overlay,
                Transform {
                    rotation_deg: 12.0,
                    scale: [1.4, 1.4],
                    sampling: Sampling::Bilinear,
                    ..Transform::default()
                },
            )
        },
        Layer {
            mask: Some(&mask),
            ..Layer::new(
                &inset,
                Transform {
                    scale: [1.2, 1.2],
                    position: [40.0, -30.0],
                    ..Transform::default()
                },
            )
        },
    ];
    let background = Background::Solid([0, 0, 0, 255]);
    render_layers(width, height, &background, &layers).expect("warm-up");
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            let out = render_layers(width, height, &background, &layers).expect("render");
            std::hint::black_box(&out);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "{width}x{height} 3 layers: median {:.1} ms, min {:.1} ms, max {:.1} ms ({runs} runs, {} threads)",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1],
        rayon::current_num_threads()
    );
}

fn main() {
    bench(1920, 1080, 15);
    bench(3840, 2160, 9);
}
