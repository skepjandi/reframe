//! Skills that other people wrote for many programs. They are part of reframe as they were when a
//! person read them here, in one file; a newer one of these files can be loaded between two versions
//! of the app. `cargo xtask skills` makes it from `community/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::folder::{Pack, Refusal};
use crate::mine::write;

/// Where the newest one is. Apps that are out there ask for exactly this file: it cannot move.
pub const ADDRESS: &str =
    "https://raw.githubusercontent.com/skepjandi/reframe/main/crates/skills/community.json";
pub const MAX_BYTES: usize = 4 << 20;
pub const FORMAT: u32 = 1;
const MAX_SKILLS: usize = 40;
/// In the app's settings folder.
const FILE: &str = "community-skills.json";

static BUNDLED: LazyLock<Community> =
    LazyLock::new(|| Community::parse(include_str!("../community.json")).unwrap_or_default());

/// One skill and where it is from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    /// `owner/name` on GitHub.
    pub repository: String,
    /// The version it was copied from.
    pub commit: String,
    pub license: String,
    /// The text of the licence, which has to go along with every copy.
    pub notice: String,
    /// By path, `SKILL.md` among them.
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Community {
    pub format: u32,
    /// Counts up with every change.
    pub revision: u64,
    pub skills: Vec<Entry>,
}

#[derive(Debug, thiserror::Error)]
pub enum CommunityError {
    #[error("the collection of skills is damaged: {0}")]
    Damaged(String),
    #[error("the newest skills need a newer version of reframe")]
    Newer,
    #[error("the skill {0} cannot be used: {1}")]
    Refused(String, Refusal),
    #[error("the skills could not be saved: {0}")]
    Io(#[from] io::Error),
}

impl Community {
    /// Reads a whole collection, or nothing of it.
    ///
    /// # Errors
    /// When a part of it is not as it should be.
    pub fn parse(text: &str) -> Result<Community, CommunityError> {
        #[derive(Deserialize)]
        struct Head {
            format: u32,
        }
        let damaged = |error: &dyn std::fmt::Display| CommunityError::Damaged(error.to_string());
        if text.len() > MAX_BYTES {
            return Err(damaged(&"it is too large"));
        }
        let head: Head = serde_json::from_str(text).map_err(|error| damaged(&error))?;
        if head.format != FORMAT {
            return Err(CommunityError::Newer);
        }
        let community: Community = serde_json::from_str(text).map_err(|error| damaged(&error))?;
        if community.skills.len() > MAX_SKILLS {
            return Err(damaged(&"it has too many skills"));
        }
        let mut names = BTreeSet::new();
        for entry in &community.skills {
            entry.check()?;
            if !names.insert(&entry.name) {
                return Err(damaged(&format!("{} is there twice", entry.name)));
            }
        }
        Ok(community)
    }

    /// The one that came with this version of the app.
    pub fn bundled() -> &'static Community {
        &BUNDLED
    }

    /// The newer one of what came with the app and what was loaded since.
    pub fn current(settings: Option<&Path>) -> Community {
        let kept = settings.and_then(|folder| {
            let path = folder.join(FILE);
            let small = fs::metadata(&path).is_ok_and(|about| about.len() <= MAX_BYTES as u64);
            let text = small.then(|| fs::read_to_string(&path).ok()).flatten()?;
            Community::parse(&text).ok()
        });
        kept.filter(|kept| kept.revision > BUNDLED.revision)
            .unwrap_or_else(|| BUNDLED.clone())
    }

    /// Takes over a collection that was loaded, when it is newer. Returns the names of the skills
    /// that are new, changed or gone; none when there was nothing newer.
    ///
    /// # Errors
    /// When it is damaged or cannot be saved. What was there before stays in use.
    pub fn update(settings: &Path, text: &str) -> Result<Vec<String>, CommunityError> {
        let next = Community::parse(text)?;
        let before = Community::current(Some(settings));
        if next.revision <= before.revision {
            return Ok(Vec::new());
        }
        fs::create_dir_all(settings)?;
        write(&settings.join(FILE), text.as_bytes())?;
        Ok(before.changes(&next))
    }

    /// The names of the skills that are not the same in both.
    pub fn changes(&self, next: &Community) -> Vec<String> {
        let texts = |community: &Community| -> BTreeMap<String, BTreeMap<String, String>> {
            let skills = community.skills.iter();
            skills
                .map(|entry| (entry.name.clone(), entry.files.clone()))
                .collect()
        };
        let (old, new) = (texts(self), texts(next));
        let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        names
            .into_iter()
            .filter(|name| old.get(*name) != new.get(*name))
            .cloned()
            .collect()
    }
}

impl Entry {
    fn check(&self) -> Result<(), CommunityError> {
        let refused = |refusal| CommunityError::Refused(self.name.clone(), refusal);
        let pack = self.pack().map_err(refused)?;
        if pack.document.name != self.name {
            return Err(refused(Refusal::BadName));
        }
        let hidden = self.files.values().any(|text| text.contains(is_hidden));
        if hidden {
            return Err(refused(Refusal::Hidden));
        }
        Ok(())
    }

    pub(crate) fn pack(&self) -> Result<Pack, Refusal> {
        Pack::from_files(&self.files, &self.name)
    }
}

/// Letters that a person who reads the text does not see, and a model does.
fn is_hidden(letter: char) -> bool {
    matches!(letter,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
        || letter.is_control() && !matches!(letter, '\n' | '\r' | '\t')
}
