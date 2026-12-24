//! SVG files as graphics. The file is checked first, then parsed by usvg, which here never loads
//! a file, a font or a network address, then turned into nodes.

mod guard;
mod prepare;
mod read;
mod write;

#[cfg(test)]
mod tests;

pub use write::write;

use crate::{Imported, MAX_BYTES, VectorError};

/// # Errors
/// [`VectorError`]; nothing is imported then.
pub fn read(file: &[u8]) -> Result<Imported, VectorError> {
    if file.len() > MAX_BYTES {
        return Err(VectorError::TooLarge);
    }
    let text =
        std::str::from_utf8(file).map_err(|_| VectorError::NotReadable("it is not UTF-8 text"))?;
    // A byte order mark is allowed in front of the XML; the XML parser would not skip it.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let scan = guard::check(text)?;
    read::build(text, &scan)
}
