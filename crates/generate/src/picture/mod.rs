//! Pictures from words and from other pictures, with FLUX.2 klein 4B by Black Forest Labs.
//!
//! Three models work one after the other: one reads the words, one makes the picture out of noise in
//! four steps, one turns the result into pixels. The last one also reads pictures.

mod decoder;
mod encoder;
mod filters;
mod layers;
mod pixels;
mod reader;
mod transformer;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use candle_core::{Device, Tensor};

use crate::device::best;
use crate::error::{GenerateError, Result};
use crate::noise::Noise;
use crate::{Progress, memory, step};
use decoder::Decoder;
use encoder::Encoder;
pub use pixels::{Gap, Picture};
use reader::Reader;
use transformer::{Grid, Transformer};

/// What the model was made for; more steps do not make it better.
const STEPS: usize = 4;
/// Pixels along the side of one cell the transformer works on.
const CELL: usize = 16;
const CHANNELS: usize = 128;
const SIDES: std::ops::RangeInclusive<usize> = 256..=1536;
const MOST_PIXELS: usize = 1536 * 1024;
/// Pictures to look at while one is made.
pub const MOST_REFERENCES: usize = 4;
/// Of all pictures to look at together. They cost as much time as the one that is made.
const MOST_READ: usize = 1024 * 1024;
/// With less than this, too little of a picture is left to go by.
const LEAST_READ: usize = 384 * 384;
/// Bytes of memory: always, for each pixel that is made, and for each that is looked at. From
/// measurements on an M2 Pro, rounded up.
const ALWAYS: u64 = 5_600_000_000;
const MADE: u64 = 2_200;
const READ: u64 = 3_400;
/// The first picture to look at lies here in time, the next one as far behind it. After
/// `sampling.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).
const APART: usize = 10;
/// How long the model waits for the next picture.
const PATIENCE: Duration = Duration::from_secs(120);

/// The three files of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub transformer: PathBuf,
    pub encoder: PathBuf,
    pub decoder: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Order {
    /// What the picture shows, or what changes. May be empty with a gap, which is then closed.
    pub prompt: String,
    /// Both sides are multiples of 16.
    pub width: usize,
    pub height: usize,
    /// The same number gives the same picture again.
    pub seed: u64,
    /// Pictures to look at. To change one, it comes first.
    pub references: Vec<Picture>,
    /// Only a part of this picture is new. The rest comes back nearly the same, not exactly: whoever
    /// asks puts the old pixels back.
    pub gap: Option<Gap>,
}

impl Order {
    /// # Errors
    /// [`GenerateError::Request`] with what to change.
    pub fn check(&self) -> Result<()> {
        let fits = |side: usize| SIDES.contains(&side) && side.is_multiple_of(CELL);
        let wrong = if self.prompt.trim().is_empty() && self.gap.is_none() {
            "say what the picture shows"
        } else if !fits(self.width) || !fits(self.height) {
            "each side needs 256 to 1536 pixels, in steps of 16"
        } else if self.width * self.height > MOST_PIXELS {
            "the picture is too large for this model"
        } else if self.references.len() > MOST_REFERENCES {
            "this model looks at 4 pictures at most"
        } else {
            self.references.iter().try_for_each(Picture::check)?;
            return match &self.gap {
                Some(gap) => gap.check(self.width, self.height),
                None => Ok(()),
            };
        };
        Err(GenerateError::Request(wrong.to_owned()))
    }

    /// How many pixels of the pictures are looked at when there are `memory` bytes. They are made
    /// smaller where that is enough.
    ///
    /// # Errors
    /// [`GenerateError::Memory`] when it is not.
    fn looks_at(&self, memory: u64) -> Result<usize> {
        let made = u64::try_from(self.width * self.height).unwrap_or(u64::MAX);
        let left = memory.checked_sub(ALWAYS + MADE * made);
        let left = left.ok_or(GenerateError::Memory)?;
        let looks = !self.references.is_empty() || self.gap.is_some();
        let most = usize::try_from(left / READ)
            .unwrap_or(usize::MAX)
            .min(MOST_READ);
        match looks && most < LEAST_READ {
            true => Err(GenerateError::Memory),
            false => Ok(most),
        }
    }

    /// How much there is to do, to compare orders with each other: the time grows about as this.
    pub fn work(&self) -> usize {
        let count = self.references.len() + usize::from(self.gap.is_some());
        let shown = self.gap.as_ref().map(|gap| &gap.picture);
        let read = shown.into_iter().chain(&self.references).map(|picture| {
            let (width, height) = picture.size_within(MOST_READ / count.max(1));
            width * height
        });
        encoder::TOKENS + (self.width * self.height + read.sum::<usize>()) / (CELL * CELL)
    }

    fn grid(&self) -> Grid {
        Grid {
            time: 0,
            rows: self.height / CELL,
            columns: self.width / CELL,
        }
    }

    /// What the model reads. It sees a gap as an area of [`Gap::MARK`].
    fn words(&self) -> String {
        let (words, mark) = (self.prompt.trim(), Gap::MARK_NAME);
        let Some(gap) = &self.gap else {
            return words.to_owned();
        };
        match (gap.reaches_out(), words) {
            (true, "") => "Zoom out and show more of what is around this photo: the same place, \
                 light and perspective."
                .to_owned(),
            (true, words) => {
                format!("Zoom out and show more of what is around this photo: {words}")
            }
            (false, "") => format!(
                "Remove the {mark} area. Continue what is around it there, with nothing else in it."
            ),
            (false, words) => {
                format!("Fill the {mark} area with: {words}. Keep everything else the same.")
            }
        }
    }
}

/// Makes pictures, one at a time. The model stays in memory for the next one, and leaves when none
/// comes for a while.
#[derive(Clone, Default)]
pub struct Painter(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    /// The memory of a graphics chip is given back with the device.
    device: Option<Device>,
    files: Option<Files>,
    transformer: Option<Transformer>,
    /// The last words, read.
    words: Option<(String, Tensor)>,
    used: Option<Instant>,
}

impl Painter {
    /// # Errors
    /// [`GenerateError::Stopped`] when `progress` says so, and when the files or the device do not
    /// do what they should.
    pub fn paint(
        &self,
        files: &Files,
        order: &Order,
        progress: &mut Progress<'_>,
    ) -> Result<Picture> {
        order.check()?;
        let most = order.looks_at(memory::most())?;
        let mut kept = self.lock();
        if kept.files.as_ref() != Some(files) {
            *kept = Kept {
                files: Some(files.clone()),
                ..Kept::default()
            };
        }
        let picture = kept.paint(files, order, most, progress);
        kept.used = Some(Instant::now());
        drop(kept);
        self.leave_later();
        picture
    }

    /// Gives the memory back now, unless a picture is being made.
    pub fn release(&self) {
        if let Ok(mut kept) = self.0.try_lock() {
            *kept = Kept::default();
        }
    }

    /// What a computation that panicked left behind is still whole: it is only read.
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn leave_later(&self) {
        let kept = Arc::downgrade(&self.0);
        std::thread::spawn(move || {
            std::thread::sleep(PATIENCE);
            let Some(kept) = kept.upgrade() else { return };
            if let Ok(mut kept) = kept.try_lock()
                && kept.used.is_some_and(|used| used.elapsed() >= PATIENCE)
            {
                *kept = Kept::default();
            }
        });
    }
}

impl Kept {
    fn paint(
        &mut self,
        files: &Files,
        order: &Order,
        most: usize,
        progress: &mut Progress<'_>,
    ) -> Result<Picture> {
        let device = self.device.get_or_insert_with(best).clone();
        let seen = Seen::read(
            files,
            order,
            most,
            &device,
            &mut within(progress, 0.0, 0.05),
        )?;
        let text = self.read(files, &order.words(), &device, progress)?;
        let model = match &mut self.transformer {
            Some(model) => model,
            none => none.insert(Transformer::load(
                &files.transformer,
                &device,
                &mut within(progress, 0.12, 0.2),
            )?),
        };
        let cells = denoise(model, &text, order, &seen, &device, progress)?;
        drop(seen);
        // What was used is given back only when the device is done with it.
        device.synchronize()?;
        let grid = order.grid();
        let cells = cells.transpose(1, 2)?.contiguous()?;
        let cells = cells.reshape((1, CHANNELS, grid.rows, grid.columns))?;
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

    /// The words, as the transformer wants them. Whoever tries again asks with the same ones.
    fn read(
        &mut self,
        files: &Files,
        words: &str,
        device: &Device,
        progress: &mut Progress<'_>,
    ) -> Result<Tensor> {
        if let Some((before, text)) = &self.words
            && before == words
        {
            return Ok(text.clone());
        }
        self.words = None;
        let text = {
            let encoder = Encoder::load(&files.encoder, device, &mut within(progress, 0.05, 0.09))?;
            encoder.read(words, &mut within(progress, 0.09, 0.12))?
        };
        device.synchronize()?;
        self.words = Some((words.to_owned(), text.clone()));
        Ok(text)
    }
}

/// The pictures of an order, as cells.
struct Seen {
    /// One behind the other, and where each lies.
    references: Option<Tensor>,
    grids: Vec<Grid>,
    /// The picture with the gap, and 1 for each cell that is new, 0 for the others.
    gap: Option<(Tensor, Tensor)>,
}

impl Seen {
    fn read(
        files: &Files,
        order: &Order,
        most: usize,
        device: &Device,
        progress: &mut Progress<'_>,
    ) -> Result<Seen> {
        let mut seen = Seen {
            references: None,
            grids: Vec::new(),
            gap: None,
        };
        if order.references.is_empty() && order.gap.is_none() {
            return Ok(seen);
        }
        let reader = Reader::load(&files.decoder, device)?;
        let mut cells = Vec::new();
        let shown = order.gap.as_ref().map(Gap::shown);
        let pictures: Vec<_> = shown.iter().chain(&order.references).collect();
        for (number, picture) in pictures.iter().enumerate() {
            let (width, height) = picture.size_within(most / pictures.len());
            cells.push(reader.cells(&picture.scaled(width, height), progress)?);
            seen.grids.push(Grid {
                time: APART * (number + 1),
                rows: height / CELL,
                columns: width / CELL,
            });
        }
        if !cells.is_empty() {
            seen.references = Some(Tensor::cat(&cells, 1)?);
        }
        if let Some(gap) = &order.gap {
            let new = gap.cells().into_iter().map(|new| f32::from(u8::from(new)));
            let new = Tensor::from_iter(new, device)?.reshape((1, (), 1))?;
            seen.gap = Some((reader.cells(&gap.picture, progress)?, new));
        }
        Ok(seen)
    }
}

/// The part from `from` to `to` of a longer way.
fn within<'a>(progress: &'a mut Progress<'_>, from: f32, to: f32) -> impl FnMut(f32) -> bool + 'a {
    move |done| progress(from + (to - from) * done)
}

fn denoise(
    model: &Transformer,
    text: &Tensor,
    order: &Order,
    seen: &Seen,
    device: &Device,
    progress: &mut Progress<'_>,
) -> Result<Tensor> {
    let count = order.grid().cells();
    let noise = Noise::new(order.seed).normal(count * CHANNELS);
    let noise = Tensor::from_vec(noise, (1, count, CHANNELS), device)?;
    let grids: Vec<_> = [order.grid()]
        .into_iter()
        .chain(seen.grids.iter().copied())
        .collect();
    let turns = model.turns(text.dim(1)?, &grids)?;
    let times = times(count);
    let mut picture = noise.clone();
    for (number, pair) in times.windows(2).enumerate() {
        #[expect(clippy::cast_precision_loss)]
        let at = |number: usize| 0.2 + 0.7 * number as f32 / STEPS as f32;
        let mut progress = within(progress, at(number), at(number + 1));
        let all = match &seen.references {
            Some(references) => Tensor::cat(&[&picture, references], 1)?,
            None => picture.clone(),
        };
        let direction = model.forward(&all, count, text, pair[0], &turns, &mut progress)?;
        picture = (picture + (direction * (pair[1] - pair[0]))?)?;
        if let Some((known, new)) = &seen.gap {
            // Outside of the gap the picture is known at every step: itself, with less and less
            // noise. So what is new grows out of what is there.
            let known = ((known * (1.0 - pair[1]))? + (&noise * pair[1])?)?;
            picture = (&known + (picture - &known)?.broadcast_mul(new)?)?;
        }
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
            ..Order::default()
        };
        order(1280, 720).check().unwrap();
        for (width, height) in [(1000, 1000), (1536, 1536), (128, 512), (4096, 256)] {
            assert!(order(width, height).check().is_err(), "{width}x{height}");
        }
    }

    #[test]
    fn what_does_not_fit_is_refused_and_references_are_made_smaller() {
        const GB: u64 = 1_000_000_000;
        let mut order = Order {
            prompt: "a lake".to_owned(),
            width: 1280,
            height: 720,
            ..Order::default()
        };
        assert!(order.looks_at(8 * GB).is_ok());
        assert!(matches!(order.looks_at(7 * GB), Err(GenerateError::Memory)));
        assert_eq!(order.work(), 512 + 80 * 45);
        order.references = vec![rings(256, 256, 0, 0)];
        assert_eq!(order.work(), 512 + 80 * 45 + 256);
        assert!(matches!(order.looks_at(8 * GB), Err(GenerateError::Memory)));
        let some = order.looks_at(9 * GB).unwrap();
        assert!((LEAST_READ..MOST_READ).contains(&some), "{some}");
        assert_eq!(order.looks_at(u64::MAX).unwrap(), MOST_READ);
    }

    /// Rings around a point, so that places and colours matter.
    fn rings(width: usize, height: usize, row: usize, column: usize) -> Picture {
        let pixel = |at: usize| {
            let (y, x) = (at / width, at % width);
            let far = y.abs_diff(row).pow(2) + x.abs_diff(column).pow(2);
            let byte = |number: usize| u8::try_from(number % 256).unwrap();
            [
                byte(far / 64),
                byte(x * 255 / width),
                byte(y * 255 / height),
            ]
        };
        Picture {
            width,
            height,
            rgb: (0..width * height).flat_map(pixel).collect(),
        }
    }

    /// `REFRAME_PICTURE_MODELS` is a folder like the one of the example `paint`. With
    /// `REFRAME_REFERENCE_INPUT` it also writes what `tests/fixtures/flux2/generate.py` starts from.
    #[test]
    #[ignore = "needs the models of FLUX.2 klein, 5.2 GB"]
    fn the_reference_code_makes_the_same_picture() {
        let folder = PathBuf::from(std::env::var("REFRAME_PICTURE_MODELS").unwrap());
        let files = Files {
            transformer: folder.join("klein.gguf"),
            encoder: folder.join("qwen3.gguf"),
            decoder: folder.join("vae.safetensors"),
        };
        let mut order = Order {
            prompt: "Make the rings blue, and keep everything else".to_owned(),
            width: 256,
            height: 256,
            seed: 7,
            references: vec![rings(256, 256, 90, 140), rings(320, 256, 200, 30)],
            gap: None,
        };
        let device = best();
        let mut on = |_| true;
        let mut kept = Kept::default();
        let text = kept.read(&files, &order.words(), &device, &mut on).unwrap();
        if let Ok(folder) = std::env::var("REFRAME_REFERENCE_INPUT") {
            let bytes = |picture: &Picture| {
                let shape = (picture.height, picture.width, 3);
                Tensor::from_vec(picture.rgb.clone(), shape, &Device::Cpu).unwrap()
            };
            let noise = Noise::new(order.seed).normal(256 * CHANNELS);
            let tensors = std::collections::HashMap::from([
                ("text", text.clone()),
                ("first", bytes(&order.references[0])),
                ("second", bytes(&order.references[1])),
                (
                    "noise",
                    Tensor::from_vec(noise, (1, 256, CHANNELS), &Device::Cpu).unwrap(),
                ),
                ("grid", Tensor::new(&[16_i64, 16], &Device::Cpu).unwrap()),
            ]);
            let file = std::path::Path::new(&folder).join("in.safetensors");
            candle_core::safetensors::save(&tensors, file).unwrap();
        }
        let expected = include_str!("../../tests/fixtures/flux2/expected.json");
        let expected: serde_json::Value = serde_json::from_str(expected).unwrap();
        // How far apart, against how far the numbers are from 0.
        let apart = |name: &str, ours: &Tensor| {
            let ours = ours.flatten_all().unwrap().to_vec1::<f32>().unwrap();
            let theirs = expected[name].as_array().unwrap();
            let pairs = ours.iter().step_by(61).zip(theirs);
            let pairs = pairs.map(|(a, b)| (f64::from(*a), b.as_f64().unwrap()));
            let (off, all) = pairs.fold((0.0, 0.0), |(off, all), (a, b)| {
                (off + (a - b).powi(2), all + b.powi(2))
            });
            assert_eq!(theirs.len(), ours.len().div_ceil(61));
            let apart = (off / all).sqrt();
            println!("{name}: {apart:.5}");
            apart
        };
        let reader = Reader::load(&files.decoder, &device).unwrap();
        for (name, picture) in ["cells_first", "cells_second"]
            .iter()
            .zip(&order.references)
        {
            assert!(apart(name, &reader.cells(picture, &mut on).unwrap()) < 0.01);
        }
        let model = Transformer::load(&files.transformer, &device, &mut on).unwrap();
        for (name, count) in [("made_2", 2), ("made_1", 1)] {
            order.references.truncate(count);
            let seen = Seen::read(&files, &order, MOST_READ, &device, &mut on).unwrap();
            let made = denoise(&model, &text, &order, &seen, &device, &mut on).unwrap();
            assert!(apart(name, &made) < 0.05);
        }
    }
}
