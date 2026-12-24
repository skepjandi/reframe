#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! The graphics card against the processor. Without a card (GitHub's machines have none) the tests say so and
//! end; run them on every kind of card with `cargo test -p reframe-gpu -- --nocapture`.

use std::sync::{Arc, OnceLock};

use reframe_engine::{
    BlendMode, BlurKind, Crop, FitMode, Sampling, Transform, composite_in, transform_frame,
};
use reframe_frame::{Bright, DeepFrame, Frame, HdrFrame, Light, Raster};
use reframe_gpu::{CardSample, Gpu, Layer};

fn card() -> Option<&'static Gpu> {
    static CARD: OnceLock<Option<Gpu>> = OnceLock::new();
    let card = CARD.get_or_init(|| Gpu::open().map_err(|error| println!("{error}")).ok());
    card.as_ref()
}

/// Colours and alpha of every kind, the same on each run.
fn noise(width: u32, height: u32, seed: u32) -> Frame {
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
    let bytes = (0..width * height * 4).map(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as u8
    });
    let mut frame = Frame::from_rgba(width, height, bytes.collect()).unwrap();
    // A third opaque, a third clear, as in real pictures.
    for (index, pixel) in frame.data_mut().chunks_exact_mut(4).enumerate() {
        match index / 7 % 3 {
            0 => pixel[3] = 255,
            1 => pixel[3] = 0,
            _ => {}
        }
    }
    frame
}

fn bright(frame: &Frame) -> HdrFrame {
    let mut light = frame.to_hdr().unwrap();
    // Every fifth pixel is a highlight.
    for pixel in light.data_mut().chunks_exact_mut(4).step_by(5) {
        for sample in &mut pixel[..3] {
            *sample = Bright::from_linear_for_test(sample);
        }
    }
    light
}

trait Highlight {
    fn from_linear_for_test(sample: &Bright) -> Bright;
}
impl Highlight for Bright {
    fn from_linear_for_test(sample: &Bright) -> Bright {
        use reframe_frame::Sample as _;
        Bright::from_linear(sample.to_linear() * 6.0)
    }
}

fn by_processor<S: CardSample>(canvas: &Raster<S>, layers: &[Layer<S>], light: Light) -> Raster<S> {
    let mut out = canvas.clone();
    for layer in layers {
        let (w, h) = (out.width(), out.height());
        let placed = transform_frame(&layer.picture, &layer.transform, w, h).unwrap();
        composite_in(light, &mut out, &placed, layer.mode, layer.opacity, None).unwrap();
    }
    out
}

/// The largest difference, in steps of a byte, and relative for highlights. Colour is compared as strongly as it
/// shows: what lies under no alpha is not seen.
fn difference<S: CardSample>(a: &Raster<S>, b: &Raster<S>) -> f32 {
    let mut worst = 0f32;
    for (a, b) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)) {
        let alpha = a[3].unit().max(b[3].unit());
        worst = worst.max((a[3].unit() - b[3].unit()).abs() * 255.0);
        for channel in 0..3 {
            let (a, b) = (a[channel].unit(), b[channel].unit());
            worst = worst.max((a - b).abs() / a.max(b).max(1.0) * alpha * 255.0);
        }
    }
    worst
}

fn compare<S: CardSample>(
    name: &str,
    canvas: &Raster<S>,
    layers: &[Layer<S>],
    light: Light,
    limit: f32,
) {
    let Some(card) = card() else { return };
    let expected = by_processor(canvas, layers, light);
    let mut drawn = canvas.clone();
    card.draw(&mut drawn, layers, light).unwrap();
    let difference = difference(&expected, &drawn);
    assert!(
        difference <= limit,
        "{name} on {}: {difference}",
        card.name()
    );
}

fn layer<S>(picture: Raster<S>, change: impl FnOnce(&mut Layer<S>)) -> Layer<S> {
    let mut layer = Layer {
        picture: Arc::new(picture),
        transform: Transform::default(),
        mode: BlendMode::Normal,
        opacity: 1.0,
    };
    change(&mut layer);
    layer
}

/// Bytes: rounding may fall to the other side twice, once for the layer and once for the mix.
const BYTES: f32 = 2.01;
/// Half floats: less than one step of a byte.
const HALVES: f32 = 0.6;

#[test]
fn every_blend_mode_mixes_the_same() {
    let canvas = noise(97, 61, 1);
    for mode in BlendMode::ALL {
        for (opacity, light) in [(1.0, Light::Encoded), (0.6, Light::Linear)] {
            let set = |l: &mut Layer<u8>| (l.mode, l.opacity) = (mode, opacity);
            let layers = [layer(noise(97, 61, 2), set)];
            let name = format!("{mode:?} at {opacity} in {light:?}");
            compare(&name, &canvas, &layers, light, BYTES);
            let set = |l: &mut Layer<Bright>| (l.mode, l.opacity) = (mode, opacity);
            let layers = [layer(bright(&noise(97, 61, 2)), set)];
            compare(
                &format!("HDR {name}"),
                &bright(&canvas),
                &layers,
                light,
                1.5,
            );
        }
    }
}

#[test]
fn every_way_to_place_a_picture_is_the_same() {
    let base = Transform::default();
    let turned = Transform {
        rotation_deg: 33.0,
        scale: [1.3, 0.7],
        position: [11.5, -7.25],
        flip_h: true,
        anchor: [0.2, 0.9],
        ..base
    };
    let cropped = Transform {
        crop: Crop {
            left: 0.2,
            top: 0.1,
            right: 0.05,
            bottom: 0.3,
        },
        fit: FitMode::Fill,
        ..base
    };
    let ways = [
        ("as it is", base),
        (
            "moved",
            Transform {
                position: [12.0, -5.0],
                ..base
            },
        ),
        ("turned", turned),
        (
            "a quarter turn",
            Transform {
                rotation_deg: 90.0,
                ..base
            },
        ),
        ("cropped", cropped),
        (
            "tiny",
            Transform {
                scale: [0.05, 0.05],
                ..base
            },
        ),
        (
            "huge",
            Transform {
                scale: [40.0, 40.0],
                ..base
            },
        ),
        (
            "stretched",
            Transform {
                fit: FitMode::Stretch,
                ..turned
            },
        ),
    ];
    for (name, transform) in ways {
        for sampling in [Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic] {
            let transform = Transform {
                sampling,
                ..transform
            };
            // A coordinate right on the border between two pixels can round to either of them. The
            // app never uses `Nearest`; what is moved by whole pixels must be exact all the same.
            if sampling == Sampling::Nearest && !["as it is", "moved"].contains(&name) {
                continue;
            }
            let name = format!("{name}, {sampling:?}");
            let soft =
                |frame: Frame| reframe_engine::blur(&frame, 2.0, BlurKind::Gaussian).unwrap();
            let picture = soft(noise(80, 45, 3));
            let canvas = noise(160, 90, 4);
            let layers = [layer(picture.clone(), |l| l.transform = transform)];
            compare(&name, &canvas, &layers, Light::Encoded, BYTES);
            let layers = [layer(picture.to_deep().unwrap(), |l| {
                l.transform = transform
            })];
            let canvas: DeepFrame = canvas.to_deep().unwrap();
            compare(
                &format!("deep {name}"),
                &canvas,
                &layers,
                Light::Linear,
                HALVES,
            );
        }
    }
}

#[test]
fn layers_lie_in_order_and_errors_change_nothing() {
    let canvas = noise(64, 64, 5);
    let half = |seed, x: f32| {
        layer(noise(64, 64, seed), |l| {
            l.transform.position = [x, 0.0];
            l.opacity = 0.7;
        })
    };
    let layers = [half(6, 8.0), half(7, -8.0), half(8, 3.0)];
    compare("three", &canvas, &layers, Light::Encoded, 3.01);
    compare("none", &canvas, &[], Light::Encoded, 0.0);
    let Some(card) = card() else { return };
    let mut drawn = canvas.clone();
    let wrong = [layer(noise(8, 8, 1), |l| l.opacity = 2.0)];
    assert!(card.draw(&mut drawn, &wrong, Light::Encoded).is_err());
    let nothing_left = Crop {
        left: 0.6,
        right: 0.6,
        ..Crop::NONE
    };
    let wrong = [layer(noise(8, 8, 1), |l| l.transform.crop = nothing_left)];
    assert!(card.draw(&mut drawn, &wrong, Light::Encoded).is_err());
    assert_eq!(drawn, canvas);
}
