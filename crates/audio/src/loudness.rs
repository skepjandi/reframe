//! Loudness measurement per ITU-R BS.1770-4 and EBU R128 / Tech 3341 / Tech 3342, in-house.
//!
//! * K-weighting: a high-shelf "pre-filter" followed by the RLB high-pass, derived from the
//!   analogue prototype parameters so it is valid at any sample rate (at 48 kHz it reproduces the
//!   BS.1770 table coefficients; tested).
//! * Channel weights: 1.0 for L, R, C; 1.41 (+1.5 dB) for the surrounds; LFE excluded. 1, 2, 6
//!   (5.1) and 8 (7.1) channels use the standard layouts; any other count weights all channels 1.
//! * Gating: 400 ms blocks at 75 % overlap, absolute gate -70 LUFS, relative gate -10 LU.
//! * Loudness range: 3 s short-term values every 100 ms, absolute gate -70 LUFS, relative gate
//!   -20 LU, 10th to 95th percentile (linear interpolation).
//! * True peak: 4x (rate < 96 kHz) or 2x (< 192 kHz) polyphase windowed-sinc oversampling.
//!
//! The 100 ms step is `round(rate / 10)` frames; it is exact for rates divisible by 10 (all the
//! usual ones). A trailing partial 100 ms step is ignored, as the standards do.

use crate::dsp::biquad::{Biquad, BiquadCoeffs};
use crate::error::{AudioError, Result, check_channels, check_rate, invalid};
use reframe_frame::Audio;
use std::f64::consts::PI;

const ABS_GATE_LUFS: f64 = -70.0;
const OFFSET: f64 = -0.691;

/// Convert a mean K-weighted energy to LUFS.
fn energy_to_lufs(e: f64) -> f64 {
    if e <= 0.0 {
        f64::NEG_INFINITY
    } else {
        OFFSET + 10.0 * e.log10()
    }
}

/// The two K-weighting stages for `sample_rate`.
pub fn k_weighting(sample_rate: u32) -> Result<(BiquadCoeffs, BiquadCoeffs)> {
    check_rate(sample_rate)?;
    let fs = f64::from(sample_rate);
    // Stage 1: high shelf, +4 dB above ~1.7 kHz.
    let (f0, g, q) = (
        1_681.974_450_955_533,
        3.999_843_853_973_347,
        0.707_175_236_955_419_6,
    );
    let k = (PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = BiquadCoeffs {
        b0: (vh + vb * k / q + k * k) / a0,
        b1: 2.0 * (k * k - vh) / a0,
        b2: (vh - vb * k / q + k * k) / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
    };
    // Stage 2: RLB high-pass at ~38 Hz.
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let rlb = BiquadCoeffs {
        b0: 1.0,
        b1: -2.0,
        b2: 1.0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
    };
    Ok((shelf, rlb))
}

fn channel_weights(channels: u16) -> Vec<f64> {
    const S: f64 = 1.41;
    match channels {
        6 => vec![1.0, 1.0, 1.0, 0.0, S, S],
        8 => vec![1.0, 1.0, 1.0, 0.0, S, S, S, S],
        n => vec![1.0; usize::from(n)],
    }
}

/// Windowed-sinc fractional-delay interpolator for true-peak detection.
#[derive(Debug, Clone)]
struct TruePeak {
    /// `phases - 1` rows (phase 0 is the sample itself) of 12 taps for `x[n-5..=n+6]`.
    taps: Vec<[f64; 12]>,
    hist: Vec<[f32; 12]>,
    peak: f64,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

impl TruePeak {
    fn new(sample_rate: u32, channels: usize) -> TruePeak {
        let factor = if sample_rate < 96_000 {
            4
        } else if sample_rate < 192_000 {
            2
        } else {
            1
        };
        let beta = 7.0;
        let norm = bessel_i0(beta);
        let taps = (1..factor)
            .map(|p| {
                let phi = f64::from(p) / f64::from(factor);
                let mut row = [0.0; 12];
                for (i, t) in row.iter_mut().enumerate() {
                    let d = phi - (i as f64 - 5.0);
                    let sinc = if d == 0.0 {
                        1.0
                    } else {
                        (PI * d).sin() / (PI * d)
                    };
                    let w = bessel_i0(beta * (1.0 - (d / 6.0).powi(2)).max(0.0).sqrt()) / norm;
                    *t = sinc * w;
                }
                row
            })
            .collect();
        TruePeak {
            taps,
            hist: vec![[0.0; 12]; channels],
            peak: 0.0,
        }
    }

    #[inline]
    fn push(&mut self, ch: usize, x: f32) {
        let h = &mut self.hist[ch];
        h.copy_within(1.., 0);
        h[11] = x;
        // h[11] is x[m]; the centre sample n = m - 6 sits at h[5], so h[i] = x[n + i - 5].
        self.peak = self.peak.max(f64::from(h[5].abs()));
        for row in &self.taps {
            let v: f64 = row
                .iter()
                .zip(h.iter())
                .map(|(t, &s)| t * f64::from(s))
                .sum();
            self.peak = self.peak.max(v.abs());
        }
    }
}

/// Everything a loudness measurement produces.
#[derive(Debug, Clone, PartialEq)]
pub struct LoudnessReport {
    /// Gated programme loudness; `None` when no block passes the gates (silence, or < 400 ms).
    pub integrated_lufs: Option<f64>,
    pub max_momentary_lufs: Option<f64>,
    pub max_short_term_lufs: Option<f64>,
    /// Loudness range in LU; `None` when fewer than one gated short-term value exists.
    pub range_lu: Option<f64>,
    /// Maximum true peak in dBTP (`-inf` for silence).
    pub true_peak_dbtp: f64,
    /// Maximum sample peak in dBFS (`-inf` for silence).
    pub sample_peak_db: f64,
}

/// Streaming BS.1770 meter.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    channels: usize,
    weights: Vec<f64>,
    stage1: Biquad,
    stage2: Biquad,
    sub_len: usize,
    acc: Vec<f64>,
    filled: usize,
    subs: Vec<f64>,
    true_peak: TruePeak,
    sample_peak: f64,
}

impl LoudnessMeter {
    pub fn new(sample_rate: u32, channels: u16) -> Result<LoudnessMeter> {
        check_channels(channels)?;
        let (s1, s2) = k_weighting(sample_rate)?;
        let ch = usize::from(channels);
        Ok(LoudnessMeter {
            channels: ch,
            weights: channel_weights(channels),
            stage1: Biquad::new(s1, channels)?,
            stage2: Biquad::new(s2, channels)?,
            sub_len: ((f64::from(sample_rate) / 10.0).round() as usize).max(1),
            acc: vec![0.0; ch],
            filled: 0,
            subs: Vec::new(),
            true_peak: TruePeak::new(sample_rate, ch),
            sample_peak: 0.0,
        })
    }

    /// Feed interleaved samples (non-finite samples count as silence).
    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(AudioError::BadBufferLength {
                len: samples.len(),
                channels: self.channels as u16,
            });
        }
        for frame in samples.chunks_exact(self.channels) {
            for (c, &raw) in frame.iter().enumerate() {
                let x = if raw.is_finite() { raw } else { 0.0 };
                self.sample_peak = self.sample_peak.max(f64::from(x.abs()));
                self.true_peak.push(c, x);
                let y = self
                    .stage2
                    .tick_f64(c, self.stage1.tick_f64(c, f64::from(x)));
                self.acc[c] += y * y;
            }
            self.filled += 1;
            if self.filled == self.sub_len {
                let e: f64 = self
                    .acc
                    .iter()
                    .zip(&self.weights)
                    .map(|(a, w)| a * w)
                    .sum::<f64>()
                    / self.sub_len as f64;
                self.subs.push(e);
                self.acc.fill(0.0);
                self.filled = 0;
            }
        }
        Ok(())
    }

    /// Push six frames of silence so the true-peak interpolator sees the signal's tail.
    fn flush_true_peak(&mut self) {
        for _ in 0..6 {
            for c in 0..self.channels {
                self.true_peak.push(c, 0.0);
            }
        }
    }

    fn window_energy(&self, n: usize, end: usize) -> f64 {
        self.subs[end - n..end].iter().sum::<f64>() / n as f64
    }

    /// Momentary loudness (last 400 ms) so far.
    pub fn momentary_lufs(&self) -> Option<f64> {
        (self.subs.len() >= 4).then(|| energy_to_lufs(self.window_energy(4, self.subs.len())))
    }

    /// Short-term loudness (last 3 s) so far.
    pub fn short_term_lufs(&self) -> Option<f64> {
        (self.subs.len() >= 30).then(|| energy_to_lufs(self.window_energy(30, self.subs.len())))
    }

    /// Frames fed so far, in whole 100 ms steps.
    pub fn steps(&self) -> usize {
        self.subs.len()
    }

    /// The final report. Call after the last `push`.
    pub fn report(&mut self) -> LoudnessReport {
        self.flush_true_peak();
        let n = self.subs.len();
        let blocks: Vec<f64> = (4..=n).map(|e| self.window_energy(4, e)).collect();
        let shorts: Vec<f64> = (30..=n).map(|e| self.window_energy(30, e)).collect();
        let max_of = |v: &[f64]| {
            v.iter()
                .map(|&e| energy_to_lufs(e))
                .fold(None, |m: Option<f64>, l| Some(m.map_or(l, |m| m.max(l))))
        };
        LoudnessReport {
            integrated_lufs: integrated(&blocks),
            max_momentary_lufs: max_of(&blocks),
            max_short_term_lufs: max_of(&shorts),
            range_lu: range(&shorts),
            true_peak_dbtp: to_db(self.true_peak.peak.max(self.sample_peak)),
            sample_peak_db: to_db(self.sample_peak),
        }
    }
}

fn to_db(lin: f64) -> f64 {
    if lin <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * lin.log10()
    }
}

fn mean_energy_above(values: &[f64], gate_lufs: f64) -> Option<(f64, Vec<f64>)> {
    let kept: Vec<f64> = values
        .iter()
        .copied()
        .filter(|&e| energy_to_lufs(e) > gate_lufs)
        .collect();
    if kept.is_empty() {
        None
    } else {
        Some((kept.iter().sum::<f64>() / kept.len() as f64, kept))
    }
}

fn integrated(blocks: &[f64]) -> Option<f64> {
    let (mean, _) = mean_energy_above(blocks, ABS_GATE_LUFS)?;
    let relative = energy_to_lufs(mean) - 10.0;
    let (final_mean, _) = mean_energy_above(blocks, relative)?;
    Some(energy_to_lufs(final_mean))
}

fn range(shorts: &[f64]) -> Option<f64> {
    let (mean, _) = mean_energy_above(shorts, ABS_GATE_LUFS)?;
    let relative = energy_to_lufs(mean) - 20.0;
    let (_, kept) = mean_energy_above(shorts, relative)?;
    let mut l: Vec<f64> = kept.into_iter().map(energy_to_lufs).collect();
    l.sort_by(f64::total_cmp);
    let pct = |p: f64| {
        let pos = p * (l.len() - 1) as f64;
        let (lo, frac) = (pos.floor() as usize, pos.fract());
        let hi = (lo + 1).min(l.len() - 1);
        l[lo] + (l[hi] - l[lo]) * frac
    };
    Some(pct(0.95) - pct(0.10))
}

/// Measure a whole clip.
pub fn measure(audio: &Audio) -> Result<LoudnessReport> {
    let mut m = LoudnessMeter::new(audio.sample_rate(), audio.channels())?;
    m.push(audio.samples())?;
    Ok(m.report())
}

/// Result of [`normalize_to`].
#[derive(Debug, Clone, PartialEq)]
pub struct Normalized {
    pub audio: Audio,
    pub measured_lufs: f64,
    /// Gain that was applied.
    pub gain_db: f64,
    /// True when the true-peak ceiling reduced the gain below what the target asked for.
    pub peak_limited: bool,
}

/// Gain (dB) that moves `report`'s integrated loudness to `target_lufs`, reduced if needed so the
/// true peak stays at or below `ceiling_dbtp`. Returns `(gain_db, peak_limited)`.
pub fn gain_for_target(
    report: &LoudnessReport,
    target_lufs: f64,
    ceiling_dbtp: Option<f64>,
) -> Result<(f64, bool)> {
    if !(target_lufs.is_finite() && (-70.0..=0.0).contains(&target_lufs)) {
        return Err(invalid("target_lufs", "must be finite, -70 to 0"));
    }
    let measured = report.integrated_lufs.ok_or(AudioError::Silent)?;
    let mut gain = target_lufs - measured;
    let mut limited = false;
    if let Some(c) = ceiling_dbtp {
        if !c.is_finite() || c > 6.0 {
            return Err(invalid("ceiling_dbtp", "must be finite and at most +6"));
        }
        let room = c - report.true_peak_dbtp;
        if gain > room {
            gain = room;
            limited = true;
        }
    }
    Ok((gain, limited))
}

/// Scale `audio` so its integrated loudness is `target_lufs` (for example -14 for streaming,
/// -23 for EBU R128 broadcast). With a `ceiling_dbtp` the gain never pushes the true peak above
/// it. Silent or too-short audio is an error. The result is not clipped; run the mixer's limiter
/// or [`crate::dsp::dynamics::Limiter`] afterwards if hard limits are needed.
pub fn normalize_to(
    audio: &Audio,
    target_lufs: f64,
    ceiling_dbtp: Option<f64>,
) -> Result<Normalized> {
    let report = measure(audio)?;
    let (gain_db, peak_limited) = gain_for_target(&report, target_lufs, ceiling_dbtp)?;
    let g = 10f64.powf(gain_db / 20.0) as f32;
    let samples = audio.samples().iter().map(|&s| s * g).collect();
    Ok(Normalized {
        audio: Audio::from_interleaved(audio.sample_rate(), audio.channels(), samples)?,
        measured_lufs: report.integrated_lufs.unwrap_or(f64::NEG_INFINITY),
        gain_db,
        peak_limited,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 48_000;

    fn tone(freq: f64, dbfs: f64, secs: f64, channels: u16) -> Audio {
        let amp = 10f64.powf(dbfs / 20.0);
        let n = (secs * f64::from(R)) as usize;
        let mut s = Vec::with_capacity(n * usize::from(channels));
        for i in 0..n {
            let v = (amp * (2.0 * PI * freq * i as f64 / f64::from(R)).sin()) as f32;
            for _ in 0..channels {
                s.push(v);
            }
        }
        Audio::from_interleaved(R, channels, s).unwrap()
    }

    fn concat(parts: &[Audio]) -> Audio {
        let ch = parts[0].channels();
        let s = parts
            .iter()
            .flat_map(|p| p.samples().iter().copied())
            .collect();
        Audio::from_interleaved(R, ch, s).unwrap()
    }

    #[test]
    fn k_weighting_matches_bs1770_table_at_48k() {
        let (shelf, rlb) = k_weighting(48_000).unwrap();
        assert!((shelf.b0 - 1.535_124_859_586_97).abs() < 1e-9);
        assert!((shelf.b1 + 2.691_696_189_406_38).abs() < 1e-9);
        assert!((shelf.b2 - 1.198_392_810_852_85).abs() < 1e-9);
        assert!((shelf.a1 + 1.690_659_293_182_41).abs() < 1e-9);
        assert!((shelf.a2 - 0.732_480_774_215_85).abs() < 1e-9);
        assert!((rlb.a1 + 1.990_047_454_833_98).abs() < 1e-9);
        assert!((rlb.a2 - 0.990_072_250_366_21).abs() < 1e-9);
        assert!(k_weighting(0).is_err());
        let (s44, _) = k_weighting(44_100).unwrap();
        assert!(s44.is_stable());
        // Combined response is about +0.7 dB at 997 Hz and strongly rolls off below 38 Hz.
        let total = |f: f64| shelf.magnitude_db(f, 48_000) + rlb.magnitude_db(f, 48_000);
        assert!((total(997.0) - 0.691).abs() < 0.01, "{}", total(997.0));
        assert!(total(10.0) < -20.0);
        assert!((total(10_000.0) - 4.0).abs() < 0.8);
    }

    #[test]
    fn full_scale_997hz_sine_known_values() {
        // BS.1770: a 0 dBFS 997 Hz sine in one channel measures -3.01 LKFS; both channels, 0.
        let mono = measure(&tone(997.0, 0.0, 10.0, 1)).unwrap();
        assert!(
            (mono.integrated_lufs.unwrap() + 3.01).abs() < 0.02,
            "{:?}",
            mono
        );
        let stereo = measure(&tone(997.0, 0.0, 10.0, 2)).unwrap();
        assert!(stereo.integrated_lufs.unwrap().abs() < 0.02);
        let delta = stereo.integrated_lufs.unwrap() - mono.integrated_lufs.unwrap();
        assert!((delta - 3.0103).abs() < 0.005, "{delta}");
        assert!(
            stereo.true_peak_dbtp.abs() < 0.1 && stereo.true_peak_dbtp >= stereo.sample_peak_db
        );
        assert!((stereo.sample_peak_db).abs() < 1e-6);
    }

    #[test]
    fn ebu_3341_style_levels() {
        // Tech 3341 test cases 1, 2: 1 kHz stereo sine at -23 and -33 dBFS read -23 / -33 LUFS.
        for level in [-23.0, -33.0] {
            let r = measure(&tone(1000.0, level, 20.0, 2)).unwrap();
            assert!((r.integrated_lufs.unwrap() - level).abs() < 0.1);
            assert!((r.max_momentary_lufs.unwrap() - level).abs() < 0.1);
            assert!((r.max_short_term_lufs.unwrap() - level).abs() < 0.1);
        }
    }

    #[test]
    fn absolute_and_relative_gates_remove_quiet_sections() {
        // Tech 3341 case 5 style: loud section interleaved with sections below the gates.
        let loud = tone(1000.0, -23.0, 10.0, 2);
        let quiet = tone(1000.0, -50.0, 10.0, 2);
        let r = measure(&concat(&[quiet.clone(), loud.clone(), quiet])).unwrap();
        // Blocks straddling a level change pass the relative gate and pull the mean down a little.
        assert!(
            (r.integrated_lufs.unwrap() + 23.0).abs() < 0.25,
            "{:?}",
            r.integrated_lufs
        );
        // Below the -70 LUFS absolute gate nothing counts at all.
        let r = measure(&tone(1000.0, -75.0, 10.0, 2)).unwrap();
        assert_eq!(r.integrated_lufs, None);
        // Quiet material mixed with silence still reads the programme level.
        let silent = Audio::silence(R, 2, 480_000).unwrap();
        let r = measure(&concat(&[silent, loud])).unwrap();
        assert!((r.integrated_lufs.unwrap() + 23.0).abs() < 0.1);
    }

    #[test]
    fn loudness_range_of_two_levels() {
        // 20 s at -20 and 20 s at -30 LUFS: LRA is the 10 LU spread (Tech 3342 case 2 style).
        let r = measure(&concat(&[
            tone(1000.0, -20.0, 20.0, 2),
            tone(1000.0, -30.0, 20.0, 2),
        ]))
        .unwrap();
        assert!((r.range_lu.unwrap() - 10.0).abs() < 0.3, "{:?}", r.range_lu);
        let steady = measure(&tone(1000.0, -23.0, 20.0, 2)).unwrap();
        assert!(steady.range_lu.unwrap().abs() < 0.05);
        assert_eq!(
            measure(&tone(1000.0, -23.0, 1.0, 2)).unwrap().range_lu,
            None
        );
    }

    #[test]
    fn surround_weighting_and_lfe() {
        let n = 10 * R as usize;
        let make = |ch: usize| {
            let mut s = vec![0.0f32; n * 6];
            for i in 0..n {
                s[i * 6 + ch] = (2.0 * PI * 1000.0 * i as f64 / f64::from(R)).sin() as f32;
            }
            Audio::from_interleaved(R, 6, s).unwrap()
        };
        let front = measure(&make(0)).unwrap().integrated_lufs.unwrap();
        let centre = measure(&make(2)).unwrap().integrated_lufs.unwrap();
        let surround = measure(&make(4)).unwrap().integrated_lufs.unwrap();
        assert!((front - centre).abs() < 1e-6);
        assert!(
            (surround - front - 1.49).abs() < 0.02,
            "{}",
            surround - front
        );
        assert_eq!(measure(&make(3)).unwrap().integrated_lufs, None);
        // 7.1: back surrounds weigh the same as side surrounds.
        let n8 = 5 * R as usize;
        let mut s = vec![0.0f32; n8 * 8];
        for i in 0..n8 {
            s[i * 8 + 6] = (2.0 * PI * 1000.0 * i as f64 / f64::from(R)).sin() as f32;
        }
        let back = measure(&Audio::from_interleaved(R, 8, s).unwrap())
            .unwrap()
            .integrated_lufs
            .unwrap();
        assert!((back - surround).abs() < 0.01);
        // Odd layouts weigh every channel at 1.
        let tri =
            Audio::from_interleaved(R, 3, tone(1000.0, -20.0, 5.0, 3).into_samples()).unwrap();
        let three = measure(&tri).unwrap().integrated_lufs.unwrap();
        let two = measure(&tone(1000.0, -20.0, 5.0, 2))
            .unwrap()
            .integrated_lufs
            .unwrap();
        assert!((three - two - 1.76).abs() < 0.02);
    }

    #[test]
    fn true_peak_exceeds_sample_peak_for_intersample_peaks() {
        // fs/4 sine sampled 45 degrees off its crest: samples are +-0.7071, true peak is 1.0.
        let s: Vec<f32> = (0..4800)
            .map(|i| (PI / 2.0 * i as f64 + PI / 4.0).sin() as f32)
            .collect();
        let r = measure(&Audio::from_interleaved(R, 1, s).unwrap()).unwrap();
        assert!((r.sample_peak_db + 3.01).abs() < 0.01);
        assert!(r.true_peak_dbtp.abs() < 0.2, "{}", r.true_peak_dbtp);
        // 96 kHz uses 2x oversampling, 192 kHz none.
        for rate in [96_000u32, 192_000] {
            let s: Vec<f32> = (0..4000)
                .map(|i| (0.5 * (2.0 * PI * 1000.0 * f64::from(i) / f64::from(rate)).sin()) as f32)
                .collect();
            let a = Audio::from_interleaved(rate, 1, s).unwrap();
            let tp = measure(&a).unwrap().true_peak_dbtp;
            assert!((tp + 6.02).abs() < 0.1, "{rate}: {tp}");
        }
    }

    #[test]
    fn streaming_values_and_chunk_invariance() {
        let a = tone(1000.0, -23.0, 5.0, 2);
        let whole = measure(&a).unwrap();
        let mut m = LoudnessMeter::new(R, 2).unwrap();
        assert_eq!(m.momentary_lufs(), None);
        assert_eq!(m.short_term_lufs(), None);
        for c in a.samples().chunks(2 * 777) {
            m.push(c).unwrap();
        }
        assert_eq!(m.steps(), 50);
        assert!((m.momentary_lufs().unwrap() + 23.0).abs() < 0.1);
        assert!((m.short_term_lufs().unwrap() + 23.0).abs() < 0.1);
        let split = m.report();
        assert!((split.integrated_lufs.unwrap() - whole.integrated_lufs.unwrap()).abs() < 1e-9);
        assert!(m.push(&[0.0; 3]).is_err());
    }

    #[test]
    fn hostile_input() {
        assert!(LoudnessMeter::new(0, 2).is_err());
        assert!(LoudnessMeter::new(R, 0).is_err());
        let a = Audio::from_interleaved(R, 1, vec![f32::NAN; 48_000]).unwrap();
        let r = measure(&a).unwrap();
        assert_eq!(r.integrated_lufs, None);
        assert_eq!(r.true_peak_dbtp, f64::NEG_INFINITY);
        let e = measure(&Audio::silence(R, 1, 0).unwrap()).unwrap();
        assert_eq!(e.max_momentary_lufs, None);
        let big = Audio::from_interleaved(R, 1, vec![1e30; 48_000]).unwrap();
        assert!(measure(&big).unwrap().integrated_lufs.is_some());
        // Very odd sample rates still work.
        let odd = Audio::from_interleaved(11_025, 1, vec![0.1; 11_025]).unwrap();
        assert!(measure(&odd).is_ok());
    }

    #[test]
    fn normalize_hits_target_and_respects_ceiling() {
        let a = tone(1000.0, -30.0, 10.0, 2);
        let n = normalize_to(&a, -23.0, None).unwrap();
        assert!((n.measured_lufs + 30.0).abs() < 0.1);
        assert!((n.gain_db - 7.0).abs() < 0.1 && !n.peak_limited);
        let after = measure(&n.audio).unwrap().integrated_lufs.unwrap();
        assert!((after + 23.0).abs() < 0.05);
        // -14 LUFS would need +16 dB (peak -14 dBFS); a -20 dBTP ceiling stops it at +10 dB.
        let lim = normalize_to(&a, -14.0, Some(-20.0)).unwrap();
        assert!(lim.peak_limited);
        let tp = measure(&lim.audio).unwrap().true_peak_dbtp;
        assert!((tp + 20.0).abs() < 0.05, "{tp}");
        // Cuts are never limited by the ceiling.
        let loud = tone(1000.0, -10.0, 10.0, 2);
        assert!(!normalize_to(&loud, -23.0, Some(-1.0)).unwrap().peak_limited);
    }

    #[test]
    fn normalize_errors() {
        let silent = Audio::silence(R, 2, 96_000).unwrap();
        assert_eq!(
            normalize_to(&silent, -23.0, None).unwrap_err(),
            AudioError::Silent
        );
        let a = tone(1000.0, -20.0, 2.0, 1);
        assert!(normalize_to(&a, f64::NAN, None).is_err());
        assert!(normalize_to(&a, 5.0, None).is_err());
        assert!(normalize_to(&a, -80.0, None).is_err());
        assert!(normalize_to(&a, -23.0, Some(f64::NAN)).is_err());
        assert!(normalize_to(&a, -23.0, Some(20.0)).is_err());
    }
}
