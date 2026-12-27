//! The check that a person starts with a button, and what the interface shows of it.

use reframe_core::Ticks;
use reframe_media::CancelToken;
use serde_json::{Value, json};

use super::{Measures, Report, Target};
use crate::error::{AppError, Result};
use crate::events::Event;
use crate::state::EditorState;

#[derive(Default)]
pub(crate) struct CheckJob {
    running: Option<(u64, CancelToken)>,
    last: Option<std::result::Result<Box<Report>, String>>,
}

impl Drop for CheckJob {
    fn drop(&mut self) {
        if let Some((_, cancel)) = &self.running {
            cancel.cancel();
        }
    }
}

impl EditorState {
    /// Looks the open project over in the background; [`EditorState::check_json`] follows it. A
    /// check that runs already is replaced.
    pub fn start_check(&mut self) -> Result<()> {
        // What the player shows: the open still, or the timeline.
        let still = self.clip_of_open_still();
        let still = still
            .and_then(|clip| self.project().still_of(clip))
            .map(|still| still.id);
        let still = still.map(|still| self.check_still(still)).transpose()?;
        let edit = match still {
            Some(_) => None,
            None => Some(self.check(Target::default(), None)?),
        };
        self.jobs += 1;
        let (id, sink, cancel) = (self.jobs, self.events.sink(), CancelToken::new());
        let stop = cancel.clone();
        let run = move || {
            let result = match (still, edit) {
                (Some(still), _) => still.run(&stop),
                (None, Some(edit)) => edit.run(&stop),
                (None, None) => return,
            };
            let result = result.map(Box::new);
            let result = result.map_err(|error| match error.is_cancelled() {
                true => String::new(),
                false => error.to_string(),
            });
            sink.send(Event::CheckFinished { id, result });
        };
        let thread = std::thread::Builder::new().name("reframe-check".into());
        thread
            .spawn(run)
            .map_err(|error| AppError::io("starting the check", error))?;
        // Dropping the one before stops it.
        self.check_job = CheckJob {
            running: Some((id, cancel)),
            last: None,
        };
        self.changed.check = true;
        Ok(())
    }

    /// Stops the check, or puts its result away.
    pub fn close_check(&mut self) {
        self.check_job = CheckJob::default();
        self.changed.check = true;
    }

    pub(crate) fn finish_check(
        &mut self,
        id: u64,
        result: std::result::Result<Box<Report>, String>,
    ) {
        let running = self.check_job.running.as_ref();
        if running.is_some_and(|(known, _)| *known == id) {
            self.check_job.running = None;
            self.check_job.last = Some(result);
            self.changed.check = true;
        }
    }

    /// `{state, error?, report?}`, with `state` one of `idle`, `running`, `failed` and `finished`.
    pub fn check_json(&self) -> String {
        let job = &self.check_job;
        let told = match (&job.running, &job.last) {
            (Some(_), _) => json!({ "state": "running" }),
            (None, None) => json!({ "state": "idle" }),
            (None, Some(Err(error))) => json!({ "state": "failed", "error": error }),
            (None, Some(Ok(report))) => json!({ "state": "finished", "report": show(report) }),
        };
        told.to_string()
    }
}

fn show(report: &Report) -> Value {
    let findings = report.findings.iter().map(|finding| {
        json!({
            "code": finding.code,
            "severity": finding.severity,
            "from": finding.from,
            "clips": finding.clips,
            "nodes": finding.nodes,
            "message": finding.message,
            "fix": finding.code.fix(),
        })
    });
    let Measures {
        cuts,
        cuts_per_minute,
        longest_hold,
        first_words,
        silence,
        ..
    } = &report.measures;
    json!({
        "revision": report.revision,
        "still": report.still,
        "findings": findings.collect::<Vec<_>>(),
        "left_out": report.left_out,
        "unchecked": report.unchecked,
        "numbers": {
            "cuts": cuts,
            "cuts_per_minute": cuts_per_minute,
            "longest_hold": longest_hold.map(|(from, to)| Ticks(to.0 - from.0)),
            "first_words": first_words,
            "silence": silence,
        },
    })
}
