//! The `.lottie` archive: a zip file with one animation and its pictures.
//!
//! Names are checked before anything is read. The bytes read are counted against the file limit,
//! so a file that lies about its sizes cannot unpack to more than that.

use std::io::{Cursor, Read};

use serde_json::Value;
use zip::ZipArchive;

use crate::{MAX_BYTES, VectorError};

/// Most entries an archive may hold.
const MAX_ENTRIES: usize = 256;

pub(super) struct Package {
    pub animation: Vec<u8>,
    pub files: Vec<(String, Vec<u8>)>,
    pub animations: usize,
}

pub(super) fn read(bytes: &[u8]) -> Result<Package, VectorError> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| VectorError::NotReadable("the archive is broken"))?;
    if zip.len() > MAX_ENTRIES {
        return Err(VectorError::TooMuch("the archive has too many files"));
    }
    let names = zip
        .file_names()
        .map(|name| name.map(|name| name.into_owned()));
    let names: Result<Vec<String>, _> = names.collect();
    let names = names.map_err(|_| VectorError::NotReadable("the archive is broken"))?;
    if names.iter().any(|name| leaves(name)) {
        return Err(VectorError::Refused(
            "a file in the archive has a path that leaves it",
        ));
    }
    let animations: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with("animations/") && name.ends_with(".json"))
        .collect();

    let mut budget = MAX_BYTES as u64;
    let manifest = if names.iter().any(|name| name == "manifest.json") {
        let raw = take(&mut zip, "manifest.json", &mut budget)?;
        serde_json::from_slice::<Value>(&raw).ok()
    } else {
        None
    };
    // The manifest names the animation to show; without it, the first animation file is used.
    let named = manifest
        .as_ref()
        .and_then(|manifest| manifest.get("animations"))
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .and_then(|entry| entry.get("id"))
        .and_then(Value::as_str)
        .map(|id| format!("animations/{id}.json"))
        .filter(|name| names.contains(name));
    let chosen = named
        .or_else(|| animations.first().map(|name| (*name).clone()))
        .ok_or(VectorError::NotReadable("the archive has no animation"))?;

    let animation = take(&mut zip, &chosen, &mut budget)?;
    let mut files = Vec::new();
    for name in names.iter().filter(|name| name.starts_with("images/")) {
        let bytes = take(&mut zip, name, &mut budget)?;
        files.push((name.clone(), bytes));
    }
    Ok(Package {
        animation,
        files,
        animations: animations.len(),
    })
}

/// Names that point outside the archive, or that some systems read as a drive or a folder up.
fn leaves(name: &str) -> bool {
    name.starts_with('/')
        || name.contains('\\')
        || name.contains(':')
        || name.split('/').any(|part| part == "..")
}

/// Reads one file, and takes its size from the budget that is left.
fn take(
    zip: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    budget: &mut u64,
) -> Result<Vec<u8>, VectorError> {
    let broken = || VectorError::NotReadable("a file in the archive is broken");
    let file = zip.by_name(name).map_err(|_| broken())?;
    if file.size() > *budget {
        return Err(VectorError::TooLarge);
    }
    let mut out = Vec::new();
    file.take(*budget + 1)
        .read_to_end(&mut out)
        .map_err(|_| broken())?;
    let read = out.len() as u64;
    if read > *budget {
        return Err(VectorError::TooLarge);
    }
    *budget -= read;
    Ok(out)
}
