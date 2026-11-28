//! Voice activity detection: the [`VoiceActivity`] trait and the pure post-processing that turns
//! per-chunk probabilities into speech spans. The Silero implementation is
//! [`crate::whisper::SileroVad`] (tract cannot run Silero's ONNX, see the crate wiki page).

use reframe_core::Ticks;
use reframe_frame::Audio;

use crate::error::{NeuralError, Result};
use crate::resample::{MODEL_RATE, to_mono_16k};

/// Samples per Silero chunk at 16 kHz (32 ms).
pub const CHUNK: usize = 512;

/// A stretch of speech on the audio's own timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeechSpan {
    pub start: Ticks,
    pub end: Ticks,
}

/// Tunables for [`spans_from_probabilities`] (defaults follow Silero's reference implementation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VadConfig {
    /// Probability at or above which a chunk is speech.
    pub threshold: f32,
    /// Probability below which speech ends (hysteresis). Defaults to `threshold - 0.15`.
    pub neg_threshold: f32,
    pub min_speech_ms: u32,
    pub min_silence_ms: u32,
    /// Padding added to both ends of each span.
    pub pad_ms: u32,
}

impl Default for VadConfig {
    fn default() -> VadConfig {
        VadConfig {
            threshold: 0.5,
            neg_threshold: 0.35,
            min_speech_ms: 250,
            min_silence_ms: 100,
            pad_ms: 30,
        }
    }
}

impl VadConfig {
    fn validate(&self) -> Result<()> {
        let unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        if !unit(self.threshold) || !unit(self.neg_threshold) || self.neg_threshold > self.threshold
        {
            return Err(NeuralError::InvalidInput(
                "thresholds must be in 0..=1 with neg_threshold <= threshold".into(),
            ));
        }
        Ok(())
    }
}

/// Something that scores 16 kHz mono audio for speech.
pub trait VoiceActivity {
    /// One speech probability per 512-sample chunk (a short tail is zero-padded).
    fn speech_probabilities(&self, mono_16k: &[f32]) -> Result<Vec<f32>>;

    /// Speech spans for arbitrary [`Audio`] (mixed to mono and resampled to 16 kHz first).
    fn detect(&self, audio: &Audio, cfg: &VadConfig) -> Result<Vec<SpeechSpan>> {
        let mono = to_mono_16k(audio)?;
        let probs = self.speech_probabilities(&mono)?;
        spans_from_probabilities(&probs, mono.len(), cfg)
    }
}

fn ms_to_samples(ms: u32) -> usize {
    ms as usize * MODEL_RATE as usize / 1000
}

fn samples_to_ticks(index: usize) -> Result<Ticks> {
    Ticks::from_samples(MODEL_RATE, index as i64)
        .map_err(|e| NeuralError::InvalidInput(format!("timestamp out of range: {e}")))
}

/// Converts chunk probabilities into padded, merged speech spans.
///
/// A span opens when a chunk reaches `threshold` and closes after `min_silence_ms` of chunks
/// below `neg_threshold`; spans shorter than `min_speech_ms` are dropped; padding is applied and
/// overlapping spans are merged; the result is clamped to `0..total_samples`.
///
/// # Errors
/// [`NeuralError::InvalidInput`] for invalid thresholds.
pub fn spans_from_probabilities(
    probs: &[f32],
    total_samples: usize,
    cfg: &VadConfig,
) -> Result<Vec<SpeechSpan>> {
    cfg.validate()?;
    let min_speech = ms_to_samples(cfg.min_speech_ms);
    let min_silence = ms_to_samples(cfg.min_silence_ms);
    let pad = ms_to_samples(cfg.pad_ms);
    let mut raw: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    let mut silence_from: Option<usize> = None;
    for (i, &p) in probs.iter().enumerate() {
        let pos = i * CHUNK;
        let p = if p.is_finite() { p } else { 0.0 };
        if p >= cfg.threshold {
            silence_from = None;
            start.get_or_insert(pos);
        } else if let Some(s) = start {
            if p < cfg.neg_threshold {
                let from = *silence_from.get_or_insert(pos);
                if pos + CHUNK - from >= min_silence {
                    if from - s >= min_speech {
                        raw.push((s, from));
                    }
                    start = None;
                    silence_from = None;
                }
            } else {
                silence_from = None;
            }
        }
    }
    if let Some(s) = start {
        let end = silence_from
            .unwrap_or(probs.len() * CHUNK)
            .min(total_samples);
        if end > s && end - s >= min_speech {
            raw.push((s, end));
        }
    }
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in raw {
        let s = s.saturating_sub(pad);
        let e = (e + pad).min(total_samples);
        if e <= s {
            continue;
        }
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    merged
        .into_iter()
        .map(|(s, e)| {
            Ok(SpeechSpan {
                start: samples_to_ticks(s)?,
                end: samples_to_ticks(e)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn probs(pattern: &[(usize, f32)]) -> Vec<f32> {
        pattern
            .iter()
            .flat_map(|&(n, p)| std::iter::repeat_n(p, n))
            .collect()
    }

    fn secs(s: SpeechSpan) -> (f64, f64) {
        (s.start.as_secs_f64(), s.end.as_secs_f64())
    }

    fn samples(t: Ticks) -> i64 {
        t.to_samples_floor(MODEL_RATE).expect("samples")
    }

    #[test]
    fn silence_has_no_spans() {
        let p = probs(&[(100, 0.01)]);
        assert!(
            spans_from_probabilities(&p, 100 * CHUNK, &VadConfig::default())
                .expect("ok")
                .is_empty()
        );
        assert!(
            spans_from_probabilities(&[], 0, &VadConfig::default())
                .expect("ok")
                .is_empty()
        );
    }

    #[test]
    fn one_burst_gets_exact_padded_bounds() {
        // Speech in chunks 10..30, silence after.
        let p = probs(&[(10, 0.0), (20, 0.9), (40, 0.0)]);
        let spans = spans_from_probabilities(&p, 70 * CHUNK, &VadConfig::default()).expect("ok");
        assert_eq!(spans.len(), 1);
        // start = 10*512 - 480 (30 ms pad), end = 30*512 + 480.
        assert_eq!(samples(spans[0].start), 10 * 512 - 480);
        assert_eq!(samples(spans[0].end), 30 * 512 + 480);
    }

    #[test]
    fn blips_shorter_than_min_speech_are_dropped() {
        let p = probs(&[(10, 0.0), (3, 0.9), (30, 0.0)]);
        assert!(
            spans_from_probabilities(&p, 43 * CHUNK, &VadConfig::default())
                .expect("ok")
                .is_empty()
        );
    }

    #[test]
    fn short_gaps_merge_and_long_gaps_split() {
        let merged = probs(&[(10, 0.9), (2, 0.0), (10, 0.9), (30, 0.0)]);
        let cfg = VadConfig::default();
        assert_eq!(
            spans_from_probabilities(&merged, 52 * CHUNK, &cfg)
                .expect("ok")
                .len(),
            1
        );
        let split = probs(&[(10, 0.9), (20, 0.0), (10, 0.9), (30, 0.0)]);
        let spans = spans_from_probabilities(&split, 70 * CHUNK, &cfg).expect("ok");
        assert_eq!(spans.len(), 2);
        assert!(spans[0].end < spans[1].start);
    }

    #[test]
    fn hysteresis_keeps_speech_alive_between_thresholds() {
        // 0.4 is below the 0.5 threshold but above neg_threshold (0.35): still speech.
        let p = probs(&[(10, 0.9), (20, 0.4), (10, 0.9), (30, 0.0)]);
        let spans = spans_from_probabilities(&p, 70 * CHUNK, &VadConfig::default()).expect("ok");
        assert_eq!(spans.len(), 1);
        assert!(secs(spans[0]).1 > 40.0 * 0.032);
    }

    #[test]
    fn speech_running_to_the_end_is_clamped_to_the_audio() {
        let p = probs(&[(5, 0.0), (20, 0.9)]);
        let total = 25 * CHUNK - 100;
        let spans = spans_from_probabilities(&p, total, &VadConfig::default()).expect("ok");
        assert_eq!(spans.len(), 1);
        assert_eq!(samples(spans[0].end), total as i64);
    }

    #[test]
    fn trailing_speech_shorter_than_min_is_dropped() {
        let p = probs(&[(20, 0.0), (3, 0.9)]);
        assert!(
            spans_from_probabilities(&p, 23 * CHUNK, &VadConfig::default())
                .expect("ok")
                .is_empty()
        );
    }

    #[test]
    fn nan_probabilities_count_as_silence() {
        let p = vec![f32::NAN; 40];
        assert!(
            spans_from_probabilities(&p, 40 * CHUNK, &VadConfig::default())
                .expect("ok")
                .is_empty()
        );
        let mut q = probs(&[(10, 0.9)]);
        q.push(f32::NAN);
        q.extend(vec![0.0; 10]);
        assert_eq!(
            spans_from_probabilities(&q, 21 * CHUNK, &VadConfig::default())
                .expect("ok")
                .len(),
            1
        );
    }

    #[test]
    fn invalid_config_is_rejected() {
        let p = [0.9_f32; 20];
        for cfg in [
            VadConfig {
                threshold: f32::NAN,
                ..VadConfig::default()
            },
            VadConfig {
                threshold: 1.5,
                ..VadConfig::default()
            },
            VadConfig {
                neg_threshold: -0.1,
                ..VadConfig::default()
            },
            VadConfig {
                neg_threshold: 0.9,
                threshold: 0.5,
                ..VadConfig::default()
            },
        ] {
            assert!(matches!(
                spans_from_probabilities(&p, 20 * CHUNK, &cfg),
                Err(NeuralError::InvalidInput(_))
            ));
        }
    }

    #[test]
    fn zero_length_audio_with_probabilities_yields_nothing() {
        let p = probs(&[(20, 0.9)]);
        assert!(
            spans_from_probabilities(
                &p,
                0,
                &VadConfig {
                    pad_ms: 0,
                    ..VadConfig::default()
                }
            )
            .expect("ok")
            .is_empty()
        );
    }

    /// Loudness-based stand-in for a model: probability 1 when a chunk's mean |x| exceeds 0.1.
    struct Loudness;
    impl VoiceActivity for Loudness {
        fn speech_probabilities(&self, mono: &[f32]) -> Result<Vec<f32>> {
            Ok(mono
                .chunks(CHUNK)
                .map(|c| {
                    let m = c.iter().map(|v| v.abs()).sum::<f32>() / c.len() as f32;
                    if m > 0.1 { 1.0 } else { 0.0 }
                })
                .collect())
        }
    }

    #[test]
    fn detect_resamples_and_maps_to_the_audio_timeline() {
        // 48 kHz stereo: 1 s silence, 1 s loud, 1 s silence.
        let tone = crate::testutil::tone(48_000, 3.0, &[(1.0, 2.0)], 0.8);
        let interleaved: Vec<f32> = tone.iter().flat_map(|v| [*v, *v]).collect();
        let audio = Audio::from_interleaved(48_000, 2, interleaved).expect("audio");
        let spans = Loudness
            .detect(&audio, &VadConfig::default())
            .expect("detect");
        assert_eq!(spans.len(), 1);
        let (a, b) = secs(spans[0]);
        assert!((a - 0.97).abs() < 0.07, "start {a}");
        assert!((b - 2.03).abs() < 0.07, "end {b}");
    }

    #[test]
    fn detect_propagates_errors() {
        let bad = Audio::from_interleaved(16_000, 1, vec![f32::NAN; 10]).expect("audio");
        assert!(Loudness.detect(&bad, &VadConfig::default()).is_err());
        assert_eq!(VadConfig::default().threshold, 0.5);
    }

    proptest! {
        #[test]
        fn spans_are_sorted_disjoint_and_in_range(
            p in prop::collection::vec(any::<f32>(), 0..200),
            extra in 0_usize..600,
            min_speech in 0_u32..2000,
            min_silence in 0_u32..2000,
            pad in 0_u32..1000,
        ) {
            let total = p.len() * CHUNK + extra;
            let cfg = VadConfig { min_speech_ms: min_speech, min_silence_ms: min_silence, pad_ms: pad, ..VadConfig::default() };
            let spans = spans_from_probabilities(&p, total, &cfg).expect("valid cfg");
            let mut last_end = 0_i64;
            for s in spans {
                prop_assert!(s.start.0 >= 0 && s.start < s.end);
                prop_assert!(samples(s.start) >= last_end);
                prop_assert!(samples(s.end) <= total as i64);
                last_end = samples(s.end);
            }
        }
    }
}
