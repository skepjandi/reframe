//! Choosing a thing in a picture by pointing at it, with SAM 2.1 (tiny) on tract. Reading the picture takes
//! long and is done once; each question after that is quick.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use reframe_frame::Frame;
use tract_onnx::prelude::*;

use crate::error::{NeuralError, Result};

/// Side of the square in which the picture is read.
pub const READ_SIDE: usize = 1024;
/// Side of the square that an answer has.
pub const ANSWER_SIDE: usize = 256;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
/// More points than anybody needs.
pub const MAX_POINTS: usize = 32;

/// A place in the picture, as fractions of its sides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: [f64; 2],
    /// It belongs to something else.
    pub away: bool,
}

/// A picture as the network sees it.
pub struct Seen([TValue; 3]);

/// What was chosen: for each cell of a square of [`ANSWER_SIDE`] over the whole picture, how sure it is. Above
/// zero is the thing.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub cells: Vec<f32>,
    /// How good the network takes it to be, 0 to 1.
    pub sure: f32,
}

type Plan = Arc<TypedSimplePlan>;

pub struct Chooser {
    reader: Plan,
    model: InferenceModel,
    /// One for each number of points, with a frame around the thing or without.
    askers: Mutex<BTreeMap<(usize, bool), Plan>>,
}

fn load(path: &Path) -> Result<InferenceModel> {
    let framework = tract_onnx::onnx()
        .with_ignore_output_shapes(true)
        .with_ignore_value_info(true);
    framework.model_for_path(path).map_err(NeuralError::runtime)
}

/// The picture in the square of the network, channel by channel.
fn prepared(frame: &Frame) -> Vec<f32> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let pixels = frame.data().as_chunks::<4>().0;
    let mut out = vec![0f32; 3 * READ_SIDE * READ_SIDE];
    let place = |at: usize, most: usize| {
        let at = (at as f32 + 0.5) * most as f32 / READ_SIDE as f32 - 0.5;
        let at = at.clamp(0.0, (most - 1) as f32);
        (at as usize, (at as usize + 1).min(most - 1), at.fract())
    };
    let across: Vec<_> = (0..READ_SIDE).map(|x| place(x, w)).collect();
    for y in 0..READ_SIDE {
        let (y0, y1, fy) = place(y, h);
        for (x, (x0, x1, fx)) in across.iter().enumerate() {
            for c in 0..3 {
                let value = |x: usize, y: usize| f32::from(pixels[y * w + x][c]);
                let top = value(*x0, y0) * (1.0 - fx) + value(*x1, y0) * fx;
                let bottom = value(*x0, y1) * (1.0 - fx) + value(*x1, y1) * fx;
                let mean = (top * (1.0 - fy) + bottom * fy) / 255.0;
                out[(c * READ_SIDE + y) * READ_SIDE + x] = (mean - MEAN[c]) / STD[c];
            }
        }
    }
    out
}

impl Chooser {
    /// From the two halves of the network. Each has a file with its numbers beside it.
    pub fn load(reader: &Path, asker: &Path) -> Result<Chooser> {
        let side = READ_SIDE;
        let reader = load(reader)?
            .with_input_fact(0, f32::fact([1, 3, side, side]).into())
            .and_then(|model| model.into_optimized())
            .and_then(|model| model.into_runnable())
            .map_err(NeuralError::runtime)?;
        Ok(Chooser {
            reader,
            model: load(asker)?,
            askers: Mutex::default(),
        })
    }

    /// Reads a picture. One that is not much larger than [`READ_SIDE`] is enough.
    pub fn look(&self, frame: &Frame) -> Result<Seen> {
        let shape = [1, 3, READ_SIDE, READ_SIDE];
        let input = Tensor::from_shape(&shape, &prepared(frame)).map_err(NeuralError::runtime)?;
        let out = self.reader.run(tvec!(input.into()));
        let out: Vec<TValue> = out.map_err(NeuralError::runtime)?.into_iter().collect();
        let wrong = |_| NeuralError::ModelOutput("the picture was not read".into());
        Ok(Seen(out.try_into().map_err(wrong)?))
    }

    fn asker(&self, points: usize, framed: bool, seen: &Seen) -> TractResult<Plan> {
        let mut askers = self.askers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = askers.get(&(points, framed)) {
            return Ok(Arc::clone(known));
        }
        let mut model = self.model.clone();
        model.set_input_fact(0, f32::fact([1, 1, points, 2]).into())?;
        model.set_input_fact(1, i64::fact([1, 1, points]).into())?;
        model.set_input_fact(2, f32::fact([1, usize::from(framed), 4]).into())?;
        for (index, part) in seen.0.iter().enumerate() {
            model.set_input_fact(3 + index, f32::fact(part.shape()).into())?;
        }
        let plan = model.into_optimized()?.into_runnable()?;
        askers.insert((points, framed), Arc::clone(&plan));
        Ok(plan)
    }

    /// What is at these places, or in this frame (left, top, right, bottom as fractions).
    pub fn choose(&self, seen: &Seen, points: &[Point], frame: Option<[f64; 4]>) -> Result<Answer> {
        if points.len() > MAX_POINTS || (points.is_empty() && frame.is_none()) {
            let reason = format!("choose with 1 to {MAX_POINTS} points or a frame");
            return Err(NeuralError::InvalidInput(reason));
        }
        let side = |v: f64| (v.clamp(0.0, 1.0) * READ_SIDE as f64) as f32;
        let mut places: Vec<f32> = points.iter().flat_map(|p| p.at.map(side)).collect();
        let mut kinds: Vec<i64> = points.iter().map(|p| i64::from(!p.away)).collect();
        if points.is_empty() {
            // The network wants at least one: this says that there is none.
            places.extend([0.0, 0.0]);
            kinds.push(-1);
        }
        let around: Vec<f32> = frame.into_iter().flatten().map(side).collect();
        let count = kinds.len();
        let ask = || -> TractResult<_> {
            let plan = self.asker(count, frame.is_some(), seen)?;
            let [fine, middle, coarse] = seen.0.clone();
            plan.run(tvec!(
                Tensor::from_shape(&[1, 1, count, 2], &places)?.into(),
                Tensor::from_shape(&[1, 1, count], &kinds)?.into(),
                Tensor::from_shape(&[1, around.len() / 4, 4], &around)?.into(),
                fine,
                middle,
                coarse,
            ))
        };
        let out = ask().map_err(NeuralError::runtime)?;
        let numbers = |index: usize| -> Result<Vec<f32>> {
            let part = out.get(index);
            let part = part.ok_or_else(|| NeuralError::ModelOutput("no answer".into()))?;
            let view = part.to_plain_array_view::<f32>();
            Ok(view
                .map_err(NeuralError::runtime)?
                .iter()
                .copied()
                .collect())
        };
        // Three answers: a part of a thing, the thing, and all of it.
        let (scores, masks) = (numbers(0)?, numbers(1)?);
        let cells = ANSWER_SIDE * ANSWER_SIDE;
        let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
        let best = best.and_then(|(index, sure)| {
            Some((masks.get(index * cells..(index + 1) * cells)?, *sure))
        });
        let (cells, sure) = best.ok_or_else(|| NeuralError::ModelOutput("no mask".into()))?;
        if !cells.iter().all(|value| value.is_finite()) {
            return Err(NeuralError::ModelOutput("a mask with no numbers".into()));
        }
        Ok(Answer {
            cells: cells.to_vec(),
            sure: sure.clamp(0.0, 1.0),
        })
    }
}

impl std::fmt::Debug for Chooser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chooser").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_the_square_whatever_its_shape() {
        let mut frame = Frame::filled(30, 10, [255, 0, 0, 255]).unwrap();
        for y in 0..10 {
            frame.set_pixel(29, y, [0, 0, 255, 255]);
        }
        let input = prepared(&frame);
        let at = |c: usize, x: usize, y: usize| input[(c * READ_SIDE + y) * READ_SIDE + x];
        assert!((at(0, 0, 0) - (1.0 - MEAN[0]) / STD[0]).abs() < 1e-5);
        assert!((at(2, READ_SIDE - 1, 500) - (1.0 - MEAN[2]) / STD[2]).abs() < 1e-5);
    }

    /// `REFRAME_SAM=<folder>` with the four files: a red disc on a green ground, chosen by a point, and what
    /// is around it by another.
    #[test]
    #[ignore = "needs the model, 78 MB"]
    fn it_chooses_what_is_pointed_at() {
        let folder = std::path::PathBuf::from(std::env::var("REFRAME_SAM").unwrap());
        let chooser = Chooser::load(
            &folder.join("vision_encoder_fp16.onnx"),
            &folder.join("prompt_encoder_mask_decoder_fp16.onnx"),
        )
        .unwrap();
        let mut frame = Frame::filled(900, 600, [40, 140, 60, 255]).unwrap();
        for (x, y) in (0..900).flat_map(|x| (0..600).map(move |y| (x, y))) {
            if f64::from(x - 300).hypot(f64::from(y - 300)) < 150.0 {
                frame.set_pixel(x as u32, y as u32, [220, 40, 40, 255]);
            }
        }
        let start = std::time::Instant::now();
        let seen = chooser.look(&frame).unwrap();
        println!("read in {:?}", start.elapsed());
        let share = |answer: &Answer| {
            let count = answer.cells.iter().filter(|v| **v > 0.0).count();
            count as f64 / answer.cells.len() as f64
        };
        let disc = std::f64::consts::PI * 150.0 * 150.0 / (900.0 * 600.0);
        let on = Point {
            at: [1.0 / 3.0, 0.5],
            away: false,
        };
        for _ in 0..2 {
            let start = std::time::Instant::now();
            let one = chooser.choose(&seen, &[on], None).unwrap();
            println!("chosen in {:?}, {}", start.elapsed(), one.sure);
            assert!((share(&one) - disc).abs() < 0.01, "{} {disc}", share(&one));
        }
        let framed = chooser.choose(&seen, &[], Some([0.15, 0.2, 0.52, 0.78]));
        assert!((share(&framed.unwrap()) - disc).abs() < 0.01);
    }
}
