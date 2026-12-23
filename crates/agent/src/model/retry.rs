//! Sending a request again when that is safe.

use std::time::Duration;

use super::{Answer, Cancel, ModelError, ModelEvent, Provider, Request, Result};

const ATTEMPTS: u32 = 3;
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// A provider that asks for a longer pause is reported to the user instead.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// [`Provider::stream`], repeated after a temporary failure as long as nothing of an answer was
/// reported. Once the first event is out, an error is final: the caller already used what came.
///
/// # Errors
/// The last attempt's error.
pub fn stream_with_retry(
    provider: &dyn Provider,
    request: &Request,
    cancel: &Cancel,
    on_event: &mut dyn FnMut(ModelEvent),
) -> Result<Answer> {
    retrying(FIRST_WAIT, provider, request, cancel, on_event)
}

fn retrying(
    first_wait: Duration,
    provider: &dyn Provider,
    request: &Request,
    cancel: &Cancel,
    on_event: &mut dyn FnMut(ModelEvent),
) -> Result<Answer> {
    let mut started = false;
    let mut wait = first_wait;
    for attempt in 1.. {
        let result = provider.stream(request, cancel, &mut |event| {
            started = true;
            on_event(event);
        });
        let error = match result {
            Ok(answer) => return Ok(answer),
            Err(error) => error,
        };
        let pause = match &error {
            ModelError::RateLimited {
                retry_after: Some(asked),
            } => *asked,
            _ => wait,
        };
        if started || attempt >= ATTEMPTS || !error.is_temporary() || pause > LONGEST_WAIT {
            return Err(error);
        }
        if cancel.sleep(pause) {
            return Err(ModelError::Cancelled);
        }
        wait *= 4;
    }
    Err(ModelError::Network)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::{ModelInfo, ProviderKind, Role, StopReason, Turn, Usage};
    use super::*;

    /// Answers with each result in turn; `true` reports an event first.
    struct Fake(Mutex<Vec<(bool, Result<()>)>>);

    impl Provider for Fake {
        fn kind(&self) -> ProviderKind {
            ProviderKind::Compatible
        }

        fn stream(
            &self,
            _: &Request,
            _: &Cancel,
            on_event: &mut dyn FnMut(ModelEvent),
        ) -> Result<Answer> {
            let (event, result) = self.0.lock().unwrap().remove(0);
            if event {
                on_event(ModelEvent::Text("a".into()));
            }
            result.map(|()| Answer {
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

    /// The outcome and how many answers were left unused.
    fn run(script: Vec<(bool, Result<()>)>) -> (Result<()>, usize) {
        let fake = Fake(Mutex::new(script));
        let request = super::super::testing::request("hi");
        let result = retrying(
            Duration::from_millis(1),
            &fake,
            &request,
            &Cancel::new(),
            &mut |_| (),
        );
        let left = fake.0.lock().unwrap().len();
        (result.map(|_| ()), left)
    }

    #[test]
    fn only_temporary_failures_before_the_first_event_are_repeated() {
        let busy = || Err(ModelError::Overloaded);
        assert_eq!(run(vec![(false, busy()), (false, Ok(()))]), (Ok(()), 0));
        let empty = Err(ModelError::Empty);
        assert_eq!(run(vec![(false, empty), (false, Ok(()))]), (Ok(()), 0));
        assert_eq!(run(vec![(true, busy()), (false, Ok(()))]), (busy(), 1));
        assert_eq!(
            run(vec![(false, Err(ModelError::BadKey)), (false, Ok(()))]),
            (Err(ModelError::BadKey), 1)
        );
        let always = (0..5).map(|_| (false, busy())).collect();
        assert_eq!(run(always), (busy(), 2));
    }

    #[test]
    fn the_providers_own_pause_is_respected_up_to_a_limit() {
        let ask = |seconds| {
            Err(ModelError::RateLimited {
                retry_after: Some(Duration::from_secs_f64(seconds)),
            })
        };
        assert_eq!(run(vec![(false, ask(0.01)), (false, Ok(()))]), (Ok(()), 0));
        assert_eq!(run(vec![(false, ask(3600.0)), (false, Ok(()))]).1, 1);
    }
}
