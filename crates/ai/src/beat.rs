//! Onset, tempo and beat detection from audio.
//!
//! 1. **Onset strength**: log-compressed spectral flux of a Hann STFT (≈23 ms window, ≈5 ms hop),
//!    half-wave rectified, with the slow local mean removed.
//! 2. **Onsets**: local maxima of the envelope above an adaptive threshold, each *refined* in the
//!    sample domain to the steepest rise of the short-time energy (sub-hop accuracy).
//! 3. **Tempo**: autocorrelation of the envelope weighted by a log-Gaussian tempo prior and
//!    reinforced by its second harmonic, with parabolic peak interpolation.
//! 4. **Beats**: Ellis-style dynamic programming that maximizes onset strength minus a squared
//!    log-interval penalty around the tempo period, so missing beats are bridged.
//!
//! [`beat_markers`] and `crate::autocut::beat_cut_points` turn the result into timeline data.

use crate::error::{AiError, check_range};
use crate::fft::Stft;
use crate::types::secs_to_ticks;
use reframe_core::Ticks;
use reframe_frame::Audio;

#[derive(Debug, Clone, PartialEq)]
pub struct BeatConfig {
    pub window_secs: f64,
    pub hop_secs: f64,
    pub min_bpm: f64,
    pub max_bpm: f64,
    /// Centre of the tempo prior.
    pub prior_bpm: f64,
    /// Width of the prior in octaves.
    pub prior_octaves: f64,
    /// Strength of the interval-regularity penalty in the DP (Ellis' alpha).
    pub tightness: f64,
    /// Onset peaks must exceed the local mean by this many global standard deviations.
    pub onset_delta: f64,
    /// Minimum tempo confidence (normalized autocorrelation peak) to report a tempo.
    pub min_confidence: f64,
}

impl Default for BeatConfig {
    fn default() -> BeatConfig {
        BeatConfig {
            window_secs: 0.023,
            hop_secs: 0.005,
            min_bpm: 60.0,
            max_bpm: 200.0,
            prior_bpm: 120.0,
            prior_octaves: 1.4,
            tightness: 100.0,
            onset_delta: 0.7,
            min_confidence: 0.05,
        }
    }
}

impl BeatConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("window_secs", self.window_secs, 0.005, 0.5)?;
        check_range("hop_secs", self.hop_secs, 0.001, self.window_secs)?;
        check_range("min_bpm", self.min_bpm, 20.0, 400.0)?;
        check_range("max_bpm", self.max_bpm, self.min_bpm, 600.0)?;
        check_range("prior_bpm", self.prior_bpm, 20.0, 600.0)?;
        check_range("prior_octaves", self.prior_octaves, 0.1, 10.0)?;
        check_range("tightness", self.tightness, 0.0, 1e6)?;
        check_range("onset_delta", self.onset_delta, 0.0, 100.0)?;
        check_range("min_confidence", self.min_confidence, 0.0, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Onset {
    pub time: Ticks,
    pub strength: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub time: Ticks,
    pub strength: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BeatAnalysis {
    pub bpm: Option<f64>,
    /// Normalized autocorrelation at the chosen tempo (0..1); near 0 for noise.
    pub confidence: f32,
    pub beats: Vec<Beat>,
    pub onsets: Vec<Onset>,
}

struct Envelope {
    values: Vec<f64>,
    hop: usize,
    sample_rate: f64,
    mono: Vec<f32>,
    window: usize,
}

fn mono_mix(audio: &Audio) -> Vec<f32> {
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

fn envelope(audio: &Audio, cfg: &BeatConfig) -> Result<Envelope, AiError> {
    if audio.frames() == 0 {
        return Err(AiError::EmptyAudio);
    }
    let sr = f64::from(audio.sample_rate());
    let window = ((cfg.window_secs * sr) as usize)
        .max(4)
        .next_power_of_two()
        .min(1 << 15);
    let hop = ((cfg.hop_secs * sr) as usize).clamp(1, window);
    let mono = mono_mix(audio);
    let stft = Stft::hann(window, hop)?;
    let norm = stft.window().iter().sum::<f64>().max(1e-12);
    let mags = stft.magnitudes(&mono);
    let mut values = vec![0.0f64; mags.len()];
    for t in 1..mags.len() {
        let mut flux = 0.0;
        for k in 1..mags[t].len() {
            let cur = (1.0 + 100.0 * f64::from(mags[t][k]) / norm).ln();
            let prev = (1.0 + 100.0 * f64::from(mags[t - 1][k]) / norm).ln();
            flux += (cur - prev).max(0.0);
        }
        values[t] = flux;
    }
    let smooth = box_mean(&values, ((0.5 / cfg.hop_secs) as usize).max(1));
    for (v, m) in values.iter_mut().zip(&smooth) {
        *v = (*v - m).max(0.0);
    }
    Ok(Envelope {
        values,
        hop,
        sample_rate: sr,
        mono,
        window,
    })
}

/// Centred moving average with half-width `r`.
fn box_mean(x: &[f64], r: usize) -> Vec<f64> {
    let mut prefix = vec![0.0; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        prefix[i + 1] = prefix[i] + v;
    }
    (0..x.len())
        .map(|i| {
            let lo = i.saturating_sub(r);
            let hi = (i + r + 1).min(x.len());
            (prefix[hi] - prefix[lo]) / (hi - lo) as f64
        })
        .collect()
}

fn std_dev(x: &[f64]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    let m = x.iter().sum::<f64>() / x.len() as f64;
    (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Autocorrelation at lags `0..=max_lag`, each normalized by its overlap count.
pub fn autocorrelation(x: &[f64], max_lag: usize) -> Vec<f64> {
    let mean = if x.is_empty() {
        0.0
    } else {
        x.iter().sum::<f64>() / x.len() as f64
    };
    let centred: Vec<f64> = x.iter().map(|v| v - mean).collect();
    (0..=max_lag)
        .map(|lag| {
            if lag >= centred.len() {
                return 0.0;
            }
            let n = centred.len() - lag;
            (0..n).map(|i| centred[i] * centred[i + lag]).sum::<f64>() / n as f64
        })
        .collect()
}

struct Tempo {
    bpm: f64,
    confidence: f64,
}

fn estimate_tempo(env: &[f64], hop_secs: f64, cfg: &BeatConfig) -> Option<Tempo> {
    let min_lag = ((60.0 / cfg.max_bpm / hop_secs).floor() as usize).max(1);
    let max_lag = (60.0 / cfg.min_bpm / hop_secs).ceil() as usize;
    if env.len() < 2 * min_lag + 2 || std_dev(env) < 1e-9 {
        return None;
    }
    let ac = autocorrelation(env, 2 * max_lag + 1);
    if ac[0] <= 1e-12 {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for lag in min_lag..=max_lag.min(env.len().saturating_sub(2)) {
        let bpm = 60.0 / (lag as f64 * hop_secs);
        let prior = (-0.5 * ((bpm / cfg.prior_bpm).log2() / cfg.prior_octaves).powi(2)).exp();
        let score = prior * (ac[lag] + 0.5 * ac[(2 * lag).min(ac.len() - 1)]);
        if best.is_none_or(|(_, s)| score > s) {
            best = Some((lag, score));
        }
    }
    let (lag, _) = best?;
    let (y0, y1, y2) = (ac[lag - 1], ac[lag], ac[lag + 1]);
    let denom = y0 - 2.0 * y1 + y2;
    let shift = if denom.abs() > 1e-12 {
        (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let confidence = (ac[lag] / ac[0]).clamp(0.0, 1.0);
    if confidence < cfg.min_confidence {
        return None;
    }
    Some(Tempo {
        bpm: 60.0 / ((lag as f64 + shift) * hop_secs),
        confidence,
    })
}

/// Ellis dynamic-programming beat tracker over the onset envelope; returns beat frame indices.
fn track_beats(env: &[f64], period: f64, tightness: f64) -> Vec<usize> {
    let n = env.len();
    let sd = std_dev(env);
    if n == 0 || sd < 1e-12 || period < 1.0 {
        return Vec::new();
    }
    let o: Vec<f64> = env.iter().map(|v| v / sd).collect();
    let mut score = o.clone();
    let mut back = vec![usize::MAX; n];
    let lo_off = (period * 0.5).round().max(1.0) as usize;
    let hi_off = (period * 2.0).round() as usize;
    for t in 0..n {
        let mut best = f64::NEG_INFINITY;
        let mut arg = usize::MAX;
        for off in lo_off..=hi_off {
            if off > t {
                break;
            }
            let tau = t - off;
            let v = score[tau] - tightness * (off as f64 / period).ln().powi(2);
            if v > best {
                best = v;
                arg = tau;
            }
        }
        if arg != usize::MAX && best > 0.0 {
            score[t] = o[t] + best;
            back[t] = arg;
        }
    }
    let mut peaks: Vec<usize> = (1..n.saturating_sub(1))
        .filter(|&t| score[t] >= score[t - 1] && score[t] > score[t + 1])
        .collect();
    if peaks.is_empty() {
        peaks.push(
            (0..n)
                .max_by(|&a, &b| score[a].total_cmp(&score[b]).then(b.cmp(&a)))
                .unwrap_or(0),
        );
    }
    let mut vals: Vec<f64> = peaks.iter().map(|&t| score[t]).collect();
    vals.sort_by(f64::total_cmp);
    let floor = 0.5 * vals[vals.len() / 2];
    let end = peaks
        .iter()
        .rev()
        .copied()
        .find(|&t| score[t] >= floor)
        .unwrap_or(peaks[0]);
    let mut beats = vec![end];
    let mut t = end;
    while back[t] != usize::MAX {
        t = back[t];
        beats.push(t);
    }
    beats.reverse();
    trim_weak_ends(beats, &o)
}

/// Drops leading and trailing beats that sit on (almost) no onset: the DP can chain empty frames
/// at the beat period before the first and after the last real beat.
fn trim_weak_ends(mut beats: Vec<usize>, o: &[f64]) -> Vec<usize> {
    let mut strengths: Vec<f64> = beats.iter().map(|&t| o[t]).collect();
    strengths.sort_by(f64::total_cmp);
    let floor = 0.25 * strengths[strengths.len() / 2];
    while beats.len() > 1 && o[beats[0]] < floor {
        beats.remove(0);
    }
    while beats.len() > 1 && o[beats[beats.len() - 1]] < floor {
        beats.pop();
    }
    beats
}

/// Sample index of the steepest short-time-energy rise within `centre ± radius`; `None` when the
/// region is (near) silent.
fn refine_onset(x: &[f32], centre: usize, radius: usize, block: usize) -> Option<usize> {
    let lo = centre.saturating_sub(radius);
    let hi = (centre + radius).min(x.len());
    if hi <= lo + 2 * block {
        return None;
    }
    let energies: Vec<f64> = (lo..hi - block)
        .step_by(block)
        .map(|s| x[s..s + block].iter().map(|&v| f64::from(v).powi(2)).sum())
        .collect();
    let mut best = (0usize, 0.0f64);
    for j in 1..energies.len() {
        let rise = energies[j] - energies[j - 1];
        if rise > best.1 {
            best = (j, rise);
        }
    }
    (best.1 > 1e-9).then(|| lo + best.0 * block)
}

fn pick_onsets(env: &[f64], cfg: &BeatConfig, hop_secs: f64) -> Vec<(usize, f64)> {
    let sd = std_dev(env);
    if sd < 1e-9 {
        return Vec::new();
    }
    let radius = ((0.03 / hop_secs) as usize).max(1);
    let mean = box_mean(env, ((0.1 / hop_secs) as usize).max(1));
    let mut out: Vec<(usize, f64)> = Vec::new();
    for t in 1..env.len().saturating_sub(1) {
        let lo = t.saturating_sub(radius);
        let hi = (t + radius + 1).min(env.len());
        let is_max = (lo..hi).all(|j| env[j] < env[t] || (env[j] == env[t] && j >= t));
        if is_max && env[t] > mean[t] + cfg.onset_delta * sd {
            out.push((t, env[t] / sd));
        }
    }
    out
}

fn frames_to_time(sample: usize, sr: f64) -> Ticks {
    secs_to_ticks(sample as f64 / sr)
}

/// Detects onsets, tempo and beats. Silence yields no beats and no tempo; empty audio is an
/// error.
pub fn analyze_beats(audio: &Audio, cfg: &BeatConfig) -> Result<BeatAnalysis, AiError> {
    cfg.validate()?;
    let env = envelope(audio, cfg)?;
    let hop_secs = env.hop as f64 / env.sample_rate;
    let block = ((env.sample_rate * 0.0005) as usize).max(8);
    let radius = env.window / 2 + env.hop;

    let onsets: Vec<Onset> = pick_onsets(&env.values, cfg, hop_secs)
        .into_iter()
        .map(|(t, strength)| {
            let centre = t * env.hop;
            let sample = refine_onset(&env.mono, centre, radius, block).unwrap_or(centre);
            Onset {
                time: frames_to_time(sample, env.sample_rate),
                strength: strength as f32,
            }
        })
        .collect();

    let Some(tempo) = estimate_tempo(&env.values, hop_secs, cfg) else {
        return Ok(BeatAnalysis {
            bpm: None,
            confidence: 0.0,
            beats: Vec::new(),
            onsets,
        });
    };
    let period = 60.0 / tempo.bpm / hop_secs;
    let frames = track_beats(&env.values, period, cfg.tightness);
    let sd = std_dev(&env.values).max(1e-12);

    let mut refined: Vec<Option<f64>> = frames
        .iter()
        .map(|&t| {
            refine_onset(&env.mono, t * env.hop, radius, block).map(|s| s as f64 / env.sample_rate)
        })
        .collect();
    fill_unrefined(
        &mut refined,
        &frames,
        env.hop as f64 / env.sample_rate,
        period * hop_secs,
    );
    let beats: Vec<Beat> = frames
        .iter()
        .zip(&refined)
        .map(|(&t, secs)| Beat {
            time: secs_to_ticks(secs.unwrap_or(t as f64 * hop_secs)),
            strength: (env.values[t] / sd) as f32,
        })
        .collect();

    let bpm = interval_bpm(&refined, &frames).unwrap_or(tempo.bpm);
    Ok(BeatAnalysis {
        bpm: Some(bpm),
        confidence: tempo.confidence as f32,
        beats,
        onsets,
    })
}

/// Beats the refiner found nothing at (missing beats) are placed by interpolation between their
/// refined neighbours, or extrapolated by one beat period.
fn fill_unrefined(refined: &mut [Option<f64>], frames: &[usize], hop_secs: f64, period_secs: f64) {
    let known: Vec<usize> = (0..refined.len())
        .filter(|&i| refined[i].is_some())
        .collect();
    if known.is_empty() {
        for (i, &f) in frames.iter().enumerate() {
            refined[i] = Some(f as f64 * hop_secs);
        }
        return;
    }
    for i in 0..refined.len() {
        if refined[i].is_some() {
            continue;
        }
        let prev = known.iter().rev().find(|&&k| k < i).copied();
        let next = known.iter().find(|&&k| k > i).copied();
        refined[i] = match (prev, next) {
            (Some(p), Some(n)) => {
                let (a, b) = (refined[p].unwrap_or(0.0), refined[n].unwrap_or(0.0));
                Some(a + (b - a) * (i - p) as f64 / (n - p) as f64)
            }
            (Some(p), None) => Some(refined[p].unwrap_or(0.0) + period_secs * (i - p) as f64),
            (None, Some(n)) => Some(refined[n].unwrap_or(0.0) - period_secs * (n - i) as f64),
            (None, None) => None,
        };
    }
}

/// Median interval between consecutively *refined* beats, normalised by their index gap.
fn interval_bpm(refined: &[Option<f64>], frames: &[usize]) -> Option<f64> {
    let _ = frames;
    let known: Vec<(usize, f64)> = refined
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.map(|s| (i, s)))
        .collect();
    let mut intervals: Vec<f64> = known
        .windows(2)
        .map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0) as f64)
        .filter(|d| *d > 0.0)
        .collect();
    if intervals.len() < 3 {
        return None;
    }
    intervals.sort_by(f64::total_cmp);
    let m = intervals[intervals.len() / 2];
    Some(60.0 / m)
}

/// Local tempo over sliding windows: `(window start, bpm)` for every window with a confident
/// tempo. Windows are `window_secs` long and advance by `step_secs`.
pub fn local_tempo(
    audio: &Audio,
    cfg: &BeatConfig,
    window_secs: f64,
    step_secs: f64,
) -> Result<Vec<(Ticks, f64)>, AiError> {
    cfg.validate()?;
    check_range("window_secs", window_secs, 1.0, 600.0)?;
    check_range("step_secs", step_secs, 0.1, 600.0)?;
    let env = envelope(audio, cfg)?;
    let hop_secs = env.hop as f64 / env.sample_rate;
    let win = (window_secs / hop_secs) as usize;
    let step = ((step_secs / hop_secs) as usize).max(1);
    let mut out = Vec::new();
    let mut start = 0;
    while start + win <= env.values.len() {
        if let Some(t) = estimate_tempo(&env.values[start..start + win], hop_secs, cfg) {
            out.push((secs_to_ticks(start as f64 * hop_secs), t.bpm));
        }
        start += step;
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatMarker {
    pub time: Ticks,
    /// 0-based position within the bar.
    pub beat_in_bar: u32,
    pub is_downbeat: bool,
    pub strength: f32,
}

/// Markers for every beat, with the bar phase chosen so that downbeats carry the most onset
/// strength. `beats_per_bar == 0` is treated as 1 (every beat a downbeat).
pub fn beat_markers(analysis: &BeatAnalysis, beats_per_bar: u32) -> Vec<BeatMarker> {
    let bpb = beats_per_bar.max(1) as usize;
    let mut sums = vec![0.0f64; bpb];
    for (i, b) in analysis.beats.iter().enumerate() {
        sums[i % bpb] += f64::from(b.strength);
    }
    let phase = (0..bpb)
        .max_by(|&a, &b| sums[a].total_cmp(&sums[b]).then(b.cmp(&a)))
        .unwrap_or(0);
    analysis
        .beats
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let pos = ((i + bpb - phase) % bpb) as u32;
            BeatMarker {
                time: b.time,
                beat_in_bar: pos,
                is_downbeat: pos == 0,
                strength: b.strength,
            }
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testutil::{Rng, mono};

    pub const SR: u32 = 44100;

    pub fn add_click(x: &mut [f32], at_secs: f64, amp: f32) {
        let start = (at_secs * f64::from(SR)).round() as usize;
        for j in 0..300 {
            if start + j < x.len() {
                let t = j as f32 / SR as f32;
                x[start + j] +=
                    amp * (2.0 * std::f32::consts::PI * 1800.0 * t).sin() * (-t / 0.0012).exp();
            }
        }
    }

    pub fn click_track(bpm: f64, secs: f64, offset: f64) -> (Audio, Vec<f64>) {
        let mut x = vec![0.0f32; (secs * f64::from(SR)) as usize];
        let mut truth = Vec::new();
        let mut t = offset;
        while t < secs - 0.1 {
            add_click(&mut x, t, 0.8);
            truth.push((t * f64::from(SR)).round() / f64::from(SR));
            t += 60.0 / bpm;
        }
        (mono(SR, x), truth)
    }

    fn max_beat_error_ms(analysis: &BeatAnalysis, truth: &[f64]) -> f64 {
        let mut worst: f64 = 0.0;
        for b in &analysis.beats {
            let s = b.time.as_secs_f64();
            let nearest = truth.iter().map(|t| (t - s).abs()).fold(f64::MAX, f64::min);
            worst = worst.max(nearest * 1000.0);
        }
        worst
    }

    #[test]
    fn click_tracks_at_known_tempos() {
        for bpm in [72.0, 90.0, 100.0, 120.0, 128.0, 140.0, 174.0] {
            let (audio, truth) = click_track(bpm, 20.0, 0.31);
            let a = analyze_beats(&audio, &BeatConfig::default()).unwrap();
            let est = a.bpm.unwrap();
            assert!((est - bpm).abs() / bpm < 0.01, "bpm {bpm}: got {est}");
            let err = max_beat_error_ms(&a, &truth);
            assert!(err < 5.0, "bpm {bpm}: worst beat error {err} ms");
            assert!(
                a.beats.len() + 3 >= truth.len(),
                "bpm {bpm}: {} beats vs {}",
                a.beats.len(),
                truth.len()
            );
            assert!(a.confidence > 0.2);
            assert!(a.onsets.len() >= truth.len() - 1);
        }
    }

    #[test]
    fn missing_beats_are_bridged() {
        let (_, truth) = click_track(120.0, 20.0, 0.25);
        let mut x = vec![0.0f32; 20 * SR as usize];
        for (i, t) in truth.iter().enumerate() {
            if i % 5 != 3 {
                add_click(&mut x, *t, 0.8);
            }
        }
        let a = analyze_beats(&mono(SR, x), &BeatConfig::default()).unwrap();
        let est = a.bpm.unwrap();
        assert!((est - 120.0).abs() < 1.2, "{est}");
        assert!(max_beat_error_ms(&a, &truth) < 8.0);
        assert!(a.beats.len() + 3 >= truth.len());
    }

    #[test]
    fn swing_offbeats_do_not_confuse_the_beat() {
        let (_, truth) = click_track(110.0, 20.0, 0.2);
        let mut x = vec![0.0f32; 20 * SR as usize];
        let period = 60.0 / 110.0;
        for t in &truth {
            add_click(&mut x, *t, 0.9);
            add_click(&mut x, t + period * 0.66, 0.35);
        }
        let a = analyze_beats(&mono(SR, x), &BeatConfig::default()).unwrap();
        let est = a.bpm.unwrap();
        assert!((est - 110.0).abs() / 110.0 < 0.01, "{est}");
        assert!(max_beat_error_ms(&a, &truth) < 8.0);
    }

    #[test]
    fn silence_has_no_beats_and_noise_is_unconfident() {
        let silent = mono(SR, vec![0.0; 5 * SR as usize]);
        let a = analyze_beats(&silent, &BeatConfig::default()).unwrap();
        assert!(a.bpm.is_none() && a.beats.is_empty() && a.onsets.is_empty());
        let mut rng = Rng::new(5);
        let noise = mono(
            SR,
            (0..10 * SR as usize).map(|_| rng.signed() * 0.3).collect(),
        );
        let n = analyze_beats(&noise, &BeatConfig::default()).unwrap();
        let (clicks, _) = click_track(120.0, 10.0, 0.2);
        let c = analyze_beats(&clicks, &BeatConfig::default()).unwrap();
        assert!(
            n.confidence < 0.5 * c.confidence,
            "{} vs {}",
            n.confidence,
            c.confidence
        );
    }

    #[test]
    fn stereo_and_nonfinite_samples_are_handled() {
        let (m, _) = click_track(120.0, 8.0, 0.2);
        let st: Vec<f32> = m.samples().iter().flat_map(|&v| [v, v]).collect();
        let audio = Audio::from_interleaved(SR, 2, st).unwrap();
        let a = analyze_beats(&audio, &BeatConfig::default()).unwrap();
        assert!((a.bpm.unwrap() - 120.0).abs() < 1.2);
        let mut bad = m.samples().to_vec();
        bad[1000] = f32::NAN;
        bad[2000] = f32::INFINITY;
        assert!(analyze_beats(&mono(SR, bad), &BeatConfig::default()).is_ok());
    }

    #[test]
    fn degenerate_audio() {
        let cfg = BeatConfig::default();
        assert_eq!(
            analyze_beats(&mono(SR, vec![]), &cfg),
            Err(AiError::EmptyAudio)
        );
        let short = analyze_beats(&mono(SR, vec![0.1; 10]), &cfg).unwrap();
        assert!(short.beats.is_empty());
        let one_click = {
            let mut x = vec![0.0; SR as usize];
            add_click(&mut x, 0.5, 0.8);
            analyze_beats(&mono(SR, x), &cfg).unwrap()
        };
        assert!(one_click.beats.len() <= 2);
    }

    #[test]
    fn low_sample_rate_works() {
        let mut x = vec![0.0f32; 8000 * 12];
        let mut t = 0.2;
        while t < 11.0 {
            let s = (t * 8000.0) as usize;
            for j in 0..40 {
                x[s + j] = 0.8 * (-(j as f32) / 8.0).exp() * if j % 2 == 0 { 1.0 } else { -1.0 };
            }
            t += 0.5;
        }
        let a = analyze_beats(
            &Audio::from_interleaved(8000, 1, x).unwrap(),
            &BeatConfig::default(),
        )
        .unwrap();
        assert!((a.bpm.unwrap() - 120.0).abs() < 1.2);
    }

    #[test]
    fn config_validation() {
        let (audio, _) = click_track(120.0, 3.0, 0.2);
        let bad = |f: fn(&mut BeatConfig)| {
            let mut c = BeatConfig::default();
            f(&mut c);
            analyze_beats(&audio, &c).is_err()
        };
        assert!(bad(|c| c.window_secs = 0.0));
        assert!(bad(|c| c.hop_secs = 1.0));
        assert!(bad(|c| c.min_bpm = 1.0));
        assert!(bad(|c| c.max_bpm = 30.0));
        assert!(bad(|c| c.prior_bpm = f64::NAN));
        assert!(bad(|c| c.prior_octaves = 0.0));
        assert!(bad(|c| c.tightness = -1.0));
        assert!(bad(|c| c.onset_delta = f64::INFINITY));
        assert!(bad(|c| c.min_confidence = 2.0));
    }

    #[test]
    fn markers_choose_the_strongest_downbeat_phase() {
        let beats: Vec<Beat> = (0..8)
            .map(|i| Beat {
                time: Ticks(i * 100),
                strength: if i % 4 == 2 { 3.0 } else { 1.0 },
            })
            .collect();
        let a = BeatAnalysis {
            bpm: Some(120.0),
            confidence: 1.0,
            beats,
            onsets: vec![],
        };
        let m = beat_markers(&a, 4);
        assert_eq!(m.len(), 8);
        assert!(m[2].is_downbeat && m[6].is_downbeat);
        assert_eq!(m[3].beat_in_bar, 1);
        assert_eq!(m[0].beat_in_bar, 2);
        assert!(beat_markers(&a, 0).iter().all(|b| b.is_downbeat));
    }

    #[test]
    fn local_tempo_follows_a_tempo_change() {
        let sr = f64::from(SR);
        let mut x = vec![0.0f32; 24 * SR as usize];
        let mut t = 0.2;
        while t < 11.8 {
            add_click(&mut x, t, 0.8);
            t += 0.5;
        }
        let mut t = 12.0;
        while t < 23.5 {
            add_click(&mut x, t, 0.8);
            t += 60.0 / 150.0;
        }
        let _ = sr;
        let curve = local_tempo(&mono(SR, x), &BeatConfig::default(), 6.0, 6.0).unwrap();
        assert!(curve.len() >= 3);
        assert!((curve[0].1 - 120.0).abs() < 3.0, "{curve:?}");
        assert!((curve.last().unwrap().1 - 150.0).abs() < 3.0, "{curve:?}");
        let (audio, _) = click_track(120.0, 3.0, 0.2);
        assert!(local_tempo(&audio, &BeatConfig::default(), 0.1, 1.0).is_err());
        assert!(local_tempo(&audio, &BeatConfig::default(), 2.0, 0.0).is_err());
    }

    #[test]
    fn autocorrelation_basics() {
        let x: Vec<f64> = (0..100)
            .map(|i| if i % 10 == 0 { 1.0 } else { 0.0 })
            .collect();
        let ac = autocorrelation(&x, 20);
        assert!(ac[10] > ac[5] && ac[20] > ac[15]);
        assert_eq!(autocorrelation(&[], 3), vec![0.0; 4]);
        assert_eq!(autocorrelation(&[1.0, 2.0], 5)[4], 0.0);
    }

    #[test]
    fn deterministic() {
        let (audio, _) = click_track(133.0, 10.0, 0.1);
        let a = analyze_beats(&audio, &BeatConfig::default()).unwrap();
        let b = analyze_beats(&audio, &BeatConfig::default()).unwrap();
        assert_eq!(a, b);
    }
}
