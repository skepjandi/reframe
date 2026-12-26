//! The project library: the one folder that holds every project on a device without folders to
//! choose from. A phone has no usable folder dialog, and an app's own storage can move between
//! versions, so there the projects are found by looking and not from remembered paths.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use reframe_core::ProjectKind;
use reframe_core::store::{PROJECT_FILE, ProjectStore};

use crate::error::Result;
use crate::recent::RecentProject;

const MAX_NAME_CHARS: usize = 60;

/// A folder in `library` for a project called `name` that nothing uses yet.
pub fn free_folder(library: &Path, name: &str) -> PathBuf {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c))
        .take(MAX_NAME_CHARS)
        .collect();
    let stem = match clean.trim().trim_start_matches('.') {
        "" => "Untitled",
        stem => stem,
    };
    let mut folder = library.join(stem);
    let mut n = 1u32;
    while folder.exists() {
        n += 1;
        folder = library.join(format!("{stem} {n}"));
    }
    folder
}

/// The projects in `library`, last saved first.
pub fn list(library: &Path) -> Result<Vec<RecentProject>> {
    #[derive(Deserialize)]
    struct Named {
        name: String,
        #[serde(default)]
        kind: ProjectKind,
    }
    let mut found: Vec<(SystemTime, RecentProject)> = ProjectStore::list_projects(library)?
        .into_iter()
        .map(|path| {
            let file = path.join(PROJECT_FILE);
            let saved = fs::metadata(&file)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            // A damaged project is listed under its folder's name; opening it says what is wrong.
            let named = File::open(&file).ok();
            let named = named
                .and_then(|f| serde_json::from_reader::<_, Named>(BufReader::new(f)).ok())
                .unwrap_or_else(|| Named {
                    name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    kind: ProjectKind::Video,
                });
            let Named { name, kind } = named;
            (saved, RecentProject { path, name, kind })
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    Ok(found.into_iter().map(|(_, project)| project).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_safe_and_never_reused() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(free_folder(dir.path(), "Trip"), dir.path().join("Trip"));
        fs::create_dir(dir.path().join("Trip")).unwrap();
        assert_eq!(free_folder(dir.path(), "Trip"), dir.path().join("Trip 2"));
        for hostile in ["", "..", "../..", "/", "\u{0}", "...", " "] {
            assert_eq!(
                free_folder(dir.path(), hostile).parent(),
                Some(dir.path()),
                "{hostile:?}"
            );
        }
        assert_eq!(free_folder(dir.path(), "../x"), dir.path().join("x"));
    }
}
