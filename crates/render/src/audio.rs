//! The audio side of the frame graph: every sounding clip becomes one prepared buffer and one
//! mixer source, and the mixer renders any range of the timeline.
//!
//! Per clip, in this order:
//!
//! 1. decode the source span `[trim_in, trim_in + span)` at the mix rate and channel count
//!    (a compound clip mixes its nested timeline over that span instead);
//! 2. **reverse** the samples if the clip is reversed;
//! 3. **speed**: pitch-preserving time-stretch by `span / duration` (0.25x to 4x; slower or
//!    faster rates play as varispeed in the mixer). A speed curve contributes its average rate;
//! 4. **voice effect** preset (`chipmunk`, `deep`, `robot`, `echo`, `telephone`, `megaphone`,
//!    `cave`);
//! 5. **loudness normalize** to [`NORMALIZE_LUFS`] with a [`NORMALIZE_CEILING_DBTP`] true-peak
//!    ceiling (a silent clip is left alone);
//! 6. the mixer applies gain (dB, or the keyframed `audio.volume` curve), constant-power pan,
//!    linear fades, mute, and the soft limiter.
//!
//! `noise_reduction` and `enhance_voice` invoke deterministic, model-free cleanup from `reframe-ai`.
//! Vocal modes use classical center-channel mid/side extraction, not learned source separation.

use std::ops::Range;
use std::sync::Arc;

use reframe_ai::audio::{
    HumConfig, NoiseReductionConfig, VoiceEnhanceConfig, enhance_voice, reduce_noise, remove_hum,
};
use reframe_ai::vad::{VadConfig, detect_speech};
use reframe_audio::dsp::dynamics::{AutoDuckParams, duck_ranges};
use reframe_audio::fade::{Fade, FadeCurve, Interp};
use reframe_audio::loudness::normalize_to;
use reframe_audio::mixer::{AudioSource, MixConfig, mix};
use reframe_audio::stretch::time_stretch;
use reframe_audio::vocals::{isolate_vocals, remove_vocals};
use reframe_audio::voice::{VoicePreset, apply_voice};
use reframe_audio::{AudioError, units::db_to_lin};
use reframe_core::audio::VocalIsolation;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::project::{AssetKind, MAX_NESTING, Project, Timeline, TrackKind};
use reframe_core::property::PropertyPath;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_media::AudioDecoder;

use crate::error::{RenderError, Result};
use crate::renderer::Renderer;
use crate::source::{self, media_failure};

/// Loudness target of a clip with `loudness_normalize` set.
pub const NORMALIZE_LUFS: f64 = -14.0;
/// True-peak ceiling used with [`NORMALIZE_LUFS`].
pub const NORMALIZE_CEILING_DBTP: f64 = -1.0;
/// Spacing of the samples taken from a keyframed volume curve.
const VOLUME_STEP: Ticks = Ticks(TICKS_PER_SECOND / 100);
const MAX_VOLUME_POINTS: usize = 20_000;

/// The mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MixOptions {
    /// Must divide 705,600,000 (44.1 kHz and 48 kHz do).
    pub sample_rate: u32,
    /// 1, 2 or 6.
    pub channels: u16,
}

impl Default for MixOptions {
    fn default() -> MixOptions {
        MixOptions {
            sample_rate: 48_000,
            channels: 2,
        }
    }
}

/// Every sounding clip of a project, decoded and prepared; renders any range of the timeline.
pub struct AudioPlan {
    config: MixConfig,
    sources: Vec<AudioSource>,
}

impl AudioPlan {
    pub fn config(&self) -> MixConfig {
        self.config
    }

    /// Number of clips that make sound.
    pub fn source_count(&self) -> usize {
        self.sources.len()
    }

    /// Renders `range` of the timeline: exactly `floor(end * rate) - floor(start * rate)` sample
    /// frames; silence where nothing plays.
    pub fn mix(&self, range: Range<Ticks>) -> Result<Audio> {
        Ok(mix(self.sources.clone(), self.config, range)?)
    }
}

fn frames_for(rate: u32, ticks: Ticks) -> Result<usize> {
    Ok(ticks.to_samples_floor(rate)?.max(0) as usize)
}

/// Pads with silence or cuts so the buffer has exactly `frames` sample frames.
fn fit_length(audio: Audio, frames: usize) -> Result<Audio> {
    if audio.frames() == frames {
        return Ok(audio);
    }
    let ch = usize::from(audio.channels());
    let mut samples = audio.samples().to_vec();
    samples.resize(frames * ch, 0.0);
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        samples,
    )?)
}

fn reversed(audio: &Audio) -> Result<Audio> {
    let ch = usize::from(audio.channels());
    let mut samples = Vec::with_capacity(audio.samples().len());
    for frame in audio.samples().chunks_exact(ch).rev() {
        samples.extend_from_slice(frame);
    }
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        samples,
    )?)
}

fn voice(clip: u64, id: &str) -> Result<VoicePreset> {
    Ok(match id {
        "chipmunk" => VoicePreset::Chipmunk,
        "deep" => VoicePreset::Deep,
        "robot" => VoicePreset::Robot,
        "echo" => VoicePreset::Echo,
        "telephone" => VoicePreset::Telephone,
        "megaphone" => VoicePreset::Megaphone,
        "cave" => VoicePreset::Cave,
        _ => {
            return Err(RenderError::UnknownVoice {
                clip,
                id: id.to_owned(),
            });
        }
    })
}

/// Stretches short regions at the rate integrated by the clip's time map.
fn stretch_curve(
    audio: &Audio,
    clip: &Clip,
    map: &reframe_core::speed::TimeMap,
    options: MixOptions,
) -> Result<Audio> {
    const SEGMENT: i64 = TICKS_PER_SECOND / 4;
    let channels = usize::from(audio.channels());
    let target_frames = frames_for(options.sample_rate, clip.duration)?;
    let mut output = Vec::with_capacity(target_frames.saturating_mul(channels));
    let mut timeline_start = Ticks::ZERO;
    while timeline_start < clip.duration {
        let timeline_end = Ticks(
            timeline_start
                .0
                .saturating_add(SEGMENT)
                .min(clip.duration.0),
        );
        let source_start = map.consumed(timeline_start)?;
        let source_end = map.consumed(timeline_end)?;
        let first = source_start.to_samples_floor(options.sample_rate)?.max(0) as usize;
        let last = source_end.to_samples_floor(options.sample_rate)?.max(0) as usize;
        let input_start = first.min(audio.frames());
        let input_end = last.min(audio.frames()).max(input_start);
        let samples = audio.samples()[input_start * channels..input_end * channels].to_vec();
        let input = Audio::from_interleaved(options.sample_rate, options.channels, samples)?;
        let output_start = timeline_start.to_samples_floor(options.sample_rate)?.max(0) as usize;
        let output_end = timeline_end.to_samples_floor(options.sample_rate)?.max(0) as usize;
        let count = output_end.saturating_sub(output_start);
        let rate =
            (source_end.0 - source_start.0) as f64 / (timeline_end.0 - timeline_start.0) as f64;
        let stretched = if count == 0 || input.frames() == 0 {
            Audio::silence(options.sample_rate, options.channels, count)?
        } else {
            fit_length(time_stretch(&input, rate)?, count)?
        };
        output.extend_from_slice(stretched.samples());
        timeline_start = timeline_end;
    }
    let mut result = Audio::from_interleaved(options.sample_rate, options.channels, output)?;
    result = fit_length(result, target_frames)?;
    Ok(result)
}

fn audio_time_map(
    audio: Audio,
    clip: &Clip,
    map: &reframe_core::speed::TimeMap,
    span: Ticks,
    options: MixOptions,
) -> Result<(Audio, f32)> {
    if clip.speed.curve.is_some() {
        return Ok((stretch_curve(&audio, clip, map, options)?, 1.0));
    }
    let target = frames_for(options.sample_rate, clip.duration)?;
    let rate = span.0 as f64 / clip.duration.0 as f64;
    if (0.25..=4.0).contains(&rate) {
        Ok((fit_length(time_stretch(&audio, rate)?, target)?, 1.0))
    } else {
        Ok((audio, rate as f32))
    }
}

struct PreparedAudio<'a> {
    clip: &'a Clip,
    audio: Audio,
    speed: f32,
}

/// Detects speech once per prepared clip, unions all other clips' speech for each ducked clip,
/// and bakes the resulting envelope into that clip's buffer. This common plan is used by both
/// preview and export.
fn duck_under_speech(prepared: &mut [PreparedAudio<'_>], sample_rate: u32) -> Result<()> {
    if !prepared.iter().any(|p| p.clip.audio.duck.is_some()) {
        return Ok(());
    }
    let config = VadConfig::default();
    let mut speech: Vec<Vec<Range<Ticks>>> = Vec::with_capacity(prepared.len());
    for item in prepared.iter() {
        let spans = if item.audio.frames() == 0 {
            Vec::new()
        } else {
            detect_speech(&item.audio, &config)?
                .into_iter()
                .map(|s| {
                    let speed = f64::from(item.speed);
                    let start = item
                        .clip
                        .start
                        .0
                        .saturating_add((s.range.start.0 as f64 / speed).round() as i64);
                    let end = item
                        .clip
                        .start
                        .0
                        .saturating_add((s.range.end.0 as f64 / speed).round() as i64);
                    Ticks(start)..Ticks(end)
                })
                .collect()
        };
        speech.push(spans);
    }
    for (i, item) in prepared.iter_mut().enumerate() {
        let Some(duck) = item.clip.audio.duck else {
            continue;
        };
        let clip = item.clip;
        let clip_end = clip.start.checked_add(clip.duration)?;
        let mut ranges = Vec::new();
        for (other, spans) in speech.iter().enumerate() {
            if i == other {
                continue;
            }
            for span in spans {
                let start = span.start.max(clip.start);
                let end = span.end.min(clip_end);
                if start < end {
                    let a = timeline_offset_frames(
                        Ticks(start.0.saturating_sub(clip.start.0)),
                        item.speed,
                        sample_rate,
                    )?;
                    let b = timeline_offset_frames(
                        Ticks(end.0.saturating_sub(clip.start.0)),
                        item.speed,
                        sample_rate,
                    )?;
                    ranges.push(a..b);
                }
            }
        }
        if ranges.is_empty() {
            continue;
        }
        let attack = timeline_offset_frames(duck.attack, item.speed, sample_rate)?;
        let release = timeline_offset_frames(duck.release, item.speed, sample_rate)?;
        item.audio = duck_ranges(
            &item.audio,
            &ranges,
            AutoDuckParams {
                floor: db_to_lin(-(duck.amount_db as f32)),
                attack_frames: attack,
                release_frames: release,
            },
        )?;
    }
    Ok(())
}

fn timeline_offset_frames(offset: Ticks, speed: f32, sample_rate: u32) -> Result<usize> {
    if (speed - 1.0).abs() < f32::EPSILON {
        Ok(offset.to_samples_floor(sample_rate)?.max(0) as usize)
    } else {
        let frames = (offset.0 as f64 * f64::from(speed) * f64::from(sample_rate)
            / TICKS_PER_SECOND as f64)
            .round();
        Ok(frames.clamp(0.0, usize::MAX as f64) as usize)
    }
}

impl Renderer {
    /// Prepares every sounding clip of `project` for mixing.
    pub fn audio_plan(&self, project: &Project, options: MixOptions) -> Result<AudioPlan> {
        let mut sources = Vec::new();
        self.collect_audio(project, &project.timeline, options, 0, &mut sources)?;
        Ok(AudioPlan {
            config: MixConfig::new(options.sample_rate, options.channels),
            sources,
        })
    }

    /// The mix of `range` at 48 kHz stereo (what playback plays).
    pub fn audio_mix(&self, project: &Project, range: Range<Ticks>) -> Result<Audio> {
        self.audio_plan(project, MixOptions::default())?.mix(range)
    }

    fn collect_audio(
        &self,
        project: &Project,
        timeline: &Timeline,
        options: MixOptions,
        depth: usize,
        out: &mut Vec<AudioSource>,
    ) -> Result<()> {
        if depth > MAX_NESTING {
            return Err(RenderError::bad_clip(0, "compound clips nest too deep"));
        }
        let mut prepared = Vec::new();
        let any_solo = timeline.audio.iter().any(|track| track.solo);
        for (track, kind) in timeline.tracks() {
            if track.muted || (kind == TrackKind::Audio && any_solo && !track.solo) {
                continue;
            }
            for clip in &track.clips {
                if clip.audio.mute {
                    continue;
                }
                let Some((audio, speed)) = self.clip_audio(project, clip, options, depth)? else {
                    continue;
                };
                prepared.push(PreparedAudio { clip, audio, speed });
            }
        }
        duck_under_speech(&mut prepared, options.sample_rate)?;
        for item in prepared {
            out.push(self.source_for(item.clip, item.audio, item.speed)?);
        }
        Ok(())
    }
    fn source_for(&self, clip: &Clip, buffer: Audio, speed: f32) -> Result<AudioSource> {
        let props = &clip.audio;
        let mut src = AudioSource::new(Arc::new(buffer));
        src.start = clip.start;
        src.duration = Some(clip.duration);
        src.speed = speed;
        src.pan = props.pan as f32;
        if let Some(track) = clip.keyframes.get(&PropertyPath::Pan)
            && !track.is_empty()
        {
            let first = track.first_time().unwrap_or(Ticks::ZERO);
            let last = track.last_time().unwrap_or(Ticks::ZERO);
            let mut times: Vec<Ticks> = track.keys().iter().map(|k| k.time).collect();
            let steps = ((last.0 - first.0) / VOLUME_STEP.0).max(0) as usize;
            if steps <= MAX_VOLUME_POINTS {
                times.extend((1..steps).map(|i| Ticks(first.0 + i as i64 * VOLUME_STEP.0)));
            }
            times.sort();
            times.dedup();
            src.pan_keyframes = times
                .into_iter()
                .filter_map(|t| track.sample(t).map(|pan| (t, pan as f32)))
                .collect();
            src.keyframe_interp = Interp::Linear;
        }
        src.fade_in = Fade::new(props.fade_in, FadeCurve::Linear);
        src.fade_out = Fade::new(props.fade_out, FadeCurve::Linear);
        match clip.keyframes.get(&PropertyPath::Volume) {
            Some(track) if !track.is_empty() => {
                let (first, last) = (
                    track.first_time().unwrap_or(Ticks::ZERO),
                    track.last_time().unwrap_or(Ticks::ZERO),
                );
                let mut times: Vec<Ticks> = track.keys().iter().map(|k| k.time).collect();
                let steps = ((last.0 - first.0) / VOLUME_STEP.0).max(0) as usize;
                if steps <= MAX_VOLUME_POINTS {
                    times.extend((1..steps).map(|i| Ticks(first.0 + i as i64 * VOLUME_STEP.0)));
                }
                times.sort();
                times.dedup();
                src.volume_keyframes = times
                    .into_iter()
                    .filter_map(|t| track.sample(t).map(|db| (t, db_to_lin(db as f32))))
                    .collect();
                src.keyframe_interp = Interp::Linear;
                src.gain_db = 0.0;
            }
            _ => src.gain_db = props.gain_db as f32,
        }
        Ok(src)
    }

    /// The clip's prepared samples (exactly its duration long at normal speed) and the mixer
    /// varispeed factor; `None` for clips without sound.
    fn clip_audio(
        &self,
        project: &Project,
        clip: &Clip,
        options: MixOptions,
        depth: usize,
    ) -> Result<Option<(Audio, f32)>> {
        let map = clip.time_map()?;
        let span = map.source_span();
        let range = clip.trim_in..clip.trim_in.checked_add(span)?;
        let raw = match &clip.kind {
            ClipKind::Media { asset } => {
                let a = source::resolve(&self.root, &self.state, project, clip.id.0, *asset)?;
                match a.kind {
                    AssetKind::Audio => {}
                    AssetKind::Video => {
                        if source::probe(&self.state, &a)?.audio.is_none() {
                            return Ok(None);
                        }
                    }
                    AssetKind::Image | AssetKind::Lut => return Ok(None),
                }
                AudioDecoder::open(&a.path)
                    .and_then(|mut d| d.decode(range, options.sample_rate, options.channels))
                    .map_err(|e| media_failure(a.id, &a.path, e))?
            }
            ClipKind::Compound { timeline } => {
                let mut inner = Vec::new();
                self.collect_audio(project, timeline, options, depth + 1, &mut inner)?;
                if inner.is_empty() {
                    return Ok(None);
                }
                let plan = AudioPlan {
                    config: MixConfig::new(options.sample_rate, options.channels),
                    sources: inner,
                };
                plan.mix(range)?
            }
            ClipKind::Text(_)
            | ClipKind::Sticker { .. }
            | ClipKind::Effect
            | ClipKind::Freeze { .. } => {
                return Ok(None);
            }
        };
        let mut audio = raw;
        if clip.audio.hum_removal {
            audio = remove_hum(&audio, &HumConfig::default())?;
        }
        if clip.audio.noise_reduction {
            audio = reduce_noise(&audio, None, &NoiseReductionConfig::default())?;
        }
        if clip.audio.enhance_voice {
            audio = enhance_voice(&audio, &VoiceEnhanceConfig::default())?;
        }
        match clip.audio.vocal_isolation {
            VocalIsolation::Off => {}
            VocalIsolation::Isolate => audio = isolate_vocals(&audio)?,
            VocalIsolation::Remove => audio = remove_vocals(&audio)?,
        }
        if clip.speed.reverse {
            audio = reversed(&audio)?;
        }
        let (mut audio, varispeed) = audio_time_map(audio, clip, &map, span, options)?;
        if let Some(id) = &clip.audio.voice_effect {
            audio = apply_voice(&audio, voice(clip.id.0, id)?)?;
        }
        if clip.audio.loudness_normalize {
            match normalize_to(&audio, NORMALIZE_LUFS, Some(NORMALIZE_CEILING_DBTP)) {
                Ok(n) => audio = n.audio,
                Err(AudioError::Silent) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Some((audio, varispeed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Audio {
        let samples = (0..frames * 2).map(|i| (i / 2) as f32).collect();
        Audio::from_interleaved(48_000, 2, samples).unwrap()
    }

    #[test]
    fn fit_length_pads_and_cuts() {
        let a = fit_length(tone(4), 6).unwrap();
        assert_eq!(a.frames(), 6);
        assert_eq!(
            a.samples(),
            &[0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 0.0, 0.0, 0.0, 0.0]
        );
        let b = fit_length(tone(4), 2).unwrap();
        assert_eq!(b.samples(), &[0.0, 0.0, 1.0, 1.0]);
        let same = fit_length(tone(4), 4).unwrap();
        assert_eq!(same, tone(4));
    }

    #[test]
    fn reversed_flips_frames_not_channels() {
        let samples = vec![1.0, 10.0, 2.0, 20.0, 3.0, 30.0];
        let a = Audio::from_interleaved(48_000, 2, samples).unwrap();
        assert_eq!(
            reversed(&a).unwrap().samples(),
            &[3.0, 30.0, 2.0, 20.0, 1.0, 10.0]
        );
        let empty = Audio::silence(48_000, 2, 0).unwrap();
        assert_eq!(reversed(&empty).unwrap().frames(), 0);
    }

    #[test]
    fn voice_ids() {
        for (id, preset) in [
            ("chipmunk", VoicePreset::Chipmunk),
            ("deep", VoicePreset::Deep),
            ("robot", VoicePreset::Robot),
            ("echo", VoicePreset::Echo),
            ("telephone", VoicePreset::Telephone),
            ("megaphone", VoicePreset::Megaphone),
            ("cave", VoicePreset::Cave),
        ] {
            assert_eq!(voice(1, id).unwrap(), preset);
        }
        assert!(matches!(
            voice(3, "x"),
            Err(RenderError::UnknownVoice { clip: 3, .. })
        ));
    }

    #[test]
    fn mix_options_default_to_48k_stereo() {
        let o = MixOptions::default();
        assert_eq!((o.sample_rate, o.channels), (48_000, 2));
        assert_eq!(frames_for(48_000, Ticks(TICKS_PER_SECOND)).unwrap(), 48_000);
        assert_eq!(frames_for(48_000, Ticks(-5)).unwrap(), 0);
    }
}
