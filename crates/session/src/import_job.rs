//! Bringing files into the project without holding up the window. One file at a time is copied (or
//! cloned) and read on a worker; the session then records it as an asset. Files wait in batches:
//! one batch is what the user chose or dropped at once.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use reframe_core::import::{ImportError, ImportPlan, Imported, Step};
use reframe_core::{Asset, Id};
use reframe_media::CancelToken;
use serde_json::json;

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::media::{AssetInfo, probe_asset};
use crate::state::{Doc, EditorState, inspect_media};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);
/// Where the phone pickers put a copy of what the user chose. It is ours, so it is moved into the
/// project instead of being copied again.
const PICKED_FOLDER: &str = "reframe-imports";

/// A file on its way into the project.
struct ImportJob {
    id: u64,
    cancel: CancelToken,
    handle: Option<JoinHandle<()>>,
}

/// What the worker made of a file: where it is, and what is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedFile {
    pub imported: Imported,
    pub info: AssetInfo,
}

impl ImportJob {
    fn start(id: u64, plan: ImportPlan, root: PathBuf, sink: EventSink) -> Result<ImportJob> {
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("reframe-import".into())
            .spawn(move || {
                let result = run(id, plan, &root, &token, &sink).map(Box::new);
                sink.send(Event::ImportFinished { id, result });
            })
            .map_err(|e| AppError::io("starting the import thread", e))?;
        Ok(ImportJob {
            id,
            cancel,
            handle: Some(handle),
        })
    }
}

impl Drop for ImportJob {
    fn drop(&mut self) {
        self.cancel.cancel();
        // It stops within one block, and then nothing half copied is left behind.
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run(
    id: u64,
    mut plan: ImportPlan,
    root: &std::path::Path,
    cancel: &CancelToken,
    sink: &EventSink,
) -> std::result::Result<ImportedFile, String> {
    plan.kind = inspect_media(&plan.source)?;
    let mut last: Option<Instant> = None;
    let imported = plan.run(&mut |done, total| {
        if cancel.is_cancelled() {
            return Step::Stop;
        }
        if done >= total || last.is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL) {
            last = Some(Instant::now());
            sink.send(Event::ImportProgress { id, done, total });
        }
        Step::Continue
    });
    let imported = imported.map_err(|error| match error {
        ImportError::NoSpace { needed, free } => {
            let gb = |bytes: u64| bytes as f64 / 1e9;
            let (needed, free) = (gb(needed), gb(free));
            format!("there is not enough space: it needs {needed:.1} GB and {free:.1} GB are free")
        }
        other => other.to_string(),
    })?;
    let path = match &imported {
        Imported::New { name, .. } => format!("{}/{name}", reframe_core::store::MEDIA_DIR),
        Imported::Existing(_) => String::new(),
    };
    let asset = Asset::new(Id(0), plan.kind, path);
    Ok(ImportedFile {
        info: probe_asset(root, &asset),
        imported,
    })
}

struct Batch {
    id: u64,
    waiting: VecDeque<PathBuf>,
    picked: bool,
    files: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ImportState {
    #[default]
    Idle,
    Running,
    Finished,
    Cancelled,
}

/// The batch being imported, or the one imported last.
#[derive(Default)]
struct ImportStatus {
    state: ImportState,
    batch: u64,
    name: String,
    files: usize,
    file: usize,
    done: u64,
    total: u64,
    created: Vec<Id>,
    failed: Vec<(PathBuf, String)>,
}

#[derive(Default)]
pub(crate) struct Imports {
    batches: VecDeque<Batch>,
    job: Option<(ImportJob, PathBuf)>,
    status: ImportStatus,
}

impl EditorState {
    /// Brings `paths` into the project on a worker, after what is already on its way. Returns the
    /// number of this batch, which [`EditorState::import_json`] names. `picked` files are copies
    /// that a phone's picker made for us; they are moved.
    pub fn start_import(&mut self, mut paths: Vec<PathBuf>, picked: bool) -> Result<u64> {
        if matches!(self.doc, Doc::Memory(_)) {
            return Err(AppError::state(
                "save the project to a folder before importing media",
            ));
        }
        let mut seen = std::collections::HashSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        if paths.is_empty() {
            return Err(AppError::invalid("there is nothing to import"));
        }
        self.jobs += 1;
        let id = self.jobs;
        self.imports.batches.push_back(Batch {
            id,
            files: paths.len(),
            waiting: paths.into(),
            picked,
        });
        self.import_next();
        Ok(id)
    }

    /// Stops importing. Files that already arrived stay in the project.
    pub fn cancel_import(&mut self) -> Result<()> {
        if self.imports.status.state != ImportState::Running {
            return Err(AppError::state("nothing is being imported"));
        }
        self.imports.job = None;
        self.imports.batches.clear();
        self.imports.status.state = ImportState::Cancelled;
        self.changed.import = true;
        Ok(())
    }

    pub(crate) fn is_importing(&self) -> bool {
        self.imports.job.is_some()
    }

    pub(crate) fn stop_importing(&mut self) {
        self.imports = Imports::default();
        self.changed.import = true;
    }

    /// Starts the next waiting file. A batch is over when none of its files waits.
    fn import_next(&mut self) {
        while self.imports.job.is_none() {
            let Some(batch) = self.imports.batches.front_mut() else {
                return;
            };
            let (id, picked, files) = (batch.id, batch.picked, batch.files);
            let next = batch.waiting.pop_front();
            let status = &mut self.imports.status;
            if status.batch != id || status.state != ImportState::Running {
                *status = ImportStatus {
                    state: ImportState::Running,
                    batch: id,
                    files,
                    ..ImportStatus::default()
                };
            }
            self.changed.import = true;
            let Some(path) = next else {
                status.state = ImportState::Finished;
                self.imports.batches.pop_front();
                // Whoever started it sees the result before the next batch takes its place.
                return;
            };
            status.file += 1;
            status.name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            (status.done, status.total) = (0, 0);
            match self.start_file(&path, picked) {
                Ok(job) => self.imports.job = Some((job, path)),
                Err(error) => {
                    let failed = (path, error.to_string());
                    self.imports.status.failed.push(failed);
                }
            }
        }
    }

    fn start_file(&mut self, path: &std::path::Path, picked: bool) -> Result<ImportJob> {
        let Doc::Stored(store) = &self.doc else {
            return Err(AppError::state("the project has no folder"));
        };
        let mut plan = store.plan_import(path, None)?;
        let ours = |folder: &std::path::Path| folder.file_name() == Some(PICKED_FOLDER.as_ref());
        plan.take = picked && path.ancestors().any(ours);
        self.jobs += 1;
        ImportJob::start(self.jobs, plan, self.root(), self.events.sink())
    }

    /// Called on every poll: a batch that ended was seen, so the next one can begin.
    pub(crate) fn continue_importing(&mut self) {
        if self.imports.job.is_none() && self.imports.status.state != ImportState::Running {
            self.import_next();
        }
    }

    pub(crate) fn import_progress(&mut self, id: u64, done: u64, total: u64) {
        if self
            .imports
            .job
            .as_ref()
            .is_some_and(|(job, _)| job.id == id)
        {
            (self.imports.status.done, self.imports.status.total) = (done, total);
            self.changed.import = true;
        }
    }

    pub(crate) fn finish_import(
        &mut self,
        id: u64,
        result: std::result::Result<Box<ImportedFile>, String>,
    ) {
        let Some((_, path)) = self.imports.job.take_if(|(job, _)| job.id == id) else {
            // Cancelled in the last moment: the file is there and no project asks for it.
            if let (Ok(file), Doc::Stored(store)) = (result, &self.doc) {
                store.forget_import(&file.imported);
            }
            return;
        };
        let recorded = result.and_then(|file| self.record_import(*file).map_err(|e| e.to_string()));
        match recorded {
            Ok(asset) => self.imports.status.created.push(asset),
            Err(error) => self.imports.status.failed.push((path, error)),
        }
        self.import_next();
    }

    fn record_import(&mut self, file: ImportedFile) -> Result<Id> {
        let Doc::Stored(store) = &mut self.doc else {
            return Err(AppError::state("the project has no folder"));
        };
        let known = matches!(file.imported, Imported::Existing(_));
        let id = store.finish_import(file.imported)?;
        if !known {
            self.assets.insert(AssetInfo { id, ..file.info });
            self.after_asset_added();
        }
        Ok(id)
    }

    /// `{state, batch, name, files, file, fraction, created, failed}` for the interface.
    pub fn import_json(&self) -> String {
        let status = &self.imports.status;
        let state = match status.state {
            ImportState::Idle => "idle",
            ImportState::Running => "running",
            ImportState::Finished => "finished",
            ImportState::Cancelled => "cancelled",
        };
        let part = status.done as f64 / status.total.max(1) as f64;
        let before = status.file.saturating_sub(1) as f64;
        let failed = status
            .failed
            .iter()
            .map(|(path, error)| json!({ "path": path.display().to_string(), "error": error }));
        json!({
            "state": state,
            "batch": status.batch,
            "name": status.name,
            "files": status.files,
            "file": status.file,
            "fraction": ((before + part) / status.files.max(1) as f64).clamp(0.0, 1.0),
            "created": status.created.iter().map(|id| id.0).collect::<Vec<_>>(),
            "failed": failed.collect::<Vec<_>>(),
        })
        .to_string()
    }
}
