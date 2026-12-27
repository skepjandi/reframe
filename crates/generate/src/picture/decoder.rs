//! Turns what the transformer made into pixels: the decoder of FLUX.2's autoencoder, in the smaller
//! version its makers trained for this.
//!
//! After `autoencoder.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).

use std::path::Path;

use candle_core::{Device, Tensor};

use super::filters::{Block, Computed, Filter, LEVELS, Middle, Norm, Parts, Scale};
use super::layers::Watch;
use crate::Progress;
use crate::error::{GenerateError, Result};

const BLOCKS: usize = 3;

struct Level {
    blocks: Vec<Block>,
    larger: Option<Filter>,
}

pub(super) struct Decoder {
    scale: Scale,
    before: Filter,
    into: Filter,
    middle: Middle,
    /// The largest pictures last.
    levels: Vec<Level>,
    norm: Norm,
    out: Filter,
}

impl Decoder {
    pub fn load(file: &Path, device: &Device) -> Result<Decoder> {
        let decoder = Decoder::read(&mut Parts::load(file, device)?);
        decoder.map_err(|error| GenerateError::model(file, error))
    }

    fn read(parts: &mut Parts) -> Computed<Decoder> {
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
            scale: parts.scale()?,
            before: parts.filter("decoder.post_quant_conv")?,
            into: parts.filter("decoder.conv_in")?,
            middle: parts.middle("decoder.mid")?,
            levels,
            norm: parts.norm("decoder.norm_out")?,
            out: parts.filter("decoder.conv_out")?,
        })
    }

    /// (1, 128, rows, columns) to (1, 3, 16 rows, 16 columns), from -1 to 1.
    pub fn forward(&self, x: &Tensor, progress: &mut Progress<'_>) -> Result<Tensor> {
        let x = x
            .broadcast_mul(&self.scale.spread)?
            .broadcast_add(&self.scale.mean)?;
        // Each cell holds two by two smaller ones.
        let (batch, size, rows, columns) = x.dims4()?;
        let x = x.reshape((batch, size / 4, 2, 2, rows, columns))?;
        let x = x.permute((0, 1, 4, 2, 5, 3))?.contiguous()?;
        let x = x.reshape((batch, size / 4, 2 * rows, 2 * columns))?;

        let watch = &Watch::new(progress);
        let x = self.into.forward(&self.before.forward(&x, watch)?, watch)?;
        let mut x = self.middle.forward(&x, watch)?;
        let mut done = 0.1;
        for level in &self.levels {
            for block in &level.blocks {
                watch.reached(done)?;
                x = block.forward(&x, watch)?;
                done += 0.07;
            }
            if let Some(larger) = &level.larger {
                let (_, _, rows, columns) = x.dims4()?;
                x = larger.forward(&x.upsample_nearest2d(2 * rows, 2 * columns)?, watch)?;
            }
        }
        self.out.forward(&self.norm.forward(&x)?.silu()?, watch)
    }
}
