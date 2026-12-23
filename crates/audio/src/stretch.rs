//! Pitch-preserving time stretch (WSOLA) and pitch shift.
//!
//! WSOLA (waveform-similarity overlap-add): the input is cut into Hann-windowed segments of
//! `N` frames whose starts are `rate * N/2` frames apart on average; each segment is nudged by up
//! to half a hop so it lines up (by normalised cross-correlation on a mono guide signal) with the
//! natural continuation of the previous one, then segments are overlap-added every `N/2` output
//! frames. Periodic Hann windows at 50 % overlap sum to exactly one, so a rate of 1 reproduces the
//! input and levels stay constant at any rate. All channels share the alignment, which keeps the
//! stereo image intact.
//!
//! Output length is exactly `round(frames / rate)`. Pitch shifting stretches by the pitch ratio
//! and then resamples by its inverse, so the length is unchanged.

use crate::error::{AudioError, Result, invalid};
use crate::resample::{Quality, resample_by_ratio};
use crate::units::semitones_to_ratio;
use reframe_frame::Audio;

/// Slowest and fastest supported stretch rate (output duration = input / rate).
pub const MIN_RATE: f64 = 0.25;
pub const MAX_RATE: f64 = 4.0;
/// Largest pitch shift in either direction, in semitones.
pub const MAX_SEMITONES: f64 = 24.0;
/// Longest input, in samples, that the offline stretcher will take.
pub const MAX_STRETCH_SAMPLES: usize = 1 << 30;

/// Decimation factor of the coarse alignment search.
const DECIM: usize = 4;

fn window_len(sample_rate: u32) -> usize {
    // About 42 ms, a power of two, at least 256 so the decimated search has material to work on.
    let target = (f64::from(sample_rate) * 0.042) as usize;
    target.next_power_of_two().clamp(256, 4096)
}

fn check_rate_arg(rate: f64) -> Result<()> {
    if rate.is_finite() && (MIN_RATE..=MAX_RATE).contains(&rate) {
        Ok(())
    } else {
        Err(invalid("rate", "stretch rate must be within 0.25 to 4.0"))
    }
}

/// Mono guide signal: the (sanitised) channel average, zero-extended on both sides.
struct Guide {
    mono: Vec<f32>,
    coarse: Vec<f32>,
}

impl Guide {
    fn new(samples: &[f32], channels: usize) -> Guide {
        let mono: Vec<f32> = samples
            .chunks_exact(channels)
            .map(|f| {
                f.iter()
                    .map(|&s| if s.is_finite() { s } else { 0.0 })
                    .sum::<f32>()
                    / channels as f32
            })
            .collect();
        let coarse = mono
            .chunks(DECIM)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect();
        Guide { mono, coarse }
    }

    #[inline]
    fn at(v: &[f32], i: i64) -> f32 {
        if i < 0 {
            0.0
        } else {
            v.get(i as usize).copied().unwrap_or(0.0)
        }
    }

    /// Normalised correlation of `target` (the continuation) with `v` at `pos`.
    fn score(v: &[f32], target: &[f32], pos: i64) -> f64 {
        let (mut dot, mut energy) = (0.0f64, 0.0f64);
        for (j, &t) in target.iter().enumerate() {
            let c = f64::from(Guide::at(v, pos + j as i64));
            dot += c * f64::from(t);
            energy += c * c;
        }
        dot / (energy + 1e-9).sqrt()
    }

    /// Best start position in `ideal - tol ..= ideal + tol` for a segment that should continue
    /// the waveform in `self.mono[cont .. cont + overlap]`.
    fn best(&self, cont: i64, ideal: i64, tol: i64, overlap: usize) -> i64 {
        let target_fine: Vec<f32> = (0..overlap as i64)
            .map(|j| Guide::at(&self.mono, cont + j))
            .collect();
        // Coarse pass.
        let d = DECIM as i64;
        let target_coarse: Vec<f32> = target_fine
            .chunks(DECIM)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect();
        let (lo_c, hi_c) = ((ideal - tol).div_euclid(d), (ideal + tol).div_euclid(d));
        let mut best_c = ideal.div_euclid(d);
        let mut best_score = f64::NEG_INFINITY;
        for p in lo_c..=hi_c {
            // Prefer candidates nearer the ideal position on ties by tiny bias.
            let s = Guide::score(&self.coarse, &target_coarse, p)
                - 1e-9 * ((p * d - ideal).abs() as f64);
            if s > best_score {
                best_score = s;
                best_c = p;
            }
        }
        // Fine pass around the coarse winner.
        let centre = best_c * d;
        let mut best = centre.clamp(ideal - tol, ideal + tol);
        let mut best_fine = f64::NEG_INFINITY;
        for p in (centre - d)..=(centre + d) {
            if p < ideal - tol || p > ideal + tol {
                continue;
            }
            let s = Guide::score(&self.mono, &target_fine, p) - 1e-9 * ((p - ideal).abs() as f64);
            if s > best_fine {
                best_fine = s;
                best = p;
            }
        }
        best
    }
}

/// Stretch `audio` so it plays `rate` times as fast without changing its pitch: `rate` 2 halves
/// the duration, 0.5 doubles it. `rate` must be within `0.25..=4`. The output has exactly
/// `round(frames / rate)` frames and the input's format; NaN/inf input samples are treated as 0.
pub fn time_stretch(audio: &Audio, rate: f64) -> Result<Audio> {
    check_rate_arg(rate)?;
    let ch = usize::from(audio.channels());
    let frames = audio.frames();
    if frames.saturating_mul(ch) > MAX_STRETCH_SAMPLES {
        return Err(AudioError::TooLong {
            frames: frames as u64,
        });
    }
    let out_frames = (frames as f64 / rate).round() as usize;
    if out_frames == 0 || frames == 0 {
        return Ok(Audio::silence(audio.sample_rate(), audio.channels(), 0)?);
    }
    if (rate - 1.0).abs() < f64::EPSILON {
        return Ok(sanitised(audio));
    }

    stretch(audio, out_frames, |out| (out as f64 * rate).round() as i64)
}

/// Like [`time_stretch`] with a rate that changes along the way: the result is `out_frames` long
/// and plays, at output frame `n`, what `audio` has around frame `source_at(n)`. Any rate goes; the
/// pitch is kept. `source_at` must not decrease and is also asked about a few frames before 0.
pub fn time_stretch_along(
    audio: &Audio,
    out_frames: usize,
    source_at: impl Fn(i64) -> i64,
) -> Result<Audio> {
    let ch = usize::from(audio.channels());
    let frames = audio.frames().max(out_frames);
    if frames.saturating_mul(ch) > MAX_STRETCH_SAMPLES {
        return Err(AudioError::TooLong {
            frames: frames as u64,
        });
    }
    if audio.frames() == 0 || out_frames == 0 {
        return Ok(Audio::silence(
            audio.sample_rate(),
            audio.channels(),
            out_frames,
        )?);
    }
    stretch(audio, out_frames, source_at)
}

fn stretch(audio: &Audio, out_frames: usize, source_at: impl Fn(i64) -> i64) -> Result<Audio> {
    let ch = usize::from(audio.channels());
    let frames = audio.frames();
    let n = window_len(audio.sample_rate());
    let hs = n / 2;
    let window = crate::fft::hann(n);
    let guide = Guide::new(audio.samples(), ch);
    let tol = (hs / 2) as i64;
    let src = audio.samples();

    // Output positions run from -hs so the first window's rising half falls before frame 0.
    let segments = out_frames.div_ceil(hs) + 1;
    let mut acc = vec![0.0f64; (out_frames + 2 * n) * ch];
    let mut prev: Option<i64> = None;
    for k in 0..segments {
        let ideal = source_at((k as i64 - 1) * hs as i64);
        let pos = match prev {
            None => ideal,
            Some(p) => guide.best(p + hs as i64, ideal, tol, hs),
        };
        prev = Some(pos);
        let out_start = k * hs; // = (k - 1) * hs + hs of padding at the buffer's front
        for (j, &w) in window.iter().enumerate() {
            let at = pos + j as i64;
            if at < 0 || at as usize >= frames {
                continue;
            }
            let dst = (out_start + j) * ch;
            let s = at as usize * ch;
            for c in 0..ch {
                let x = src[s + c];
                if x.is_finite() {
                    acc[dst + c] += w * f64::from(x);
                }
            }
        }
    }
    let skip = hs * ch;
    let samples: Vec<f32> = acc[skip..skip + out_frames * ch]
        .iter()
        .map(|&v| v as f32)
        .collect();
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        samples,
    )?)
}

fn sanitised(audio: &Audio) -> Audio {
    let mut out = audio.clone();
    for s in out.samples_mut() {
        if !s.is_finite() {
            *s = 0.0;
        }
    }
    out
}

/// Shift the pitch of `audio` by `semitones` (within +-24) without changing its duration.
/// Zero returns a sanitised copy. The result has exactly the input's length and format.
pub fn pitch_shift(audio: &Audio, semitones: f64, quality: Quality) -> Result<Audio> {
    if !(semitones.is_finite() && semitones.abs() <= MAX_SEMITONES) {
        return Err(invalid(
            "semitones",
            "pitch shift must be within +-24 semitones",
        ));
    }
    if semitones == 0.0 {
        return Ok(sanitised(audio));
    }
    let ratio = semitones_to_ratio(semitones);
    let frames = audio.frames();
    if frames == 0 {
        return Ok(audio.clone());
    }
    // Slow the material down by `ratio` (longer), then play it back `ratio` times faster.
    let stretch = (1.0 / ratio).clamp(MIN_RATE, MAX_RATE);
    let stretched = time_stretch(audio, stretch)?;
    let mut samples = resample_by_ratio(stretched.samples(), audio.channels(), stretch, quality)?;
    samples.resize(frames * usize::from(audio.channels()), 0.0);
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        samples,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fft::dominant_frequency;
    use std::f64::consts::PI;

    fn sine(freq: f64, rate: u32, secs: f64, ch: u16) -> Audio {
        let n = (secs * f64::from(rate)) as usize;
        let mut s = Vec::with_capacity(n * usize::from(ch));
        for i in 0..n {
            let v = (0.5 * (2.0 * PI * freq * i as f64 / f64::from(rate)).sin()) as f32;
            for _ in 0..ch {
                s.push(v);
            }
        }
        Audio::from_interleaved(rate, ch, s).unwrap()
    }

    fn rms(s: &[f32]) -> f64 {
        (s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / s.len().max(1) as f64).sqrt()
    }

    fn mono_mid(a: &Audio) -> Vec<f32> {
        let ch = usize::from(a.channels());
        let f = a.frames();
        a.samples()[f / 4 * ch..f * 3 / 4 * ch]
            .chunks(ch)
            .map(|c| c[0])
            .collect()
    }

    #[test]
    fn length_is_input_over_rate() {
        let a = sine(440.0, 48_000, 1.0, 1);
        for &rate in &[0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.3, 4.0] {
            let out = time_stretch(&a, rate).unwrap();
            let want = (48_000.0 / rate).round();
            assert!(
                (out.frames() as f64 - want).abs() <= 1.0,
                "{rate}: {}",
                out.frames()
            );
            assert_eq!((out.sample_rate(), out.channels()), (48_000, 1));
        }
    }

    #[test]
    fn pitch_is_preserved() {
        let a = sine(440.0, 48_000, 2.0, 1);
        for &rate in &[0.25, 0.5, 0.8, 1.25, 2.0, 4.0] {
            let out = time_stretch(&a, rate).unwrap();
            let f = dominant_frequency(&mono_mid(&out), 48_000).unwrap();
            assert!((f - 440.0).abs() < 4.0, "rate {rate}: {f}");
        }
    }

    #[test]
    fn energy_is_preserved_and_finite() {
        let a = sine(220.0, 44_100, 2.0, 2);
        let want = rms(a.samples());
        for &rate in &[0.5, 0.9, 1.1, 2.0, 3.0] {
            let out = time_stretch(&a, rate).unwrap();
            assert!(out.samples().iter().all(|v| v.is_finite()));
            let got = rms(&out.samples()[out.samples().len() / 4..out.samples().len() * 3 / 4]);
            assert!(
                (got - want).abs() / want < 0.08,
                "rate {rate}: {got} vs {want}"
            );
        }
    }

    #[test]
    fn rate_one_is_identity() {
        let a = sine(300.0, 16_000, 0.5, 2);
        assert_eq!(time_stretch(&a, 1.0).unwrap(), a);
        let mut bad = a.clone();
        bad.samples_mut()[3] = f32::NAN;
        let out = time_stretch(&bad, 1.0).unwrap();
        assert_eq!(out.samples()[3], 0.0);
    }

    #[test]
    fn stereo_channels_stay_aligned() {
        // Left carries the tone, right the inverted tone: after stretching they must still cancel.
        let m = sine(500.0, 48_000, 1.0, 1);
        let s: Vec<f32> = m.samples().iter().flat_map(|&v| [v, -v]).collect();
        let a = Audio::from_interleaved(48_000, 2, s).unwrap();
        let out = time_stretch(&a, 1.7).unwrap();
        for f in out.samples().chunks(2) {
            assert!((f[0] + f[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn hostile_input() {
        let a = sine(440.0, 48_000, 0.2, 1);
        for bad in [
            0.0,
            -1.0,
            0.24,
            4.01,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert!(time_stretch(&a, bad).is_err(), "{bad}");
        }
        let empty = Audio::silence(48_000, 1, 0).unwrap();
        assert_eq!(time_stretch(&empty, 2.0).unwrap().frames(), 0);
        let one = Audio::from_interleaved(48_000, 1, vec![0.5]).unwrap();
        assert_eq!(time_stretch(&one, 4.0).unwrap().frames(), 0);
        assert_eq!(time_stretch(&one, 0.5).unwrap().frames(), 2);
        let junk = Audio::from_interleaved(
            48_000,
            1,
            (0..5000)
                .map(|i| [f32::NAN, f32::INFINITY, 1e30, -1e30, 0.1][i % 5])
                .collect(),
        )
        .unwrap();
        let out = time_stretch(&junk, 0.7).unwrap();
        assert!(out.samples().iter().all(|v| v.is_finite()));
        // Tiny sample rates still work.
        let low = Audio::from_interleaved(100, 1, vec![0.1; 500]).unwrap();
        assert_eq!(time_stretch(&low, 2.0).unwrap().frames(), 250);
    }

    #[test]
    fn silence_stays_silent() {
        let a = Audio::silence(48_000, 2, 20_000).unwrap();
        let out = time_stretch(&a, 0.6).unwrap();
        assert!(out.samples().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn pitch_shift_moves_frequency_and_keeps_length() {
        let a = sine(440.0, 48_000, 2.0, 1);
        for &st in &[-12.0, -5.0, 3.0, 7.0, 12.0] {
            let out = pitch_shift(&a, st, Quality::Medium).unwrap();
            assert_eq!(out.frames(), a.frames());
            let want = 440.0 * semitones_to_ratio(st);
            let f = dominant_frequency(&mono_mid(&out), 48_000).unwrap();
            assert!((f - want).abs() / want < 0.01, "{st}: {f} vs {want}");
            assert!(out.samples().iter().all(|v| v.is_finite() && v.abs() < 1.0));
        }
    }

    #[test]
    fn pitch_shift_beyond_stretch_range_and_edges() {
        let a = sine(300.0, 48_000, 1.0, 2);
        // +-24 semitones is a ratio of 4: the stretch hits its limits exactly.
        for st in [-24.0, 24.0] {
            let out = pitch_shift(&a, st, Quality::Fast).unwrap();
            assert_eq!(out.frames(), a.frames());
            assert_eq!(out.channels(), 2);
        }
        assert_eq!(pitch_shift(&a, 0.0, Quality::High).unwrap(), a);
        for bad in [24.1, -25.0, f64::NAN, f64::INFINITY] {
            assert!(pitch_shift(&a, bad, Quality::Fast).is_err());
        }
        let empty = Audio::silence(48_000, 1, 0).unwrap();
        assert_eq!(pitch_shift(&empty, 5.0, Quality::Fast).unwrap().frames(), 0);
        let tiny = Audio::from_interleaved(48_000, 1, vec![0.2; 10]).unwrap();
        assert_eq!(pitch_shift(&tiny, 5.0, Quality::Fast).unwrap().frames(), 10);
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]
            #[test]
            fn never_panics_and_length_holds(
                samples in proptest::collection::vec(proptest::num::f32::ANY, 0..3000),
                rate in 0.25f64..=4.0,
                ch in 1u16..=2,
            ) {
                let n = samples.len() / usize::from(ch) * usize::from(ch);
                let a = Audio::from_interleaved(8000, ch, samples[..n].to_vec()).unwrap();
                let out = time_stretch(&a, rate).unwrap();
                let want = (a.frames() as f64 / rate).round();
                prop_assert!((out.frames() as f64 - want).abs() <= 1.0);
                prop_assert!(out.samples().iter().all(|v| v.is_finite()));
            }
        }
    }
}
