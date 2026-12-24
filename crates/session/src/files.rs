//! Small files of the user's own: brand kits and templates.

use std::fs;
use std::path::Path;

use crate::error::{AppError, Result};

/// A file name: what is left of a name when only letters and digits stay.
pub(crate) fn file_stem(name: &str, or: &str) -> String {
    let safe = |c: char| if c.is_alphanumeric() { c } else { '-' };
    let text: String = name.trim().to_lowercase().chars().map(safe).collect();
    let words: Vec<&str> = text.split('-').filter(|word| !word.is_empty()).collect();
    let stem: String = words.join("-").chars().take(60).collect();
    if stem.is_empty() { or.to_owned() } else { stem }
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
    let part = path.with_extension("part");
    fs::write(&part, text).map_err(|e| AppError::io(part.display().to_string(), e))?;
    fs::rename(&part, path).map_err(|e| AppError::io(path.display().to_string(), e))
}
