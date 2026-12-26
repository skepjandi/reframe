//! What the speech model is made of.

use std::collections::HashMap;
use std::path::Path;

use candle_core::pickle::PthTensors;
use candle_core::{D, DType, Device, Tensor};

use crate::error::{GenerateError, Result};

pub(super) type Computed<T = Tensor> = candle_core::Result<T>;

/// The parts a file of the model holds, each with tensors of its own.
const PARTS: [&str; 5] = [
    "bert",
    "bert_encoder",
    "predictor",
    "decoder",
    "text_encoder",
];
/// Length of one half of the voice.
pub(super) const STYLE: usize = 128;

/// Every tensor as `part.name`.
pub(super) struct Weights(HashMap<String, Tensor>);

impl Weights {
    /// candle reads only tensors out of the file. A pickle is a program, and none of it is run.
    pub fn open(file: &Path) -> Result<Weights> {
        let bad = |error: candle_core::Error| GenerateError::model(file, error);
        let mut all = HashMap::new();
        for part in PARTS {
            let tensors = PthTensors::new(file, Some(part)).map_err(bad)?;
            for name in tensors.tensor_infos().keys() {
                if let Some(tensor) = tensors.get(name).map_err(bad)? {
                    let name = name.strip_prefix("module.").unwrap_or(name);
                    all.insert(format!("{part}.{name}"), tensor);
                }
            }
        }
        Ok(Weights(all))
    }

    pub fn get(&self, name: &str) -> Computed {
        let tensor = self.0.get(name);
        let tensor = tensor.ok_or_else(|| candle_core::Error::CannotFindTensor {
            path: name.to_owned(),
        })?;
        tensor.to_dtype(DType::F32)?.contiguous()
    }

    /// Some filters are kept as a direction and a length.
    fn filter(&self, name: &str) -> Computed {
        let (length, direction) = (format!("{name}.weight_g"), format!("{name}.weight_v"));
        if !self.0.contains_key(&length) {
            return self.get(&format!("{name}.weight"));
        }
        let direction = self.get(&direction)?;
        let size = direction.sqr()?.sum_keepdim((1, 2))?.sqrt()?;
        direction.broadcast_mul(&self.get(&length)?.broadcast_div(&size)?)
    }

    pub fn linear(&self, name: &str) -> Computed<Linear> {
        Ok(Linear {
            weight: self.get(&format!("{name}.weight"))?.t()?.contiguous()?,
            offset: self.get(&format!("{name}.bias"))?,
        })
    }

    pub fn conv(
        &self,
        name: &str,
        stride: usize,
        padding: usize,
        dilation: usize,
    ) -> Computed<Conv> {
        let offset = format!("{name}.bias");
        let known = self.0.contains_key(&offset);
        let offset = known.then(|| self.get(&offset)?.reshape((1, (), 1)));
        Ok(Conv {
            weight: self.filter(name)?,
            offset: offset.transpose()?,
            stride,
            padding,
            dilation,
        })
    }

    pub fn lstm(&self, name: &str) -> Computed<Lstm> {
        let side = |end: &str| {
            let get = |part: &str| self.get(&format!("{name}.{part}_l0{end}"));
            Ok::<_, candle_core::Error>(Side {
                input: get("weight_ih")?.t()?.contiguous()?,
                state: get("weight_hh")?.to_vec2()?,
                // PyTorch adds two offsets that mean the same.
                offset: (get("bias_ih")? + get("bias_hh")?)?,
            })
        };
        Ok(Lstm {
            forward: side("")?,
            backward: side("_reverse")?,
        })
    }

    pub fn styled(&self, name: &str) -> Computed<Styled> {
        self.linear(&format!("{name}.fc")).map(Styled)
    }
}

pub(super) struct Linear {
    weight: Tensor,
    offset: Tensor,
}

impl Linear {
    /// (1, length, size).
    pub fn forward(&self, x: &Tensor) -> Computed {
        x.broadcast_matmul(&self.weight)?
            .broadcast_add(&self.offset)
    }
}

pub(super) struct Conv {
    weight: Tensor,
    offset: Option<Tensor>,
    stride: usize,
    padding: usize,
    dilation: usize,
}

impl Conv {
    fn moved(&self, x: Tensor) -> Computed {
        match &self.offset {
            Some(offset) => x.broadcast_add(offset),
            None => Ok(x),
        }
    }

    /// (1, size, length).
    pub fn forward(&self, x: &Tensor) -> Computed {
        let y = x.conv1d(&self.weight, self.padding, self.stride, self.dilation, 1)?;
        self.moved(y)
    }

    /// Makes it longer by the stride.
    pub fn longer(&self, x: &Tensor) -> Computed {
        let y = x.conv_transpose1d(&self.weight, self.padding, 0, self.stride, 1, 1)?;
        self.moved(y)
    }

    /// Twice as long, each row by itself, with a filter of three.
    pub fn twice(&self, x: &Tensor) -> Computed {
        let weight = |at| self.weight.narrow(2, at, 1)?.reshape((1, (), 1));
        let length = x.dim(2)?;
        let next = x.narrow(2, 1, length - 1)?.pad_with_zeros(2, 0, 1)?;
        let even = x.broadcast_mul(&weight(1)?)?;
        let odd = (x.broadcast_mul(&weight(2)?)? + next.broadcast_mul(&weight(0)?)?)?;
        self.moved(Tensor::stack(&[even, odd], 3)?.flatten_from(2)?)
    }
}

/// One direction of an [`Lstm`]: what it lets through, forgets, takes in and gives out.
struct Side {
    input: Tensor,
    state: Vec<Vec<f32>>,
    offset: Tensor,
}

impl Side {
    /// One row for each row of `x` (length, size). Plain numbers: each step needs the one before,
    /// and a tensor for each would cost more than the arithmetic.
    fn run(&self, x: &Tensor, reversed: bool) -> Computed<Vec<Vec<f32>>> {
        let given = x.matmul(&self.input)?.broadcast_add(&self.offset)?;
        let mut given = given.to_vec2::<f32>()?;
        let size = self.state.len() / 4;
        let (mut state, mut memory) = (vec![0.0_f32; size], vec![0.0_f32; size]);
        let mut rows = vec![Vec::new(); given.len()];
        let order: Vec<usize> = match reversed {
            true => (0..given.len()).rev().collect(),
            false => (0..given.len()).collect(),
        };
        let open = |x: f32| 1.0 / (1.0 + (-x).exp());
        for at in order {
            let gates = &mut given[at];
            for (gate, weights) in gates.iter_mut().zip(&self.state) {
                *gate += dot(weights, &state);
            }
            for cell in 0..size {
                let taken = open(gates[cell]) * gates[2 * size + cell].tanh();
                memory[cell] = open(gates[size + cell]) * memory[cell] + taken;
                state[cell] = open(gates[3 * size + cell]) * memory[cell].tanh();
            }
            rows[at].clone_from(&state);
        }
        Ok(rows)
    }
}

/// In lanes, which the compiler turns into vector instructions.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 8;
    let mut sums = [0.0_f32; LANES];
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<LANES>(), b.as_chunks::<LANES>());
    for (a, b) in a.iter().zip(b) {
        for lane in 0..LANES {
            sums[lane] += a[lane] * b[lane];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

/// Remembers what came before, and in a second pass what comes after.
pub(super) struct Lstm {
    forward: Side,
    backward: Side,
}

impl Lstm {
    /// (1, length, size).
    pub fn forward(&self, x: &Tensor) -> Computed {
        let x = x.squeeze(0)?.contiguous()?;
        let (there, back) = (self.forward.run(&x, false)?, self.backward.run(&x, true)?);
        let length = there.len();
        let rows = there.into_iter().zip(back);
        let all: Vec<f32> = rows.flat_map(|(a, b)| [a, b].concat()).collect();
        Tensor::from_vec(all, (1, length, ()), &Device::Cpu)
    }
}

/// Subtracts the mean and divides by the spread of the last dimension.
pub(super) fn norm(x: &Tensor, least: f64) -> Computed {
    let x = x.broadcast_sub(&x.mean_keepdim(D::Minus1)?)?;
    let spread = (x.sqr()?.mean_keepdim(D::Minus1)? + least)?.sqrt()?;
    x.broadcast_div(&spread)
}

/// Scales and shifts the rows by what the voice says.
pub(super) struct Styled(Linear);

impl Styled {
    /// (1, size, length), normed along the length.
    pub fn along(&self, x: &Tensor, voice: &Tensor) -> Computed {
        let (scale, shift) = self.knobs(voice)?;
        let (scale, shift) = (scale.unsqueeze(2)?, shift.unsqueeze(2)?);
        norm(x, 1e-5)?
            .broadcast_mul(&(scale + 1.0)?)?
            .broadcast_add(&shift)
    }

    /// (1, length, size), normed across the size.
    pub fn across(&self, x: &Tensor, voice: &Tensor) -> Computed {
        let (scale, shift) = self.knobs(voice)?;
        let (scale, shift) = (scale.unsqueeze(1)?, shift.unsqueeze(1)?);
        norm(x, 1e-5)?
            .broadcast_mul(&(scale + 1.0)?)?
            .broadcast_add(&shift)
    }

    fn knobs(&self, voice: &Tensor) -> Computed<(Tensor, Tensor)> {
        let both = self.0.forward(voice)?;
        let size = both.dim(1)? / 2;
        Ok((both.narrow(1, 0, size)?, both.narrow(1, size, size)?))
    }
}

pub(super) fn leaky(x: &Tensor, slope: f64) -> Computed {
    candle_nn::ops::leaky_relu(x, slope)
}

/// Two filters around the voice, and a way past them.
pub(super) struct Block {
    norms: [Styled; 2],
    filters: [Conv; 2],
    /// For one that makes it twice as long.
    twice: Option<Conv>,
    across: Option<Conv>,
}

impl Block {
    pub fn read(weights: &Weights, name: &str, twice: bool, resized: bool) -> Computed<Block> {
        let conv = |part: &str| weights.conv(&format!("{name}.{part}"), 1, 1, 1);
        Ok(Block {
            norms: [
                weights.styled(&format!("{name}.norm1"))?,
                weights.styled(&format!("{name}.norm2"))?,
            ],
            filters: [conv("conv1")?, conv("conv2")?],
            twice: twice.then(|| conv("pool")).transpose()?,
            across: resized
                .then(|| weights.conv(&format!("{name}.conv1x1"), 1, 0, 1))
                .transpose()?,
        })
    }

    pub fn forward(&self, x: &Tensor, voice: &Tensor) -> Computed {
        let mut y = leaky(&self.norms[0].along(x, voice)?, 0.2)?;
        let mut past = x.clone();
        if let Some(twice) = &self.twice {
            y = twice.twice(&y)?;
            past = Tensor::stack(&[&past, &past], 3)?.flatten_from(2)?;
        }
        y = self.filters[0].forward(&y)?;
        y = self.filters[1].forward(&leaky(&self.norms[1].along(&y, voice)?, 0.2)?)?;
        if let Some(across) = &self.across {
            past = across.forward(&past)?;
        }
        (y + past)? / std::f64::consts::SQRT_2
    }
}
