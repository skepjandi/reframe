//! Templates: those that come with reframe, the user's own as files in the config directory, and the
//! controls of the graphics made from them. A template file may come from anyone, so
//! [`Template::parse`] reads it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::clip::ClipKind;
use reframe_core::graphic::control::{Control, ControlKind};
use reframe_core::template::{MAX_TEMPLATE_BYTES, Template, template, template_ids};
use reframe_core::{Id, Operation, Ticks};
use serde_json::{Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::files::{self, file_stem};
use crate::state::EditorState;

const FOLDER: &str = "templates";
const MAX_OWN: usize = 200;
const OWN: &str = "own:";
/// A picture with this name is the logo of the brand kit, unless another one is given.
const LOGO: &str = "logo";

fn read(path: &Path) -> Result<Template> {
    let data = files::read(path, MAX_TEMPLATE_BYTES)?;
    Template::parse(&data).map_err(|e| AppError::invalid(format!("{}: {e}", path.display())))
}

fn to_text(template: &Template) -> Result<String> {
    serde_json::to_string_pretty(template).map_err(|e| AppError::invalid(e.to_string()))
}

/// Controls as a list for people and agents, with what they stand at.
pub fn shown_controls(controls: &[(Control, Value)]) -> Value {
    let shown = |(control, value): &(Control, Value)| {
        let mut out = json!({
            "name": control.name,
            "value": value,
            "fact": control.fact,
        });
        let kind = match &control.kind {
            ControlKind::Text {} => "text",
            ControlKind::List {} => "list",
            ControlKind::Number { min, max } => {
                out["min"] = json!(min);
                out["max"] = json!(max);
                "number"
            }
            ControlKind::Color {} => "color",
            ControlKind::Image {} => "image",
            ControlKind::Toggle {} => "toggle",
            ControlKind::Choice { options } => {
                out["options"] = options.iter().map(|o| o.name.as_str()).collect();
                "choice"
            }
            ControlKind::Table {} => "table",
        };
        out["kind"] = kind.into();
        out
    };
    controls.iter().map(shown).collect()
}

fn listed(id: &str, template: &Template, own: bool) -> Value {
    json!({
        "id": id,
        "name": template.name,
        "description": template.description,
        "own": own,
        "duration": template.duration.0,
        "controls": shown_controls(&template.graphic.controls_now()),
    })
}

impl EditorState {
    fn template_folder(&self) -> Option<PathBuf> {
        Some(self.config_dir.as_ref()?.join(FOLDER))
    }

    fn own_templates(&self) -> Vec<(String, Template)> {
        let folder = self.template_folder();
        let Some(entries) = folder.and_then(|dir| fs::read_dir(dir).ok()) else {
            return Vec::new();
        };
        let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
        let paths = paths.filter(|path| path.extension().is_some_and(|e| e == "json"));
        let mut own: Vec<(String, Template)> = paths
            .take(MAX_OWN)
            .filter_map(|path| {
                let id = format!("{OWN}{}", path.file_stem()?.to_str()?);
                Some((id, read(&path).ok()?))
            })
            .collect();
        own.sort_by(|a, b| (&a.1.name, &a.0).cmp(&(&b.1.name, &b.0)));
        own
    }

    /// The file of one of the user's templates. Only names from the list lead to a file.
    fn own_template(&self, id: &str) -> Result<PathBuf> {
        let missing = || AppError::missing("there is no such template");
        let stem = id.strip_prefix(OWN).ok_or_else(missing)?;
        if stem != file_stem(stem, "template") {
            return Err(missing());
        }
        let path = self.template_folder().ok_or_else(missing)?;
        let path = path.join(format!("{stem}.json"));
        path.is_file().then_some(path).ok_or_else(missing)
    }

    pub(crate) fn find_template(&self, id: &str) -> Result<Template> {
        match template(id) {
            Some(template) => Ok(template),
            None => read(&self.own_template(id)?),
        }
    }

    /// All templates with their controls: those that come with reframe, then the user's own.
    pub fn templates(&self) -> Value {
        let included = template_ids().filter_map(|id| Some(listed(id, &template(id)?, false)));
        let own = self.own_templates();
        let own = own.iter().map(|(id, template)| listed(id, template, true));
        json!({ "templates": included.chain(own).collect::<Vec<_>>() })
    }

    /// Adds a graphic from a template, over everything at that time.
    pub fn add_template(
        &mut self,
        id: &str,
        values: &serde_json::Map<String, Value>,
        track: Option<Id>,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let template = self.find_template(id)?;
        self.put_template(template, values, track, start, duration)
    }

    pub fn put_template(
        &mut self,
        template: Template,
        values: &serde_json::Map<String, Value>,
        track: Option<Id>,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let given = values
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()));
        let mut values: BTreeMap<String, Value> = given.collect();
        let logo = self.project().brand.as_ref().and_then(|b| b.logos.first());
        if let Some(logo) = logo {
            let pictures = template.graphic.controls.iter();
            let pictures = pictures.filter(|c| matches!(c.kind, ControlKind::Image {}));
            for control in pictures.filter(|c| c.name.eq_ignore_ascii_case(LOGO)) {
                let value = values.entry(control.name.clone());
                value.or_insert_with(|| logo.asset.0.into());
            }
        }
        let start = start.unwrap_or(self.playhead);
        let duration = duration.unwrap_or(template.duration);
        let (track, mut ops) = self.overlay_for(start, duration, track);
        ops.push(Operation::AddTemplate {
            track,
            start,
            duration: Some(duration),
            template: Box::new(template),
            values,
        });
        self.follow_new(&mut ops, start);
        let made = self.batch(ops)?;
        Ok(self.selecting(made))
    }

    /// The controls of a graphic or a page, the text of a page, and why a page is not shown. Nothing for another clip.
    pub fn controls(&self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.clip(self.primary_or(clip)?)?;
        let html = match &clip.kind {
            ClipKind::Page(page) => Some(page.html()),
            _ => None,
        };
        let problem = match &clip.kind {
            ClipKind::Graphic(_) => None,
            ClipKind::Page(page) => page.problem(),
            _ => return Ok(Outcome::none()),
        };
        Ok(Outcome::data(json!({
            "clip": clip.id.0,
            "controls": shown_controls(&clip.kind.controls()),
            "problem": problem,
            "html": html,
        })))
    }

    pub fn set_control(&mut self, clip: Option<Id>, name: &str, value: Value) -> Result<Outcome> {
        let clip = self.primary_or(clip)?;
        let name = name.to_owned();
        self.batch(vec![Operation::SetControl { clip, name, value }])
    }

    /// Makes a graphic a plain one. It stays as it looks.
    pub fn detach_template(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.primary_or(clip)?;
        let controls = Vec::new();
        self.batch(vec![Operation::SetControls { clip, controls }])
    }

    fn template_of(&self, clip: Option<Id>, name: Option<&str>) -> Result<Template> {
        let clip = self.clip(self.primary_or(clip)?)?;
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        let name = name.unwrap_or("My template");
        let made = Template::of(&clip, name);
        let made = made.ok_or_else(|| AppError::state("select a graphic first"))?;
        made.validate()
            .map_err(|e| AppError::invalid(e.to_string()))?;
        Ok(made)
    }

    fn keep_template(&self, template: &Template) -> Result<Outcome> {
        let folder = self.template_folder();
        let folder = folder.ok_or_else(|| AppError::state("there is no place for templates"))?;
        fs::create_dir_all(&folder).map_err(|e| AppError::io(folder.display().to_string(), e))?;
        let stem = file_stem(&template.name, "template");
        files::write(&folder.join(format!("{stem}.json")), &to_text(template)?)?;
        Ok(Outcome::data(json!({ "id": format!("{OWN}{stem}") })))
    }

    /// Keeps a graphic clip as a template of the user. One with the same name is replaced.
    pub fn save_template(&self, clip: Option<Id>, name: &str) -> Result<Outcome> {
        if name.trim().is_empty() {
            return Err(AppError::invalid("a template needs a name"));
        }
        self.keep_template(&self.template_of(clip, Some(name))?)
    }

    pub fn delete_template(&self, id: &str) -> Result<Outcome> {
        let path = self.own_template(id)?;
        fs::remove_file(&path).map_err(|e| AppError::io(path.display().to_string(), e))?;
        Ok(Outcome::none())
    }

    /// Adds a template file to the user's own.
    pub fn import_template(&self, path: &Path) -> Result<Outcome> {
        self.keep_template(&read(path)?)
    }

    /// Writes a graphic clip as a template file, to share.
    pub fn export_template(&self, clip: Option<Id>, path: &Path) -> Result<Outcome> {
        let name = path.file_stem().and_then(|stem| stem.to_str());
        files::write(path, &to_text(&self.template_of(clip, name)?)?)?;
        Ok(Outcome::none())
    }
}

/// Reads a template of this name: one that comes with reframe, or a file.
pub fn named_template(name: &str) -> Result<Template> {
    match template(name) {
        Some(template) => Ok(template),
        None if name.ends_with(".json") => read(Path::new(name)),
        None => {
            let known: Vec<&str> = template_ids().collect();
            Err(AppError::missing(format!(
                "there is no template {name:?}; give a .json file or one of {}",
                known.join(", ")
            )))
        }
    }
}
