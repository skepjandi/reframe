//! Turns pixels into what the transformer works with: the encoder of FLUX.2's autoencoder. It comes
//! in the same file as the decoder.
//!
//! After `autoencoder.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).

use std::path::Path;

use candle_core::{Device, Tensor};

use super::filters::{Block, Computed, Filter, LEVELS, Middle, Norm, Parts, Scale};
use super::layers::Watch;
use super::{CELL, CHANNELS, Picture};
use crate::Progress;
use crate::error::{GenerateError, Result};

const BLOCKS: usize = 2;

struct Level {
    blocks: Vec<Block>,
    smaller: Option<Filter>,
}

pub(super) struct Reader {
    into: Filter,
    /// The largest pictures first.
    levels: Vec<Level>,
    middle: Middle,
    norm: Norm,
    out: Filter,
    after: Filter,
    scale: Scale,
    device: Device,
}

impl Reader {
    pub fn load(file: &Path, device: &Device) -> Result<Reader> {
        let reader = Reader::read(&mut Parts::load(file, device)?, device);
        reader.map_err(|error| GenerateError::model(file, error))
    }

    fn read(parts: &mut Parts, device: &Device) -> Computed<Reader> {
        let mut levels = Vec::new();
        for level in 0..LEVELS {
            let name = format!("encoder.down.{level}");
            let blocks = (0..BLOCKS).map(|number| parts.block(&format!("{name}.block.{number}")));
            let blocks = blocks.collect::<Computed<_>>()?;
            let smaller =
                (level + 1 < LEVELS).then(|| parts.filter(&format!("{name}.downsample.conv")));
            levels.push(Level {
                blocks,
                smaller: smaller.transpose()?,
            });
        }
        Ok(Reader {
            into: parts.filter("encoder.conv_in")?,
            levels,
            middle: parts.middle("encoder.mid")?,
            norm: parts.norm("encoder.norm_out")?,
            out: parts.filter("encoder.conv_out")?,
            after: parts.filter("encoder.quant_conv")?,
            scale: parts.scale()?,
            device: device.clone(),
        })
    }

    /// The cells of a picture whose sides are multiples of [`CELL`]: (1, cells, 128), row by row.
    pub fn cells(&self, picture: &Picture, progress: &mut Progress<'_>) -> Result<Tensor> {
        let values: Vec<f32> = picture
            .rgb
            .iter()
            .map(|&at| f32::from(at) / 127.5 - 1.0)
            .collect();
        let x = Tensor::from_vec(values, (picture.height, picture.width, 3), &self.device)?;
        let x = x.permute((2, 0, 1))?.unsqueeze(0)?.contiguous()?;

        let watch = &Watch::new(progress);
        let mut x = self.into.forward(&x, watch)?;
        let mut done = 0.0;
        for level in &self.levels {
            for block in &level.blocks {
                watch.reached(done)?;
                x = block.forward(&x, watch)?;
                done += 0.12;
            }
            if let Some(smaller) = &level.smaller {
                x = smaller.halve(&x, watch)?;
            }
        }
        x = self.middle.forward(&x, watch)?;
        x = self.out.forward(&self.norm.forward(&x)?.silu()?, watch)?;
        // The other half says how sure it is.
        let x = self.after.forward(&x, watch)?.narrow(1, 0, CHANNELS / 4)?;

        let (rows, columns) = (picture.height / CELL, picture.width / CELL);
        let x = x.reshape((1, CHANNELS / 4, rows, 2, columns, 2))?;
        let x = x.permute((0, 1, 3, 5, 2, 4))?.contiguous()?;
        let x = x.reshape((1, CHANNELS, rows, columns))?;
        let x = x
            .broadcast_sub(&self.scale.mean)?
            .broadcast_div(&self.scale.spread)?;
        let cells = x.flatten_from(2)?.transpose(1, 2)?.contiguous()?;
        self.device.synchronize()?;
        Ok(cells)
    }
}
