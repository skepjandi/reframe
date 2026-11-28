//! Optional RNNoise denoiser through `nnnoiseless`. Off by default: the upstream weights have no
//! documented licence or training-data provenance (see `docs/wiki/neural-crate.md`).

use nnnoiseless::DenoiseState;
use reframe_frame::Audio;

use crate::error::{NeuralError, Result};
use crate::resample::{downmix_mono, resample};

/// RNNoise works at 48 kHz.
pub const DENOISE_RATE: u32 = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE;
/// RNNoise expects 16-bit-range samples as floats.
const SCALE: f32 = 32768.0;

/// Removes noise from audio.
pub trait Denoise {
    /// Returns mono audio at the input sample rate with the same duration.
    fn denoise(&self, audio: &Audio) -> Result<Audio>;
}

/// RNNoise denoiser. Constructing it is the explicit opt-in.
#[derive(Debug, Clone, Copy, Default)]
pub struct RnnoiseDenoise;

impl RnnoiseDenoise {
    pub fn new() -> RnnoiseDenoise {
        RnnoiseDenoise
    }
}

/// Runs RNNoise over mono 48 kHz samples; output has the same length. The network's one-frame
/// start-up fade is absorbed by priming it with a zero frame and discarding that output.
pub fn denoise_mono_48k(input: &[f32]) -> Vec<f32> {
    let mut state = DenoiseState::new();
    let mut out = Vec::with_capacity(input.len());
    let mut scratch = [0.0_f32; FRAME];
    let mut frame = [0.0_f32; FRAME];
    let mut sink = [0.0_f32; FRAME];
    state.process_frame(&mut sink, &frame);
    for chunk in input.chunks(FRAME) {
        frame.fill(0.0);
        for (dst, src) in frame.iter_mut().zip(chunk) {
            *dst = src.clamp(-1.0, 1.0) * SCALE;
        }
        state.process_frame(&mut scratch, &frame);
        out.extend(
            scratch[..chunk.len()]
                .iter()
                .map(|v| (v / SCALE).clamp(-1.0, 1.0)),
        );
    }
    out
}

impl Denoise for RnnoiseDenoise {
    fn denoise(&self, audio: &Audio) -> Result<Audio> {
        let rate = audio.sample_rate();
        let mono = downmix_mono(audio)?;
        let up = resample(&mono, rate, DENOISE_RATE)?;
        let cleaned = denoise_mono_48k(&up);
        let mut back = resample(&cleaned, DENOISE_RATE, rate)?;
        back.resize(mono.len(), 0.0);
        Audio::from_interleaved(rate, 1, back).map_err(|e| NeuralError::InvalidInput(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn noise(n: usize, amp: f32, mut seed: u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    #[test]
    fn output_length_matches_for_any_length() {
        for n in [0, 1, 479, 480, 481, 4800] {
            assert_eq!(denoise_mono_48k(&noise(n, 0.1, 1)).len(), n);
        }
    }

    #[test]
    fn silence_stays_silent() {
        let out = denoise_mono_48k(&vec![0.0; 9600]);
        assert!(rms(&out) < 1e-4);
    }

    #[test]
    fn steady_low_frequency_noise_is_strongly_attenuated() {
        // Fan-like (one-pole low-passed) noise is what RNNoise is trained to remove; measured
        // reduction is ~30x, the bound below is deliberately loose.
        let mut lp = 0.0_f32;
        let input: Vec<f32> = noise(48_000, 0.2, 7)
            .into_iter()
            .map(|w| {
                lp = lp * 0.95 + w * 0.3;
                lp
            })
            .collect();
        let out = denoise_mono_48k(&input);
        let (i, o) = (rms(&input[9600..]), rms(&out[9600..]));
        assert!(o < i * 0.2, "noise rms {i} -> {o}");
    }

    #[test]
    fn out_of_range_input_is_clamped_not_amplified() {
        let out = denoise_mono_48k(&vec![50.0; 4800]);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn audio_in_audio_out_keeps_rate_and_duration() {
        let d = RnnoiseDenoise::new();
        let stereo: Vec<f32> = noise(16_000, 0.1, 3)
            .into_iter()
            .flat_map(|v| [v, -v])
            .collect();
        let a = Audio::from_interleaved(16_000, 2, stereo).expect("audio");
        let out = d.denoise(&a).expect("denoise");
        assert_eq!(
            (out.sample_rate(), out.channels(), out.frames()),
            (16_000, 1, 16_000)
        );
        let a48 = Audio::from_interleaved(48_000, 1, noise(4800, 0.1, 4)).expect("audio");
        assert_eq!(d.denoise(&a48).expect("denoise").frames(), 4800);
        let empty = Audio::silence(44_100, 1, 0).expect("audio");
        assert_eq!(d.denoise(&empty).expect("denoise").frames(), 0);
    }

    #[test]
    fn non_finite_audio_is_rejected() {
        let a = Audio::from_interleaved(48_000, 1, vec![0.0, f32::NAN]).expect("audio");
        assert!(matches!(
            RnnoiseDenoise.denoise(&a),
            Err(NeuralError::InvalidInput(_))
        ));
    }

    proptest! {
        #[test]
        fn never_panics_and_stays_bounded(input in prop::collection::vec(-2.0_f32..2.0, 0..1500)) {
            let out = denoise_mono_48k(&input);
            prop_assert_eq!(out.len(), input.len());
            prop_assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        }
    }
}
