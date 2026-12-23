//! Whisper transcription into caption cues: a worker job with progress and
//! cancel, like export. The models load on the job's thread; the session thread
//! only checks the model store and applies the finished cues as one undoable
//! `ImportCaptions` operation.
//!
//! Progress is per VAD window (the smallest unit the transcriber exposes), so a
//! long clip reports steadily and a cancel lands between windows.

use std::path::PathBuf;
use std::thread::JoinHandle;

use reframe_core::caption::Cue;
use reframe_core::{Id, Ticks};
use reframe_media::CancelToken;
use reframe_neural::error::NeuralError;
use reframe_neural::resample::{MODEL_RATE, to_mono_16k};
use reframe_neural::transcribe::{
    GateConfig, TranscribeOptions, Transcriber, offset_segments, plan_windows, to_captions,
};
use reframe_neural::vad::{VoiceActivity, spans_from_probabilities};
use reframe_neural::whisper::{SileroVad, WhisperTranscriber};

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};

/// A running (or finished, not yet collected) transcription.
pub struct TranscribeJob {
    pub id: u64,
    /// The asset whose sound is transcribed.
    pub asset: Id,
    handle: Option<JoinHandle<()>>,
    cancel: CancelToken,
}

impl TranscribeJob {
    /// Transcribes `range` of the audio at `path` with the user's installed
    /// Whisper and Silero models from `models_dir`. `language` forces a language
    /// instead of the detected one. Errors (including "cancelled") arrive as
    /// [`Event::TranscribeFinished`] with `Err`.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        id: u64,
        asset: Id,
        path: PathBuf,
        range: std::ops::Range<Ticks>,
        models_dir: PathBuf,
        language: Option<String>,
        sink: EventSink,
    ) -> Result<TranscribeJob> {
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("reframe-transcribe".into())
            .spawn(move || {
                let result = run(id, &path, range, &models_dir, language, &token, &sink);
                sink.send(Event::TranscribeFinished { id, result });
            })
            .map_err(|e| AppError::state(format!("could not start transcription: {e}")))?;
        Ok(TranscribeJob {
            id,
            asset,
            handle: Some(handle),
            cancel,
        })
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for TranscribeJob {
    fn drop(&mut self) {
        self.cancel.cancel();
        // A window being transcribed cannot be interrupted, and nobody waits for its result.
        drop(self.handle.take());
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    id: u64,
    path: &std::path::Path,
    range: std::ops::Range<Ticks>,
    models_dir: &std::path::Path,
    language: Option<String>,
    token: &CancelToken,
    sink: &EventSink,
) -> std::result::Result<Vec<Cue>, String> {
    let store = reframe_neural::models::ModelStore::open(models_dir).map_err(|e| e.to_string())?;
    let transcriber = WhisperTranscriber::load(
        store
            .path(crate::models::TRANSCRIBE_MODEL)
            .map_err(|e| install_hint(e, models_dir))?,
    )
    .map_err(|e| e.to_string())?;
    let vad = SileroVad::load(
        store
            .path(crate::models::VAD_MODEL)
            .map_err(|e| install_hint(e, models_dir))?,
    )
    .map_err(|e| e.to_string())?;

    let audio =
        reframe_media::decode_audio(path, range, MODEL_RATE, 1).map_err(|e| e.to_string())?;
    let mono = to_mono_16k(&audio).map_err(|e| e.to_string())?;
    let total = Ticks::from_samples(MODEL_RATE, mono.len() as i64).map_err(|e| e.to_string())?;

    let gate = GateConfig::default();
    let probs = vad.speech_probabilities(&mono).map_err(|e| e.to_string())?;
    let spans =
        spans_from_probabilities(&probs, mono.len(), &gate.vad).map_err(|e| e.to_string())?;
    let windows = plan_windows(&spans, total, &gate);
    let opts = TranscribeOptions {
        language,
        ..TranscribeOptions::default()
    };

    let mut segments = Vec::new();
    let count = windows.len() as u64;
    for (done, (start, end)) in windows.into_iter().enumerate() {
        if token.is_cancelled() {
            return Err("cancelled".to_owned());
        }
        let a = sample_at(start, mono.len());
        let b = sample_at(end, mono.len()).min(mono.len()).max(a + 1);
        let mut part = transcriber
            .transcribe(&mono[a..b], &opts)
            .map_err(|e| e.to_string())?;
        offset_segments(&mut part, start);
        segments.append(&mut part);
        sink.send(Event::TranscribeProgress {
            id,
            done: done as u64 + 1,
            total: count,
        });
    }

    let cues = to_captions(&segments, None, None);
    if cues.is_empty() {
        return Err("no speech was found in that audio".to_owned());
    }
    Ok(cues)
}

fn sample_at(t: Ticks, len: usize) -> usize {
    let s = i128::from(t.0) * i128::from(MODEL_RATE) / i128::from(reframe_core::TICKS_PER_SECOND);
    (s.max(0) as usize).min(len)
}

/// The clean refusal when the model file is absent: says what to install and where.
fn install_hint(error: NeuralError, models_dir: &std::path::Path) -> String {
    match error {
        NeuralError::NotInstalled(id) => crate::models::model_missing(&id, models_dir).to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscribeState {
    Idle,
    Running,
    Finished,
    Failed,
    Cancelled,
}

impl TranscribeState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TranscribeStatus {
    pub state: TranscribeState,
    pub done: u64,
    pub total: u64,
    pub cues: usize,
    pub error: Option<String>,
}

impl TranscribeStatus {
    pub fn idle() -> Self {
        Self {
            state: TranscribeState::Idle,
            done: 0,
            total: 0,
            cues: 0,
            error: None,
        }
    }

    pub fn fraction(&self) -> f64 {
        match self.state {
            TranscribeState::Finished => 1.0,
            _ if self.total == 0 => 0.0,
            _ => (self.done as f64 / self.total as f64).clamp(0.0, 1.0),
        }
    }
}
