//! Silence, pause and voice-activity detection.
//!
//! Per 10 ms hop the detector measures the frame energy (dB) and the share of spectral energy in
//! the voice band (300-3400 Hz). The noise floor is a low percentile of the frame energies
//! (capped, so continuous loud speech is not mistaken for noise). A frame *starts* speech when it
//! rises `start_db` above the floor and *stays* speech while above `stop_db` (hysteresis); short
//! gaps are bridged, short blips dropped and the result padded.

use crate::error::{AiError, check_range};
use crate::fft::Stft;
use crate::types::{TimeRange, secs_to_ticks};
use reframe_core::Ticks;
use reframe_frame::Audio;

#[derive(Debug, Clone, PartialEq)]
pub struct VadConfig {
    pub window_secs: f64,
    pub hop_secs: f64,
    /// Percentile (0..1) of frame energies used as the noise floor.
    pub noise_percentile: f64,
    /// The floor never exceeds this level (dBFS).
    pub max_noise_floor_db: f64,
    /// Frames quieter than this (dBFS) are never speech.
    pub abs_min_db: f64,
    pub start_db: f64,
    pub stop_db: f64,
    /// Minimum share of spectral energy in 300-3400 Hz for a speech frame.
    pub min_voice_ratio: f64,
    pub min_speech_secs: f64,
    /// Gaps between speech shorter than this are bridged.
    pub min_pause_secs: f64,
    pub pad_secs: f64,
}

impl Default for VadConfig {
    fn default() -> VadConfig {
        VadConfig {
            window_secs: 0.032,
            hop_secs: 0.01,
            noise_percentile: 0.1,
            max_noise_floor_db: -40.0,
            abs_min_db: -55.0,
            start_db: 9.0,
            stop_db: 5.0,
            min_voice_ratio: 0.3,
            min_speech_secs: 0.15,
            min_pause_secs: 0.3,
            pad_secs: 0.05,
        }
    }
}

impl VadConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("window_secs", self.window_secs, 0.005, 0.2)?;
        check_range("hop_secs", self.hop_secs, 0.001, self.window_secs)?;
        check_range("noise_percentile", self.noise_percentile, 0.0, 1.0)?;
        check_range("max_noise_floor_db", self.max_noise_floor_db, -120.0, 0.0)?;
        check_range("abs_min_db", self.abs_min_db, -120.0, 0.0)?;
        check_range("start_db", self.start_db, 0.0, 60.0)?;
        check_range("stop_db", self.stop_db, 0.0, self.start_db)?;
        check_range("min_voice_ratio", self.min_voice_ratio, 0.0, 1.0)?;
        check_range("min_speech_secs", self.min_speech_secs, 0.0, 60.0)?;
        check_range("min_pause_secs", self.min_pause_secs, 0.0, 60.0)?;
        check_range("pad_secs", self.pad_secs, 0.0, 10.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeechSegment {
    pub range: TimeRange,
    /// 0..1, how far above the noise floor the segment's frames are.
    pub confidence: f32,
}

struct FrameFeatures {
    db: Vec<f64>,
    voice: Vec<f64>,
    hop_secs: f64,
}

fn mono(audio: &Audio) -> Vec<f32> {
    let ch = usize::from(audio.channels());
    audio
        .samples()
        .chunks_exact(ch)
        .map(|f| {
            f.iter()
                .map(|&v| if v.is_finite() { v } else { 0.0 })
                .sum::<f32>()
                / ch as f32
        })
        .collect()
}

fn features(audio: &Audio, cfg: &VadConfig) -> Result<FrameFeatures, AiError> {
    if audio.frames() == 0 {
        return Err(AiError::EmptyAudio);
    }
    let sr = f64::from(audio.sample_rate());
    let size = ((cfg.window_secs * sr) as usize)
        .max(4)
        .next_power_of_two()
        .min(1 << 15);
    let hop = ((cfg.hop_secs * sr) as usize).clamp(1, size);
    let x = mono(audio);
    let stft = Stft::new(size, hop, vec![1.0; size])?;
    let spectra = stft.analyze(&x);
    let bin_hz = sr / size as f64;
    let lo = (300.0 / bin_hz).ceil() as usize;
    let hi = ((3400.0 / bin_hz).floor() as usize).min(size / 2);
    let mut db = Vec::with_capacity(spectra.len());
    let mut voice = Vec::with_capacity(spectra.len());
    for s in &spectra {
        let power = |a: usize, b: usize| -> f64 {
            (a..=b).map(|k| s[k].re * s[k].re + s[k].im * s[k].im).sum()
        };
        let total = power(1, size / 2).max(1e-30);
        let band = if hi >= lo { power(lo.max(1), hi) } else { 0.0 };
        // Parseval: mean-square of the rectangular-windowed frame.
        let mean_square = (power(0, size - 1)) / (size as f64 * size as f64);
        db.push(10.0 * mean_square.max(1e-12).log10());
        voice.push(band / total);
    }
    Ok(FrameFeatures {
        db,
        voice,
        hop_secs: hop as f64 / sr,
    })
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

/// Frame indices `[start, end)` of speech runs after hysteresis.
fn runs(f: &FrameFeatures, cfg: &VadConfig) -> (Vec<(usize, usize)>, f64) {
    let floor = percentile(&f.db, cfg.noise_percentile).min(cfg.max_noise_floor_db);
    let start_level = (floor + cfg.start_db).max(cfg.abs_min_db);
    let stay_level = (floor + cfg.stop_db).max(cfg.abs_min_db);
    let mut out = Vec::new();
    let mut open: Option<usize> = None;
    for i in 0..f.db.len() {
        let voiced = f.voice[i] >= cfg.min_voice_ratio;
        let on = match open {
            None => voiced && f.db[i] > start_level,
            Some(_) => voiced && f.db[i] > stay_level,
        };
        match (on, open) {
            (true, None) => open = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                open = None;
            }
            _ => {}
        }
    }
    if let Some(s) = open {
        out.push((s, f.db.len()));
    }
    (out, floor)
}

/// Speech segments of `audio`, in time order, non-overlapping.
pub fn detect_speech(audio: &Audio, cfg: &VadConfig) -> Result<Vec<SpeechSegment>, AiError> {
    cfg.validate()?;
    let f = features(audio, cfg)?;
    let (frame_runs, floor) = runs(&f, cfg);
    let duration = audio.duration_secs();
    let hop = f.hop_secs;
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in frame_runs {
        match merged.last_mut() {
            Some(last) if (s - last.1) as f64 * hop < cfg.min_pause_secs => last.1 = e,
            _ => merged.push((s, e)),
        }
    }
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for (s, e) in merged {
        if ((e - s) as f64 * hop) < cfg.min_speech_secs {
            continue;
        }
        let mean_db = f.db[s..e].iter().sum::<f64>() / (e - s) as f64;
        let conf = ((mean_db - floor) / (3.0 * cfg.start_db)).clamp(0.0, 1.0);
        let a = (s as f64 * hop - cfg.pad_secs).max(0.0);
        let b = (e as f64 * hop + cfg.pad_secs).min(duration);
        match out.last_mut() {
            Some(last) if a <= last.1 => {
                last.1 = last.1.max(b);
                last.2 = last.2.max(conf);
            }
            _ => out.push((a, b, conf)),
        }
    }
    Ok(out
        .into_iter()
        .filter(|&(a, b, _)| b > a)
        .map(|(a, b, c)| SpeechSegment {
            range: TimeRange::new(secs_to_ticks(a), secs_to_ticks(b)),
            confidence: c as f32,
        })
        .collect())
}

/// The gaps between speech (including the leading and trailing gap) that are at least
/// `min_silence_secs` long.
pub fn detect_silences(
    audio: &Audio,
    cfg: &VadConfig,
    min_silence_secs: f64,
) -> Result<Vec<TimeRange>, AiError> {
    check_range("min_silence_secs", min_silence_secs, 0.0, 3600.0)?;
    let speech = detect_speech(audio, cfg)?;
    let total = secs_to_ticks(audio.duration_secs());
    let min = secs_to_ticks(min_silence_secs);
    let mut gaps = Vec::new();
    let mut cursor = Ticks::ZERO;
    for s in &speech {
        gaps.push(TimeRange::new(cursor, s.range.start));
        cursor = s.range.end;
    }
    gaps.push(TimeRange::new(cursor, total));
    Ok(gaps
        .into_iter()
        .filter(|g| g.end > g.start && g.duration() >= min)
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testutil::{Rng, mono};

    pub const SR: u32 = 16000;

    /// Harmonic "voice" (f0 = 140 Hz, 12 harmonics weighted towards 500-2500 Hz) with a 4 Hz
    /// syllabic envelope, present only inside `spans`; steady white noise underneath.
    pub fn speech_signal(secs: f64, spans: &[(f64, f64)], noise: f32, seed: u64) -> Vec<f32> {
        let n = (secs * f64::from(SR)) as usize;
        let mut rng = Rng::new(seed);
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(SR);
                let mut v = 0.0;
                if spans.iter().any(|&(a, b)| t >= a && t < b) {
                    for h in 1..=12 {
                        let f = 140.0 * f64::from(h);
                        let weight = (-((f - 1200.0) / 1200.0).powi(2)).exp();
                        v += weight * (2.0 * std::f64::consts::PI * f * t).sin();
                    }
                    v *= 0.07 * (0.6 + 0.4 * (2.0 * std::f64::consts::PI * 4.0 * t).sin());
                }
                v as f32 + noise * rng.signed()
            })
            .collect()
    }

    #[test]
    fn finds_known_speech_spans() {
        let spans = [(1.0, 2.5), (3.2, 4.4), (6.0, 7.0)];
        let audio = mono(SR, speech_signal(8.0, &spans, 0.003, 1));
        let seg = detect_speech(&audio, &VadConfig::default()).unwrap();
        assert_eq!(seg.len(), 3, "{seg:?}");
        for (s, &(a, b)) in seg.iter().zip(&spans) {
            assert!(
                (s.range.start.as_secs_f64() - (a - 0.05)).abs() < 0.08,
                "{s:?} vs {a}"
            );
            assert!(
                (s.range.end.as_secs_f64() - (b + 0.05)).abs() < 0.08,
                "{s:?} vs {b}"
            );
            assert!(s.confidence > 0.5);
        }
        assert!(seg.windows(2).all(|w| w[0].range.end <= w[1].range.start));
    }

    #[test]
    fn short_pauses_are_bridged_and_blips_dropped() {
        let spans = [(1.0, 2.0), (2.15, 3.0), (5.0, 5.05)];
        let audio = mono(SR, speech_signal(7.0, &spans, 0.003, 2));
        let seg = detect_speech(&audio, &VadConfig::default()).unwrap();
        assert_eq!(seg.len(), 1, "{seg:?}");
        assert!(seg[0].range.start.as_secs_f64() < 1.05 && seg[0].range.end.as_secs_f64() > 2.95);
    }

    #[test]
    fn silence_noise_and_hum_are_not_speech() {
        let cfg = VadConfig::default();
        assert!(
            detect_speech(&mono(SR, vec![0.0; 32000]), &cfg)
                .unwrap()
                .is_empty()
        );
        let mut rng = Rng::new(3);
        let noise = mono(SR, (0..64000).map(|_| 0.02 * rng.signed()).collect());
        assert!(detect_speech(&noise, &cfg).unwrap().is_empty());
        let hum: Vec<f32> = (0..64000)
            .map(|i| 0.3 * (2.0 * std::f32::consts::PI * 60.0 * i as f32 / SR as f32).sin())
            .collect();
        assert!(detect_speech(&mono(SR, hum), &cfg).unwrap().is_empty());
    }

    #[test]
    fn continuous_loud_speech_is_all_speech() {
        let audio = mono(SR, speech_signal(3.0, &[(0.0, 3.0)], 0.003, 4));
        let seg = detect_speech(&audio, &VadConfig::default()).unwrap();
        assert_eq!(seg.len(), 1);
        assert!(seg[0].range.duration().as_secs_f64() > 2.9);
    }

    #[test]
    fn silences_are_the_complement() {
        let audio = mono(SR, speech_signal(6.0, &[(1.0, 2.0), (4.0, 5.0)], 0.003, 5));
        let sil = detect_silences(&audio, &VadConfig::default(), 0.5).unwrap();
        assert_eq!(sil.len(), 3, "{sil:?}");
        assert_eq!(sil[0].start.0, 0);
        assert!((sil[1].start.as_secs_f64() - 2.05).abs() < 0.1);
        assert!(
            detect_silences(&audio, &VadConfig::default(), 2.5)
                .unwrap()
                .is_empty()
        );
        assert!(detect_silences(&audio, &VadConfig::default(), f64::NAN).is_err());
        let all_quiet = mono(SR, vec![0.0; 16000]);
        let s = detect_silences(&all_quiet, &VadConfig::default(), 0.1).unwrap();
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn handles_stereo_nonfinite_and_empty() {
        let cfg = VadConfig::default();
        assert_eq!(
            detect_speech(&mono(SR, vec![]), &cfg),
            Err(AiError::EmptyAudio)
        );
        let m = speech_signal(3.0, &[(0.5, 2.0)], 0.003, 6);
        let mut st: Vec<f32> = m.iter().flat_map(|&v| [v, -v * 0.5]).collect();
        st[10] = f32::NAN;
        let audio = Audio::from_interleaved(SR, 2, st).unwrap();
        assert!(detect_speech(&audio, &cfg).is_ok());
        assert!(detect_speech(&mono(SR, vec![0.1; 5]), &cfg).is_ok());
    }

    #[test]
    fn config_validation() {
        let audio = mono(SR, vec![0.0; 1000]);
        let bad = |f: fn(&mut VadConfig)| {
            let mut c = VadConfig::default();
            f(&mut c);
            detect_speech(&audio, &c).is_err()
        };
        assert!(bad(|c| c.window_secs = 0.0));
        assert!(bad(|c| c.hop_secs = 1.0));
        assert!(bad(|c| c.noise_percentile = 2.0));
        assert!(bad(|c| c.max_noise_floor_db = 5.0));
        assert!(bad(|c| c.abs_min_db = f64::NAN));
        assert!(bad(|c| c.start_db = -1.0));
        assert!(bad(|c| c.stop_db = 20.0));
        assert!(bad(|c| c.min_voice_ratio = 2.0));
        assert!(bad(|c| c.min_speech_secs = -1.0));
        assert!(bad(|c| c.min_pause_secs = -1.0));
        assert!(bad(|c| c.pad_secs = -1.0));
    }

    #[test]
    fn deterministic() {
        let audio = mono(SR, speech_signal(4.0, &[(1.0, 2.0)], 0.003, 7));
        let a = detect_speech(&audio, &VadConfig::default()).unwrap();
        assert_eq!(a, detect_speech(&audio, &VadConfig::default()).unwrap());
    }
}
