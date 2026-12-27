//! Reads a skill from its folder: text only, within limits, and never through a link.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::document::Document;

pub const MAIN: &str = "SKILL.md";
/// About 16,000 tokens. The format recommends less than 5,000 for the main file.
pub const MAX_FILE: u64 = 64 * 1024;
const LONG: usize = 20 * 1024;
const MAX_FILES: usize = 64;
const MAX_TOTAL: u64 = 1 << 20;
const MAX_DEPTH: usize = 4;
/// Everything in a folder, also what is not read.
const MAX_ENTRIES: usize = 1_000;
const SCRIPTS: &str = "scripts";

/// Why a folder or a text is no skill.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("it has no SKILL.md")]
    NoMain,
    #[error("it does not begin with a front matter between two lines of ---")]
    NoFront,
    #[error("it has no usable name")]
    BadName,
    #[error("it does not say what it is for: the description is missing")]
    NoDescription,
    #[error("SKILL.md is longer than 64 KB")]
    TooLong,
    #[error(
        "it holds too much: more than 64 texts, 1 MB, 1,000 files or 4 folders inside each other"
    )]
    TooMuch,
    #[error("SKILL.md is not text")]
    NotText,
    #[error("it is a link to another place")]
    Link,
    #[error("it has letters that nobody can see")]
    Hidden,
    #[error("it could not be read: {0}")]
    Unreadable(String),
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Refusal {
        Refusal::Unreadable(error.kind().to_string())
    }
}

/// A longer note that belongs to a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// From the folder of the skill, with `/`.
    pub path: String,
    pub text: String,
}

/// Everything there is to read in a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub document: Document,
    /// `SKILL.md` as it was written.
    pub text: String,
    pub files: Vec<File>,
    /// It brings programs, which are never run.
    pub scripts: bool,
    /// Names the content: another text is another skill.
    pub digest: String,
}

impl Pack {
    /// A skill that is one text.
    pub fn from_text(text: &str, folder: Option<&str>) -> Result<Pack, Refusal> {
        if text.len() as u64 > MAX_FILE {
            return Err(Refusal::TooLong);
        }
        Pack::new(text.to_owned(), Vec::new(), false, folder)
    }

    /// A skill whose files are at hand, by path.
    pub(crate) fn from_files(
        files: &BTreeMap<String, String>,
        name: &str,
    ) -> Result<Pack, Refusal> {
        let text = files.get(MAIN).ok_or(Refusal::NoMain)?;
        let total: usize = files.values().map(String::len).sum();
        if files.values().any(|text| text.len() as u64 > MAX_FILE) {
            return Err(Refusal::TooLong);
        }
        if files.len() > MAX_FILES || total as u64 > MAX_TOTAL {
            return Err(Refusal::TooMuch);
        }
        let others = files.iter().filter(|(path, _)| *path != MAIN);
        let others = others.map(|(path, text)| File {
            path: path.clone(),
            text: text.clone(),
        });
        Pack::new(text.clone(), others.collect(), false, Some(name))
    }

    fn new(
        text: String,
        files: Vec<File>,
        scripts: bool,
        folder: Option<&str>,
    ) -> Result<Pack, Refusal> {
        let mut document = Document::parse(&text, folder)?;
        if text.len() > LONG {
            let note = "it is long; put details into files of their own";
            document.notes.push(note.to_owned());
        }
        let mut hash = Sha256::new();
        let main = File {
            path: MAIN.to_owned(),
            text,
        };
        for file in std::iter::once(&main).chain(&files) {
            for part in [&file.path, &file.text] {
                hash.update((part.len() as u64).to_le_bytes());
                hash.update(part.as_bytes());
            }
        }
        let hash = hash.finalize();
        let digest = hash.iter().map(|byte| format!("{byte:02x}"));
        Ok(Pack {
            document,
            digest: digest.collect(),
            text: main.text,
            files,
            scripts,
        })
    }

    pub fn read(folder: &Path) -> Result<Pack, Refusal> {
        let main = folder.join(MAIN);
        let about = fs::symlink_metadata(&main).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Refusal::NoMain,
            _ => error.into(),
        })?;
        if !about.is_file() {
            return Err(Refusal::Link);
        }
        let text = match read_text(&main)? {
            Content::Text(text) => text,
            Content::TooLong => return Err(Refusal::TooLong),
            Content::NotText => return Err(Refusal::NotText),
        };
        let mut walk = Walk::default();
        walk.folder(folder, "", 0)?;
        walk.files.sort_by(|a, b| a.path.cmp(&b.path));
        let name = folder.file_name().and_then(|name| name.to_str());
        let mut pack = Pack::new(text, walk.files, walk.scripts, name)?;
        if walk.left > 0 {
            let left = walk.left;
            let note = format!("{left} files are left out: links, pictures, or longer than 64 KB");
            pack.document.notes.push(note);
        }
        Ok(pack)
    }
}

enum Content {
    Text(String),
    TooLong,
    NotText,
}

fn read_text(path: &Path) -> io::Result<Content> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Ok(Content::TooLong);
    }
    let text = String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'));
    Ok(text.map_or(Content::NotText, Content::Text))
}

#[derive(Default)]
struct Walk {
    files: Vec<File>,
    entries: usize,
    total: u64,
    scripts: bool,
    /// Files that are there and not offered.
    left: usize,
}

impl Walk {
    fn folder(&mut self, folder: &Path, inside: &str, depth: usize) -> Result<(), Refusal> {
        if depth > MAX_DEPTH {
            return Err(Refusal::TooMuch);
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err(Refusal::TooMuch);
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                self.left += 1;
                continue;
            };
            if name.starts_with('.') || (depth == 0 && name == MAIN) {
                continue;
            }
            // Says what the entry itself is; a link is neither a file nor a folder.
            let kind = entry.file_type()?;
            if depth == 0 && name == SCRIPTS {
                self.scripts = true;
            } else if kind.is_dir() {
                self.folder(&entry.path(), &format!("{inside}{name}/"), depth + 1)?;
            } else if !kind.is_file() {
                self.left += 1;
            } else if let Content::Text(text) = read_text(&entry.path())? {
                self.total += text.len() as u64;
                if self.files.len() == MAX_FILES || self.total > MAX_TOTAL {
                    return Err(Refusal::TooMuch);
                }
                self.files.push(File {
                    path: format!("{inside}{name}"),
                    text,
                });
            } else {
                self.left += 1;
            }
        }
        Ok(())
    }
}
