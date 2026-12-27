//! What the words mean, for the transformer: the numbers inside of Qwen3-4B while it reads them.
//!
//! After `Qwen3Embedder` in <https://github.com/black-forest-labs/flux2> (Apache-2.0) and the Qwen3
//! model in Hugging Face's transformers (Apache-2.0).

use std::path::Path;
use std::sync::Arc;

use candle_core::quantized::QTensor;
use candle_core::quantized::tokenizer::TokenizerFromGguf;
use candle_core::{Device, Tensor};
use tokenizers::Tokenizer;

use super::layers::{Matrix, RmsNorm, Turns, Weights, attend, heads};
use crate::error::{GenerateError, Result};
use crate::{Progress, step};

/// The transformer was trained with this many tokens, whatever the length of the text.
pub(super) const TOKENS: usize = 512;
/// The numbers are taken after these layers; the ones behind the last are not read from the file.
const TAKEN: [usize; 3] = [9, 18, 27];
const HEADS: usize = 32;
const SHARED_HEADS: usize = 8;
const HEAD: usize = 128;
const THETA: f64 = 1_000_000.0;
const BEFORE: &str = "<|im_start|>user\n";
const AFTER: &str = "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n";
const EMPTY: &str = "<|endoftext|>";

struct Layer {
    before: RmsNorm,
    q: Matrix,
    k: Matrix,
    v: Matrix,
    q_norm: RmsNorm,
    k_norm: RmsNorm,
    out: Matrix,
    between: RmsNorm,
    gate: Matrix,
    up: Matrix,
    down: Matrix,
}

impl Layer {
    fn read(weights: &mut Weights, number: usize) -> Result<Layer> {
        let name = |part: &str| format!("blk.{number}.{part}");
        let norm = |weights: &mut Weights, part: &str| {
            weights.plain(&name(&format!("{part}.weight"))).map(RmsNorm)
        };
        Ok(Layer {
            before: norm(weights, "attn_norm")?,
            q: weights.linear(&name("attn_q"))?,
            k: weights.linear(&name("attn_k"))?,
            v: weights.linear(&name("attn_v"))?,
            q_norm: norm(weights, "attn_q_norm")?,
            k_norm: norm(weights, "attn_k_norm")?,
            out: weights.linear(&name("attn_output"))?,
            between: norm(weights, "ffn_norm")?,
            gate: weights.linear(&name("ffn_gate"))?,
            up: weights.linear(&name("ffn_up"))?,
            down: weights.linear(&name("ffn_down"))?,
        })
    }

    fn forward(&self, x: &Tensor, turns: &Turns, mask: &Tensor) -> candle_core::Result<Tensor> {
        let y = self.before.forward(x)?;
        let q = self.q_norm.forward(&heads(&self.q.forward(&y)?, HEADS)?)?;
        let k = self
            .k_norm
            .forward(&heads(&self.k.forward(&y)?, SHARED_HEADS)?)?;
        let v = heads(&self.v.forward(&y)?, SHARED_HEADS)?;
        let seen = attend(&turns.halves(&q)?, &turns.halves(&k)?, &v, Some(mask))?;
        let x = (x + self.out.forward(&seen)?)?;
        let y = self.between.forward(&x)?;
        let y = (self.gate.forward(&y)?.silu()? * self.up.forward(&y)?)?;
        x + self.down.forward(&y)?
    }
}

pub(super) struct Encoder {
    words: Arc<QTensor>,
    tokenizer: Tokenizer,
    layers: Vec<Layer>,
    device: Device,
}

impl Encoder {
    /// `progress` gets 0 to 1.
    pub fn load(file: &Path, device: &Device, progress: &mut Progress<'_>) -> Result<Encoder> {
        let mut weights = Weights::open(file, device)?;
        let tokenizer = Tokenizer::from_gguf(&weights.content);
        let tokenizer = tokenizer.map_err(|error| GenerateError::model(file, error))?;
        let mut layers = Vec::new();
        for number in 0..TAKEN[TAKEN.len() - 1] {
            step(progress, part(number, TAKEN[TAKEN.len() - 1]))?;
            layers.push(Layer::read(&mut weights, number)?);
        }
        Ok(Encoder {
            words: weights.packed("token_embd.weight")?,
            tokenizer,
            layers,
            device: device.clone(),
        })
    }

    /// The tokens, filled up with empty ones, and how many are not.
    fn tokens(&self, text: &str) -> Result<(Vec<u32>, usize)> {
        let text = format!("{BEFORE}{text}{AFTER}");
        let found = self.tokenizer.encode(text, false);
        let found = found.map_err(|error| GenerateError::Request(error.to_string()))?;
        let mut tokens = found.get_ids().to_vec();
        let count = tokens.len();
        if count > TOKENS {
            return Err(GenerateError::Request(
                "the description is too long for this model; use at most about 300 words"
                    .to_owned(),
            ));
        }
        let empty = self.tokenizer.token_to_id(EMPTY).unwrap_or_default();
        tokens.resize(TOKENS, empty);
        Ok((tokens, count))
    }

    /// (1, 512, 7680).
    pub fn read(&self, text: &str, progress: &mut Progress<'_>) -> Result<Tensor> {
        let (tokens, count) = self.tokens(text)?;
        let mask = mask(count, &self.device)?;
        let places: Vec<_> = (0..).take(TOKENS).map(|place| vec![place]).collect();
        let turns = Turns::new(&places, HEAD, THETA, &self.device)?;
        let tokens = Tensor::new(tokens, &self.device)?;
        let mut x = self.words.embedding(&tokens)?.unsqueeze(0)?;
        let mut taken = Vec::new();
        for (number, layer) in self.layers.iter().enumerate() {
            step(progress, part(number, self.layers.len()))?;
            x = layer.forward(&x, &turns, &mask)?;
            if TAKEN.contains(&(number + 1)) {
                taken.push(x.clone());
                self.device.synchronize()?;
            }
        }
        Ok(Tensor::cat(&taken, 2)?)
    }
}

#[expect(clippy::cast_precision_loss)]
fn part(done: usize, of: usize) -> f32 {
    done as f32 / of as f32
}

/// A token sees itself and what stands before it, and nobody sees the empty ones.
fn mask(count: usize, device: &Device) -> candle_core::Result<Tensor> {
    let cell = |at: usize| {
        let (row, column) = (at / TOKENS, at % TOKENS);
        // The first token is always seen, so that no row is without any.
        match column <= row && column < count {
            true => 0.0,
            false => f32::NEG_INFINITY,
        }
    };
    let cells: Vec<f32> = (0..TOKENS * TOKENS).map(cell).collect();
    Tensor::from_vec(cells, (1, 1, TOKENS, TOKENS), device)
}
