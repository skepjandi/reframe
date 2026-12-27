//! What the text encoder and the transformer are both made of.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use candle_core::quantized::gguf_file::Content;
use candle_core::quantized::{QMatMul, QTensor};
use candle_core::{D, DType, Device, Module, Tensor};
use candle_nn::attention::{AttnMask, flash_attn};

use crate::error::{GenerateError, Result};
use crate::memory::Guard;
use crate::{Progress, step};

type Computed<T = Tensor> = candle_core::Result<T>;

/// Tokens that are computed at a time. A chip cannot be stopped in the middle of what it was given,
/// and what lies between two steps takes less memory.
const PIECE: usize = 2048;

/// Lets a long computation stop between its pieces.
pub(super) struct Watch<'a, 'b> {
    progress: RefCell<&'a mut Progress<'b>>,
    done: Cell<f32>,
    guard: Guard,
}

impl<'a, 'b> Watch<'a, 'b> {
    pub fn new(progress: &'a mut Progress<'b>) -> Watch<'a, 'b> {
        Watch {
            progress: RefCell::new(progress),
            done: Cell::new(0.0),
            guard: Guard::default(),
        }
    }

    pub fn reached(&self, done: f32) -> Result<()> {
        self.done.set(done);
        step(&mut **self.progress.borrow_mut(), done)
    }

    /// Otherwise everything is only queued, and neither progress nor stopping means much.
    pub fn wait_for(&self, device: &Device) -> Result<()> {
        device.synchronize()?;
        self.guard.look()?;
        self.reached(self.done.get())
    }

    /// `work` for some tokens of `length` after the other; it gets the first one and how many. The
    /// results have the tokens in dimension 1.
    pub fn in_pieces(
        &self,
        length: usize,
        device: &Device,
        work: impl Fn(usize, usize) -> Computed,
    ) -> Result<Tensor> {
        let mut pieces = Vec::with_capacity(length.div_ceil(PIECE));
        for from in (0..length).step_by(PIECE) {
            pieces.push(work(from, PIECE.min(length - from))?);
            self.wait_for(device)?;
        }
        Ok(Tensor::cat(&pieces, 1)?)
    }
}

/// A GGUF file that is read tensor by tensor.
pub(super) struct Weights {
    pub content: Content,
    path: PathBuf,
    file: BufReader<File>,
    device: Device,
}

impl Weights {
    pub fn open(path: &Path, device: &Device) -> Result<Weights> {
        let bad = |error: String| GenerateError::model(path, error);
        let file = File::open(path).map_err(|error| bad(error.to_string()))?;
        let mut file = BufReader::with_capacity(1 << 20, file);
        let content = Content::read(&mut file).map_err(|error| bad(error.to_string()))?;
        Ok(Weights {
            content,
            path: path.to_path_buf(),
            file,
            device: device.clone(),
        })
    }

    /// As it is in the file.
    pub fn packed(&mut self, name: &str) -> Result<Arc<QTensor>> {
        let tensor = self.content.tensor(&mut self.file, name, &self.device);
        let tensor = tensor.map_err(|error| GenerateError::model(&self.path, error))?;
        Ok(Arc::new(tensor))
    }

    pub fn plain(&mut self, name: &str) -> Result<Tensor> {
        let tensor = self.packed(name)?.dequantize(&self.device)?;
        Ok(tensor.to_dtype(DType::F32)?)
    }

    /// All of them are without an offset.
    pub fn linear(&mut self, name: &str) -> Result<Matrix> {
        let matrix = QMatMul::from_arc(self.packed(&format!("{name}.weight"))?)?;
        Ok(Matrix(match matrix {
            // Some come as 16-bit numbers, and the rest is computed with 32.
            QMatMul::Tensor(tensor) => QMatMul::Tensor(tensor.to_dtype(DType::F32)?),
            packed => packed,
        }))
    }
}

/// A matrix to multiply with, packed or not.
pub(super) struct Matrix(QMatMul);

impl Matrix {
    /// candle 0.11.1 forgets on graphics chips where a part of a tensor begins, and multiplies its
    /// first rows instead (`QMetalStorage::fwd`). A copy begins at the beginning.
    pub fn forward(&self, x: &Tensor) -> Computed {
        let packed = matches!(self.0, QMatMul::QTensor(_));
        let is_part = x.layout().start_offset() != 0;
        match packed && is_part && x.device().is_metal() {
            true => self.0.forward(&x.force_contiguous()?),
            // Parts put side by side do not lie in rows.
            false => self.0.forward(&x.contiguous()?),
        }
    }
}

/// Divides by the root of the mean square, then scales.
pub(super) struct RmsNorm(pub Tensor);

impl RmsNorm {
    pub fn forward(&self, x: &Tensor) -> Computed {
        let size = (x.sqr()?.mean_keepdim(D::Minus1)? + 1e-6)?.sqrt()?;
        x.broadcast_div(&size)?.broadcast_mul(&self.0)
    }
}

/// Splits the last dimension into heads: (1, heads, length, size).
pub(super) fn heads(x: &Tensor, count: usize) -> Computed {
    let (batch, length, size) = x.dims3()?;
    x.reshape((batch, length, count, size / count))?
        .transpose(1, 2)?
        .contiguous()
}

/// What candle's kernel for graphics chips can do for the size of a head.
const CHIP_SIZES: [usize; 7] = [32, 64, 72, 80, 96, 128, 256];

/// Attention over (1, heads, length, size), as (1, length, heads * size). `mask` is added.
pub(super) fn attend(q: &Tensor, k: &Tensor, v: &Tensor, mask: Option<&Tensor>) -> Computed {
    #[expect(clippy::cast_precision_loss)]
    let scale = 1.0 / (q.dim(D::Minus1)? as f32).sqrt();
    let seen = if q.device().is_metal() {
        let (_, heads, length, size) = q.dims4()?;
        if !CHIP_SIZES.contains(&size) {
            return in_parts(q, k, v, f64::from(scale));
        }
        let shape = (1, heads, length, k.dim(2)?);
        let mask = mask.map(|mask| mask.broadcast_as(shape)).transpose()?;
        candle_nn::ops::sdpa(q, k, v, mask.as_ref(), false, scale, 1.0)?
    } else {
        let turned = |x: &Tensor| x.transpose(1, 2)?.contiguous();
        let mask = mask.map_or(AttnMask::None, |mask| AttnMask::Mask(mask.clone()));
        flash_attn::<f32>(
            &turned(q)?,
            &turned(k)?,
            &turned(v)?,
            scale,
            mask,
            None,
            None,
        )?
    };
    seen.transpose(1, 2)?.flatten_from(2)
}

/// So many places are looked from at a time, because the table of who sees whom is large.
const FROM: usize = 1024;

/// The same for heads of any size, step by step.
fn in_parts(q: &Tensor, k: &Tensor, v: &Tensor, scale: f64) -> Computed {
    let length = q.dim(2)?;
    let k = k.transpose(2, 3)?.contiguous()?;
    let parts = (0..length).step_by(FROM).map(|from| {
        let q = q.narrow(2, from, FROM.min(length - from))?.contiguous()?;
        let table = candle_nn::ops::softmax_last_dim(&(q.matmul(&k)? * scale)?)?;
        table.matmul(v)
    });
    let parts = parts.collect::<Computed<Vec<_>>>()?;
    Tensor::cat(&parts, 2)?.transpose(1, 2)?.flatten_from(2)
}

/// How far each pair of numbers is turned at each place: (length, size / 2).
pub(super) struct Turns {
    cos: Tensor,
    sin: Tensor,
}

impl Turns {
    /// `places` has one row for each token with its place along each axis; each axis turns `size`
    /// numbers.
    #[expect(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub fn new(places: &[Vec<u32>], size: usize, theta: f64, device: &Device) -> Computed<Turns> {
        let axes = places.first().map_or(0, Vec::len);
        let mut angles = Vec::with_capacity(places.len() * axes * size / 2);
        for place in places.iter().flatten() {
            let steps = (0..size).step_by(2);
            let speeds = steps.map(|step| theta.powf(-(step as f64) / size as f64));
            angles.extend(speeds.map(|speed| (f64::from(*place) * speed) as f32));
        }
        let angles = Tensor::from_vec(angles, (places.len(), axes * size / 2), device)?;
        Ok(Turns {
            cos: angles.cos()?,
            sin: angles.sin()?,
        })
    }

    fn turn(&self, a: &Tensor, b: &Tensor) -> Computed<(Tensor, Tensor)> {
        let first = (a.broadcast_mul(&self.cos)? - b.broadcast_mul(&self.sin)?)?;
        let second = (a.broadcast_mul(&self.sin)? + b.broadcast_mul(&self.cos)?)?;
        Ok((first, second))
    }

    /// The numbers of a pair stand next to each other.
    pub fn neighbours(&self, x: &Tensor) -> Computed {
        let (batch, heads, length, size) = x.dims4()?;
        let pairs = x.reshape((batch, heads, length, size / 2, 2))?;
        let half = |at| pairs.narrow(4, at, 1)?.squeeze(4);
        let (a, b) = self.turn(&half(0)?, &half(1)?)?;
        Tensor::stack(&[a, b], 4)?.reshape((batch, heads, length, size))
    }

    /// The first numbers of all pairs come first.
    pub fn halves(&self, x: &Tensor) -> Computed {
        let half = x.dim(D::Minus1)? / 2;
        let (a, b) = self.turn(
            &x.narrow(D::Minus1, 0, half)?,
            &x.narrow(D::Minus1, half, half)?,
        )?;
        Tensor::cat(&[a, b], D::Minus1)
    }
}

#[cfg(test)]
mod tests {
    use candle_core::quantized::GgmlDType;

    use super::*;
    use crate::noise::Noise;

    /// On a graphics chip this was the picture's rows multiplied as if they were the text's.
    #[test]
    fn a_part_of_a_tensor_is_multiplied_like_a_copy_of_it() {
        let device = crate::device::best();
        let numbers = |seed, rows: usize| {
            Tensor::from_vec(Noise::new(seed).normal(rows * 64), (rows, 64), &device).unwrap()
        };
        let packed = QTensor::quantize(&numbers(1, 32), GgmlDType::Q4_0).unwrap();
        let matrix = Matrix(QMatMul::from_qtensor(packed).unwrap());
        let all = numbers(2, 40).unsqueeze(0).unwrap();
        let part = matrix.forward(&all.narrow(1, 24, 16).unwrap()).unwrap();
        let whole = matrix.forward(&all).unwrap().narrow(1, 24, 16).unwrap();
        let apart = (part - whole).unwrap().abs().unwrap().max_all().unwrap();
        assert!(apart.to_scalar::<f32>().unwrap() < 1e-3);

        let half = |from| all.narrow(2, from, 32).unwrap();
        let beside = Tensor::cat(&[half(0), half(32)], 2).unwrap();
        let apart = (matrix.forward(&beside).unwrap() - matrix.forward(&all).unwrap()).unwrap();
        let apart = apart.abs().unwrap().max_all().unwrap();
        assert!(apart.to_scalar::<f32>().unwrap() < 1e-3);
    }
}
