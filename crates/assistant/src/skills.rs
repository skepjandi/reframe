//! The skills in the settings: which there are, which the agent may read, and the user's own.
//! Whatever comes from a file, an address or the model is a draft first, so that nothing is saved
//! that the user has not seen.

use std::path::{Path, PathBuf};

use reframe_skills::{Choices, Community, File, Library, Mine, Pack, Places, Skill, Source};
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
    /// Newer community skills are being looked for.
    updating: bool,
    /// What the last look for them changed, by name.
    updated: Option<Vec<String>>,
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
            settings: self.settings.clone(),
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
        let mut files: Vec<_> = files
            .map(|f| json!({ "path": f.path, "text": f.text }))
            .collect();
        if let Some(notice) = self.library.notice(skill) {
            files.push(json!({ "path": "LICENSE", "text": notice }));
        }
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

    pub(crate) fn is_updating(&self) -> bool {
        self.updating
    }

    pub(crate) fn look_for_newer(&mut self) {
        self.updating = true;
        self.updated = None;
    }

    /// Newer community skills, or why there are none. Says whether the agent's skills changed.
    pub(crate) fn newer_arrived(&mut self, text: Outcome<String>) -> Outcome<bool> {
        self.updating = false;
        let settings = self
            .settings
            .as_ref()
            .ok_or("there is no settings folder")?;
        let changed = Community::update(settings, &text?).map_err(words)?;
        self.read();
        let any = !changed.is_empty();
        self.updated = Some(changed);
        Ok(any)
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
                "origin": skill.origin,
                "license": skill.license,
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
            "updating": self.updating,
            "updated": self.updated,
            "draft": self.draft.as_ref().map(|draft| json!({
                "text": draft.text,
                "files": draft.files.iter().map(|file| &file.path).collect::<Vec<_>>(),
                "edits": draft.edits,
            })),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "community/cinetic-studio";

    fn state(skills: &Skills) -> Value {
        let list = skills.json()["list"].as_array().cloned().unwrap();
        let found = list.into_iter().find(|skill| skill["id"] == ID);
        found.unwrap()["state"].clone()
    }

    #[test]
    fn newer_community_skills_are_used_and_stay_as_the_user_switched_them() {
        let folder = tempfile::tempdir().unwrap();
        let mut skills = Skills::default();
        skills.set_settings(folder.path());
        assert_eq!(state(&skills), "on");
        let files = skills.show(ID).unwrap()["files"].clone();
        let files = files.as_array().unwrap();
        let notice = files.last().unwrap();
        assert_eq!(notice["path"], "LICENSE");
        assert!(notice["text"].as_str().unwrap().contains("Leonxlnx"));
        skills.switch(ID, false).unwrap();

        let mut next = Community::bundled().clone();
        next.revision += 1;
        let entry = next.skills.iter_mut().find(|e| e.name == "cinetic-studio");
        let text = entry.unwrap().files.get_mut("SKILL.md").unwrap();
        text.push_str("\nNEWER\n");
        let next = serde_json::to_string(&next).unwrap();
        skills.look_for_newer();
        assert_eq!(skills.json()["updating"], true);
        assert_eq!(skills.newer_arrived(Ok(next.clone())), Ok(true));
        assert_eq!(skills.json()["updated"], json!(["cinetic-studio"]));
        assert_eq!(state(&skills), "off");
        let shown = |skills: &Skills| skills.show(ID).unwrap()["text"].to_string();
        assert!(shown(&skills).contains("NEWER"));

        // The same again is no change, and a failure leaves what was there.
        assert_eq!(skills.newer_arrived(Ok(next)), Ok(false));
        assert_eq!(skills.json()["updated"], json!([]));
        assert!(skills.newer_arrived(Err("offline".to_owned())).is_err());
        assert!(skills.newer_arrived(Ok("<html>".to_owned())).is_err());
        assert_eq!(skills.json()["updating"], false);
        let mut later = Skills::default();
        later.set_settings(folder.path());
        assert!(shown(&later).contains("NEWER"));
    }
}
