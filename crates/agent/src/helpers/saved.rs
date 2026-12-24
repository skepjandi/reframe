//! What is kept of a helper, beside its conversation: one small file that is replaced whole.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::Usage;

const ENDING: &str = "json";
const MAX_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Waits for others to finish.
    Queued,
    Running,
    /// Waits for the user, who was asked something.
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl State {
    pub fn is_over(self) -> bool {
        matches!(self, State::Done | State::Failed | State::Stopped)
    }
}

/// A helper as the user sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Helper {
    /// Names it: `scout-2`.
    pub name: String,
    /// Which [`super::Definition`] it follows.
    pub agent: String,
    /// The turn of the main agent it works for. Without one, the user asked it something.
    pub turn: Option<String>,
    /// What it was asked last.
    pub task: String,
    pub state: State,
    /// Why it failed or was stopped, in fixed words.
    pub reason: Option<String>,
    pub result: Option<Value>,
    /// Its budget ran out, and the result is what it had until then.
    pub partial: bool,
    /// All it used so far.
    pub usage: Usage,
    /// In millionths of a dollar.
    pub cost: Option<u64>,
    /// The draft of the project it works in, for one that edits. It may be decided about already.
    #[serde(default)]
    pub draft: Option<u32>,
    /// Its conversation, in the same folder.
    pub conversation: Option<String>,
}

impl Helper {
    pub(super) fn save(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let path = folder.join(format!("{}.{ENDING}", self.name));
        let part = path.with_extension("part");
        let mut file = fs::File::create(&part)?;
        file.write_all(&serde_json::to_vec(self).map_err(io::Error::other)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(part, path)
    }

    /// Those of a folder. Whoever was at work when the program ended was stopped by that.
    pub(super) fn load(folder: &Path) -> Vec<Helper> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let read = |entry: fs::DirEntry| {
            let path = entry.path();
            let small = entry
                .metadata()
                .is_ok_and(|about| about.is_file() && about.len() <= MAX_BYTES);
            if !small || path.extension()? != ENDING {
                return None;
            }
            let mut helper: Helper = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            // The name leads to files.
            if path.file_stem()?.to_str()? != helper.name {
                return None;
            }
            if !helper.state.is_over() {
                helper.state = State::Stopped;
                helper.reason = Some("the program was closed".to_owned());
            }
            Some(helper)
        };
        entries.filter_map(read).collect()
    }
}
