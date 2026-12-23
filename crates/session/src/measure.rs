//! Measuring again what a project asks for and does not have: after an upgrade, when the
//! `analysis` folder was deleted, or when a clip was made longer than what was measured. It runs by
//! itself on a worker, one clip at a time, and is not an edit.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use reframe_core::analysis::{self, Method, Unmeasured};
use reframe_core::{Id, Project};
use reframe_media::CancelToken;
use serde_json::{Value, json};

use crate::error::{AppError, Result};
use crate::media::probe_asset;
use crate::smart::{SmartContext, SmartPlan, SmartRequest};
use crate::smart_job::{SmartJob, SmartState};
use crate::state::{Doc, EditorState};

/// What is missing, and the worker that measures it.
#[derive(Default)]
pub(crate) struct Measuring {
    missing: Vec<Unmeasured>,
    failed: HashSet<(Id, Method)>,
    job: Option<(SmartJob, (Id, Method))>,
}

impl EditorState {
    /// Looks for missing measurements; called whenever the project changed.
    pub(crate) fn find_unmeasured(&mut self) {
        let missing = match &self.doc {
            Doc::Stored(store) => analysis::unmeasured(store.project(), store.folder()),
            Doc::Memory(_) => Vec::new(),
        };
        if missing != self.measuring.missing {
            self.measuring.missing = missing;
            self.changed.inspector = true;
        }
    }

    /// Starts measuring the next missing thing when no analysis is running.
    pub(crate) fn measure_missing(&mut self) {
        if self.measuring.job.is_some() || self.smart_status.state == SmartState::Running {
            return;
        }
        let ready = |one: &&Unmeasured| {
            let asset = one.clip.asset().and_then(|id| self.assets.get(id));
            !self.measuring.failed.contains(&one.name()) && asset.is_some_and(|info| !info.missing)
        };
        let Some(next) = self.measuring.missing.iter().find(ready).cloned() else {
            return;
        };
        let name = next.name();
        let request = SmartRequest::Measure(Box::new(next));
        match self.spawn_smart(request) {
            Ok(job) => self.measuring.job = Some((job, name)),
            Err(error) => {
                self.measuring.failed.insert(name);
                self.set_error(Some(error.to_string()));
            }
        }
    }

    /// Takes the result of job `id`, when it is the measuring one.
    pub(crate) fn finish_measuring(
        &mut self,
        id: u64,
        result: std::result::Result<Box<SmartPlan>, String>,
    ) {
        let Some((_, name)) = self.measuring.job.take_if(|(job, _)| job.id == id) else {
            return;
        };
        match (result.map(|plan| plan.measured), &mut self.doc) {
            (Ok(Some((clip, key))), Doc::Stored(store)) => {
                store.record_analysis(clip.id, key);
                self.after_project_replaced();
            }
            _ => {
                self.measuring.failed.insert(name);
                self.changed.inspector = true;
            }
        }
    }

    pub(crate) fn stop_measuring(&mut self) {
        self.measuring = Measuring::default();
    }

    /// `{stabilize, deflicker}`: `"running"` while the clip is shown without what it asks for,
    /// `"failed"` when it could not be measured.
    pub(crate) fn measuring_json(&self, clip: Id) -> Value {
        let mut out = json!({});
        for one in self.measuring.missing.iter().filter(|m| m.clip.id == clip) {
            let failed = self.measuring.failed.contains(&one.name());
            out[one.method.name()] = json!(if failed { "failed" } else { "running" });
        }
        out
    }

    /// Refuses an export that would lack a stabilization or flicker removal.
    pub(crate) fn refuse_unmeasured(&mut self) -> Result<()> {
        self.find_unmeasured();
        let Some(first) = self.measuring.missing.first() else {
            return Ok(());
        };
        let what = match first.method {
            Method::Stabilize => "stabilized",
            Method::Deflicker => "freed of flicker",
        };
        let failed = self.measuring.failed.contains(&first.name());
        Err(AppError::state(if failed {
            format!("a clip could not be {what}; switch that off or run it again, then export")
        } else {
            format!("a clip is still being {what}; export again when that is done")
        }))
    }
}

/// Measures everything `project` in `folder` lacks and waits for it, for a caller without a
/// session. The files stay for the next time.
pub fn measure_all(project: &mut Project, folder: &Path) -> Result<()> {
    for one in analysis::unmeasured(project, folder) {
        let infos = project
            .assets
            .iter()
            .map(|a| (a.id, probe_asset(folder, a)));
        let context = SmartContext::new(
            Arc::new(project.clone()),
            folder.to_path_buf(),
            infos.collect::<HashMap<_, _>>(),
            CancelToken::new(),
            Box::new(|_, _| ()),
        );
        let clip = one.clip.id;
        let plan = context.plan(&SmartRequest::Measure(Box::new(one)))?;
        if let Some((_, key)) = plan.measured {
            project.record_analysis(clip, key);
        }
    }
    Ok(())
}
