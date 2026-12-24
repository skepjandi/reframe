//! The user's own skills: written in reframe, imported, or saved from a conversation. Whoever calls
//! this has shown the whole text to the user first.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::folder::{MAIN, Pack, Refusal};

#[derive(Debug, thiserror::Error)]
pub enum MineError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("you have a skill {0} already")]
    Exists(String),
    #[error("there is no skill {0} of yours")]
    Unknown(String),
    #[error("the skill could not be saved: {0}")]
    Io(#[from] io::Error),
}

/// Writes a file whole or not at all.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut file = fs::File::create(&part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&part, path)
}

/// The folder that holds them.
#[derive(Debug, Clone)]
pub struct Mine {
    folder: PathBuf,
}

impl Mine {
    pub fn new(folder: impl Into<PathBuf>) -> Mine {
        Mine {
            folder: folder.into(),
        }
    }

    /// Reads a skill to import: a folder with a `SKILL.md`, or such a file alone.
    pub fn look(from: &Path) -> Result<Pack, Refusal> {
        if from.is_dir() {
            return Pack::read(from);
        }
        let about = fs::metadata(from)?;
        if about.len() > crate::folder::MAX_FILE {
            return Err(Refusal::TooLong);
        }
        let bytes = fs::read(from)?;
        Pack::from_text(
            &String::from_utf8(bytes).map_err(|_| Refusal::NotText)?,
            None,
        )
    }

    /// Saves what [`Mine::look`] or [`Pack::from_text`] read. Only texts are written, no programs.
    /// Returns the name of the skill.
    pub fn save(&self, pack: &Pack, replace: bool) -> Result<String, MineError> {
        let name = &pack.document.name;
        let folder = self.folder.join(name);
        let exists = folder.symlink_metadata().is_ok();
        if exists && !replace {
            return Err(MineError::Exists(name.clone()));
        }
        fs::create_dir_all(&self.folder)?;
        // Everything next to the old one first, so that a crash leaves one of the two whole.
        let fresh = self.folder.join(format!(".{name}.new"));
        let old = self.folder.join(format!(".{name}.old"));
        for leftover in [&fresh, &old] {
            remove(leftover)?;
        }
        fs::create_dir(&fresh)?;
        write(&fresh.join(MAIN), pack.text.as_bytes())?;
        for file in &pack.files {
            let path = fresh.join(&file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            write(&path, file.text.as_bytes())?;
        }
        if exists {
            fs::rename(&folder, &old)?;
        }
        fs::rename(&fresh, &folder)?;
        remove(&old)?;
        Ok(name.clone())
    }

    /// Changes the text of a skill and keeps its other files. With another name in the text it
    /// becomes another skill, and the one before stays.
    pub fn edit(&self, name: &str, text: &str) -> Result<String, MineError> {
        let mut pack = Pack::from_text(text, None)?;
        let before = self.place(name)?;
        pack.files = Pack::read(&before)?.files;
        let same = pack.document.name == name;
        self.save(&pack, same)
    }

    pub fn delete(&self, name: &str) -> Result<(), MineError> {
        Ok(remove(&self.place(name)?)?)
    }

    /// The folder of a skill that is there. A name is one plain part of a path.
    fn place(&self, name: &str) -> Result<PathBuf, MineError> {
        let plain = name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let folders = entries.map(|entry| entry.path());
        // The folder of an imported skill may be called differently.
        let mut folders = folders.filter(|folder| plain && !hidden(folder));
        let found =
            folders.find(|folder| Pack::read(folder).is_ok_and(|pack| pack.document.name == name));
        found.ok_or_else(|| MineError::Unknown(name.chars().take(80).collect()))
    }
}

fn hidden(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default();
    name.to_string_lossy().starts_with('.')
}

/// Removes a folder, or a link without what it leads to. Nothing there is fine.
fn remove(folder: &Path) -> io::Result<()> {
    match folder.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(about) if about.is_dir() => fs::remove_dir_all(folder),
        Ok(_) => fs::remove_file(folder).or_else(|_| fs::remove_dir(folder)),
    }
}
