//! What both halves of FLUX.2's autoencoder are made of.
//!
//! After `autoencoder.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).

use std::collections::HashMap;
use std::path::Path;

use candle_core::{D, DType, Device, Tensor};

use super::layers::{Watch, attend};
use crate::error::{GenerateError, Result};

pub(super) const LEVELS: usize = 4;
const GROUPS: usize = 32;
/// Rows a filter works on at a time. The filter needs nine times the memory of what it reads.
const ROWS: usize = 64;

pub(super) type Computed<T = Tensor> = candle_core::Result<T>;

pub(super) struct Parts {
    tensors: HashMap<String, Tensor>,
    device: Device,
}

impl Parts {
    pub fn load(file: &Path, device: &Device) -> Result<Parts> {
        let tensors = candle_core::safetensors::load(file, &Device::Cpu);
        Ok(Parts {
            tensors: tensors.map_err(|error| GenerateError::model(file, error))?,
            device: device.clone(),
        })
    }

    /// The middle and the spread of each number of a cell.
    pub fn scale(&mut self) -> Computed<Scale> {
        let spread = (self.take("bn.running_var")? + 1e-4)?.sqrt()?;
        Ok(Scale {
            mean: self.take("bn.running_mean")?.reshape((1, (), 1, 1))?,
            spread: spread.reshape((1, (), 1, 1))?,
        })
    }

    /// The part between the smallest pictures and the cells.
    pub fn middle(&mut self, name: &str) -> Computed<Middle> {
        Ok(Middle {
            first: self.block(&format!("{name}.block_1"))?,
            look: Look::read(self, &format!("{name}.attn_1"))?,
            second: self.block(&format!("{name}.block_2"))?,
        })
    }

    pub fn take(&mut self, name: &str) -> Computed {
        let tensor = self.tensors.remove(name);
        let tensor = tensor.ok_or_else(|| candle_core::Error::CannotFindTensor {
            path: name.to_owned(),
        })?;
        tensor.to_device(&self.device)?.to_dtype(DType::F32)
    }

    pub fn filter(&mut self, name: &str) -> Computed<Filter> {
        let offset = self.take(&format!("{name}.bias"))?;
        Ok(Filter {
            weight: self.take(&format!("{name}.weight"))?,
            offset: offset.reshape((1, (), 1, 1))?,
        })
    }

    pub fn norm(&mut self, name: &str) -> Computed<Norm> {
        let part = |tensor: Tensor| tensor.reshape((1, (), 1, 1));
        Ok(Norm {
            scale: part(self.take(&format!("{name}.weight"))?)?,
            offset: part(self.take(&format!("{name}.bias"))?)?,
        })
    }

    pub fn block(&mut self, name: &str) -> Computed<Block> {
        let across = format!("{name}.nin_shortcut");
        let other = self.tensors.contains_key(&format!("{across}.weight"));
        Ok(Block {
            first: (
                self.norm(&format!("{name}.norm1"))?,
                self.filter(&format!("{name}.conv1"))?,
            ),
            second: (
                self.norm(&format!("{name}.norm2"))?,
                self.filter(&format!("{name}.conv2"))?,
            ),
            across: other.then(|| self.filter(&across)).transpose()?,
        })
    }
}

/// A filter of 1 or 3 pixels that keeps the size.
pub(super) struct Filter {
    weight: Tensor,
    offset: Tensor,
}

impl Filter {
    /// Strip by strip, with the same result as at once.
    pub fn forward(&self, x: &Tensor, watch: &Watch<'_, '_>) -> Result<Tensor> {
        let edge = self.weight.dim(2)? / 2;
        let height = x.dim(2)?;
        let mut strips = Vec::new();
        for top in (0..height).step_by(ROWS) {
            let bottom = (top + ROWS).min(height);
            let (from, to) = (top.saturating_sub(edge), (bottom + edge).min(height));
            let (above, below) = (edge - (top - from), edge - (to - bottom));
            let strip = x.narrow(2, from, to - from)?;
            let strip = strip
                .pad_with_zeros(2, above, below)?
                .pad_with_zeros(3, edge, edge)?
                .contiguous()?;
            strips.push(strip.conv2d(&self.weight, 0, 1, 1, 1)?);
            watch.wait_for(x.device())?;
        }
        Ok(Tensor::cat(&strips, 2)?.broadcast_add(&self.offset)?)
    }

    /// Half the size. The makers add a row below and a column at the right, and none elsewhere.
    pub fn halve(&self, x: &Tensor, watch: &Watch<'_, '_>) -> Result<Tensor> {
        let height = x.dim(2)?;
        let mut strips = Vec::new();
        for top in (0..height).step_by(ROWS) {
            let bottom = (top + ROWS).min(height);
            let to = (bottom + 1).min(height);
            let strip = x.narrow(2, top, to - top)?;
            let strip = strip
                .pad_with_zeros(2, 0, bottom + 1 - to)?
                .pad_with_zeros(3, 0, 1)?
                .contiguous()?;
            strips.push(strip.conv2d(&self.weight, 0, 2, 1, 1)?);
            watch.wait_for(x.device())?;
        }
        Ok(Tensor::cat(&strips, 2)?.broadcast_add(&self.offset)?)
    }
}

pub(super) struct Norm {
    scale: Tensor,
    offset: Tensor,
}

impl Norm {
    pub fn forward(&self, x: &Tensor) -> Computed {
        let shape = x.dims4()?;
        let x = x.reshape((shape.0, GROUPS, ()))?;
        let x = x.broadcast_sub(&x.mean_keepdim(D::Minus1)?)?;
        let spread = (x.sqr()?.mean_keepdim(D::Minus1)? + 1e-6)?.sqrt()?;
        x.broadcast_div(&spread)?
            .reshape(shape)?
            .broadcast_mul(&self.scale)?
            .broadcast_add(&self.offset)
    }
}

pub(super) struct Block {
    first: (Norm, Filter),
    second: (Norm, Filter),
    across: Option<Filter>,
}

impl Block {
    pub fn forward(&self, x: &Tensor, watch: &Watch<'_, '_>) -> Result<Tensor> {
        let mut y = x.clone();
        for (norm, filter) in [&self.first, &self.second] {
            y = filter.forward(&norm.forward(&y)?.silu()?, watch)?;
        }
        let x = match &self.across {
            Some(across) => across.forward(x, watch)?,
            None => x.clone(),
        };
        Ok((x + y)?)
    }
}

/// Every place looks at every other.
pub(super) struct Look {
    norm: Norm,
    q: Filter,
    k: Filter,
    v: Filter,
    out: Filter,
}

impl Look {
    pub fn read(parts: &mut Parts, name: &str) -> Computed<Look> {
        Ok(Look {
            norm: parts.norm(&format!("{name}.norm"))?,
            q: parts.filter(&format!("{name}.q"))?,
            k: parts.filter(&format!("{name}.k"))?,
            v: parts.filter(&format!("{name}.v"))?,
            out: parts.filter(&format!("{name}.proj_out"))?,
        })
    }

    pub fn forward(&self, x: &Tensor, watch: &Watch<'_, '_>) -> Result<Tensor> {
        let (batch, size, rows, columns) = x.dims4()?;
        let y = self.norm.forward(x)?;
        let flat = |filter: &Filter| -> Result<Tensor> {
            let y = filter.forward(&y, watch)?.flatten_from(2)?;
            Ok(y.transpose(1, 2)?.unsqueeze(1)?.contiguous()?)
        };
        let seen = attend(&flat(&self.q)?, &flat(&self.k)?, &flat(&self.v)?, None)?;
        let seen = seen
            .transpose(1, 2)?
            .reshape((batch, size, rows, columns))?;
        Ok((x + self.out.forward(&seen, watch)?)?)
    }
}

pub(super) struct Middle {
    first: Block,
    look: Look,
    second: Block,
}

impl Middle {
    pub fn forward(&self, x: &Tensor, watch: &Watch<'_, '_>) -> Result<Tensor> {
        let x = self.look.forward(&self.first.forward(x, watch)?, watch)?;
        self.second.forward(&x, watch)
    }
}

/// The transformer works with numbers around 0 that are about as far apart as noise.
pub(super) struct Scale {
    pub mean: Tensor,
    pub spread: Tensor,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_give_the_same_picture_as_the_whole() {
        let device = Device::Cpu;
        let numbers = |count: usize| crate::noise::Noise::new(3).normal(count);
        for (edge, height) in [(3, 2 * ROWS + 1), (3, ROWS - 1), (1, ROWS + 5)] {
            let x = Tensor::from_vec(numbers(4 * height * 9), (1, 4, height, 9), &device).unwrap();
            let weight = Tensor::from_vec(numbers(8 * edge * edge), (2, 4, edge, edge), &device);
            let filter = Filter {
                weight: weight.unwrap(),
                offset: Tensor::zeros((1, 2, 1, 1), DType::F32, &device).unwrap(),
            };
            let whole = x.conv2d(&filter.weight, edge / 2, 1, 1, 1).unwrap();
            let strips = filter.forward(&x, &Watch::new(&mut |_| true)).unwrap();
            assert_eq!(whole.dims(), strips.dims());
            let apart = (whole - strips).unwrap().abs().unwrap().max_all().unwrap();
            assert!(apart.to_scalar::<f32>().unwrap() < 1e-4);
        }
    }

    #[test]
    fn strips_halve_like_the_whole() {
        let device = Device::Cpu;
        let numbers = |count: usize| crate::noise::Noise::new(5).normal(count);
        for height in [2 * ROWS, 2 * ROWS + 6, ROWS - 2] {
            let x =
                Tensor::from_vec(numbers(4 * height * 10), (1, 4, height, 10), &device).unwrap();
            let filter = Filter {
                weight: Tensor::from_vec(numbers(72), (2, 4, 3, 3), &device).unwrap(),
                offset: Tensor::zeros((1, 2, 1, 1), DType::F32, &device).unwrap(),
            };
            let padded = x.pad_with_zeros(2, 0, 1).unwrap();
            let padded = padded.pad_with_zeros(3, 0, 1).unwrap();
            let whole = padded.conv2d(&filter.weight, 0, 2, 1, 1).unwrap();
            let strips = filter.halve(&x, &Watch::new(&mut |_| true)).unwrap();
            assert_eq!(strips.dims(), [1, 2, height / 2, 5]);
            let apart = (whole - strips).unwrap().abs().unwrap().max_all().unwrap();
            assert!(apart.to_scalar::<f32>().unwrap() < 1e-4);
        }
    }
}
