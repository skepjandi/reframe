//! Audio cleanup: noise reduction, hum removal, de-click, de-reverb and a voice-enhance chain.
//!
//! Every function takes a [`reframe_frame::Audio`] and returns a new one with the same sample
//! rate, channel count and length; the input is never modified. Non-finite input samples (NaN,
//! infinities) are treated as silence, so the output is always finite. Empty audio passes through
//! unchanged (analysis-only entry points say so in their docs). Channels are processed
//! independently except where a detector must stay linked (the voice-enhance gate and
//! compressor use the loudest channel so the stereo image does not wobble).
//!
//! * [`reduce_noise`] - STFT spectral gating. The noise profile is the mean power spectrum of a
//!   user-given range or of the quietest frames ([`estimate_noise_profile`]). The per-bin gain is
//!   a power-subtraction mask smoothed across frequency and (with a fast attack, slow release)
//!   across time, which is what keeps "musical noise" (isolated twinkling bins) down.
//! * [`remove_hum`] - cascaded RBJ biquad notches at the mains frequency and its harmonics;
//!   [`detect_mains`] tells 50 Hz from 60 Hz by comparing spectral peaks to their surroundings.
//! * [`declick`] - impulses are found as large residuals against a running median, merged and
//!   repaired by cubic interpolation from the clean samples either side ([`find_clicks`] reports
//!   them without touching the audio).
//! * [`reduce_reverb`] - Lebart-style late-reflection suppression: the late reverberant power in
//!   a frame is predicted from the (smoothed) power one delay earlier, decayed by the room's
//!   RT60, and removed with a power-subtraction mask.
//! * [`enhance_voice`] - high-pass, noise gate, presence EQ and compressor with make-up gain.

use crate::error::{AiError, check_range};
use crate::fft::{Complex, Fft, hann};
use crate::types::{TimeRange, ticks_to_secs};
use rayon::prelude::*;
use reframe_frame::Audio;
use std::f64::consts::PI;

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

/// Splits interleaved audio into per-channel `f64`-free `f32` vectors, mapping non-finite to 0.
fn split_channels(audio: &Audio) -> Vec<Vec<f32>> {
    let ch = usize::from(audio.channels());
    let mut out = vec![Vec::with_capacity(audio.frames()); ch];
    for frame in audio.samples().chunks_exact(ch) {
        for (c, &v) in frame.iter().enumerate() {
            out[c].push(if v.is_finite() { v } else { 0.0 });
        }
    }
    out
}

fn join_channels(audio: &Audio, chans: &[Vec<f32>]) -> Result<Audio, AiError> {
    let frames = audio.frames();
    let ch = chans.len();
    let mut data = Vec::with_capacity(frames * ch);
    for i in 0..frames {
        for c in chans {
            data.push(c[i]);
        }
    }
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        data,
    )?)
}

/// A copy of `audio` with non-finite samples replaced by zero.
fn sanitized(audio: &Audio) -> Result<Audio, AiError> {
    let data = audio
        .samples()
        .iter()
        .map(|&v| if v.is_finite() { v } else { 0.0 })
        .collect();
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        data,
    )?)
}

fn validate_fft_size(n: usize) -> Result<(), AiError> {
    if n.is_power_of_two() && (64..=16384).contains(&n) {
        Ok(())
    } else {
        Err(AiError::InvalidParameter("fft_size"))
    }
}

fn db_to_lin(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Spectrum of centred frame `f` (frame centres sit on multiples of `hop`, zero padded).
fn frame_spectrum(
    x: &[f32],
    fft: &Fft,
    window: &[f64],
    hop: usize,
    f: usize,
    buf: &mut Vec<Complex>,
) {
    let n = window.len();
    let start = (f * hop) as isize - (n / 2) as isize;
    buf.clear();
    buf.extend((0..n).map(|i| {
        let idx = start + i as isize;
        let v = if idx >= 0 && (idx as usize) < x.len() {
            f64::from(x[idx as usize])
        } else {
            0.0
        };
        Complex::new(v * window[i], 0.0)
    }));
    // `buf` has exactly `n` elements, so the transform cannot fail.
    let _ = fft.forward(buf);
}

/// Streaming STFT processor (Hann, hop = size / 4, weighted overlap-add). `process` receives the
/// frame index and the half spectrum (bins `0..=size/2`) and may modify it; Hermitian symmetry
/// is restored before resynthesis. Memory is `O(size + len)`.
fn spectral_run<S>(
    x: &[f32],
    size: usize,
    mut state: S,
    mut process: impl FnMut(&mut S, &mut [Complex]),
) -> Result<Vec<f32>, AiError> {
    let fft = Fft::new(size)?;
    let window = hann(size);
    let hop = size / 4;
    let len = x.len();
    let half = size / 2;
    let mut out = vec![0.0f64; len];
    let mut norm = vec![0.0f64; len];
    let mut buf = Vec::with_capacity(size);
    for f in 0..=len / hop {
        frame_spectrum(x, &fft, &window, hop, f, &mut buf);
        process(&mut state, &mut buf[..=half]);
        buf[0].im = 0.0;
        buf[half].im = 0.0;
        for k in 1..half {
            buf[size - k] = Complex::new(buf[k].re, -buf[k].im);
        }
        fft.inverse(&mut buf)?;
        let start = (f * hop) as isize - half as isize;
        for i in 0..size {
            let idx = start + i as isize;
            if idx >= 0 && (idx as usize) < len {
                out[idx as usize] += buf[i].re * window[i];
                norm[idx as usize] += window[i] * window[i];
            }
        }
    }
    Ok(out
        .iter()
        .zip(&norm)
        .map(|(&o, &w)| if w > 1e-9 { (o / w) as f32 } else { 0.0 })
        .collect())
}

/// Moving average of `src` over `+-radius` bins (edges use the bins that exist).
fn smooth_freq(src: &[f64], radius: usize, dst: &mut [f64]) {
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let n = src.len();
    for k in 0..n {
        let lo = k.saturating_sub(radius);
        let hi = (k + radius).min(n - 1);
        let sum: f64 = src[lo..=hi].iter().sum();
        dst[k] = sum / (hi - lo + 1) as f64;
    }
}

/// One-pole smoothing of a gain mask over time. A rising gain (speech onset) uses a coefficient
/// 70 % smaller than a falling one, so words are not clipped but twinkling bins decay slowly.
fn smooth_time(prev: &mut [f64], gain: &mut [f64], smoothing: f64) {
    for (p, g) in prev.iter_mut().zip(gain.iter_mut()) {
        let a = if *g > *p { smoothing * 0.3 } else { smoothing };
        *p = a * *p + (1.0 - a) * *g;
        *g = *p;
    }
}

fn apply_gain(spec: &mut [Complex], gain: &[f64]) {
    for (c, &g) in spec.iter_mut().zip(gain) {
        c.re *= g;
        c.im *= g;
    }
}

fn power(c: Complex) -> f64 {
    c.re * c.re + c.im * c.im
}

// ---------------------------------------------------------------------------------------------
// Biquads
// ---------------------------------------------------------------------------------------------

/// Direct-form-II-transposed biquad (RBJ cookbook designs).
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn from_coeffs(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad {
            b0: b[0] / a[0],
            b1: b[1] / a[0],
            b2: b[2] / a[0],
            a1: a[1] / a[0],
            a2: a[2] / a[0],
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn notch(sr: f64, f0: f64, q: f64) -> Biquad {
        let w = 2.0 * PI * f0 / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        Biquad::from_coeffs([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    fn high_pass(sr: f64, f0: f64, q: f64) -> Biquad {
        let w = 2.0 * PI * f0 / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        Biquad::from_coeffs(
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + al, -2.0 * c, 1.0 - al],
        )
    }

    fn peaking(sr: f64, f0: f64, q: f64, gain_db: f64) -> Biquad {
        let a = 10f64.powf(gain_db / 40.0);
        let w = 2.0 * PI * f0 / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        Biquad::from_coeffs(
            [1.0 + al * a, -2.0 * c, 1.0 - al * a],
            [1.0 + al / a, -2.0 * c, 1.0 - al / a],
        )
    }

    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn run(&mut self, x: &mut [f32]) {
        for v in x.iter_mut() {
            *v = self.tick(f64::from(*v)) as f32;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Noise reduction
// ---------------------------------------------------------------------------------------------

/// Spectral-gating parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseReductionConfig {
    /// Maximum attenuation of noise-dominated bins in dB (`0..=80`).
    pub reduction_db: f64,
    /// Over-subtraction factor on the noise power (`0.5..=6`); higher removes more noise but
    /// risks eating quiet speech.
    pub sensitivity: f64,
    /// STFT size, a power of two in `64..=16384`.
    pub fft_size: usize,
    /// Half-width in bins of the frequency smoothing of the mask (`0..=16`). Keep it small:
    /// harmonics of a voice are only a few bins wide and wider smoothing blurs them away.
    pub freq_smoothing_bins: usize,
    /// One-pole time smoothing of the mask (`0..=0.99`); 0 disables it.
    pub time_smoothing: f64,
    /// Share of frames (`0 < f <= 1`) averaged by the automatic profile estimate.
    pub quiet_fraction: f64,
}

impl Default for NoiseReductionConfig {
    fn default() -> NoiseReductionConfig {
        NoiseReductionConfig {
            reduction_db: 24.0,
            sensitivity: 3.0,
            fft_size: 1024,
            freq_smoothing_bins: 1,
            time_smoothing: 0.5,
            quiet_fraction: 0.1,
        }
    }
}

impl NoiseReductionConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("reduction_db", self.reduction_db, 0.0, 80.0)?;
        check_range("sensitivity", self.sensitivity, 0.5, 6.0)?;
        validate_fft_size(self.fft_size)?;
        if self.freq_smoothing_bins > 16 {
            return Err(AiError::InvalidParameter("freq_smoothing_bins"));
        }
        check_range("time_smoothing", self.time_smoothing, 0.0, 0.99)?;
        check_range("quiet_fraction", self.quiet_fraction, 1e-6, 1.0)
    }
}

/// Mean noise power per STFT bin (`fft_size / 2 + 1` bins).
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseProfile {
    fft_size: usize,
    power: Vec<f64>,
}

impl NoiseProfile {
    /// Builds a profile from stored per-bin power values (finite, non-negative).
    pub fn from_power(fft_size: usize, power: Vec<f64>) -> Result<NoiseProfile, AiError> {
        validate_fft_size(fft_size)?;
        if power.len() != fft_size / 2 + 1 || power.iter().any(|p| !p.is_finite() || *p < 0.0) {
            return Err(AiError::InvalidParameter("power"));
        }
        Ok(NoiseProfile { fft_size, power })
    }

    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    pub fn power(&self) -> &[f64] {
        &self.power
    }
}

/// Converts a tick range to a clamped sample span `[lo, hi)`; `None` when it is empty.
fn range_to_samples(range: TimeRange, sample_rate: u32, frames: usize) -> Option<(usize, usize)> {
    let sr = f64::from(sample_rate);
    let s = ticks_to_secs(range.start) * sr;
    let e = ticks_to_secs(range.end) * sr;
    if !s.is_finite() || !e.is_finite() {
        return None;
    }
    let lo = (s.max(0.0).floor() as usize).min(frames);
    let hi = (e.max(0.0).ceil() as usize).min(frames);
    (hi > lo).then_some((lo, hi))
}

/// Estimates the noise profile of `audio`.
///
/// With `range` the profile is the mean power of every full frame inside that range (so the
/// range must be noise only); without it the quietest `quiet_fraction` of frames is averaged.
/// Multichannel audio averages the channels' spectra. Errors: [`AiError::EmptyAudio`] for no
/// samples, [`AiError::InvalidParameter`] for a bad config or a range outside the audio.
pub fn estimate_noise_profile(
    audio: &Audio,
    range: Option<TimeRange>,
    cfg: &NoiseReductionConfig,
) -> Result<NoiseProfile, AiError> {
    cfg.validate()?;
    if audio.frames() == 0 {
        return Err(AiError::EmptyAudio);
    }
    let (lo, hi) = match range {
        None => (0, audio.frames()),
        Some(r) => range_to_samples(r, audio.sample_rate(), audio.frames())
            .ok_or(AiError::InvalidParameter("range"))?,
    };
    let n = cfg.fft_size;
    let half = n / 2;
    let hop = n / 4;
    let fft = Fft::new(n)?;
    let window = hann(n);
    let chans = split_channels(audio);
    let mut acc = vec![0.0f64; half + 1];
    for ch in &chans {
        let seg = &ch[lo..hi];
        let total = 1 + seg.len() / hop;
        let mut frames: Vec<usize> = (0..total)
            .filter(|f| f * hop >= half && f * hop + half <= seg.len())
            .collect();
        if frames.is_empty() {
            frames = (0..total).collect();
        }
        let spectra = |f: usize| -> Vec<f64> {
            let mut buf = Vec::with_capacity(n);
            frame_spectrum(seg, &fft, &window, hop, f, &mut buf);
            buf[..=half].iter().map(|&c| power(c)).collect()
        };
        let chosen: Vec<usize> = if range.is_some() {
            frames
        } else {
            let mut energy: Vec<(f64, usize)> = frames
                .par_iter()
                .map(|&f| (spectra(f).iter().sum::<f64>(), f))
                .collect();
            energy.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let k =
                ((energy.len() as f64 * cfg.quiet_fraction).ceil() as usize).clamp(1, energy.len());
            energy.iter().take(k).map(|e| e.1).collect()
        };
        let sum = chosen.par_iter().map(|&f| spectra(f)).reduce(
            || vec![0.0; half + 1],
            |mut a, b| {
                a.iter_mut().zip(&b).for_each(|(x, y)| *x += y);
                a
            },
        );
        let count = chosen.len() as f64;
        acc.iter_mut().zip(&sum).for_each(|(a, s)| *a += s / count);
    }
    let channels = chans.len() as f64;
    acc.iter_mut().for_each(|a| *a /= channels);
    Ok(NoiseProfile {
        fft_size: n,
        power: acc,
    })
}

/// Spectral-gating noise reduction.
///
/// `profile` is used as given, or estimated automatically from the quietest frames when `None`
/// (see [`estimate_noise_profile`]; to use a noise-only range, estimate it first). A profile
/// built with another FFT size is refused. Empty audio is returned unchanged.
pub fn reduce_noise(
    audio: &Audio,
    profile: Option<&NoiseProfile>,
    cfg: &NoiseReductionConfig,
) -> Result<Audio, AiError> {
    cfg.validate()?;
    if audio.frames() == 0 {
        return sanitized(audio);
    }
    let owned;
    let profile = match profile {
        Some(p) => {
            if p.fft_size != cfg.fft_size {
                return Err(AiError::InvalidParameter("profile"));
            }
            p
        }
        None => {
            owned = estimate_noise_profile(audio, None, cfg)?;
            &owned
        }
    };
    let n = cfg.fft_size;
    let bins = n / 2 + 1;
    let floor = db_to_lin(-cfg.reduction_db);
    let chans = split_channels(audio);
    let processed: Vec<Vec<f32>> = chans
        .par_iter()
        .map(|ch| {
            let state = (vec![1.0f64; bins], vec![0.0f64; bins], vec![0.0f64; bins]);
            spectral_run(ch, n, state, |(prev, raw, sm), spec| {
                for k in 0..bins {
                    let p = power(spec[k]).max(1e-30);
                    let ratio = profile.power[k] / p;
                    raw[k] = (1.0 - cfg.sensitivity * ratio).max(0.0).sqrt().max(floor);
                }
                smooth_freq(raw, cfg.freq_smoothing_bins, sm);
                smooth_time(prev, sm, cfg.time_smoothing);
                apply_gain(spec, sm);
            })
        })
        .collect::<Result<_, _>>()?;
    join_channels(audio, &processed)
}

// ---------------------------------------------------------------------------------------------
// Hum removal
// ---------------------------------------------------------------------------------------------

/// Mains frequency of a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mains {
    Hz50,
    Hz60,
}

impl Mains {
    pub fn hz(self) -> f64 {
        match self {
            Mains::Hz50 => 50.0,
            Mains::Hz60 => 60.0,
        }
    }
}

/// Result of [`detect_mains`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MainsDetection {
    pub mains: Mains,
    /// Height of the strongest hum peak over the spectrum around it, in dB.
    pub prominence_db: f64,
}

/// Which hum fundamental to notch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HumFrequency {
    Mains(Mains),
    /// Any fundamental in Hz (1 Hz up to just under Nyquist).
    Custom(f64),
    /// Detect 50/60 Hz with [`detect_mains`] (12 dB prominence); no hum found leaves the audio
    /// unchanged.
    Auto,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HumConfig {
    pub frequency: HumFrequency,
    /// Number of notches: the fundamental and its harmonics (`1..=32`). Harmonics at or above
    /// 0.49 x the sample rate are skipped.
    pub harmonics: usize,
    /// Notch quality factor (`2..=200`); higher is narrower and disturbs the programme less.
    pub q: f64,
}

impl Default for HumConfig {
    fn default() -> HumConfig {
        HumConfig {
            frequency: HumFrequency::Auto,
            harmonics: 6,
            q: 35.0,
        }
    }
}

pub const MAINS_MIN_PROMINENCE_DB: f64 = 12.0;

/// Detects 50 Hz or 60 Hz mains hum.
///
/// A Welch-averaged power spectrum of the channel mix is searched for peaks at the first three
/// harmonics of each candidate (50/100/150 Hz versus 60/120/180 Hz, which never coincide); a
/// peak counts by how far it rises above the median of the spectrum 3-12 Hz either side. The
/// stronger candidate wins if it reaches `min_prominence_db`. Returns `None` for silence, noise,
/// empty audio, or audio too short / too low-rate to resolve 2 Hz.
pub fn detect_mains(
    audio: &Audio,
    min_prominence_db: f64,
) -> Result<Option<MainsDetection>, AiError> {
    check_range("min_prominence_db", min_prominence_db, 0.0, 120.0)?;
    let frames = audio.frames();
    let sr = f64::from(audio.sample_rate());
    let ceil_pow2 = (audio.sample_rate() as usize)
        .next_power_of_two()
        .min(1 << 17);
    let n = if frames >= ceil_pow2 {
        ceil_pow2
    } else if frames >= 2 {
        1usize << frames.ilog2()
    } else {
        return Ok(None);
    };
    let res = sr / n as f64;
    if n < 8 || res > 2.0 {
        return Ok(None);
    }
    let chans = split_channels(audio);
    let mono: Vec<f64> = (0..frames)
        .map(|i| chans.iter().map(|c| f64::from(c[i])).sum::<f64>() / chans.len() as f64)
        .collect();
    let fft = Fft::new(n)?;
    let window = hann(n);
    let step = (n / 2).max((frames - n) / 63).max(1);
    let half = n / 2;
    let mut psd = vec![0.0f64; half + 1];
    let mut segments = 0usize;
    let mut start = 0;
    let mut buf = Vec::with_capacity(n);
    while start + n <= frames {
        buf.clear();
        buf.extend((0..n).map(|i| Complex::new(mono[start + i] * window[i], 0.0)));
        fft.forward(&mut buf)?;
        psd.iter_mut().zip(&buf).for_each(|(p, c)| *p += power(*c));
        segments += 1;
        start += step;
    }
    psd.iter_mut().for_each(|p| *p /= segments as f64);

    let peak_db = |f: f64| -> Option<f64> {
        if f + 12.0 + res >= sr / 2.0 {
            return None;
        }
        let bin = |hz: f64| (hz / res).round() as usize;
        let peak = (bin(f - 1.0)..=bin(f + 1.0))
            .map(|k| psd[k])
            .fold(0.0f64, f64::max);
        let mut around: Vec<f64> = (bin(f - 12.0)..=bin(f + 12.0))
            .filter(|&k| (k as f64 * res - f).abs() >= 3.0)
            .map(|k| psd[k])
            .collect();
        if around.is_empty() {
            return None;
        }
        around.sort_by(f64::total_cmp);
        let median = around[around.len() / 2];
        Some(10.0 * ((peak + 1e-30) / (median + 1e-30)).log10())
    };
    let score = |base: f64| -> f64 {
        (1..=3)
            .filter_map(|h| peak_db(base * f64::from(h)))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let (s50, s60) = (score(50.0), score(60.0));
    let (mains, prominence_db) = if s50 >= s60 {
        (Mains::Hz50, s50)
    } else {
        (Mains::Hz60, s60)
    };
    Ok(
        (prominence_db >= min_prominence_db).then_some(MainsDetection {
            mains,
            prominence_db,
        }),
    )
}

/// Removes mains hum with cascaded notch filters (zero input state, so the first few ms see the
/// filter's start-up transient). `HumFrequency::Auto` first runs [`detect_mains`].
pub fn remove_hum(audio: &Audio, cfg: &HumConfig) -> Result<Audio, AiError> {
    if cfg.harmonics == 0 || cfg.harmonics > 32 {
        return Err(AiError::InvalidParameter("harmonics"));
    }
    check_range("q", cfg.q, 2.0, 200.0)?;
    let sr = f64::from(audio.sample_rate());
    let fundamental = match cfg.frequency {
        HumFrequency::Mains(m) => Some(m.hz()),
        HumFrequency::Custom(f) => {
            check_range("frequency", f, 1.0, sr * 0.49)?;
            Some(f)
        }
        HumFrequency::Auto => detect_mains(audio, MAINS_MIN_PROMINENCE_DB)?.map(|d| d.mains.hz()),
    };
    let Some(f0) = fundamental else {
        return sanitized(audio);
    };
    let freqs: Vec<f64> = (1..=cfg.harmonics)
        .map(|h| f0 * h as f64)
        .take_while(|&f| f < sr * 0.49)
        .collect();
    let mut chans = split_channels(audio);
    chans.par_iter_mut().for_each(|ch| {
        for &f in &freqs {
            Biquad::notch(sr, f, cfg.q).run(ch);
        }
    });
    join_channels(audio, &chans)
}

// ---------------------------------------------------------------------------------------------
// De-click
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct DeclickConfig {
    /// A sample is an impulse when its distance from the local median exceeds this many robust
    /// standard deviations of the surrounding residual (`3..=100`).
    pub threshold: f64,
    /// ...and also exceeds this absolute amplitude (`0..=1`), so noise-floor jitter in quiet
    /// passages is left alone.
    pub min_amplitude: f64,
    /// Longest repairable click in seconds (`0.0001..=0.05`). Longer disturbances are not clicks
    /// (e.g. a plosive or music transient) and are left untouched.
    pub max_click_secs: f64,
}

impl Default for DeclickConfig {
    fn default() -> DeclickConfig {
        DeclickConfig {
            threshold: 8.0,
            min_amplitude: 0.02,
            max_click_secs: 0.003,
        }
    }
}

impl DeclickConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("threshold", self.threshold, 3.0, 100.0)?;
        check_range("min_amplitude", self.min_amplitude, 0.0, 1.0)?;
        check_range("max_click_secs", self.max_click_secs, 1e-4, 0.05)
    }
}

/// A detected click: `len` frames starting at frame `start` of channel `channel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Click {
    pub channel: usize,
    pub start: usize,
    pub len: usize,
}

const MEDIAN_HALF: usize = 3;
const SIGMA_BLOCK: usize = 2048;
const CLICK_DILATE: usize = 2;
const CLICK_MERGE_GAP: usize = 3;

fn median_of(buf: &mut [f32]) -> f32 {
    buf.sort_by(f32::total_cmp);
    buf[buf.len() / 2]
}

fn clicks_in_channel(x: &[f32], cfg: &DeclickConfig, sample_rate: u32) -> Vec<(usize, usize)> {
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let max_len = ((cfg.max_click_secs * f64::from(sample_rate)).round() as usize).max(1);
    let mut resid = vec![0.0f32; n];
    let mut window = [0.0f32; 2 * MEDIAN_HALF + 1];
    for i in 0..n {
        // Symmetric window, shrunk at the ends (the first and last sample have no residual).
        let h = MEDIAN_HALF.min(i).min(n - 1 - i);
        let (lo, hi) = (i - h, i + h);
        let w = &mut window[..hi - lo + 1];
        w.copy_from_slice(&x[lo..=hi]);
        resid[i] = x[i] - median_of(w);
    }
    let mut flagged = vec![false; n];
    for (b, block) in resid.chunks(SIGMA_BLOCK).enumerate() {
        // The residual against a median is exactly 0 on every monotone run, so its own median
        // says nothing about the noise level. The second difference of Gaussian noise has
        // std sqrt(6) sigma, so a MAD of it gives a robust sigma that ignores sparse clicks.
        let base = b * SIGMA_BLOCK;
        let mut d2: Vec<f32> = (base.max(1)..(base + block.len()).min(n - 1))
            .map(|i| (x[i - 1] - 2.0 * x[i] + x[i + 1]).abs())
            .collect();
        let sigma = if d2.is_empty() {
            0.0
        } else {
            f64::from(median_of(&mut d2)) * 1.4826 / 6f64.sqrt()
        };
        let thr = (cfg.threshold * sigma.max(1e-7)).max(cfg.min_amplitude);
        for (j, r) in block.iter().enumerate() {
            if f64::from(r.abs()) > thr {
                flagged[b * SIGMA_BLOCK + j] = true;
            }
        }
    }
    // Dilate and merge into regions.
    let mut regions: Vec<(usize, usize)> = Vec::new();
    for i in (0..n).filter(|&i| flagged[i]) {
        let s = i.saturating_sub(CLICK_DILATE);
        let e = (i + CLICK_DILATE + 1).min(n);
        match regions.last_mut() {
            Some(last) if s <= last.1 + CLICK_MERGE_GAP => last.1 = last.1.max(e),
            _ => regions.push((s, e)),
        }
    }
    regions.retain(|&(s, e)| e - s <= max_len);
    regions
}

/// Locates clicks without modifying the audio (non-finite samples count as 0). The first and
/// last sample of a channel cannot be judged and are never reported.
pub fn find_clicks(audio: &Audio, cfg: &DeclickConfig) -> Result<Vec<Click>, AiError> {
    cfg.validate()?;
    let chans = split_channels(audio);
    let mut out = Vec::new();
    for (c, ch) in chans.iter().enumerate() {
        for (s, e) in clicks_in_channel(ch, cfg, audio.sample_rate()) {
            out.push(Click {
                channel: c,
                start: s,
                len: e - s,
            });
        }
    }
    Ok(out)
}

/// Cubic Lagrange interpolation through the four points `(xs[i], ys[i])` evaluated at `t`.
fn lagrange4(xs: [f64; 4], ys: [f64; 4], t: f64) -> f64 {
    let mut acc = 0.0;
    for i in 0..4 {
        let mut term = ys[i];
        for j in 0..4 {
            if i != j {
                term *= (t - xs[j]) / (xs[i] - xs[j]);
            }
        }
        acc += term;
    }
    acc
}

fn repair_region(x: &mut [f32], s: usize, e: usize) {
    let n = x.len();
    let left = s.checked_sub(1).map(|i| f64::from(x[i]));
    let right = (e < n).then(|| f64::from(x[e]));
    for i in s..e {
        let t = i as f64;
        let v = match (left, right) {
            (Some(l), Some(r)) => {
                if s >= 2 && e + 1 < n {
                    lagrange4(
                        [(s - 2) as f64, (s - 1) as f64, e as f64, (e + 1) as f64],
                        [f64::from(x[s - 2]), l, r, f64::from(x[e + 1])],
                        t,
                    )
                } else {
                    let a = (s - 1) as f64;
                    l + (r - l) * (t - a) / (e as f64 - a)
                }
            }
            (Some(l), None) => l,
            (None, Some(r)) => r,
            (None, None) => 0.0,
        };
        x[i] = v as f32;
    }
}

/// Removes impulsive clicks by cubic interpolation from the clean samples around each one.
pub fn declick(audio: &Audio, cfg: &DeclickConfig) -> Result<Audio, AiError> {
    cfg.validate()?;
    let mut chans = split_channels(audio);
    for ch in &mut chans {
        for (s, e) in clicks_in_channel(ch, cfg, audio.sample_rate()) {
            repair_region(ch, s, e);
        }
    }
    join_channels(audio, &chans)
}

// ---------------------------------------------------------------------------------------------
// De-reverb
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct DereverbConfig {
    /// Reverberation time of the room (time to decay 60 dB), `0.1..=5` s.
    pub rt60_secs: f64,
    /// Delay after which reflections count as late reverberation, `0.02..=0.3` s.
    pub delay_secs: f64,
    /// Strength of the subtraction (`0..=4`); 0 leaves the audio unchanged.
    pub strength: f64,
    /// Maximum attenuation of a bin in dB (`0..=60`).
    pub max_reduction_db: f64,
    /// STFT size, power of two in `64..=16384`.
    pub fft_size: usize,
}

impl Default for DereverbConfig {
    fn default() -> DereverbConfig {
        DereverbConfig {
            rt60_secs: 0.6,
            delay_secs: 0.05,
            strength: 1.0,
            max_reduction_db: 18.0,
            fft_size: 1024,
        }
    }
}

impl DereverbConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("rt60_secs", self.rt60_secs, 0.1, 5.0)?;
        check_range("delay_secs", self.delay_secs, 0.02, 0.3)?;
        check_range("strength", self.strength, 0.0, 4.0)?;
        check_range("max_reduction_db", self.max_reduction_db, 0.0, 60.0)?;
        validate_fft_size(self.fft_size)
    }
}

/// Suppresses late reverberation (a simple single-channel spectral estimator; it shortens the
/// tail, it does not recover the dry signal).
pub fn reduce_reverb(audio: &Audio, cfg: &DereverbConfig) -> Result<Audio, AiError> {
    cfg.validate()?;
    if audio.frames() == 0 || cfg.strength == 0.0 {
        return sanitized(audio);
    }
    let n = cfg.fft_size;
    let bins = n / 2 + 1;
    let hop_secs = (n / 4) as f64 / f64::from(audio.sample_rate());
    let lag = ((cfg.delay_secs / hop_secs).round() as usize).max(1);
    let delay = lag as f64 * hop_secs;
    let decay = 10f64.powf(-6.0 * delay / cfg.rt60_secs);
    let floor = db_to_lin(-cfg.max_reduction_db);
    let chans = split_channels(audio);
    let processed: Vec<Vec<f32>> = chans
        .par_iter()
        .map(|ch| {
            struct St {
                history: Vec<Vec<f64>>,
                cursor: usize,
                prev: Vec<f64>,
                raw: Vec<f64>,
                sm: Vec<f64>,
                pw: Vec<f64>,
            }
            let state = St {
                history: vec![vec![0.0; bins]; lag],
                cursor: 0,
                prev: vec![1.0; bins],
                raw: vec![0.0; bins],
                sm: vec![0.0; bins],
                pw: vec![0.0; bins],
            };
            spectral_run(ch, n, state, |st, spec| {
                for k in 0..bins {
                    st.pw[k] = power(spec[k]);
                }
                let slot = st.cursor;
                for k in 0..bins {
                    let late = decay * st.history[slot][k];
                    st.raw[k] = (1.0 - cfg.strength * late / st.pw[k].max(1e-30))
                        .max(0.0)
                        .sqrt()
                        .max(floor);
                }
                st.history[slot].copy_from_slice(&st.pw);
                st.cursor = (slot + 1) % lag;
                smooth_freq(&st.raw, 2, &mut st.sm);
                smooth_time(&mut st.prev, &mut st.sm, 0.5);
                apply_gain(spec, &st.sm);
            })
        })
        .collect::<Result<_, _>>()?;
    join_channels(audio, &processed)
}

// ---------------------------------------------------------------------------------------------
// Voice enhance
// ---------------------------------------------------------------------------------------------

/// Voice-enhance chain: high-pass, gate, presence EQ, compressor. A stage whose parameter is at
/// its neutral value is skipped: `high_pass_hz == 0`, `gate_range_db == 0`,
/// `presence_gain_db == 0`, `comp_ratio == 1 && makeup_db == 0`.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceEnhanceConfig {
    /// 12 dB/octave Butterworth high-pass corner (`0` or `20..=500` Hz).
    pub high_pass_hz: f64,
    /// Gate opens above this level (`-80..=0` dBFS).
    pub gate_threshold_db: f64,
    /// Attenuation while closed (`0..=80` dB).
    pub gate_range_db: f64,
    /// Time to open/close the gate (`0.0005..=1` s attack, `0.005..=2` s release).
    pub gate_attack_secs: f64,
    pub gate_release_secs: f64,
    /// The gate stays open this long after the level drops (`0..=1` s).
    pub gate_hold_secs: f64,
    /// Peaking EQ for intelligibility: centre `200..=12000` Hz, `-12..=12` dB, Q `0.1..=10`.
    pub presence_hz: f64,
    pub presence_gain_db: f64,
    pub presence_q: f64,
    /// Compressor threshold (`-60..=0` dBFS), ratio (`1..=20`), attack (`0.0001..=1` s) and
    /// release (`0.005..=3` s).
    pub comp_threshold_db: f64,
    pub comp_ratio: f64,
    pub comp_attack_secs: f64,
    pub comp_release_secs: f64,
    /// Gain applied after compression (`-24..=24` dB).
    pub makeup_db: f64,
}

impl Default for VoiceEnhanceConfig {
    fn default() -> VoiceEnhanceConfig {
        VoiceEnhanceConfig {
            high_pass_hz: 80.0,
            gate_threshold_db: -50.0,
            gate_range_db: 15.0,
            gate_attack_secs: 0.005,
            gate_release_secs: 0.1,
            gate_hold_secs: 0.05,
            presence_hz: 3000.0,
            presence_gain_db: 3.0,
            presence_q: 0.9,
            comp_threshold_db: -18.0,
            comp_ratio: 3.0,
            comp_attack_secs: 0.01,
            comp_release_secs: 0.15,
            makeup_db: 3.0,
        }
    }
}

impl VoiceEnhanceConfig {
    /// A configuration with every stage neutral (the chain returns its input).
    pub fn neutral() -> VoiceEnhanceConfig {
        VoiceEnhanceConfig {
            high_pass_hz: 0.0,
            gate_range_db: 0.0,
            presence_gain_db: 0.0,
            comp_ratio: 1.0,
            makeup_db: 0.0,
            ..VoiceEnhanceConfig::default()
        }
    }

    fn validate(&self, sr: f64) -> Result<(), AiError> {
        if self.high_pass_hz != 0.0 {
            check_range("high_pass_hz", self.high_pass_hz, 20.0, 500.0)?;
            check_range("high_pass_hz", self.high_pass_hz, 20.0, sr * 0.49)?;
        }
        check_range("gate_threshold_db", self.gate_threshold_db, -80.0, 0.0)?;
        check_range("gate_range_db", self.gate_range_db, 0.0, 80.0)?;
        check_range("gate_attack_secs", self.gate_attack_secs, 0.0005, 1.0)?;
        check_range("gate_release_secs", self.gate_release_secs, 0.005, 2.0)?;
        check_range("gate_hold_secs", self.gate_hold_secs, 0.0, 1.0)?;
        check_range("presence_hz", self.presence_hz, 200.0, 12000.0)?;
        check_range("presence_gain_db", self.presence_gain_db, -12.0, 12.0)?;
        check_range("presence_q", self.presence_q, 0.1, 10.0)?;
        check_range("comp_threshold_db", self.comp_threshold_db, -60.0, 0.0)?;
        check_range("comp_ratio", self.comp_ratio, 1.0, 20.0)?;
        check_range("comp_attack_secs", self.comp_attack_secs, 1e-4, 1.0)?;
        check_range("comp_release_secs", self.comp_release_secs, 0.005, 3.0)?;
        check_range("makeup_db", self.makeup_db, -24.0, 24.0)?;
        if self.presence_gain_db != 0.0 {
            check_range("presence_hz", self.presence_hz, 200.0, sr * 0.49)?;
        }
        Ok(())
    }
}

fn smoothing_coeff(secs: f64, sr: f64) -> f64 {
    (-1.0 / (secs * sr)).exp()
}

/// Peak follower with separate attack/release one-pole coefficients.
fn follow(env: f64, level: f64, attack: f64, release: f64) -> f64 {
    let a = if level > env { attack } else { release };
    a * env + (1.0 - a) * level
}

/// Applies the voice-enhance chain; see [`VoiceEnhanceConfig`].
pub fn enhance_voice(audio: &Audio, cfg: &VoiceEnhanceConfig) -> Result<Audio, AiError> {
    let sr = f64::from(audio.sample_rate());
    cfg.validate(sr)?;
    let mut chans = split_channels(audio);
    if audio.frames() == 0 {
        return join_channels(audio, &chans);
    }
    if cfg.high_pass_hz != 0.0 {
        for ch in &mut chans {
            Biquad::high_pass(sr, cfg.high_pass_hz, std::f64::consts::FRAC_1_SQRT_2).run(ch);
        }
    }
    if cfg.gate_range_db > 0.0 {
        gate(&mut chans, cfg, sr);
    }
    if cfg.presence_gain_db != 0.0 {
        for ch in &mut chans {
            Biquad::peaking(sr, cfg.presence_hz, cfg.presence_q, cfg.presence_gain_db).run(ch);
        }
    }
    if cfg.comp_ratio > 1.0 || cfg.makeup_db != 0.0 {
        compress(&mut chans, cfg, sr);
    }
    join_channels(audio, &chans)
}

fn peak_across(chans: &[Vec<f32>], i: usize) -> f64 {
    chans
        .iter()
        .map(|c| f64::from(c[i]).abs())
        .fold(0.0, f64::max)
}

fn gate(chans: &mut [Vec<f32>], cfg: &VoiceEnhanceConfig, sr: f64) {
    let threshold = db_to_lin(cfg.gate_threshold_db);
    let closed_gain = db_to_lin(-cfg.gate_range_db);
    let det_attack = smoothing_coeff(0.001, sr);
    let det_release = smoothing_coeff(0.02, sr);
    let open_c = smoothing_coeff(cfg.gate_attack_secs, sr);
    let close_c = smoothing_coeff(cfg.gate_release_secs, sr);
    let hold_samples = (cfg.gate_hold_secs * sr) as usize;
    let (mut env, mut gain, mut hold) = (0.0f64, closed_gain, 0usize);
    for i in 0..chans[0].len() {
        env = follow(env, peak_across(chans, i), det_attack, det_release);
        if env >= threshold {
            hold = hold_samples;
        } else {
            hold = hold.saturating_sub(1);
        }
        let target = if env >= threshold || hold > 0 {
            1.0
        } else {
            closed_gain
        };
        let c = if target > gain { open_c } else { close_c };
        gain = target + c * (gain - target);
        for ch in chans.iter_mut() {
            ch[i] = (f64::from(ch[i]) * gain) as f32;
        }
    }
}

fn compress(chans: &mut [Vec<f32>], cfg: &VoiceEnhanceConfig, sr: f64) {
    let attack = smoothing_coeff(cfg.comp_attack_secs, sr);
    let release = smoothing_coeff(cfg.comp_release_secs, sr);
    let slope = 1.0 - 1.0 / cfg.comp_ratio;
    let mut env = 0.0f64;
    for i in 0..chans[0].len() {
        env = follow(env, peak_across(chans, i), attack, release);
        let level_db = 20.0 * env.max(1e-9).log10();
        let reduction = (level_db - cfg.comp_threshold_db).max(0.0) * slope;
        let gain = db_to_lin(cfg.makeup_db - reduction);
        for ch in chans.iter_mut() {
            ch[i] = (f64::from(ch[i]) * gain) as f32;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Rng, mono, rms, snr_db};
    use proptest::prelude::*;
    use reframe_core::Ticks;

    /// Harmonic "syllables" (f0 = 140 Hz, 8 partials, 150 ms on / 150 ms off).
    fn speech(sr: u32, secs: f64) -> Vec<f32> {
        let n = (secs * f64::from(sr)) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(sr);
                let phase = (t % 0.3) / 0.15;
                let env = if phase < 1.0 {
                    (PI * phase).sin().powi(2)
                } else {
                    0.0
                };
                let v: f64 = (1..=8)
                    .map(|h| (2.0 * PI * 140.0 * f64::from(h) * t).sin() / f64::from(h))
                    .sum();
                (0.3 * env * v) as f32
            })
            .collect()
    }

    fn white(n: usize, seed: u64, amp: f32) -> Vec<f32> {
        let mut rng = Rng::new(seed);
        (0..n).map(|_| rng.signed() * amp).collect()
    }

    fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(x, y)| x + y).collect()
    }

    fn sine(sr: u32, f: f64, amp: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (amp * (2.0 * PI * f * i as f64 / f64::from(sr)).sin()) as f32)
            .collect()
    }

    /// Amplitude of the `f` Hz component of `x[from..]` (correlation with a complex tone).
    fn amp_at(x: &[f32], sr: u32, f: f64, from: usize) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        let seg = &x[from..];
        for (i, &v) in seg.iter().enumerate() {
            let a = 2.0 * PI * f * (from + i) as f64 / f64::from(sr);
            re += f64::from(v) * a.cos();
            im += f64::from(v) * a.sin();
        }
        2.0 * re.hypot(im) / seg.len() as f64
    }

    fn db(a: f64, b: f64) -> f64 {
        20.0 * (a / b).log10()
    }

    // ----- helpers -----

    #[test]
    fn split_join_round_trip_and_sanitize() {
        let a = Audio::from_interleaved(8000, 2, vec![1.0, f32::NAN, 3.0, f32::INFINITY]).unwrap();
        let ch = split_channels(&a);
        assert_eq!(ch, vec![vec![1.0, 3.0], vec![0.0, 0.0]]);
        let back = join_channels(&a, &ch).unwrap();
        assert_eq!(back.samples(), &[1.0, 0.0, 3.0, 0.0]);
        assert_eq!(sanitized(&a).unwrap().samples(), &[1.0, 0.0, 3.0, 0.0]);
    }

    #[test]
    fn spectral_run_identity_reconstructs() {
        let x = sine(8000, 500.0, 0.5, 3000);
        let y = spectral_run(&x, 256, (), |_, _| {}).unwrap();
        let err = x
            .iter()
            .zip(&y)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "{err}");
        assert!(spectral_run(&x, 100, (), |_, _| {}).is_err());
        assert!(spectral_run(&[], 64, (), |_, _| {}).unwrap().is_empty());
    }

    #[test]
    fn smoothing_helpers() {
        let mut dst = [0.0; 5];
        smooth_freq(&[0.0, 0.0, 5.0, 0.0, 0.0], 1, &mut dst);
        assert!((dst[1] - 5.0 / 3.0).abs() < 1e-12 && (dst[0] - 0.0).abs() < 1e-12);
        smooth_freq(&[1.0, 2.0, 3.0, 4.0, 5.0], 0, &mut dst);
        assert_eq!(dst, [1.0, 2.0, 3.0, 4.0, 5.0]);
        let (mut prev, mut g) = ([1.0, 0.0], [0.0, 1.0]);
        smooth_time(&mut prev, &mut g, 0.5);
        assert!((g[0] - 0.5).abs() < 1e-12); // falling: a = 0.5
        assert!((g[1] - 0.85).abs() < 1e-12); // rising: a = 0.15
    }

    #[test]
    fn biquad_responses() {
        let sr = 48000.0;
        let run = |mut b: Biquad, f: f64| {
            let x: Vec<f32> = (0..48000)
                .map(|i| (2.0 * PI * f * i as f64 / sr).sin() as f32)
                .collect();
            let mut y = x.clone();
            b.run(&mut y);
            rms(&y[24000..]) / rms(&x[24000..])
        };
        assert!(run(Biquad::notch(sr, 1000.0, 10.0), 1000.0) < 1e-3);
        assert!((run(Biquad::notch(sr, 1000.0, 10.0), 100.0) - 1.0).abs() < 0.01);
        assert!(run(Biquad::high_pass(sr, 200.0, 0.707), 20.0) < 0.02);
        assert!((run(Biquad::high_pass(sr, 200.0, 0.707), 5000.0) - 1.0).abs() < 0.01);
        let boost = run(Biquad::peaking(sr, 3000.0, 1.0, 6.0), 3000.0);
        assert!((20.0 * boost.log10() - 6.0).abs() < 0.05);
    }

    // ----- noise reduction -----

    #[test]
    fn config_validation_errors() {
        let ok = NoiseReductionConfig::default();
        let bad = [
            NoiseReductionConfig {
                reduction_db: -1.0,
                ..ok.clone()
            },
            NoiseReductionConfig {
                reduction_db: f64::NAN,
                ..ok.clone()
            },
            NoiseReductionConfig {
                sensitivity: 0.0,
                ..ok.clone()
            },
            NoiseReductionConfig {
                fft_size: 1000,
                ..ok.clone()
            },
            NoiseReductionConfig {
                fft_size: 32,
                ..ok.clone()
            },
            NoiseReductionConfig {
                freq_smoothing_bins: 17,
                ..ok.clone()
            },
            NoiseReductionConfig {
                time_smoothing: 1.0,
                ..ok.clone()
            },
            NoiseReductionConfig {
                quiet_fraction: 0.0,
                ..ok.clone()
            },
        ];
        let a = mono(8000, vec![0.0; 2048]);
        for cfg in bad {
            assert!(
                matches!(
                    reduce_noise(&a, None, &cfg),
                    Err(AiError::InvalidParameter(_))
                ),
                "{cfg:?}"
            );
            assert!(estimate_noise_profile(&a, None, &cfg).is_err());
        }
    }

    #[test]
    fn noise_reduction_improves_snr_auto_profile() {
        let sr = 16000;
        let clean = speech(sr, 4.0);
        let noisy = mix(&clean, &white(clean.len(), 7, 0.06));
        let before = snr_db(&clean, &noisy);
        let out = reduce_noise(&mono(sr, noisy), None, &NoiseReductionConfig::default()).unwrap();
        let after = snr_db(&clean, out.samples());
        assert!(
            after - before >= 6.0,
            "gain {:.2} dB (before {before:.2}, after {after:.2})",
            after - before
        );
        assert_eq!(out.frames(), clean.len());
        assert_eq!(out.sample_rate(), sr);
    }

    #[test]
    fn noise_reduction_with_range_profile_and_determinism() {
        let sr = 16000;
        // 1 s of pure noise, then syllables.
        let mut clean = vec![0.0f32; sr as usize];
        clean.extend(speech(sr, 3.0));
        let noisy = mix(&clean, &white(clean.len(), 11, 0.06));
        let audio = mono(sr, noisy.clone());
        let cfg = NoiseReductionConfig::default();
        let range = TimeRange::new(Ticks::ZERO, crate::types::secs_to_ticks(0.9));
        let profile = estimate_noise_profile(&audio, Some(range), &cfg).unwrap();
        assert_eq!(profile.power().len(), 513);
        assert_eq!(profile.fft_size(), 1024);
        // White noise of amplitude a (uniform): power per bin = sum(w^2) a^2 / 3.
        let expect = 0.06f64.powi(2) / 3.0 * 1024.0 * 0.375;
        let mean = profile.power().iter().sum::<f64>() / 513.0;
        assert!((mean / expect - 1.0).abs() < 0.1, "{mean} vs {expect}");
        let a = reduce_noise(&audio, Some(&profile), &cfg).unwrap();
        let b = reduce_noise(&audio, Some(&profile), &cfg).unwrap();
        assert_eq!(a, b);
        let gain = snr_db(&clean, a.samples()) - snr_db(&clean, &noisy);
        assert!(gain >= 6.0, "gain {gain}");
        // The noise-only second is attenuated by roughly the configured reduction.
        let tail = rms(&a.samples()[2000..14000]) / rms(&noisy[2000..14000]);
        assert!(tail < 0.2, "{tail}");
    }

    #[test]
    fn noise_reduction_keeps_loud_tone() {
        let sr = 16000;
        // 0.5 s of noise alone (the quietest frames, hence the profile), then a loud tone.
        let mut tone = vec![0.0f32; 8000];
        tone.extend(sine(sr, 1000.0, 0.5, 16000));
        let noisy = mix(&tone, &white(24000, 3, 0.02));
        let out = reduce_noise(&mono(sr, noisy), None, &NoiseReductionConfig::default()).unwrap();
        let kept = amp_at(out.samples(), sr, 1000.0, 12000);
        assert!(db(kept, 0.5).abs() < 1.0, "{kept}");
    }

    #[test]
    fn noise_reduction_multichannel_and_edges() {
        let sr = 16000;
        let clean = speech(sr, 2.0);
        let left = mix(&clean, &white(clean.len(), 1, 0.05));
        let right = mix(&clean, &white(clean.len(), 2, 0.05));
        let inter: Vec<f32> = left
            .iter()
            .zip(&right)
            .flat_map(|(a, b)| [*a, *b])
            .collect();
        let a = Audio::from_interleaved(sr, 2, inter).unwrap();
        let out = reduce_noise(&a, None, &NoiseReductionConfig::default()).unwrap();
        assert_eq!((out.channels(), out.frames()), (2, clean.len()));
        let l: Vec<f32> = out.samples().iter().step_by(2).copied().collect();
        let r: Vec<f32> = out.samples().iter().skip(1).step_by(2).copied().collect();
        assert!(snr_db(&clean, &l) > snr_db(&clean, &left) + 3.0);
        assert!(snr_db(&clean, &r) > snr_db(&clean, &right) + 3.0);

        // Empty passes through; estimating from empty is an error.
        let empty = mono(sr, vec![]);
        assert_eq!(
            reduce_noise(&empty, None, &NoiseReductionConfig::default())
                .unwrap()
                .frames(),
            0
        );
        assert_eq!(
            estimate_noise_profile(&empty, None, &NoiseReductionConfig::default()),
            Err(AiError::EmptyAudio)
        );
        // Silence stays silence; NaN input becomes finite.
        let silent = mono(sr, vec![0.0; 5000]);
        let s = reduce_noise(&silent, None, &NoiseReductionConfig::default()).unwrap();
        assert!(s.samples().iter().all(|v| *v == 0.0));
        let nan = mono(sr, vec![f32::NAN; 3000]);
        let n = reduce_noise(&nan, None, &NoiseReductionConfig::default()).unwrap();
        assert!(n.samples().iter().all(|v| v.is_finite()));
        // Audio shorter than one frame still works (frames are zero padded).
        let short = mono(sr, white(100, 4, 0.1));
        assert_eq!(
            reduce_noise(&short, None, &NoiseReductionConfig::default())
                .unwrap()
                .frames(),
            100
        );
        // Sample-rate edges.
        let low = mono(100, white(2000, 5, 0.1));
        assert_eq!(
            reduce_noise(&low, None, &NoiseReductionConfig::default())
                .unwrap()
                .frames(),
            2000
        );
        let high = mono(384_000, white(5000, 6, 0.1));
        assert_eq!(
            reduce_noise(&high, None, &NoiseReductionConfig::default())
                .unwrap()
                .frames(),
            5000
        );
    }

    #[test]
    fn profile_errors_and_constructors() {
        let a = mono(8000, white(4096, 1, 0.1));
        let cfg = NoiseReductionConfig::default();
        let wrong = NoiseProfile::from_power(512, vec![0.0; 257]).unwrap();
        assert_eq!(
            reduce_noise(&a, Some(&wrong), &cfg),
            Err(AiError::InvalidParameter("profile"))
        );
        assert!(NoiseProfile::from_power(1000, vec![0.0; 501]).is_err());
        assert!(NoiseProfile::from_power(1024, vec![0.0; 10]).is_err());
        assert!(NoiseProfile::from_power(1024, vec![f64::NAN; 513]).is_err());
        assert!(NoiseProfile::from_power(1024, vec![-1.0; 513]).is_err());
        let ok = NoiseProfile::from_power(1024, vec![1e-3; 513]).unwrap();
        assert!(reduce_noise(&a, Some(&ok), &cfg).is_ok());
        // Ranges outside or empty.
        let t = |s: f64| crate::types::secs_to_ticks(s);
        for r in [
            TimeRange::new(t(5.0), t(6.0)),
            TimeRange::new(t(0.2), t(0.2)),
            TimeRange::new(t(0.3), t(0.1)),
            TimeRange::new(t(-3.0), t(-1.0)),
            TimeRange::new(Ticks(i64::MIN), Ticks(i64::MIN)),
        ] {
            assert_eq!(
                estimate_noise_profile(&a, Some(r), &cfg),
                Err(AiError::InvalidParameter("range")),
                "{r:?}"
            );
        }
        // A range shorter than a frame still yields a profile (padded frames).
        let tiny = TimeRange::new(Ticks::ZERO, t(0.01));
        assert!(estimate_noise_profile(&a, Some(tiny), &cfg).is_ok());
        // Negative start clamps to zero.
        let neg = TimeRange::new(t(-1.0), t(0.4));
        assert!(estimate_noise_profile(&a, Some(neg), &cfg).is_ok());
        // Range extending past the end clamps.
        let over = TimeRange::new(t(0.1), t(100.0));
        assert!(estimate_noise_profile(&a, Some(over), &cfg).is_ok());
    }

    // ----- hum -----

    fn hum_signal(sr: u32, mains: f64, secs: f64) -> Vec<f32> {
        let n = (secs * f64::from(sr)) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(sr);
                let hum: f64 = (1..=3)
                    .map(|h| 0.3 / f64::from(h) * (2.0 * PI * mains * f64::from(h) * t).sin())
                    .sum();
                (hum + 0.3 * (2.0 * PI * 1000.0 * t).sin()) as f32
            })
            .collect()
    }

    #[test]
    fn hum_notch_attenuates_mains_and_keeps_1khz() {
        let sr = 48000;
        for (mains, variant) in [(50.0, Mains::Hz50), (60.0, Mains::Hz60)] {
            let x = hum_signal(sr, mains, 3.0);
            let cfg = HumConfig {
                frequency: HumFrequency::Mains(variant),
                ..HumConfig::default()
            };
            let y = remove_hum(&mono(sr, x.clone()), &cfg).unwrap();
            let from = 48000;
            for h in 1..=3 {
                let f = mains * f64::from(h);
                let drop = db(
                    amp_at(x.as_slice(), sr, f, from),
                    amp_at(y.samples(), sr, f, from),
                );
                assert!(drop >= 30.0, "{f} Hz only {drop:.1} dB down");
            }
            let tone = db(
                amp_at(y.samples(), sr, 1000.0, from),
                amp_at(&x, sr, 1000.0, from),
            );
            assert!(tone.abs() <= 0.5, "1 kHz changed {tone:.3} dB");
        }
    }

    #[test]
    fn hum_auto_custom_and_errors() {
        let sr = 48000;
        let x = hum_signal(sr, 60.0, 3.0);
        let a = mono(sr, x.clone());
        let auto = remove_hum(&a, &HumConfig::default()).unwrap();
        assert!(
            db(
                amp_at(&x, sr, 60.0, 48000),
                amp_at(auto.samples(), sr, 60.0, 48000)
            ) >= 30.0
        );
        let custom = HumConfig {
            frequency: HumFrequency::Custom(60.0),
            harmonics: 3,
            q: 35.0,
        };
        let c = remove_hum(&a, &custom).unwrap();
        assert!(
            db(
                amp_at(&x, sr, 180.0, 48000),
                amp_at(c.samples(), sr, 180.0, 48000)
            ) >= 30.0
        );
        // No hum detected: audio unchanged.
        let noise = mono(sr, white(96000, 9, 0.2));
        assert_eq!(remove_hum(&noise, &HumConfig::default()).unwrap(), noise);
        // Bad parameters.
        let bad = |c: HumConfig| remove_hum(&a, &c).is_err();
        assert!(bad(HumConfig {
            harmonics: 0,
            ..HumConfig::default()
        }));
        assert!(bad(HumConfig {
            harmonics: 33,
            ..HumConfig::default()
        }));
        assert!(bad(HumConfig {
            q: 1.0,
            ..HumConfig::default()
        }));
        assert!(bad(HumConfig {
            q: f64::NAN,
            ..HumConfig::default()
        }));
        assert!(bad(HumConfig {
            frequency: HumFrequency::Custom(0.5),
            ..HumConfig::default()
        }));
        assert!(bad(HumConfig {
            frequency: HumFrequency::Custom(30000.0),
            ..HumConfig::default()
        }));
        assert!(bad(HumConfig {
            frequency: HumFrequency::Custom(f64::INFINITY),
            ..HumConfig::default()
        }));
    }

    #[test]
    fn hum_low_sample_rate_skips_harmonics_above_nyquist() {
        let sr = 400;
        let x = hum_signal(sr, 50.0, 4.0);
        let cfg = HumConfig {
            frequency: HumFrequency::Mains(Mains::Hz50),
            harmonics: 32,
            q: 30.0,
        };
        let y = remove_hum(&mono(sr, x), &cfg).unwrap();
        assert!(y.samples().iter().all(|v| v.is_finite()));
        // Only 50 and 100 Hz fit below 0.49 * 400 = 196 Hz (150 too): 3 notches, no panic.
        assert!(amp_at(y.samples(), sr, 50.0, 800) < 1e-3);
    }

    #[test]
    fn hum_multichannel_and_hostile() {
        let sr = 48000;
        let x = hum_signal(sr, 50.0, 2.0);
        let inter: Vec<f32> = x.iter().flat_map(|v| [*v, -*v]).collect();
        let a = Audio::from_interleaved(sr, 2, inter).unwrap();
        let cfg = HumConfig {
            frequency: HumFrequency::Mains(Mains::Hz50),
            ..HumConfig::default()
        };
        let y = remove_hum(&a, &cfg).unwrap();
        let l: Vec<f32> = y.samples().iter().step_by(2).copied().collect();
        let r: Vec<f32> = y.samples().iter().skip(1).step_by(2).copied().collect();
        assert!(l.iter().zip(&r).all(|(a, b)| (a + b).abs() < 1e-6));
        assert!(db(amp_at(&x, sr, 50.0, 48000), amp_at(&l, sr, 50.0, 48000)) >= 30.0);
        let nan = mono(sr, vec![f32::NAN, 1.0, f32::INFINITY]);
        let out = remove_hum(&nan, &cfg).unwrap();
        assert!(out.samples().iter().all(|v| v.is_finite()));
        let empty = mono(sr, vec![]);
        assert_eq!(
            remove_hum(&empty, &HumConfig::default()).unwrap().frames(),
            0
        );
    }

    #[test]
    fn mains_detection() {
        let sr = 48000;
        for (f, want) in [(50.0, Mains::Hz50), (60.0, Mains::Hz60)] {
            let x = mix(&hum_signal(sr, f, 3.0), &white(144_000, 5, 0.05));
            let d = detect_mains(&mono(sr, x), 12.0).unwrap().unwrap();
            assert_eq!(d.mains, want);
            assert!(d.prominence_db > 20.0, "{}", d.prominence_db);
        }
        assert_eq!(Mains::Hz50.hz(), 50.0);
        assert_eq!(Mains::Hz60.hz(), 60.0);
        // Noise, silence, empty, one sample, too short, too low-rate: no detection.
        assert_eq!(
            detect_mains(&mono(sr, white(96000, 1, 0.3)), 12.0).unwrap(),
            None
        );
        assert_eq!(
            detect_mains(&mono(sr, vec![0.0; 96000]), 12.0).unwrap(),
            None
        );
        assert_eq!(detect_mains(&mono(sr, vec![]), 12.0).unwrap(), None);
        assert_eq!(detect_mains(&mono(sr, vec![0.5]), 12.0).unwrap(), None);
        assert_eq!(
            detect_mains(&mono(sr, hum_signal(sr, 50.0, 0.001)), 12.0).unwrap(),
            None
        );
        assert_eq!(detect_mains(&mono(4, vec![1.0; 64]), 12.0).unwrap(), None);
        assert_eq!(
            detect_mains(&mono(48000, hum_signal(48000, 50.0, 0.01)), 12.0).unwrap(),
            None
        );
        assert!(detect_mains(&mono(sr, vec![0.0; 10]), -1.0).is_err());
        assert!(detect_mains(&mono(sr, vec![0.0; 10]), f64::NAN).is_err());
        // A 44.1 kHz recording and a stereo mix with NaN holes still detect.
        let x = hum_signal(44100, 60.0, 2.0);
        let inter: Vec<f32> = x
            .iter()
            .enumerate()
            .flat_map(|(i, v)| [*v, if i == 7 { f32::NAN } else { *v }])
            .collect();
        let st = Audio::from_interleaved(44100, 2, inter).unwrap();
        assert_eq!(detect_mains(&st, 12.0).unwrap().unwrap().mains, Mains::Hz60);
        // Short audio (shorter than one second) uses a smaller window and still resolves 1 Hz.
        let short = hum_signal(8000, 50.0, 0.9);
        assert_eq!(
            detect_mains(&mono(8000, short), 12.0)
                .unwrap()
                .unwrap()
                .mains,
            Mains::Hz50
        );
    }

    // ----- declick -----

    fn clicky(sr: u32) -> (Vec<f32>, Vec<f32>, Vec<usize>) {
        let clean = mix(&sine(sr, 440.0, 0.3, 16000), &white(16000, 2, 0.005));
        let mut x = clean.clone();
        let pos = vec![2000, 5000, 5001, 9000, 9001, 9002, 13_000];
        for (k, &p) in pos.iter().enumerate() {
            x[p] += if k % 2 == 0 { 0.8 } else { -0.7 };
        }
        (clean, x, pos)
    }

    #[test]
    fn declick_removes_impulses() {
        let sr = 16000;
        let (clean, x, pos) = clicky(sr);
        let audio = mono(sr, x.clone());
        let found = find_clicks(&audio, &DeclickConfig::default()).unwrap();
        assert_eq!(found.len(), 4, "{found:?}");
        for p in &pos {
            assert!(
                found
                    .iter()
                    .any(|c| c.channel == 0 && c.start <= *p && *p < c.start + c.len),
                "missed {p}"
            );
        }
        let out = declick(&audio, &DeclickConfig::default()).unwrap();
        for &p in &pos {
            assert!(
                (out.samples()[p] - clean[p]).abs() < 0.05,
                "residual {} at {p}",
                out.samples()[p] - clean[p]
            );
        }
        assert!(snr_db(&clean, out.samples()) > snr_db(&clean, &x) + 15.0);
        // Away from clicks nothing changes.
        assert_eq!(&out.samples()[100..1900], &x[100..1900]);
        // Idempotent.
        assert_eq!(declick(&out, &DeclickConfig::default()).unwrap(), out);
    }

    #[test]
    fn declick_leaves_clean_audio_and_long_events() {
        let sr = 16000;
        let clean = mix(&sine(sr, 440.0, 0.3, 16000), &white(16000, 2, 0.005));
        let a = mono(sr, clean.clone());
        assert!(
            find_clicks(&a, &DeclickConfig::default())
                .unwrap()
                .is_empty()
        );
        assert_eq!(declick(&a, &DeclickConfig::default()).unwrap(), a);
        // A 14-sample random burst (18 with margins) exceeds a 1 ms (16 sample) cap but fits 3 ms.
        let mut burst = clean.clone();
        let mut rng = Rng::new(5);
        for v in &mut burst[4000..4014] {
            *v += 0.8 * rng.signed().signum();
        }
        let cfg = DeclickConfig {
            max_click_secs: 0.001,
            ..DeclickConfig::default()
        };
        let b = mono(sr, burst.clone());
        assert!(find_clicks(&b, &cfg).unwrap().is_empty());
        assert_eq!(declick(&b, &cfg).unwrap().samples(), &burst[..]);
        // With the default cap it is repaired.
        let fixed = declick(&b, &DeclickConfig::default()).unwrap();
        assert!(snr_db(&clean, fixed.samples()) > snr_db(&clean, &burst) + 10.0);
    }

    #[test]
    fn declick_edges_and_multichannel() {
        let sr = 16000;
        let mut x = sine(sr, 300.0, 0.3, 4000);
        x[1] += 0.9; // click next to the very start
        x[3998] -= 0.9; // and the very end
        let out = declick(&mono(sr, x.clone()), &DeclickConfig::default()).unwrap();
        let clean = sine(sr, 300.0, 0.3, 4000);
        assert!((out.samples()[3998] - clean[3998]).abs() < 0.2);
        assert!((out.samples()[1] - clean[1]).abs() < 0.2);
        // Click in the second channel only.
        let mut ch2 = sine(sr, 300.0, 0.3, 4000);
        ch2[2000] += 0.9;
        let inter: Vec<f32> = clean.iter().zip(&ch2).flat_map(|(a, b)| [*a, *b]).collect();
        let a = Audio::from_interleaved(sr, 2, inter).unwrap();
        let found = find_clicks(&a, &DeclickConfig::default()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].channel, 1);
        let fixed = declick(&a, &DeclickConfig::default()).unwrap();
        assert!((fixed.samples()[2 * 2000 + 1] - clean[2000]).abs() < 0.05);
        // Degenerate: whole signal is one run, empty, NaN, constant.
        let tiny = mono(sr, vec![0.9, -0.9]);
        let t = declick(
            &tiny,
            &DeclickConfig {
                min_amplitude: 0.0,
                ..DeclickConfig::default()
            },
        )
        .unwrap();
        assert_eq!(t.frames(), 2);
        assert!(
            declick(&mono(sr, vec![]), &DeclickConfig::default())
                .unwrap()
                .samples()
                .is_empty()
        );
        let nan = declick(&mono(sr, vec![f32::NAN; 50]), &DeclickConfig::default()).unwrap();
        assert!(nan.samples().iter().all(|v| *v == 0.0));
        let dc = mono(sr, vec![0.5; 500]);
        assert_eq!(declick(&dc, &DeclickConfig::default()).unwrap(), dc);
    }

    #[test]
    fn repair_region_cases() {
        let mut x = vec![0.0, 1.0, 9.0, 9.0, 4.0, 5.0];
        repair_region(&mut x, 2, 4); // cubic through a line
        assert!((x[2] - 2.0).abs() < 1e-5 && (x[3] - 3.0).abs() < 1e-5);
        let mut y = vec![1.0, 9.0, 3.0];
        repair_region(&mut y, 1, 2); // linear
        assert!((y[1] - 2.0).abs() < 1e-6);
        let mut z = vec![9.0, 9.0, 2.0];
        repair_region(&mut z, 0, 2); // hold right
        assert_eq!(z, vec![2.0, 2.0, 2.0]);
        let mut w = vec![2.0, 9.0, 9.0];
        repair_region(&mut w, 1, 3); // hold left
        assert_eq!(w, vec![2.0, 2.0, 2.0]);
        let mut v = vec![9.0, 9.0];
        repair_region(&mut v, 0, 2);
        assert_eq!(v, vec![0.0, 0.0]);
    }

    #[test]
    fn declick_config_errors() {
        let a = mono(8000, vec![0.0; 10]);
        for cfg in [
            DeclickConfig {
                threshold: 1.0,
                ..DeclickConfig::default()
            },
            DeclickConfig {
                min_amplitude: -0.1,
                ..DeclickConfig::default()
            },
            DeclickConfig {
                max_click_secs: 1.0,
                ..DeclickConfig::default()
            },
            DeclickConfig {
                threshold: f64::NAN,
                ..DeclickConfig::default()
            },
        ] {
            assert!(declick(&a, &cfg).is_err());
            assert!(find_clicks(&a, &cfg).is_err());
        }
    }

    // ----- de-reverb -----

    /// Bursts of noise convolved with an exponentially decaying noise impulse response.
    fn reverberant(sr: u32) -> (Vec<f32>, Vec<f32>) {
        let n = (3.0 * f64::from(sr)) as usize;
        let mut dry = vec![0.0f32; n];
        let mut rng = Rng::new(21);
        // 100 ms voiced-ish bursts every second.
        for start in [4000usize, 20_000, 36_000] {
            for i in 0..1600 {
                let t = i as f64 / f64::from(sr);
                let tone: f64 = (1..=6)
                    .map(|h| (2.0 * PI * 180.0 * f64::from(h) * t).sin())
                    .sum();
                dry[start + i] = (0.1 * tone) as f32 * (rng.unit() * 0.2 + 0.9);
            }
        }
        let rt60 = 0.5;
        let ir_len = (0.6 * f64::from(sr)) as usize;
        let mut ir = vec![0.0f32; ir_len];
        let mut rng = Rng::new(33);
        ir[0] = 1.0;
        for (i, v) in ir.iter_mut().enumerate().skip(1) {
            let t = i as f64 / f64::from(sr);
            *v = rng.signed() * 0.35 * 10f32.powf((-3.0 * t / rt60) as f32);
        }
        let mut wet = vec![0.0f32; n];
        for (i, &d) in dry.iter().enumerate() {
            if d != 0.0 {
                for (j, &h) in ir.iter().enumerate() {
                    if i + j < n {
                        wet[i + j] += d * h;
                    }
                }
            }
        }
        (dry, wet)
    }

    #[test]
    fn dereverb_shortens_tail_and_keeps_direct_sound() {
        let sr = 16000;
        let (_, wet) = reverberant(sr);
        let a = mono(sr, wet.clone());
        let out = reduce_reverb(&a, &DereverbConfig::default()).unwrap();
        // Tail after the first burst (burst ends at 5600; look 150..350 ms later).
        let tail = |x: &[f32]| rms(&x[8000..11_200]);
        let ratio_db = 20.0 * (tail(out.samples()) / tail(&wet)).log10();
        assert!(ratio_db <= -3.0, "tail only {ratio_db:.2} dB down");
        // Direct sound (burst body) is kept within 3 dB.
        let body = |x: &[f32]| rms(&x[4200..5400]);
        let keep = 20.0 * (body(out.samples()) / body(&wet)).log10();
        assert!(keep > -3.0, "body changed {keep:.2} dB");
        assert_eq!(out, reduce_reverb(&a, &DereverbConfig::default()).unwrap());
    }

    #[test]
    fn dereverb_edges_and_errors() {
        let sr = 16000;
        let a = mono(sr, white(8000, 1, 0.1));
        // Zero strength and empty pass through.
        let off = DereverbConfig {
            strength: 0.0,
            ..DereverbConfig::default()
        };
        assert_eq!(reduce_reverb(&a, &off).unwrap(), a);
        assert_eq!(
            reduce_reverb(&mono(sr, vec![]), &DereverbConfig::default())
                .unwrap()
                .frames(),
            0
        );
        // Silence and NaN.
        let s = reduce_reverb(&mono(sr, vec![0.0; 4000]), &DereverbConfig::default()).unwrap();
        assert!(s.samples().iter().all(|v| *v == 0.0));
        let n = reduce_reverb(&mono(sr, vec![f32::NAN; 4000]), &DereverbConfig::default()).unwrap();
        assert!(n.samples().iter().all(|v| v.is_finite()));
        // Stereo keeps shape; extreme sample rates work.
        let st = Audio::from_interleaved(sr, 2, white(6000, 2, 0.1)).unwrap();
        let o = reduce_reverb(&st, &DereverbConfig::default()).unwrap();
        assert_eq!((o.channels(), o.frames()), (2, 3000));
        assert_eq!(
            reduce_reverb(&mono(100, white(500, 3, 0.1)), &DereverbConfig::default())
                .unwrap()
                .frames(),
            500
        );
        assert_eq!(
            reduce_reverb(
                &mono(384_000, white(3000, 3, 0.1)),
                &DereverbConfig::default()
            )
            .unwrap()
            .frames(),
            3000
        );
        for cfg in [
            DereverbConfig {
                rt60_secs: 0.0,
                ..DereverbConfig::default()
            },
            DereverbConfig {
                delay_secs: 1.0,
                ..DereverbConfig::default()
            },
            DereverbConfig {
                strength: 5.0,
                ..DereverbConfig::default()
            },
            DereverbConfig {
                max_reduction_db: -1.0,
                ..DereverbConfig::default()
            },
            DereverbConfig {
                fft_size: 100,
                ..DereverbConfig::default()
            },
            DereverbConfig {
                strength: f64::NAN,
                ..DereverbConfig::default()
            },
        ] {
            assert!(reduce_reverb(&a, &cfg).is_err(), "{cfg:?}");
        }
    }

    #[test]
    fn dereverb_steady_tone_attenuation_is_bounded() {
        let sr = 16000;
        let tone = mono(sr, sine(sr, 700.0, 0.4, 16000));
        let out = reduce_reverb(&tone, &DereverbConfig::default()).unwrap();
        let loss = db(amp_at(out.samples(), sr, 700.0, 4000), 0.4);
        assert!(loss > -4.0 && loss < 0.5, "{loss}");
    }

    // ----- voice enhance -----

    #[test]
    fn voice_neutral_is_identity_and_sanitizes() {
        let sr = 16000;
        let x = speech(sr, 1.0);
        let a = mono(sr, x);
        assert_eq!(
            enhance_voice(&a, &VoiceEnhanceConfig::neutral()).unwrap(),
            a
        );
        let nan = mono(sr, vec![f32::NAN, 0.5]);
        assert_eq!(
            enhance_voice(&nan, &VoiceEnhanceConfig::neutral())
                .unwrap()
                .samples(),
            &[0.0, 0.5]
        );
        assert_eq!(
            enhance_voice(&mono(sr, vec![]), &VoiceEnhanceConfig::default())
                .unwrap()
                .frames(),
            0
        );
    }

    #[test]
    fn voice_high_pass_removes_rumble() {
        let sr = 48000;
        let n = 48000;
        let x = mix(&sine(sr, 30.0, 0.3, n), &sine(sr, 1000.0, 0.2, n));
        let cfg = VoiceEnhanceConfig {
            gate_range_db: 0.0,
            presence_gain_db: 0.0,
            comp_ratio: 1.0,
            makeup_db: 0.0,
            ..VoiceEnhanceConfig::default()
        };
        let y = enhance_voice(&mono(sr, x.clone()), &cfg).unwrap();
        let rumble = db(
            amp_at(&x, sr, 30.0, 24000),
            amp_at(y.samples(), sr, 30.0, 24000),
        );
        assert!(rumble >= 12.0, "{rumble}");
        let voice = db(
            amp_at(y.samples(), sr, 1000.0, 24000),
            amp_at(&x, sr, 1000.0, 24000),
        );
        assert!(voice.abs() < 0.2, "{voice}");
    }

    #[test]
    fn voice_gate_attenuates_quiet_noise_and_passes_speech() {
        let sr = 16000;
        let mut x = white(16000, 1, 0.001); // -60 dBFS peak: below the -50 dB gate
        x.extend(sine(sr, 500.0, 0.5, 16000));
        let cfg = VoiceEnhanceConfig {
            high_pass_hz: 0.0,
            presence_gain_db: 0.0,
            comp_ratio: 1.0,
            makeup_db: 0.0,
            gate_range_db: 30.0,
            ..VoiceEnhanceConfig::default()
        };
        let y = enhance_voice(&mono(sr, x.clone()), &cfg).unwrap();
        let quiet = db(rms(&x[4000..14000]), rms(&y.samples()[4000..14000]));
        assert!(quiet >= 25.0, "{quiet}");
        let loud = db(rms(&y.samples()[20000..30000]), rms(&x[20000..30000]));
        assert!(loud.abs() < 0.1, "{loud}");
    }

    #[test]
    fn voice_compressor_reduces_dynamic_range() {
        let sr = 16000;
        let mut x = sine(sr, 500.0, 0.05, 16000);
        x.extend(sine(sr, 500.0, 0.8, 16000));
        let cfg = VoiceEnhanceConfig {
            high_pass_hz: 0.0,
            gate_range_db: 0.0,
            presence_gain_db: 0.0,
            comp_threshold_db: -30.0,
            comp_ratio: 4.0,
            comp_attack_secs: 0.001,
            makeup_db: 0.0,
            ..VoiceEnhanceConfig::default()
        };
        let y = enhance_voice(&mono(sr, x.clone()), &cfg).unwrap();
        let in_range = db(rms(&x[24000..30000]), rms(&x[4000..10000]));
        let out_range = db(
            rms(&y.samples()[24000..30000]),
            rms(&y.samples()[4000..10000]),
        );
        // Expected: 24.1 dB input range, loud part ~ (0.8 -> -2 dBFS) is 28 dB over threshold = 21 dB cut.
        assert!(
            out_range < in_range - 12.0,
            "{in_range:.1} -> {out_range:.1}"
        );
        // Make-up gain is applied linearly.
        let up = VoiceEnhanceConfig {
            comp_ratio: 1.0,
            makeup_db: 6.0,
            ..cfg.clone()
        };
        let z = enhance_voice(&mono(sr, x.clone()), &up).unwrap();
        assert!((db(rms(z.samples()), rms(&x)) - 6.0).abs() < 0.01);
    }

    #[test]
    fn voice_presence_boost_and_defaults_stereo() {
        let sr = 48000;
        let x = sine(sr, 3000.0, 0.1, 48000);
        let cfg = VoiceEnhanceConfig {
            high_pass_hz: 0.0,
            gate_range_db: 0.0,
            comp_ratio: 1.0,
            makeup_db: 0.0,
            presence_gain_db: 6.0,
            presence_q: 1.0,
            ..VoiceEnhanceConfig::default()
        };
        let y = enhance_voice(&mono(sr, x.clone()), &cfg).unwrap();
        let boost = db(
            amp_at(y.samples(), sr, 3000.0, 24000),
            amp_at(&x, sr, 3000.0, 24000),
        );
        assert!((boost - 6.0).abs() < 0.1, "{boost}");
        // Default chain on stereo keeps shape and stays finite; the same input yields the same output.
        let inter: Vec<f32> = speech(sr, 1.0)
            .iter()
            .flat_map(|v| [*v, 0.5 * *v])
            .collect();
        let st = Audio::from_interleaved(sr, 2, inter).unwrap();
        let o1 = enhance_voice(&st, &VoiceEnhanceConfig::default()).unwrap();
        assert_eq!((o1.channels(), o1.frames()), (2, 48000));
        assert!(o1.samples().iter().all(|v| v.is_finite()));
        assert_eq!(
            o1,
            enhance_voice(&st, &VoiceEnhanceConfig::default()).unwrap()
        );
    }

    #[test]
    fn voice_config_errors() {
        let a = mono(16000, vec![0.0; 100]);
        let d = VoiceEnhanceConfig::default;
        let bad = [
            VoiceEnhanceConfig {
                high_pass_hz: 5.0,
                ..d()
            },
            VoiceEnhanceConfig {
                high_pass_hz: 900.0,
                ..d()
            },
            VoiceEnhanceConfig {
                gate_threshold_db: 1.0,
                ..d()
            },
            VoiceEnhanceConfig {
                gate_range_db: 100.0,
                ..d()
            },
            VoiceEnhanceConfig {
                gate_attack_secs: 0.0,
                ..d()
            },
            VoiceEnhanceConfig {
                gate_release_secs: 0.0,
                ..d()
            },
            VoiceEnhanceConfig {
                gate_hold_secs: -1.0,
                ..d()
            },
            VoiceEnhanceConfig {
                presence_hz: 100.0,
                ..d()
            },
            VoiceEnhanceConfig {
                presence_gain_db: 20.0,
                ..d()
            },
            VoiceEnhanceConfig {
                presence_q: 0.0,
                ..d()
            },
            VoiceEnhanceConfig {
                comp_threshold_db: 5.0,
                ..d()
            },
            VoiceEnhanceConfig {
                comp_ratio: 0.5,
                ..d()
            },
            VoiceEnhanceConfig {
                comp_attack_secs: 0.0,
                ..d()
            },
            VoiceEnhanceConfig {
                comp_release_secs: 10.0,
                ..d()
            },
            VoiceEnhanceConfig {
                makeup_db: 30.0,
                ..d()
            },
            VoiceEnhanceConfig {
                makeup_db: f64::NAN,
                ..d()
            },
        ];
        for cfg in bad {
            assert!(enhance_voice(&a, &cfg).is_err(), "{cfg:?}");
        }
        // Frequencies beyond Nyquist of a low-rate stream.
        let low = mono(1000, vec![0.0; 100]);
        assert!(enhance_voice(&low, &d()).is_err()); // presence 3 kHz > 490 Hz
        let ok_low = VoiceEnhanceConfig {
            presence_gain_db: 0.0,
            ..d()
        };
        assert!(enhance_voice(&low, &ok_low).is_ok());
        let hp_low = mono(60, vec![0.0; 100]);
        assert!(
            enhance_voice(
                &hp_low,
                &VoiceEnhanceConfig {
                    presence_gain_db: 0.0,
                    ..d()
                }
            )
            .is_err()
        );
    }

    // ----- property tests -----

    fn arb_audio() -> impl Strategy<Value = Audio> {
        (
            prop::sample::select(vec![1u32, 100, 8000, 44100, 96000]),
            1u16..=3,
            prop::collection::vec(
                prop_oneof![
                    -2.0f32..2.0,
                    Just(f32::NAN),
                    Just(f32::INFINITY),
                    Just(f32::NEG_INFINITY)
                ],
                0..400,
            ),
        )
            .prop_map(|(sr, ch, mut s)| {
                let keep = s.len() / usize::from(ch) * usize::from(ch);
                s.truncate(keep);
                Audio::from_interleaved(sr, ch, s).unwrap()
            })
    }

    fn same_shape_finite(a: &Audio, b: &Audio) -> bool {
        a.sample_rate() == b.sample_rate()
            && a.channels() == b.channels()
            && a.frames() == b.frames()
            && b.samples().iter().all(|v| v.is_finite())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

        #[test]
        fn never_panics_and_keeps_shape(a in arb_audio()) {
            let nr = NoiseReductionConfig { fft_size: 64, ..NoiseReductionConfig::default() };
            prop_assert!(same_shape_finite(&a, &reduce_noise(&a, None, &nr).unwrap()));
            prop_assert!(same_shape_finite(&a, &remove_hum(&a, &HumConfig::default()).unwrap()));
            prop_assert!(same_shape_finite(&a, &declick(&a, &DeclickConfig::default()).unwrap()));
            let dr = DereverbConfig { fft_size: 64, ..DereverbConfig::default() };
            prop_assert!(same_shape_finite(&a, &reduce_reverb(&a, &dr).unwrap()));
            let ve = VoiceEnhanceConfig { high_pass_hz: 0.0, presence_gain_db: 0.0, ..VoiceEnhanceConfig::default() };
            prop_assert!(same_shape_finite(&a, &enhance_voice(&a, &ve).unwrap()));
            prop_assert!(detect_mains(&a, 12.0).is_ok());
        }

        #[test]
        fn noise_reduction_never_amplifies_energy_much(seed in 0u64..1000) {
            // The gain mask is bounded by 1, so output energy cannot exceed input energy by more
            // than reconstruction error.
            let x = white(4000, seed, 0.3);
            let out = reduce_noise(&mono(8000, x.clone()), None, &NoiseReductionConfig::default()).unwrap();
            prop_assert!(rms(out.samples()) <= rms(&x) * 1.05);
        }

        #[test]
        fn hum_removal_is_deterministic(seed in 0u64..1000) {
            let a = mono(8000, white(1000, seed, 0.5));
            let cfg = HumConfig { frequency: HumFrequency::Mains(Mains::Hz50), ..HumConfig::default() };
            prop_assert_eq!(remove_hum(&a, &cfg).unwrap(), remove_hum(&a, &cfg).unwrap());
        }
    }
}
