//! How worker threads tell the session something happened. Workers push an [`Event`] and call the
//! notifier (the Qt object uses it to schedule a `poll` on the GUI thread); the session drains the
//! events in `poll`, so all state changes happen on one thread.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use reframe_core::Id;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A new preview picture was published (its generation).
    PreviewReady(u64),
    /// What was found at a place in a picture; `None` is nothing.
    ThingFound {
        id: u64,
        result: std::result::Result<Option<Box<crate::pick::Shape>>, String>,
    },
    /// There are more pictures of the versions to choose from.
    VersionsDrawn,
    /// Poster, waveform and similar background work for an asset finished.
    MediaReady(Id),
    MediaFailed(Id, String),
    /// A file of the open project was read; its details were taken from the project until then.
    AssetProbed(Box<crate::media::AssetInfo>),
    /// Bytes of a file that is being imported. `id` names the job.
    ImportProgress {
        id: u64,
        done: u64,
        total: u64,
    },
    ImportFinished {
        id: u64,
        result: Result<Box<crate::import_job::ImportedFile>, String>,
    },
    ExportProgress {
        done: u64,
        total: u64,
    },
    /// What was written or an error message; cancelled exports finish with `Err("cancelled")`.
    ExportFinished {
        result: Result<crate::stills::Written, String>,
    },
    /// A smart tool's analysis: pictures done of the total. `id` names the job.
    SmartProgress {
        id: u64,
        done: u64,
        total: u64,
    },
    /// A smart tool finished planning, failed, or was cancelled (`"cancelled"`).
    SmartFinished {
        id: u64,
        result: Result<Box<crate::smart::SmartPlan>, String>,
    },
    /// Bytes of a model that is being downloaded. `id` names the job.
    ModelProgress {
        id: u64,
        done: u64,
    },
    /// A model is installed, or why it is not; empty when it was stopped.
    ModelFinished {
        id: u64,
        result: Result<(), String>,
    },
    /// The edit was looked over, or why not; empty when it was stopped.
    CheckFinished {
        id: u64,
        result: Result<Box<crate::check::Report>, String>,
    },
    /// Moments that make a good still, or why none were looked for; empty when it was stopped.
    MomentsFound {
        id: u64,
        result: Result<Vec<crate::stills::Moment>, String>,
    },
    /// What was dictated, or why it could not be written down.
    DictationFinished {
        id: u64,
        result: Result<String, String>,
    },
    ProxyProgress {
        asset: u64,
        done: u64,
        total: u64,
    },
    ProxyFinished {
        result: Result<usize, String>,
    },
    TranscribeProgress {
        id: u64,
        done: u64,
        total: u64,
    },
    TranscribeFinished {
        id: u64,
        result: Result<Vec<reframe_core::caption::Cue>, String>,
    },
}

type Notifier = Arc<dyn Fn() + Send + Sync>;

/// The sending half, cloned into every worker.
#[derive(Clone)]
pub struct EventSink {
    tx: Sender<Event>,
    notifier: Arc<Mutex<Option<Notifier>>>,
}

impl EventSink {
    pub fn send(&self, event: Event) {
        // The receiver lives as long as the session; a send after it dropped is a worker
        // finishing late and has nobody to tell.
        if self.tx.send(event).is_err() {
            return;
        }
        let notifier = self
            .notifier
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(notify) = notifier {
            notify();
        }
    }
}

/// The receiving half, owned by the session.
pub struct Events {
    rx: Receiver<Event>,
    sink: EventSink,
}

impl Events {
    pub fn new() -> Events {
        let (tx, rx) = channel();
        Events {
            rx,
            sink: EventSink {
                tx,
                notifier: Arc::new(Mutex::new(None)),
            },
        }
    }

    pub fn sink(&self) -> EventSink {
        self.sink.clone()
    }

    /// Called from worker threads whenever an event is queued. Replaces any earlier notifier.
    pub fn set_notifier(&self, notifier: Option<Notifier>) {
        *self.sink.notifier.lock().unwrap_or_else(|e| e.into_inner()) = notifier;
    }

    /// Wakes whoever `other` wakes now.
    pub(crate) fn wake_like(&self, other: &Events) {
        let theirs = other.sink.notifier.lock();
        let notifier = theirs.unwrap_or_else(|e| e.into_inner()).clone();
        self.set_notifier(notifier);
    }

    pub fn drain(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }

    /// Waits up to `timeout` for the next event (tests and shutdown only).
    pub fn wait(&self, timeout: std::time::Duration) -> Option<Event> {
        self.rx.recv_timeout(timeout).ok()
    }
}

impl Default for Events {
    fn default() -> Self {
        Events::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn events_arrive_in_order_and_notify() {
        let events = Events::default();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        events.set_notifier(Some(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })));
        let sink = events.sink();
        sink.send(Event::PreviewReady(1));
        sink.send(Event::MediaReady(Id(2)));
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert_eq!(
            events.drain(),
            [Event::PreviewReady(1), Event::MediaReady(Id(2))]
        );
        assert!(events.drain().is_empty());
        events.set_notifier(None);
        sink.send(Event::MediaFailed(Id(3), "x".into()));
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert_eq!(
            events.wait(Duration::from_millis(10)),
            Some(Event::MediaFailed(Id(3), "x".into()))
        );
        assert_eq!(events.wait(Duration::from_millis(1)), None);
    }

    #[test]
    fn sending_after_the_session_dropped_is_harmless() {
        let events = Events::new();
        let sink = events.sink();
        drop(events);
        sink.send(Event::PreviewReady(9));
    }
}
