//! One pace for everybody who talks to the same provider, so that helpers do not run into its
//! limits for each other.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::{
    Answer, Cancel, ModelError, ModelEvent, ModelInfo, Provider, ProviderKind, Request, Result,
};

/// Requests at the same time, as long as the provider has no objection.
const MOST: u32 = 4;
/// When it does not say how long to wait.
const USUAL_WAIT: Duration = Duration::from_secs(5);
/// Longer than this nobody waits here; the one who was told reports it to the user.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(50);

struct Gate {
    running: u32,
    /// Halved when the provider asks to wait, and one more after each answer.
    room: u32,
    until: Option<Instant>,
}

/// A provider that several agents share. Every clone of the `Arc` keeps the same pace.
pub struct Paced {
    provider: Arc<dyn Provider>,
    gate: Mutex<Gate>,
    freed: Condvar,
}

impl Paced {
    pub fn new(provider: Arc<dyn Provider>) -> Paced {
        Paced {
            provider,
            gate: Mutex::new(Gate {
                running: 0,
                room: MOST,
                until: None,
            }),
            freed: Condvar::new(),
        }
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(&self, cancel: &Cancel) -> Result<()> {
        let mut gate = self.gate();
        loop {
            if cancel.is_cancelled() {
                return Err(ModelError::Cancelled);
            }
            let early = gate.until.is_some_and(|until| Instant::now() < until);
            if !early && gate.running < gate.room {
                gate.running += 1;
                return Ok(());
            }
            let woken = self.freed.wait_timeout(gate, TICK);
            gate = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn leave(&self, result: &Result<Answer>) {
        let mut gate = self.gate();
        gate.running -= 1;
        match result {
            Err(ModelError::RateLimited { retry_after }) => {
                gate.room = (gate.room / 2).max(1);
                let wait = retry_after.unwrap_or(USUAL_WAIT).min(LONGEST_WAIT);
                let until = Instant::now() + wait;
                gate.until = Some(gate.until.map_or(until, |before| before.max(until)));
            }
            Ok(_) => gate.room = (gate.room + 1).min(MOST),
            Err(_) => {}
        }
        drop(gate);
        self.freed.notify_all();
    }
}

impl Provider for Paced {
    fn kind(&self) -> ProviderKind {
        self.provider.kind()
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        self.enter(cancel)?;
        let result = self.provider.stream(request, cancel, on_event);
        self.leave(&result);
        result
    }

    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        self.provider.models(cancel)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::super::{Role, StopReason, Turn, Usage};
    use super::*;

    /// Counts who is in at the same time. The first request is told to wait.
    #[derive(Default)]
    struct Busy {
        now: AtomicU32,
        most: AtomicU32,
        seen: Mutex<Vec<Instant>>,
    }

    impl Provider for Busy {
        fn kind(&self) -> ProviderKind {
            ProviderKind::Compatible
        }

        fn stream(&self, _: &Request, _: &Cancel, _: &mut dyn FnMut(ModelEvent)) -> Result<Answer> {
            let first = {
                let mut seen = self.seen.lock().unwrap();
                seen.push(Instant::now());
                seen.len() == 1
            };
            if first {
                let retry_after = Some(Duration::from_millis(300));
                return Err(ModelError::RateLimited { retry_after });
            }
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            self.now.fetch_sub(1, Ordering::SeqCst);
            Ok(Answer {
                turn: Turn {
                    role: Role::Assistant,
                    blocks: Vec::new(),
                },
                stop: StopReason::End,
                usage: Usage::default(),
            })
        }

        fn models(&self, _: &Cancel) -> Result<Vec<ModelInfo>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn when_one_is_told_to_wait_everybody_does() {
        let busy = Arc::new(Busy::default());
        let paced = Paced::new(Arc::clone(&busy) as Arc<dyn Provider>);
        let ask = || {
            paced.stream(
                &super::super::testing::request("hi"),
                &Cancel::new(),
                &mut |_| (),
            )
        };
        assert!(ask().is_err());
        std::thread::scope(|scope| {
            for _ in 0..12 {
                scope.spawn(|| ask().unwrap());
            }
        });
        let seen = busy.seen.lock().unwrap();
        assert!(seen[1] - seen[0] >= Duration::from_millis(290));
        assert!(busy.most.load(Ordering::SeqCst) <= MOST);
        assert_eq!(seen.len(), 13);
    }

    #[test]
    fn who_waits_can_be_stopped() {
        let paced = Paced::new(Arc::new(Busy::default()));
        paced.gate().until = Some(Instant::now() + Duration::from_secs(60));
        let cancel = Cancel::new();
        let other = cancel.clone();
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| {
                paced
                    .stream(&super::super::testing::request("hi"), &other, &mut |_| ())
                    .err()
            });
            std::thread::sleep(Duration::from_millis(20));
            cancel.cancel();
            assert_eq!(waits.join().unwrap(), Some(ModelError::Cancelled));
        });
    }
}
