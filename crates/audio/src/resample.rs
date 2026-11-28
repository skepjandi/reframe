//! Sample-rate conversion on top of `rubato`'s asynchronous windowed-sinc resampler.
//!
//! [`resample`] converts a whole clip; [`StreamResampler`] converts a stream chunk by chunk and
//! yields exactly the same samples. Both trim the filter's startup delay, so output frame `k`
//! lines up with input time `k / to_rate`, and both produce exactly
//! `ceil(frames * to_rate / from_rate)` frames.

use crate::error::{AudioError, Result, check_channels, check_rate, invalid};
use reframe_frame::Audio;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

/// Speed/quality trade-off of the sinc filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    /// 64-tap sinc, linear interpolation between filter phases: previews and scrubbing.
    Fast,
    /// 128-tap sinc, cubic phase interpolation.
    Medium,
    /// 256-tap sinc, cubic phase interpolation, high stop-band rejection: export.
    #[default]
    High,
}

impl Quality {
    fn params(self) -> SincInterpolationParameters {
        match self {
            Quality::Fast => SincInterpolationParameters::new(64, WindowFunction::Blackman2)
                .oversampling_factor(64)
                .interpolation(SincInterpolationType::Linear),
            Quality::Medium => {
                SincInterpolationParameters::new(128, WindowFunction::BlackmanHarris2)
            }
            Quality::High => SincInterpolationParameters::new(256, WindowFunction::BlackmanHarris2),
        }
    }
}

/// Largest ratio accepted in either direction.
pub const MAX_RATIO: f64 = 64.0;
const CHUNK: usize = 1024;

fn rb<E: std::fmt::Display>(e: E) -> AudioError {
    AudioError::Resample(e.to_string())
}

fn exact_len(frames: u64, from: u32, to: u32) -> u64 {
    let n = u128::from(frames) * u128::from(to);
    n.div_ceil(u128::from(from)) as u64
}

fn build(ratio: f64, channels: u16, quality: Quality) -> Result<Async<f32>> {
    if !(ratio.is_finite() && ratio > 1.0 / MAX_RATIO && ratio < MAX_RATIO) {
        return Err(invalid(
            "ratio",
            "conversion ratio must be within 1/64 to 64",
        ));
    }
    Async::<f32>::new_sinc(
        ratio,
        1.0,
        &quality.params(),
        CHUNK,
        usize::from(check_channels(channels)?),
        FixedAsync::Input,
    )
    .map_err(rb)
}

/// Convert `audio` to `to_rate`. An equal rate returns a copy.
pub fn resample(audio: &Audio, to_rate: u32, quality: Quality) -> Result<Audio> {
    check_rate(to_rate)?;
    if to_rate == audio.sample_rate() {
        return Ok(audio.clone());
    }
    let mut s = StreamResampler::new(audio.sample_rate(), to_rate, audio.channels(), quality)?;
    let mut out = s.process(audio.samples())?;
    out.extend(s.finish()?);
    Ok(Audio::from_interleaved(to_rate, audio.channels(), out)?)
}

/// Resample interleaved `samples` by a free-form `ratio` (output frames per input frame). Used
/// by pitch shifting, where the ratio is not a ratio of integer rates. Output length is
/// `ceil(frames * ratio)`.
pub(crate) fn resample_by_ratio(
    samples: &[f32],
    channels: u16,
    ratio: f64,
    quality: Quality,
) -> Result<Vec<f32>> {
    let mut s = StreamResampler::with_ratio(ratio, channels, quality)?;
    let mut out = s.process(samples)?;
    out.extend(s.finish()?);
    Ok(out)
}

/// Chunked sample-rate converter. Feed arbitrary-sized interleaved blocks to
/// [`StreamResampler::process`], then call [`StreamResampler::finish`] once. Allocates (it is for
/// decode/export threads, not the audio callback).
pub struct StreamResampler {
    inner: Async<f32>,
    channels: usize,
    ratio: f64,
    exact: Option<(u32, u32)>,
    pending: Vec<f32>,
    out_chunk: Vec<f32>,
    skip: usize,
    total_in: u64,
    produced: u64,
    emitted: u64,
    finished: bool,
}

impl StreamResampler {
    pub fn new(from: u32, to: u32, channels: u16, quality: Quality) -> Result<StreamResampler> {
        check_rate(from)?;
        check_rate(to)?;
        let mut s = Self::with_ratio(f64::from(to) / f64::from(from), channels, quality)?;
        s.exact = Some((from, to));
        Ok(s)
    }

    pub(crate) fn with_ratio(
        ratio: f64,
        channels: u16,
        quality: Quality,
    ) -> Result<StreamResampler> {
        let inner = build(ratio, channels, quality)?;
        let max = inner.output_frames_max();
        Ok(StreamResampler {
            skip: inner.output_delay(),
            channels: usize::from(channels),
            ratio,
            exact: None,
            pending: Vec::new(),
            out_chunk: vec![0.0; max * usize::from(channels)],
            inner,
            total_in: 0,
            produced: 0,
            emitted: 0,
            finished: false,
        })
    }

    /// Filter delay in output frames. Already removed from the output; reported so callers can
    /// reason about how many input frames must be fed before the first output appears.
    pub fn latency_frames(&self) -> usize {
        self.inner.output_delay()
    }

    fn expected_total(&self) -> u64 {
        match self.exact {
            Some((from, to)) => exact_len(self.total_in, from, to),
            None => (self.total_in as f64 * self.ratio).ceil() as u64,
        }
    }

    fn run_chunk(&mut self, input: &[f32], valid: Option<usize>, out: &mut Vec<f32>) -> Result<()> {
        let frames = input.len() / self.channels;
        let adapter_in = InterleavedSlice::new(input, self.channels, frames).map_err(rb)?;
        let out_frames = self.out_chunk.len() / self.channels;
        let mut adapter_out =
            InterleavedSlice::new_mut(&mut self.out_chunk, self.channels, out_frames)
                .map_err(rb)?;
        let indexing = valid.map(|n| rubato::Indexing::new().partial_len(n));
        let (_, produced) = self
            .inner
            .process_into_buffer(&adapter_in, &mut adapter_out, indexing.as_ref())
            .map_err(rb)?;
        let mut from = 0;
        if self.skip > 0 {
            let drop = self.skip.min(produced);
            self.skip -= drop;
            from = drop;
        }
        out.extend_from_slice(&self.out_chunk[from * self.channels..produced * self.channels]);
        self.produced += (produced - from) as u64;
        Ok(())
    }

    /// Feed interleaved samples; returns the output frames that are ready (possibly none).
    pub fn process(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        if self.finished {
            return Err(invalid("stream", "already finished"));
        }
        if !samples.len().is_multiple_of(self.channels) {
            return Err(AudioError::BadBufferLength {
                len: samples.len(),
                channels: self.channels as u16,
            });
        }
        self.total_in += (samples.len() / self.channels) as u64;
        self.pending
            .extend(samples.iter().map(|&s| if s.is_finite() { s } else { 0.0 }));
        let mut out = Vec::new();
        let step = CHUNK * self.channels;
        let mut consumed = 0;
        while self.pending.len() - consumed >= step {
            let chunk: Vec<f32> = self.pending[consumed..consumed + step].to_vec();
            self.run_chunk(&chunk, None, &mut out)?;
            consumed += step;
        }
        self.pending.drain(..consumed);
        self.trim(&mut out, false);
        Ok(out)
    }

    /// Flush the tail and finish. The total output of the stream is exactly
    /// `ceil(total_in_frames * ratio)` frames.
    pub fn finish(&mut self) -> Result<Vec<f32>> {
        if self.finished {
            return Err(invalid("stream", "already finished"));
        }
        let mut out = Vec::new();
        let want = self.expected_total();
        if !self.pending.is_empty() {
            let valid = self.pending.len() / self.channels;
            let mut chunk = std::mem::take(&mut self.pending);
            chunk.resize(CHUNK * self.channels, 0.0);
            self.run_chunk(&chunk, Some(valid), &mut out)?;
        }
        let silence = vec![0.0; CHUNK * self.channels];
        while self.produced + self.emitted < want {
            self.run_chunk(&silence, Some(0), &mut out)?;
        }
        self.finished = true;
        self.trim(&mut out, true);
        Ok(out)
    }

    /// Never emit more than the exact output length; account what has been emitted.
    fn trim(&mut self, out: &mut Vec<f32>, last: bool) {
        let cap = if last {
            self.expected_total().saturating_sub(self.emitted)
        } else {
            u64::MAX
        };
        let have = (out.len() / self.channels) as u64;
        if have > cap {
            out.truncate(cap as usize * self.channels);
        }
        let n = (out.len() / self.channels) as u64;
        self.emitted += n;
        self.produced -= n.min(self.produced);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fft::dominant_frequency;
    use std::f64::consts::PI;

    fn sine(rate: u32, freq: f64, frames: usize, amp: f32) -> Audio {
        let s = (0..frames)
            .map(|i| amp * (2.0 * PI * freq * i as f64 / f64::from(rate)).sin() as f32)
            .collect();
        Audio::from_interleaved(rate, 1, s).unwrap()
    }

    #[test]
    fn length_is_exact_for_many_rate_pairs() {
        for (from, to, frames) in [
            (44_100u32, 48_000u32, 44_100usize),
            (48_000, 44_100, 48_000),
            (48_000, 16_000, 12_345),
            (8_000, 48_000, 999),
            (22_050, 48_000, 1),
            (48_000, 96_000, 1024),
            (48_000, 24_000, 2048),
        ] {
            let out = resample(&sine(from, 440.0, frames, 0.5), to, Quality::Fast).unwrap();
            assert_eq!(
                out.frames() as u64,
                exact_len(frames as u64, from, to),
                "{from}->{to}"
            );
            assert_eq!(out.sample_rate(), to);
        }
    }

    #[test]
    fn sine_frequency_is_preserved_and_does_not_clip() {
        for q in [Quality::Fast, Quality::Medium, Quality::High] {
            for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (48_000, 22_050)] {
                let out = resample(&sine(from, 1000.0, from as usize, 0.9), to, q).unwrap();
                let mid = &out.samples()[out.frames() / 4..out.frames() / 4 + 8192];
                let hz = dominant_frequency(mid, to).unwrap();
                assert!((hz - 1000.0).abs() < 1.0, "{q:?} {from}->{to}: {hz}");
                let peak = out.samples().iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 0.9 * 1.02 && peak > 0.9 * 0.95, "{peak}");
            }
        }
    }

    #[test]
    fn output_is_time_aligned_with_input() {
        // An impulse at input time t must come out at output frame t*ratio (delay compensated).
        let mut s = vec![0.0f32; 4800];
        s[2400] = 1.0;
        let a = Audio::from_interleaved(48_000, 1, s).unwrap();
        let out = resample(&a, 24_000, Quality::High).unwrap();
        let (idx, _) = out
            .samples()
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap();
        assert!((idx as i64 - 1200).abs() <= 1, "{idx}");
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let n = 4800;
        let mut s = Vec::new();
        for i in 0..n {
            let l = (2.0 * PI * 500.0 * i as f64 / 48_000.0).sin() as f32 * 0.5;
            s.push(l);
            s.push(0.0);
        }
        let out = resample(
            &Audio::from_interleaved(48_000, 2, s).unwrap(),
            44_100,
            Quality::Medium,
        )
        .unwrap();
        assert!(
            out.samples()
                .iter()
                .skip(1)
                .step_by(2)
                .all(|&v| v.abs() < 1e-6)
        );
        assert!(out.samples().iter().step_by(2).any(|&v| v.abs() > 0.4));
    }

    #[test]
    fn streaming_matches_offline_for_any_chunking() {
        let a = sine(44_100, 733.0, 20_000, 0.7);
        let offline = resample(&a, 48_000, Quality::Medium).unwrap();
        for chunk in [1usize, 17, 1024, 5000, 20_000] {
            let mut s = StreamResampler::new(44_100, 48_000, 1, Quality::Medium).unwrap();
            let mut out = Vec::new();
            for c in a.samples().chunks(chunk) {
                out.extend(s.process(c).unwrap());
            }
            out.extend(s.finish().unwrap());
            assert_eq!(out.len(), offline.samples().len(), "chunk {chunk}");
            for (x, y) in out.iter().zip(offline.samples()) {
                assert!((x - y).abs() < 1e-5, "chunk {chunk}");
            }
        }
    }

    #[test]
    fn stream_reports_latency_and_rejects_misuse() {
        let mut s = StreamResampler::new(48_000, 44_100, 2, Quality::High).unwrap();
        assert!(s.latency_frames() > 0);
        assert!(matches!(
            s.process(&[0.0; 3]),
            Err(AudioError::BadBufferLength { .. })
        ));
        assert!(s.process(&[]).unwrap().is_empty());
        let _ = s.finish().unwrap();
        assert!(s.process(&[0.0; 2]).is_err());
        assert!(s.finish().is_err());
        let mut e = StreamResampler::new(48_000, 44_100, 1, Quality::Fast).unwrap();
        assert!(e.finish().unwrap().is_empty());
    }

    #[test]
    fn equal_rate_is_copy_and_bad_input_errors() {
        let a = sine(48_000, 100.0, 100, 0.5);
        assert_eq!(resample(&a, 48_000, Quality::High).unwrap(), a);
        assert!(resample(&a, 0, Quality::High).is_err());
        assert!(StreamResampler::new(0, 48_000, 1, Quality::High).is_err());
        assert!(StreamResampler::new(48_000, 0, 1, Quality::High).is_err());
        assert!(StreamResampler::new(48_000, 44_100, 0, Quality::High).is_err());
        assert!(StreamResampler::new(48_000, 44_100, 9, Quality::High).is_err());
        assert!(StreamResampler::new(1, 1_000_000, 1, Quality::High).is_err());
        assert!(StreamResampler::new(1_000_000, 1, 1, Quality::High).is_err());
        assert!(resample_by_ratio(&[0.0; 4], 1, f64::NAN, Quality::Fast).is_err());
        assert!(resample_by_ratio(&[0.0; 4], 1, 0.0, Quality::Fast).is_err());
        assert_eq!(Quality::default(), Quality::High);
    }

    #[test]
    fn empty_and_nan_input() {
        let e = Audio::silence(44_100, 1, 0).unwrap();
        assert_eq!(resample(&e, 48_000, Quality::Fast).unwrap().frames(), 0);
        let n = Audio::from_interleaved(44_100, 1, vec![f32::NAN; 3000]).unwrap();
        let out = resample(&n, 48_000, Quality::Fast).unwrap();
        assert!(out.samples().iter().all(|&v| v == 0.0));
        let one = Audio::from_interleaved(44_100, 1, vec![1.0]).unwrap();
        assert_eq!(resample(&one, 48_000, Quality::Fast).unwrap().frames(), 2);
    }

    #[test]
    fn free_ratio_length() {
        let out = resample_by_ratio(&vec![0.1; 1000], 1, 0.75, Quality::Fast).unwrap();
        assert_eq!(out.len(), 750);
        let out = resample_by_ratio(&vec![0.1; 1000], 1, 1.5, Quality::Fast).unwrap();
        assert_eq!(out.len(), 1500);
    }
}
