//! A page from elsewhere and the files it needs: from its folder, from a ZIP file, or in the page
//! itself as `data:` addresses. Nothing outside of them is opened, and nothing is loaded.

use std::collections::HashMap;
use std::io::{Cursor, Read as _};
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reframe_core::Id;
use reframe_html::clean::{Files, MAX_FOREIGN_BYTES};
use zip::ZipArchive;

use crate::error::{AppError, Result};

pub const ENDINGS: [&str; 3] = ["html", "htm", "zip"];

/// Of one picture.
pub(super) const MAX_PICTURE_BYTES: usize = 40 * 1024 * 1024;
/// Of one style sheet.
const MAX_STYLE_BYTES: usize = 4 * 1024 * 1024;
/// Of all pictures of a page, and of what a ZIP file unpacks to.
const MAX_ALL_BYTES: usize = 200 * 1024 * 1024;
const MAX_ENTRIES: usize = 2_000;

/// What the browser calls a picture that both it and the editor show.
pub(super) fn kind(file: &[u8]) -> Option<&'static str> {
    let is_webp = file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WEBP");
    match file {
        _ if file.starts_with(b"\x89PNG") => Some("image/png"),
        _ if file.starts_with(&[0xff, 0xd8]) => Some("image/jpeg"),
        _ if is_webp => Some("image/webp"),
        _ => None,
    }
}

#[derive(Default)]
enum Place {
    #[default]
    Nowhere,
    /// Its real path. Links in it may not lead out of it.
    Folder(PathBuf),
    /// By their paths in the ZIP file.
    Archive(HashMap<String, Vec<u8>>),
}

#[derive(Default)]
pub(super) struct Beside {
    place: Place,
    /// The folder of the page in a ZIP file.
    folder: String,
    pictures: Vec<Vec<u8>>,
    /// Those that were asked for, so that one picture in ten places comes in once.
    known: HashMap<String, Option<u64>>,
    bytes: usize,
}

/// Reads a page and finds what is beside it.
pub(super) fn open(path: &Path) -> Result<(String, Beside)> {
    if path.is_dir() {
        return open_file(&first_in(path)?);
    }
    let ending = path.extension().and_then(|ending| ending.to_str());
    match ending.is_some_and(|ending| ending.eq_ignore_ascii_case("zip")) {
        true => open_archive(path),
        false => open_file(path),
    }
}

fn is_html(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".html") || name.ends_with(".htm")
}

/// `index.html` before the others, and those further up before those further down.
fn best<'n>(names: impl Iterator<Item = &'n str>) -> Option<&'n str> {
    let pages = names.filter(|name| is_html(name) && !name.starts_with("__MACOSX"));
    pages.min_by_key(|name| {
        let last = name.rsplit('/').next().unwrap_or(name);
        let is_index = last.to_ascii_lowercase().starts_with("index.");
        (name.matches('/').count(), !is_index, name.to_owned())
    })
}

fn no_page() -> AppError {
    AppError::invalid("there is no HTML file in it")
}

fn first_in(folder: &Path) -> Result<PathBuf> {
    let entries = std::fs::read_dir(folder);
    let entries = entries.map_err(|error| AppError::io("opening the folder", error))?;
    let names = entries.take(MAX_ENTRIES).filter_map(|entry| {
        let entry = entry.ok()?;
        entry.file_name().into_string().ok()
    });
    let names: Vec<String> = names.collect();
    let name = best(names.iter().map(String::as_str)).ok_or_else(no_page)?;
    Ok(folder.join(name))
}

fn words(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    }
}

fn open_file(path: &Path) -> Result<(String, Beside)> {
    let html = crate::files::read(path, MAX_FOREIGN_BYTES)?;
    let folder = path.parent().and_then(|folder| folder.canonicalize().ok());
    let beside = Beside {
        place: folder.map_or(Place::Nowhere, Place::Folder),
        ..Beside::default()
    };
    Ok((words(html), beside))
}

fn open_archive(path: &Path) -> Result<(String, Beside)> {
    let broken = || AppError::invalid("the ZIP file is broken");
    let bytes = crate::files::read(path, MAX_ALL_BYTES)?;
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    if zip.len() > MAX_ENTRIES {
        return Err(AppError::invalid("there are too many files in it"));
    }
    let mut files = HashMap::new();
    // What is unpacked is counted, because a file can lie about its size.
    let mut left = MAX_ALL_BYTES as u64;
    for at in 0..zip.len() {
        let file = zip.by_index(at).map_err(|_| broken())?;
        if file.is_dir() {
            continue;
        }
        let Some(name) = file.name().ok().and_then(|name| inside("", &name)) else {
            continue;
        };
        let mut unpacked = Vec::new();
        let read = file.take(left + 1).read_to_end(&mut unpacked);
        let read = read.map_err(|_| broken())? as u64;
        left = left
            .checked_sub(read)
            .ok_or_else(|| AppError::invalid("this is too large"))?;
        files.insert(name, unpacked);
    }
    let name = best(files.keys().map(String::as_str)).ok_or_else(no_page)?;
    let name = name.to_owned();
    let html = files.remove(&name).unwrap_or_default();
    let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
    let beside = Beside {
        folder: folder.to_owned(),
        place: Place::Archive(files),
        ..Beside::default()
    };
    Ok((words(html), beside))
}

/// `%20` and the like.
fn decoded(address: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let [first, behind @ ..] = rest {
        rest = behind;
        let digits = behind.get(..2).filter(|_| *first == b'%');
        let digits = digits.and_then(|digits| std::str::from_utf8(digits).ok());
        match digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &behind[2..];
            }
            None => bytes.push(*first),
        }
    }
    String::from_utf8(bytes).ok()
}

/// The path of a file from the top, or nothing when it leads out.
fn inside(folder: &str, address: &str) -> Option<String> {
    if address.contains(['\\', ':', '\0']) {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in Path::new(address).components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn in_page(address: &str) -> Option<Vec<u8>> {
    let (head, data) = address.split_once(',')?;
    let is_picture = head.starts_with("data:image/") && head.ends_with(";base64");
    let data: String = data.split_ascii_whitespace().collect();
    is_picture.then(|| STANDARD.decode(data).ok()).flatten()
}

impl Beside {
    /// A picture by the number that the page was given for it.
    pub(super) fn picture(&self, place: Id) -> Option<&[u8]> {
        let place = usize::try_from(place.0).ok()?.checked_sub(1)?;
        self.pictures.get(place).map(Vec::as_slice)
    }

    fn read(&self, address: &str, most: usize) -> Option<Vec<u8>> {
        let plain = address.split(['?', '#']).next()?;
        let path = inside(&self.folder, &decoded(plain)?)?;
        match &self.place {
            Place::Nowhere => None,
            Place::Archive(files) => files.get(&path).filter(|file| file.len() <= most).cloned(),
            Place::Folder(folder) => {
                let file = path
                    .split('/')
                    .fold(folder.clone(), |way, part| way.join(part));
                let file = file.canonicalize().ok()?;
                let is_there = file.starts_with(folder) && file.is_file();
                is_there.then(|| crate::files::read(&file, most).ok())?
            }
        }
    }

    fn take(&mut self, address: &str) -> Option<u64> {
        let file = match address.starts_with("data:") {
            true => in_page(address)?,
            false => self.read(address, MAX_PICTURE_BYTES)?,
        };
        let bytes = self.bytes + file.len();
        if kind(&file).is_none() || bytes > MAX_ALL_BYTES {
            return None;
        }
        self.bytes = bytes;
        self.pictures.push(file);
        u64::try_from(self.pictures.len()).ok()
    }
}

impl Files for Beside {
    fn style(&mut self, address: &str) -> Option<String> {
        self.read(address, MAX_STYLE_BYTES).map(words)
    }

    fn picture(&mut self, address: &str) -> Option<u64> {
        if let Some(known) = self.known.get(address) {
            return *known;
        }
        let made = self.take(address);
        self.known.insert(address.to_owned(), made);
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leads_out_of_the_folder() {
        assert_eq!(inside("a/b", "../c.png").as_deref(), Some("a/c.png"));
        assert_eq!(inside("", "./x/./y.png").as_deref(), Some("x/y.png"));
        for bad in ["../x", "a/../../x", "/etc/hosts", "C:/x", "a\\b", "", "."] {
            assert_eq!(inside("", bad), None, "{bad}");
        }
    }

    #[test]
    fn addresses_are_read_as_browsers_do() {
        assert_eq!(decoded("a%20b%C3%A9.png").as_deref(), Some("a bé.png"));
        assert_eq!(decoded("100%.png").as_deref(), Some("100%.png"));
        assert_eq!(decoded("%ff"), None);
        assert_eq!(in_page("data:image/png;base64,AA =="), Some(vec![0]));
        assert_eq!(in_page("data:text/html;base64,AA=="), None);
    }

    #[test]
    fn the_page_itself_is_found_among_others() {
        let names = ["b/index.html", "z.html", "Index.HTML", "a.png"];
        assert_eq!(best(names.into_iter()), Some("Index.HTML"));
        assert_eq!(best(["x/a.htm", "y.txt"].into_iter()), Some("x/a.htm"));
        assert_eq!(best(["a.png"].into_iter()), None);
    }
}
