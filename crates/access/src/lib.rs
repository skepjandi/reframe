//! Places the user chose. In the App Sandbox of macOS a save dialog opens one file and nothing beside it,
//! and a folder dialog opens a folder until the app quits. Everywhere else nothing here makes a difference.

#[cfg(target_os = "macos")]
mod macos;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// A file, or a folder of files, that gets its name when it is complete. Until then it is `<name>.part`
/// beside it, or in a temporary folder of the same disk where the app may write only the file itself.
/// Dropped before [`Unfinished::finish`], it is deleted.
#[derive(Debug)]
pub struct Unfinished {
    part: PathBuf,
    path: PathBuf,
    folder: bool,
    /// The temporary folder around `part`.
    away: Option<PathBuf>,
    done: bool,
}

impl Unfinished {
    /// Makes an empty file.
    pub fn file(path: impl Into<PathBuf>) -> io::Result<Unfinished> {
        Unfinished::new(path.into(), false)
    }

    /// Makes an empty folder.
    pub fn folder(path: impl Into<PathBuf>) -> io::Result<Unfinished> {
        Unfinished::new(path.into(), true)
    }

    fn new(path: PathBuf, folder: bool) -> io::Result<Unfinished> {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".part");
        let make = |part: &Path| match folder {
            true => fs::create_dir(part),
            false => File::create(part).map(drop),
        };
        let beside = path.with_file_name(&name);
        let (part, away) = match make(&beside) {
            Ok(()) => (beside, None),
            Err(error) => {
                let away = is_refused(&error).then(|| temporary_folder(&path));
                let away = away.flatten().ok_or(error)?;
                let part = away.join(&name);
                make(&part).inspect_err(|_| drop(fs::remove_dir(&away)))?;
                (part, Some(away))
            }
        };
        Ok(Unfinished {
            part,
            path,
            folder,
            away,
            done: false,
        })
    }

    /// What is written to until then.
    pub fn part(&self) -> &Path {
        &self.part
    }

    /// The name it will have.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives it its name. A finished file that had it before is replaced in one step.
    pub fn finish(mut self) -> io::Result<()> {
        match fs::rename(&self.part, &self.path) {
            Err(error) if self.away.is_some() && is_refused(&error) => {
                replace(&self.part, &self.path)?;
            }
            other => other?,
        }
        self.done = true;
        Ok(())
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if !self.done {
            let _ = match self.folder {
                true => fs::remove_dir_all(&self.part),
                false => fs::remove_file(&self.part),
            };
        }
        if let Some(away) = &self.away {
            let _ = fs::remove_dir(away);
        }
    }
}

/// Writes a small file whole or not at all.
pub fn write(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    let file = Unfinished::file(path)?;
    fs::write(file.part(), data)?;
    file.finish()
}

/// EPERM, the answer of the sandbox. A folder without the right permissions answers with EACCES, and no
/// detour helps there.
fn is_refused(error: &io::Error) -> bool {
    error.raw_os_error() == Some(1)
}

#[cfg(target_os = "macos")]
pub use macos::{remember, unlock};
#[cfg(target_os = "macos")]
use macos::{replace, temporary_folder};

#[cfg(not(target_os = "macos"))]
fn temporary_folder(_near: &Path) -> Option<PathBuf> {
    None
}

#[cfg(not(target_os = "macos"))]
fn replace(_part: &Path, _path: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Whether the app may write only what the user picked in a dialog. A file beside a chosen one is refused then.
pub fn is_sandboxed() -> bool {
    cfg!(target_os = "macos") && std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
}

/// What opens `folder` again after a restart, to be given to [`unlock`]. `None` where nobody asks for it.
#[cfg(not(target_os = "macos"))]
pub fn remember(_folder: &Path) -> Option<Vec<u8>> {
    None
}

/// Opens the folder that [`remember`] was called for, until the app quits. Whether that worked.
#[cfg(not(target_os = "macos"))]
pub fn unlock(_kept: &[u8]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_file_appears_when_it_is_finished_and_an_abandoned_one_never() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        fs::write(&path, "old").unwrap();
        let file = Unfinished::file(&path).unwrap();
        assert_eq!(file.part(), dir.path().join("a.mp4.part"));
        fs::write(file.part(), "new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old");
        file.finish().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        drop(Unfinished::file(&path).unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_folder_of_files_does_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pictures");
        let folder = Unfinished::folder(&path).unwrap();
        fs::write(folder.part().join("1.png"), "1").unwrap();
        folder.finish().unwrap();
        assert!(path.join("1.png").is_file());
        let folder = Unfinished::folder(dir.path().join("more")).unwrap();
        fs::write(folder.part().join("1.png"), "1").unwrap();
        drop(folder);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_folder_that_is_not_there_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let error = Unfinished::file(dir.path().join("no/a.mp4")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    /// The sandbox of the Mac App Store, as strict as after a save dialog: one file of the folder and no other.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_sandboxed_app_writes_the_one_file_it_may() {
        const INSIDE: &str = "REFRAME_ACCESS_TEST_FILE";
        if let Some(path) = std::env::var_os(INSIDE) {
            let path = PathBuf::from(path);
            assert!(fs::write(path.with_file_name("other"), "x").is_err());
            let file = Unfinished::file(&path).unwrap();
            assert_ne!(file.part().parent(), path.parent());
            let away = file.part().parent().unwrap().to_owned();
            fs::write(file.part(), "new").unwrap();
            file.finish().unwrap();
            assert!(!away.exists());
            drop(Unfinished::file(&path).unwrap());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        for before in [None, Some("old")] {
            let path = folder.join("chosen.mp4");
            let _ = fs::remove_file(&path);
            if let Some(text) = before {
                fs::write(&path, text).unwrap();
            }
            let profile = format!(
                "(version 1)(allow default)(deny file-write* (subpath {folder:?}))(allow file-write* (literal {path:?}))"
            );
            let run = std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", &profile])
                .arg(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::a_sandboxed_app_writes_the_one_file_it_may",
                ])
                .env(INSIDE, &path)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success(), "{before:?}: {said}");
            assert!(said.contains("1 passed"), "{said}");
            assert_eq!(fs::read(&path).unwrap(), b"new");
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn nonsense_opens_nothing() {
        assert!(!unlock(b""));
        assert!(!unlock(b"no bookmark"));
    }
}
