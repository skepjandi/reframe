//! Rough throughput numbers for the heavy kernels on synthetic 360p-ish input.
//! Run with `cargo run --release -p reframe-ai --example perf`.

use reframe_ai::flow::{FlowConfig, dense_flow};
use reframe_ai::gray::Gray;
use reframe_ai::motion::{MotionConfig, estimate_motion};
use reframe_ai::saliency::{SaliencyConfig, saliency_map};
use reframe_frame::Frame;
use std::time::Instant;

fn frame(w: u32, h: u32, shift: u32) -> Result<Frame, reframe_frame::FrameError> {
    let data = (0..(w * h) as usize)
        .flat_map(|i| {
            let (x, y) = ((i as u32 % w + shift) as f32, (i as u32 / w) as f32);
            let v = (128.0
                + 60.0 * (x * 0.21).sin() * (y * 0.13).cos()
                + 40.0 * (x * 0.05 + y * 0.07).sin()) as u8;
            [v, v, v, 255]
        })
        .collect();
    Frame::from_rgba(w, h, data)
}

fn time<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    println!("{name:<28}{:>8.1} ms", t.elapsed().as_secs_f64() * 1e3);
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (a, b) = (frame(640, 360, 0)?, frame(640, 360, 3)?);
    let _ = time("global motion 640x360", || {
        estimate_motion(&a, &b, &MotionConfig::default())
    });
    let _ = time("saliency 640x360", || {
        saliency_map(&b, Some(&a), &SaliencyConfig::default())
    });
    let (ga, gb) = (Gray::from_frame(&a), Gray::from_frame(&b));
    let _ = time("dense flow 640x360", || {
        dense_flow(&ga, &gb, &FlowConfig::default())
    });
    Ok(())
}
