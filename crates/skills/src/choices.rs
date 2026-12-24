//! What the user decided about skills. It lives in the app's settings, never in a project.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::library::{Skill, Source, State};

const FILE: &str = "skills.json";
const MAX_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// Skills that were switched on or off, by [`Skill::id`].
    on: BTreeMap<String, bool>,
    /// Contents of project skills the user read and trusts. Another text asks again, and the same
    /// text in another project does not.
    trusted: BTreeSet<String>,
}

impl Choices {
    /// Without a readable file nothing is trusted.
    pub fn load(settings: &Path) -> Choices {
        let path = settings.join(FILE);
        let small = fs::metadata(&path).is_ok_and(|about| about.len() <= MAX_BYTES);
        let text = small.then(|| fs::read(&path).ok()).flatten();
        text.and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, settings: &Path) -> io::Result<()> {
        fs::create_dir_all(settings)?;
        let text = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        crate::mine::write(&settings.join(FILE), &text)
    }

    /// Switches a skill on or off. One of a project needs [`Choices::trust`] instead: `false` when
    /// that was asked for.
    pub fn switch(&mut self, skill: &Skill, on: bool) -> bool {
        match (skill.source, on) {
            (Source::Project, true) => return false,
            (Source::Project, false) => {
                self.trusted.remove(&skill.digest);
            }
            _ => {
                self.on.insert(skill.id(), on);
            }
        }
        true
    }

    /// The user read the text with this [`Skill::digest`] and lets the agent follow it.
    pub fn trust(&mut self, digest: &str) {
        self.trusted.insert(digest.to_owned());
    }

    pub fn trusts(&self, digest: &str) -> bool {
        self.trusted.contains(digest)
    }

    pub(crate) fn state(&self, source: Source, id: &str, digest: &str) -> State {
        if source == Source::Project {
            return if self.trusts(digest) {
                State::On
            } else {
                State::Untrusted
            };
        }
        // What other programs' users collected is rarely about video, and every line costs tokens.
        let usual = source != Source::Shared;
        if *self.on.get(id).unwrap_or(&usual) {
            State::On
        } else {
            State::Off
        }
    }
}
