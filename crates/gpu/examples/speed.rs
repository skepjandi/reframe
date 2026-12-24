#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! Three moved layers on the processor and on the graphics card, sending and fetching included:
//! `cargo run --release -p reframe-gpu --example speed`

use std::sync::Arc;
use std::time::Instant;

use reframe_engine::{BlendMode, Transform, composite_in, transform_frame};
use reframe_frame::{Frame, Light, Raster};
use reframe_gpu::{CardSample, Gpu, Layer};

fn median(mut run: impl FnMut()) -> f64 {
    run();
    let mut times: Vec<f64> = (0..15)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn case<S: CardSample>(card: &Gpu, name: &str, picture: Raster<S>, light: Light) {
    let canvas = Raster::<S>::new(picture.width(), picture.height()).unwrap();
    let picture = Arc::new(picture);
    let layers: Vec<Layer<S>> = (0..3)
        .map(|index| Layer {
            picture: Arc::clone(&picture),
            transform: Transform {
                scale: [0.8, 0.8],
                position: [40.5 * index as f32, 20.25],
                ..Transform::default()
            },
            mode: BlendMode::Normal,
            opacity: 0.9,
        })
        .collect();
    let processor = median(|| {
        let mut out = canvas.clone();
        for layer in &layers {
            let (w, h) = (out.width(), out.height());
            let placed = transform_frame(&layer.picture, &layer.transform, w, h).unwrap();
            composite_in(light, &mut out, &placed, layer.mode, layer.opacity, None).unwrap();
        }
    });
    let drawn = median(|| card.draw(&mut canvas.clone(), &layers, light).unwrap());
    println!(
        "| {name} | {processor:.1} | {drawn:.1} | {:.1} |",
        processor / drawn
    );
}

fn main() {
    let card = Gpu::open().unwrap();
    println!(
        "{}\n\n| Three layers | Processor, ms | Card, ms | Times |\n|---|---:|---:|---:|",
        card.name()
    );
    for (size, w, h) in [("1080p", 1920, 1080), ("4K", 3840, 2160)] {
        let mut frame = Frame::filled(w, h, [200, 120, 40, 255]).unwrap();
        for (index, pixel) in frame.data_mut().chunks_exact_mut(4).enumerate() {
            pixel[1] = (index % 251) as u8;
        }
        case(
            &card,
            &format!("{size}, normal"),
            frame.clone(),
            Light::Encoded,
        );
        case(
            &card,
            &format!("{size}, by light"),
            frame.to_deep().unwrap(),
            Light::Linear,
        );
        case(
            &card,
            &format!("{size}, HDR"),
            frame.to_hdr().unwrap(),
            Light::Encoded,
        );
    }
}
