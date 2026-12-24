//! Lottie animations: `.json`, and `.lottie` archives.
//!
//! A layer becomes a group. Its transform is a group of its own, so the layer moves as one piece,
//! and its keyframes become tracks on those groups. What the program cannot show as in the file
//! is named in the notes.

mod anim;
mod archive;
mod build;
mod shapes;

use serde_json::Value;

use crate::{Imported, MAX_BYTES, MAX_NOTES, VectorError};

/// Last note when there are more than fit: a short list must not look like a complete one.
const MORE: &str = "parts of the file beyond this list are not shown as in the file";

#[derive(Default)]
pub(super) struct Notes(Vec<String>);

impl Notes {
    pub(super) fn add(&mut self, text: &str) {
        if self.0.iter().any(|note| note == text) {
            return;
        }
        if self.0.len() + 1 < MAX_NOTES {
            self.0.push(text.to_owned());
        } else if self.0.len() + 1 == MAX_NOTES {
            self.0.push(MORE.to_owned());
        }
    }

    pub(super) fn into_vec(self) -> Vec<String> {
        self.0
    }
}

/// # Errors
/// [`VectorError`]; nothing is imported then.
pub fn read(file: &[u8]) -> Result<Imported, VectorError> {
    if file.len() > MAX_BYTES {
        return Err(VectorError::TooLarge);
    }
    let mut notes = Notes::default();
    let package;
    let (json, files, animations) = if file.starts_with(b"PK\x03\x04") {
        package = archive::read(file)?;
        (
            package.animation.as_slice(),
            package.files.as_slice(),
            package.animations,
        )
    } else {
        (file, &[][..], 1)
    };
    let root: Value = serde_json::from_slice(json)
        .map_err(|_| VectorError::NotReadable("the file is not JSON"))?;
    if animations > 1 {
        notes.add("the archive has more than one animation; only the first is imported");
    }
    build::import(&root, files, notes)
}
