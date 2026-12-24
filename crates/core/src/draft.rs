//! Copies of the project that somebody else works in, kept in `autosave/drafts/` so that unfinished
//! work outlives a crash. A draft holds the version it began with too: [`crate::merge`] needs both
//! to bring it back. Media is named, never copied.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::checkpoint::{failed, write_whole};
use crate::project::{MAX_PROJECT_JSON_BYTES, Project};
use crate::store::{AUTOSAVE_DIR, StoreError};

const FOLDER: &str = "drafts";
/// As many as there may be at a time.
pub const MAX_DRAFTS: usize = 8;
const MAX_NOTE_BYTES: usize = 4096;

/// What a draft is for, without its project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftNote {
    /// Names it. Of the drafts that exist, a later one has a higher number.
    pub number: u32,
    /// Who works in it.
    pub agent: String,
    /// What they were asked to do.
    pub label: String,
    /// Seconds since 1970.
    pub made_at: u64,
    pub finished: bool,
    /// One of several versions to choose from. Nobody chooses after a restart.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offered: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub note: DraftNote,
    /// The project as it was when the draft began.
    pub base: Project,
    pub project: Project,
}

fn file(root: &Path, number: u32) -> PathBuf {
    root.join(AUTOSAVE_DIR)
        .join(FOLDER)
        .join(format!("{number}.json"))
}

/// Writes the draft whole or not at all, in place of what was saved of it before.
///
/// # Errors
/// When the folder of the project cannot be written.
pub fn save(root: &Path, draft: &Draft) -> Result<(), StoreError> {
    let path = file(root, draft.note.number);
    let line = |text: serde_json::Result<String>| text.map_err(|e| failed(&path)(e.into()));
    let note = line(serde_json::to_string(&draft.note))?;
    let base = line(serde_json::to_string(&draft.base))?;
    let project = line(serde_json::to_string(&draft.project))?;
    write_whole(&path, &format!("{note}\n{base}\n{project}"))
}

/// The saved drafts, oldest first. A file that is not a whole draft is left out.
pub fn load_all(root: &Path) -> Vec<Draft> {
    let Ok(entries) = fs::read_dir(root.join(AUTOSAVE_DIR).join(FOLDER)) else {
        return Vec::new();
    };
    let mut numbers: Vec<u32> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let json = path.extension()? == "json";
            json.then(|| path.file_stem()?.to_str()?.parse().ok())?
        })
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    let drafts = numbers.into_iter().filter_map(|number| load(root, number));
    drafts.take(MAX_DRAFTS).collect()
}

fn load(root: &Path, number: u32) -> Option<Draft> {
    let most = (2 * MAX_PROJECT_JSON_BYTES + MAX_NOTE_BYTES) as u64;
    let mut text = String::new();
    let file = fs::File::open(file(root, number)).ok()?;
    file.take(most).read_to_string(&mut text).ok()?;
    let mut lines = text.splitn(3, '\n');
    let note: DraftNote = serde_json::from_str(lines.next()?).ok()?;
    let mut project = || Project::from_json(lines.next()?).ok();
    let (base, project) = (project()?, project()?);
    (note.number == number).then_some(Draft {
        note,
        base,
        project,
    })
}

/// Forgets a draft that was applied or thrown away.
///
/// # Errors
/// When its file cannot be deleted.
pub fn remove(root: &Path, number: u32) -> Result<(), StoreError> {
    let path = file(root, number);
    match fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(&path)(error)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_come_back_whole_and_broken_files_are_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        assert_eq!(load_all(root), []);
        let base = Project::untitled();
        let mut drafts = [10, 2].map(|number| {
            let mut project = base.clone();
            assert!(project.set_apart(number));
            project.name = format!("Two\nlines {number}");
            let note = DraftNote {
                number,
                agent: "writer".into(),
                label: "Captions\nin French".into(),
                made_at: 7,
                finished: number == 2,
                offered: false,
            };
            Draft {
                note,
                base: base.clone(),
                project,
            }
        });
        for draft in &drafts {
            save(root, draft).unwrap();
        }
        drafts.reverse();
        assert_eq!(load_all(root), drafts);

        let place = root.join(AUTOSAVE_DIR).join(FOLDER);
        let good = fs::read_to_string(place.join("2.json")).unwrap();
        // Cut off, under a wrong number, or no draft at all.
        fs::write(place.join("3.json"), &good[..good.len() - 9]).unwrap();
        fs::write(place.join("4.json"), &good).unwrap();
        fs::write(place.join("notes.json"), "x").unwrap();
        fs::write(place.join("5.part"), &good).unwrap();
        assert_eq!(load_all(root), drafts);
        remove(root, 2).unwrap();
        remove(root, 2).unwrap();
        assert_eq!(load_all(root), drafts[1..]);
    }
}
