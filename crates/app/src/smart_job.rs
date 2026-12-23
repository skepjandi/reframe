//! Smart tools on a worker thread, with progress and cancel. The worker only plans: the finished
//! plan comes back as an event and the session applies it as one undoable operation.

use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use reframe_media::CancelToken;
use serde_json::Value;

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::smart::{SmartContext, SmartRequest};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// A running (or finished, not yet collected) analysis.
pub struct SmartJob {
    pub id: u64,
    cancel: CancelToken,
    handle: Option<JoinHandle<()>>,
}

/// The progress callback of a job: at most one event per [`PROGRESS_INTERVAL`], plus the last.
pub fn progress_events(id: u64, sink: EventSink) -> Box<dyn Fn(u64, u64) + Send> {
    let last = std::cell::Cell::new(None::<Instant>);
    Box::new(move |done, total| {
        if done >= total
            || last
                .get()
                .is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL)
        {
            last.set(Some(Instant::now()));
            sink.send(Event::SmartProgress { id, done, total });
        }
    })
}

impl SmartJob {
    pub fn start(
        id: u64,
        context: SmartContext,
        cancel: CancelToken,
        request: SmartRequest,
        sink: EventSink,
    ) -> Result<SmartJob> {
        let handle = std::thread::Builder::new()
            .name("reframe-smart".into())
            .spawn(move || {
                let result = context.plan(&request).map_err(|error| {
                    if error.is_cancelled() {
                        "cancelled".to_owned()
                    } else {
                        error.to_string()
                    }
                });
                sink.send(Event::SmartFinished {
                    id,
                    result: result.map(Box::new),
                });
            })
            .map_err(|e| AppError::io("starting the analysis thread", e))?;
        Ok(SmartJob {
            id,
            cancel,
            handle: Some(handle),
        })
    }

    /// Stops the analysis at the next picture; its late result is ignored.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for SmartJob {
    fn drop(&mut self) {
        self.cancel.cancel();
        // Analysis between pictures cannot be interrupted, and nobody waits for its result.
        drop(self.handle.take());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SmartState {
    #[default]
    Idle,
    Running,
    Finished,
    Failed,
    Cancelled,
}

impl SmartState {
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

/// What QML shows about the analysis.
#[derive(Debug, Clone, Default)]
pub struct SmartStatus {
    pub state: SmartState,
    pub tool: String,
    pub done: u64,
    pub total: u64,
    pub data: Value,
    pub error: Option<String>,
}

impl SmartStatus {
    pub fn fraction(&self) -> f64 {
        match self.state {
            SmartState::Finished => 1.0,
            _ if self.total == 0 => 0.0,
            _ => (self.done as f64 / self.total as f64).clamp(0.0, 1.0),
        }
    }
}
