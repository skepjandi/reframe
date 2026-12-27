//! The audio side of the frame graph: every sounding clip becomes one mixer source, and the mixer
//! renders any range of the timeline. Playback and export use the same sources; the sound of a clip
//! is made in pieces when it is needed ([`crate::sound`]), so memory does not grow with the length
//! of a project.
//!
//! Per clip, in this order:
//!
//! 1. decode the source span `[trim_in, trim_in + span)` at the mix rate and channel count
//!    (a compound clip mixes its nested timeline over that span instead);
//! 2. hum removal, noise reduction, voice enhancement and center-channel extraction;
//! 3. **reverse** the samples if the clip is reversed;
//! 4. **speed**: pitch-preserving time-stretch by `span / duration` (0.25x to 4x; slower or
//!    faster rates play as varispeed in the mixer), or along the speed curve;
//! 5. **voice effect** preset (`chipmunk`, `deep`, `robot`, `echo`, `telephone`, `megaphone`,
//!    `cave`);
//! 6. **loudness normalize** to [`NORMALIZE_LUFS`] with a [`NORMALIZE_CEILING_DBTP`] true-peak
//!    ceiling (a silent clip is left alone), then ducking under the speech of other clips;
//! 7. the mixer applies gain (dB, or the keyframed `audio.volume` curve), constant-power pan,
//!    linear fades, mute, and the soft limiter.
//!
//! `noise_reduction` and `enhance_voice` invoke deterministic, model-free cleanup from `reframe-ai`.
//! Vocal modes use classical center-channel mid/side extraction, not learned source separation.

use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

use reframe_audio::fade::{Fade, FadeCurve, Interp};
use reframe_audio::mixer::{AudioSource, Limit, MixConfig, Mixer, SampleProvider};
use reframe_audio::units::db_to_lin;
use reframe_audio::voice::VoicePreset;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::project::{AssetKind, MAX_NESTING, Project, Timeline, TrackKind};
use reframe_core::property::PropertyPath;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;

use crate::error::{RenderError, Result};
use crate::renderer::Renderer;
use crate::sound::{ClipSound, ClipSource, Ducking, Origin, SoundCache, Timing, Treatment};
use crate::source;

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

/// Every sounding clip of a project; renders any range of the timeline.
pub struct AudioPlan {
    config: MixConfig,
    sources: Vec<AudioSource>,
    cache: SoundCache,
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
        let mixed = reframe_audio::mixer::mix(self.sources.clone(), self.config, range)?;
        match self.cache.take_error() {
            Some(error) => Err(error),
            None => Ok(mixed),
        }
    }

    /// The same mix before the limiter of the master, which hides how far the sum is above full
    /// scale. `config().limit` applied to every sample gives [`AudioPlan::mix`] again.
    pub fn without_limiter(mut self) -> AudioPlan {
        self.config.limit = Limit::Off;
        self
    }

    /// The mix for a player: exactly `duration` long, with silence where nothing plays.
    pub fn into_mixer(self, duration: Ticks) -> Result<Mixer> {
        let mut sources = self.sources;
        let mut silence = AudioSource::new(Arc::new(Silence(self.config)));
        silence.duration = Some(duration);
        sources.push(silence);
        Ok(Mixer::new(self.config, sources)?)
    }
}

/// Keeps the clock going where no clip sounds.
struct Silence(MixConfig);

impl SampleProvider for Silence {
    fn sample_rate(&self) -> u32 {
        self.0.sample_rate
    }

    fn channels(&self) -> u16 {
        self.0.channels
    }

    fn frames(&self) -> u64 {
        0
    }

    fn read(&self, _start: i64, out: &mut [f32]) {
        out.fill(0.0);
    }
}

fn frames_for(rate: u32, ticks: Ticks) -> Result<usize> {
    Ok(ticks.to_samples_floor(rate)?.max(0) as usize)
}

pub(crate) fn voice(id: &str) -> Option<VoicePreset> {
    Some(match id {
        "chipmunk" => VoicePreset::Chipmunk,
        "deep" => VoicePreset::Deep,
        "robot" => VoicePreset::Robot,
        "echo" => VoicePreset::Echo,
        "telephone" => VoicePreset::Telephone,
        "megaphone" => VoicePreset::Megaphone,
        "cave" => VoicePreset::Cave,
        _ => return None,
    })
}

impl Renderer {
    /// Every sounding clip of `project`, ready for mixing. What [`AudioPlan::mix`] needs is made
    /// while it mixes.
    pub fn audio_plan(&self, project: &Project, options: MixOptions) -> Result<AudioPlan> {
        self.plan_with(
            project,
            &project.timeline,
            options,
            &SoundCache::waiting(),
            0,
        )
    }

    /// The mix for playback. `cache` makes the sound ahead on its threads, and keeps it for the
    /// next plan: after an edit only the clips that changed are made again.
    pub fn live_audio(&self, project: &Project, cache: &SoundCache) -> Result<Mixer> {
        let options = MixOptions::default();
        let plan = self.plan_with(project, &project.timeline, options, cache, 0)?;
        plan.into_mixer(project.duration())
    }

    /// The mix of `range` at 48 kHz stereo (what playback plays).
    pub fn audio_mix(&self, project: &Project, range: Range<Ticks>) -> Result<Audio> {
        self.audio_plan(project, MixOptions::default())?.mix(range)
    }

    fn plan_with(
        &self,
        project: &Project,
        timeline: &Timeline,
        options: MixOptions,
        cache: &SoundCache,
        depth: usize,
    ) -> Result<AudioPlan> {
        if depth > MAX_NESTING {
            return Err(RenderError::bad_clip(0, "compound clips nest too deep"));
        }
        let mut sounds = Vec::new();
        let any_solo = timeline.audio.iter().any(|track| track.solo);
        for (track, kind) in timeline.tracks() {
            if track.muted || (kind == TrackKind::Audio && any_solo && !track.solo) {
                continue;
            }
            for clip in track.clips.iter().filter(|clip| !clip.audio.mute) {
                if let Some((sound, speed)) = self.clip_sound(project, clip, options, depth)? {
                    sounds.push((clip, Arc::new(sound), speed));
                }
            }
        }
        let mut sources = Vec::with_capacity(sounds.len());
        for (index, (clip, sound, speed)) in sounds.iter().enumerate() {
            let others = sounds
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index);
            let ducking = clip.audio.duck.map(|duck| Ducking {
                duck,
                start: clip.start,
                duration: clip.duration,
                speed: *speed,
                others: others
                    .map(|(_, (clip, sound, speed))| (Arc::clone(sound), clip.start, *speed))
                    .collect(),
                curve: OnceLock::new(),
            });
            let source = ClipSource {
                sound: Arc::clone(sound),
                cache: cache.clone(),
                ducking,
            };
            sources.push(self.source_for(clip, source, *speed)?);
        }
        Ok(AudioPlan {
            config: MixConfig::new(options.sample_rate, options.channels),
            sources,
            cache: cache.clone(),
        })
    }

    fn source_for(&self, clip: &Clip, sound: ClipSource, speed: f32) -> Result<AudioSource> {
        let props = &clip.audio;
        let mut src = AudioSource::new(Arc::new(sound));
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
                .filter_map(|t| Some((t, track.sample(t)?.number()? as f32)))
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
                    .filter_map(|t| Some((t, db_to_lin(track.sample(t)?.number()? as f32))))
                    .collect();
                src.keyframe_interp = Interp::Linear;
                src.gain_db = 0.0;
            }
            _ => src.gain_db = props.gain_db as f32,
        }
        Ok(src)
    }

    /// The clip's sound and the mixer's varispeed factor; `None` for clips without sound.
    fn clip_sound(
        &self,
        project: &Project,
        clip: &Clip,
        options: MixOptions,
        depth: usize,
    ) -> Result<Option<(ClipSound, f32)>> {
        let rate = options.sample_rate;
        let map = clip.time_map()?;
        let span = map.source_span();
        let end = clip.trim_in.checked_add(span)?;
        let (origin, name) = match &clip.kind {
            ClipKind::Media { asset } => {
                let a = source::resolve(&self.root, &self.state, project, clip.id.0, *asset)?;
                match a.kind {
                    AssetKind::Audio => {}
                    AssetKind::Video => {
                        // The project's notes save opening every file before the first sound.
                        let noted = project.asset(*asset).and_then(|asset| asset.facts.as_ref());
                        let sounds = match noted {
                            Some(facts) => facts.has_audio,
                            None => source::probe(&self.state, &a)?.audio.is_some(),
                        };
                        if !sounds {
                            return Ok(None);
                        }
                    }
                    AssetKind::Image | AssetKind::Lut | AssetKind::Font => return Ok(None),
                }
                let name = file_name(&a.path);
                let (asset, path) = (a.id, a.path);
                (Origin::File { asset, path }, name)
            }
            ClipKind::Compound { timeline } => {
                let waiting = SoundCache::waiting();
                let plan = self.plan_with(project, timeline, options, &waiting, depth + 1)?;
                if plan.sources.is_empty() {
                    return Ok(None);
                }
                let mut name = format!("{timeline:?}");
                for asset in timeline.tracks().flat_map(|(track, _)| &track.clips) {
                    if let Some(asset) = asset.asset().and_then(|id| project.asset(id)) {
                        name.push_str(&file_name(&self.root.join(&asset.path)));
                    }
                }
                (Origin::Nested(plan), name)
            }
            ClipKind::Text(_)
            | ClipKind::Sticker { .. }
            | ClipKind::Effect
            | ClipKind::Graphic(_)
            | ClipKind::Page(_)
            | ClipKind::Freeze { .. } => {
                return Ok(None);
            }
        };
        let first = clip.trim_in.to_samples_floor(rate)?;
        let raw_frames = usize::try_from(end.to_samples_floor(rate)? - first).unwrap_or(0);
        let target = frames_for(rate, clip.duration)?;
        let ratio = span.0 as f64 / clip.duration.0 as f64;
        let (timing, frames, varispeed) = if clip.speed.curve.is_some() {
            let duration = clip.duration;
            (Timing::Curve { map, duration }, target, 1.0)
        } else if ratio == 1.0 {
            (Timing::Straight, target, 1.0)
        } else if (0.25..=4.0).contains(&ratio) {
            (Timing::Rate(ratio), target, 1.0)
        } else {
            (Timing::Straight, raw_frames, ratio as f32)
        };
        let props = &clip.audio;
        let treatment = Treatment {
            hum: props.hum_removal,
            noise: props.noise_reduction,
            enhance: props.enhance_voice,
            vocals: props.vocal_isolation,
            voice: props.voice_effect.as_deref().and_then(voice),
            normalize: props.loudness_normalize,
            reverse: clip.speed.reverse,
        };
        if raw_frames == 0 || frames == 0 {
            return Ok(None);
        }
        let place = format!(
            "{name}|{first}|{raw_frames}|{frames}|{options:?}|{:?}",
            clip.speed
        );
        let key = format!("{place}|{treatment:?}");
        let sound = ClipSound {
            key: key.into(),
            origin: Arc::new(origin),
            options,
            first,
            raw_frames,
            frames,
            timing,
            treatment,
            plain: None,
        };
        Ok(Some((sound.with_plain(&place), varispeed)))
    }
}

/// A file as it is now: another file under the same path is another sound.
fn file_name(path: &std::path::Path) -> String {
    let known = std::fs::metadata(path).ok();
    let size = known.as_ref().map_or(0, std::fs::Metadata::len);
    let changed = known.and_then(|meta| meta.modified().ok());
    let changed = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    let changed = changed.map_or(0, |at| at.as_nanos());
    format!("{}|{size}|{changed}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert_eq!(voice(id), Some(preset));
        }
        assert_eq!(voice("x"), None);
    }

    #[test]
    fn mix_options_default_to_48k_stereo() {
        let o = MixOptions::default();
        assert_eq!((o.sample_rate, o.channels), (48_000, 2));
        assert_eq!(frames_for(48_000, Ticks(TICKS_PER_SECOND)).unwrap(), 48_000);
        assert_eq!(frames_for(48_000, Ticks(-5)).unwrap(), 0);
    }
}
