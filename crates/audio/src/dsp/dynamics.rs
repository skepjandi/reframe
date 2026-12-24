//! Dynamics: compressor, lookahead brickwall limiter, noise gate, de-esser, sidechain ducker and
//! the offline auto-duck envelope.

use super::Processor;
use super::biquad::{Biquad, FilterKind};
use crate::error::{AudioError, Result, check_channels, check_range, check_rate, invalid};
use crate::units::{db_to_lin, ms_to_frames, sane, time_coeff};
use reframe_frame::Audio;
use std::ops::Range;

#[inline]
fn peak_db(frame: &[f32]) -> f32 {
    let p = frame.iter().fold(0.0f32, |m, &s| m.max(sane(s).abs()));
    if p <= 1e-6 { -120.0 } else { 20.0 * p.log10() }
}

// ---------------------------------------------------------------- compressor

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorParams {
    pub threshold_db: f32,
    /// Input dB over threshold per output dB over threshold; 1 = off, up to 100.
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// Width of the soft knee centred on the threshold (0 = hard knee).
    pub knee_db: f32,
    pub makeup_db: f32,
}

impl Default for CompressorParams {
    fn default() -> Self {
        CompressorParams {
            threshold_db: -18.0,
            ratio: 3.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        }
    }
}

/// Feed-forward peak compressor with channel-linked detection. Gain reduction is smoothed in
/// the dB domain with separate attack and release one-pole filters, so after a level step the
/// reduction reaches `1 - 1/e` of its target after exactly one time constant.
#[derive(Debug, Clone)]
pub struct Compressor {
    p: CompressorParams,
    channels: usize,
    attack: f32,
    release: f32,
    makeup: f32,
    reduction_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: u32, channels: u16, p: CompressorParams) -> Result<Compressor> {
        check_rate(sample_rate)?;
        check_channels(channels)?;
        check_range("threshold_db", p.threshold_db, -100.0, 0.0)?;
        check_range("ratio", p.ratio, 1.0, 100.0)?;
        check_range("attack_ms", p.attack_ms, 0.0, 5000.0)?;
        check_range("release_ms", p.release_ms, 0.0, 5000.0)?;
        check_range("knee_db", p.knee_db, 0.0, 48.0)?;
        check_range("makeup_db", p.makeup_db, -60.0, 60.0)?;
        Ok(Compressor {
            p,
            channels: usize::from(channels),
            attack: time_coeff(p.attack_ms, sample_rate),
            release: time_coeff(p.release_ms, sample_rate),
            makeup: p.makeup_db,
            reduction_db: 0.0,
        })
    }

    /// Static gain reduction in dB for an input `level_db` (the compression curve).
    pub fn static_reduction_db(&self, level_db: f32) -> f32 {
        let over = level_db - self.p.threshold_db;
        let slope = 1.0 - 1.0 / self.p.ratio;
        if 2.0 * over < -self.p.knee_db {
            0.0
        } else if self.p.knee_db > 0.0 && 2.0 * over.abs() <= self.p.knee_db {
            slope * (over + self.p.knee_db / 2.0).powi(2) / (2.0 * self.p.knee_db)
        } else {
            slope * over
        }
    }

    /// Current smoothed gain reduction in dB (>= 0).
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }
}

impl Processor for Compressor {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.channels) {
            let target = self.static_reduction_db(peak_db(frame));
            let coef = if target > self.reduction_db {
                self.attack
            } else {
                self.release
            };
            self.reduction_db = target + coef * (self.reduction_db - target);
            let g = db_to_lin(self.makeup - self.reduction_db);
            frame.iter_mut().for_each(|s| *s = sane(*s) * g);
        }
    }

    fn reset(&mut self) {
        self.reduction_db = 0.0;
    }
}

// ------------------------------------------------------------------- limiter

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimiterParams {
    /// Output ceiling in dBFS (at most 0).
    pub ceiling_db: f32,
    /// Lookahead (and attack) time, 0.1 to 50 ms.
    pub lookahead_ms: f32,
    /// Time for the gain to recover after a peak.
    pub release_ms: f32,
}

impl Default for LimiterParams {
    fn default() -> Self {
        LimiterParams {
            ceiling_db: -1.0,
            lookahead_ms: 5.0,
            release_ms: 80.0,
        }
    }
}

/// Lookahead brickwall limiter. The required gain `g[t] = ceiling / peak[t]` is turned into a
/// smooth envelope by a sliding minimum over the lookahead window followed by a moving average
/// of the same length. Every average term covers sample `t`, so the envelope never exceeds
/// `g[t]`: output peaks are provably at most the ceiling. Latency is `lookahead - 1` frames
/// (see [`Processor::latency_frames`]).
#[derive(Debug, Clone)]
pub struct Limiter {
    channels: usize,
    ceiling: f32,
    n: usize,
    release: f32,
    delay: Vec<f32>,
    delay_pos: usize,
    // monotonic deque of (index, value), capacity n + 1
    dq_idx: Vec<u64>,
    dq_val: Vec<f32>,
    dq_head: usize,
    dq_len: usize,
    mins: Vec<f32>,
    sum: f64,
    follow: f32,
    count: u64,
}

impl Limiter {
    pub fn new(sample_rate: u32, channels: u16, p: LimiterParams) -> Result<Limiter> {
        check_rate(sample_rate)?;
        check_channels(channels)?;
        check_range("ceiling_db", p.ceiling_db, -60.0, 0.0)?;
        check_range("lookahead_ms", p.lookahead_ms, 0.1, 50.0)?;
        check_range("release_ms", p.release_ms, 0.0, 5000.0)?;
        let n = ms_to_frames(p.lookahead_ms, sample_rate).max(1);
        let ch = usize::from(channels);
        Ok(Limiter {
            channels: ch,
            ceiling: db_to_lin(p.ceiling_db),
            n,
            release: time_coeff(p.release_ms, sample_rate),
            delay: vec![0.0; (n - 1) * ch],
            delay_pos: 0,
            dq_idx: vec![0; n + 1],
            dq_val: vec![0.0; n + 1],
            dq_head: 0,
            dq_len: 0,
            mins: vec![1.0; n],
            sum: n as f64,
            follow: 1.0,
            count: 0,
        })
    }

    pub fn ceiling(&self) -> f32 {
        self.ceiling
    }

    #[inline]
    fn push_min(&mut self, g: f32) -> f32 {
        let cap = self.dq_idx.len();
        while self.dq_len > 0 {
            let back = (self.dq_head + self.dq_len - 1) % cap;
            if self.dq_val[back] >= g {
                self.dq_len -= 1;
            } else {
                break;
            }
        }
        let at = (self.dq_head + self.dq_len) % cap;
        self.dq_idx[at] = self.count;
        self.dq_val[at] = g;
        self.dq_len += 1;
        while self.dq_idx[self.dq_head] + self.n as u64 <= self.count {
            self.dq_head = (self.dq_head + 1) % cap;
            self.dq_len -= 1;
        }
        self.dq_val[self.dq_head]
    }
}

impl Processor for Limiter {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        let d = self.n - 1;
        for frame in buf.chunks_exact_mut(self.channels) {
            let mut peak = 0.0f32;
            for s in frame.iter_mut() {
                *s = sane(*s);
                peak = peak.max(s.abs());
            }
            let g = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            let m = self.push_min(g);
            let slot = (self.count % self.n as u64) as usize;
            self.sum += f64::from(m) - f64::from(self.mins[slot]);
            self.mins[slot] = m;
            self.count += 1;
            let avg = ((self.sum / self.n as f64) as f32).min(1.0);
            self.follow = if avg < self.follow {
                avg
            } else {
                avg + self.release * (self.follow - avg)
            };
            let gain = self.follow.min(avg);
            if d == 0 {
                frame.iter_mut().for_each(|s| *s *= gain);
            } else {
                let base = self.delay_pos * self.channels;
                for (c, s) in frame.iter_mut().enumerate() {
                    let delayed = self.delay[base + c];
                    self.delay[base + c] = *s;
                    *s = delayed * gain;
                }
                self.delay_pos = (self.delay_pos + 1) % d;
            }
        }
    }

    fn reset(&mut self) {
        self.delay.fill(0.0);
        self.delay_pos = 0;
        self.dq_head = 0;
        self.dq_len = 0;
        self.mins.fill(1.0);
        self.sum = self.n as f64;
        self.follow = 1.0;
        self.count = 0;
    }

    fn latency_frames(&self) -> usize {
        self.n - 1
    }
}

// ---------------------------------------------------------------------- gate

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateParams {
    pub threshold_db: f32,
    pub attack_ms: f32,
    /// How long the gate stays open after the level drops below the threshold.
    pub hold_ms: f32,
    pub release_ms: f32,
    /// Attenuation applied while closed, in dB (0 or negative; -120 is effectively mute).
    pub range_db: f32,
}

impl Default for GateParams {
    fn default() -> Self {
        GateParams {
            threshold_db: -45.0,
            attack_ms: 1.0,
            hold_ms: 50.0,
            release_ms: 100.0,
            range_db: -80.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NoiseGate {
    channels: usize,
    threshold: f32,
    attack: f32,
    release: f32,
    detector_release: f32,
    hold_frames: usize,
    floor: f32,
    env: f32,
    hold: usize,
    gain: f32,
}

impl NoiseGate {
    pub fn new(sample_rate: u32, channels: u16, p: GateParams) -> Result<NoiseGate> {
        check_rate(sample_rate)?;
        check_channels(channels)?;
        check_range("threshold_db", p.threshold_db, -120.0, 0.0)?;
        check_range("attack_ms", p.attack_ms, 0.0, 1000.0)?;
        check_range("hold_ms", p.hold_ms, 0.0, 5000.0)?;
        check_range("release_ms", p.release_ms, 0.0, 5000.0)?;
        check_range("range_db", p.range_db, -120.0, 0.0)?;
        Ok(NoiseGate {
            channels: usize::from(channels),
            threshold: db_to_lin(p.threshold_db),
            attack: time_coeff(p.attack_ms, sample_rate),
            release: time_coeff(p.release_ms, sample_rate),
            detector_release: time_coeff(5.0, sample_rate),
            hold_frames: ms_to_frames(p.hold_ms, sample_rate),
            floor: db_to_lin(p.range_db),
            env: 0.0,
            hold: 0,
            gain: 1.0,
        })
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }
}

impl Processor for NoiseGate {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.channels) {
            let level = frame.iter().fold(0.0f32, |m, &s| m.max(sane(s).abs()));
            self.env = level.max(self.env * self.detector_release);
            let target = if self.env > self.threshold {
                self.hold = self.hold_frames;
                1.0
            } else if self.hold > 0 {
                self.hold -= 1;
                1.0
            } else {
                self.floor
            };
            let coef = if target > self.gain {
                self.attack
            } else {
                self.release
            };
            self.gain = target + coef * (self.gain - target);
            frame.iter_mut().for_each(|s| *s = sane(*s) * self.gain);
        }
    }

    fn reset(&mut self) {
        self.env = 0.0;
        self.hold = 0;
        self.gain = 1.0;
    }
}

// ------------------------------------------------------------------ de-esser

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeEsserParams {
    /// Centre of the sibilance band, Hz.
    pub freq: f32,
    pub q: f32,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
}

impl Default for DeEsserParams {
    fn default() -> Self {
        DeEsserParams {
            freq: 6500.0,
            q: 1.5,
            threshold_db: -30.0,
            ratio: 4.0,
            attack_ms: 0.5,
            release_ms: 40.0,
        }
    }
}

/// Split-band de-esser: only the sibilance band `b = BP(x)` is attenuated, `y = x - (1-g) b`, so
/// with no reduction the output is bit-identical to the input.
#[derive(Debug, Clone)]
pub struct DeEsser {
    channels: usize,
    band: Biquad,
    threshold: f32,
    slope: f32,
    attack: f32,
    release: f32,
    env_db: f32,
}

impl DeEsser {
    pub fn new(sample_rate: u32, channels: u16, p: DeEsserParams) -> Result<DeEsser> {
        check_range("threshold_db", p.threshold_db, -100.0, 0.0)?;
        check_range("ratio", p.ratio, 1.0, 100.0)?;
        check_range("attack_ms", p.attack_ms, 0.0, 1000.0)?;
        check_range("release_ms", p.release_ms, 0.0, 5000.0)?;
        Ok(DeEsser {
            channels: usize::from(channels),
            band: Biquad::design(
                FilterKind::BandPass,
                sample_rate,
                channels,
                p.freq,
                p.q,
                0.0,
            )?,
            threshold: p.threshold_db,
            slope: 1.0 - 1.0 / p.ratio,
            attack: time_coeff(p.attack_ms, sample_rate),
            release: time_coeff(p.release_ms, sample_rate),
            env_db: -120.0,
        })
    }
}

impl Processor for DeEsser {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        let mut band = [0.0f32; 8];
        for frame in buf.chunks_exact_mut(self.channels) {
            let mut peak = 0.0f32;
            for (c, s) in frame.iter().enumerate() {
                band[c] = self.band.tick_channel(c, *s);
                peak = peak.max(band[c].abs());
            }
            let level = if peak <= 1e-6 {
                -120.0
            } else {
                20.0 * peak.log10()
            };
            let coef = if level > self.env_db {
                self.attack
            } else {
                self.release
            };
            self.env_db = level + coef * (self.env_db - level);
            let reduction = self.slope * (self.env_db - self.threshold).max(0.0);
            let removed = 1.0 - db_to_lin(-reduction);
            for (c, s) in frame.iter_mut().enumerate() {
                *s = sane(*s) - removed * band[c];
            }
        }
    }

    fn reset(&mut self) {
        self.band.reset();
        self.env_db = -120.0;
    }
}

// -------------------------------------------------------------------- ducker

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuckerParams {
    /// Sidechain level (linear peak, detector smoothed) above which the main signal is ducked.
    pub threshold_db: f32,
    /// Gain applied to the main signal while ducked, in dB (0 or negative).
    pub reduction_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for DuckerParams {
    fn default() -> Self {
        DuckerParams {
            threshold_db: -40.0,
            reduction_db: -12.0,
            attack_ms: 20.0,
            hold_ms: 150.0,
            release_ms: 400.0,
        }
    }
}

/// Sidechain ducker: lowers the main signal (music) while the sidechain (voice) is active.
#[derive(Debug, Clone)]
pub struct Ducker {
    threshold: f32,
    floor: f32,
    attack: f32,
    release: f32,
    detector_release: f32,
    hold_frames: usize,
    env: f32,
    hold: usize,
    gain: f32,
}

impl Ducker {
    pub fn new(sample_rate: u32, p: DuckerParams) -> Result<Ducker> {
        check_rate(sample_rate)?;
        check_range("threshold_db", p.threshold_db, -120.0, 0.0)?;
        check_range("reduction_db", p.reduction_db, -120.0, 0.0)?;
        check_range("attack_ms", p.attack_ms, 0.0, 5000.0)?;
        check_range("hold_ms", p.hold_ms, 0.0, 5000.0)?;
        check_range("release_ms", p.release_ms, 0.0, 10_000.0)?;
        Ok(Ducker {
            threshold: db_to_lin(p.threshold_db),
            floor: db_to_lin(p.reduction_db),
            attack: time_coeff(p.attack_ms, sample_rate),
            release: time_coeff(p.release_ms, sample_rate),
            detector_release: time_coeff(10.0, sample_rate),
            hold_frames: ms_to_frames(p.hold_ms, sample_rate),
            env: 0.0,
            hold: 0,
            gain: 1.0,
        })
    }

    /// Duck `main` (`main_channels` interleaved) by the activity of `side` (`side_channels`
    /// interleaved). Both must hold the same number of frames.
    pub fn process(
        &mut self,
        main: &mut [f32],
        main_channels: u16,
        side: &[f32],
        side_channels: u16,
    ) -> Result<()> {
        let (mc, sc) = (
            usize::from(check_channels(main_channels)?),
            usize::from(check_channels(side_channels)?),
        );
        if !main.len().is_multiple_of(mc)
            || !side.len().is_multiple_of(sc)
            || main.len() / mc != side.len() / sc
        {
            return Err(invalid(
                "sidechain",
                "main and sidechain must have equal frame counts",
            ));
        }
        for (m, s) in main.chunks_exact_mut(mc).zip(side.chunks_exact(sc)) {
            let level = s.iter().fold(0.0f32, |a, &v| a.max(sane(v).abs()));
            self.env = level.max(self.env * self.detector_release);
            let target = if self.env > self.threshold {
                self.hold = self.hold_frames;
                self.floor
            } else if self.hold > 0 {
                self.hold -= 1;
                self.floor
            } else {
                1.0
            };
            let coef = if target < self.gain {
                self.attack
            } else {
                self.release
            };
            self.gain = target + coef * (self.gain - target);
            m.iter_mut().for_each(|v| *v = sane(*v) * self.gain);
        }
        Ok(())
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
        self.hold = 0;
        self.gain = 1.0;
    }
}

/// Duck `music` under `voice` offline. The voice may be shorter (it is treated as silent after
/// its end) but must share the sample rate. The output has the music's format and length.
pub fn duck(music: &Audio, voice: &Audio, params: DuckerParams) -> Result<Audio> {
    if music.sample_rate() != voice.sample_rate() {
        return Err(AudioError::FormatMismatch {
            expected: music.sample_rate(),
            expected_channels: music.channels(),
            got: voice.sample_rate(),
            got_channels: voice.channels(),
        });
    }
    let sc = usize::from(voice.channels());
    let mut side = voice.samples().to_vec();
    side.resize(music.frames() * sc, 0.0);
    side.truncate(music.frames() * sc);
    let mut out = music.samples().to_vec();
    Ducker::new(music.sample_rate(), params)?.process(
        &mut out,
        music.channels(),
        &side,
        voice.channels(),
    )?;
    Ok(Audio::from_interleaved(
        music.sample_rate(),
        music.channels(),
        out,
    )?)
}

// ----------------------------------------------------------------- auto-duck

/// Offline auto-ducking from a speech-activity mask: while any of `speech` (ranges of sample
/// frames into the buffer, clipped to it) is active the gain ramps toward `floor` over
/// `attack_frames` and back toward unity over `release_frames`. The envelope is
/// piecewise-linear and continuous: a ramp that is interrupted restarts from the gain it
/// had reached, and a zero-length ramp switches exactly at the range edge, so the behaviour
/// is a known answer for tests. `floor` is the linear gain while speech is present (0.001
/// to 1; `db_to_lin(-amount_db)` of the project's ducking depth).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoDuckParams {
    pub floor: f32,
    pub attack_frames: usize,
    pub release_frames: usize,
}

/// The gain of ducking at any frame, worked out once from where speech is.
#[derive(Debug, Clone, PartialEq)]
pub struct DuckCurve {
    params: AutoDuckParams,
    ramps: Vec<DuckRamp>,
}

/// From `start` on the gain goes from `from` to `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct DuckRamp {
    start: usize,
    from: f32,
    target: f32,
}

impl DuckCurve {
    /// `speech` are frame ranges, which need not be sorted or disjoint; what lies beyond `frames`
    /// does not count.
    pub fn new(
        speech: &[Range<usize>],
        frames: usize,
        params: AutoDuckParams,
    ) -> Result<DuckCurve> {
        check_range("floor", params.floor, 1e-4, 1.0)?;
        let inside = |r: &Range<usize>| r.start.min(frames)..r.end.min(frames);
        let mut speech: Vec<Range<usize>> = speech.iter().map(inside).collect();
        speech.retain(|range| !range.is_empty());
        speech.sort_by_key(|range| range.start);
        let mut curve = DuckCurve {
            params,
            ramps: vec![DuckRamp {
                start: 0,
                from: 1.0,
                target: 1.0,
            }],
        };
        let mut rest = speech.into_iter().peekable();
        while let Some(mut range) = rest.next() {
            while let Some(next) = rest.next_if(|next| next.start <= range.end) {
                range.end = range.end.max(next.end);
            }
            curve.turn(range.start, params.floor);
            if range.end < frames {
                curve.turn(range.end, 1.0);
            }
        }
        Ok(curve)
    }

    fn turn(&mut self, start: usize, target: f32) {
        let from = match start.checked_sub(1) {
            Some(before) => self.gain(before),
            None => {
                self.ramps.clear();
                1.0
            }
        };
        self.ramps.push(DuckRamp {
            start,
            from,
            target,
        });
    }

    pub fn gain(&self, frame: usize) -> f32 {
        let after = self.ramps.partition_point(|ramp| ramp.start <= frame);
        let Some(ramp) = after.checked_sub(1).and_then(|index| self.ramps.get(index)) else {
            return 1.0;
        };
        let len = if ramp.target < ramp.from {
            self.params.attack_frames
        } else {
            self.params.release_frames
        };
        if len == 0 {
            return ramp.target;
        }
        let done = ((frame - ramp.start) as f32 / len as f32).clamp(0.0, 1.0);
        ramp.from + (ramp.target - ramp.from) * done
    }
}

/// Attenuates `main` under the speech activity `speech` (frame ranges into `main`, which
/// need not be sorted or disjoint). The output has the input's format and length.
pub fn duck_ranges(main: &Audio, speech: &[Range<usize>], p: AutoDuckParams) -> Result<Audio> {
    let ch = usize::from(check_channels(main.channels())?);
    let curve = DuckCurve::new(speech, main.frames(), p)?;
    let mut out = main.samples().to_vec();
    for (f, frame) in out.chunks_exact_mut(ch).enumerate() {
        let gain = curve.gain(f);
        frame.iter_mut().for_each(|v| *v = sane(*v) * gain);
    }
    Audio::from_interleaved(main.sample_rate(), main.channels(), out).map_err(AudioError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 48_000;

    fn dc_db(db: f32, n: usize) -> Vec<f32> {
        vec![db_to_lin(db); n]
    }

    fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                amp * (2.0 * std::f64::consts::PI * freq * i as f64 / f64::from(R)).sin() as f32
            })
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    // ---- compressor

    fn comp(p: CompressorParams) -> Compressor {
        Compressor::new(R, 1, p).unwrap()
    }

    #[test]
    fn compressor_static_curve_hard_knee() {
        let c = comp(CompressorParams {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            ..Default::default()
        });
        assert_eq!(c.static_reduction_db(-30.0), 0.0);
        assert_eq!(c.static_reduction_db(-20.0), 0.0);
        assert!((c.static_reduction_db(-10.0) - 7.5).abs() < 1e-5);
        assert!((c.static_reduction_db(0.0) - 15.0).abs() < 1e-5);
    }

    #[test]
    fn compressor_soft_knee_is_continuous() {
        let c = comp(CompressorParams {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 10.0,
            ..Default::default()
        });
        assert_eq!(c.static_reduction_db(-26.0), 0.0);
        assert!(c.static_reduction_db(-20.0) > 0.0 && c.static_reduction_db(-20.0) < 1.0);
        let below = c.static_reduction_db(-15.001);
        let above = c.static_reduction_db(-14.999);
        assert!((below - above).abs() < 0.01);
        assert!((c.static_reduction_db(-10.0) - 7.5).abs() < 1e-5);
    }

    #[test]
    fn compressor_steady_state_matches_ratio() {
        for (thr, ratio, level) in [
            (-20.0f32, 4.0f32, -10.0f32),
            (-30.0, 2.0, -6.0),
            (-12.0, 10.0, -2.0),
        ] {
            let mut c = comp(CompressorParams {
                threshold_db: thr,
                ratio,
                knee_db: 0.0,
                attack_ms: 1.0,
                release_ms: 50.0,
                makeup_db: 0.0,
            });
            let mut x = dc_db(level, 20_000);
            c.process_interleaved(&mut x);
            let out_db = 20.0 * x[19_999].log10();
            assert!(
                (out_db - (thr + (level - thr) / ratio)).abs() < 0.01,
                "{thr} {ratio}"
            );
        }
    }

    #[test]
    fn compressor_below_threshold_is_transparent_with_makeup() {
        let mut c = comp(CompressorParams {
            threshold_db: -10.0,
            makeup_db: 6.0,
            ..Default::default()
        });
        let mut x = dc_db(-40.0, 100);
        c.process_interleaved(&mut x);
        assert!((x[99] / db_to_lin(-40.0) - db_to_lin(6.0)).abs() < 1e-4);
        c.reset();
        assert_eq!(c.reduction_db(), 0.0);
    }

    #[test]
    fn compressor_attack_and_release_time_constants() {
        let mut c = comp(CompressorParams {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 0.0,
        });
        let target = 7.5f32;
        let mut x = dc_db(-10.0, 480);
        c.process_interleaved(&mut x);
        // After one attack time constant (480 samples) the reduction is 1-1/e of the target.
        assert!((c.reduction_db() - target * (1.0 - (-1.0f32).exp())).abs() < 0.01);
        let mut x = dc_db(-10.0, 48_000);
        c.process_interleaved(&mut x);
        assert!((c.reduction_db() - target).abs() < 0.01);
        // Release: quiet input, one release constant (4800 samples) leaves 1/e of the reduction.
        let mut q = dc_db(-60.0, 4800);
        c.process_interleaved(&mut q);
        assert!((c.reduction_db() - target * (-1.0f32).exp()).abs() < 0.01);
        // Instant attack and release.
        let mut inst = comp(CompressorParams {
            attack_ms: 0.0,
            release_ms: 0.0,
            knee_db: 0.0,
            threshold_db: -20.0,
            ratio: 4.0,
            makeup_db: 0.0,
        });
        let mut y = dc_db(-10.0, 1);
        inst.process_interleaved(&mut y);
        assert!((inst.reduction_db() - 7.5).abs() < 1e-4);
    }

    #[test]
    fn compressor_links_channels_and_validates() {
        let mut c = Compressor::new(
            R,
            2,
            CompressorParams {
                knee_db: 0.0,
                attack_ms: 0.0,
                threshold_db: -20.0,
                ratio: 4.0,
                ..Default::default()
            },
        )
        .unwrap();
        let mut x = vec![db_to_lin(-10.0), db_to_lin(-40.0)];
        c.process_interleaved(&mut x);
        assert!((x[0] / db_to_lin(-10.0) - db_to_lin(-7.5)).abs() < 1e-4);
        assert!((x[1] / db_to_lin(-40.0) - db_to_lin(-7.5)).abs() < 1e-4);
        let bad = |f: &dyn Fn(&mut CompressorParams)| {
            let mut p = CompressorParams::default();
            f(&mut p);
            Compressor::new(R, 1, p).is_err()
        };
        assert!(bad(&|p| p.ratio = 0.5));
        assert!(bad(&|p| p.ratio = f32::NAN));
        assert!(bad(&|p| p.threshold_db = 5.0));
        assert!(bad(&|p| p.attack_ms = -1.0));
        assert!(bad(&|p| p.release_ms = f32::INFINITY));
        assert!(bad(&|p| p.knee_db = 100.0));
        assert!(bad(&|p| p.makeup_db = 100.0));
        assert!(Compressor::new(0, 1, CompressorParams::default()).is_err());
        assert!(Compressor::new(R, 0, CompressorParams::default()).is_err());
        let mut h = vec![f32::NAN, f32::INFINITY, 0.5];
        comp(CompressorParams::default()).process_interleaved(&mut h);
        assert!(h.iter().all(|v| v.is_finite()));
    }

    // ---- limiter

    #[test]
    fn limiter_never_exceeds_ceiling_and_passes_quiet_audio() {
        let p = LimiterParams {
            ceiling_db: -6.0,
            lookahead_ms: 5.0,
            release_ms: 5.0,
        };
        let mut l = Limiter::new(R, 1, p).unwrap();
        let ceiling = l.ceiling();
        let mut x = sine(440.0, 1.0, 5000);
        x.extend(sine(440.0, 4.0, 5000));
        x.extend(vec![0.0; 2000]);
        x.extend(sine(440.0, 0.1, 5000));
        let input = x.clone();
        let lat = l.latency_frames();
        assert_eq!(lat, 239);
        x.extend(vec![0.0; lat]);
        l.process_interleaved(&mut x);
        assert!(peak(&x) <= ceiling + 1e-6, "{}", peak(&x));
        // Loud part is brought to (nearly) the ceiling.
        assert!(peak(&x[lat + 6000..lat + 9000]) > ceiling * 0.95);
        // Quiet tail after recovery is untouched (apart from latency shift).
        let tail = input.len() - 1000;
        for i in tail..input.len() {
            assert!((x[i + lat] - input[i]).abs() < 0.002, "{i}");
        }
    }

    #[test]
    fn limiter_single_sample_spike_is_caught() {
        let mut l = Limiter::new(
            R,
            2,
            LimiterParams {
                ceiling_db: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let mut x = vec![0.0f32; 2 * 4000];
        x[2 * 1000] = 10.0;
        x[2 * 1000 + 1] = -10.0;
        l.process_interleaved(&mut x);
        assert!(peak(&x) <= 1.0 + 1e-6);
        assert!(peak(&x) > 0.5);
    }

    #[test]
    fn limiter_reset_validate_and_one_frame_lookahead() {
        let mut l = Limiter::new(R, 1, LimiterParams::default()).unwrap();
        let mut x = vec![2.0; 1000];
        l.process_interleaved(&mut x);
        l.reset();
        let mut z = vec![0.0; 600];
        l.process_interleaved(&mut z);
        assert!(z.iter().all(|&v| v == 0.0));
        let mut one = Limiter::new(
            100,
            1,
            LimiterParams {
                lookahead_ms: 0.1,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(one.latency_frames(), 0);
        let mut y = vec![3.0, 0.1];
        one.process_interleaved(&mut y);
        assert!(y[0] <= one.ceiling() + 1e-6);
        let bad = |f: &dyn Fn(&mut LimiterParams)| {
            let mut p = LimiterParams::default();
            f(&mut p);
            Limiter::new(R, 1, p).is_err()
        };
        assert!(bad(&|p| p.ceiling_db = 3.0));
        assert!(bad(&|p| p.lookahead_ms = 0.0));
        assert!(bad(&|p| p.lookahead_ms = 500.0));
        assert!(bad(&|p| p.release_ms = f32::NAN));
        assert!(Limiter::new(0, 1, LimiterParams::default()).is_err());
        assert!(Limiter::new(R, 9, LimiterParams::default()).is_err());
        let mut h = vec![f32::NAN, f32::INFINITY, 0.5, 0.2];
        Limiter::new(R, 1, LimiterParams::default())
            .unwrap()
            .process_interleaved(&mut h);
        assert!(h.iter().all(|v| v.is_finite()));
    }

    // ---- gate

    #[test]
    fn gate_opens_for_loud_and_closes_for_quiet() {
        let mut g = NoiseGate::new(
            R,
            1,
            GateParams {
                threshold_db: -30.0,
                attack_ms: 0.1,
                hold_ms: 10.0,
                release_ms: 10.0,
                range_db: -60.0,
            },
        )
        .unwrap();
        let mut loud = sine(1000.0, 0.5, 4800);
        let orig = loud.clone();
        g.process_interleaved(&mut loud);
        assert!(g.gain() > 0.999);
        for i in 2400..4800 {
            assert!((loud[i] - orig[i]).abs() < 1e-3);
        }
        let mut quiet = sine(1000.0, 0.005, 9600);
        let q0 = quiet.clone();
        g.process_interleaved(&mut quiet);
        assert!(g.gain() < 0.0011);
        assert!(peak(&quiet[8000..]) < peak(&q0[8000..]) * 0.0011 * 1.5);
    }

    #[test]
    fn gate_hold_keeps_it_open() {
        let mut g = NoiseGate::new(
            R,
            1,
            GateParams {
                threshold_db: -30.0,
                attack_ms: 0.0,
                hold_ms: 100.0,
                release_ms: 0.0,
                range_db: -60.0,
            },
        )
        .unwrap();
        let mut burst = vec![0.5; 100];
        g.process_interleaved(&mut burst);
        let mut silence_short = vec![0.0; 4000]; // detector release (5 ms) + hold < 100 ms+...
        g.process_interleaved(&mut silence_short);
        assert_eq!(g.gain(), 1.0);
        let mut long = vec![0.0; 20_000];
        g.process_interleaved(&mut long);
        assert!(g.gain() < 0.002);
        g.reset();
        assert_eq!(g.gain(), 1.0);
    }

    #[test]
    fn gate_validation() {
        let bad = |f: &dyn Fn(&mut GateParams)| {
            let mut p = GateParams::default();
            f(&mut p);
            NoiseGate::new(R, 1, p).is_err()
        };
        assert!(bad(&|p| p.threshold_db = 10.0));
        assert!(bad(&|p| p.attack_ms = -1.0));
        assert!(bad(&|p| p.hold_ms = f32::NAN));
        assert!(bad(&|p| p.release_ms = 1e9));
        assert!(bad(&|p| p.range_db = 6.0));
        assert!(NoiseGate::new(0, 1, GateParams::default()).is_err());
        assert!(NoiseGate::new(R, 0, GateParams::default()).is_err());
        let mut h = vec![f32::NAN; 10];
        NoiseGate::new(R, 1, GateParams::default())
            .unwrap()
            .process_interleaved(&mut h);
        assert!(h.iter().all(|v| v.is_finite()));
    }

    // ---- de-esser

    #[test]
    fn deesser_attenuates_sibilance_but_not_lows() {
        let p = DeEsserParams {
            threshold_db: -30.0,
            ratio: 8.0,
            ..Default::default()
        };
        let mut d = DeEsser::new(R, 1, p).unwrap();
        let mut hi = sine(6500.0, 0.5, 9600);
        d.process_interleaved(&mut hi);
        let hi_out = peak(&hi[8000..]);
        assert!(hi_out < 0.5 * 0.5, "{hi_out}");
        let mut d = DeEsser::new(R, 1, p).unwrap();
        let mut lo = sine(300.0, 0.5, 9600);
        d.process_interleaved(&mut lo);
        assert!((peak(&lo[8000..]) - 0.5).abs() < 0.02);
        d.reset();
    }

    #[test]
    fn deesser_is_identity_below_threshold() {
        let mut d = DeEsser::new(
            R,
            2,
            DeEsserParams {
                threshold_db: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let x: Vec<f32> = sine(6500.0, 0.2, 2000)
            .into_iter()
            .flat_map(|v| [v, v])
            .collect();
        let mut y = x.clone();
        d.process_interleaved(&mut y);
        for (a, b) in x.iter().zip(&y) {
            assert!((a - b).abs() < 1e-6);
        }
        assert!(
            DeEsser::new(
                R,
                1,
                DeEsserParams {
                    freq: 30_000.0,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            DeEsser::new(
                R,
                1,
                DeEsserParams {
                    ratio: 0.1,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            DeEsser::new(
                R,
                1,
                DeEsserParams {
                    threshold_db: 5.0,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            DeEsser::new(
                R,
                1,
                DeEsserParams {
                    attack_ms: -1.0,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            DeEsser::new(
                R,
                1,
                DeEsserParams {
                    release_ms: f32::NAN,
                    ..Default::default()
                }
            )
            .is_err()
        );
        let mut h = vec![f32::NAN, 1.0, f32::INFINITY, 0.0];
        DeEsser::new(R, 1, DeEsserParams::default())
            .unwrap()
            .process_interleaved(&mut h);
        assert!(h.iter().all(|v| v.is_finite()));
    }

    // ---- ducker

    #[test]
    fn ducker_lowers_main_while_voice_is_active() {
        let p = DuckerParams {
            threshold_db: -30.0,
            reduction_db: -12.0,
            attack_ms: 1.0,
            hold_ms: 20.0,
            release_ms: 50.0,
        };
        let mut d = Ducker::new(R, p).unwrap();
        let mut music = vec![0.5; 48_000];
        let mut voice = vec![0.0; 48_000];
        voice[12_000..24_000].iter_mut().for_each(|v| *v = 0.3);
        d.process(&mut music, 1, &voice, 1).unwrap();
        assert!((music[6_000] - 0.5).abs() < 1e-6);
        let ducked = 0.5 * db_to_lin(-12.0);
        assert!((music[20_000] - ducked).abs() < 1e-3);
        assert!((music[47_999] - 0.5).abs() < 1e-3);
        assert!(d.gain() > 0.99);
        d.reset();
        assert_eq!(d.gain(), 1.0);
    }

    #[test]
    fn ducker_format_and_validation() {
        let mut d = Ducker::new(R, DuckerParams::default()).unwrap();
        assert!(d.process(&mut [0.0; 4], 2, &[0.0; 3], 1).is_err());
        assert!(d.process(&mut [0.0; 3], 2, &[0.0; 3], 1).is_err());
        assert!(d.process(&mut [0.0; 4], 0, &[0.0; 4], 1).is_err());
        assert!(d.process(&mut [0.0; 4], 2, &[0.0; 4], 9).is_err());
        let mut st = vec![0.4, 0.4, 0.4, 0.4];
        d.process(&mut st, 2, &[0.0, 0.0], 1).unwrap();
        assert_eq!(st, vec![0.4; 4]);
        let bad = |f: &dyn Fn(&mut DuckerParams)| {
            let mut p = DuckerParams::default();
            f(&mut p);
            Ducker::new(R, p).is_err()
        };
        assert!(bad(&|p| p.threshold_db = 1.0));
        assert!(bad(&|p| p.reduction_db = 3.0));
        assert!(bad(&|p| p.attack_ms = -3.0));
        assert!(bad(&|p| p.hold_ms = f32::NAN));
        assert!(bad(&|p| p.release_ms = 1e9));
        assert!(Ducker::new(0, DuckerParams::default()).is_err());
        let mut m = vec![f32::NAN, 0.5];
        d.process(&mut m, 1, &[f32::INFINITY, f32::NAN], 1).unwrap();
        assert!(m.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn duck_helper_handles_short_voice_and_mismatch() {
        let music = Audio::from_interleaved(R, 2, vec![0.5; 2 * 2000]).unwrap();
        let voice = Audio::from_interleaved(R, 1, vec![0.5; 100]).unwrap();
        let out = duck(
            &music,
            &voice,
            DuckerParams {
                attack_ms: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(out.frames(), 2000);
        assert!(out.samples()[..2].iter().all(|&v| v < 0.2));
        let longer = Audio::from_interleaved(R, 1, vec![0.0; 5000]).unwrap();
        assert_eq!(
            duck(&music, &longer, DuckerParams::default())
                .unwrap()
                .frames(),
            2000
        );
        let other = Audio::from_interleaved(44_100, 1, vec![0.0; 10]).unwrap();
        assert!(matches!(
            duck(&music, &other, DuckerParams::default()),
            Err(AudioError::FormatMismatch { .. })
        ));
    }
    #[test]
    fn auto_duck_has_known_depth_and_recovers_after_release() {
        let main = Audio::from_interleaved(R, 2, vec![1.0; 2 * 20_000]).unwrap();
        let out = duck_ranges(
            &main,
            &[1000..3000, 3000..5000],
            AutoDuckParams {
                floor: 0.25,
                attack_frames: 0,
                release_frames: 0,
            },
        )
        .unwrap();
        assert!(out.samples()[..2_000].iter().all(|&v| v == 1.0));
        assert!(
            out.samples()[2_000..10_000]
                .iter()
                .all(|&v| (v - 0.25).abs() < f32::EPSILON)
        );
        assert!(out.samples()[10_000..].iter().all(|&v| v == 1.0));
    }

    #[test]
    fn auto_duck_attack_and_release_are_continuous_linear_ramps() {
        let main = Audio::from_interleaved(R, 1, vec![1.0; 20]).unwrap();
        let out = duck_ranges(
            &main,
            &[5..7, 7..10],
            AutoDuckParams {
                floor: 0.0_f32.max(0.001),
                attack_frames: 4,
                release_frames: 4,
            },
        )
        .unwrap();
        let expected = [
            1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.75025, 0.5005, 0.25075, 0.001, 0.001, 0.25075, 0.5005,
            0.75025, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ];
        for (actual, expected) in out.samples().iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
        }
    }

    #[test]
    fn auto_duck_rejects_invalid_controls_and_preserves_empty_audio() {
        let empty = Audio::from_interleaved(R, 2, Vec::new()).unwrap();
        let p = AutoDuckParams {
            floor: 0.5,
            attack_frames: 0,
            release_frames: 0,
        };
        assert_eq!(duck_ranges(&empty, &[], p).unwrap().frames(), 0);
        assert!(duck_ranges(&empty, &[], AutoDuckParams { floor: 0.0, ..p }).is_err());
    }
}
