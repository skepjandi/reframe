//! The mixer: sums sources into a master buffer with sample-exact placement.
//!
//! # Model
//!
//! A [`Mixer`] is built once from a [`MixConfig`] and a list of [`AudioSource`]s. Building
//! validates everything and converts every [`Ticks`] value to master-rate samples; after that
//! [`Mixer::render_block`] is the real-time-safe entry point: it allocates nothing (all scratch
//! space is reserved in `Mixer::new`), takes no locks and does no I/O. [`mix`] and
//! [`Mixer::render_range`] are the offline wrappers used by export.
//!
//! Each source contributes `gain * pan * fade_in * fade_out * keyframes * sample` per frame; all
//! of those are linear, so before the master limiter the mix is exactly linear in its sources
//! (property-tested). Source `start` is converted with [`Ticks::to_samples_floor`], so a start
//! built with `Ticks::from_samples(rate, n)` lands on master frame `n` exactly.
//!
//! # Speed
//!
//! `speed` here is *varispeed*: the source is read at `speed` times the rate with 4-point
//! Catmull-Rom interpolation, so pitch changes with it. For pitch-preserving speed changes render
//! the clip once with [`crate::stretch::time_stretch`] and use `speed = 1.0`. The same
//! interpolation covers a source whose sample rate differs from the master rate (draft quality;
//! export should pre-convert with [`crate::resample::resample`]).

use crate::channels::channel_matrix;
use crate::error::{AudioError, Result, check_channels, check_range, check_rate, invalid};
use crate::fade::{Fade, FadeCurve, Interp};
use crate::units::{db_to_lin, sane};
use reframe_core::Ticks;
use reframe_frame::Audio;
use std::ops::Range;
use std::sync::Arc;

/// Frames of source data staged per chunk. Fixed so the render path never allocates.
const SCRATCH_FRAMES: usize = 4096;
/// Largest source-frames-per-output-frame ratio (speed times rate ratio) accepted.
const MAX_RATIO: f64 = 512.0;
/// Largest offline render, in samples (`frames * channels`).
pub const MAX_OFFLINE_SAMPLES: u64 = 1 << 30;

/// Random-access source of audio. Implement it to stream from a decoder; `Audio` implements it
/// for in-memory buffers.
pub trait SampleProvider: Send + Sync {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Total number of frames.
    fn frames(&self) -> u64;
    /// Fill `out` (a whole number of frames) with the frames starting at `start`. Frames outside
    /// `0..frames()` must be written as silence. Called on the render thread: do not allocate.
    fn read(&self, start: i64, out: &mut [f32]);
    /// Announces that `frames` frames from `start` are read in about `due` frames, and says
    /// whether they are there now. Must not wait. Sound in memory is always there.
    fn prepare(&self, _start: i64, _frames: usize, _due: i64) -> bool {
        true
    }
}

impl SampleProvider for Audio {
    fn sample_rate(&self) -> u32 {
        Audio::sample_rate(self)
    }
    fn channels(&self) -> u16 {
        Audio::channels(self)
    }
    fn frames(&self) -> u64 {
        Audio::frames(self) as u64
    }
    fn read(&self, start: i64, out: &mut [f32]) {
        let ch = usize::from(Audio::channels(self));
        let n = out.len() / ch;
        let total = Audio::frames(self) as i64;
        out.fill(0.0);
        let lo = start.max(0);
        let hi = start.saturating_add(n as i64).min(total);
        if hi <= lo {
            return;
        }
        let src = &self.samples()[lo as usize * ch..hi as usize * ch];
        let at = (lo - start) as usize * ch;
        out[at..at + src.len()].copy_from_slice(src);
    }
}

/// Master-bus protection applied after summing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Limit {
    /// Leave the sum untouched (values may exceed 1.0).
    Off,
    /// Memoryless soft clipper: identity up to `threshold` (0 < t < 1), then a `tanh` knee that
    /// approaches 1.0 (and rounds to it in `f32` for very hot input). Monotonic, continuous with continuous slope.
    Soft { threshold: f32 },
    /// Clamp to -1..=1.
    Hard,
    /// Soft clipper with a 0.8 threshold.
    #[default]
    Default,
}

impl Limit {
    #[inline]
    pub fn apply(self, x: f32) -> f32 {
        match self {
            Limit::Off => x,
            Limit::Hard => x.clamp(-1.0, 1.0),
            Limit::Soft { threshold } => soft_clip(x, threshold),
            Limit::Default => soft_clip(x, 0.8),
        }
    }
}

/// The soft-clip transfer curve used by [`Limit::Soft`].
#[inline]
pub fn soft_clip(x: f32, threshold: f32) -> f32 {
    let a = x.abs();
    if a <= threshold {
        x
    } else {
        let knee = 1.0 - threshold;
        (threshold + knee * ((a - threshold) / knee).tanh()).copysign(x)
    }
}

/// Master format and bus settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixConfig {
    pub sample_rate: u32,
    /// 1 (mono), 2 (stereo) or 6 (5.1).
    pub channels: u16,
    pub master_gain_db: f32,
    pub limit: Limit,
}

impl MixConfig {
    pub fn new(sample_rate: u32, channels: u16) -> MixConfig {
        MixConfig {
            sample_rate,
            channels,
            master_gain_db: 0.0,
            limit: Limit::Default,
        }
    }
}

/// One clip on the timeline.
#[derive(Clone)]
pub struct AudioSource {
    pub provider: Arc<dyn SampleProvider>,
    /// Timeline position of the clip's first output frame (may be negative).
    pub start: Ticks,
    /// Offset into the source where the clip begins (the trim in-point), in source time.
    pub trim_start: Ticks,
    /// Clip length on the timeline; `None` plays the source to its end.
    pub duration: Option<Ticks>,
    pub gain_db: f32,
    /// -1 (hard left) to +1 (hard right). Constant-power: `L = sqrt2 cos`, `R = sqrt2 sin` of
    /// `(pan + 1) pi/4`, so centre is unity and the sides are +3 dB / silent. Applied to the
    /// first two master channels; ignored on a mono master.
    pub pan: f32,
    /// `(time since clip start, pan)`, linearly interpolated and clamped to the clip.
    pub pan_keyframes: Vec<(Ticks, f32)>,
    pub mute: bool,
    pub fade_in: Fade,
    pub fade_out: Fade,
    /// `(time since clip start, linear gain)`; any order, times are clamped to the clip.
    pub volume_keyframes: Vec<(Ticks, f32)>,
    pub keyframe_interp: Interp,
    /// Varispeed factor, 0.05 to 16.
    pub speed: f32,
}

impl AudioSource {
    /// Unity-gain, centred source starting at time zero.
    pub fn new(provider: Arc<dyn SampleProvider>) -> AudioSource {
        AudioSource {
            provider,
            start: Ticks::ZERO,
            trim_start: Ticks::ZERO,
            duration: None,
            gain_db: 0.0,
            pan: 0.0,
            pan_keyframes: Vec::new(),
            mute: false,
            fade_in: Fade::NONE,
            fade_out: Fade::NONE,
            volume_keyframes: Vec::new(),
            keyframe_interp: Interp::Linear,
            speed: 1.0,
        }
    }

    pub fn from_audio(audio: Audio) -> AudioSource {
        AudioSource::new(Arc::new(audio))
    }

    pub fn at(mut self, start: Ticks) -> AudioSource {
        self.start = start;
        self
    }
}

impl std::fmt::Debug for AudioSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioSource")
            .field("rate", &self.provider.sample_rate())
            .field("channels", &self.provider.channels())
            .field("frames", &self.provider.frames())
            .field("start", &self.start)
            .field("gain_db", &self.gain_db)
            .field("pan", &self.pan)
            .field("mute", &self.mute)
            .field("speed", &self.speed)
            .finish()
    }
}

struct Prepared {
    provider: Arc<dyn SampleProvider>,
    src_ch: usize,
    /// `master_ch x src_ch`, row-major, with the pan gains folded into rows 0 and 1.
    matrix: Vec<f32>,
    start: i64,
    len: i64,
    trim_src: i64,
    ratio: f64,
    unity: bool,
    gain: f32,
    fade_in_len: i64,
    fade_in: FadeCurve,
    fade_out_len: i64,
    fade_out: FadeCurve,
    keyframes: Vec<(f64, f32)>,
    interp: Interp,
    pan_keyframes: Vec<(f64, f32)>,
    base_pan: f32,
}

impl Prepared {
    #[inline]
    fn envelope(&self, l: i64) -> f32 {
        let mut g = self.gain;
        if self.fade_in_len > 0 && l < self.fade_in_len {
            g *= self.fade_in.gain(l as f32 / self.fade_in_len as f32);
        }
        let to_end = self.len - l;
        if self.fade_out_len > 0 && to_end < self.fade_out_len {
            g *= self.fade_out.gain(to_end as f32 / self.fade_out_len as f32);
        }
        if !self.keyframes.is_empty() {
            let lf = l as f64;
            let idx = self.keyframes.partition_point(|k| k.0 <= lf);
            g *= if idx == 0 {
                self.keyframes[0].1
            } else if idx == self.keyframes.len() {
                self.keyframes[idx - 1].1
            } else {
                let (t0, v0) = self.keyframes[idx - 1];
                let (t1, v1) = self.keyframes[idx];
                self.interp.apply(v0, v1, ((lf - t0) / (t1 - t0)) as f32)
            };
        }
        g
    }
    #[inline]
    fn pan_gains(&self, l: i64) -> Option<(f32, f32)> {
        if self.pan_keyframes.is_empty() {
            return None;
        }
        let lf = l as f64;
        let idx = self.pan_keyframes.partition_point(|k| k.0 <= lf);
        let pan = if idx == 0 {
            self.base_pan
        } else if idx == self.pan_keyframes.len() {
            self.pan_keyframes[idx - 1].1
        } else {
            let (t0, v0) = self.pan_keyframes[idx - 1];
            let (t1, v1) = self.pan_keyframes[idx];
            self.interp.apply(v0, v1, ((lf - t0) / (t1 - t0)) as f32)
        };
        let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        Some((
            std::f32::consts::SQRT_2 * angle.cos(),
            std::f32::consts::SQRT_2 * angle.sin(),
        ))
    }
}

/// Catmull-Rom interpolation between `p1` and `p2` at fraction `t`.
#[inline]
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let a = -0.5 * p0 + 1.5 * p1 - 1.5 * p2 + 0.5 * p3;
    let b = p0 - 2.5 * p1 + 2.0 * p2 - 0.5 * p3;
    let c = -0.5 * p0 + 0.5 * p2;
    ((a * t + b) * t + c) * t + p1
}

/// A validated, ready-to-render set of sources.
pub struct Mixer {
    config: MixConfig,
    sources: Vec<Prepared>,
    scratch: Vec<f32>,
    master_gain: f32,
}

impl Mixer {
    pub fn new(config: MixConfig, sources: Vec<AudioSource>) -> Result<Mixer> {
        check_rate(config.sample_rate)?;
        check_channels(config.channels)?;
        if !matches!(config.channels, 1 | 2 | 6) {
            return Err(AudioError::UnsupportedChannels {
                from: config.channels,
                to: config.channels,
            });
        }
        check_range("master_gain_db", config.master_gain_db, -200.0, 200.0)?;
        if let Limit::Soft { threshold } = config.limit
            && !(threshold.is_finite() && threshold > 0.0 && threshold < 1.0)
        {
            return Err(invalid(
                "threshold",
                "soft limit threshold must be in (0, 1)",
            ));
        }
        let master_ticks = Ticks::from_samples(config.sample_rate, 1)?.0;
        let mut prepared = Vec::with_capacity(sources.len());
        for src in &sources {
            if src.mute {
                continue;
            }
            prepared.push(prepare(&config, master_ticks, src)?);
        }
        Ok(Mixer {
            config,
            sources: prepared,
            scratch: vec![0.0; SCRATCH_FRAMES * 8],
            master_gain: db_to_lin(config.master_gain_db),
        })
    }

    pub fn config(&self) -> MixConfig {
        self.config
    }

    /// Number of audible (non-muted) sources.
    pub fn active_sources(&self) -> usize {
        self.sources.len()
    }

    /// Master frame just past the end of the last audible source (0 when there are none).
    pub fn end_frame(&self) -> i64 {
        self.sources
            .iter()
            .map(|s| s.start.saturating_add(s.len))
            .max()
            .unwrap_or(0)
            .max(0)
    }

    /// Render `out.len() / channels` master frames starting at timeline frame `start_frame`.
    ///
    /// Real-time safe: no allocation, locking or I/O, and every internal buffer is reserved by
    /// [`Mixer::new`] (see `render_block_never_reallocates`). `out` is overwritten. Any block size and
    /// any `start_frame`, including negative, work; splitting a render into blocks gives
    /// bit-identical output.
    pub fn render_block(&mut self, start_frame: i64, out: &mut [f32]) -> Result<()> {
        let oc = usize::from(self.config.channels);
        if !out.len().is_multiple_of(oc) {
            return Err(AudioError::BadBufferLength {
                len: out.len(),
                channels: self.config.channels,
            });
        }
        out.fill(0.0);
        for src in &self.sources {
            render_source(src, &mut self.scratch, start_frame, out, oc);
        }
        let (gain, limit) = (self.master_gain, self.config.limit);
        for s in out.iter_mut() {
            *s = limit.apply(sane(*s * gain));
        }
        Ok(())
    }

    /// Announces the next `frames` master frames to the sources, `due` frames before they are
    /// rendered. Returns whether every source has what it needs for them.
    pub fn prepare(&self, start_frame: i64, frames: usize, due: i64) -> bool {
        let mut ready = true;
        for source in &self.sources {
            let end = start_frame.saturating_add(frames as i64);
            let from = start_frame.max(source.start) - source.start;
            let to = end.min(source.start.saturating_add(source.len)) - source.start;
            if from >= to {
                continue;
            }
            // As `render_source` reads: varispeed looks at the neighbours of a frame.
            let at = |frame: i64| (source.trim_src as f64 + frame as f64 * source.ratio) as i64;
            let (first, last) = if source.unity {
                (source.trim_src + from, source.trim_src + to)
            } else {
                (at(from) - 1, at(to) + 3)
            };
            let wait = due + (source.start + from - start_frame);
            let count = usize::try_from(last - first).unwrap_or(0);
            ready &= source.provider.prepare(first, count, wait);
        }
        ready
    }

    /// Offline render of `range`, delivered to `sink` in blocks of at most `block_frames`
    /// frames (the export path). Stops at the first error from `sink`.
    pub fn render_range(
        &mut self,
        range: Range<Ticks>,
        block_frames: usize,
        mut sink: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        if block_frames == 0 {
            return Err(invalid("block_frames", "must be greater than zero"));
        }
        let rate = self.config.sample_rate;
        let (start, end) = frame_span(&range, rate)?;
        let oc = usize::from(self.config.channels);
        let mut buf = vec![0.0f32; block_frames.min((end - start) as usize).max(1) * oc];
        let mut pos = start;
        while pos < end {
            let n = ((end - pos) as usize).min(block_frames);
            let block = &mut buf[..n * oc];
            self.render_block(pos, block)?;
            sink(block)?;
            pos += n as i64;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn scratch_capacity(&self) -> usize {
        self.scratch.capacity()
    }

    #[cfg(test)]
    pub(crate) fn scratch_ptr(&self) -> *const f32 {
        self.scratch.as_ptr()
    }
}

fn frame_span(range: &Range<Ticks>, rate: u32) -> Result<(i64, i64)> {
    if range.end < range.start {
        return Err(AudioError::BadRange);
    }
    Ok((
        range.start.to_samples_floor(rate)?,
        range.end.to_samples_floor(rate)?,
    ))
}

/// Mix `sources` over `range` into one buffer at the master format.
pub fn mix(sources: Vec<AudioSource>, config: MixConfig, range: Range<Ticks>) -> Result<Audio> {
    let (start, end) = frame_span(&range, config.sample_rate)?;
    let frames = (end - start) as u64;
    if frames.saturating_mul(u64::from(config.channels)) > MAX_OFFLINE_SAMPLES {
        return Err(AudioError::TooLong { frames });
    }
    let mut mixer = Mixer::new(config, sources)?;
    let mut samples = Vec::with_capacity(frames as usize * usize::from(config.channels));
    mixer.render_range(range, 8192, |block| {
        samples.extend_from_slice(block);
        Ok(())
    })?;
    Ok(Audio::from_interleaved(
        config.sample_rate,
        config.channels,
        samples,
    )?)
}

fn prepare(cfg: &MixConfig, master_ticks: i64, src: &AudioSource) -> Result<Prepared> {
    let src_rate = src.provider.sample_rate();
    let src_ch = src.provider.channels();
    check_rate(src_rate)?;
    check_channels(src_ch)?;
    check_range("gain_db", src.gain_db, -200.0, 200.0)?;
    check_range("pan", src.pan, -1.0, 1.0)?;
    check_range("speed", src.speed, 0.05, 16.0)?;
    let mut matrix =
        channel_matrix(src_ch, cfg.channels).ok_or(AudioError::UnsupportedChannels {
            from: src_ch,
            to: cfg.channels,
        })?;
    let oc = usize::from(cfg.channels);
    let ic = usize::from(src_ch);
    let dynamic_pan = !src.pan_keyframes.is_empty();
    if oc >= 2 && src.pan != 0.0 && !dynamic_pan {
        let angle = (src.pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let (l, r) = (
            std::f32::consts::SQRT_2 * angle.cos(),
            std::f32::consts::SQRT_2 * angle.sin(),
        );
        matrix[..ic].iter_mut().for_each(|v| *v *= l);
        matrix[ic..2 * ic].iter_mut().for_each(|v| *v *= r);
    }
    let ratio = f64::from(src.speed) * f64::from(src_rate) / f64::from(cfg.sample_rate);
    if ratio > MAX_RATIO {
        return Err(invalid(
            "speed",
            "speed times sample-rate ratio is too large",
        ));
    }
    if src.trim_start < Ticks::ZERO || src.duration.is_some_and(|d| d < Ticks::ZERO) {
        return Err(invalid(
            "trim_start",
            "trim and duration must not be negative",
        ));
    }
    let trim_src = src.trim_start.to_samples_floor(src_rate)?;
    let len = match src.duration {
        Some(d) => d.to_samples_floor(cfg.sample_rate)?,
        None => {
            let avail = (src.provider.frames() as i64)
                .saturating_sub(trim_src)
                .max(0);
            (avail as f64 / ratio).floor() as i64
        }
    };
    let fade_len = |f: &Fade| -> Result<i64> {
        if f.duration < Ticks::ZERO {
            return Err(invalid("fade", "duration must not be negative"));
        }
        Ok(f.duration.to_samples_floor(cfg.sample_rate)?.min(len))
    };
    let mut keyframes = Vec::with_capacity(src.volume_keyframes.len());
    for &(t, g) in &src.volume_keyframes {
        check_range("volume_keyframes", g, 0.0, 1000.0)?;
        keyframes.push((t.0 as f64 / master_ticks as f64, g));
    }
    keyframes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pan_keyframes = Vec::with_capacity(src.pan_keyframes.len());
    for &(t, pan) in &src.pan_keyframes {
        check_range("pan_keyframes", pan, -1.0, 1.0)?;
        pan_keyframes.push((t.0 as f64 / master_ticks as f64, pan));
    }
    pan_keyframes.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(Prepared {
        provider: Arc::clone(&src.provider),
        src_ch: ic,
        matrix,
        start: src.start.to_samples_floor(cfg.sample_rate)?,
        len,
        trim_src,
        ratio,
        unity: ratio == 1.0,
        gain: db_to_lin(src.gain_db),
        fade_in_len: fade_len(&src.fade_in)?,
        fade_in: src.fade_in.curve,
        fade_out_len: fade_len(&src.fade_out)?,
        fade_out: src.fade_out.curve,
        keyframes,
        interp: src.keyframe_interp,
        pan_keyframes,
        base_pan: src.pan,
    })
}

fn render_source(p: &Prepared, scratch: &mut [f32], block_start: i64, out: &mut [f32], oc: usize) {
    let frames = (out.len() / oc) as i64;
    let l_begin = (block_start.saturating_sub(p.start)).max(0);
    let l_end = block_start
        .saturating_add(frames)
        .saturating_sub(p.start)
        .min(p.len);
    if l_end <= l_begin {
        return;
    }
    let sc = p.src_ch;
    let max_chunk = if p.unity {
        SCRATCH_FRAMES as i64
    } else {
        (((SCRATCH_FRAMES - 6) as f64 / p.ratio).floor() as i64).max(1)
    };
    let mut l = l_begin;
    while l < l_end {
        let n = (l_end - l).min(max_chunk);
        let base = if p.unity {
            let base = p.trim_src + l;
            p.provider.read(base, &mut scratch[..n as usize * sc]);
            base
        } else {
            let first = (p.trim_src as f64 + l as f64 * p.ratio).floor() as i64;
            let last = (p.trim_src as f64 + (l + n - 1) as f64 * p.ratio).floor() as i64;
            let base = first - 1;
            let count = (last + 2 - base + 1) as usize;
            p.provider.read(base, &mut scratch[..count * sc]);
            base
        };
        for i in 0..n {
            let lf = l + i;
            let mut frame = [0.0f32; 8];
            if p.unity {
                frame[..sc].copy_from_slice(&scratch[i as usize * sc..(i as usize + 1) * sc]);
            } else {
                let s = p.trim_src as f64 + lf as f64 * p.ratio;
                let fl = s.floor();
                let t = (s - fl) as f32;
                let idx = (fl as i64 - base) as usize;
                for (c, v) in frame[..sc].iter_mut().enumerate() {
                    let at = |k: usize| scratch[(idx + k - 1) * sc + c];
                    *v = catmull_rom(at(0), at(1), at(2), at(3), t);
                }
            }
            let g = p.envelope(lf);
            let pan = p.pan_gains(lf);
            let o = ((p.start + lf - block_start) as usize) * oc;
            for c in 0..oc {
                let row = &p.matrix[c * sc..(c + 1) * sc];
                let mut acc = 0.0;
                for (m, v) in row.iter().zip(&frame[..sc]) {
                    acc += m * v;
                }
                let acc = match (c, pan) {
                    (0, Some((left, _))) => acc * left,
                    (1, Some((_, right))) => acc * right,
                    _ => acc,
                };
                out[o + c] += acc * g;
            }
        }
        l += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 48_000;

    fn ramp(frames: usize, ch: u16) -> Audio {
        let s: Vec<f32> = (0..frames * usize::from(ch))
            .map(|i| (i / usize::from(ch)) as f32 * 0.001 + 0.001)
            .collect();
        Audio::from_interleaved(R, ch, s).unwrap()
    }

    fn dc(frames: usize, ch: u16, v: f32) -> Audio {
        Audio::from_interleaved(R, ch, vec![v; frames * usize::from(ch)]).unwrap()
    }

    fn cfg(ch: u16) -> MixConfig {
        MixConfig {
            limit: Limit::Off,
            ..MixConfig::new(R, ch)
        }
    }

    fn at(n: i64) -> Ticks {
        Ticks::from_samples(R, n).unwrap()
    }

    fn run(src: Vec<AudioSource>, c: MixConfig, frames: i64) -> Vec<f32> {
        mix(src, c, Ticks::ZERO..at(frames)).unwrap().into_samples()
    }

    #[test]
    fn places_sample_exactly() {
        let a = ramp(10, 1);
        let out = run(
            vec![AudioSource::from_audio(a.clone()).at(at(7))],
            cfg(1),
            30,
        );
        assert!(out[..7].iter().all(|&v| v == 0.0));
        assert_eq!(&out[7..17], a.samples());
        assert!(out[17..].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn negative_start_and_range_offset() {
        let a = ramp(10, 1);
        let src = AudioSource::from_audio(a.clone()).at(at(-4));
        let out = mix(vec![src], cfg(1), at(0)..at(8)).unwrap();
        assert_eq!(&out.samples()[..6], &a.samples()[4..10]);
        assert_eq!(&out.samples()[6..], &[0.0, 0.0]);
        let src = AudioSource::from_audio(a.clone()).at(at(100));
        let out = mix(vec![src], cfg(1), at(103)..at(106)).unwrap();
        assert_eq!(out.samples(), &a.samples()[3..6]);
    }

    #[test]
    fn gain_mute_and_master() {
        let mut s = AudioSource::from_audio(dc(4, 1, 0.5));
        s.gain_db = -6.020_6;
        let out = run(vec![s.clone()], cfg(1), 4);
        assert!(out.iter().all(|v| (v - 0.25).abs() < 1e-4));
        s.mute = true;
        let m = Mixer::new(cfg(1), vec![s.clone()]).unwrap();
        assert_eq!(m.active_sources(), 0);
        assert_eq!(m.end_frame(), 0);
        assert!(run(vec![s], cfg(1), 4).iter().all(|&v| v == 0.0));
        let mut c = cfg(1);
        c.master_gain_db = 6.020_6;
        let out = run(vec![AudioSource::from_audio(dc(4, 1, 0.25))], c, 4);
        assert!(out.iter().all(|v| (v - 0.5).abs() < 1e-4));
    }

    #[test]
    fn pan_law() {
        let mut s = AudioSource::from_audio(dc(2, 1, 1.0));
        let c = run(vec![s.clone()], cfg(2), 2);
        assert!((c[0] - 1.0).abs() < 1e-6 && (c[1] - 1.0).abs() < 1e-6);
        s.pan = -1.0;
        let l = run(vec![s.clone()], cfg(2), 1);
        assert!((l[0] - std::f32::consts::SQRT_2).abs() < 1e-6 && l[1].abs() < 1e-6);
        s.pan = 1.0;
        let r = run(vec![s.clone()], cfg(2), 1);
        assert!(r[0].abs() < 1e-6 && (r[1] - std::f32::consts::SQRT_2).abs() < 1e-6);
        s.pan = 0.37;
        let p = run(vec![s.clone()], cfg(2), 1);
        assert!((p[0] * p[0] + p[1] * p[1] - 2.0).abs() < 1e-5);
        // Mono master ignores pan.
        let m = run(vec![s], cfg(1), 1);
        assert_eq!(m[0], 1.0);
    }

    #[test]
    fn channel_conversion_in_mix() {
        let st = Audio::from_interleaved(R, 2, vec![1.0, 0.0]).unwrap();
        assert_eq!(run(vec![AudioSource::from_audio(st)], cfg(1), 1), vec![0.5]);
        let five = Audio::from_interleaved(R, 6, vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0]).unwrap();
        let out = run(vec![AudioSource::from_audio(five)], cfg(2), 1);
        assert!((out[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        let tri = Audio::from_interleaved(R, 3, vec![0.0; 3]).unwrap();
        assert!(matches!(
            Mixer::new(cfg(2), vec![AudioSource::from_audio(tri)]),
            Err(AudioError::UnsupportedChannels { from: 3, to: 2 })
        ));
    }

    #[test]
    fn fades_are_exact() {
        let mut s = AudioSource::from_audio(dc(100, 1, 1.0));
        s.fade_in = Fade::new(at(10), FadeCurve::Linear);
        s.fade_out = Fade::new(at(20), FadeCurve::Linear);
        let out = run(vec![s], cfg(1), 100);
        for (i, v) in out.iter().enumerate().take(10) {
            assert!((v - i as f32 / 10.0).abs() < 1e-6, "{i}");
        }
        assert!(out[10..80].iter().all(|&v| v == 1.0));
        for i in 81..100 {
            assert!((out[i] - (100 - i) as f32 / 20.0).abs() < 1e-6, "{i}");
        }
        // A fade longer than the clip is clamped to the clip.
        let mut s = AudioSource::from_audio(dc(10, 1, 1.0));
        s.fade_in = Fade::new(at(1000), FadeCurve::EqualPower);
        let out = run(vec![s], cfg(1), 10);
        assert_eq!(out[0], 0.0);
        assert!(out[9] > 0.9);
    }

    #[test]
    fn keyframes_interpolate() {
        let mut s = AudioSource::from_audio(dc(100, 1, 1.0));
        s.volume_keyframes = vec![(at(60), 0.0), (at(20), 1.0), (at(40), 0.5)];
        let out = run(vec![s.clone()], cfg(1), 100);
        assert_eq!(out[0], 1.0);
        assert_eq!(out[20], 1.0);
        assert!((out[30] - 0.75).abs() < 1e-6);
        assert_eq!(out[40], 0.5);
        assert!((out[50] - 0.25).abs() < 1e-6);
        assert_eq!(out[60], 0.0);
        assert_eq!(out[99], 0.0);
        s.keyframe_interp = Interp::Hold;
        let out = run(vec![s.clone()], cfg(1), 100);
        assert_eq!(out[39], 1.0);
        assert_eq!(out[59], 0.5);
        // Two keyframes at the same time: the later one wins from that frame on.
        s.volume_keyframes = vec![(at(10), 0.0), (at(10), 1.0)];
        s.keyframe_interp = Interp::Linear;
        let out = run(vec![s], cfg(1), 20);
        assert_eq!(out[9], 0.0);
        assert_eq!(out[10], 1.0);
    }

    #[test]
    fn trim_and_duration() {
        let a = ramp(100, 1);
        let mut s = AudioSource::from_audio(a.clone());
        s.trim_start = at(10);
        s.duration = Some(at(5));
        s.start = at(2);
        let out = run(vec![s.clone()], cfg(1), 12);
        assert_eq!(&out[2..7], &a.samples()[10..15]);
        assert!(out[7..].iter().all(|&v| v == 0.0));
        s.duration = None;
        let m = Mixer::new(cfg(1), vec![s]).unwrap();
        assert_eq!(m.end_frame(), 2 + 90);
        // Trim beyond the end leaves an empty clip.
        let mut s = AudioSource::from_audio(a);
        s.trim_start = at(500);
        assert_eq!(Mixer::new(cfg(1), vec![s]).unwrap().end_frame(), 0);
    }

    #[test]
    fn varispeed_double_speed_reads_every_other_sample() {
        let a = ramp(200, 1);
        let mut s = AudioSource::from_audio(a.clone());
        s.speed = 2.0;
        let m = Mixer::new(cfg(1), vec![s.clone()]).unwrap();
        assert_eq!(m.end_frame(), 100);
        let out = run(vec![s], cfg(1), 100);
        for i in 1..90 {
            assert!((out[i] - a.samples()[2 * i]).abs() < 1e-5, "{i}");
        }
    }

    #[test]
    fn varispeed_half_speed_interpolates_a_ramp_linearly() {
        let a = ramp(200, 2);
        let mut s = AudioSource::from_audio(a);
        s.speed = 0.5;
        let out = run(vec![s], cfg(2), 100);
        // A linear ramp is reproduced exactly by Catmull-Rom.
        for i in 4..90 {
            let want = (i as f32 * 0.5) * 0.001 + 0.001;
            assert!((out[i * 2] - want).abs() < 1e-5, "{i}");
            assert!((out[i * 2 + 1] - want).abs() < 1e-5);
        }
    }

    #[test]
    fn rate_mismatch_is_converted_by_interpolation() {
        let a = Audio::from_interleaved(24_000, 1, (0..100).map(|i| i as f32 * 0.01).collect())
            .unwrap();
        let out = run(vec![AudioSource::from_audio(a)], cfg(1), 150);
        for i in 3..140 {
            assert!((out[i] - i as f32 * 0.005).abs() < 1e-4, "{i}");
        }
    }

    #[test]
    fn extreme_speed_still_renders() {
        let a = ramp(100_000, 1);
        let mut s = AudioSource::from_audio(a);
        s.speed = 16.0;
        let out = run(vec![s], cfg(1), 6000);
        assert!(out.iter().all(|v| v.is_finite()));
        let mut s = AudioSource::from_audio(dc(1000, 1, 1.0));
        s.speed = 0.05;
        assert!(run(vec![s], cfg(1), 2000).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn limiter_modes() {
        let loud = || vec![AudioSource::from_audio(dc(2, 1, 3.0))];
        assert_eq!(run(loud(), cfg(1), 2), vec![3.0, 3.0]);
        let mut c = cfg(1);
        c.limit = Limit::Hard;
        assert_eq!(run(loud(), c, 2), vec![1.0, 1.0]);
        c.limit = Limit::Default;
        let v = run(loud(), c, 1)[0];
        assert!(v > 0.8 && v <= 1.0);
        c.limit = Limit::Soft { threshold: 0.5 };
        let v = run(loud(), c, 1)[0];
        assert!(v > 0.5 && v <= 1.0);
        let quiet = run(vec![AudioSource::from_audio(dc(1, 1, -0.3))], c, 1);
        assert_eq!(quiet[0], -0.3);
        assert!(soft_clip(-3.0, 0.5) < -0.5);
        assert!(soft_clip(f32::INFINITY, 0.5) <= 1.0);
    }

    #[test]
    fn soft_clip_is_monotonic_and_bounded() {
        let mut last = f32::NEG_INFINITY;
        for i in -400..=400 {
            let y = soft_clip(i as f32 * 0.02, 0.6);
            assert!(y >= last && y.abs() <= 1.0);
            last = y;
        }
    }

    #[test]
    fn hostile_samples_become_silence() {
        let a = Audio::from_interleaved(R, 1, vec![f32::NAN, f32::INFINITY, 0.5]).unwrap();
        let out = run(vec![AudioSource::from_audio(a)], cfg(1), 3);
        assert_eq!(out, vec![0.0, 0.0, 0.5]);
    }

    #[test]
    fn validation_errors() {
        let ok = || AudioSource::from_audio(dc(4, 1, 0.1));
        let bad = |f: &dyn Fn(&mut AudioSource)| {
            let mut s = ok();
            f(&mut s);
            Mixer::new(cfg(1), vec![s]).is_err()
        };
        assert!(bad(&|s| s.gain_db = f32::NAN));
        assert!(bad(&|s| s.gain_db = 500.0));
        assert!(bad(&|s| s.pan = 1.5));
        assert!(bad(&|s| s.pan = f32::NAN));
        assert!(bad(&|s| s.speed = 0.0));
        assert!(bad(&|s| s.speed = f32::INFINITY));
        assert!(bad(&|s| s.speed = 100.0));
        assert!(bad(&|s| s.trim_start = Ticks(-1)));
        assert!(bad(&|s| s.duration = Some(Ticks(-1))));
        assert!(bad(&|s| s.fade_in.duration = Ticks(-1)));
        assert!(bad(&|s| s.volume_keyframes = vec![(Ticks::ZERO, -1.0)]));
        assert!(bad(&|s| s.volume_keyframes = vec![(Ticks::ZERO, f32::NAN)]));
        let weird =
            AudioSource::from_audio(Audio::from_interleaved(11_000, 1, vec![0.0; 4]).unwrap());
        assert!(matches!(
            Mixer::new(cfg(1), vec![weird]),
            Err(AudioError::Time(_))
        ));
        assert!(Mixer::new(MixConfig::new(0, 2), vec![]).is_err());
        assert!(Mixer::new(MixConfig::new(R, 0), vec![]).is_err());
        assert!(Mixer::new(MixConfig::new(R, 4), vec![]).is_err());
        let mut c = cfg(1);
        c.master_gain_db = f32::NAN;
        assert!(Mixer::new(c, vec![]).is_err());
        c = cfg(1);
        c.limit = Limit::Soft { threshold: 1.0 };
        assert!(Mixer::new(c, vec![]).is_err());
        c.limit = Limit::Soft {
            threshold: f32::NAN,
        };
        assert!(Mixer::new(c, vec![]).is_err());
    }

    #[test]
    fn offline_range_errors_and_limits() {
        assert_eq!(
            mix(vec![], cfg(1), at(5)..at(2)).unwrap_err(),
            AudioError::BadRange
        );
        assert_eq!(mix(vec![], cfg(2), at(5)..at(5)).unwrap().frames(), 0);
        let huge = Ticks(i64::MAX / 2);
        assert!(matches!(
            mix(vec![], cfg(2), Ticks::ZERO..huge),
            Err(AudioError::TooLong { .. })
        ));
        let mut m = Mixer::new(cfg(1), vec![]).unwrap();
        assert!(m.render_range(Ticks::ZERO..at(4), 0, |_| Ok(())).is_err());
        let err = m
            .render_range(Ticks::ZERO..at(4), 2, |_| Err(AudioError::Silent))
            .unwrap_err();
        assert_eq!(err, AudioError::Silent);
        assert!(matches!(
            mix(vec![], cfg(1), Ticks(i64::MIN)..Ticks(0)),
            Err(AudioError::Time(_)) | Ok(_) | Err(AudioError::TooLong { .. })
        ));
    }

    #[test]
    fn render_block_validates_length_and_is_block_invariant() {
        let mut s = AudioSource::from_audio(ramp(1000, 2)).at(at(13));
        s.fade_in = Fade::new(at(100), FadeCurve::EqualPower);
        s.pan = 0.3;
        s.speed = 1.5;
        let mut m = Mixer::new(MixConfig::new(R, 2), vec![s]).unwrap();
        assert!(m.render_block(0, &mut [0.0; 3]).is_err());
        let mut whole = vec![0.0; 2 * 1200];
        m.render_block(0, &mut whole).unwrap();
        let mut parts = vec![0.0; 2 * 1200];
        for (k, size) in [1usize, 7, 64, 500, 628].iter().enumerate() {
            let at_frame: usize = [0usize, 1, 8, 72, 572][k];
            m.render_block(
                at_frame as i64,
                &mut parts[at_frame * 2..(at_frame + size) * 2],
            )
            .unwrap();
        }
        assert_eq!(whole, parts);
    }

    #[test]
    fn large_blocks_use_chunking() {
        let a = ramp(20_000, 1);
        let out = run(vec![AudioSource::from_audio(a.clone())], cfg(1), 20_000);
        assert_eq!(out, a.samples());
        let mut s = AudioSource::from_audio(a);
        s.speed = 3.0;
        let out = run(vec![s], cfg(1), 6000);
        assert!(out.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn scratch_is_preallocated() {
        let m = Mixer::new(cfg(2), vec![]).unwrap();
        assert!(m.scratch_capacity() >= SCRATCH_FRAMES * 8);
        assert_eq!(m.config().channels, 2);
    }

    #[test]
    fn render_block_never_reallocates() {
        // The render path's only growable storage is `scratch`; its address and capacity must be
        // identical after rendering every shape of block through sources of every kind (an
        // allocation-counting allocator would need `unsafe`, which this crate forbids).
        let a = ramp(50_000, 2);
        let mut fast = AudioSource::from_audio(a.clone());
        fast.speed = 7.5;
        fast.volume_keyframes = vec![(at(10), 0.0), (at(9000), 2.0)];
        fast.fade_in = Fade::new(at(100), FadeCurve::Exponential);
        let mut slow = AudioSource::from_audio(ramp(30_000, 1));
        slow.speed = 0.3;
        slow.pan = 0.7;
        let mut m = Mixer::new(cfg(2), vec![AudioSource::from_audio(a), fast, slow]).unwrap();
        let (cap, ptr) = (m.scratch_capacity(), m.scratch_ptr());
        let mut out = vec![0.0f32; 20_000 * 2];
        for (i, frames) in [1usize, 2, 17, 255, 4096, 4097, 9000, 20_000]
            .into_iter()
            .enumerate()
        {
            m.render_block((i * 1000) as i64 - 300, &mut out[..frames * 2])
                .unwrap();
            assert_eq!(
                (m.scratch_capacity(), m.scratch_ptr()),
                (cap, ptr),
                "block {frames}"
            );
        }
    }

    #[test]
    fn provider_read_handles_edges() {
        let a = ramp(4, 2);
        let mut buf = [9.0; 12];
        SampleProvider::read(&a, -1, &mut buf);
        assert_eq!(&buf[..2], &[0.0, 0.0]);
        assert_eq!(&buf[2..10], a.samples());
        assert_eq!(&buf[10..], &[0.0, 0.0]);
        SampleProvider::read(&a, 100, &mut buf);
        assert!(buf.iter().all(|&v| v == 0.0));
        SampleProvider::read(&a, i64::MAX, &mut buf);
        assert!(buf.iter().all(|&v| v == 0.0));
        assert_eq!(SampleProvider::frames(&a), 4);
        assert_eq!(SampleProvider::sample_rate(&a), R);
        assert_eq!(SampleProvider::channels(&a), 2);
    }

    #[test]
    fn source_debug_and_defaults() {
        let s = AudioSource::from_audio(ramp(2, 1));
        assert!(format!("{s:?}").contains("AudioSource"));
        assert_eq!(s.speed, 1.0);
        assert_eq!(Limit::default(), Limit::Default);
    }
}
