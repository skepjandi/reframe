//! Every effect and filter on half-float pictures: the same look as on bytes, without losing levels
//! or highlights.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use reframe_frame::{Bright, DeepFrame, Fine, Frame, HalfSample, HdrFrame, Light, Raster, Sample};
use reframe_fx::effects::{self, Category, Context, Params};
use reframe_fx::{Adjustments, Look, filters};

const SIDE: u32 = 32;

fn bytes() -> Frame {
    let mut data = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            data.extend([(x * 8) as u8, (y * 8) as u8, ((x + y) * 4) as u8, 255]);
        }
    }
    Frame::from_rgba(SIDE, SIDE, data).unwrap()
}

fn precise<S: Sample>(frame: &Frame) -> Raster<S> {
    let data = frame.data().iter().map(|v| S::from_byte(*v)).collect();
    Raster::from_rgba(frame.width(), frame.height(), data).unwrap()
}

/// Mean difference per sample, in 8-bit levels.
fn mean_difference(a: &Frame, b: &DeepFrame) -> f32 {
    let sum: f32 = a
        .data()
        .iter()
        .zip(b.data())
        .map(|(a, b)| (a.level() - b.level()).abs())
        .sum();
    sum / a.data().len() as f32
}

#[test]
fn every_effect_looks_the_same_on_both_pictures() {
    let frame = bytes();
    let ctx = Context::at(0.4);
    for def in effects::all() {
        let normal = def.apply_default(&frame, &ctx).unwrap();
        let fine = def.apply_default(&precise::<Fine>(&frame), &ctx).unwrap();
        let difference = mean_difference(&normal, &fine);
        assert!(difference < 1.0, "{}: {difference} levels apart", def.id);
    }
}

#[test]
fn every_filter_looks_the_same_on_both_pictures() {
    let frame = bytes();
    for filter in filters::all() {
        for strength in [0.5, 1.0] {
            let normal = filter.apply_with_strength(&frame, strength).unwrap();
            let fine = filter
                .apply_with_strength(&precise::<Fine>(&frame), strength)
                .unwrap();
            let difference = mean_difference(&normal, &fine);
            assert!(difference < 1.0, "{}: {difference} levels apart", filter.id);
        }
    }
}

#[test]
fn every_effect_gives_storable_pixels_in_both_lights() {
    let highlight = Bright::from_unit(4.0);
    let mut frame = precise::<Bright>(&bytes());
    for x in 8..24 {
        frame.set_pixel(
            x,
            16,
            [
                highlight,
                Bright::FULL,
                Bright::from_unit(0.2),
                Bright::FULL,
            ],
        );
    }
    for def in effects::all() {
        for light in [Light::Encoded, Light::Linear] {
            let ctx = Context::at(0.4).in_light(light);
            let out = def.apply_default(&frame, &ctx).unwrap();
            assert_eq!((out.width(), out.height()), (SIDE, SIDE), "{}", def.id);
            for pixel in out.data().as_chunks::<4>().0 {
                assert!(
                    pixel
                        .iter()
                        .all(|v| v.unit().is_finite() && v.unit() >= 0.0),
                    "{} in {light:?}: {pixel:?}",
                    def.id
                );
                assert!(pixel[3] <= Bright::FULL, "{} in {light:?}", def.id);
            }
        }
    }
}

#[test]
fn blurs_average_light_when_asked_to() {
    let mut frame = DeepFrame::filled(
        9,
        1,
        [
            Fine::default(),
            Fine::default(),
            Fine::default(),
            Fine::FULL,
        ],
    )
    .unwrap();
    for x in 0..9 {
        let value = if x % 2 == 0 {
            Fine::FULL
        } else {
            Fine::default()
        };
        frame.set_pixel(x, 0, [value, value, value, Fine::FULL]);
    }
    let blur = effects::get("box_blur").unwrap();
    assert_eq!(blur.light, Light::Linear);
    let grey = |light| {
        let params = Params::new().with("radius", 1.0);
        let ctx = Context::at(0.0).in_light(light);
        let out = blur.apply(&frame, &params, &ctx).unwrap();
        out.pixel(4, 0).unwrap()[0].unit()
    };
    // One white pixel of three: a third of the signal, or the signal of a third of the light.
    assert!((grey(Light::Encoded) - 1.0 / 3.0).abs() < 0.002);
    assert!((grey(Light::Linear) - 0.6124).abs() < 0.002);
}

#[test]
fn blurs_of_the_registry_are_made_for_linear_light() {
    let encoded: Vec<_> = effects::all()
        .iter()
        .filter(|def| def.category == Category::Blur && def.light == Light::Encoded)
        .map(|def| def.id)
        .collect();
    assert_eq!(encoded, ["sharpen"]);
}

#[test]
fn grading_keeps_ten_bit_levels() {
    let mut frame = DeepFrame::new(1024, 1).unwrap();
    for code in 0..1024 {
        let value = Fine::from_unit(code as f32 / 1023.0);
        frame.set_pixel(code, 0, [value, value, value, Fine::FULL]);
    }
    let look = Look {
        adjustments: Adjustments {
            contrast: -0.2,
            ..Adjustments::default()
        },
        ..Look::default()
    };
    let graded = look.apply(&frame).unwrap();
    let levels: BTreeSet<u16> = graded
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[0].half().to_bits())
        .collect();
    assert_eq!(levels.len(), 1024);
}

#[test]
fn every_filter_keeps_highlights_brighter_than_white() {
    let pixel = |value: f32| {
        let value = Bright::from_unit(value);
        HdrFrame::filled(1, 1, [value, value, value, Bright::FULL]).unwrap()
    };
    let brightness = |frame: &HdrFrame| {
        let pixel = frame.pixel(0, 0).unwrap();
        pixel[..3].iter().map(|v| v.unit()).fold(0.0, f32::max)
    };
    for filter in filters::all() {
        let white = brightness(&filter.apply(&pixel(1.0)).unwrap());
        let highlight = brightness(&filter.apply(&pixel(3.0)).unwrap());
        assert!(
            highlight > white * 1.5,
            "{}: white {white}, highlight {highlight}",
            filter.id
        );
    }
}
