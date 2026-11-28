//! Mono mix-down and windowed-sinc resampling to the rates the models expect.

use reframe_frame::Audio;

use crate::error::{NeuralError, Result};

/// Sample rate of Whisper and Silero input.
pub const MODEL_RATE: u32 = 16_000;
/// Half-width (in input samples at the lower rate) of the interpolation kernel.
const HALF_TAPS: i64 = 24;

/// Averages interleaved channels into one, rejecting non-finite samples.
///
/// # Errors
/// [`NeuralError::InvalidInput`] on NaN/inf samples.
pub fn downmix_mono(audio: &Audio) -> Result<Vec<f32>> {
    let channels = usize::from(audio.channels());
    let samples = audio.samples();
    if samples.iter().any(|s| !s.is_finite()) {
        return Err(NeuralError::InvalidInput(
            "audio contains NaN or infinity".into(),
        ));
    }
    if channels == 1 {
        return Ok(samples.to_vec());
    }
    let scale = 1.0 / channels as f32;
    Ok(samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() * scale)
        .collect())
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// Resamples mono `input` from `from` Hz to `to` Hz with a Hann-windowed sinc low-pass.
///
/// Output length is `floor(len * to / from)`. Equal rates return a copy.
///
/// # Errors
/// [`NeuralError::InvalidInput`] for a zero rate or non-finite samples.
pub fn resample(input: &[f32], from: u32, to: u32) -> Result<Vec<f32>> {
    if from == 0 || to == 0 {
        return Err(NeuralError::InvalidInput(
            "sample rate must be positive".into(),
        ));
    }
    if input.iter().any(|s| !s.is_finite()) {
        return Err(NeuralError::InvalidInput(
            "audio contains NaN or infinity".into(),
        ));
    }
    if from == to {
        return Ok(input.to_vec());
    }
    let out_len = (input.len() as u128 * u128::from(to) / u128::from(from)) as usize;
    // Cut off at the lower Nyquist; widen the kernel when downsampling to keep the same taps/lobe.
    let cutoff = (f64::from(to) / f64::from(from)).min(1.0);
    let reach = (HALF_TAPS as f64 / cutoff).ceil() as i64;
    let step = f64::from(from) / f64::from(to);
    let n = input.len() as i64;
    let mut out = Vec::with_capacity(out_len);
    for j in 0..out_len {
        let center = j as f64 * step;
        let base = center.floor() as i64;
        let lo = (base - reach + 1).max(0);
        let hi = (base + reach).min(n - 1);
        let mut acc = 0.0_f64;
        for k in lo..=hi {
            let d = center - k as f64;
            let w = 0.5 + 0.5 * (std::f64::consts::PI * d / reach as f64).cos();
            acc += f64::from(input[k as usize]) * sinc(d * cutoff) * cutoff * w;
        }
        out.push(acc as f32);
    }
    Ok(out)
}

/// Mono 16 kHz samples for Whisper/Silero from arbitrary [`Audio`].
pub fn to_mono_16k(audio: &Audio) -> Result<Vec<f32>> {
    let mono = downmix_mono(audio)?;
    resample(&mono, audio.sample_rate(), MODEL_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sine(rate: u32, hz: f64, secs: f64) -> Vec<f32> {
        (0..(secs * f64::from(rate)) as usize)
            .map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(rate)).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    #[test]
    fn downmix_averages_channels() {
        let stereo =
            Audio::from_interleaved(8000, 2, vec![1.0, 0.0, 0.5, -0.5, -1.0, -1.0]).expect("audio");
        assert_eq!(downmix_mono(&stereo).expect("mono"), vec![0.5, 0.0, -1.0]);
        let mono = Audio::from_interleaved(8000, 1, vec![0.25, -0.25]).expect("audio");
        assert_eq!(downmix_mono(&mono).expect("mono"), vec![0.25, -0.25]);
    }

    #[test]
    fn non_finite_audio_is_rejected() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let a = Audio::from_interleaved(16000, 1, vec![0.0, bad]).expect("audio");
            assert!(matches!(
                downmix_mono(&a),
                Err(NeuralError::InvalidInput(_))
            ));
            assert!(matches!(to_mono_16k(&a), Err(NeuralError::InvalidInput(_))));
            assert!(matches!(
                resample(&[bad], 8000, 16000),
                Err(NeuralError::InvalidInput(_))
            ));
        }
    }

    #[test]
    fn zero_rates_are_rejected() {
        assert!(resample(&[0.0], 0, 16000).is_err());
        assert!(resample(&[0.0], 16000, 0).is_err());
    }

    #[test]
    fn equal_rates_copy_and_empty_is_empty() {
        assert_eq!(
            resample(&[1.0, 2.0], 16000, 16000).expect("same"),
            vec![1.0, 2.0]
        );
        assert!(resample(&[], 48000, 16000).expect("empty").is_empty());
    }

    #[test]
    fn output_length_is_floor_of_ratio() {
        assert_eq!(
            resample(&vec![0.0; 48_000], 48_000, 16_000)
                .expect("r")
                .len(),
            16_000
        );
        assert_eq!(
            resample(&vec![0.0; 44_100], 44_100, 16_000)
                .expect("r")
                .len(),
            16_000
        );
        assert_eq!(resample(&[0.0; 10], 3, 2).expect("r").len(), 6);
        assert_eq!(
            resample(&vec![0.0; 8000], 8000, 16000).expect("r").len(),
            16_000
        );
    }

    #[test]
    fn downsampled_sine_matches_analytic_values() {
        for (from, hz) in [(48_000_u32, 1000.0), (44_100, 440.0), (32_000, 3000.0)] {
            let out = resample(&sine(from, hz, 1.0), from, 16_000).expect("resample");
            let expect = sine(16_000, hz, 1.0);
            let worst = out[200..out.len() - 200]
                .iter()
                .zip(&expect[200..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(worst < 0.02, "{from} Hz {hz}: worst error {worst}");
        }
    }

    #[test]
    fn upsampled_sine_matches_analytic_values() {
        let out = resample(&sine(8000, 500.0, 1.0), 8000, 16_000).expect("resample");
        let expect = sine(16_000, 500.0, 1.0);
        let worst = out[200..out.len() - 200]
            .iter()
            .zip(&expect[200..])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 0.02, "worst error {worst}");
    }

    #[test]
    fn tones_above_the_target_nyquist_are_removed() {
        // 12 kHz would alias to 4 kHz at 16 kHz sampling.
        let out = resample(&sine(48_000, 12_000.0, 1.0), 48_000, 16_000).expect("resample");
        assert!(
            rms(&out[200..out.len() - 200]) < 0.03,
            "alias energy {}",
            rms(&out)
        );
    }

    #[test]
    fn dc_is_preserved_away_from_the_edges() {
        let out = resample(&vec![0.5; 4800], 48_000, 16_000).expect("resample");
        assert!(
            out[100..out.len() - 100]
                .iter()
                .all(|v| (v - 0.5).abs() < 1e-3)
        );
    }

    #[test]
    fn to_mono_16k_mixes_and_resamples() {
        let samples: Vec<f32> = sine(48_000, 1000.0, 0.5)
            .into_iter()
            .flat_map(|v| [v, v])
            .collect();
        let audio = Audio::from_interleaved(48_000, 2, samples).expect("audio");
        let out = to_mono_16k(&audio).expect("16k");
        assert_eq!(out.len(), 8000);
        assert!(rms(&out) > 0.6);
    }

    proptest! {
        #[test]
        fn resample_never_panics_and_obeys_length(
            input in prop::collection::vec(-1.0_f32..1.0, 0..400),
            from in 1_u32..200_000,
            to in 1_u32..200_000,
        ) {
            let out = resample(&input, from, to).expect("finite input");
            prop_assert_eq!(out.len() as u128, input.len() as u128 * u128::from(to) / u128::from(from));
            prop_assert!(out.iter().all(|v| v.is_finite()));
        }

        #[test]
        fn resample_output_is_bounded(input in prop::collection::vec(-1.0_f32..1.0, 1..300)) {
            let out = resample(&input, 48_000, 16_000).expect("ok");
            prop_assert!(out.iter().all(|v| v.abs() <= 3.0));
        }

        #[test]
        fn arbitrary_floats_never_panic(input in prop::collection::vec(any::<f32>(), 0..50)) {
            let _ = resample(&input, 44_100, 16_000);
        }
    }
}
