//! The recent-projects list: a small JSON file in a directory the caller chooses (the app's
//! config directory). Nothing here knows where that is. A missing or damaged file reads as an
//! empty list: losing a convenience list must never stop the editor from starting.

use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::ProjectKind;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

pub const RECENT_FILE: &str = "recent-projects.json";
pub const MAX_RECENT: usize = 20;
/// A recent list larger than this is treated as damaged.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: PathBuf,
    pub name: String,
    #[serde(default)]
    pub kind: ProjectKind,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RecentFile {
    projects: Vec<RecentProject>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join(RECENT_FILE)
}

/// The list, most recent first.
pub fn load(dir: &Path) -> Vec<RecentProject> {
    let path = file(dir);
    let Ok(meta) = fs::metadata(&path) else {
        return Vec::new();
    };
    if meta.len() > MAX_FILE_BYTES {
        return Vec::new();
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut list = serde_json::from_str::<RecentFile>(&text)
        .map(|f| f.projects)
        .unwrap_or_default();
    list.truncate(MAX_RECENT);
    list
}

fn store(dir: &Path, projects: Vec<RecentProject>) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| AppError::io(dir.display().to_string(), e))?;
    let json = serde_json::to_string_pretty(&RecentFile { projects })
        .map_err(|e| AppError::invalid(e.to_string()))?;
    let target = file(dir);
    let part = dir.join(format!("{RECENT_FILE}.part"));
    fs::write(&part, json).map_err(|e| AppError::io(part.display().to_string(), e))?;
    fs::rename(&part, &target).map_err(|e| AppError::io(target.display().to_string(), e))
}

/// Moves (or puts) `path` to the front, keeping at most [`MAX_RECENT`] entries.
pub fn touch(dir: &Path, path: &Path, name: &str, kind: ProjectKind) -> Result<Vec<RecentProject>> {
    let mut list = load(dir);
    list.retain(|p| p.path != path);
    list.insert(
        0,
        RecentProject {
            path: path.to_path_buf(),
            name: name.to_owned(),
            kind,
        },
    );
    list.truncate(MAX_RECENT);
    store(dir, list.clone())?;
    Ok(list)
}

/// Removes `path`; absent paths are fine.
pub fn forget(dir: &Path, path: &Path) -> Result<Vec<RecentProject>> {
    let mut list = load(dir);
    let before = list.len();
    list.retain(|p| p.path != path);
    if list.len() != before {
        store(dir, list.clone())?;
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_empty());
        assert!(load(&dir.path().join("nope")).is_empty());
    }

    #[test]
    fn touch_orders_most_recent_first_and_deduplicates() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), Path::new("/a"), "A", ProjectKind::Video).unwrap();
        touch(dir.path(), Path::new("/b"), "B", ProjectKind::Video).unwrap();
        let list = touch(dir.path(), Path::new("/a"), "A2", ProjectKind::Video).unwrap();
        assert_eq!(
            list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["A2", "B"]
        );
        assert_eq!(load(dir.path()), list);
    }

    #[test]
    fn the_list_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..MAX_RECENT + 5 {
            touch(
                dir.path(),
                Path::new(&format!("/p{n}")),
                "p",
                ProjectKind::Video,
            )
            .unwrap();
        }
        let list = load(dir.path());
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list[0].path, Path::new(&format!("/p{}", MAX_RECENT + 4)));
    }

    #[test]
    fn forget_removes_and_ignores_unknown() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), Path::new("/a"), "A", ProjectKind::Video).unwrap();
        touch(dir.path(), Path::new("/b"), "B", ProjectKind::Video).unwrap();
        let list = forget(dir.path(), Path::new("/a")).unwrap();
        assert_eq!(list.len(), 1);
        let list = forget(dir.path(), Path::new("/zzz")).unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn damaged_files_read_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "{", "[1,2]", "{\"projects\":5}", "\u{0}\u{1}", "null"] {
            fs::write(dir.path().join(RECENT_FILE), bad).unwrap();
            assert!(load(dir.path()).is_empty(), "{bad:?}");
        }
        fs::write(
            dir.path().join(RECENT_FILE),
            vec![b' '; MAX_FILE_BYTES as usize + 1],
        )
        .unwrap();
        assert!(load(dir.path()).is_empty());
        // And a damaged file is replaced by the next touch.
        let list = touch(dir.path(), Path::new("/a"), "A", ProjectKind::Video).unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn writing_to_an_unwritable_place_is_a_typed_error() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        fs::write(&blocker, "x").unwrap();
        let error = touch(
            &blocker.join("sub"),
            Path::new("/a"),
            "A",
            ProjectKind::Video,
        )
        .unwrap_err();
        assert!(matches!(error, AppError::Io { .. }));
    }
}
