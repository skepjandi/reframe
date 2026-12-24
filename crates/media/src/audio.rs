//! Audio decoding to interleaved `f32` at a requested rate and channel count, and waveform
//! peaks for the timeline.

use std::ops::Range;
use std::path::Path;

use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;

use crate::cancel::CancelToken;
use crate::error::{MediaError, Result};
use crate::ffi::{Decoder, Input, Packet, RawFrame, Resampler, StreamDesc};
use crate::timing::TimeBase;
use crate::types::{AudioInfo, HwPolicy, StreamKind};

/// How far before the requested start decoding begins so the codec and resampler are warm.
const PREROLL_SECONDS: i64 = 1;
/// Largest decode a single call may allocate, in bytes of `f32` samples.
const MAX_OUTPUT_BYTES: u64 = 2 << 30;
const MAX_CHANNELS: u16 = 8;
const MIN_RATE: u32 = 8000;
const MAX_RATE: u32 = 384_000;
/// Waveform sample chunk when the file's length is unknown.
const DEFAULT_CHUNK: u64 = 256;
pub const MAX_WAVEFORM_BUCKETS: usize = 1 << 20;

/// Minimum and maximum sample value (mono mix) of one slice of the audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

pub struct AudioDecoder {
    input: Input,
    decoder: Decoder,
    stream: usize,
    time_base: TimeBase,
    start_pts: i64,
    info: AudioInfo,
    packet: Packet,
    reading: Option<Reading>,
    /// Nothing was read yet, so the file stands at its beginning.
    untouched: bool,
}

/// Where a decoder stopped, so that the next range can go on from there. Continuing gives the very
/// samples of one long decode; a seek starts the resampler anew.
struct Reading {
    sample_rate: u32,
    channels: u16,
    resampler: Option<Resampler>,
    /// What was decoded and may still be asked for.
    buffer: SampleBuffer,
    /// The codec was told that the file is over.
    draining: bool,
    finished: bool,
}

/// A range that begins at most this far after the last one is read up to, not sought.
const READ_ON_SECONDS: i64 = 2;

fn pick_audio_stream(input: &Input) -> Option<StreamDesc> {
    (0..input.stream_count())
        .filter_map(|i| input.describe(i))
        .find(|d| d.kind == StreamKind::Audio)
}

impl AudioDecoder {
    pub fn open(path: impl AsRef<Path>) -> Result<AudioDecoder> {
        let path = path.as_ref();
        let input = Input::open(path)?;
        let probe = crate::probe::describe_file(path, &input)?;
        let desc =
            pick_audio_stream(&input).ok_or_else(|| MediaError::NoAudio(path.to_path_buf()))?;
        let info = probe
            .audio
            .ok_or_else(|| MediaError::NoAudio(path.to_path_buf()))?;
        let time_base = TimeBase::new(desc.time_base.0, desc.time_base.1)?;
        let decoder = Decoder::open(&input, desc.index, desc.time_base, HwPolicy::Off)?;
        Ok(AudioDecoder {
            input,
            decoder,
            stream: desc.index,
            time_base,
            start_pts: desc.start_time.unwrap_or(0),
            info,
            packet: Packet::new()?,
            reading: None,
            untouched: true,
        })
    }

    pub fn info(&self) -> &AudioInfo {
        &self.info
    }

    /// Decodes the audio in `range` (time since the start of the file) resampled to
    /// `sample_rate` and mixed to `channels`. The result holds exactly
    /// `floor(end * rate) - floor(start * rate)` sample frames: the parts of the range outside the
    /// file are silence.
    pub fn decode(
        &mut self,
        range: Range<Ticks>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<Audio> {
        let (start, end) = validate_request(&range, sample_rate, channels)?;
        let wanted = usize::try_from(end - start)
            .map_err(|_| MediaError::OutOfRange("audio range".to_owned()))?;
        let mut out = Audio::silence(sample_rate, channels, wanted)?;
        if wanted == 0 {
            return Ok(out);
        }
        let mut reading = match self.reading.take() {
            Some(reading) if reading.goes_on(start, sample_rate, channels) => reading,
            _ => self.start_at(range.start, sample_rate, channels)?,
        };
        while !reading.finished && reading.buffer.end() < end {
            self.read_more(&mut reading)?;
            reading.buffer.trim_before(start);
        }
        reading.buffer.copy_into(start, end, out.samples_mut());
        self.reading = Some(reading);
        Ok(out)
    }

    /// Whether [`AudioDecoder::decode`] from `at` goes on where the last one ended.
    pub fn reads_on(&self, at: Ticks, sample_rate: u32) -> bool {
        let start = at.to_samples_floor(sample_rate).unwrap_or(-1);
        self.reading
            .as_ref()
            .is_some_and(|reading| reading.goes_on(start, sample_rate, reading.channels))
    }

    /// Goes to a little before `from`.
    fn start_at(&mut self, from: Ticks, sample_rate: u32, channels: u16) -> Result<Reading> {
        let preroll = Ticks((from.0 - PREROLL_SECONDS * TICKS_PER_SECOND).max(0));
        if preroll > Ticks::ZERO || !self.untouched {
            let pts = self
                .time_base
                .floor_pts(preroll)?
                .saturating_add(self.start_pts);
            self.input.seek(self.stream, pts)?;
            self.decoder.flush();
        }
        self.untouched = false;
        Ok(Reading {
            sample_rate,
            channels,
            resampler: None,
            buffer: SampleBuffer {
                channels: usize::from(channels),
                origin: from.to_samples_floor(sample_rate)?,
                samples: Vec::new(),
            },
            draining: false,
            finished: false,
        })
    }

    /// Decodes the next frame, or takes the last samples out of the resampler.
    fn read_more(&mut self, reading: &mut Reading) -> Result<()> {
        let mut raw = RawFrame::new()?;
        loop {
            if self.decoder.receive(&mut raw)? {
                if raw.nb_samples() == 0 || raw.sample_rate() == 0 || raw.channels() == 0 {
                    continue;
                }
                let resampler = match &mut reading.resampler {
                    Some(resampler) => resampler,
                    none => {
                        let pts = raw
                            .best_effort_pts()
                            .or_else(|| raw.pts())
                            .unwrap_or(self.start_pts);
                        let first = sample_index(
                            pts - self.start_pts,
                            &self.time_base,
                            reading.sample_rate,
                        )?;
                        reading.buffer.origin = first;
                        none.insert(Resampler::new(&raw, reading.sample_rate, reading.channels)?)
                    }
                };
                return resampler.convert(Some(&raw), &mut reading.buffer.samples);
            }
            if reading.draining {
                reading.finished = true;
                return match &mut reading.resampler {
                    Some(resampler) => resampler.flush(&mut reading.buffer.samples),
                    None => Ok(()),
                };
            }
            match self.input.read(&mut self.packet) {
                Ok(true) => {
                    if self.packet.stream_index() == self.stream {
                        self.decoder.send(Some(&self.packet))?;
                    }
                    self.packet.unref();
                }
                Ok(false) | Err(_) => {
                    self.decoder.send(None)?;
                    reading.draining = true;
                }
            }
        }
    }
}

impl Reading {
    fn goes_on(&self, start: i64, sample_rate: u32, channels: u16) -> bool {
        let ahead = READ_ON_SECONDS * i64::from(sample_rate);
        (self.sample_rate, self.channels) == (sample_rate, channels)
            && start >= self.buffer.origin
            && start <= self.buffer.end().saturating_add(ahead)
    }
}

/// The output sample index of a time in stream units, rounded to the nearest sample.
fn sample_index(at: i64, base: &TimeBase, sample_rate: u32) -> Result<i64> {
    let numerator = i128::from(at) * i128::from(base.num) * i128::from(sample_rate);
    let den = i128::from(base.den);
    let rounded = (numerator * 2 + den).div_euclid(2 * den);
    i64::try_from(rounded).map_err(|_| MediaError::OutOfRange("audio timestamp".to_owned()))
}

fn validate_request(range: &Range<Ticks>, sample_rate: u32, channels: u16) -> Result<(i64, i64)> {
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(MediaError::InvalidArgument(format!(
            "{channels} channels is outside 1..={MAX_CHANNELS}"
        )));
    }
    if !(MIN_RATE..=MAX_RATE).contains(&sample_rate) {
        return Err(MediaError::InvalidArgument(format!(
            "sample rate {sample_rate} is outside {MIN_RATE}..={MAX_RATE}"
        )));
    }
    if range.start.0 < 0 || range.end.0 < range.start.0 {
        return Err(MediaError::InvalidArgument(
            "the audio range must start at 0 or later and not end before it starts".to_owned(),
        ));
    }
    let start = range.start.to_samples_floor(sample_rate)?;
    let end = range.end.to_samples_floor(sample_rate)?;
    let bytes = u64::try_from(end - start)
        .unwrap_or(0)
        .saturating_mul(u64::from(channels))
        .saturating_mul(4);
    if bytes > MAX_OUTPUT_BYTES {
        return Err(MediaError::TooLarge(
            (end - start) as u64,
            u64::from(channels),
        ));
    }
    Ok((start, end))
}

/// Interleaved samples starting at a known output sample index. The first decoded frame fixes it;
/// what follows is laid out without gaps (gaps in a file's timestamps are not reproduced).
struct SampleBuffer {
    channels: usize,
    origin: i64,
    samples: Vec<f32>,
}

impl SampleBuffer {
    fn end(&self) -> i64 {
        self.origin + (self.samples.len() / self.channels) as i64
    }

    /// Drops samples before output index `start`; they cannot be part of the result.
    fn trim_before(&mut self, start: i64) {
        if self.origin >= start {
            return;
        }
        let drop_frames = usize::try_from(start - self.origin)
            .unwrap_or(0)
            .min(self.samples.len() / self.channels);
        self.samples.drain(..drop_frames * self.channels);
        self.origin += drop_frames as i64;
    }

    /// Copies the overlap of `[start, end)` with the buffer into `out`, which is
    /// `(end - start) * channels` long and already silent.
    fn copy_into(&self, start: i64, end: i64, out: &mut [f32]) {
        let from = start.max(self.origin);
        let to = end.min(self.end());
        if to <= from {
            return;
        }
        let count = (to - from) as usize * self.channels;
        let src = (from - self.origin) as usize * self.channels;
        let dst = (from - start) as usize * self.channels;
        out[dst..dst + count].copy_from_slice(&self.samples[src..src + count]);
    }
}

/// Decodes `range` of the file at `path`; see [`AudioDecoder::decode`].
pub fn decode_audio(
    path: impl AsRef<Path>,
    range: Range<Ticks>,
    sample_rate: u32,
    channels: u16,
) -> Result<Audio> {
    AudioDecoder::open(path)?.decode(range, sample_rate, channels)
}

/// Min/max peaks of the whole file's mono mix in `buckets` equal slices.
pub fn waveform_peaks(path: impl AsRef<Path>, buckets: usize) -> Result<Vec<Peak>> {
    waveform_peaks_cancellable(path, buckets, &CancelToken::new())
}

/// [`waveform_peaks`] that stops with [`MediaError::Cancelled`] when `cancel` is set.
pub fn waveform_peaks_cancellable(
    path: impl AsRef<Path>,
    buckets: usize,
    cancel: &CancelToken,
) -> Result<Vec<Peak>> {
    if buckets == 0 || buckets > MAX_WAVEFORM_BUCKETS {
        return Err(MediaError::InvalidArgument(format!(
            "{buckets} buckets is outside 1..={MAX_WAVEFORM_BUCKETS}"
        )));
    }
    let mut decoder = AudioDecoder::open(path)?;
    let rate = decoder.info.sample_rate.clamp(MIN_RATE, MAX_RATE);
    let estimated = decoder.info.duration.map_or(0, |d| {
        i128::from(d.0) * i128::from(rate) / i128::from(TICKS_PER_SECOND)
    });
    let chunk = if estimated > 0 {
        u64::try_from(estimated / (4 * buckets as i128))
            .unwrap_or(1)
            .max(1)
    } else {
        DEFAULT_CHUNK
    };
    let mut fine: Vec<Peak> = Vec::new();
    let mut partial = 0u64;
    let mut current = Peak {
        min: f32::INFINITY,
        max: f32::NEG_INFINITY,
    };
    let mut reading = decoder.start_at(Ticks::ZERO, rate, 1)?;
    while !reading.finished {
        cancel.check()?;
        decoder.read_more(&mut reading)?;
        for sample in reading.buffer.samples.drain(..) {
            current.min = current.min.min(sample);
            current.max = current.max.max(sample);
            partial += 1;
            if partial == chunk {
                fine.push(current);
                partial = 0;
                current = Peak {
                    min: f32::INFINITY,
                    max: f32::NEG_INFINITY,
                };
            }
        }
    }
    if partial > 0 {
        fine.push(current);
    }
    Ok(regroup(&fine, buckets))
}

/// Spreads `fine` peaks over `buckets` slices; every bucket covers at least one fine peak.
fn regroup(fine: &[Peak], buckets: usize) -> Vec<Peak> {
    if fine.is_empty() {
        return vec![Peak { min: 0.0, max: 0.0 }; buckets];
    }
    (0..buckets)
        .map(|b| {
            let from = b * fine.len() / buckets;
            let to = ((b + 1) * fine.len() / buckets)
                .max(from + 1)
                .min(fine.len());
            let from = from.min(to - 1);
            fine[from..to].iter().fold(
                Peak {
                    min: f32::INFINITY,
                    max: f32::NEG_INFINITY,
                },
                |acc, p| Peak {
                    min: acc.min.min(p.min),
                    max: acc.max.max(p.max),
                },
            )
        })
        .collect()
}
