//! FLUX.2 klein 4B: takes noise out of a picture, a step at a time.
//!
//! After `model.py` in <https://github.com/black-forest-labs/flux2> (Apache-2.0).

use std::path::Path;

use candle_core::{D, Device, Tensor};

use super::layers::{Matrix, RmsNorm, Turns, Watch, Weights, attend, heads};
use crate::error::Result;
use crate::{Progress, step};

const WIDTH: usize = 3072;
const HEADS: usize = 24;
const DOUBLE: usize = 5;
const SINGLE: usize = 20;
/// Of the layer inside of a block, against [`WIDTH`].
const INNER: usize = 3 * WIDTH;
/// Numbers turned for each of the four axes: time, row, column and place in the text.
const AXIS: usize = 32;
const THETA: f64 = 2000.0;

type Computed<T = Tensor> = candle_core::Result<T>;

/// Shift, scale and gate.
type Knobs = [Tensor; 3];

fn knobs(x: &Tensor, set: usize) -> Computed<Knobs> {
    let part = |at| x.narrow(D::Minus1, (3 * set + at) * WIDTH, WIDTH);
    Ok([part(0)?, part(1)?, part(2)?])
}

fn norm(x: &Tensor) -> Computed {
    let x = x.broadcast_sub(&x.mean_keepdim(D::Minus1)?)?;
    let spread = (x.sqr()?.mean_keepdim(D::Minus1)? + 1e-6)?.sqrt()?;
    x.broadcast_div(&spread)
}

fn moved(x: &Tensor, shift: &Tensor, scale: &Tensor) -> Computed {
    norm(x)?
        .broadcast_mul(&(scale + 1.0)?)?
        .broadcast_add(shift)
}

/// One half opens and closes the other.
fn gated(x: &Tensor) -> Computed {
    let half = x.dim(D::Minus1)? / 2;
    x.narrow(D::Minus1, 0, half)?.silu()? * x.narrow(D::Minus1, half, half)?
}

/// Attention without a mask, for some tokens after the other.
fn look(q: &Tensor, k: &Tensor, v: &Tensor, watch: &Watch<'_, '_>) -> Result<Tensor> {
    watch.in_pieces(q.dim(2)?, q.device(), |from, count| {
        attend(&q.narrow(2, from, count)?.contiguous()?, k, v, None)
    })
}

struct Asking {
    q: RmsNorm,
    k: RmsNorm,
}

impl Asking {
    fn read(weights: &mut Weights, name: &str) -> Result<Asking> {
        Ok(Asking {
            q: RmsNorm(weights.plain(&format!("{name}.query_norm.scale"))?),
            k: RmsNorm(weights.plain(&format!("{name}.key_norm.scale"))?),
        })
    }

    fn split(&self, qkv: &Tensor) -> Computed<[Tensor; 3]> {
        let part = |at| heads(&qkv.narrow(D::Minus1, at * WIDTH, WIDTH)?, HEADS);
        Ok([
            self.q.forward(&part(0)?)?,
            self.k.forward(&part(1)?)?,
            part(2)?,
        ])
    }
}

/// What a double block does with the picture, or with the text.
struct Side {
    qkv: Matrix,
    asking: Asking,
    out: Matrix,
    up: Matrix,
    down: Matrix,
}

impl Side {
    fn read(weights: &mut Weights, name: &str) -> Result<Side> {
        Ok(Side {
            qkv: weights.linear(&format!("{name}_attn.qkv"))?,
            asking: Asking::read(weights, &format!("{name}_attn.norm"))?,
            out: weights.linear(&format!("{name}_attn.proj"))?,
            up: weights.linear(&format!("{name}_mlp.0"))?,
            down: weights.linear(&format!("{name}_mlp.2"))?,
        })
    }

    fn ask(
        &self,
        x: &Tensor,
        [shift, scale, _]: &Knobs,
        watch: &Watch<'_, '_>,
    ) -> Result<[Tensor; 3]> {
        let qkv = watch.in_pieces(x.dim(1)?, x.device(), |from, count| {
            self.qkv
                .forward(&moved(&x.narrow(1, from, count)?, shift, scale)?)
        });
        Ok(self.asking.split(&qkv?)?)
    }

    fn go_on(
        &self,
        x: &Tensor,
        seen: &Tensor,
        [first, second]: &[Knobs; 2],
        watch: &Watch<'_, '_>,
    ) -> Result<Tensor> {
        let [shift, scale, gate] = second;
        watch.in_pieces(x.dim(1)?, x.device(), |from, count| {
            let seen = self.out.forward(&seen.narrow(1, from, count)?)?;
            let x = (x.narrow(1, from, count)? + seen.broadcast_mul(&first[2])?)?;
            let y = self.up.forward(&moved(&x, shift, scale)?)?;
            &x + self.down.forward(&gated(&y)?)?.broadcast_mul(gate)?
        })
    }
}

struct Double {
    picture: Side,
    text: Side,
}

impl Double {
    fn forward(
        &self,
        picture: &Tensor,
        text: &Tensor,
        turns: &Turns,
        [for_picture, for_text]: &[[Knobs; 2]; 2],
        watch: &Watch<'_, '_>,
    ) -> Result<(Tensor, Tensor)> {
        let words = text.dim(1)?;
        let ours = self.text.ask(text, &for_text[0], watch)?;
        let theirs = self.picture.ask(picture, &for_picture[0], watch)?;
        let both = |at: usize| Tensor::cat(&[&ours[at], &theirs[at]], 2);
        let (q, k) = (turns.neighbours(&both(0)?)?, turns.neighbours(&both(1)?)?);
        let seen = look(&q, &k, &both(2)?, watch)?;
        let of_text = seen.narrow(1, 0, words)?;
        let of_picture = seen.narrow(1, words, picture.dim(1)?)?;
        let picture = self
            .picture
            .go_on(picture, &of_picture, for_picture, watch)?;
        let text = self.text.go_on(text, &of_text, for_text, watch)?;
        Ok((picture, text))
    }
}

struct Single {
    into: Matrix,
    asking: Asking,
    out: Matrix,
}

impl Single {
    fn forward(
        &self,
        x: &Tensor,
        turns: &Turns,
        [shift, scale, gate]: &Knobs,
        watch: &Watch<'_, '_>,
    ) -> Result<Tensor> {
        let (length, device) = (x.dim(1)?, x.device());
        // Half of the inner layer is gone after each piece, and that is most of the memory.
        let y = watch.in_pieces(length, device, |from, count| {
            let y = self
                .into
                .forward(&moved(&x.narrow(1, from, count)?, shift, scale)?)?;
            let inner = gated(&y.narrow(D::Minus1, 3 * WIDTH, 2 * INNER)?)?;
            Tensor::cat(&[y.narrow(D::Minus1, 0, 3 * WIDTH)?, inner], D::Minus1)
        })?;
        let [q, k, v] = self.asking.split(&y.narrow(D::Minus1, 0, 3 * WIDTH)?)?;
        let seen = look(&turns.neighbours(&q)?, &turns.neighbours(&k)?, &v, watch)?;
        let inner = y.narrow(D::Minus1, 3 * WIDTH, INNER)?;
        watch.in_pieces(length, device, |from, count| {
            let parts = [seen.narrow(1, from, count)?, inner.narrow(1, from, count)?];
            let y = self.out.forward(&Tensor::cat(&parts, D::Minus1)?)?;
            x.narrow(1, from, count)? + y.broadcast_mul(gate)?
        })
    }
}

/// Where a picture lies: its place in time, and its rows and columns of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Grid {
    pub time: usize,
    pub rows: usize,
    pub columns: usize,
}

impl Grid {
    pub fn cells(self) -> usize {
        self.rows * self.columns
    }
}

/// Time, row, column and place in the text of each token.
fn places(words: usize, grids: &[Grid]) -> Vec<Vec<u32>> {
    let number = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
    let text = (0..words).map(|at| vec![0, 0, 0, number(at)]);
    let cells = grids.iter().flat_map(|grid| {
        let place = |at| [grid.time, at / grid.columns, at % grid.columns, 0];
        (0..grid.cells()).map(move |at| place(at).map(number).to_vec())
    });
    text.chain(cells).collect()
}

/// Which steps there are to report.
pub(super) const BLOCKS: usize = DOUBLE + SINGLE;

pub(super) struct Transformer {
    picture_in: Matrix,
    text_in: Matrix,
    time_in: Matrix,
    time_out: Matrix,
    double: Vec<Double>,
    single: Vec<Single>,
    picture_knobs: Matrix,
    text_knobs: Matrix,
    single_knobs: Matrix,
    last_knobs: Matrix,
    out: Matrix,
    device: Device,
}

impl Transformer {
    pub fn load(file: &Path, device: &Device, progress: &mut Progress<'_>) -> Result<Transformer> {
        let mut weights = Weights::open(file, device)?;
        let weights = &mut weights;
        let (mut double, mut single) = (Vec::new(), Vec::new());
        for number in 0..DOUBLE {
            step(progress, part(number))?;
            let name = format!("double_blocks.{number}");
            double.push(Double {
                picture: Side::read(weights, &format!("{name}.img"))?,
                text: Side::read(weights, &format!("{name}.txt"))?,
            });
        }
        for number in 0..SINGLE {
            step(progress, part(DOUBLE + number))?;
            let name = format!("single_blocks.{number}");
            single.push(Single {
                into: weights.linear(&format!("{name}.linear1"))?,
                asking: Asking::read(weights, &format!("{name}.norm"))?,
                out: weights.linear(&format!("{name}.linear2"))?,
            });
        }
        Ok(Transformer {
            picture_in: weights.linear("img_in")?,
            text_in: weights.linear("txt_in")?,
            time_in: weights.linear("time_in.in_layer")?,
            time_out: weights.linear("time_in.out_layer")?,
            double,
            single,
            picture_knobs: weights.linear("double_stream_modulation_img.lin")?,
            text_knobs: weights.linear("double_stream_modulation_txt.lin")?,
            single_knobs: weights.linear("single_stream_modulation.lin")?,
            last_knobs: weights.linear("final_layer.adaLN_modulation.1")?,
            out: weights.linear("final_layer.linear")?,
            device: device.clone(),
        })
    }

    /// For a text of `words` tokens and pictures one after the other, the one that is made first.
    pub fn turns(&self, words: usize, grids: &[Grid]) -> Result<Turns> {
        Ok(Turns::new(
            &places(words, grids),
            AXIS,
            THETA,
            &self.device,
        )?)
    }

    /// The direction from the first `wanted` cells of `picture` (1, cells, 128) to ones with less
    /// noise; the others are only looked at. `time` goes from 1 (all noise) to 0.
    pub fn forward(
        &self,
        picture: &Tensor,
        wanted: usize,
        text: &Tensor,
        time: f64,
        turns: &Turns,
        progress: &mut Progress<'_>,
    ) -> Result<Tensor> {
        let time = self.time_in.forward(&clock(time, &self.device)?)?.silu()?;
        let time = self.time_out.forward(&time)?.silu()?;
        let two = |x: Tensor| Ok::<_, candle_core::Error>([knobs(&x, 0)?, knobs(&x, 1)?]);
        let double = [
            two(self.picture_knobs.forward(&time)?)?,
            two(self.text_knobs.forward(&time)?)?,
        ];
        let single = knobs(&self.single_knobs.forward(&time)?, 0)?;

        let watch = &Watch::new(progress);
        let mut picture = self.picture_in.forward(picture)?;
        let mut text = self.text_in.forward(text)?;
        for (number, block) in self.double.iter().enumerate() {
            watch.reached(part(number))?;
            (picture, text) = block.forward(&picture, &text, turns, &double, watch)?;
        }
        let words = text.dim(1)?;
        let mut both = Tensor::cat(&[text, picture], 1)?;
        for (number, block) in self.single.iter().enumerate() {
            watch.reached(part(DOUBLE + number))?;
            both = block.forward(&both, turns, &single, watch)?;
        }
        let picture = both.narrow(1, words, wanted)?;
        let last = self.last_knobs.forward(&time)?;
        let (shift, scale) = (last.narrow(2, 0, WIDTH)?, last.narrow(2, WIDTH, WIDTH)?);
        Ok(self.out.forward(&moved(&picture, &shift, &scale)?)?)
    }
}

#[expect(clippy::cast_precision_loss)]
fn part(done: usize) -> f32 {
    done as f32 / BLOCKS as f32
}

/// The time as waves of different length: (1, 1, 256).
#[expect(clippy::cast_possible_truncation)]
fn clock(time: f64, device: &Device) -> Computed {
    let angles = (0..128).map(|at| time * 1000.0 * 10_000_f64.powf(-f64::from(at) / 128.0));
    let angles: Vec<f64> = angles.collect();
    let waves = angles.iter().map(|angle| angle.cos() as f32);
    let waves: Vec<f32> = waves
        .chain(angles.iter().map(|angle| angle.sin() as f32))
        .collect();
    Tensor::from_vec(waves, (1, 1, 256), device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_picture_has_its_own_place_in_time() {
        let grid = |time, rows, columns| Grid {
            time,
            rows,
            columns,
        };
        let places = places(2, &[grid(0, 1, 2), grid(10, 2, 1), grid(20, 1, 1)]);
        let expected = [
            [0, 0, 0, 0],
            [0, 0, 0, 1],
            [0, 0, 0, 0],
            [0, 0, 1, 0],
            [10, 0, 0, 0],
            [10, 1, 0, 0],
            [20, 0, 0, 0],
        ];
        assert_eq!(places, expected);
    }
}
