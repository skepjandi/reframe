//! The last part of the speech model: from what is to be heard to the samples.
//!
//! After `istftnet.py` in <https://github.com/hexgrad/kokoro> (Apache-2.0).

use std::f64::consts::TAU;

use candle_core::{Device, Tensor};

use super::RATE;
use super::layers::{Computed, Conv, Linear, Styled, Weights, leaky};
use crate::error::Result;
use crate::noise::Noise;
use crate::{Progress, step};

/// Samples in a window of the spectrum, and between two.
const WINDOW: usize = 20;
const HOP: usize = 5;
/// [`WINDOW`] to divide by.
const SIZE: f64 = 20.0;
const BINS: usize = WINDOW / 2 + 1;
/// Samples for each value of the pitch.
const SAMPLES: usize = 10 * 6 * HOP;
const TONES: usize = 9;
const DILATIONS: [usize; 3] = [1, 3, 5];

/// Three pairs of filters with waves between them.
struct Waves {
    parts: Vec<([Styled; 2], [Conv; 2], [Tensor; 2])>,
}

impl Waves {
    fn read(weights: &Weights, name: &str, size: usize) -> Computed<Waves> {
        let part = |(number, dilation): (usize, usize)| {
            let styled = |set: usize| weights.styled(&format!("{name}.adain{set}.{number}"));
            let conv = |set: usize, dilation: usize| {
                let padding = (size - 1) * dilation / 2;
                weights.conv(&format!("{name}.convs{set}.{number}"), 1, padding, dilation)
            };
            let alpha = |set: usize| weights.get(&format!("{name}.alpha{set}.{number}"));
            Ok((
                [styled(1)?, styled(2)?],
                [conv(1, dilation)?, conv(2, 1)?],
                [alpha(1)?, alpha(2)?],
            ))
        };
        let parts = DILATIONS.into_iter().enumerate().map(part);
        Ok(Waves {
            parts: parts.collect::<Computed<_>>()?,
        })
    }

    fn forward(&self, x: &Tensor, voice: &Tensor) -> Computed {
        let mut x = x.clone();
        for (styled, filters, alphas) in &self.parts {
            let mut y = x.clone();
            for ((styled, filter), alpha) in styled.iter().zip(filters).zip(alphas) {
                y = styled.along(&y, voice)?;
                let wave = y.broadcast_mul(alpha)?.sin()?.sqr()?;
                y = filter.forward(&(y + wave.broadcast_div(alpha)?)?)?;
            }
            x = (x + y)?;
        }
        Ok(x)
    }
}

struct Level {
    longer: Conv,
    tones: Conv,
    tone_waves: Waves,
    waves: Vec<Waves>,
}

pub(super) struct Generator {
    mix: Linear,
    levels: Vec<Level>,
    out: Conv,
}

impl Generator {
    pub fn read(weights: &Weights) -> Computed<Generator> {
        let name = |part: &str| format!("decoder.generator.{part}");
        let level = |number: usize| {
            let ((stride, padding), tones, tone_size) = match number {
                0 => ((10, 5), (6, 3), 7),
                _ => ((6, 3), (1, 0), 11),
            };
            let waves = [3, 7, 11].into_iter().enumerate();
            let waves = waves.map(|(at, size)| {
                Waves::read(
                    weights,
                    &name(&format!("resblocks.{}", 3 * number + at)),
                    size,
                )
            });
            let tones_name = name(&format!("noise_convs.{number}"));
            Ok(Level {
                longer: weights.conv(&name(&format!("ups.{number}")), stride, padding, 1)?,
                tones: weights.conv(&tones_name, tones.0, tones.1, 1)?,
                tone_waves: Waves::read(weights, &name(&format!("noise_res.{number}")), tone_size)?,
                waves: waves.collect::<Computed<_>>()?,
            })
        };
        Ok(Generator {
            mix: weights.linear(&name("m_source.l_linear"))?,
            levels: (0..2).map(level).collect::<Computed<_>>()?,
            out: weights.conv(&name("conv_post"), 1, 3, 1)?,
        })
    }

    /// `x` (1, 512, length) with one value of `pitch` for each place.
    pub fn forward(
        &self,
        x: &Tensor,
        pitch: &[f32],
        voice: &Tensor,
        progress: &mut Progress<'_>,
    ) -> Result<Vec<f32>> {
        let tones = tones(pitch);
        let tones = Tensor::from_vec(tones, (1, pitch.len() * SAMPLES, TONES), &Device::Cpu)?;
        let tones = self.mix.forward(&tones)?.tanh()?.flatten_all()?;
        let tones = spectrum(&tones.to_vec1::<f32>()?);
        let tones = Tensor::from_vec(tones, (1, 2 * BINS, ()), &Device::Cpu)?;
        let mut x = x.clone();
        for (number, level) in self.levels.iter().enumerate() {
            let heard = level
                .tone_waves
                .forward(&level.tones.forward(&tones)?, voice)?;
            x = level.longer.longer(&leaky(&x, 0.1)?)?;
            if number == 1 {
                // The spectrum has one place more.
                x = Tensor::cat(&[&x.narrow(2, 1, 1)?, &x], 2)?;
            }
            x = (x + heard)?;
            let mut sum = x.zeros_like()?;
            for waves in &level.waves {
                sum = (sum + waves.forward(&x, voice)?)?;
            }
            x = (sum / 3.0)?;
            step(progress, if number == 0 { 0.65 } else { 0.95 })?;
        }
        let x = self.out.forward(&leaky(&x, 0.01)?)?.squeeze(0)?;
        let loud = x.narrow(0, 0, BINS)?.exp()?.to_vec2::<f32>()?;
        let turn = x.narrow(0, BINS, BINS)?.sin()?.to_vec2::<f32>()?;
        Ok(samples(&loud, &turn))
    }
}

/// The voice's tone and its overtones, with breath: [`TONES`] numbers for each sample. Without a
/// pitch there is only breath.
#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn tones(pitch: &[f32]) -> Vec<f32> {
    let count = pitch.len() * SAMPLES;
    let mut all = Noise::new(0x006b_6f6b_6f72_6f00).normal(count * TONES);
    for tone in 0..TONES {
        let mut turns = 0.0;
        let turns: Vec<f64> = pitch
            .iter()
            .map(|pitch| {
                let speed = f64::from(*pitch) * (tone + 1) as f64 / f64::from(RATE);
                turns += speed.rem_euclid(1.0) * SAMPLES as f64;
                turns
            })
            .collect();
        for at in 0..count {
            let place = ((at as f64 + 0.5) / SAMPLES as f64 - 0.5).max(0.0);
            let (before, part) = (place.floor() as usize, place.fract());
            let next = turns[(before + 1).min(turns.len() - 1)];
            let turn = turns[before] + (next - turns[before]) * part;
            let value = &mut all[at * TONES + tone];
            *value = match pitch[at / SAMPLES] > 10.0 {
                true => (0.1 * (TAU * turn).sin()) as f32 + *value * 0.003,
                false => *value * 0.1 / 3.0,
            };
        }
    }
    all
}

/// A window that rises and falls.
#[expect(clippy::cast_precision_loss)]
fn window(at: usize) -> f64 {
    0.5 - 0.5 * (TAU * at as f64 / WINDOW as f64).cos()
}

/// Cosine and sine of a sample in a window for a bin.
#[expect(clippy::cast_precision_loss)]
fn wave(bin: usize, at: usize) -> (f64, f64) {
    let (sin, cos) = (TAU * (bin * at % WINDOW) as f64 / WINDOW as f64).sin_cos();
    (cos, sin)
}

/// How loud each bin is at each place, then its angle.
#[expect(clippy::cast_possible_truncation)]
fn spectrum(sound: &[f32]) -> Vec<f32> {
    let places = sound.len() / HOP + 1;
    let (half, last) = (WINDOW / 2, sound.len() - 1);
    // The ends are mirrored.
    let sample = |at: usize| match at.checked_sub(half) {
        None => sound[half - at],
        Some(at) if at > last => sound[2 * last - at],
        Some(at) => sound[at],
    };
    let mut all = vec![0.0; 2 * BINS * places];
    for place in 0..places {
        for bin in 0..BINS {
            let (mut real, mut other) = (0.0, 0.0);
            for at in 0..WINDOW {
                let value = window(at) * f64::from(sample(place * HOP + at));
                let (cos, sin) = wave(bin, at);
                real += value * cos;
                other -= value * sin;
            }
            all[bin * places + place] = real.hypot(other) as f32;
            all[(BINS + bin) * places + place] = other.atan2(real) as f32;
        }
    }
    all
}

/// The way back: windows laid over each other.
#[expect(clippy::cast_possible_truncation)]
fn samples(loud: &[Vec<f32>], turn: &[Vec<f32>]) -> Vec<f32> {
    let places = loud[0].len();
    let length = (places - 1) * HOP + WINDOW;
    let (mut sound, mut weight) = (vec![0.0_f64; length], vec![0.0_f64; length]);
    for place in 0..places {
        for at in 0..WINDOW {
            let mut value = 0.0;
            for bin in 0..BINS {
                let (size, angle) = (f64::from(loud[bin][place]), f64::from(turn[bin][place]));
                let (cos, sin) = wave(bin, at);
                let part = size * (angle.cos() * cos - angle.sin() * sin);
                // Those between the ends stand for two.
                value += if bin == 0 || bin == BINS - 1 {
                    part
                } else {
                    2.0 * part
                };
            }
            let value = value / SIZE;
            sound[place * HOP + at] += value * window(at);
            weight[place * HOP + at] += window(at).powi(2);
        }
    }
    let inside = WINDOW / 2..length - WINDOW / 2;
    let sound = sound[inside.clone()].iter().zip(&weight[inside]);
    sound
        .map(|(sound, weight)| (sound / weight) as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_comes_back_from_its_spectrum() {
        let sound = Noise::new(5).normal(400);
        let spectrum = spectrum(&sound);
        let places = spectrum.len() / (2 * BINS);
        let rows: Vec<Vec<f32>> = spectrum.chunks(places).map(<[f32]>::to_vec).collect();
        let back = samples(&rows[..BINS], &rows[BINS..]);
        assert_eq!(back.len(), sound.len());
        for (a, b) in sound.iter().zip(back) {
            assert!((a - b).abs() < 1e-4, "{a} {b}");
        }
    }

    #[test]
    fn the_tone_has_the_pitch_that_was_asked_for() {
        // Half a second of 200 Hz: 200 times through zero upwards in a second.
        let tones = tones(&[200.0; 40]);
        let first: Vec<f32> = tones.iter().step_by(TONES).copied().collect();
        // The breath makes several crossings out of one, so look at twenty samples at once.
        let calm: Vec<f32> = first.chunks(20).map(|part| part.iter().sum()).collect();
        let ups = calm
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        assert!((98..=102).contains(&ups), "{ups}");
    }
}
