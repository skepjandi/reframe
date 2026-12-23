//! Templates as the user's own files: a list read from a folder, and `apply_template`
//! over the validated, undoable core operation. A template file is the plain JSON of a
//! `core` `Template` (a project plus named slots); applying replaces the timeline with
//! the template's, re-allocating every id, so it is one undo step like any other edit.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reframe_core::ClipKind;
use reframe_core::project::MAX_PROJECT_JSON_BYTES;
use reframe_core::template::{SlotFill, SlotKind, Template, apply_template};
use serde_json::json;

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

impl EditorState {
    /// The templates that come with the app and the ones in `folder` (default:
    /// `<config dir>/templates`, which need not exist), sorted by name. Damaged files are skipped,
    /// never fatal.
    pub fn list_templates(&self, folder: Option<&Path>) -> Result<Outcome> {
        let mut paths: Vec<(PathBuf, bool)> = match folder {
            Some(_) => Vec::new(),
            None => crate::bundled::files_of_kind("template")
                .into_iter()
                .map(|path| (path, true))
                .collect(),
        };
        let own = match folder {
            Some(dir) => Some(dir.to_path_buf()),
            None => self.config_dir.as_ref().map(|c| c.join("templates")),
        };
        if let Some(dir) = own {
            match std::fs::read_dir(&dir) {
                Ok(entries) => paths.extend(entries.flatten().map(|e| (e.path(), false))),
                Err(e) if folder.is_none() && e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(AppError::io(dir.display().to_string(), e)),
            }
        }
        let mut templates = Vec::new();
        for (path, bundled) in paths {
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(template) = read_template(&path) {
                templates.push(json!({
                    "name": template.name,
                    "path": path.display().to_string(),
                    "bundled": bundled,
                    "slots": template.slots.iter().map(|s| json!({
                        "name": s.name,
                        "kind": match s.kind {
                            SlotKind::Media => "media",
                            SlotKind::Text => "text",
                        },
                        "text": match template.project.timeline.clip(s.clip).map(|c| &c.kind) {
                            Some(ClipKind::Text(text)) => text.text.as_str(),
                            _ => "",
                        },
                    })).collect::<Vec<_>>(),
                }));
            }
        }
        templates.sort_by(|a, b| {
            a["name"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["name"].as_str().unwrap_or_default())
        });
        Ok(Outcome::data(json!({ "templates": templates })))
    }

    /// Applies the template file at `path`, filling its slots from `fills`
    /// (`{"slot": {"type": "asset", "asset": id}` or `{"type": "text", "text": "..."}`).
    /// One undo step.
    pub fn apply_template(
        &mut self,
        path: &Path,
        fills: BTreeMap<String, SlotFill>,
    ) -> Result<Outcome> {
        let template = read_template(path)?;
        let filled = fills.len();
        let operation = apply_template(self.project(), &template, fills)?;
        let applied = self.apply(operation)?;
        let mut outcome = Outcome::created(&applied.created);
        outcome.data = json!({
            "name": template.name,
            "slots": template.slots.len(),
            "filled": filled,
        });
        Ok(outcome)
    }
}

/// Reads and validates a template file, with the project-format size limit.
fn read_template(path: &Path) -> Result<Template> {
    let len = std::fs::metadata(path)
        .map_err(|e| AppError::io(path.display().to_string(), e))?
        .len();
    if len > MAX_PROJECT_JSON_BYTES as u64 {
        return Err(AppError::invalid("that template file is too large"));
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| AppError::io(path.display().to_string(), e))?;
    let template: Template = serde_json::from_str(&text)
        .map_err(|e| AppError::invalid(format!("{} is not a template: {e}", path.display())))?;
    template.validate().map_err(|e| {
        AppError::invalid(format!("{} is not a valid template: {e}", path.display()))
    })?;
    Ok(template)
}

/// Parses `{"slot": {...}}` fills from JSON.
pub fn fills_from_json(value: &serde_json::Value) -> Result<BTreeMap<String, SlotFill>> {
    let mut fills = BTreeMap::new();
    let Some(map) = value.as_object() else {
        return Err(AppError::invalid("fills must be an object of slot names"));
    };
    for (name, fill) in map {
        let parsed = match fill.get("type").and_then(|t| t.as_str()) {
            Some("asset") => SlotFill::Asset {
                asset: reframe_core::Id(fill.get("asset").and_then(|v| v.as_u64()).ok_or_else(
                    || AppError::invalid(format!("fill {name:?} needs an asset id")),
                )?),
            },
            Some("text") => SlotFill::Text {
                text: fill
                    .get("text")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| AppError::invalid(format!("fill {name:?} needs text")))?
                    .to_owned(),
            },
            _ => {
                return Err(AppError::invalid(format!(
                    "fill {name:?} must be {{\"type\": \"asset\"}} or {{\"type\": \"text\"}}"
                )));
            }
        };
        fills.insert(name.clone(), parsed);
    }
    Ok(fills)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_parse_both_slot_kinds_and_refuse_others() {
        let value = json!({
            "shot": {"type": "asset", "asset": 3},
            "title": {"type": "text", "text": "Hello"},
        });
        let fills = fills_from_json(&value).expect("fills");
        assert_eq!(
            fills.get("shot"),
            Some(&SlotFill::Asset {
                asset: reframe_core::Id(3)
            })
        );
        assert_eq!(
            fills.get("title"),
            Some(&SlotFill::Text {
                text: "Hello".to_owned()
            })
        );

        for bad in [
            json!({"x": 1}),
            json!([]),
            json!({"x": {"type": "video"}}),
            json!({"x": {"type": "asset"}}),
        ] {
            assert!(fills_from_json(&bad).is_err(), "{bad}");
        }
    }
}
