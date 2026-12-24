//! How loud a clip is at a moment, for animations that follow a sound.
//!
//! The file is heard in pieces of 20 seconds, each on its own, so that any frame can be drawn
//! first and gives the same picture.

use std::path::Path;
use std::sync::Arc;

use reframe_ai::beat::{BeatConfig, analyze_beats};
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::motion::{Heard, Listen};
use reframe_core::project::{AssetKind, Id, Project, Timeline};
use reframe_core::property::PropertyPath;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_media::AudioDecoder;

use crate::renderer::Renderer;
use crate::source::{self, lock};

const PIECE_SECONDS: i64 = 20;
/// Heard before a piece, so that filters are settled and beats known at its start.
const EARLIER: i64 = 4;
const RATE: u32 = 22_050;
/// Values per second.
const FINE: i64 = 100;
/// What counts as silent and as loud, in decibels below full scale.
const QUIET: f32 = -45.0;
const LOUD: f32 = -8.0;
/// Upper end of the bass, in hertz.
const BASS: f32 = 150.0;
/// Seconds in which a beat falls to about a third.
const FADES: f32 = 0.15;

/// A piece of a file: decibels, and beats from 0 to 1, a hundred times per second.
pub(crate) struct Ear {
    loudness: Vec<f32>,
    bass: Vec<f32>,
    beats: Vec<f32>,
}

impl Ear {
    fn listen(path: &Path, piece: i64) -> Option<Ear> {
        let begin = piece * PIECE_SECONDS;
        let early = (begin - EARLIER).max(0);
        // One value more, to have a neighbour at the end.
        let end = Ticks((begin + PIECE_SECONDS) * TICKS_PER_SECOND + TICKS_PER_SECOND / FINE);
        let range = Ticks(early * TICKS_PER_SECOND)..end;
        let audio = AudioDecoder::open(path).ok()?.decode(range, RATE, 1).ok()?;
        let skip = ((begin - early) * FINE) as usize;
        let count = (PIECE_SECONDS * FINE + 1) as usize;
        let samples = audio.samples();
        let low = low_pass(samples);
        let analysis = analyze_beats(&audio, &BeatConfig::default()).ok();
        let mut beats = vec![0.0f32; skip + count];
        if let Some(analysis) = analysis {
            let strikes: Vec<Ticks> = match analysis.bpm {
                Some(_) => analysis.beats.iter().map(|beat| beat.time).collect(),
                None => analysis.onsets.iter().map(|onset| onset.time).collect(),
            };
            fall_after(&mut beats, &strikes);
        }
        Some(Ear {
            loudness: decibels(samples, skip, count),
            bass: decibels(&low, skip, count),
            beats: beats.split_off(skip),
        })
    }

    /// The value at a time after the start of the piece.
    fn at(&self, to: Heard, time: f64) -> f32 {
        let values = match to {
            Heard::Loudness => &self.loudness,
            Heard::Bass => &self.bass,
            Heard::Beats => &self.beats,
        };
        let place = (time * FINE as f64).max(0.0);
        let index = place as usize;
        let value = |i: usize| values.get(i).copied().unwrap_or(f32::NEG_INFINITY);
        let (a, b) = (value(index), value(index + 1));
        match a.is_finite() && b.is_finite() {
            true => a + (b - a) * (place.fract() as f32),
            false => a,
        }
    }
}

/// Four gentle low-passes one after the other: 24 dB per octave.
fn low_pass(samples: &[f32]) -> Vec<f32> {
    let keep = (-std::f32::consts::TAU * BASS * 2.0 / RATE as f32).exp();
    let mut out = samples.to_vec();
    for _ in 0..4 {
        let mut held = 0.0;
        for sample in &mut out {
            held = *sample + (held - *sample) * keep;
            *sample = held;
        }
    }
    out
}

/// The level around each hundredth of a second, falling slowly so that nothing flickers.
fn decibels(samples: &[f32], skip: usize, count: usize) -> Vec<f32> {
    let step = f64::from(RATE) / FINE as f64;
    let mut held = QUIET * 2.0;
    let mut out = Vec::with_capacity(count);
    for i in 0..skip + count {
        let middle = (i as f64 * step) as usize;
        let from = middle.saturating_sub(step as usize).min(samples.len());
        let to = (middle + step as usize).min(samples.len());
        let window = &samples[from..to];
        let power: f32 = window.iter().map(|s| s * s).sum::<f32>() / window.len().max(1) as f32;
        let now = 10.0 * (power + 1e-9).log10();
        // Up at once, down by at most 1.5 dB per hundredth of a second.
        held = now.max(held - 1.5);
        if i >= skip {
            out.push(held);
        }
    }
    out
}

fn fall_after(values: &mut [f32], strikes: &[Ticks]) {
    let mut strikes = strikes.iter().peekable();
    let mut last: Option<f64> = None;
    for (i, value) in values.iter_mut().enumerate() {
        let now = i as f64 / FINE as f64;
        while let Some(strike) = strikes.next_if(|strike| strike.as_secs_f64() <= now) {
            last = Some(strike.as_secs_f64());
        }
        if let Some(last) = last {
            *value = (-((now - last) as f32) / FADES).exp();
        }
    }
}

/// The clip with this id on the timeline that also has `beside`.
fn neighbour(timeline: &Timeline, beside: Id, wanted: Id) -> Option<&Clip> {
    if timeline.clip(beside).is_some() {
        return timeline.clip(wanted);
    }
    let clips = timeline.tracks().flat_map(|(track, _)| &track.clips);
    clips
        .filter_map(|clip| match &clip.kind {
            ClipKind::Compound { timeline } => Some(timeline),
            _ => None,
        })
        .find_map(|timeline| neighbour(timeline, beside, wanted))
}

impl Renderer {
    /// How strongly `clip` hears what it listens to `rel` after its start, from 0 to 1.
    pub(crate) fn hears(&self, project: &Project, clip: &Clip, listen: &Listen, rel: Ticks) -> f64 {
        self.heard(project, clip, listen, rel).unwrap_or(0.0)
    }

    fn heard(&self, project: &Project, clip: &Clip, listen: &Listen, rel: Ticks) -> Option<f64> {
        let source = neighbour(&project.timeline, clip.id, listen.clip)?;
        let ClipKind::Media { asset } = source.kind else {
            return None;
        };
        let own = clip.start.checked_add(rel).ok()?;
        let own = own.checked_sub(source.start).ok()?;
        if own < Ticks::ZERO || own >= source.duration || source.audio.mute {
            return None;
        }
        let asset = source::resolve(&self.root, &self.state, project, source.id.0, asset).ok()?;
        if !matches!(asset.kind, AssetKind::Audio | AssetKind::Video) {
            return None;
        }
        let time = source
            .shown_source_time(&source.time_map().ok()?, own)
            .ok()?;
        let piece = time.0.max(0) / (PIECE_SECONDS * TICKS_PER_SECOND);
        let key = (asset.path.clone(), piece);
        let known = lock(&self.state).ears.get(&key).cloned();
        let ear = match known {
            Some(ear) => ear,
            None => {
                let ear = Ear::listen(&asset.path, piece).map(Arc::new);
                lock(&self.state).remember_ear(key, ear.clone());
                ear
            }
        }?;
        let within = Ticks(time.0 - piece * PIECE_SECONDS * TICKS_PER_SECOND).as_secs_f64();
        let value = ear.at(listen.to, within);
        let level = match listen.to {
            Heard::Beats => value,
            Heard::Loudness | Heard::Bass => {
                let gain = source.value_at(&PropertyPath::Volume, own).unwrap_or(0.0) as f32;
                (value + gain - QUIET) / (LOUD - QUIET)
            }
        };
        Some(f64::from(level.clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, volume: f32) -> Vec<f32> {
        let step = std::f32::consts::TAU * hertz / RATE as f32;
        (0..RATE)
            .map(|i| (i as f32 * step).sin() * volume)
            .collect()
    }

    #[test]
    fn the_bass_hears_low_tones_and_not_high_ones() {
        let level = |hertz| decibels(&low_pass(&tone(hertz, 0.5)), 50, 1)[0];
        assert!(level(60.0) > -14.0, "{}", level(60.0));
        assert!(level(2000.0) < -60.0, "{}", level(2000.0));
        let loud = decibels(&tone(2000.0, 0.5), 50, 1)[0];
        assert!((loud - -9.0).abs() < 0.2, "{loud}");
    }

    #[test]
    fn a_beat_strikes_and_falls() {
        let mut values = vec![0.0; 100];
        let at = |hundredths: i64| Ticks(TICKS_PER_SECOND / 100 * hundredths);
        fall_after(&mut values, &[at(10), at(60)]);
        assert_eq!((values[9], values[10], values[60]), (0.0, 1.0, 1.0));
        assert!(values[59] < 0.05 && values[25] > 0.3 && values[25] < 0.4);
    }
}
