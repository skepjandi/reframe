//! The sound of one clip, made in pieces when they are needed.
//!
//! A clip without effects is read two seconds at a time. A clip that is stretched or has effects is
//! made in one piece when it is short; a longer one in pieces of ten seconds that begin a little
//! early, so that filters are settled, and fade into each other. What an effect must know about the
//! whole clip (its loudness, its noise, where speech is) is measured once and kept.
//!
//! [`SoundCache`] holds the pieces within a fixed amount of memory. For playback it makes them on
//! its own threads, ahead of the playhead, and nobody waits: what is not ready is played without
//! effects, or as silence. An export waits for every piece.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use reframe_ai::audio::{
    HumConfig, HumFrequency, NoiseProfile, NoiseReductionConfig, VoiceEnhanceConfig, detect_mains,
    enhance_voice, estimate_noise_profile, reduce_noise, remove_hum,
};
use reframe_ai::vad::{VadConfig, detect_speech};
use reframe_audio::dsp::dynamics::{AutoDuckParams, DuckCurve};
use reframe_audio::loudness::{LoudnessMeter, gain_for_target};
use reframe_audio::mixer::SampleProvider;
use reframe_audio::stretch::{time_stretch, time_stretch_along};
use reframe_audio::vocals::{isolate_vocals, remove_vocals};
use reframe_audio::voice::{VoicePreset, apply_voice};
use reframe_audio::{AudioError, units::db_to_lin};
use reframe_core::audio::{Duck, VocalIsolation};
use reframe_core::project::Id;
use reframe_core::speed::TimeMap;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_media::AudioDecoder;

use crate::audio::{AudioPlan, MixOptions, NORMALIZE_CEILING_DBTP, NORMALIZE_LUFS};
use crate::error::{RenderError, Result};
use crate::source::media_failure;

/// How much sound the cache keeps.
const CACHE_BYTES: usize = if cfg!(any(target_os = "ios", target_os = "android")) {
    48 << 20
} else {
    96 << 20
};
const MAX_DECODERS: usize = 6;
/// Seconds in one piece of a clip without effects, and of a long one with them.
const PLAIN_PIECE: usize = 2;
const TREATED_PIECE: usize = 10;
/// A clip with effects up to this long is made in one piece.
const WHOLE_SECONDS: usize = 30;
/// How much earlier an effect starts than its piece, so that it is settled there.
const SETTLE_SECONDS: usize = 2;
/// Extra source around a stretched piece: more than one window of the stretcher.
const STRETCH_FRAMES: usize = 8192;
/// Speech is looked for in parts of this many seconds.
const SPEECH_SECONDS: usize = 120;
/// How much of a long clip is heard to learn its noise and hum.
const EXCERPTS: usize = 30;
const EXCERPT_SECONDS: usize = 2;
/// A piece that nobody asked for during this time is not made.
const STALE: Duration = Duration::from_secs(1);

/// Where a clip's sound comes from.
pub(crate) enum Origin {
    File {
        asset: Id,
        path: PathBuf,
    },
    /// A compound clip: the mix of its own timeline.
    Nested(AudioPlan),
}

/// What is done to a clip's sound, apart from what the mixer does (gain, pan, fades).
#[derive(Clone, Debug)]
pub(crate) struct Treatment {
    pub hum: bool,
    pub noise: bool,
    pub enhance: bool,
    pub vocals: VocalIsolation,
    pub voice: Option<VoicePreset>,
    pub normalize: bool,
    pub reverse: bool,
}

impl Treatment {
    /// Whether a sample depends on others than itself.
    fn needs_context(&self) -> bool {
        self.hum || self.noise || self.enhance || self.voice.is_some()
    }
}

/// How the clip's time runs over its source.
pub(crate) enum Timing {
    /// At its recorded speed, or as varispeed in the mixer.
    Straight,
    /// At a constant rate that keeps the pitch.
    Rate(f64),
    Curve {
        map: TimeMap,
        duration: Ticks,
    },
}

/// One clip's prepared sound.
pub(crate) struct ClipSound {
    /// Names everything the sound depends on.
    pub key: Arc<str>,
    pub origin: Arc<Origin>,
    pub options: MixOptions,
    /// The first source sample, and how many the clip uses.
    pub first: i64,
    pub raw_frames: usize,
    /// The prepared length.
    pub frames: usize,
    pub timing: Timing,
    pub treatment: Treatment,
    /// The same clip without effects, for when they are not ready.
    pub plain: Option<Arc<ClipSound>>,
}

/// Where somebody speaks, in frames of a prepared clip.
type Speech = Arc<Vec<Range<usize>>>;

/// What was measured in a whole clip.
#[derive(Clone, Default)]
struct Measured {
    tuning: Option<Arc<Tuning>>,
    gain: Option<f32>,
    speech: Option<Speech>,
}

/// What an effect learned from the clip.
struct Tuning {
    noise: Option<NoiseProfile>,
    /// `None` when there is no hum to remove.
    hum: Option<HumFrequency>,
}

impl ClipSound {
    /// Adds the clip without its effects, for as long as they are not ready. `place` names the
    /// clip apart from its effects. Stretching cannot be left out: the sound would run away.
    pub fn with_plain(mut self, place: &str) -> ClipSound {
        if self.treatment.needs_context() && !self.stretched() {
            let treatment = Treatment {
                hum: false,
                noise: false,
                enhance: false,
                voice: None,
                normalize: false,
                ..self.treatment.clone()
            };
            self.plain = Some(Arc::new(ClipSound {
                key: format!("{place}|{treatment:?}").into(),
                origin: Arc::clone(&self.origin),
                timing: Timing::Straight,
                treatment,
                plain: None,
                ..self
            }));
        }
        self
    }

    fn channels(&self) -> usize {
        usize::from(self.options.channels)
    }

    fn second(&self) -> usize {
        self.options.sample_rate as usize
    }

    fn stretched(&self) -> bool {
        !matches!(self.timing, Timing::Straight)
    }

    fn treated(&self) -> bool {
        self.stretched() || self.treatment.needs_context()
    }

    /// Frames in one piece.
    fn piece_frames(&self) -> usize {
        if !self.treated() {
            PLAIN_PIECE * self.second()
        } else if self.frames <= WHOLE_SECONDS * self.second() {
            self.frames.max(1)
        } else {
            TREATED_PIECE * self.second()
        }
    }

    fn pieces(&self) -> usize {
        self.frames.div_ceil(self.piece_frames())
    }

    /// How long a piece plays into the next one: 20 ms where each starts its effects anew.
    fn overlap(&self) -> usize {
        if self.treated() && self.pieces() > 1 {
            self.second() / 50
        } else {
            0
        }
    }

    /// Source frames `range`; silence beyond the clip.
    fn raw(&self, range: Range<usize>, decoders: &Decoders) -> Result<Audio> {
        let at =
            |frame: usize| Ticks::from_samples(self.options.sample_rate, self.first + frame as i64);
        let ticks = at(range.start)?..at(range.end)?;
        match &*self.origin {
            Origin::File { asset, path } => decoders
                .decode(path, ticks, self.options)
                .map_err(|e| media_failure(*asset, path, e)),
            Origin::Nested(plan) => plan.mix(ticks),
        }
    }

    /// Makes piece `index`, without the loudness gain.
    fn make(&self, index: usize, tuning: Option<&Tuning>, decoders: &Decoders) -> Result<Audio> {
        let from = index * self.piece_frames();
        let to = (from + self.piece_frames()).min(self.frames);
        if !self.treated() {
            return self.straight(from..to, decoders);
        }
        if self.pieces() == 1 {
            let raw = self.raw(0..self.raw_frames, decoders)?;
            let audio = self.effects(raw, tuning)?;
            let audio = if self.treatment.reverse {
                reversed(&audio)?
            } else {
                audio
            };
            let audio = match &self.timing {
                Timing::Straight => audio,
                Timing::Rate(rate) => time_stretch(&audio, *rate)?,
                Timing::Curve { .. } => {
                    time_stretch_along(&audio, self.frames, |out| self.source_at(out))?
                }
            };
            let audio = self.voiced(fit_length(audio, self.frames)?)?;
            return Ok(audio);
        }
        let to = (to + self.overlap()).min(self.frames);
        let settle = SETTLE_SECONDS * self.second();
        // The part of the result that is made, a little more than what is kept.
        let voiced = self.treatment.voice.is_some();
        let (before, after) = if voiced {
            (settle, STRETCH_FRAMES)
        } else if self.stretched() {
            (STRETCH_FRAMES, STRETCH_FRAMES)
        } else {
            (0, 0)
        };
        let out = from.saturating_sub(before)..(to + after).min(self.frames);
        // What it is made from, in the order it is played.
        let around = if self.stretched() {
            STRETCH_FRAMES as i64
        } else {
            0
        };
        let clamp = |frame: i64| frame.clamp(0, self.raw_frames as i64) as usize;
        let played = clamp(self.source_at(out.start as i64) - around)
            ..clamp(self.source_at(out.end as i64) + around);
        // And as it lies in the file.
        let wanted = if self.treatment.reverse {
            self.raw_frames - played.end..self.raw_frames - played.start
        } else {
            played.clone()
        };
        let lead = wanted.start.min(settle);
        let raw = self.raw(wanted.start - lead..wanted.end, decoders)?;
        let audio = self.effects(raw, tuning)?;
        let audio = cut(&audio, lead..lead + wanted.len())?;
        let audio = if self.treatment.reverse {
            reversed(&audio)?
        } else {
            audio
        };
        let audio = if self.stretched() {
            time_stretch_along(&audio, out.len(), |frame| {
                self.source_at(out.start as i64 + frame) - played.start as i64
            })?
        } else {
            fit_length(audio, out.len())?
        };
        let audio = self.voiced(audio)?;
        cut(&audio, from - out.start..to - out.start)
    }

    /// Frames `range` of a clip whose samples stay as they are.
    fn straight(&self, range: Range<usize>, decoders: &Decoders) -> Result<Audio> {
        let clip = |frame: usize| frame.min(self.raw_frames);
        let played = clip(range.start)..clip(range.end);
        let audio = if self.treatment.reverse {
            let raw = self.raw_frames - played.end..self.raw_frames - played.start;
            reversed(&self.raw(raw, decoders)?)?
        } else {
            self.raw(played, decoders)?
        };
        fit_length(self.vocals(audio)?, range.len())
    }

    /// The source frame that is played at output frame `out`.
    fn source_at(&self, out: i64) -> i64 {
        match &self.timing {
            Timing::Straight => out,
            Timing::Rate(rate) => (out as f64 * rate).round() as i64,
            Timing::Curve { map, duration } => {
                let rate = self.options.sample_rate;
                // Before the start the curve's first rate is as good as any.
                let at = i128::from(out.max(0)) * i128::from(TICKS_PER_SECOND) / i128::from(rate);
                let at = Ticks((at as i64).min(duration.0));
                let samples = |t: Ticks| t.to_samples_floor(rate).unwrap_or(0);
                map.consumed(at).map_or(0, samples) + out.min(0)
            }
        }
    }

    fn vocals(&self, audio: Audio) -> Result<Audio> {
        Ok(match self.treatment.vocals {
            VocalIsolation::Off => audio,
            VocalIsolation::Isolate => isolate_vocals(&audio)?,
            VocalIsolation::Remove => remove_vocals(&audio)?,
        })
    }

    fn effects(&self, mut audio: Audio, tuning: Option<&Tuning>) -> Result<Audio> {
        let hum = tuning.map_or(Some(HumFrequency::Auto), |t| t.hum);
        if let Some(frequency) = hum.filter(|_| self.treatment.hum) {
            let config = HumConfig {
                frequency,
                ..HumConfig::default()
            };
            audio = remove_hum(&audio, &config)?;
        }
        if self.treatment.noise {
            let profile = tuning.and_then(|t| t.noise.as_ref());
            audio = reduce_noise(&audio, profile, &NoiseReductionConfig::default())?;
        }
        if self.treatment.enhance {
            audio = enhance_voice(&audio, &VoiceEnhanceConfig::default())?;
        }
        self.vocals(audio)
    }

    fn voiced(&self, audio: Audio) -> Result<Audio> {
        match self.treatment.voice {
            Some(preset) => Ok(apply_voice(&audio, preset)?),
            None => Ok(audio),
        }
    }

    /// Whether its pieces need a [`Tuning`]: a single piece learns from itself.
    fn needs_tuning(&self) -> bool {
        self.pieces() > 1 && (self.treatment.hum || self.treatment.noise)
    }

    /// Learns noise and hum from parts all over the clip.
    fn tune(&self, decoders: &Decoders) -> Result<Tuning> {
        let part = EXCERPT_SECONDS * self.second();
        let step = self.raw_frames / EXCERPTS;
        let mut heard = Vec::new();
        for index in 0..EXCERPTS {
            let from = index * step;
            let to = (from + part.min(step)).min(self.raw_frames);
            heard.extend_from_slice(self.raw(from..to, decoders)?.samples());
        }
        let options = self.options;
        let heard = Audio::from_interleaved(options.sample_rate, options.channels, heard)?;
        let noise = self
            .treatment
            .noise
            .then(|| estimate_noise_profile(&heard, None, &NoiseReductionConfig::default()));
        let hum = if self.treatment.hum {
            detect_mains(&heard, reframe_ai::audio::MAINS_MIN_PROMINENCE_DB)?
        } else {
            None
        };
        Ok(Tuning {
            noise: noise.transpose()?,
            hum: hum.map(|found| HumFrequency::Mains(found.mains)),
        })
    }
}

/// Pads with silence or cuts so the buffer has exactly `frames` sample frames.
fn fit_length(audio: Audio, frames: usize) -> Result<Audio> {
    if audio.frames() == frames {
        return Ok(audio);
    }
    let (rate, channels) = (audio.sample_rate(), audio.channels());
    let mut samples = audio.into_samples();
    samples.resize(frames * usize::from(channels), 0.0);
    Ok(Audio::from_interleaved(rate, channels, samples)?)
}

fn cut(audio: &Audio, range: Range<usize>) -> Result<Audio> {
    let channels = usize::from(audio.channels());
    let end = audio.frames();
    let part = range.start.min(end) * channels..range.end.min(end) * channels;
    let samples = audio.samples()[part].to_vec();
    let part = Audio::from_interleaved(audio.sample_rate(), audio.channels(), samples)?;
    fit_length(part, range.len())
}

fn reversed(audio: &Audio) -> Result<Audio> {
    let channels = usize::from(audio.channels());
    let mut samples = Vec::with_capacity(audio.samples().len());
    for frame in audio.samples().chunks_exact(channels).rev() {
        samples.extend_from_slice(frame);
    }
    Ok(Audio::from_interleaved(
        audio.sample_rate(),
        audio.channels(),
        samples,
    )?)
}

/// A few open files, so that reading on is cheap.
#[derive(Default)]
struct Decoders(Mutex<Vec<(PathBuf, AudioDecoder)>>);

impl Decoders {
    fn decode(
        &self,
        path: &PathBuf,
        range: Range<Ticks>,
        options: MixOptions,
    ) -> std::result::Result<Audio, reframe_media::MediaError> {
        let idle = {
            let mut open = lock(&self.0);
            let reads_on = |d: &AudioDecoder| d.reads_on(range.start, options.sample_rate);
            let best = open.iter().position(|(p, d)| p == path && reads_on(d));
            let best = best.or_else(|| open.iter().position(|(p, _)| p == path));
            best.map(|index| open.remove(index).1)
        };
        let mut decoder = match idle {
            Some(decoder) => decoder,
            None => AudioDecoder::open(path)?,
        };
        let audio = decoder.decode(range, options.sample_rate, options.channels)?;
        let mut open = lock(&self.0);
        open.push((path.clone(), decoder));
        if open.len() > MAX_DECODERS {
            open.remove(0);
        }
        Ok(audio)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The threads of a live cache.
const WORKERS: [&str; 2] = ["reframe-sound", "reframe-loudness"];

fn is_worker(thread: &str) -> bool {
    WORKERS.contains(&thread)
}

/// Something for a worker to do.
#[derive(Clone)]
enum Work {
    Piece(Arc<ClipSound>, usize),
    Gain(Arc<ClipSound>),
    Speech(Arc<ClipSound>),
}

type WorkName = (Arc<str>, u8, usize);

impl Work {
    fn name(&self) -> WorkName {
        match self {
            Work::Piece(sound, index) => (Arc::clone(&sound.key), 0, *index),
            Work::Gain(sound) => (Arc::clone(&sound.key), 1, 0),
            Work::Speech(sound) => (Arc::clone(&sound.key), 2, 0),
        }
    }
}

struct Asked {
    work: Work,
    /// How many frames from now it is needed.
    due: i64,
    at: Instant,
}

struct Kept {
    audio: Arc<Audio>,
    used: u64,
}

#[derive(Default)]
struct State {
    pieces: HashMap<(Arc<str>, usize), Kept>,
    bytes: usize,
    clock: u64,
    measured: HashMap<Arc<str>, Measured>,
    asked: Vec<Asked>,
    /// Being made right now.
    busy: Vec<WorkName>,
    failed: Vec<WorkName>,
    error: Option<RenderError>,
    /// When something was last played without its effects.
    untreated: Option<Instant>,
    stop: bool,
}

struct Shared {
    /// Whether there are workers, so that a reader need not wait.
    live: bool,
    state: Mutex<State>,
    wake: Condvar,
    decoders: Decoders,
}

/// The pieces of sound a mix uses. Clones share them.
#[derive(Clone)]
pub struct SoundCache {
    shared: Arc<Shared>,
    /// Ends the workers with the last clone.
    _workers: Option<Arc<Workers>>,
}

/// Tells the threads to end. Nobody waits for them: one may be in the middle of a long piece.
struct Workers(Arc<Shared>);

impl Drop for Workers {
    fn drop(&mut self) {
        lock(&self.0.state).stop = true;
        self.0.wake.notify_all();
    }
}

impl SoundCache {
    /// For an export: a piece is made by whoever needs it.
    pub(crate) fn waiting() -> SoundCache {
        SoundCache {
            shared: Shared::new(false),
            _workers: None,
        }
    }

    /// For playback: pieces are made ahead on two threads, and reading never waits.
    pub fn live() -> SoundCache {
        let shared = Shared::new(true);
        // One makes pieces in the order they play; the other measures whole clips.
        for (name, pieces) in [(WORKERS[0], true), (WORKERS[1], false)] {
            let worker = Arc::clone(&shared);
            // Without the thread playback is silent, which its error says.
            let run = move || worker.work(pieces);
            if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(run) {
                lock(&shared.state).error = Some(RenderError::Thread(error));
            }
        }
        SoundCache {
            _workers: Some(Arc::new(Workers(Arc::clone(&shared)))),
            shared,
        }
    }

    /// Whether something that is heard is still being prepared.
    pub fn is_preparing(&self) -> bool {
        let state = lock(&self.shared.state);
        state.asked.iter().any(|asked| asked.at.elapsed() < STALE)
            || state.busy.iter().any(|name| name.1 != 0)
    }

    /// Whether what plays now lacks an effect, a loudness or a ducking that is being worked out.
    pub fn has_untreated(&self) -> bool {
        lock(&self.shared.state)
            .untreated
            .is_some_and(|at| at.elapsed() < STALE / 2)
    }

    /// The first failure since the last call.
    pub fn take_error(&self) -> Option<RenderError> {
        lock(&self.shared.state).error.take()
    }
}

impl Shared {
    fn new(live: bool) -> Arc<Shared> {
        Arc::new(Shared {
            live,
            state: Mutex::default(),
            wake: Condvar::new(),
            decoders: Decoders::default(),
        })
    }

    fn work(&self, pieces: bool) {
        loop {
            let work = {
                let mut state = lock(&self.state);
                loop {
                    if state.stop {
                        return;
                    }
                    if let Some(work) = state.next(pieces) {
                        break work;
                    }
                    let waited = self.wake.wait_timeout(state, STALE);
                    state = waited.unwrap_or_else(PoisonError::into_inner).0;
                }
            };
            self.run(&work);
        }
    }

    /// Does `work` and keeps the result; a failure is remembered and not tried again.
    fn run(&self, work: &Work) {
        let result = match work {
            Work::Piece(sound, index) => self.make(sound, *index).map(drop),
            Work::Gain(sound) => self.gain(sound).map(drop),
            Work::Speech(sound) => self.speech(sound).map(drop),
        };
        let name = work.name();
        let mut state = lock(&self.state);
        state.busy.retain(|busy| *busy != name);
        if let Err(error) = result {
            state.failed.push(name);
            state.error.get_or_insert(error);
        }
    }

    fn untreated(&self) {
        lock(&self.state).untreated = Some(Instant::now());
    }

    fn kept(&self, sound: &ClipSound, index: usize) -> Option<Arc<Audio>> {
        lock(&self.state).piece(&sound.key, index)
    }

    /// Makes a piece and keeps it.
    fn make(&self, sound: &ClipSound, index: usize) -> Result<Arc<Audio>> {
        if let Some(audio) = self.kept(sound, index) {
            return Ok(audio);
        }
        let tuning = match sound.needs_tuning() {
            true => Some(self.tuning(sound)?),
            false => None,
        };
        // Playback must not read files or run effects on the window's thread, or on the pump's.
        debug_assert!(!self.live || std::thread::current().name().is_some_and(is_worker));
        let audio = Arc::new(sound.make(index, tuning.as_deref(), &self.decoders)?);
        lock(&self.state).keep(&sound.key, index, &audio);
        Ok(audio)
    }

    fn measured(&self, sound: &ClipSound) -> Measured {
        let state = lock(&self.state);
        state.measured.get(&sound.key).cloned().unwrap_or_default()
    }

    fn note(&self, sound: &ClipSound, change: impl FnOnce(&mut Measured)) {
        let mut state = lock(&self.state);
        change(state.measured.entry(Arc::clone(&sound.key)).or_default());
    }

    fn tuning(&self, sound: &ClipSound) -> Result<Arc<Tuning>> {
        if let Some(known) = self.measured(sound).tuning {
            return Ok(known);
        }
        let tuning = Arc::new(sound.tune(&self.decoders)?);
        self.note(sound, |m| m.tuning = Some(Arc::clone(&tuning)));
        Ok(tuning)
    }

    /// The clip's pieces in order, without keeping them: they would push out what plays.
    fn walk(&self, sound: &ClipSound, mut each: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
        let channels = sound.channels();
        let overlap = sound.overlap() * channels;
        let mut tail: Vec<f32> = Vec::new();
        let tuning = match sound.needs_tuning() {
            true => Some(self.tuning(sound)?),
            false => None,
        };
        for index in 0..sound.pieces() {
            let audio = match self.kept(sound, index) {
                Some(audio) => audio,
                None => Arc::new(sound.make(index, tuning.as_deref(), &self.decoders)?),
            };
            let mut samples = audio.samples().to_vec();
            fade_in(&tail, &mut samples, overlap / channels.max(1), channels);
            let own = (sound.piece_frames() * channels).min(samples.len());
            tail = samples.split_off(own);
            each(&samples)?;
        }
        Ok(())
    }

    /// The gain that brings the clip to the target loudness; 1 for a silent clip.
    fn gain(&self, sound: &ClipSound) -> Result<f32> {
        if !sound.treatment.normalize {
            return Ok(1.0);
        }
        if let Some(known) = self.measured(sound).gain {
            return Ok(known);
        }
        let mut meter = LoudnessMeter::new(sound.options.sample_rate, sound.options.channels)?;
        self.walk(sound, |samples| Ok(meter.push(samples)?))?;
        let report = meter.report();
        let gain = match gain_for_target(&report, NORMALIZE_LUFS, Some(NORMALIZE_CEILING_DBTP)) {
            Ok((db, _)) => 10f64.powf(db / 20.0) as f32,
            Err(AudioError::Silent) => 1.0,
            Err(error) => return Err(error.into()),
        };
        self.note(sound, |m| m.gain = Some(gain));
        Ok(gain)
    }

    /// Where somebody speaks, in frames of the prepared clip.
    fn speech(&self, sound: &ClipSound) -> Result<Speech> {
        if let Some(known) = self.measured(sound).speech {
            return Ok(known);
        }
        let gain = self.gain(sound)?;
        let (rate, channels) = (sound.options.sample_rate, sound.channels());
        let part = SPEECH_SECONDS * sound.second() * channels;
        let (mut heard, mut before) = (Vec::new(), 0);
        let mut found: Vec<Range<usize>> = Vec::new();
        let mut listen = |heard: &mut Vec<f32>, from: usize| -> Result<()> {
            let audio =
                Audio::from_interleaved(rate, sound.options.channels, std::mem::take(heard))?;
            if audio.frames() == 0 {
                return Ok(());
            }
            for speech in detect_speech(&audio, &VadConfig::default())? {
                let frame = |t: Ticks| t.to_samples_floor(rate).map(|f| from + f.max(0) as usize);
                found.push(frame(speech.range.start)?..frame(speech.range.end)?);
            }
            Ok(())
        };
        self.walk(sound, |samples| {
            heard.extend(samples.iter().map(|s| s * gain));
            if heard.len() >= part {
                let frames = heard.len() / channels;
                listen(&mut heard, before)?;
                before += frames;
            }
            Ok(())
        })?;
        listen(&mut heard, before)?;
        let found = Arc::new(found);
        self.note(sound, |m| m.speech = Some(Arc::clone(&found)));
        Ok(found)
    }

    /// Asks the workers for something, `due` frames from now.
    fn ask(&self, work: Work, due: i64) {
        let name = work.name();
        let mut state = lock(&self.state);
        if state.busy.contains(&name) || state.failed.contains(&name) {
            return;
        }
        let at = Instant::now();
        match state
            .asked
            .iter_mut()
            .find(|asked| asked.work.name() == name)
        {
            Some(asked) => (asked.due, asked.at) = (due, at),
            None => {
                state.asked.push(Asked { work, due, at });
                drop(state);
                self.wake.notify_all();
            }
        }
    }
}

impl State {
    fn next(&mut self, pieces: bool) -> Option<Work> {
        self.asked.retain(|asked| asked.at.elapsed() < STALE);
        let mine = |asked: &Asked| matches!(asked.work, Work::Piece(..)) == pieces;
        let first = self
            .asked
            .iter()
            .enumerate()
            .filter(|(_, asked)| mine(asked));
        let (index, _) = first.min_by_key(|(_, asked)| asked.due)?;
        let work = self.asked.swap_remove(index).work;
        self.busy.push(work.name());
        Some(work)
    }

    fn piece(&mut self, key: &Arc<str>, index: usize) -> Option<Arc<Audio>> {
        self.clock += 1;
        let kept = self.pieces.get_mut(&(Arc::clone(key), index))?;
        kept.used = self.clock;
        Some(Arc::clone(&kept.audio))
    }

    /// Keeps a piece and lets go of the ones not used for longest.
    fn keep(&mut self, key: &Arc<str>, index: usize, audio: &Arc<Audio>) {
        self.clock += 1;
        let size = |audio: &Audio| size_of_val(audio.samples());
        self.bytes += size(audio);
        let kept = Kept {
            audio: Arc::clone(audio),
            used: self.clock,
        };
        if let Some(old) = self.pieces.insert((Arc::clone(key), index), kept) {
            self.bytes -= size(&old.audio);
        }
        while self.bytes > CACHE_BYTES && self.pieces.len() > 2 {
            let oldest = self.pieces.iter().min_by_key(|(_, kept)| kept.used);
            let Some(name) = oldest.map(|(name, _)| name.clone()) else {
                return;
            };
            if let Some(old) = self.pieces.remove(&name) {
                self.bytes -= size(&old.audio);
            }
        }
    }
}

/// Blends the start of `samples` with the end of the piece before it.
fn fade_in(tail: &[f32], samples: &mut [f32], frames: usize, channels: usize) {
    let pairs = samples
        .chunks_exact_mut(channels)
        .zip(tail.chunks_exact(channels));
    for (at, (new, old)) in pairs.enumerate() {
        let weight = (at as f32 + 0.5) / frames as f32;
        for (new, old) in new.iter_mut().zip(old) {
            *new = old + (*new - old) * weight;
        }
    }
}

/// Music that steps back while others speak.
pub(crate) struct Ducking {
    pub duck: Duck,
    /// The clip's place on its timeline, and how fast the mixer plays it.
    pub start: Ticks,
    pub duration: Ticks,
    pub speed: f32,
    /// The other clips, and where and how fast they play.
    pub others: Vec<(Arc<ClipSound>, Ticks, f32)>,
    pub curve: OnceLock<Option<DuckCurve>>,
}

/// A clip in the mix: its sound from the cache, its loudness gain and its ducking.
pub(crate) struct ClipSource {
    pub sound: Arc<ClipSound>,
    pub cache: SoundCache,
    pub ducking: Option<Ducking>,
}

impl ClipSource {
    fn shared(&self) -> &Shared {
        &self.cache.shared
    }

    fn piece(&self, sound: &Arc<ClipSound>, index: usize) -> Option<Arc<Audio>> {
        let shared = self.shared();
        if shared.live {
            return shared.kept(sound, index);
        }
        match shared.make(sound, index) {
            Ok(audio) => Some(audio),
            Err(error) => {
                lock(&shared.state).error.get_or_insert(error);
                None
            }
        }
    }

    /// Copies prepared frames from `start` on; false when some were not there.
    fn copy(&self, sound: &Arc<ClipSound>, start: usize, out: &mut [f32]) -> bool {
        let channels = sound.channels();
        let (size, overlap) = (sound.piece_frames(), sound.overlap());
        let end = (start + out.len() / channels).min(sound.frames);
        let mut at = start;
        let mut whole = true;
        while at < end {
            let index = at / size;
            let from = at - index * size;
            let to = size.min(end - index * size);
            let part = &mut out[(at - start) * channels..(at - start + to - from) * channels];
            match self.piece(sound, index) {
                Some(audio) => {
                    part.copy_from_slice(&audio.samples()[from * channels..to * channels]);
                    if index > 0
                        && from < overlap
                        && let Some(before) = self.piece(sound, index - 1)
                    {
                        let tail = &before.samples()[size * channels..];
                        let tail = &tail[(from * channels).min(tail.len())..];
                        let frames = part.chunks_exact_mut(channels);
                        for (n, (new, old)) in frames.zip(tail.chunks_exact(channels)).enumerate() {
                            let weight = ((from + n) as f32 + 0.5) / overlap as f32;
                            for (new, old) in new.iter_mut().zip(old) {
                                *new = old + (*new - old) * weight;
                            }
                        }
                    }
                }
                None => whole = false,
            }
            at += to - from;
        }
        whole
    }

    /// The loudness gain; 1 until it is known.
    fn gain(&self) -> f32 {
        let shared = self.shared();
        if !self.sound.treatment.normalize {
            return 1.0;
        }
        if shared.live {
            let known = shared.measured(&self.sound).gain;
            if known.is_none() {
                shared.untreated();
            }
            return known.unwrap_or(1.0);
        }
        shared.gain(&self.sound).unwrap_or_else(|error| {
            lock(&shared.state).error.get_or_insert(error);
            1.0
        })
    }

    /// How the clip steps back; `None` until the speech of every other clip is known.
    fn curve(&self) -> Option<&DuckCurve> {
        let ducking = self.ducking.as_ref()?;
        if let Some(known) = ducking.curve.get() {
            return known.as_ref();
        }
        let shared = self.shared();
        let mut speech = Vec::new();
        for (sound, start, speed) in &ducking.others {
            let found = if shared.live {
                match shared.measured(sound).speech {
                    Some(found) => found,
                    None => {
                        shared.untreated();
                        return None;
                    }
                }
            } else {
                match shared.speech(sound) {
                    Ok(found) => found,
                    Err(error) => {
                        lock(&shared.state).error.get_or_insert(error);
                        return None;
                    }
                }
            };
            speech.push((found, *start, *speed));
        }
        let curve = ducking.curve_from(&speech, self.sound.options.sample_rate, self.sound.frames);
        ducking.curve.get_or_init(|| curve).as_ref()
    }

    fn has(&self, sound: &Arc<ClipSound>, frames: Range<usize>, due: i64) -> bool {
        let size = sound.piece_frames();
        let mut ready = true;
        for index in frames.start / size..frames.end.div_ceil(size).min(sound.pieces()) {
            if self.shared().kept(sound, index).is_none() {
                ready = false;
                let ahead = (index * size).saturating_sub(frames.start) as i64;
                let work = Work::Piece(Arc::clone(sound), index);
                self.shared().ask(work, due + ahead);
            }
        }
        ready
    }
}

impl Ducking {
    fn curve_from(
        &self,
        speech: &[(Speech, Ticks, f32)],
        rate: u32,
        frames: usize,
    ) -> Option<DuckCurve> {
        // From one clip's frames to timeline time, and from there to this clip's frames.
        let time = |frame: usize, start: Ticks, speed: f32| {
            let ticks = frame as f64 * TICKS_PER_SECOND as f64 / f64::from(rate);
            start
                .0
                .saturating_add((ticks / f64::from(speed)).round() as i64)
        };
        let end = self.start.0.saturating_add(self.duration.0);
        let mine =
            |at: i64| offset_frames(Ticks(at.saturating_sub(self.start.0)), self.speed, rate);
        let mut ranges = Vec::new();
        for (spans, start, speed) in speech {
            for span in spans.iter() {
                let from = time(span.start, *start, *speed).max(self.start.0);
                let to = time(span.end, *start, *speed).min(end);
                if from < to {
                    ranges.push(mine(from)..mine(to));
                }
            }
        }
        if ranges.is_empty() {
            return None;
        }
        let params = AutoDuckParams {
            floor: db_to_lin(-(self.duck.amount_db as f32)),
            attack_frames: offset_frames(self.duck.attack, self.speed, rate),
            release_frames: offset_frames(self.duck.release, self.speed, rate),
        };
        DuckCurve::new(&ranges, frames, params).ok()
    }
}

/// A time on the timeline as frames of a clip that the mixer plays at `speed`.
fn offset_frames(offset: Ticks, speed: f32, rate: u32) -> usize {
    if (speed - 1.0).abs() < f32::EPSILON {
        return offset.to_samples_floor(rate).unwrap_or(0).max(0) as usize;
    }
    let seconds = offset.0 as f64 / TICKS_PER_SECOND as f64;
    (seconds * f64::from(speed) * f64::from(rate))
        .round()
        .max(0.0) as usize
}

impl SampleProvider for ClipSource {
    fn sample_rate(&self) -> u32 {
        self.sound.options.sample_rate
    }

    fn channels(&self) -> u16 {
        self.sound.options.channels
    }

    fn frames(&self) -> u64 {
        self.sound.frames as u64
    }

    fn read(&self, start: i64, out: &mut [f32]) {
        out.fill(0.0);
        let channels = self.sound.channels();
        let skip = usize::try_from(-start).unwrap_or(0) * channels;
        let Some(out) = out.get_mut(skip..) else {
            return;
        };
        let start = start.max(0) as usize;
        if start >= self.sound.frames {
            return;
        }
        if !self.copy(&self.sound, start, out)
            && let Some(plain) = &self.sound.plain
        {
            self.shared().untreated();
            out.fill(0.0);
            self.copy(plain, start, out);
        }
        let gain = self.gain();
        match self.curve() {
            Some(curve) => {
                for (at, frame) in out.chunks_exact_mut(channels).enumerate() {
                    let gain = gain * curve.gain(start + at);
                    frame.iter_mut().for_each(|sample| *sample *= gain);
                }
            }
            None if gain != 1.0 => out.iter_mut().for_each(|sample| *sample *= gain),
            None => {}
        }
    }

    fn prepare(&self, start: i64, frames: usize, due: i64) -> bool {
        if !self.shared().live {
            return true;
        }
        let from = start.max(0) as usize;
        let to = (start + frames as i64).clamp(0, self.sound.frames as i64) as usize;
        if from >= to {
            return true;
        }
        if self.sound.treatment.normalize && self.shared().measured(&self.sound).gain.is_none() {
            self.shared().ask(Work::Gain(Arc::clone(&self.sound)), due);
        }
        if let Some(ducking) = &self.ducking
            && ducking.curve.get().is_none()
        {
            for (sound, ..) in &ducking.others {
                if self.shared().measured(sound).speech.is_none() {
                    self.shared().ask(Work::Speech(Arc::clone(sound)), due);
                }
            }
        }
        let ready = self.has(&self.sound, from..to, due);
        let plain = self.sound.plain.as_ref();
        ready || plain.is_some_and(|plain| self.has(plain, from..to, due))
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
}
