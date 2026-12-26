//! Small files of the user's own: brand kits and templates.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, Result};

/// A file name: what is left of a name when only letters and digits stay.
pub(crate) fn file_stem(name: &str, or: &str) -> String {
    let safe = |c: char| if c.is_alphanumeric() { c } else { '-' };
    let text: String = name.trim().to_lowercase().chars().map(safe).collect();
    let words: Vec<&str> = text.split('-').filter(|word| !word.is_empty()).collect();
    let stem: String = words.join("-").chars().take(60).collect();
    if stem.is_empty() { or.to_owned() } else { stem }
}

/// `path`, or the same with the first number that no file has: `Film-2.mp4`.
pub(crate) fn free_name(path: &Path) -> PathBuf {
    let part =
        |part: Option<&std::ffi::OsStr>| part.map(|text| text.to_string_lossy().into_owned());
    let stem = part(path.file_stem()).unwrap_or_default();
    let ending = part(path.extension()).map_or_else(String::new, |ending| format!(".{ending}"));
    let mut numbered = (2..).map(|n| path.with_file_name(format!("{stem}-{n}{ending}")));
    let taken = path
        .exists()
        .then(|| numbered.find(|other| !other.exists()));
    taken.flatten().unwrap_or_else(|| path.to_path_buf())
}

/// A file of at most `most` bytes.
pub(crate) fn read(path: &Path, most: usize) -> Result<Vec<u8>> {
    let shown = || path.display().to_string();
    let meta = fs::metadata(path).map_err(|e| AppError::io(shown(), e))?;
    if !meta.is_file() || meta.len() > most as u64 {
        return Err(AppError::invalid(format!(
            "{} is not a file of at most {most} bytes",
            shown()
        )));
    }
    fs::read(path).map_err(|e| AppError::io(shown(), e))
}

pub(crate) fn write(path: &Path, text: &str) -> Result<()> {
    reframe_access::write(path, text).map_err(|e| AppError::io(path.display().to_string(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_name_leaves_what_is_there() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = dir.path().join("My film.mp4");
        assert_eq!(free_name(&film), film);
        for taken in ["My film.mp4", "My film-2.mp4"] {
            fs::write(dir.path().join(taken), "").expect("written");
        }
        assert_eq!(free_name(&film), dir.path().join("My film-3.mp4"));
    }
}
