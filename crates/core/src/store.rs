//! The project folder on disk: `project.json`, `media/`, `autosave/journal.log`.
//!
//! [`ProjectStore`] is the editing session: it holds the [`Project`], its undo [`History`] and the
//! autosave [`Journal`], applies operations through them, saves atomically and refuses anything
//! that would reach outside the folder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use crate::analysis::{ANALYSIS_DIR, AnalysisKey, INDEX_DIR};
use crate::apply::apply;
use crate::checkpoint::{self, Checkpoint};
use crate::facts::AssetFacts;
use crate::font::{Embedding, embedding};
use crate::history::{History, HistoryLimits, Step};
use crate::import::{self, ImportError, ImportPlan, Imported};
use crate::journal::{self, Journal, Logged, crc32};
use crate::op::{Applied, OpError, Operation};
use crate::origin::{Entered, Origin};
use crate::project::{
    AssetKind, FORMAT_VERSION, Id, MAX_PROJECT_JSON_BYTES, Made, Project, ProjectError,
};

pub const PROJECT_FILE: &str = "project.json";
/// Small thumbnail for the recent-projects list, disposable and copied with a project.
pub const PROJECT_POSTER: &str = "cache/project-poster.jpg";
pub const MEDIA_DIR: &str = "media";
pub const AUTOSAVE_DIR: &str = "autosave";
pub const JOURNAL_FILE: &str = "journal.log";
pub const LOCK_FILE: &str = ".reframe.lock";

/// Default cap on one imported file.
pub const DEFAULT_MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
    #[error("{0} is not a reframe project folder (no {PROJECT_FILE})")]
    NotAProject(PathBuf),
    #[error("a project already exists in {0}")]
    AlreadyExists(PathBuf),
    #[error("the project is open in another process")]
    Locked,
    #[error("path {0:?} leaves the project folder")]
    PathEscape(String),
    #[error("{0} is not a regular file")]
    NotAFile(PathBuf),
    #[error("{0} is not a font that can be read")]
    NotAFont(PathBuf),
    #[error(
        "the licence of the font {0} does not allow a copy in the project; install it on each computer instead"
    )]
    FontLicence(PathBuf),
    #[error("{path} is {size} bytes; the import limit is {limit}")]
    TooLarge {
        path: PathBuf,
        size: u64,
        limit: u64,
    },
    #[error("cannot tell what kind of media {0:?} is")]
    UnknownMediaType(String),
    #[error("unsaved edits from a crashed session are waiting; recover or discard them first")]
    RecoveryPending,
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Op(#[from] OpError),
    #[error(transparent)]
    Import(#[from] ImportError),
}

fn io_error(context: impl Into<String>) -> impl FnOnce(io::Error) -> StoreError {
    let context = context.into();
    move |source| StoreError::Io { context, source }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMedia {
    pub asset: Id,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenReport {
    /// Assets whose files are not in `media/`. The clips using them are kept.
    pub missing_media: Vec<MissingMedia>,
    /// The format version the file had, if it was older and was upgraded in memory.
    pub migrated_from: Option<u32>,
    /// Journal operations waiting to be replayed by [`ProjectStore::recover`].
    pub recoverable_ops: usize,
    /// The journal ended in a damaged record.
    pub journal_damaged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecoveryReport {
    pub applied: usize,
    pub journal_damaged: bool,
    /// The journal held an operation that no longer applied; replay stopped there.
    pub stopped_early: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct StoreLimits {
    pub max_import_bytes: u64,
    pub history: HistoryLimits,
}

impl Default for StoreLimits {
    fn default() -> Self {
        StoreLimits {
            max_import_bytes: DEFAULT_MAX_IMPORT_BYTES,
            history: HistoryLimits::default(),
        }
    }
}

pub struct ProjectStore {
    folder: PathBuf,
    root: PathBuf,
    project: Project,
    history: History,
    journal: Option<Journal>,
    base_crc: u32,
    /// The format the file on disk still has, when it was upgraded in memory.
    older_format: Option<u32>,
    pending: Option<Vec<Logged>>,
    dirty: bool,
    limits: StoreLimits,
    // Held for its advisory lock; released when the store drops.
    _lock: File,
}

fn media_kind(name: &str) -> Option<AssetKind> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "mp4" | "mov" | "m4v" | "mkv" | "webm" | "avi" | "mts" | "m2ts" | "3gp" => AssetKind::Video,
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "aiff" | "aif" => {
            AssetKind::Audio
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" => {
            AssetKind::Image
        }
        "cube" => AssetKind::Lut,
        "ttf" | "otf" | "ttc" => AssetKind::Font,
        _ => return None,
    })
}

/// File systems cap a name at 255 bytes; the rest is for the `-N` suffix and the extension.
const MAX_STEM_BYTES: usize = 180;

fn sanitize(stem: &str) -> String {
    // Separators and the characters Windows refuses, plus `%` (a pattern in FFmpeg image names).
    let unsafe_name = |c: char| {
        c.is_control()
            || matches!(
                c,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '%'
            )
    };
    let mut limited = String::new();
    for c in stem.trim_start_matches(['.', ' ']).chars() {
        let c = if unsafe_name(c) { '_' } else { c };
        if limited.len() + c.len_utf8() > MAX_STEM_BYTES {
            break;
        }
        limited.push(c);
    }
    let name = limited.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "media".to_owned()
    } else {
        name.to_owned()
    }
}

fn sync_dir(dir: &Path) {
    // Directory fsync is only meaningful (and only possible) on Unix; elsewhere the rename is
    // already durable enough and failure here must not fail the save.
    #[cfg(unix)]
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>, StoreError> {
    let file = File::open(path).map_err(io_error(path.display().to_string()))?;
    let size = file
        .metadata()
        .map_err(io_error(path.display().to_string()))?
        .len();
    if size > limit as u64 {
        return Err(StoreError::Project(ProjectError::TooLarge(size as usize)));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error(path.display().to_string()))?;
    Ok(bytes)
}

fn acquire_lock(folder: &Path) -> Result<File, StoreError> {
    let path = folder.join(LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(io_error(path.display().to_string()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(StoreError::Locked),
        Err(fs::TryLockError::Error(source)) => Err(StoreError::Io {
            context: path.display().to_string(),
            source,
        }),
    }
}

/// Saves working the copy's media out again; what cannot be copied is made when it is needed.
fn copy_made(root: &Path, name: &str, folder: &Path) {
    let Ok(entries) = fs::read_dir(root.join(name)) else {
        return;
    };
    let to = folder.join(name);
    if fs::create_dir_all(&to).is_err() {
        return;
    }
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::copy(entry.path(), to.join(entry.file_name()));
        }
    }
}
fn copy_made_file(root: &Path, name: &str, folder: &Path) {
    let source = root.join(name);
    if !source
        .parent()
        .and_then(|parent| fs::symlink_metadata(parent).ok())
        .is_some_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
        || !fs::symlink_metadata(&source).is_ok_and(|metadata| metadata.file_type().is_file())
    {
        return;
    }
    let destination = folder.join(name);
    let Some(parent) = destination.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err()
        || !fs::symlink_metadata(parent)
            .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
    {
        return;
    }
    let _ = fs::copy(source, destination);
}

fn media_file(root: &Path, relative: &str) -> Result<Option<PathBuf>, StoreError> {
    let escape = || StoreError::PathEscape(relative.to_owned());
    crate::project::validate_asset_path(relative).map_err(|_| escape())?;
    let media_root = root.join(MEDIA_DIR);
    let media_canon = match fs::canonicalize(&media_root) {
        Ok(path) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(media_root.display().to_string())(e)),
    };
    if !media_canon.starts_with(root) {
        return Err(escape());
    }
    let mut target = root.to_path_buf();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => target.push(part),
            _ => return Err(escape()),
        }
    }
    match fs::canonicalize(&target) {
        Ok(real) if real.starts_with(&media_canon) => Ok(Some(real)),
        Ok(_) => Err(escape()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // A dangling symlink is not "missing": it points somewhere we did not choose.
            if fs::symlink_metadata(&target).is_ok() {
                Err(escape())
            } else {
                Ok(None)
            }
        }
        Err(e) => Err(io_error(target.display().to_string())(e)),
    }
}

impl ProjectStore {
    /// Lists immediate child directories containing a regular `project.json`, sorted by path.
    pub fn list_projects(directory: &Path) -> Result<Vec<PathBuf>, StoreError> {
        let mut projects = Vec::new();
        for entry in fs::read_dir(directory).map_err(io_error(directory.display().to_string()))? {
            let entry = entry.map_err(io_error(directory.display().to_string()))?;
            if entry
                .file_type()
                .map_err(io_error(entry.path().display().to_string()))?
                .is_dir()
                && fs::symlink_metadata(entry.path().join(PROJECT_FILE))
                    .is_ok_and(|metadata| metadata.file_type().is_file())
            {
                projects.push(entry.path());
            }
        }
        projects.sort();
        Ok(projects)
    }

    /// Duplicates a validated project and its present media through a sibling staging folder.
    pub fn duplicate_project(source: &Path, target: &Path) -> Result<(), StoreError> {
        if target.exists() {
            return Err(StoreError::AlreadyExists(target.to_path_buf()));
        }
        let (source_store, _) = Self::open(source)?;
        if source_store.pending.is_some() {
            return Err(StoreError::RecoveryPending);
        }
        let mut staging_name = target.as_os_str().to_os_string();
        staging_name.push(format!(".part-{}", std::process::id()));
        let staging = PathBuf::from(staging_name);
        fs::create_dir(&staging).map_err(io_error(staging.display().to_string()))?;
        let result = (|| {
            drop(source_store.copy_to(&staging)?);
            drop(source_store);
            fs::rename(&staging, target).map_err(io_error(target.display().to_string()))
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        result
    }

    /// Saves the project as it is now, unsaved edits and undo history included, into `folder` (new
    /// or without a project) together with its present media. This store and its files stay as they
    /// are; a failure leaves none of the copied files behind.
    pub fn copy_to(&self, folder: &Path) -> Result<ProjectStore, StoreError> {
        let mut copy = Self::copy_of(&self.root, &self.project, folder)?;
        copy.history = self.history.clone();
        Ok(copy)
    }

    /// Makes a project of its own from `project`, whose media are in the folder `root`, and copies
    /// those media. It needs no open project, so it can run beside one.
    pub fn copy_of(
        root: &Path,
        project: &Project,
        folder: &Path,
    ) -> Result<ProjectStore, StoreError> {
        // The paths of media are compared with it, and those have no links in them.
        let root = &fs::canonicalize(root).map_err(io_error(root.display().to_string()))?;
        if folder.join(PROJECT_FILE).exists() {
            return Err(StoreError::AlreadyExists(folder.to_path_buf()));
        }
        let existed = folder.exists();
        let mut copied = Vec::new();
        let mut copy = || {
            for asset in &project.assets {
                let Some(source) = media_file(root, &asset.path)? else {
                    continue;
                };
                let destination = folder.join(&asset.path);
                if destination.exists() {
                    return Err(StoreError::AlreadyExists(destination));
                }
                if let Some(parent) = destination.parent() {
                    fs::create_dir_all(parent).map_err(io_error(parent.display().to_string()))?;
                }
                copied.push(destination.clone());
                fs::copy(&source, &destination)
                    .map_err(io_error(destination.display().to_string()))?;
            }
            let copy = Self::create(folder, project.clone())?;
            copy_made(root, ANALYSIS_DIR, folder);
            copy_made(root, INDEX_DIR, folder);
            copy_made_file(root, PROJECT_POSTER, folder);
            Ok(copy)
        };
        match copy() {
            Ok(store) => Ok(store),
            Err(error) => {
                if existed {
                    for file in copied {
                        let _ = fs::remove_file(file);
                    }
                } else {
                    let _ = fs::remove_dir_all(folder);
                }
                Err(error)
            }
        }
    }

    /// Deletes a project folder only after validating it and acquiring its exclusive project lock.
    pub fn delete_project(folder: &Path) -> Result<(), StoreError> {
        let metadata =
            fs::symlink_metadata(folder).map_err(io_error(folder.display().to_string()))?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(StoreError::NotAProject(folder.to_path_buf()));
        }
        let (store, _) = Self::open(folder)?;
        let root = store.root.clone();
        fs::remove_dir_all(&root).map_err(io_error(root.display().to_string()))?;
        drop(store);
        Ok(())
    }

    /// Create a new project folder holding `project`.
    pub fn create(folder: &Path, project: Project) -> Result<ProjectStore, StoreError> {
        project.validate()?;
        if folder.join(PROJECT_FILE).exists() {
            return Err(StoreError::AlreadyExists(folder.to_path_buf()));
        }
        fs::create_dir_all(folder.join(MEDIA_DIR))
            .map_err(io_error(folder.display().to_string()))?;
        fs::create_dir_all(folder.join(AUTOSAVE_DIR))
            .map_err(io_error(folder.display().to_string()))?;
        let root = fs::canonicalize(folder).map_err(io_error(folder.display().to_string()))?;
        let lock = acquire_lock(&root)?;
        let mut store = ProjectStore {
            folder: folder.to_path_buf(),
            root,
            project,
            history: History::new(HistoryLimits::default()),
            journal: None,
            base_crc: 0,
            older_format: None,
            pending: None,
            dirty: true,
            limits: StoreLimits::default(),
            _lock: lock,
        };
        store.save()?;
        Ok(store)
    }

    /// Open and validate a project folder. Missing media files are reported, never dropped, and
    /// leftover autosave data is reported for [`ProjectStore::recover`].
    pub fn open(folder: &Path) -> Result<(ProjectStore, OpenReport), StoreError> {
        let file = folder.join(PROJECT_FILE);
        if !file.is_file() {
            return Err(StoreError::NotAProject(folder.to_path_buf()));
        }
        let root = fs::canonicalize(folder).map_err(io_error(folder.display().to_string()))?;
        let lock = acquire_lock(&root)?;
        let media = root.join(MEDIA_DIR);
        if fs::canonicalize(&media).is_ok_and(|media| media.starts_with(&root)) {
            import::remove_stale_parts(&media)?;
        }
        let bytes = read_limited(&file, MAX_PROJECT_JSON_BYTES)?;
        let text =
            std::str::from_utf8(&bytes).map_err(|e| ProjectError::Malformed(e.to_string()))?;
        let project = Project::from_json(text)?;
        let migrated_from = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| v.get("format_version").and_then(serde_json::Value::as_u64))
            .filter(|v| *v < u64::from(FORMAT_VERSION))
            .map(|v| v as u32);
        let mut report = OpenReport {
            migrated_from,
            ..OpenReport::default()
        };
        let base_crc = crc32(&bytes);
        let mut store = ProjectStore {
            folder: folder.to_path_buf(),
            root,
            project,
            history: History::new(HistoryLimits::default()),
            journal: None,
            base_crc,
            older_format: migrated_from,
            pending: None,
            dirty: false,
            limits: StoreLimits::default(),
            _lock: lock,
        };
        for asset in &store.project.assets {
            match store.resolve_media(&asset.path)? {
                Some(_) => {}
                None => report.missing_media.push(MissingMedia {
                    asset: asset.id,
                    path: asset.path.clone(),
                }),
            }
        }
        let journal_path = store.journal_path();
        if journal_path.exists() {
            let contents = journal::read(&journal_path).map_err(io_error("autosave journal"))?;
            report.journal_damaged = contents.damaged;
            if contents.base_crc == Some(base_crc) && !contents.ops.is_empty() {
                report.recoverable_ops = contents.ops.len();
                store.pending = Some(contents.ops);
            }
        }
        Ok((store, report))
    }

    pub fn set_limits(&mut self, limits: StoreLimits) {
        self.limits = limits;
        self.history = History::new(limits.history);
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Edits since the last save.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn journal_path(&self) -> PathBuf {
        self.root.join(AUTOSAVE_DIR).join(JOURNAL_FILE)
    }

    /// Resolve an asset path under `media/` to a real file inside the project, or `None` if the
    /// file is absent. Syntax errors and any route outside the folder (including through
    /// symlinks) are [`StoreError::PathEscape`].
    pub fn resolve_media(&self, relative: &str) -> Result<Option<PathBuf>, StoreError> {
        media_file(&self.root, relative)
    }

    /// Adopts the undo history of a scratch project that has just gained a folder: saving the
    /// same document somewhere must not erase what the user can still undo.
    pub fn adopt_history(&mut self, history: History) {
        self.history = history;
    }

    /// Apply an operation, record it for undo and in the autosave journal. `gesture` merges
    /// consecutive operations of one drag or scrub into a single undo step.
    pub fn apply(
        &mut self,
        op: Operation,
        entered: impl Into<Entered>,
    ) -> Result<Applied, StoreError> {
        if self.pending.is_some() {
            return Err(StoreError::RecoveryPending);
        }
        let entered = entered.into();
        let origin = entered.origin.clone();
        let applied = self.history.apply(&mut self.project, op.clone(), entered)?;
        if !applied.changes.is_empty() {
            self.dirty = true;
            self.log(&op, &origin)?;
        }
        Ok(applied)
    }

    /// Keeps the project as it is before `turn` of the agent changes it.
    pub fn checkpoint(&self, turn: &str, label: &str) -> Result<Checkpoint, StoreError> {
        checkpoint::save(&self.root, &self.project, turn, label)
    }

    /// The kept versions, newest first.
    pub fn checkpoints(&self) -> Vec<Checkpoint> {
        checkpoint::list(&self.root)
    }

    /// A kept version, to look at.
    pub fn checkpoint_project(&self, id: &str) -> Result<Project, StoreError> {
        checkpoint::load(&self.root, id)
    }

    pub fn undo(&mut self) -> Result<Option<Step>, StoreError> {
        let step = self.history.undo(&mut self.project)?;
        self.after_step(step)
    }

    pub fn redo(&mut self) -> Result<Option<Step>, StoreError> {
        let step = self.history.redo(&mut self.project)?;
        self.after_step(step)
    }

    fn after_step(&mut self, step: Option<Step>) -> Result<Option<Step>, StoreError> {
        if let Some(step) = &step {
            self.dirty = true;
            self.log(&step.op, &Origin::default())?;
        }
        Ok(step)
    }

    fn log(&mut self, op: &Operation, origin: &Origin) -> Result<(), StoreError> {
        let path = self.journal_path();
        let context = || "autosave journal".to_owned();
        if self.journal.is_none() {
            fs::create_dir_all(self.root.join(AUTOSAVE_DIR)).map_err(io_error(context()))?;
            let journal = Journal::create(&path, self.base_crc).map_err(io_error(context()))?;
            self.journal = Some(journal);
        }
        match self.journal.as_mut() {
            Some(journal) => journal.append(op, origin).map_err(io_error(context())),
            None => Ok(()),
        }
    }

    /// Replay the operations of a crashed session on top of the saved project. Applied
    /// operations are not added to undo history. Replay stops at the first operation that fails.
    pub fn recover(&mut self) -> Result<RecoveryReport, StoreError> {
        let mut report = RecoveryReport::default();
        let Some(ops) = self.pending.take() else {
            return Ok(report);
        };
        let contents = journal::read(&self.journal_path()).map_err(io_error("autosave journal"))?;
        report.journal_damaged = contents.damaged;
        let mut working = self.project.clone();
        for op in &ops {
            if apply(&mut working, op.op.clone()).is_err() {
                report.stopped_early = true;
                break;
            }
            report.applied += 1;
        }
        self.project = working;
        self.dirty = report.applied > 0;
        // Keep the journal: it still describes the saved file plus these operations, so further
        // edits append to it and a second crash recovers everything.
        if report.applied > 0 {
            let journal =
                Journal::append_to(&self.journal_path()).map_err(io_error("autosave journal"))?;
            self.journal = Some(journal);
        }
        Ok(report)
    }

    /// Throw away a crashed session's journal, or this session's when its unsaved edits are being
    /// abandoned: the next open then finds the saved project and nothing to recover.
    pub fn discard_recovery(&mut self) -> Result<(), StoreError> {
        self.pending = None;
        self.journal = None;
        match fs::remove_file(self.journal_path()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_error("autosave journal")(e)),
        }
    }

    /// Write `project.json` atomically (`.part`, fsync, rename, fsync of the folder) and start a
    /// fresh journal. A crash at any point leaves either the old or the new file, never a mix.
    pub fn save(&mut self) -> Result<(), StoreError> {
        if self.pending.is_some() {
            return Err(StoreError::RecoveryPending);
        }
        let json = self.project.to_json()?;
        let target = self.root.join(PROJECT_FILE);
        let part = self.root.join(format!("{PROJECT_FILE}.part"));
        let context = |p: &Path| p.display().to_string();
        self.keep_older_file(&target)?;
        {
            use std::io::Write;
            let mut file = File::create(&part).map_err(io_error(context(&part)))?;
            file.write_all(json.as_bytes())
                .map_err(io_error(context(&part)))?;
            file.sync_all().map_err(io_error(context(&part)))?;
        }
        fs::rename(&part, &target).map_err(io_error(context(&target)))?;
        sync_dir(&self.root);
        self.older_format = None;
        self.base_crc = crc32(json.as_bytes());
        fs::create_dir_all(self.root.join(AUTOSAVE_DIR)).map_err(io_error("autosave"))?;
        self.journal = Some(
            Journal::create(&self.journal_path(), self.base_crc)
                .map_err(io_error("autosave journal"))?,
        );
        self.dirty = false;
        Ok(())
    }

    /// Before the first save in a newer format, copies the file as the older version wrote it to
    /// `project.v<n>.json`, which that version can still open. A copy that exists is never touched.
    fn keep_older_file(&self, current: &Path) -> Result<(), StoreError> {
        let Some(version) = self.older_format else {
            return Ok(());
        };
        let copy = self.root.join(format!("project.v{version}.json"));
        if copy.exists() {
            return Ok(());
        }
        let part = self.root.join(format!("project.v{version}.json.part"));
        let context = |p: &Path| p.display().to_string();
        // Windows flushes only a file that is open for writing, which `fs::copy` does not leave.
        let mut from = File::open(current).map_err(io_error(context(current)))?;
        File::create(&part)
            .and_then(|mut to| {
                std::io::copy(&mut from, &mut to)?;
                to.sync_all()
            })
            .map_err(io_error(context(&part)))?;
        fs::rename(&part, &copy).map_err(io_error(context(&copy)))
    }

    /// Copy or clone a media file into `media/` under a collision-safe name and register it as an
    /// asset (one undoable operation). If an asset of the same kind already holds the same bytes,
    /// that asset is reused and nothing is written. The source is never modified.
    pub fn import_media(&mut self, source: &Path) -> Result<Id, StoreError> {
        self.import_media_as(source, None)
    }

    /// Notes what was read from an asset's file. Not an edit: nothing to undo, and the project does
    /// not count as changed. The next save writes it. Facts that are not valid are not noted.
    pub fn record_facts(&mut self, asset: Id, facts: AssetFacts) {
        if facts.validate().is_ok()
            && let Some(asset) = self.project.assets.iter_mut().find(|a| a.id == asset)
        {
            asset.facts = Some(facts);
        }
    }

    /// Points a clip's setting at its new measurement. Not an edit, like
    /// [`ProjectStore::record_facts`]: it can be measured again at any time.
    pub fn record_analysis(&mut self, clip: Id, key: AnalysisKey) {
        self.project.record_analysis(clip, key);
    }

    /// The kind of media a file name's extension stands for, if any.
    pub fn media_kind(source: &Path) -> Option<AssetKind> {
        media_kind(source.file_name()?.to_str()?)
    }

    /// Checks an import without changing the project: the file, its kind, the size limit, and the
    /// existing assets it may repeat. The plan's byte work runs without the store (see
    /// [`ImportPlan::run`]); [`ProjectStore::finish_import`] then records the result.
    pub fn plan_import(
        &self,
        source: &Path,
        kind: Option<AssetKind>,
    ) -> Result<ImportPlan, StoreError> {
        let meta = fs::metadata(source).map_err(io_error(source.display().to_string()))?;
        if !meta.is_file() {
            return Err(StoreError::NotAFile(source.to_path_buf()));
        }
        if meta.len() > self.limits.max_import_bytes {
            return Err(StoreError::TooLarge {
                path: source.to_path_buf(),
                size: meta.len(),
                limit: self.limits.max_import_bytes,
            });
        }
        let file_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| StoreError::UnknownMediaType(source.display().to_string()))?;
        let kind = kind
            .or_else(|| media_kind(file_name))
            .ok_or_else(|| StoreError::UnknownMediaType(file_name.to_owned()))?;
        if kind == AssetKind::Font {
            let data = fs::read(source).map_err(io_error(source.display().to_string()))?;
            match embedding(&data) {
                Some(Embedding::Allowed) => {}
                Some(Embedding::Forbidden) => {
                    return Err(StoreError::FontLicence(source.to_path_buf()));
                }
                None => return Err(StoreError::NotAFont(source.to_path_buf())),
            }
        }
        let media_dir = self.root.join(MEDIA_DIR);
        fs::create_dir_all(&media_dir).map_err(io_error(media_dir.display().to_string()))?;
        let media_canon =
            fs::canonicalize(&media_dir).map_err(io_error(media_dir.display().to_string()))?;
        if !media_canon.starts_with(&self.root) {
            return Err(StoreError::PathEscape(MEDIA_DIR.to_owned()));
        }
        let stem = sanitize(
            Path::new(file_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("media"),
        );
        let extension = Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let mut candidates = Vec::new();
        for asset in &self.project.assets {
            let Some(path) = self.resolve_media(&asset.path)? else {
                continue;
            };
            let existing = fs::metadata(&path).map_err(io_error(path.display().to_string()))?;
            if existing.is_file() && existing.len() == meta.len() {
                candidates.push((path, asset.id, asset.kind));
            }
        }
        Ok(ImportPlan {
            source: source.to_path_buf(),
            media_dir: media_canon,
            kind,
            take: false,
            stem,
            extension,
            size: meta.len(),
            max_bytes: self.limits.max_import_bytes,
            candidates,
        })
    }

    /// Records an import that [`ImportPlan::run`] finished. Reusing an existing asset changes
    /// nothing. A new file becomes an asset in one undoable operation; if the project refuses it,
    /// the file is removed again.
    pub fn finish_import(&mut self, imported: Imported) -> Result<Id, StoreError> {
        self.finish(imported, None)
    }

    fn finish(&mut self, imported: Imported, made: Option<Made>) -> Result<Id, StoreError> {
        let (kind, name) = match imported {
            Imported::Existing(id) => return Ok(id),
            Imported::New { kind, name, .. } => (kind, name),
        };
        let path = format!("{MEDIA_DIR}/{name}");
        match self.apply(Operation::ImportAsset { kind, path, made }, None) {
            Ok(applied) => {
                applied
                    .created
                    .first()
                    .copied()
                    .ok_or(StoreError::Op(OpError::Invalid(
                        "the import created no asset",
                    )))
            }
            Err(error) => {
                let _ = fs::remove_file(self.root.join(MEDIA_DIR).join(&name));
                Err(error)
            }
        }
    }

    /// The operation that records a finished import, for whoever does more in the same step. `None`: the
    /// project has the file already.
    pub fn registration(imported: &Imported) -> Option<Operation> {
        match imported {
            Imported::Existing(_) => None,
            Imported::New { kind, name, .. } => Some(Operation::ImportAsset {
                kind: *kind,
                path: format!("{MEDIA_DIR}/{name}"),
                made: None,
            }),
        }
    }

    /// Deletes the file of an import that was given up after it was done.
    pub fn forget_import(&self, imported: &Imported) {
        if let Imported::New { name, .. } = imported {
            let path = format!("{MEDIA_DIR}/{name}");
            if self.project.assets.iter().all(|asset| asset.path != path) {
                let _ = fs::remove_file(self.root.join(path));
            }
        }
    }

    /// [`ProjectStore::import_media`] for a caller that looked inside the file: `kind` overrides
    /// what the extension says (an `.mp4` can hold only sound).
    pub fn import_media_as(
        &mut self,
        source: &Path,
        kind: Option<AssetKind>,
    ) -> Result<Id, StoreError> {
        let plan = self.plan_import(source, kind)?;
        let imported = plan.run(&mut |_, _| import::Step::Continue)?;
        self.finish_import(imported)
    }

    /// Imports a file that a service generated, with that noted.
    pub fn import_made(
        &mut self,
        source: &Path,
        kind: AssetKind,
        made: Made,
    ) -> Result<Id, StoreError> {
        let plan = self.plan_import(source, Some(kind))?;
        let imported = plan.run(&mut |_, _| import::Step::Continue)?;
        self.finish(imported, Some(made))
    }
}
