//! Copies the built-in skills to where other agents look for theirs. The plan names every file
//! before one is written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::built_in;
use crate::folder::{MAIN, Pack};
use crate::mine::write;

/// In a folder many programs share, a name has to say whose it is.
const PREFIX: &str = "reframe-";
const NOTE: &str = "The tools named here come from the MCP server of the video editor reframe (`reframe mcp`, or *Let other programs edit* in its settings). Without them this skill does not apply.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    New,
    /// An older copy of ours.
    Replace,
    Same,
    /// Something of that name is there that is not ours. It is left alone.
    Taken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub path: PathBuf,
    pub text: String,
    pub change: Change,
}

/// What would happen in `folder`. Writes nothing.
pub fn plan(folder: &Path) -> Vec<Planned> {
    let copies = built_in::ALL.iter().map(|(name, text)| {
        let place = folder.join(format!("{PREFIX}{name}"));
        let text = copy_of(name, text);
        let change = match fs::symlink_metadata(&place) {
            Err(_) => Change::New,
            Ok(about) if !about.is_dir() => Change::Taken,
            Ok(_) => match Pack::read(&place) {
                Ok(pack) if !pack.document.ours => Change::Taken,
                Ok(pack) if pack.text == text => Change::Same,
                Ok(_) => Change::Replace,
                Err(_) => Change::Taken,
            },
        };
        Planned {
            path: place.join(MAIN),
            text,
            change,
        }
    });
    copies.collect()
}

/// Carries a plan out. Returns how many files were written.
pub fn install(plan: &[Planned]) -> io::Result<usize> {
    let wanted = plan
        .iter()
        .filter(|copy| matches!(copy.change, Change::New | Change::Replace));
    let mut written = 0;
    for copy in wanted {
        if let Some(folder) = copy.path.parent() {
            fs::create_dir_all(folder)?;
        }
        write(&copy.path, copy.text.as_bytes())?;
        written += 1;
    }
    Ok(written)
}

/// The skill under its longer name, and with a word about where the tools come from.
fn copy_of(name: &str, text: &str) -> String {
    let named = text.replacen(
        &format!("name: {name}\n"),
        &format!("name: {PREFIX}{name}\n"),
        1,
    );
    match named.split_once("\n---\n") {
        Some((front, body)) => format!("{front}\n---\n\n{NOTE}\n{body}"),
        None => named,
    }
}
