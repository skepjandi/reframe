//! Stopping a request from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Inner {
    cancelled: AtomicBool,
    hook: Mutex<Option<Hook>>,
    wake: Condvar,
}

/// A switch that stops the request it was given to. Clones share it; once used it stays used.
#[derive(Clone, Default)]
pub struct Cancel(Arc<Inner>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Stops the request, even while it waits for the network.
    pub fn cancel(&self) {
        let hook = {
            let mut slot = self.0.hook.lock().unwrap_or_else(PoisonError::into_inner);
            self.0.cancelled.store(true, Ordering::SeqCst);
            slot.take()
        };
        self.0.wake.notify_all();
        if let Some(hook) = hook {
            hook();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    /// Runs `hook` when [`Cancel::cancel`] is called, or now if it already was. It replaces the hook
    /// of an earlier request.
    pub(crate) fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let mut slot = self.0.hook.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            drop(slot);
            hook();
        } else {
            *slot = Some(Box::new(hook));
        }
    }

    pub(crate) fn clear_hook(&self) {
        self.0
            .hook
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    /// Sleeps for `duration`, or less when cancelled. Returns whether it was cancelled.
    pub(crate) fn sleep(&self, duration: Duration) -> bool {
        let end = Instant::now() + duration;
        let mut slot = self.0.hook.lock().unwrap_or_else(PoisonError::into_inner);
        while !self.is_cancelled() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            slot = self
                .0
                .wake
                .wait_timeout(slot, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_runs_once_or_at_once_when_too_late() {
        let count = Arc::new(Mutex::new(0));
        let cancel = Cancel::new();
        let bump = |count: &Arc<Mutex<i32>>| {
            let count = Arc::clone(count);
            move || *count.lock().unwrap() += 1
        };
        cancel.on_cancel(bump(&count));
        cancel.clone().cancel();
        cancel.cancel();
        assert_eq!(*count.lock().unwrap(), 1);
        cancel.on_cancel(bump(&count));
        assert_eq!(*count.lock().unwrap(), 2);
    }

    #[test]
    fn a_sleep_ends_when_cancelled() {
        let cancel = Cancel::new();
        assert!(!cancel.sleep(Duration::from_millis(1)));
        let other = cancel.clone();
        let sleeper = std::thread::spawn(move || {
            let start = Instant::now();
            (other.sleep(Duration::from_secs(60)), start.elapsed())
        });
        std::thread::sleep(Duration::from_millis(30));
        cancel.cancel();
        let (cancelled, took) = sleeper.join().unwrap();
        assert!(cancelled && took < Duration::from_secs(10));
    }
}
