//! Kokoro-82M by hexgrad: from phonemes and a voice to sound.
//!
//! After <https://github.com/hexgrad/kokoro> (Apache-2.0), which goes back to StyleTTS 2 (MIT), and
//! ALBERT in Hugging Face's transformers (Apache-2.0).

use std::path::Path;

use candle_core::{D, Device, Tensor};

use super::layers::{Block, Computed, Conv, Linear, Lstm, STYLE, Styled, Weights, leaky, norm};
use super::sound::Generator;
use crate::error::{GenerateError, Result};
use crate::{Progress, step};

const LAYERS: usize = 12;
const HEADS: usize = 12;
/// Frames one phoneme can last, 40 in a second.
const MOST_FRAMES: f32 = 50.0;

/// A layer norm that learned a scale and a shift, over the last dimension.
struct Norm {
    scale: Tensor,
    shift: Tensor,
    least: f64,
}

impl Norm {
    fn forward(&self, x: &Tensor) -> Computed {
        norm(x, self.least)?
            .broadcast_mul(&self.scale)?
            .broadcast_add(&self.shift)
    }
}

/// Reads the whole text at once. One layer, used twelve times.
struct Reader {
    symbols: Tensor,
    places: Tensor,
    kind: Tensor,
    norms: [Norm; 3],
    into: Linear,
    qkv: [Linear; 3],
    out: Linear,
    up: Linear,
    down: Linear,
}

impl Reader {
    fn read(weights: &Weights) -> Computed<Reader> {
        let layer = "bert.encoder.albert_layer_groups.0.albert_layers.0";
        let norm = |name: String| {
            Ok::<_, candle_core::Error>(Norm {
                scale: weights.get(&format!("{name}.weight"))?,
                shift: weights.get(&format!("{name}.bias"))?,
                least: 1e-12,
            })
        };
        let linear = |name: &str| weights.linear(&format!("{layer}.{name}"));
        let words = |name: &str| weights.get(&format!("bert.embeddings.{name}_embeddings.weight"));
        Ok(Reader {
            symbols: words("word")?,
            places: words("position")?,
            kind: words("token_type")?.narrow(0, 0, 1)?,
            norms: [
                norm("bert.embeddings.LayerNorm".to_owned())?,
                norm(format!("{layer}.attention.LayerNorm"))?,
                norm(format!("{layer}.full_layer_layer_norm"))?,
            ],
            into: weights.linear("bert.encoder.embedding_hidden_mapping_in")?,
            qkv: [
                linear("attention.query")?,
                linear("attention.key")?,
                linear("attention.value")?,
            ],
            out: linear("attention.dense")?,
            up: linear("ffn")?,
            down: linear("ffn_output")?,
        })
    }

    /// (1, length, 768).
    fn forward(&self, symbols: &Tensor) -> Computed {
        let length = symbols.dim(0)?;
        let x = self.symbols.index_select(symbols, 0)?;
        let x = (x + self.places.narrow(0, 0, length)?)?.broadcast_add(&self.kind)?;
        let mut x = self
            .into
            .forward(&self.norms[0].forward(&x.unsqueeze(0)?)?)?;
        for _ in 0..LAYERS {
            let y = self.norms[1].forward(&(&x + self.look(&x)?)?)?;
            let up = self.up.forward(&y)?.gelu()?;
            x = self.norms[2].forward(&(self.down.forward(&up)? + y)?)?;
        }
        Ok(x)
    }

    fn look(&self, x: &Tensor) -> Computed {
        let (_, length, size) = x.dims3()?;
        let heads = |linear: &Linear| {
            let y = linear.forward(x)?.reshape((length, HEADS, size / HEADS))?;
            y.transpose(0, 1)?.contiguous()
        };
        let [q, k, v] = &self.qkv;
        #[expect(clippy::cast_precision_loss)]
        let scale = ((size / HEADS) as f64).sqrt();
        let table = (heads(q)?.matmul(&heads(k)?.transpose(1, 2)?.contiguous()?)? / scale)?;
        let seen = candle_nn::ops::softmax_last_dim(&table)?.matmul(&heads(v)?)?;
        let seen = seen.transpose(0, 1)?.contiguous()?;
        self.out.forward(&seen.reshape((1, length, size))?)
    }
}

/// How long, how high and how loud.
struct Speech {
    listen: Vec<(Lstm, Styled)>,
    lengths: Lstm,
    length: Linear,
    shared: Lstm,
    pitch: (Vec<Block>, Conv),
    loudness: (Vec<Block>, Conv),
}

impl Speech {
    fn read(weights: &Weights) -> Computed<Speech> {
        let part = |number: usize| format!("predictor.text_encoder.lstms.{number}");
        let listen = (0..3).map(|number| {
            let lstm = weights.lstm(&part(2 * number))?;
            Ok((lstm, weights.styled(&part(2 * number + 1))?))
        });
        let curve = |name: &str| {
            let blocks = (0..3).map(|number| {
                let name = format!("predictor.{name}.{number}");
                Block::read(weights, &name, number == 1, number == 1)
            });
            let out = weights.conv(&format!("predictor.{name}_proj"), 1, 0, 1)?;
            Ok::<_, candle_core::Error>((blocks.collect::<Computed<_>>()?, out))
        };
        Ok(Speech {
            listen: listen.collect::<Computed<_>>()?,
            lengths: weights.lstm("predictor.lstm")?,
            length: weights.linear("predictor.duration_proj.linear_layer")?,
            shared: weights.lstm("predictor.shared")?,
            pitch: curve("F0")?,
            loudness: curve("N")?,
        })
    }

    /// (1, length, 640), the voice beside each phoneme.
    fn listen(&self, x: &Tensor, voice: &Tensor) -> Computed {
        let beside = voice.unsqueeze(1)?.broadcast_as((1, x.dim(1)?, STYLE))?;
        let mut x = Tensor::cat(&[x, &beside], 2)?;
        for (lstm, styled) in &self.listen {
            x = styled.across(&lstm.forward(&x)?, voice)?;
            x = Tensor::cat(&[&x, &beside], 2)?;
        }
        x.contiguous()
    }

    /// For each frame, the phoneme it belongs to.
    fn frames(&self, x: &Tensor, speed: f32) -> Computed<Tensor> {
        let chances = self.length.forward(&self.lengths.forward(x)?)?;
        let lengths = candle_nn::ops::sigmoid(&chances)?.sum(D::Minus1)?;
        let lengths = lengths.squeeze(0)?.to_vec1::<f32>()?;
        let frames = (0_u32..).zip(lengths).flat_map(|(number, length)| {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = (length / speed).round().clamp(1.0, 2.0 * MOST_FRAMES) as usize;
            std::iter::repeat_n(number, count)
        });
        let frames: Vec<u32> = frames.collect();
        Tensor::new(frames, &Device::Cpu)
    }

    /// Pitch and loudness, two values for each frame.
    fn curves(&self, x: &Tensor, voice: &Tensor) -> Computed<[Tensor; 2]> {
        let x = self.shared.forward(x)?.transpose(1, 2)?.contiguous()?;
        let curve = |(blocks, out): &(Vec<Block>, Conv)| {
            let mut y = x.clone();
            for block in blocks {
                y = block.forward(&y, voice)?;
            }
            out.forward(&y)
        };
        Ok([curve(&self.pitch)?, curve(&self.loudness)?])
    }
}

/// How each phoneme sounds.
struct Sounds {
    symbols: Tensor,
    layers: Vec<(Conv, Norm)>,
    lstm: Lstm,
}

impl Sounds {
    fn read(weights: &Weights) -> Computed<Sounds> {
        let layers = (0..3).map(|number| {
            let name = format!("text_encoder.cnn.{number}");
            let learned = Norm {
                scale: weights.get(&format!("{name}.1.gamma"))?,
                shift: weights.get(&format!("{name}.1.beta"))?,
                least: 1e-5,
            };
            Ok((weights.conv(&format!("{name}.0"), 1, 2, 1)?, learned))
        });
        Ok(Sounds {
            symbols: weights.get("text_encoder.embedding.weight")?,
            layers: layers.collect::<Computed<_>>()?,
            lstm: weights.lstm("text_encoder.lstm")?,
        })
    }

    /// (1, length, 512).
    fn forward(&self, symbols: &Tensor) -> Computed {
        let mut x = self.symbols.index_select(symbols, 0)?.unsqueeze(0)?;
        for (filter, learned) in &self.layers {
            let y = filter.forward(&x.transpose(1, 2)?.contiguous()?)?;
            x = leaky(&learned.forward(&y.transpose(1, 2)?.contiguous()?)?, 0.2)?;
        }
        self.lstm.forward(&x)
    }
}

/// Puts sound, pitch and loudness together.
struct Mixer {
    first: Block,
    rest: Vec<Block>,
    pitch: Conv,
    loudness: Conv,
    sounds: Conv,
}

impl Mixer {
    fn read(weights: &Weights) -> Computed<Mixer> {
        let block = |number: usize| {
            Block::read(
                weights,
                &format!("decoder.decode.{number}"),
                number == 3,
                true,
            )
        };
        Ok(Mixer {
            first: Block::read(weights, "decoder.encode", false, true)?,
            rest: (0..4).map(block).collect::<Computed<_>>()?,
            pitch: weights.conv("decoder.F0_conv", 2, 1, 1)?,
            loudness: weights.conv("decoder.N_conv", 2, 1, 1)?,
            sounds: weights.conv("decoder.asr_res.0", 1, 0, 1)?,
        })
    }

    fn forward(
        &self,
        sounds: &Tensor,
        [pitch, loudness]: &[Tensor; 2],
        voice: &Tensor,
    ) -> Computed {
        let (pitch, loudness) = (self.pitch.forward(pitch)?, self.loudness.forward(loudness)?);
        let x = Tensor::cat(&[sounds, &pitch, &loudness], 1)?;
        let mut x = self.first.forward(&x, voice)?;
        let sounds = self.sounds.forward(sounds)?;
        for block in &self.rest {
            let y = Tensor::cat(&[&x, &sounds, &pitch, &loudness], 1)?;
            x = block.forward(&y, voice)?;
        }
        Ok(x)
    }
}

pub(super) struct Kokoro {
    reader: Reader,
    into: Linear,
    speech: Speech,
    sounds: Sounds,
    mixer: Mixer,
    generator: Generator,
}

impl Kokoro {
    pub fn load(file: &Path) -> Result<Kokoro> {
        let weights = Weights::open(file)?;
        Kokoro::read(&weights).map_err(|error| GenerateError::model(file, error))
    }

    fn read(weights: &Weights) -> Computed<Kokoro> {
        Ok(Kokoro {
            reader: Reader::read(weights)?,
            into: weights.linear("bert_encoder")?,
            speech: Speech::read(weights)?,
            sounds: Sounds::read(weights)?,
            mixer: Mixer::read(weights)?,
            generator: Generator::read(weights)?,
        })
    }

    /// `voice` has 256 numbers: how it sounds, then how it speaks.
    pub fn say(
        &self,
        symbols: Vec<u32>,
        voice: &[f32],
        speed: f32,
        progress: &mut Progress<'_>,
    ) -> Result<Vec<f32>> {
        let half = |half: &[f32]| Tensor::from_slice(half, (1, STYLE), &Device::Cpu);
        let (tone, manner) = (half(&voice[..STYLE])?, half(&voice[STYLE..])?);
        let symbols = Tensor::new(symbols, &Device::Cpu)?;
        let read = self.into.forward(&self.reader.forward(&symbols)?)?;
        step(progress, 0.2)?;
        let listened = self.speech.listen(&read, &manner)?;
        let frames = self.speech.frames(&listened, speed)?;
        let curves = self
            .speech
            .curves(&listened.index_select(&frames, 1)?, &manner)?;
        step(progress, 0.3)?;
        let sounds = self.sounds.forward(&symbols)?.index_select(&frames, 1)?;
        let sounds = sounds.transpose(1, 2)?.contiguous()?;
        let mixed = self.mixer.forward(&sounds, &curves, &tone)?;
        step(progress, 0.5)?;
        let pitch = curves[0].flatten_all()?.to_vec1::<f32>()?;
        let sound = self.generator.forward(&mixed, &pitch, &tone, progress)?;
        Ok(sound)
    }
}
