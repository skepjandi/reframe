//! The skills of all places, and which of them an agent may read.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::built_in;
use crate::choices::Choices;
use crate::folder::{Pack, Refusal};

/// Skill folders of one place. More are left out, which is said.
const MAX_SKILLS: usize = 200;

/// Where a skill comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Written or imported by the user in reframe.
    Mine,
    /// Came with the project that is open. Somebody else may have written it.
    Project,
    /// Part of reframe.
    BuiltIn,
    /// `~/.agents/skills`, which many agents share.
    Shared,
}

impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Source::Mine => "mine",
            Source::Project => "project",
            Source::BuiltIn => "built-in",
            Source::Shared => "shared",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    On,
    Off,
    /// The user has not read it. No word of it may reach a model.
    Untrusted,
}

/// What is known about a skill without its instructions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    pub source: Source,
    pub name: String,
    pub description: String,
    pub state: State,
    /// Only the user starts it.
    pub manual: bool,
    /// The tools it says it uses.
    pub tools: Vec<String>,
    /// It brings programs, which reframe does not run.
    pub scripts: bool,
    pub license: Option<String>,
    pub compatibility: Option<String>,
    /// Mistakes that were forgiven.
    pub notes: Vec<String>,
    pub digest: String,
    #[serde(skip)]
    folder: Option<PathBuf>,
}

impl Skill {
    /// Names it among all skills: two places can have one of the same name.
    pub fn id(&self) -> String {
        id(self.source, &self.name)
    }
}

fn id(source: Source, name: &str) -> String {
    format!("{}/{name}", source.id())
}

/// A folder that looks like a skill and is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refused {
    pub source: Source,
    pub folder: String,
    pub reason: String,
}

/// Where to look. A place that is not there has no skills.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The user's own, in the app's settings: [`crate::Mine`].
    pub mine: Option<PathBuf>,
    /// `~/.agents/skills`, on desktop.
    pub shared: Option<PathBuf>,
    /// The folder of the open project.
    pub project: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotFound {
    #[error("there is no skill {0:?}")]
    Unknown(String),
    #[error("more than one skill has this name; choose one of {}", .0.join(", "))]
    Several(Vec<String>),
}

/// All skills as they were when it was read. Clones are cheap enough to hand to an agent.
#[derive(Debug, Clone, Default)]
pub struct Library {
    skills: Vec<Skill>,
    refused: Vec<Refused>,
}

impl Library {
    /// Only what is part of reframe.
    pub fn built_in() -> Library {
        Library::read(&Places::default(), &Choices::default())
    }

    /// Reads all places again.
    pub fn read(places: &Places, choices: &Choices) -> Library {
        let mut library = Library::default();
        for (folder, text) in built_in::ALL {
            match Pack::from_text(text, Some(folder)) {
                Ok(pack) => library.add(Source::BuiltIn, pack, None, choices),
                Err(refusal) => library.refuse(Source::BuiltIn, folder, &refusal),
            }
        }
        if let Some(folder) = &places.mine {
            library.scan(Source::Mine, folder, choices);
        }
        if let Some(folder) = &places.shared {
            library.scan(Source::Shared, folder, choices);
        }
        if let Some(project) = &places.project {
            let hidden = project.join(".agents");
            let folder = hidden.join("skills");
            // A project never leads out of its own folder.
            if !hidden.is_symlink() && !folder.is_symlink() {
                library.scan(Source::Project, &folder, choices);
            }
        }
        library
            .skills
            .sort_by(|a, b| (a.source, &a.name).cmp(&(b.source, &b.name)));
        library
    }

    fn scan(&mut self, source: Source, place: &Path, choices: &Choices) {
        let Ok(entries) = fs::read_dir(place) else {
            return;
        };
        let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        folders.sort();
        let mut count = 0;
        for folder in folders {
            let name = folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let link = folder.is_symlink();
            if name.starts_with('.') || !folder.is_dir() && !link {
                continue;
            }
            if link && source == Source::Project {
                self.refuse(source, &name, &Refusal::Link);
                continue;
            }
            count += 1;
            if count > MAX_SKILLS {
                self.refuse(source, &name, &Refusal::TooMuch);
                break;
            }
            match Pack::read(&folder) {
                // A copy that `install` made for other agents; the original is here already.
                Ok(pack) if pack.document.ours && source == Source::Shared => {}
                Ok(pack) => self.add(source, pack, Some(folder), choices),
                Err(refusal) => self.refuse(source, &name, &refusal),
            }
        }
    }

    fn refuse(&mut self, source: Source, folder: &str, refusal: &Refusal) {
        self.refused.push(Refused {
            source,
            folder: folder.to_owned(),
            reason: refusal.to_string(),
        });
    }

    fn add(&mut self, source: Source, pack: Pack, folder: Option<PathBuf>, choices: &Choices) {
        let document = pack.document;
        let id = id(source, &document.name);
        if self
            .skills
            .iter()
            .any(|skill| skill.source == source && skill.name == document.name)
        {
            self.refused.push(Refused {
                source,
                folder: folder.map(|f| f.display().to_string()).unwrap_or_default(),
                reason: format!(
                    "another folder of this place has the skill {} already",
                    document.name
                ),
            });
            return;
        }
        self.skills.push(Skill {
            state: choices.state(source, &id, &pack.digest),
            source,
            name: document.name,
            description: document.description,
            manual: document.manual,
            tools: document.tools,
            scripts: pack.scripts,
            license: document.license,
            compatibility: document.compatibility,
            notes: document.notes,
            digest: pack.digest,
            folder,
        });
    }

    /// Every skill, also those that are off: for the settings, never for a model.
    pub fn all(&self) -> &[Skill] {
        &self.skills
    }

    pub fn refused(&self) -> &[Refused] {
        &self.refused
    }

    /// Those an agent may read.
    pub fn usable(&self) -> impl Iterator<Item = &Skill> {
        self.skills.iter().filter(|skill| skill.state == State::On)
    }

    /// The usable ones among `names`, for a helper that is given only some.
    #[must_use]
    pub fn only(&self, names: &[String]) -> Library {
        let skills = self
            .usable()
            .filter(|skill| names.contains(&skill.name) || names.contains(&skill.id()));
        Library {
            skills: skills.cloned().collect(),
            refused: Vec::new(),
        }
    }

    /// How a skill is called: by its name, or its id when another one has the same name.
    pub fn call_name(&self, skill: &Skill) -> String {
        let same = self
            .usable()
            .filter(|other| other.name == skill.name)
            .count();
        if same > 1 {
            skill.id()
        } else {
            skill.name.clone()
        }
    }

    /// A usable skill by name or id.
    pub fn find(&self, name: &str) -> Result<&Skill, NotFound> {
        let name = name.trim().trim_start_matches('/');
        let found: Vec<&Skill> = self
            .usable()
            .filter(|skill| skill.name == name || skill.id() == name)
            .collect();
        match found.as_slice() {
            [] => Err(NotFound::Unknown(name.chars().take(80).collect())),
            [one] => Ok(one),
            several => Err(NotFound::Several(
                several.iter().map(|skill| skill.id()).collect(),
            )),
        }
    }

    /// The whole text of a skill, also of one that is not trusted: for showing it to the user.
    ///
    /// # Errors
    /// When it is gone, or not the same any more: what the user trusted is what the agent reads.
    pub fn open(&self, skill: &Skill) -> Result<Pack, Refusal> {
        let pack = match &skill.folder {
            Some(folder) => Pack::read(folder)?,
            None => {
                let found = built_in::ALL.iter().find(|(name, _)| *name == skill.name);
                let (name, text) = found.ok_or(Refusal::NoMain)?;
                Pack::from_text(text, Some(name))?
            }
        };
        if skill.source == Source::Project && pack.digest != skill.digest {
            return Err(Refusal::Unreadable("it was changed meanwhile".to_owned()));
        }
        Ok(pack)
    }
}
