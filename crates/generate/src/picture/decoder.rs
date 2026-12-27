//! Turns what the transformer made into pixels: the decoder of FLUX.2's autoencoder, in the smaller
//! version its makers trained for this.
//!
//! After `autoencoder.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).

use std::collections::HashMap;
use std::path::Path;

use candle_core::{D, DType, Device, Tensor};

use super::layers::attend;
use crate::error::{GenerateError, Result};
use crate::{Progress, step};

const LEVELS: usize = 4;
const BLOCKS: usize = 3;
const GROUPS: usize = 32;
/// Rows a filter works on at a time. The filter needs nine times the memory of what it reads.
const ROWS: usize = 64;

type Computed<T = Tensor> = candle_core::Result<T>;

struct Parts {
    tensors: HashMap<String, Tensor>,
    device: Device,
}

impl Parts {
    fn take(&mut self, name: &str) -> Computed {
        let tensor = self.tensors.remove(name);
        let tensor = tensor.ok_or_else(|| candle_core::Error::CannotFindTensor {
            path: name.to_owned(),
        })?;
        tensor.to_device(&self.device)?.to_dtype(DType::F32)
    }

    fn filter(&mut self, name: &str) -> Computed<Filter> {
        let offset = self.take(&format!("{name}.bias"))?;
        Ok(Filter {
            weight: self.take(&format!("{name}.weight"))?,
            offset: offset.reshape((1, (), 1, 1))?,
        })
    }

    fn norm(&mut self, name: &str) -> Computed<Norm> {
        let part = |tensor: Tensor| tensor.reshape((1, (), 1, 1));
        Ok(Norm {
            scale: part(self.take(&format!("{name}.weight"))?)?,
            offset: part(self.take(&format!("{name}.bias"))?)?,
        })
    }

    fn block(&mut self, name: &str) -> Computed<Block> {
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
struct Filter {
    weight: Tensor,
    offset: Tensor,
}

impl Filter {
    /// Strip by strip, with the same result as at once.
    fn forward(&self, x: &Tensor) -> Computed {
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
            x.device().synchronize()?;
        }
        Tensor::cat(&strips, 2)?.broadcast_add(&self.offset)
    }
}

struct Norm {
    scale: Tensor,
    offset: Tensor,
}

impl Norm {
    fn forward(&self, x: &Tensor) -> Computed {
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

struct Block {
    first: (Norm, Filter),
    second: (Norm, Filter),
    across: Option<Filter>,
}

impl Block {
    fn forward(&self, x: &Tensor) -> Computed {
        let mut y = x.clone();
        for (norm, filter) in [&self.first, &self.second] {
            y = filter.forward(&norm.forward(&y)?.silu()?)?;
        }
        let x = match &self.across {
            Some(across) => across.forward(x)?,
            None => x.clone(),
        };
        x + y
    }
}

/// Every place looks at every other.
struct Look {
    norm: Norm,
    q: Filter,
    k: Filter,
    v: Filter,
    out: Filter,
}

impl Look {
    fn forward(&self, x: &Tensor) -> Computed {
        let (batch, size, rows, columns) = x.dims4()?;
        let y = self.norm.forward(x)?;
        let flat = |filter: &Filter| {
            let y = filter.forward(&y)?.flatten_from(2)?;
            y.transpose(1, 2)?.unsqueeze(1)?.contiguous()
        };
        let seen = attend(&flat(&self.q)?, &flat(&self.k)?, &flat(&self.v)?, None)?;
        let seen = seen
            .transpose(1, 2)?
            .reshape((batch, size, rows, columns))?;
        x + self.out.forward(&seen)?
    }
}

struct Level {
    blocks: Vec<Block>,
    larger: Option<Filter>,
}

pub(super) struct Decoder {
    mean: Tensor,
    spread: Tensor,
    before: Filter,
    into: Filter,
    middle: (Block, Look, Block),
    /// The largest pictures last.
    levels: Vec<Level>,
    norm: Norm,
    out: Filter,
}

impl Decoder {
    pub fn load(file: &Path, device: &Device) -> Result<Decoder> {
        let bad = |error: candle_core::Error| GenerateError::model(file, error);
        let tensors = candle_core::safetensors::load(file, &Device::Cpu).map_err(bad)?;
        let device = device.clone();
        Decoder::read(&mut Parts { tensors, device }).map_err(bad)
    }

    fn read(parts: &mut Parts) -> Computed<Decoder> {
        let spread = (parts.take("bn.running_var")? + 1e-4)?.sqrt()?;
        let mean = parts.take("bn.running_mean")?;
        let middle = "decoder.mid.attn_1";
        let mut levels = Vec::new();
        for level in (0..LEVELS).rev() {
            let name = format!("decoder.up.{level}");
            let blocks = (0..BLOCKS).map(|number| parts.block(&format!("{name}.block.{number}")));
            let blocks = blocks.collect::<Computed<_>>()?;
            let larger = (level > 0).then(|| parts.filter(&format!("{name}.upsample.conv")));
            levels.push(Level {
                blocks,
                larger: larger.transpose()?,
            });
        }
        Ok(Decoder {
            mean: mean.reshape((1, (), 1, 1))?,
            spread: spread.reshape((1, (), 1, 1))?,
            before: parts.filter("decoder.post_quant_conv")?,
            into: parts.filter("decoder.conv_in")?,
            middle: (
                parts.block("decoder.mid.block_1")?,
                Look {
                    norm: parts.norm(&format!("{middle}.norm"))?,
                    q: parts.filter(&format!("{middle}.q"))?,
                    k: parts.filter(&format!("{middle}.k"))?,
                    v: parts.filter(&format!("{middle}.v"))?,
                    out: parts.filter(&format!("{middle}.proj_out"))?,
                },
                parts.block("decoder.mid.block_2")?,
            ),
            levels,
            norm: parts.norm("decoder.norm_out")?,
            out: parts.filter("decoder.conv_out")?,
        })
    }

    /// (1, 128, rows, columns) to (1, 3, 16 rows, 16 columns), from -1 to 1.
    pub fn forward(&self, x: &Tensor, progress: &mut Progress<'_>) -> Result<Tensor> {
        let x = x.broadcast_mul(&self.spread)?.broadcast_add(&self.mean)?;
        // Each cell holds two by two smaller ones.
        let (batch, size, rows, columns) = x.dims4()?;
        let x = x.reshape((batch, size / 4, 2, 2, rows, columns))?;
        let x = x.permute((0, 1, 4, 2, 5, 3))?.contiguous()?;
        let x = x.reshape((batch, size / 4, 2 * rows, 2 * columns))?;

        let mut x = self.into.forward(&self.before.forward(&x)?)?;
        let (first, look, second) = &self.middle;
        x = second.forward(&look.forward(&first.forward(&x)?)?)?;
        let mut done = 0.1;
        for level in &self.levels {
            for block in &level.blocks {
                step(progress, done)?;
                x = block.forward(&x)?;
                done += 0.07;
            }
            if let Some(larger) = &level.larger {
                let (_, _, rows, columns) = x.dims4()?;
                x = larger.forward(&x.upsample_nearest2d(2 * rows, 2 * columns)?)?;
            }
        }
        Ok(self.out.forward(&self.norm.forward(&x)?.silu()?)?)
    }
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
            let strips = filter.forward(&x).unwrap();
            assert_eq!(whole.dims(), strips.dims());
            let apart = (whole - strips).unwrap().abs().unwrap().max_all().unwrap();
            assert!(apart.to_scalar::<f32>().unwrap() < 1e-4);
        }
    }
}
