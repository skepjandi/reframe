//! Lottie animations: `.json`, and `.lottie` archives.

use crate::{Imported, VectorError};

/// # Errors
/// [`VectorError`]; nothing is imported then.
pub fn read(_file: &[u8]) -> Result<Imported, VectorError> {
    Err(VectorError::Empty)
}
