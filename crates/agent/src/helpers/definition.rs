//! Helpers are files, like skills: what one is for, which tools it gets, what it has to bring back,
//! and its instructions.
//!
//! ```text
//! ---
//! name: scout
//! description: 'Finds moments in long footage'
//! tools: get_transcript look
//! model: helper
//! drafts: no
//! limits:
//!   rounds: 20
//! result: |
//!   { "type": "object", "properties": { "found": { "type": "string" } }, "required": ["found"] }
//! ---
//! What to do …
//! ```

use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use reframe_skills::front::{self, Value as Front};
use reframe_skills::{Choices, Pack, Refusal};
use serde::Serialize;
use serde_json::Value;

use super::schema;

const MAX_BYTES: u64 = 64 * 1024;
const MAX_FILES: usize = 50;
/// No file can ask for more than this.
const MOST: Budget = Budget {
    rounds: 40,
    minutes: 15,
    tokens: 500_000,
};

/// What one task of a helper may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Budget {
    /// Times it may use tools.
    pub rounds: u32,
    pub minutes: u32,
    pub tokens: u64,
}

impl Budget {
    pub fn time(self) -> Duration {
        Duration::from_secs(u64::from(self.minutes) * 60)
    }
}

impl Default for Budget {
    fn default() -> Budget {
        Budget {
            rounds: 20,
            minutes: 5,
            tokens: 200_000,
        }
    }
}

/// Which of the user's models does the work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    Main,
    /// The one the user chose for helpers, usually a cheaper one. Without it, the main one.
    #[default]
    Helper,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Definition {
    pub name: String,
    /// When to use it, for the main agent.
    pub description: String,
    /// The names of its tools. The policy decides what it really gets.
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    pub model: Which,
    /// It edits, in a draft of its own.
    pub drafts: bool,
    pub budget: Budget,
    /// Minutes of footage below which the main agent is faster on its own.
    pub least_footage: u32,
    /// How many may be started for one request; 0 is no limit of its own.
    pub at_most: u32,
    /// The JSON Schema of what it brings back.
    pub result: Value,
    #[serde(skip)]
    pub instructions: String,
}

impl Definition {
    /// Reads a file. `name` is the file's name, if it has one.
    ///
    /// # Errors
    /// In words for whoever wrote it.
    pub fn parse(text: &str, name: Option<&str>) -> Result<Definition, String> {
        let pack = Pack::from_text(text, name).map_err(|refusal| refusal.to_string())?;
        let (front, _) = front::split(text).ok_or_else(|| Refusal::NoFront.to_string())?;
        let fields = front::parse(front);
        let list = |name: &str| match fields.get(name) {
            Some(Front::List(items)) => items.clone(),
            Some(Front::Text(text)) => {
                let items = text.split([' ', ',']).filter(|item| !item.is_empty());
                items.map(str::to_owned).collect()
            }
            _ => Vec::new(),
        };
        let word = |name: &str| match fields.get(name) {
            Some(Front::Text(text)) => Some(text.as_str()),
            _ => None,
        };
        let model = match word("model") {
            None | Some("helper") => Which::Helper,
            Some("main") => Which::Main,
            Some(_) => return Err("`model` is main or helper".to_owned()),
        };
        let drafts = match word("drafts") {
            None | Some("no" | "false") => false,
            Some("yes" | "true") => true,
            Some(_) => return Err("`drafts` is yes or no".to_owned()),
        };
        let least = word("least-footage").unwrap_or("0").parse();
        let least_footage = least.map_err(|_| "`least-footage` is a number of minutes")?;
        let at_most = word("at-most").unwrap_or("0").parse();
        let at_most = at_most.map_err(|_| "`at-most` is a number")?;
        let result = word("result").ok_or("`result` is missing: the JSON Schema of the answer")?;
        let result: Value = serde_json::from_str(result)
            .map_err(|error| format!("`result` is not JSON: {error}"))?;
        schema::is_usable(&result).map_err(|reason| format!("`result`: {reason}"))?;
        if pack.document.body.is_empty() {
            return Err("the instructions are missing".to_owned());
        }
        Ok(Definition {
            name: pack.document.name,
            description: pack.document.description,
            tools: list("tools"),
            skills: list("skills"),
            model,
            drafts,
            budget: budget(fields.get("limits"))?,
            least_footage,
            at_most,
            result,
            instructions: pack.document.body,
        })
    }
}

fn budget(limits: Option<&Front>) -> Result<Budget, String> {
    let Some(Front::Map(limits)) = limits else {
        return Ok(Budget::default());
    };
    let number = |name: &str, usual: u64, most: u64| match limits.get(name) {
        None => Ok(usual),
        Some(text) => match text.replace('_', "").parse::<u64>() {
            Ok(number) if number > 0 => Ok(number.min(most)),
            _ => Err(format!("`limits.{name}` is a number above 0")),
        },
    };
    let small = |number: u64| u32::try_from(number).unwrap_or(u32::MAX);
    let usual = Budget::default();
    Ok(Budget {
        rounds: small(number("rounds", usual.rounds.into(), MOST.rounds.into())?),
        minutes: small(number(
            "minutes",
            usual.minutes.into(),
            MOST.minutes.into(),
        )?),
        tokens: number("tokens", usual.tokens, MOST.tokens)?,
    })
}

/// A file that is no helper, or one that came with a project and is not trusted yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Left {
    pub file: String,
    pub reason: String,
    /// For [`Choices::trust`], when the user reads and trusts it. Not set for a broken file.
    pub digest: Option<String>,
}

/// The helpers an agent can call.
#[derive(Debug, Clone, Default)]
pub struct Roster {
    all: Vec<Definition>,
    left: Vec<Left>,
}

impl Roster {
    /// Those that are part of reframe.
    pub fn built_in() -> Roster {
        let mut roster = Roster::default();
        for (name, text) in super::built_in::ALL {
            match Definition::parse(text, Some(name)) {
                Ok(definition) => roster.all.push(definition),
                Err(reason) => roster.left.push(Left {
                    file: name.to_owned(),
                    reason,
                    digest: None,
                }),
            }
        }
        roster
    }

    /// # Errors
    /// When a name is there twice.
    pub fn new(all: Vec<Definition>) -> Result<Roster, String> {
        let mut roster = Roster::default();
        for definition in all {
            if roster.get(&definition.name).is_some() {
                return Err(format!("there are two helpers called {}", definition.name));
            }
            roster.all.push(definition);
        }
        Ok(roster)
    }

    /// Adds the `.md` files of the user's folder. The first of a name stays.
    #[must_use]
    pub fn with_mine(mut self, folder: &Path) -> Roster {
        self.scan(folder, None);
        self
    }

    /// Adds those of a project folder, in `.agents/helpers`: only what the user read and trusts.
    #[must_use]
    pub fn with_project(mut self, project: &Path, choices: &Choices) -> Roster {
        let hidden = project.join(".agents");
        let folder = hidden.join("helpers");
        // A project never leads out of its own folder.
        if !hidden.is_symlink() && !folder.is_symlink() {
            self.scan(&folder, Some(choices));
        }
        self
    }

    fn scan(&mut self, folder: &Path, trust: Option<&Choices>) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        let mut files: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        files.retain(|file| file.extension().is_some_and(|ending| ending == "md"));
        files.sort();
        for file in files.into_iter().take(MAX_FILES) {
            let name = file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut left = |reason: String, digest| {
                let file = name.clone();
                self.left.push(Left {
                    file,
                    reason,
                    digest,
                });
            };
            let text = match read(&file) {
                Ok(text) => text,
                Err(reason) => {
                    left(reason, None);
                    continue;
                }
            };
            let definition = match Definition::parse(&text, Some(&name)) {
                Ok(definition) => definition,
                Err(reason) => {
                    left(reason, None);
                    continue;
                }
            };
            let digest = Pack::from_text(&text, Some(&name))
                .map(|pack| pack.digest)
                .ok();
            let trusted = trust
                .is_none_or(|choices| digest.as_ref().is_some_and(|digest| choices.trusts(digest)));
            if !trusted {
                left(
                    "it came with the project and is not trusted yet".to_owned(),
                    digest,
                );
            } else if self.all.iter().any(|known| known.name == definition.name) {
                left(
                    format!("there is a helper called {} already", definition.name),
                    None,
                );
            } else {
                self.all.push(definition);
            }
        }
    }

    pub fn all(&self) -> &[Definition] {
        &self.all
    }

    pub fn left(&self) -> &[Left] {
        &self.left
    }

    pub fn get(&self, name: &str) -> Option<&Definition> {
        self.all.iter().find(|definition| definition.name == name)
    }
}

fn read(file: &Path) -> Result<String, String> {
    let about = fs::symlink_metadata(file).map_err(|error| error.kind().to_string())?;
    if !about.is_file() {
        return Err("it is a link to another place".to_owned());
    }
    let mut text = String::new();
    let opened = fs::File::open(file).map_err(|error| error.kind().to_string())?;
    let size = opened.take(MAX_BYTES + 1).read_to_string(&mut text);
    match size {
        Ok(size) if size as u64 <= MAX_BYTES => Ok(text),
        Ok(_) => Err("it is longer than 64 KB".to_owned()),
        Err(error) => Err(error.kind().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCOUT: &str = "---
name: scout
description: 'Finds: moments'
tools: look, get_transcript
limits:
  rounds: 9
  tokens: 9_000_000
result: |
  { \"type\": \"object\",
    \"properties\": { \"found\": { \"type\": \"string\" } },
    \"required\": [\"found\"] }
---
Look for it.";

    #[test]
    fn a_file_becomes_a_helper_within_our_limits() {
        let scout = Definition::parse(SCOUT, Some("scout")).unwrap();
        assert_eq!(scout.tools, ["look", "get_transcript"]);
        assert_eq!(
            (scout.model, scout.instructions.as_str()),
            (Which::Helper, "Look for it.")
        );
        let most = Budget {
            rounds: 9,
            minutes: 5,
            tokens: 500_000,
        };
        assert_eq!(scout.budget, most);
        assert_eq!(scout.result["required"][0], "found");
        for (from, to, reason) in [
            ("rounds: 9", "rounds: none", "limits.rounds"),
            ("tools:", "model: best\ntools:", "main or helper"),
            ("tools:", "drafts: 3\ntools:", "yes or no"),
            ("\"object\"", "\"text\"", "result"),
            ("result:", "answer:", "missing"),
            ("Look for it.", "", "instructions"),
            ("description:", "about:", "description"),
        ] {
            let error = Definition::parse(&SCOUT.replace(from, to), None).unwrap_err();
            assert!(error.contains(reason), "{to}: {error}");
        }
    }

    #[test]
    fn the_built_in_ones_are_whole() {
        let roster = Roster::built_in();
        assert_eq!(roster.left(), []);
        assert_eq!(roster.all().len(), super::super::built_in::ALL.len());
        let drafting = |name: &str| roster.get(name).unwrap().drafts;
        assert_eq!((drafting("scout"), drafting("drafter")), (false, true));
        let scout = roster.get("scout").unwrap();
        assert_eq!((scout.least_footage, scout.budget.rounds), (10, 24));
    }

    #[test]
    fn a_project_brings_helpers_only_with_the_users_trust() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join(".agents/helpers");
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("scout.md"), SCOUT).unwrap();
        fs::write(place.join("broken.md"), "x").unwrap();
        let mut choices = Choices::default();
        let read = |choices: &Choices| Roster::default().with_project(folder.path(), choices);
        let first = read(&choices);
        assert!(first.all().is_empty());
        assert_eq!((first.left().len(), &first.left()[0].digest), (2, &None));
        choices.trust(first.left()[1].digest.as_ref().unwrap());
        assert!(read(&choices).get("scout").is_some());
        fs::write(place.join("scout.md"), format!("{SCOUT} And more.")).unwrap();
        assert!(read(&choices).get("scout").is_none());
        // The user's own need no question, and a second one of the same name is left out.
        let mine = Roster::default().with_mine(&place);
        assert_eq!(mine.all().len(), 1);
        assert_eq!(mine.with_mine(&place).left().len(), 3);
    }
}
