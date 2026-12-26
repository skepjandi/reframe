//! SVG files as graphics. The file is checked first, then parsed by usvg, which here never loads
//! a file, a font or a network address, then turned into nodes.

mod guard;
mod prepare;
mod read;
mod write;

#[cfg(test)]
mod tests;

pub use write::{Picture, Whole, write, write_whole, write_with_media};

use std::collections::BTreeMap;

use crate::{Imported, MAX_BYTES, VectorError};

/// The size of each picture of the project that a drawing may name, by the number of the file.
pub type Media = BTreeMap<u64, [f64; 2]>;

/// # Errors
/// [`VectorError`]; nothing is imported then.
pub fn read(file: &[u8]) -> Result<Imported, VectorError> {
    read_file(file, None)
}

/// Reads a drawing that names pictures of the project: `<image href="media:12" …>`. Such a node has the
/// real number as its `asset`, whether it is in `media` or not; that is for the caller to check.
///
/// # Errors
/// [`VectorError`]; nothing is read then.
pub fn read_with_media(file: &[u8], media: &Media) -> Result<Imported, VectorError> {
    read_file(file, Some(media))
}

fn read_file(file: &[u8], media: Option<&Media>) -> Result<Imported, VectorError> {
    if file.len() > MAX_BYTES {
        return Err(VectorError::TooLarge);
    }
    let text =
        std::str::from_utf8(file).map_err(|_| VectorError::NotReadable("it is not UTF-8 text"))?;
    // A byte order mark is allowed in front of the XML; the XML parser would not skip it.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = &guard::without_plain_doctype(text);
    let scan = guard::check(text, media.is_some())?;
    read::build(text, &scan, media)
}
