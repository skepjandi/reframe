//! Speaking instead of typing. The words are written down on this device with the installed speech
//! model, and the recording is never stored.

use reframe_audio::playback::{Recorder, RecorderConfig};
use reframe_media::CancelToken;
use serde_json::json;

use crate::error::{AppError, Result};
use crate::events::Event;
use crate::footage::hear;
use crate::state::EditorState;
use crate::voiceover::one_voice;

/// Five minutes at the usual 48 kHz. A message is no speech.
const MAX_FRAMES: usize = 48_000 * 300;

#[derive(Default)]
pub(crate) struct Dictation {
    recorder: Option<Recorder>,
    writing: Option<(u64, CancelToken)>,
    /// What was said last, and which job it was.
    last: Option<(u64, std::result::Result<String, String>)>,
}

impl Drop for Dictation {
    fn drop(&mut self) {
        if let Some((_, cancel)) = &self.writing {
            cancel.cancel();
        }
    }
}

impl Dictation {
    pub fn is_listening(&self) -> bool {
        self.recorder.is_some()
    }

    /// The device writes into a small ring; what is not collected in time is lost.
    pub fn poll(&mut self) {
        if let Some(recorder) = &mut self.recorder {
            recorder.poll();
        }
    }
}

impl EditorState {
    /// Listens to the microphone until [`EditorState::stop_dictation`].
    ///
    /// # Errors
    /// [`AppError::ModelMissing`] without a speech model, before anything is recorded.
    pub fn start_dictation(&mut self) -> Result<()> {
        if self.is_recording() || self.dictation.is_listening() {
            return Err(AppError::state("the microphone is in use already"));
        }
        if let Some(missing) = self.footage().speech_missing() {
            return Err(missing);
        }
        self.pause();
        let input = (self.input_factory)().map_err(AppError::state)?;
        let config = RecorderConfig {
            ring_frames: 480_000,
            max_frames: MAX_FRAMES,
        };
        self.dictation = Dictation::default();
        self.dictation.recorder = Some(Recorder::start(input, config)?);
        self.changed.dictation = true;
        Ok(())
    }

    pub fn is_dictating(&self) -> bool {
        self.dictation.is_listening()
    }

    /// Stops listening and writes down what was said; [`EditorState::dictation_json`] has it then.
    pub fn stop_dictation(&mut self) -> Result<()> {
        let recorder = self.dictation.recorder.take();
        let mut recorder = recorder.ok_or_else(|| AppError::state("nobody is dictating"))?;
        self.changed.dictation = true;
        recorder.poll();
        let sound = one_voice(recorder.finish()?)?;
        let index = self.footage();
        self.jobs += 1;
        let (id, sink, cancel) = (self.jobs, self.events.sink(), CancelToken::new());
        let stop = cancel.clone();
        let run = move || {
            let result = hear(&index, &sound, &stop).map_err(|error| error.to_string());
            sink.send(Event::DictationFinished { id, result });
        };
        let thread = std::thread::Builder::new().name("reframe-dictation".into());
        thread
            .spawn(run)
            .map_err(|error| AppError::io("writing down the words", error))?;
        self.dictation.writing = Some((id, cancel));
        Ok(())
    }

    /// Forgets the recording, or what was written down.
    pub fn close_dictation(&mut self) {
        self.dictation = Dictation::default();
        self.changed.dictation = true;
    }

    pub(crate) fn finish_dictation(
        &mut self,
        id: u64,
        result: std::result::Result<String, String>,
    ) {
        let writing = self.dictation.writing.as_ref();
        if writing.is_some_and(|(known, _)| *known == id) {
            self.dictation.writing = None;
            self.dictation.last = Some((id, result));
            self.changed.dictation = true;
        }
    }

    /// `{state, text?, error?}`, with `state` one of `idle`, `listening`, `writing`, `failed` and
    /// `finished`.
    pub fn dictation_json(&self) -> String {
        let told = match &self.dictation {
            now if now.is_listening() => json!({ "state": "listening" }),
            now if now.writing.is_some() => json!({ "state": "writing" }),
            Dictation {
                last: Some((id, Ok(text))),
                ..
            } => json!({ "state": "finished", "number": id, "text": text }),
            Dictation {
                last: Some((id, Err(error))),
                ..
            } => json!({ "state": "failed", "number": id, "error": error }),
            _ => json!({ "state": "idle" }),
        };
        told.to_string()
    }
}
