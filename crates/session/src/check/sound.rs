//! Mistakes in the sound, and the numbers of the mix.

use std::path::Path;

use reframe_core::property::PropertyPath;
use reframe_core::{Clip, ClipKind, Id, TICKS_PER_SECOND, Ticks, TrackKind};
use reframe_media::CancelToken;
use reframe_render::{MixOptions, NORMALIZE_LUFS, RenderOptions, Renderer};

use super::picture::end;
use super::{Bench, Code, from_seconds, seconds, stop};
use crate::error::Result;
use crate::footage::{CHANNELS, RATE, Sound, SoundMeter};

const STEP: i64 = 20 * TICKS_PER_SECOND;
/// Quieter than this, a tenth of a second counts as silence.
const SILENCE_DBFS: f64 = -50.0;
/// The limiter rounds peaks off up to here without being noticed; louder than that, it distorts.
const TOO_LOUD_DB: f64 = 1.0;
const LOUDNESS_SPARE_LU: f64 = 1.5;
/// Music this much quieter than a voice leaves it easy to understand.
const BELOW_SPEECH_LU: f64 = 10.0;
/// Speech in that much of a file makes it a recording of speech.
const MOSTLY: f64 = 0.5;

/// The mix of the whole timeline.
pub struct Mix {
    pub sound: Sound,
    /// The share of time in which nothing is heard.
    pub silence: f64,
}

pub fn listen(
    bench: &mut Bench,
    root: &Path,
    target: Option<f64>,
    cancel: &CancelToken,
) -> Result<Option<Mix>> {
    cut_words(bench);
    music_over_speech(bench);
    let renderer = Renderer::new(root, RenderOptions::default())?;
    let options = MixOptions {
        sample_rate: RATE,
        channels: CHANNELS,
    };
    // A missing file is a finding already.
    let Ok(plan) = renderer.audio_plan(bench.project, options) else {
        bench
            .unchecked
            .push("the mix: a sound cannot be read".to_owned());
        return Ok(None);
    };
    if plan.source_count() == 0 {
        return Ok(None);
    }
    let limit = plan.config().limit;
    let plan = plan.without_limiter();
    let whole = bench.whole();
    let mut meter = SoundMeter::new()?;
    let (mut quiet, mut blocks) = (0_u64, 0_u64);
    let mut loudest: Option<(f32, Ticks)> = None;
    let mut at = whole.0;
    while at < whole.1 {
        stop(cancel)?;
        let next = Ticks((at.0 + STEP).min(whole.1.0));
        let mut sound = plan.mix(at..next)?;
        let block = RATE as usize / 10 * usize::from(CHANNELS);
        for (index, samples) in sound.samples().chunks(block).enumerate() {
            let power = samples.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
            let level = 10.0 * (power / samples.len() as f64).max(1e-12).log10();
            quiet += u64::from(level < SILENCE_DBFS);
            blocks += 1;
            let peak = samples.iter().fold(0.0_f32, |peak, v| peak.max(v.abs()));
            if loudest.is_none_or(|(known, _)| peak > known) {
                let time = Ticks(at.0 + index as i64 * TICKS_PER_SECOND / 10);
                loudest = Some((peak, time));
            }
        }
        // What is heard went through the limiter.
        for sample in sound.samples_mut() {
            *sample = limit.apply(*sample);
        }
        meter.push(&sound)?;
        at = next;
    }
    let mut sound = meter.finish()?;
    // A voice hides the beats in the mix, so those of the music itself are better.
    if let Some((beats, tempo)) = beats(bench) {
        (sound.beats, sound.beats_per_minute) = (beats, Some(tempo));
    }
    let loudest = loudest.map(|(peak, time)| (20.0 * f64::from(peak).log10(), time));
    if let Some((peak, time)) = loudest.filter(|(peak, _)| *peak > TOO_LOUD_DB) {
        let until = Ticks((time.0 + TICKS_PER_SECOND / 10).min(whole.1.0));
        let place = seconds(time);
        let message = format!("the sound is {peak:.1} dB too loud and distorts, most at {place} s");
        bench.add(Code::ClippedAudio, (time, until), &[], message);
    }
    if let (Some(target), Some(is)) = (target, sound.loudness_lufs)
        && (is - target).abs() > LOUDNESS_SPARE_LU
    {
        let message = format!("the loudness is {is:.1} LUFS and should be {target:.1}");
        bench.add(Code::LoudnessOffTarget, whole, &[], message);
    }
    let silence = quiet as f64 / blocks.max(1) as f64;
    Ok(Some(Mix { sound, silence }))
}

fn cut_words(bench: &mut Bench) {
    let cut = bench.project.cut_words(&|media| bench.said(media));
    for word in cut {
        let lost = seconds(word.lost);
        let message = format!(
            "a cut goes through the word {:?}: {lost} s are lost",
            word.text
        );
        bench.add(Code::CutWord, (word.start, word.end), &[word.clip], message);
    }
}

/// How loud a clip is at `at`, going by its whole file.
fn level(bench: &Bench, clip: &Clip, media: Id, at: Ticks) -> Option<f64> {
    let sound = bench.known.get(&media)?.sound.as_ref()?;
    let file = match clip.audio.loudness_normalize {
        true => NORMALIZE_LUFS,
        false => sound.loudness_lufs?,
    };
    let gain = clip.value_at(&PropertyPath::Volume, Ticks(at.0 - clip.start.0));
    Some(file + gain.unwrap_or(clip.audio.gain_db))
}

/// Clips and their files.
type Heard<'a> = Vec<(&'a Clip, Id)>;

/// The clips of the timeline that play music, and those in which somebody speaks.
fn music_and_speech<'a>(bench: &Bench<'a>) -> (Heard<'a>, Heard<'a>) {
    let (mut music, mut speech) = (Heard::new(), Heard::new());
    let timeline = &bench.project.timeline;
    let solo = timeline.audio.iter().any(|track| track.solo);
    for (track, kind) in timeline.tracks() {
        if track.muted || (kind == TrackKind::Audio && solo && !track.solo) {
            continue;
        }
        for clip in track.clips.iter().filter(|clip| !clip.audio.mute) {
            let ClipKind::Media { asset } = clip.kind else {
                continue;
            };
            let known = bench
                .known
                .get(&asset)
                .and_then(|known| known.sound.as_ref());
            let Some(sound) = known else { continue };
            let spoken: i64 = sound.speech.iter().map(|(from, to)| to.0 - from.0).sum();
            let share = spoken as f64 / sound.duration.0.max(1) as f64;
            // With the words known, song is no speech. Without them the detector takes a tune for
            // a voice now and then, so a file with a beat counts as music.
            let talks = bench.said(asset).is_some_and(|words| !words.is_empty());
            match sound.beats_per_minute.is_some() && (share < MOSTLY || kind == TrackKind::Audio) {
                true => music.push((clip, asset)),
                false if share > 0.0 || talks => speech.push((clip, asset)),
                false => {}
            }
        }
    }
    (music, speech)
}

/// The beats of the music where the timeline plays them, and the tempo of the longest piece.
fn beats(bench: &Bench) -> Option<(Vec<Ticks>, f64)> {
    let (music, _) = music_and_speech(bench);
    let mut all = Vec::new();
    let mut longest: Option<(Ticks, f64)> = None;
    for (clip, media) in music {
        let Some(sound) = bench
            .known
            .get(&media)
            .and_then(|known| known.sound.as_ref())
        else {
            continue;
        };
        let moment =
            |beat: &Ticks| clip.place_source(*beat, Ticks(beat.0 + TICKS_PER_SECOND / 1000));
        let mut placed: Vec<Ticks> = sound
            .beats
            .iter()
            .filter_map(moment)
            .map(|at| at.0)
            .collect();
        placed.sort();
        let mut apart: Vec<i64> = placed
            .windows(2)
            .map(|pair| pair[1].0 - pair[0].0)
            .collect();
        apart.sort_unstable();
        if let Some(middle) = apart.get(apart.len() / 2).filter(|apart| **apart > 0)
            && longest.is_none_or(|(length, _)| clip.duration > length)
        {
            longest = Some((
                clip.duration,
                (60 * TICKS_PER_SECOND) as f64 / *middle as f64,
            ));
        }
        all.append(&mut placed);
    }
    all.sort();
    longest.map(|(_, tempo)| (all, tempo))
}

fn music_over_speech(bench: &mut Bench) {
    let (music, speech) = music_and_speech(bench);
    let mut found = Vec::new();
    for (tune, media) in music {
        if tune.audio.duck.is_some() {
            continue;
        }
        let mut worst: Option<(f64, (Ticks, Ticks), Id)> = None;
        for (voice, file) in &speech {
            let sound = bench.known.get(file).and_then(|known| known.sound.as_ref());
            let parts = sound.iter().flat_map(|sound| &sound.speech);
            for (from, to) in parts.filter_map(|(from, to)| voice.place_source(*from, *to)) {
                let both = (from.max(tune.start), to.min(end(tune)));
                if both.1.0 - both.0.0 < TICKS_PER_SECOND / 2 {
                    continue;
                }
                let middle = Ticks(both.0.0 + (both.1.0 - both.0.0) / 2);
                let levels =
                    level(bench, voice, *file, middle).zip(level(bench, tune, media, middle));
                let Some((said, played)) = levels else {
                    continue;
                };
                let below = said - played;
                match &mut worst {
                    Some((known, span, _)) => {
                        *span = (span.0.min(both.0), span.1.max(both.1));
                        *known = known.min(below);
                    }
                    None => worst = Some((below, both, voice.id)),
                }
            }
        }
        if let Some((below, span, voice)) = worst.filter(|(below, _, _)| *below < BELOW_SPEECH_LU) {
            let message = match below >= 0.0 {
                true => format!("the music is only {below:.0} dB quieter than the voice"),
                false => format!("the music is {:.0} dB louder than the voice", -below),
            };
            found.push((span, [tune.id, voice], message));
        }
    }
    for (span, clips, message) in found {
        bench.add(Code::MusicOverSpeech, span, &clips, message);
    }
}

/// A cut this close to a beat is heard as being on it.
pub fn on_time() -> Ticks {
    from_seconds(0.08)
}
