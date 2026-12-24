//! The skills in the settings: which there are, which the agent may read, and the user's own.
//! Whatever comes from a file, an address or the model is a draft first, so that nothing is saved
//! that the user has not seen.

use std::path::{Path, PathBuf};

use reframe_skills::{Choices, File, Library, Mine, Pack, Places, Skill, Source};
use serde_json::{Value, json};

const FOLDER: &str = "skills";
/// What a new skill starts with.
const EMPTY: &str = "---\nname: my-skill\ndescription: 'What it does. Use when …'\n---\n\n1. …\n";

/// A text that waits for the user to read, change and save it.
struct Draft {
    text: String,
    /// The other files of an imported folder.
    files: Vec<File>,
    /// The user's skill that is being changed.
    edits: Option<String>,
}

#[derive(Default)]
pub(crate) struct Skills {
    settings: Option<PathBuf>,
    shared: Option<PathBuf>,
    project: Option<PathBuf>,
    choices: Choices,
    library: Library,
    draft: Option<Draft>,
    /// A draft is being loaded or written.
    busy: bool,
}

type Outcome<T = ()> = Result<T, String>;

fn words(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Skills {
    pub(crate) fn set_settings(&mut self, folder: &Path) {
        self.settings = Some(folder.to_path_buf());
        self.choices = Choices::load(folder);
        self.read();
    }

    pub(crate) fn set_shared(&mut self, folder: PathBuf) {
        self.shared = Some(folder);
        self.read();
    }

    pub(crate) fn set_project(&mut self, folder: Option<&Path>) {
        self.project = folder.map(Path::to_path_buf);
        self.read();
    }

    fn read(&mut self) {
        let places = Places {
            mine: self.settings.as_ref().map(|folder| folder.join(FOLDER)),
            shared: self.shared.clone(),
            project: self.project.clone(),
        };
        self.library = Library::read(&places, &self.choices);
    }

    pub(crate) fn library(&self) -> &Library {
        &self.library
    }

    fn skill(&self, id: &str) -> Outcome<&Skill> {
        let found = self.library.all().iter().find(|skill| skill.id() == id);
        found.ok_or_else(|| "this skill is not there any more".to_owned())
    }

    fn mine(&self) -> Outcome<Mine> {
        let settings = self
            .settings
            .as_ref()
            .ok_or("there is no settings folder")?;
        Ok(Mine::new(settings.join(FOLDER)))
    }

    /// The whole text, for the user.
    pub(crate) fn show(&self, id: &str) -> Outcome<Value> {
        let skill = self.skill(id)?;
        let pack = self.library.open(skill).map_err(words)?;
        let files = pack.files.iter();
        let files: Vec<_> = files
            .map(|f| json!({ "path": f.path, "text": f.text }))
            .collect();
        Ok(json!({ "text": pack.text, "files": files, "digest": pack.digest }))
    }

    pub(crate) fn switch(&mut self, id: &str, on: bool) -> Outcome {
        let skill = self.skill(id)?.clone();
        if !self.choices.switch(&skill, on) {
            return Err("read this skill first; it came with the project".to_owned());
        }
        self.keep()
    }

    /// `digest` is that of the text the user was shown.
    pub(crate) fn trust(&mut self, id: &str, digest: &str) -> Outcome {
        self.read();
        if self.skill(id)?.digest != digest {
            return Err("this skill was changed meanwhile; read it again".to_owned());
        }
        self.choices.trust(digest);
        self.keep()
    }

    fn keep(&mut self) -> Outcome {
        let settings = self
            .settings
            .as_ref()
            .ok_or("there is no settings folder")?;
        let kept = self.choices.save(settings).map_err(words);
        self.read();
        kept
    }

    // ------------------------------------------------------------ drafts

    pub(crate) fn begin(&mut self) {
        self.set_draft(EMPTY.to_owned(), Vec::new(), None);
    }

    /// Changes one of the user's own.
    pub(crate) fn edit(&mut self, id: &str) -> Outcome {
        let skill = self.skill(id)?;
        if skill.source != Source::Mine {
            return Err("only your own skills can be changed".to_owned());
        }
        let name = skill.name.clone();
        let pack = self.library.open(skill).map_err(words)?;
        self.set_draft(pack.text, pack.files, Some(name));
        Ok(())
    }

    /// A folder with a `SKILL.md`, that file in its folder, or another file alone.
    pub(crate) fn import(&mut self, from: &Path) -> Outcome {
        let main = from.file_name().is_some_and(|name| name == "SKILL.md");
        let from = from.parent().filter(|_| main).unwrap_or(from);
        let pack = Mine::look(from).map_err(words)?;
        self.set_draft(pack.text, pack.files, None);
        Ok(())
    }

    pub(crate) fn wait(&mut self) {
        self.busy = true;
    }

    /// What was loaded from an address or written by the model.
    pub(crate) fn arrived(&mut self, text: Option<String>) {
        self.busy = false;
        if let Some(text) = text {
            self.set_draft(text, Vec::new(), None);
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy
    }

    fn set_draft(&mut self, text: String, files: Vec<File>, edits: Option<String>) {
        self.draft = Some(Draft { text, files, edits });
    }

    pub(crate) fn drop_draft(&mut self) {
        self.draft = None;
    }

    /// Saves the draft with the text as the user left it.
    pub(crate) fn save(&mut self, text: &str, replace: bool) -> Outcome<String> {
        let mine = self.mine()?;
        let draft = self.draft.as_mut().ok_or("there is no draft")?;
        // Kept also when it is refused, so that nothing typed is lost.
        text.clone_into(&mut draft.text);
        let name = match &draft.edits {
            Some(name) => mine.edit(name, text),
            None => Pack::from_text(text, None)
                .map_err(Into::into)
                .and_then(|mut pack| {
                    pack.files.clone_from(&draft.files);
                    mine.save(&pack, replace)
                }),
        };
        let name = name.map_err(words)?;
        self.draft = None;
        self.read();
        Ok(name)
    }

    pub(crate) fn delete(&mut self, id: &str) -> Outcome {
        let skill = self.skill(id)?;
        if skill.source != Source::Mine {
            return Err("only your own skills can be deleted".to_owned());
        }
        self.mine()?.delete(&skill.name).map_err(words)?;
        self.read();
        Ok(())
    }

    pub(crate) fn json(&self) -> Value {
        let list = self.library.all().iter().map(|skill| {
            json!({
                "id": skill.id(),
                "call": self.library.call_name(skill),
                "name": skill.name,
                "source": skill.source,
                "description": skill.description,
                "state": skill.state,
                "manual": skill.manual,
                "scripts": skill.scripts,
                "notes": skill.notes,
            })
        });
        json!({
            "list": list.collect::<Vec<_>>(),
            "refused": self.library.refused(),
            "busy": self.busy,
            "draft": self.draft.as_ref().map(|draft| json!({
                "text": draft.text,
                "files": draft.files.iter().map(|file| &file.path).collect::<Vec<_>>(),
                "edits": draft.edits,
            })),
        })
    }
}
