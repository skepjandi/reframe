//! Exports of an agent land in `exports/` inside the project and nowhere else.

use std::fs;
use std::path::{Path, PathBuf};

use reframe_render::export::Preset;
use reframe_session::export_job::{ExportSettings, ExportState};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::Job;
use crate::error::{Code, Result, ToolError};
use crate::reply::Reply;
use crate::time::Time;

pub const FOLDER: &str = "exports";
const MAX_NAME: usize = 80;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    /// Name of the new file, without folder and ending
    pub name: String,
    /// From `list_catalog` export_presets; `mp4-h264` without it
    pub preset: Option<String>,
    /// The shorter side in pixels, such as 1080
    pub short_side: Option<u32>,
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// Bring the sound to this loudness, such as -14
    pub loudness: Option<f64>,
}

/// A new file in the export folder. Existing ones are never replaced.
fn place(root: &Path, name: &str, ending: &str) -> Result<PathBuf> {
    let plain = |c: char| c.is_alphanumeric() || " -_()+,.".contains(c);
    let name = name.trim();
    let bad = name.is_empty()
        || name.chars().count() > MAX_NAME
        || name.starts_with('.')
        || name.ends_with('.')
        || !name.chars().all(plain);
    if bad {
        let reason = "a file name has letters, digits, spaces and - _ ( ) + , . only";
        return Err(ToolError::invalid(reason).at("name"));
    }
    let refused = || {
        ToolError::new(
            Code::Refused,
            "the export folder is not a folder of the project",
        )
    };
    let folder = root.join(FOLDER);
    match fs::symlink_metadata(&folder) {
        Ok(found) if found.is_dir() => {}
        // A link would lead out of the project.
        Ok(_) => return Err(refused()),
        Err(_) => fs::create_dir(&folder).map_err(|_| refused())?,
    }
    let free = |path: &PathBuf| fs::symlink_metadata(path).is_err();
    let names = std::iter::once(format!("{name}.{ending}"))
        .chain((2..1000).map(|n| format!("{name}-{n}.{ending}")));
    let mut paths = names.map(|name| folder.join(name));
    paths
        .find(free)
        .ok_or_else(|| ToolError::invalid("there are too many exports with this name").at("name"))
}

pub fn start(state: &mut EditorState, args: &Export) -> Result<Job> {
    let Some(root) = state.folder().map(Path::to_path_buf) else {
        return Err(ToolError::not_now(
            "the project has to be saved in a folder first",
        ));
    };
    let id = args.preset.as_deref().unwrap_or("mp4-h264");
    let presets = &reframe_session::registries::registries().export_presets;
    let preset = Preset::parse(id).ok_or_else(|| {
        let known = presets.iter().map(|preset| preset.id.as_str());
        ToolError::unknown("export preset", id, known).at("preset")
    })?;
    let rate = state.project().canvas.frame_rate;
    let time = |time: &Option<Time>, field: &str| {
        let time = time.as_ref().map(|time| time.ticks(rate));
        time.transpose().map_err(|error| error.at(field))
    };
    let (start, end) = (time(&args.from, "from")?, time(&args.to, "to")?);
    let mut settings = ExportSettings::new(place(&root, &args.name, preset.extension())?);
    settings.preset = Some(id.to_owned());
    settings.short_side = args.short_side;
    (settings.start, settings.end) = (start, end);
    settings.loudness = args.loudness;
    state.start_export(&settings)?;
    Ok(Job::Export)
}

pub fn result(state: &EditorState) -> Result<Result<Reply>, f64> {
    let status = state.export_status();
    match status.state {
        ExportState::Running if status.total == 0 => Err(0.0),
        ExportState::Running => Err(status.done as f64 / status.total as f64),
        ExportState::Finished => {
            let name = status.output.as_deref().map(Path::new);
            let name = name.and_then(Path::file_name).unwrap_or_default();
            let file = format!("{FOLDER}/{}", name.to_string_lossy());
            Ok(Reply::json(&json!({ "exported": file })))
        }
        ExportState::Failed => {
            let message = status.error.as_deref().unwrap_or("the export failed");
            Ok(Err(ToolError::new(Code::Failed, message)))
        }
        _ => Ok(Err(ToolError::new(Code::Cancelled, "cancelled"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_never_leaves_the_folder() {
        let root = tempfile::tempdir().unwrap();
        for name in [
            "", "..", "../out", "a/b", "/etc/x", "a\\b", ".hidden", "a\0b", "C:x", "a.",
        ] {
            assert!(place(root.path(), name, "mp4").is_err(), "{name:?}");
        }
        let first = place(root.path(), "My cut", "mp4").unwrap();
        assert_eq!(first, root.path().join("exports/My cut.mp4"));
        fs::write(&first, "").unwrap();
        let second = place(root.path(), "My cut", "mp4").unwrap();
        assert!(second.ends_with("My cut-2.mp4"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_no_export_folder() {
        let (root, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::os::unix::fs::symlink(elsewhere.path(), root.path().join(FOLDER)).unwrap();
        let refused = place(root.path(), "cut", "mp4").unwrap_err();
        assert_eq!(refused.code, Code::Refused);
        // A file that is a link counts as taken, wherever it leads.
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(FOLDER)).unwrap();
        let link = root.path().join("exports/cut.mp4");
        std::os::unix::fs::symlink(elsewhere.path().join("gone"), link).unwrap();
        assert!(
            place(root.path(), "cut", "mp4")
                .unwrap()
                .ends_with("cut-2.mp4")
        );
    }
}
