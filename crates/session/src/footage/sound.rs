//! What can be measured in sound: loudness, where somebody speaks, and the beats of music.

use std::path::Path;

use reframe_ai::beat::{BeatConfig, analyze_beats};
use reframe_ai::vad::{VadConfig, detect_speech};
use reframe_audio::loudness::LoudnessMeter;
use reframe_audio::resample::{Quality, resample};
use reframe_core::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_media::{AudioDecoder, CancelToken, MediaError};
use serde::{Deserialize, Serialize};

use super::store::Kept;
use crate::error::{AppError, Result};

/// The sound a [`SoundMeter`] takes.
pub const RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
/// Decoded at once.
const STEP: i64 = 20 * TICKS_PER_SECOND;
/// Speech and beats are found in a small mono copy, a minute at a time: the detectors keep the
/// spectrum of all they are given.
const SMALL_RATE: u32 = 22_050;
const BLOCK: usize = 60 * SMALL_RATE as usize;
/// The last piece may be this much longer, so that no useless rest is left.
const SPARE: usize = BLOCK / 4;
/// Music with less certain beats has none worth telling.
const SURE_BEAT: f32 = 0.2;
const MAX_ENTRIES: usize = 1_000_000;

/// Times count from the beginning of what was measured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub duration: Ticks,
    pub loudness_lufs: Option<f64>,
    pub loudness_range_lu: Option<f64>,
    pub loudest_moment_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub speech: Vec<(Ticks, Ticks)>,
    pub beats_per_minute: Option<f64>,
    pub beats: Vec<Ticks>,
}

impl Sound {
    /// The parts without speech that last at least `shortest`.
    pub fn pauses(&self, shortest: Ticks) -> Vec<(Ticks, Ticks)> {
        let starts = self.speech.iter().map(|(from, _)| *from);
        let starts = starts.chain([self.duration]);
        let ends = self.speech.iter().map(|(_, to)| *to);
        let gaps = std::iter::once(Ticks::ZERO).chain(ends).zip(starts);
        gaps.filter(|(from, to)| to > from && to.0 - from.0 >= shortest.0)
            .collect()
    }
}

impl Kept for Sound {
    const NAME: &'static str = "sound-1";

    fn is_sane(&self) -> bool {
        let mut last = Ticks::ZERO;
        let in_order = self.speech.iter().all(|(from, to)| {
            let fits = last <= *from && from < to && *to <= self.duration;
            last = *to;
            fits
        });
        in_order
            && self.speech.len() <= MAX_ENTRIES
            && self.beats.len() <= MAX_ENTRIES
            && self.beats.is_sorted()
            && self.beats.first().is_none_or(|beat| *beat >= Ticks::ZERO)
    }
}

/// Measures sound of any length, given piece by piece.
pub struct SoundMeter {
    loudness: LoudnessMeter,
    /// The mono copy that was not searched yet, and where it begins.
    small: Vec<f32>,
    at: usize,
    speech: Vec<(Ticks, Ticks)>,
    beats: Vec<Ticks>,
    /// The tempo that was the surest.
    tempo: Option<(f32, f64)>,
    length: usize,
}

fn small_ticks(samples: usize) -> Result<Ticks> {
    let samples = i64::try_from(samples).unwrap_or(i64::MAX);
    Ok(Ticks::from_samples(SMALL_RATE, samples)?)
}

fn sound_error(error: reframe_frame::FrameError) -> AppError {
    AppError::Failed(error.to_string())
}

impl SoundMeter {
    pub fn new() -> Result<SoundMeter> {
        Ok(SoundMeter {
            loudness: LoudnessMeter::new(RATE, CHANNELS)?,
            small: Vec::new(),
            at: 0,
            speech: Vec::new(),
            beats: Vec::new(),
            tempo: None,
            length: 0,
        })
    }

    /// Takes the next piece, at [`RATE`] and with [`CHANNELS`].
    pub fn push(&mut self, sound: &Audio) -> Result<()> {
        self.loudness.push(sound.samples())?;
        self.length += sound.frames();
        let (both, _) = sound.samples().as_chunks::<2>();
        let mono = both.iter().map(|pair| (pair[0] + pair[1]) / 2.0).collect();
        let mono = Audio::from_interleaved(RATE, 1, mono).map_err(sound_error)?;
        let mono = resample(&mono, SMALL_RATE, Quality::Fast)?;
        self.small.extend_from_slice(mono.samples());
        while self.small.len() >= BLOCK + SPARE {
            let rest = self.small.split_off(BLOCK);
            let block = std::mem::replace(&mut self.small, rest);
            self.search(block)?;
        }
        Ok(())
    }

    fn search(&mut self, block: Vec<f32>) -> Result<()> {
        let (from, length) = (small_ticks(self.at)?, small_ticks(block.len())?);
        self.at += block.len();
        let block = Audio::from_interleaved(SMALL_RATE, 1, block).map_err(sound_error)?;
        let config = VadConfig::default();
        let bridged = Ticks((config.min_pause_secs * TICKS_PER_SECOND as f64) as i64);
        let mut spoken = 0;
        for part in detect_speech(&block, &config)? {
            let (start, end) = (part.range.start, part.range.end);
            spoken += end.0 - start.0;
            let (start, end) = (Ticks(from.0 + start.0), Ticks(from.0 + end.0));
            match self.speech.last_mut() {
                // One sentence that goes on in the next piece.
                Some(last) if start.0 - last.1.0 < bridged.0 => last.1 = end,
                _ => self.speech.push((start, end)),
            }
        }
        // Beats found in talk mean nothing.
        if spoken < length.0 / 2 {
            let found = analyze_beats(&block, &BeatConfig::default())?;
            if let Some(tempo) = found.bpm.filter(|_| found.confidence > SURE_BEAT) {
                if self.tempo.is_none_or(|(sure, _)| found.confidence > sure) {
                    self.tempo = Some((found.confidence, tempo));
                }
                let closest = Ticks((TICKS_PER_SECOND as f64 * 30.0 / tempo) as i64);
                for beat in found.beats {
                    let beat = Ticks(from.0 + beat.time.0);
                    if self
                        .beats
                        .last()
                        .is_none_or(|last| beat.0 - last.0 > closest.0)
                    {
                        self.beats.push(beat);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<Sound> {
        let rest = std::mem::take(&mut self.small);
        if !rest.is_empty() {
            self.search(rest)?;
        }
        let duration = Ticks::from_samples(RATE, i64::try_from(self.length).unwrap_or(i64::MAX))?;
        // The small copy may be a sample longer.
        for (_, end) in &mut self.speech {
            *end = (*end).min(duration);
        }
        self.speech.retain(|(from, to)| from < to);
        let loudness = self.loudness.report();
        Ok(Sound {
            duration,
            loudness_lufs: loudness.integrated_lufs,
            loudness_range_lu: loudness.range_lu,
            loudest_moment_lufs: loudness.max_momentary_lufs,
            true_peak_dbtp: Some(loudness.true_peak_dbtp).filter(|peak| peak.is_finite()),
            speech: self.speech,
            beats_per_minute: self.tempo.map(|(_, tempo)| tempo),
            beats: self.beats,
        })
    }
}

/// Measures all of a file.
pub(super) fn measure(
    file: &Path,
    duration: Ticks,
    cancel: &CancelToken,
    progress: &dyn Fn(i64, i64),
) -> Result<Sound> {
    let mut decoder = AudioDecoder::open(file)?;
    let mut meter = SoundMeter::new()?;
    let mut at = Ticks::ZERO;
    while at < duration {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled.into());
        }
        let next = Ticks((at.0 + STEP).min(duration.0));
        meter.push(&decoder.decode(at..next, RATE, CHANNELS)?)?;
        progress(next.0, duration.0);
        at = next;
    }
    meter.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Ticks {
        Ticks((seconds * TICKS_PER_SECOND as f64) as i64)
    }

    /// A tone in every part of `loud`, in seconds.
    fn tone(seconds: usize, loud: &[(f64, f64)]) -> Audio {
        let samples = (0..seconds * RATE as usize).flat_map(|n| {
            let time = n as f64 / f64::from(RATE);
            let on = loud.iter().any(|(from, to)| (*from..*to).contains(&time));
            let wave = (time * 440.0 * std::f64::consts::TAU).sin() * 0.4;
            [if on { wave as f32 } else { 0.0 }; 2]
        });
        Audio::from_interleaved(RATE, CHANNELS, samples.collect()).unwrap()
    }

    #[test]
    fn what_goes_on_past_a_block_is_one_stretch() {
        let sound = tone(
            200,
            &[(10.0, 20.0), (55.0, 65.0), (119.0, 119.9), (150.0, 200.0)],
        );
        let mut meter = SoundMeter::new().unwrap();
        for piece in sound.samples().chunks(7 * 2 * RATE as usize + 34) {
            let piece = Audio::from_interleaved(RATE, CHANNELS, piece.to_vec()).unwrap();
            meter.push(&piece).unwrap();
        }
        let found = meter.finish().unwrap();
        assert!(found.is_sane());
        assert_eq!(found.duration, at(200.0));
        let expected = [(10.0, 20.0), (55.0, 65.0), (119.0, 119.9), (150.0, 200.0)];
        assert_eq!(found.speech.len(), expected.len(), "{:?}", found.speech);
        for ((from, to), (start, end)) in found.speech.iter().zip(expected) {
            assert!(
                (from.as_secs_f64() - start).abs() < 0.15,
                "{from:?} {start}"
            );
            assert!((to.as_secs_f64() - end).abs() < 0.15, "{to:?} {end}");
        }
    }

    #[test]
    fn pauses_are_what_speech_leaves() {
        let sound = |speech: &[(f64, f64)], duration: f64| Sound {
            duration: at(duration),
            speech: speech.iter().map(|(a, b)| (at(*a), at(*b))).collect(),
            ..Sound::default()
        };
        let speech = [(1.0, 3.0), (4.0, 9.0)];
        assert_eq!(
            sound(&speech, 12.0).pauses(at(1.0)),
            [(at(0.0), at(1.0)), (at(3.0), at(4.0)), (at(9.0), at(12.0))]
        );
        assert_eq!(sound(&speech, 9.0).pauses(at(1.5)), []);
        assert_eq!(sound(&[], 2.0).pauses(at(1.0)), [(at(0.0), at(2.0))]);
    }
}
