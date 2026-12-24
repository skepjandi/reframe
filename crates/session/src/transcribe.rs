//! Captions from speech: waits on a worker until the index has written down what is said in a file
//! ([`crate::footage`]), and hands it to the session, which adds it as one undoable operation.
//!
//! A cancel lands between two stretches of speech; what was written down until then is kept.

use std::thread::JoinHandle;

use reframe_core::caption::Cue;
use reframe_core::{Id, Ticks};
use reframe_media::CancelToken;

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::footage::Ask;

/// A running (or finished, not yet collected) transcription.
pub struct TranscribeJob {
    pub id: u64,
    /// The asset whose sound is transcribed.
    pub asset: Id,
    handle: Option<JoinHandle<()>>,
    cancel: CancelToken,
}

impl TranscribeJob {
    /// Waits for `ask` and takes what is said in `range` of the file. Errors (including
    /// "cancelled") arrive as [`Event::TranscribeFinished`] with `Err`.
    pub fn start(
        id: u64,
        asset: Id,
        ask: Ask,
        range: std::ops::Range<Ticks>,
        sink: EventSink,
    ) -> Result<TranscribeJob> {
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("reframe-transcribe".into())
            .spawn(move || {
                let result = run(id, &ask, &range, &token, &sink);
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
        // Nobody waits for its result.
        drop(self.handle.take());
    }
}

fn run(
    id: u64,
    ask: &Ask,
    range: &std::ops::Range<Ticks>,
    token: &CancelToken,
    sink: &EventSink,
) -> std::result::Result<Vec<Cue>, String> {
    let share = |ticks: i64| u64::try_from(ticks).unwrap_or(0);
    let known = ask.wait(token, |done, total| {
        let (done, total) = (share(done), share(total));
        sink.send(Event::TranscribeProgress { id, done, total });
    });
    let known = known.map_err(|error| match error.is_cancelled() {
        true => "cancelled".to_owned(),
        false => error.to_string(),
    })?;
    let lines = known.speech.iter().flat_map(|speech| &speech.lines);
    let cues = lines.filter(|line| range.start <= line.start && line.end <= range.end);
    let cues: Vec<Cue> = cues.cloned().collect();
    if cues.is_empty() {
        return Err("no speech was found in that audio".to_owned());
    }
    Ok(cues)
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
