//! Pictures from words, with FLUX.2 klein 4B by Black Forest Labs.
//!
//! Three models work one after the other, and only one is in memory at a time: one reads the words,
//! one makes the picture out of noise in four steps, one turns the result into pixels.

mod decoder;
mod encoder;
mod layers;
mod transformer;

use std::path::PathBuf;

use candle_core::{Device, Tensor};

use crate::device::best;
use crate::error::{GenerateError, Result};
use crate::noise::Noise;
use crate::{Progress, step};
use decoder::Decoder;
use encoder::Encoder;
use transformer::Transformer;

/// What the model was made for; more steps do not make it better.
const STEPS: usize = 4;
/// Pixels along the side of one cell the transformer works on.
const CELL: usize = 16;
const CHANNELS: usize = 128;
const SIDES: std::ops::RangeInclusive<usize> = 256..=1536;
const MOST_PIXELS: usize = 1536 * 1024;

/// The three files of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub transformer: PathBuf,
    pub encoder: PathBuf,
    pub decoder: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub prompt: String,
    /// Both sides are multiples of 16.
    pub width: usize,
    pub height: usize,
    /// The same number gives the same picture again.
    pub seed: u64,
}

/// Three bytes for each pixel: red, green, blue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

impl Order {
    /// # Errors
    /// [`GenerateError::Request`] with what to change.
    pub fn check(&self) -> Result<()> {
        let fits = |side: usize| SIDES.contains(&side) && side.is_multiple_of(CELL);
        let wrong = if self.prompt.trim().is_empty() {
            "say what the picture shows"
        } else if !fits(self.width) || !fits(self.height) {
            "each side needs 256 to 1536 pixels, in steps of 16"
        } else if self.width * self.height > MOST_PIXELS {
            "the picture is too large for this model"
        } else {
            return Ok(());
        };
        Err(GenerateError::Request(wrong.to_owned()))
    }
}

/// Makes the picture.
///
/// # Errors
/// [`GenerateError::Stopped`] when `progress` says so, and when the files or the device do not do
/// what they should.
pub fn paint(files: &Files, order: &Order, progress: &mut Progress<'_>) -> Result<Picture> {
    order.check()?;
    let device = best();
    let text = {
        let encoder = Encoder::load(&files.encoder, &device, &mut within(progress, 0.0, 0.06))?;
        encoder.read(&order.prompt, &mut within(progress, 0.06, 0.12))?
    };
    // What the encoder used is given back only when the device is done with it.
    device.synchronize()?;
    let (rows, columns) = (order.height / CELL, order.width / CELL);
    let cells = {
        let model = Transformer::load(
            &files.transformer,
            &device,
            &mut within(progress, 0.12, 0.2),
        )?;
        denoise(
            &model,
            &text,
            order.seed,
            (rows, columns),
            &device,
            progress,
        )?
    };
    drop(text);
    device.synchronize()?;
    let cells = cells.transpose(1, 2)?.contiguous()?;
    let cells = cells.reshape((1, CHANNELS, rows, columns))?;
    let decoder = Decoder::load(&files.decoder, &device)?;
    let pixels = decoder.forward(&cells, &mut within(progress, 0.9, 1.0))?;
    let rgb = bytes(&pixels)?;
    step(progress, 1.0)?;
    Ok(Picture {
        width: order.width,
        height: order.height,
        rgb,
    })
}

/// The part from `from` to `to` of a longer way.
fn within<'a>(progress: &'a mut Progress<'_>, from: f32, to: f32) -> impl FnMut(f32) -> bool + 'a {
    move |done| progress(from + (to - from) * done)
}

fn denoise(
    model: &Transformer,
    text: &Tensor,
    seed: u64,
    (rows, columns): (usize, usize),
    device: &Device,
    progress: &mut Progress<'_>,
) -> Result<Tensor> {
    let count = rows * columns;
    let noise = Noise::new(seed).normal(count * CHANNELS);
    let mut picture = Tensor::from_vec(noise, (1, count, CHANNELS), device)?;
    let turns = model.turns(text.dim(1)?, rows, columns)?;
    let times = times(count);
    for (number, pair) in times.windows(2).enumerate() {
        #[expect(clippy::cast_precision_loss)]
        let at = |number: usize| 0.2 + 0.7 * number as f32 / STEPS as f32;
        let mut progress = within(progress, at(number), at(number + 1));
        let direction = model.forward(&picture, text, pair[0], &turns, &mut progress)?;
        picture = (picture + (direction * (pair[1] - pair[0]))?)?;
    }
    Ok(picture)
}

/// When the steps happen, from 1 to 0: a larger picture stays longer with the noise. After
/// `sampling.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).
#[expect(clippy::cast_precision_loss)]
fn times(cells: usize) -> Vec<f64> {
    let (cells, steps) = (cells as f64, STEPS as f64);
    let many = 0.000_169_27 * cells + 0.456_666_66;
    let few = 8.738_095_24e-05 * cells + 1.898_333_33;
    let slope = (many - few) / 190.0;
    let shift = match cells > 4300.0 {
        true => many,
        false => slope * steps + many - 200.0 * slope,
    };
    let time = |number: usize| match number {
        STEPS => 0.0,
        _ => shift.exp() / (shift.exp() + (1.0 / (1.0 - number as f64 / steps) - 1.0)),
    };
    (0..=STEPS).map(time).collect()
}

/// From (1, 3, rows, columns) between -1 and 1.
fn bytes(pixels: &Tensor) -> Result<Vec<u8>> {
    let pixels = pixels.squeeze(0)?.permute((1, 2, 0))?.flatten_all()?;
    let pixels = pixels.to_device(&Device::Cpu)?.to_vec1::<f32>()?;
    if pixels.iter().any(|pixel| !pixel.is_finite()) {
        return Err(GenerateError::Unusable);
    }
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = |pixel: f32| (pixel.clamp(-1.0, 1.0) * 127.5 + 127.5).round() as u8;
    let bytes: Vec<u8> = pixels.into_iter().map(byte).collect();
    // One flat colour is what some graphics chips give when the computation goes wrong.
    let (least, most) = (bytes.iter().min(), bytes.iter().max());
    match least == most {
        true => Err(GenerateError::Unusable),
        false => Ok(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_are_those_of_the_reference() {
        // `get_schedule(4, 4096)` and `get_schedule(4, 1024)` of the reference code.
        for (cells, expected) in [
            (4096, [1.000000, 0.967384, 0.908144, 0.767200, 0.000000]),
            (1024, [1.000000, 0.958085, 0.883982, 0.717497, 0.000000]),
            (6144, [1.000000, 0.930557, 0.817076, 0.598219, 0.000000]),
        ] {
            for (time, expected) in times(cells).into_iter().zip(expected) {
                assert!((time - expected).abs() < 1e-5, "{cells}: {time} {expected}");
            }
        }
    }

    #[test]
    fn a_picture_that_went_wrong_is_no_picture() {
        let picture = |values: Vec<f32>| {
            bytes(&Tensor::from_vec(values, (1, 3, 1, 2), &Device::Cpu).unwrap())
        };
        // Red, green and blue lie behind each other.
        let good = picture(vec![-1.0, 1.0, 0.0, 2.0, -3.0, 0.5]).unwrap();
        assert_eq!(good, [0, 128, 0, 255, 255, 191]);
        for bad in [vec![f32::NAN; 6], vec![-1.0; 6]] {
            assert!(matches!(picture(bad), Err(GenerateError::Unusable)));
        }
    }

    #[test]
    fn a_size_the_model_cannot_do_is_refused() {
        let order = |width, height| Order {
            prompt: "a lake".to_owned(),
            width,
            height,
            seed: 1,
        };
        order(1280, 720).check().unwrap();
        for (width, height) in [(1000, 1000), (1536, 1536), (128, 512), (4096, 256)] {
            assert!(order(width, height).check().is_err(), "{width}x{height}");
        }
    }
}
