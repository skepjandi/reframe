//! What is said in a media file, with the time of every word. This belongs to the file; captions are
//! made from it in a second step.

use std::path::{Path, PathBuf};

use reframe_core::caption::{Cue, Word};
use reframe_core::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_media::{AudioDecoder, CancelToken, MediaError};
use reframe_neural::error::NeuralError;
use reframe_neural::models::{ModelStatus, ModelStore};
use reframe_neural::resample::{MODEL_RATE, to_mono_16k};
use reframe_neural::transcribe::{
    GateConfig, TranscribeOptions, Transcriber, offset_segments, plan_windows, to_captions,
};
use reframe_neural::vad::{VoiceActivity, spans_from_probabilities};
use reframe_neural::whisper::{SileroVad, WhisperTranscriber};
use serde::{Deserialize, Serialize};

use super::store::{Kept, Store};
use crate::error::{AppError, Result};
use crate::models::{BETTER_TRANSCRIBE_MODEL, TRANSCRIBE_MODEL, VAD_MODEL, model_missing};

/// Decoded at once, and stored when it is written down. A sentence at the end waits for the next.
pub(super) const BLOCK: i64 = 10 * 60 * TICKS_PER_SECOND;
/// Shorter than this, speech says too little about its language.
const LANGUAGE_SAMPLES: usize = 3 * MODEL_RATE as usize;
const MAX_LINES: usize = 100_000;

/// Writes down speech. The installed models do it; tests bring their own.
pub trait SpeechEngine: Send + Sync {
    /// Names the model: another one makes another transcript.
    fn model(&self) -> String;
    /// Why it cannot work, such as a model that is not installed.
    fn missing(&self) -> Option<AppError>;
    fn open(&self) -> Result<Listener>;
}

pub struct Listener {
    pub transcriber: Box<dyn Transcriber>,
    pub voice: Box<dyn VoiceActivity>,
}

/// The models in the user's folder.
pub(crate) struct InstalledModels(pub Option<PathBuf>);

impl InstalledModels {
    fn folder(&self) -> Result<&Path> {
        let folder = self.0.as_deref();
        folder.ok_or_else(|| AppError::state("set the app's config directory first"))
    }

    fn transcriber(&self) -> &'static str {
        let store = self
            .0
            .as_deref()
            .and_then(|folder| ModelStore::open(folder).ok());
        let better = store.and_then(|store| store.status(BETTER_TRANSCRIBE_MODEL).ok());
        match better {
            Some(ModelStatus::Installed) => BETTER_TRANSCRIBE_MODEL,
            _ => TRANSCRIBE_MODEL,
        }
    }
}

fn failed(error: NeuralError) -> AppError {
    AppError::Failed(error.to_string())
}

impl SpeechEngine for InstalledModels {
    fn model(&self) -> String {
        self.transcriber().to_owned()
    }

    fn missing(&self) -> Option<AppError> {
        let folder = match self.folder() {
            Ok(folder) => folder,
            Err(error) => return Some(error),
        };
        let store = match ModelStore::open(folder) {
            Ok(store) => store,
            Err(error) => return Some(failed(error)),
        };
        let needed = [self.transcriber(), VAD_MODEL].into_iter();
        let mut lacking =
            needed.filter(|id| !matches!(store.status(id), Ok(ModelStatus::Installed)));
        lacking.next().map(|id| model_missing(id, folder))
    }

    fn open(&self) -> Result<Listener> {
        let store = ModelStore::open(self.folder()?).map_err(failed)?;
        let path = |id| store.path(id).map_err(failed);
        Ok(Listener {
            transcriber: Box::new(
                WhisperTranscriber::load(path(self.transcriber())?).map_err(failed)?,
            ),
            voice: Box::new(SileroVad::load(path(VAD_MODEL)?).map_err(failed)?),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    /// ISO 639-1, as it was asked for or found out. `None` when nothing is said.
    pub language: Option<String>,
    /// In the time of the file.
    pub lines: Vec<Cue>,
    /// Everything before this was listened to.
    pub until: Ticks,
    pub complete: bool,
}

impl Kept for Transcript {
    const NAME: &'static str = "speech-1";

    fn is_sane(&self) -> bool {
        self.lines.len() <= MAX_LINES
            && self.lines.is_sorted_by_key(|line| line.start)
            && self.lines.iter().all(|line| {
                line.validate().is_ok() && line.style.is_none() && line.end <= self.until
            })
    }
}

impl Transcript {
    /// Every word with its time. A line without word times counts as one word.
    pub fn words(&self) -> Vec<Word> {
        let words = self.lines.iter().flat_map(|line| {
            let whole = line.words.is_empty().then(|| Word {
                start: line.start,
                end: line.end,
                text: line.text.clone(),
            });
            line.words.iter().cloned().chain(whole)
        });
        words.collect()
    }
}

fn sample_at(time: Ticks, length: usize) -> usize {
    let sample = i128::from(time.0) * i128::from(MODEL_RATE) / i128::from(TICKS_PER_SECOND);
    usize::try_from(sample.max(0)).map_or(length, |sample| sample.min(length))
}

/// What is to be written down.
pub(super) struct Writing<'a> {
    pub file: &'a Path,
    pub duration: Ticks,
    pub engine: &'a dyn SpeechEngine,
    pub language: Option<&'a str>,
    pub store: &'a Store,
    /// Ticks that are decoded at once.
    pub block: i64,
}

/// Writes down all of a file, going on where an earlier run stopped.
pub(super) fn write_down(
    writing: &Writing,
    cancel: &CancelToken,
    progress: &dyn Fn(i64, i64),
) -> Result<Transcript> {
    let Writing {
        file,
        duration,
        engine,
        language,
        store,
        block,
    } = *writing;
    let variant = format!("-{}", engine.model());
    let known = store.load::<Transcript>(&variant);
    // Another language than the one asked for: what is there is of no use.
    let mut known = known
        .filter(|known| language.is_none() || known.language.as_deref() == language)
        .unwrap_or_default();
    if known.complete {
        return Ok(known);
    }
    known.language = known.language.or_else(|| language.map(str::to_owned));
    let listener = engine.open()?;
    let mut decoder = AudioDecoder::open(file)?;
    let gate = GateConfig::default();
    while known.until < duration {
        let from = known.until;
        let to = Ticks((from.0 + block).min(duration.0));
        let sound = decoder.decode(from..to, MODEL_RATE, 1)?;
        let mono = to_mono_16k(&sound).map_err(failed)?;
        let length = Ticks(to.0 - from.0);
        let heard = listener.voice.speech_probabilities(&mono).map_err(failed)?;
        let spans = spans_from_probabilities(&heard, mono.len(), &gate.vad).map_err(failed)?;
        let mut windows = plan_windows(&spans, length, &gate);
        let mut next = to;
        // Somebody may be in the middle of a sentence where the block ends.
        if to < duration
            && let Some((start, end)) = windows.last().copied()
            && end.0 >= length.0 - TICKS_PER_SECOND
            && start > Ticks::ZERO
        {
            windows.pop();
            next = Ticks(from.0 + start.0);
        }
        let part = |(start, end): (Ticks, Ticks)| {
            let start = sample_at(start, mono.len());
            &mono[start..sample_at(end, mono.len()).max(start)]
        };
        if known.language.is_none() {
            let enough = |window: &&(Ticks, Ticks)| part(**window).len() >= LANGUAGE_SAMPLES;
            let longest = || windows.iter().max_by_key(|window| part(**window).len());
            if let Some(window) = windows.iter().find(enough).or_else(longest) {
                let found = listener.transcriber.detect_language(part(*window));
                known.language = Some(found.map_err(failed)?);
            }
        }
        let options = TranscribeOptions {
            language: known.language.clone(),
            ..TranscribeOptions::default()
        };
        let mut said = Vec::new();
        for window in windows {
            if cancel.is_cancelled() {
                return Err(MediaError::Cancelled.into());
            }
            let sound = part(window);
            if sound.is_empty() {
                continue;
            }
            let found = listener.transcriber.transcribe(sound, &options);
            let mut found = found.map_err(failed)?;
            offset_segments(&mut found, Ticks(from.0 + window.0.0));
            said.append(&mut found);
            progress(from.0 + window.1.0, duration.0);
        }
        let lines = to_captions(&said, known.language.as_deref(), None);
        known.lines.extend(lines.into_iter().filter_map(|mut line| {
            // The model may hear a word end after the sound does.
            line.end = line.end.min(next);
            for word in &mut line.words {
                (word.start, word.end) = (word.start.min(line.end), word.end.min(line.end));
            }
            line.validate().is_ok().then_some(line)
        }));
        known.lines.sort_by_key(|line| line.start);
        known.until = next;
        known.complete = next >= duration;
        store.save(&variant, &known);
        progress(next.0, duration.0);
    }
    known.complete = true;
    Ok(known)
}

/// What is said in a recording that belongs to no file.
pub(super) fn hear(
    engine: &dyn SpeechEngine,
    sound: &Audio,
    cancel: &CancelToken,
) -> Result<String> {
    let listener = engine.open()?;
    let gate = GateConfig::default();
    let mono = to_mono_16k(sound).map_err(failed)?;
    let length = Ticks::from_samples(MODEL_RATE, i64::try_from(mono.len()).unwrap_or(i64::MAX))?;
    let heard = listener.voice.speech_probabilities(&mono).map_err(failed)?;
    let spans = spans_from_probabilities(&heard, mono.len(), &gate.vad).map_err(failed)?;
    let mut options = TranscribeOptions::default();
    let mut said = Vec::new();
    for (start, end) in plan_windows(&spans, length, &gate) {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled.into());
        }
        let start = sample_at(start, mono.len());
        let part = &mono[start..sample_at(end, mono.len()).max(start)];
        if part.is_empty() {
            continue;
        }
        if options.language.is_none() {
            let found = listener.transcriber.detect_language(part);
            options.language = Some(found.map_err(failed)?);
        }
        let found = listener.transcriber.transcribe(part, &options);
        said.extend(
            found
                .map_err(failed)?
                .into_iter()
                .map(|segment| segment.text),
        );
    }
    let words: Vec<&str> = said
        .iter()
        .flat_map(|text| text.split_whitespace())
        .collect();
    Ok(words.join(" "))
}

pub(super) fn load(store: &Store, engine: &dyn SpeechEngine) -> Option<Transcript> {
    let known = store.load::<Transcript>(&format!("-{}", engine.model()));
    known.filter(|known| known.complete)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use reframe_neural::transcribe::Segment;

    use super::*;

    /// Hears a word in every half second that is loud.
    #[derive(Clone, Default)]
    struct Fake {
        heard: Arc<AtomicUsize>,
    }

    impl VoiceActivity for Fake {
        fn speech_probabilities(&self, mono: &[f32]) -> reframe_neural::Result<Vec<f32>> {
            let loud = |chunk: &[f32]| f32::from(u8::from(chunk.iter().any(|v| v.abs() > 0.1)));
            Ok(mono.chunks(512).map(loud).collect())
        }
    }

    impl Transcriber for Fake {
        fn transcribe(
            &self,
            mono: &[f32],
            options: &TranscribeOptions,
        ) -> reframe_neural::Result<Vec<Segment>> {
            assert_eq!(options.language.as_deref(), Some("en"));
            self.heard.fetch_add(1, Ordering::SeqCst);
            let half = MODEL_RATE as usize / 2;
            let words = (0..mono.len() / half).map(|n| Word {
                start: Ticks(n as i64 * TICKS_PER_SECOND / 2),
                end: Ticks((n as i64 + 1) * TICKS_PER_SECOND / 2),
                text: "la".to_owned(),
            });
            let words: Vec<Word> = words.collect();
            let end = words.last().map_or(Ticks(1), |word| word.end);
            let text = vec!["la"; words.len()].join(" ");
            Ok(vec![Segment {
                start: Ticks::ZERO,
                end,
                text,
                words,
            }])
        }

        fn detect_language(&self, _: &[f32]) -> reframe_neural::Result<String> {
            Ok("en".to_owned())
        }
    }

    impl SpeechEngine for Fake {
        fn model(&self) -> String {
            "fake".to_owned()
        }

        fn missing(&self) -> Option<AppError> {
            None
        }

        fn open(&self) -> Result<Listener> {
            Ok(Listener {
                transcriber: Box::new(self.clone()),
                voice: Box::new(self.clone()),
            })
        }
    }

    /// Eleven seconds; loud from 1 to 2, from 4 to 6.5 and from 8 to 9.
    fn wav(path: &Path) {
        let samples = (0..11 * MODEL_RATE).map(|n| {
            let time = f64::from(n) / f64::from(MODEL_RATE);
            let loud = [(1.0, 2.0), (4.0, 6.5), (8.0, 9.0)];
            let loud = loud.iter().any(|(from, to)| (*from..*to).contains(&time));
            let wave = (time * 440.0 * std::f64::consts::TAU).sin() * 12_000.0;
            if loud { wave as i16 } else { 0 }
        });
        let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
        let size = u32::try_from(data.len()).unwrap();
        let mut bytes = Vec::new();
        bytes.extend(b"RIFF");
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16_u32.to_le_bytes());
        bytes.extend([1, 0, 1, 0]);
        bytes.extend(MODEL_RATE.to_le_bytes());
        bytes.extend((MODEL_RATE * 2).to_le_bytes());
        bytes.extend([2, 0, 16, 0]);
        bytes.extend(b"data");
        bytes.extend(size.to_le_bytes());
        bytes.extend(data);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn speech_across_blocks_is_heard_once_and_a_stopped_run_goes_on() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.wav");
        wav(&file);
        let engine = Fake::default();
        let write = |content: u64, seconds: i64, stop: i64| {
            let store = Store::new(folder.path(), content);
            let cancel = CancelToken::new();
            let writing = Writing {
                file: &file,
                duration: Ticks(11 * TICKS_PER_SECOND),
                engine: &engine,
                language: None,
                store: &store,
                block: seconds * TICKS_PER_SECOND,
            };
            write_down(&writing, &cancel, &|done, _| {
                if done >= stop * TICKS_PER_SECOND {
                    cancel.cancel();
                }
            })
        };
        let whole = write(1, 600, 100).unwrap();
        assert!(whole.complete && whole.is_sane());
        assert_eq!(whole.lines.len(), 3, "{:?}", whole.lines);
        assert_eq!(whole.language.as_deref(), Some("en"));
        for (line, start) in whole.lines.iter().zip([1.0, 4.0, 8.0]) {
            assert!((line.start.as_secs_f64() - start).abs() < 0.3, "{line:?}");
        }
        assert_eq!(engine.heard.swap(0, Ordering::SeqCst), 3);

        // The second stretch goes on past the end of the first block.
        let blocks = write(2, 5, 100).unwrap();
        assert_eq!(engine.heard.swap(0, Ordering::SeqCst), 3);
        let texts = |said: &Transcript| -> Vec<String> {
            said.lines.iter().map(|line| line.text.clone()).collect()
        };
        assert_eq!(texts(&blocks), texts(&whole));

        assert!(write(3, 5, 3).unwrap_err().is_cancelled());
        assert_eq!(engine.heard.swap(0, Ordering::SeqCst), 1);
        assert_eq!(write(3, 5, 100).unwrap(), blocks);
        assert_eq!(
            engine.heard.swap(0, Ordering::SeqCst),
            2,
            "the first was kept"
        );
        // Now everything is there.
        assert_eq!(write(3, 5, 100).unwrap(), blocks);
        assert_eq!(engine.heard.load(Ordering::SeqCst), 0);
    }
}
