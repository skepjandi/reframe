//! The project as it was before a turn of the agent, kept in `autosave/checkpoints/`. Undo history
//! ends with the session; these files do not, so a turn can still be taken back after a restart.
//! They hold the project's data only, never media.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::journal::crc32;
use crate::project::{MAX_PROJECT_JSON_BYTES, Project};
use crate::store::{AUTOSAVE_DIR, StoreError};

const FOLDER: &str = "checkpoints";
const MAX_COUNT: usize = 30;
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// One kept version, without the project itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Names the file. Later ones sort after earlier ones.
    pub id: String,
    pub turn: String,
    /// What the turn was asked to do.
    pub label: String,
    /// Seconds since 1970.
    pub made_at: u64,
}

pub(crate) fn failed(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        context: path.display().to_string(),
        source,
    }
}

fn folder(root: &Path) -> PathBuf {
    root.join(AUTOSAVE_DIR).join(FOLDER)
}

/// An id is a file name: only what [`save`] writes is accepted.
fn file(root: &Path, id: &str) -> Option<PathBuf> {
    let plain = id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    (plain && !id.is_empty() && id.len() <= 64).then(|| folder(root).join(format!("{id}.json")))
}

/// Writes a file whole or not at all, and its folder when there is none.
pub(crate) fn write_whole(path: &Path, text: &str) -> Result<(), StoreError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(failed(folder))?;
    }
    let part = path.with_extension("part");
    let written = fs::File::create(&part)
        .and_then(|mut out| out.write_all(text.as_bytes()).and_then(|()| out.sync_all()))
        .and_then(|()| fs::rename(&part, path));
    written.map_err(|error| {
        let _ = fs::remove_file(&part);
        failed(path)(error)
    })
}

/// Keeps `project` as it is before `turn`. The oldest versions go when there are too many.
pub(crate) fn save(
    root: &Path,
    project: &Project,
    turn: &str,
    label: &str,
) -> Result<Checkpoint, StoreError> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |since| since.as_nanos());
    let checkpoint = Checkpoint {
        id: format!("{now:024x}-{:08x}", crc32(turn.as_bytes())),
        turn: turn.to_owned(),
        label: label.chars().take(200).collect(),
        made_at: (now / 1_000_000_000) as u64,
    };
    let head = serde_json::to_string(&checkpoint).map_err(|e| failed(root)(e.into()))?;
    // The description comes first, on a line of its own, so that a list reads no project.
    let text = format!("{head}\n{}", project.to_json()?);
    write_whole(&folder(root).join(format!("{}.json", checkpoint.id)), &text)?;
    forget_oldest(root);
    Ok(checkpoint)
}

/// The kept versions, newest first. Files that are not one are left out.
pub(crate) fn list(root: &Path) -> Vec<Checkpoint> {
    let Ok(entries) = fs::read_dir(folder(root)) else {
        return Vec::new();
    };
    let head = |path: PathBuf| {
        let mut start = Vec::new();
        fs::File::open(&path)
            .ok()?
            .take(4096)
            .read_to_end(&mut start)
            .ok()?;
        let line = start.split(|b| *b == b'\n').next()?;
        let checkpoint: Checkpoint = serde_json::from_slice(line).ok()?;
        (path.file_stem()?.to_str()? == checkpoint.id).then_some(checkpoint)
    };
    let mut found: Vec<Checkpoint> = entries.flatten().filter_map(|e| head(e.path())).collect();
    found.sort_by(|a, b| b.id.cmp(&a.id));
    found
}

pub(crate) fn load(root: &Path, id: &str) -> Result<Project, StoreError> {
    let path = file(root, id).ok_or_else(|| StoreError::PathEscape(id.to_owned()))?;
    let limit = MAX_PROJECT_JSON_BYTES as u64 + 4096;
    let mut text = String::new();
    fs::File::open(&path)
        .and_then(|file| file.take(limit).read_to_string(&mut text))
        .map_err(failed(&path))?;
    let project = text.split_once('\n').map_or("", |(_, project)| project);
    Ok(Project::from_json(project)?)
}

fn forget_oldest(root: &Path) {
    let mut bytes = 0;
    for (index, checkpoint) in list(root).iter().enumerate() {
        let Some(path) = file(root, &checkpoint.id) else {
            continue;
        };
        bytes += fs::metadata(&path).map_or(0, |meta| meta.len());
        // The newest always stays: it is the way back from the turn that begins.
        if index > 0 && (index >= MAX_COUNT || bytes > MAX_TOTAL_BYTES) {
            let _ = fs::remove_file(&path);
        }
    }
}
