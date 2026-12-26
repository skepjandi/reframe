//! Exports of an agent land in `exports/` inside the project and nowhere else.

use std::fs;
use std::path::{Path, PathBuf};

use reframe_media::VideoColors;
use reframe_render::export::Preset;
use reframe_session::export_job::{ExportSettings, ExportState, can_export};
use reframe_session::state::EditorState;
use reframe_session::stills::StillExport;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::Job;
use crate::error::{Code, Result, ToolError};
use crate::reply::Reply;
use crate::time::Time;

pub const FOLDER: &str = "exports";
const MAX_NAME: usize = 80;
const MAX_LISTED: usize = 20;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    /// Name of the new file, without folder and ending
    pub name: String,
    /// From `list_catalog` export_presets; `mp4-h264` without it
    pub preset: Option<String>,
    /// `normal` without it. `deep` has 10 bits; `hlg` and `pq` are HDR, for HDR projects. Not for H.264
    pub colors: Option<String>,
    /// The shorter side in pixels, such as 1080
    pub short_side: Option<u32>,
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// Bring the sound to this loudness, such as -14
    pub loudness: Option<f64>,
    /// No canvas background. For `webm-vp9`, `mov-prores4444`, `mkv-ffv1`, `gif` and `webp`
    pub transparent: Option<bool>,
    /// The stills instead of the video, all under this name. When one breaks a rule, nothing is written
    pub stills: Option<bool>,
}

/// Whether an agent can use the preset on this device. A folder of pictures cannot be shown in the chat.
pub(crate) fn offers(preset: &str) -> bool {
    preset != Preset::Pngs.name() && can_export(preset)
}

fn is_plain(name: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || " -_()+,.".contains(c);
    !name.is_empty() && !name.starts_with('.') && !name.ends_with('.') && name.chars().all(plain)
}

/// The export that a result names, if it is really there. The result can come from a conversation
/// in a project of somebody else, so it is not believed: only a film or sound in the export folder
/// counts, no link and no program.
pub fn exported_file(root: &Path, exported: &str) -> Option<PathBuf> {
    let name = exported.strip_prefix(FOLDER)?.strip_prefix('/')?;
    let folder = root.join(FOLDER);
    let path = folder.join(name);
    let presets = &reframe_session::registries::registries().export_presets;
    let mut endings = presets
        .iter()
        .filter_map(|preset| Some(Preset::parse(&preset.id)?.extension()));
    let ending = path.extension()?.to_str()?;
    let real = fs::symlink_metadata(&folder).ok()?.is_dir();
    (is_plain(name) && real && endings.any(|known| known == ending))
        .then(|| fs::symlink_metadata(&path).ok())
        .flatten()?
        .is_file()
        .then_some(path)
}

/// The newest exports, for an agent that cannot remember whether it made one.
pub(crate) fn finished(root: &Path) -> Vec<String> {
    let entries = fs::read_dir(root.join(FOLDER)).into_iter().flatten();
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = format!("{FOLDER}/{}", entry.file_name().to_str()?);
            let path = exported_file(root, &name)?;
            Some((path.metadata().ok()?.modified().ok()?, name))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.truncate(MAX_LISTED);
    found.into_iter().map(|(_, name)| name).collect()
}

/// A new file in the export folder. Existing ones are never replaced.
/// Without an ending it is a folder.
fn place(root: &Path, name: &str, ending: Option<&str>) -> Result<PathBuf> {
    let name = name.trim();
    if name.chars().count() > MAX_NAME || !is_plain(name) {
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
    let ending = ending
        .map(|ending| format!(".{ending}"))
        .unwrap_or_default();
    let names = std::iter::once(format!("{name}{ending}"))
        .chain((2..1000).map(|n| format!("{name}-{n}{ending}")));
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
    if args.stills == Some(true) {
        let others = (args.preset.is_some(), args.colors.is_some());
        if others != (false, false) || args.short_side.is_some() || args.loudness.is_some() {
            let reason = "`stills` takes nothing but a `name`";
            return Err(ToolError::invalid(reason).at("stills"));
        }
        state.export_stills(StillExport {
            folder: place(&root, &args.name, None)?,
            ..StillExport::default()
        })?;
        return Ok(Job::Export);
    }
    let id = args.preset.as_deref().unwrap_or("mp4-h264");
    let presets = &reframe_session::registries::registries().export_presets;
    if id == Preset::Pngs.name() {
        let reason =
            "a folder of pictures is exported by the user, in the editor: Export, PNG pictures";
        return Err(ToolError::invalid(reason).at("preset"));
    }
    let preset = Preset::parse(id)
        .filter(|_| can_export(id))
        .ok_or_else(|| {
            let known = presets.iter().map(|preset| preset.id.as_str());
            let known = known.filter(|id| offers(id));
            ToolError::unknown("export preset", id, known).at("preset")
        })?;
    let rate = state.project().canvas.frame_rate;
    let time = |time: &Option<Time>, field: &str| {
        let time = time.as_ref().map(|time| time.ticks(rate));
        time.transpose().map_err(|error| error.at(field))
    };
    let (start, end) = (time(&args.from, "from")?, time(&args.to, "to")?);
    let mut settings = ExportSettings::new(place(&root, &args.name, Some(preset.extension()))?);
    settings.preset = Some(id.to_owned());
    if let Some(name) = &args.colors {
        settings.colors = VideoColors::parse(name).ok_or_else(|| {
            let known = VideoColors::ALL.map(VideoColors::name);
            ToolError::unknown("colours", name, known).at("colors")
        })?;
    }
    settings.short_side = args.short_side;
    (settings.start, settings.end) = (start, end);
    settings.loudness = args.loudness;
    settings.transparent = args.transparent.unwrap_or(false);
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
            assert!(place(root.path(), name, Some("mp4")).is_err(), "{name:?}");
        }
        let first = place(root.path(), "My cut", Some("mp4")).unwrap();
        assert_eq!(first, root.path().join("exports/My cut.mp4"));
        fs::write(&first, "").unwrap();
        let second = place(root.path(), "My cut", Some("mp4")).unwrap();
        assert!(second.ends_with("My cut-2.mp4"));
    }

    #[test]
    fn a_result_from_elsewhere_opens_nothing_but_an_export() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(FOLDER);
        fs::create_dir(&folder).unwrap();
        for name in ["Cut.mp4", "Run.command", "page.html", "plain"] {
            fs::write(folder.join(name), "").unwrap();
        }
        fs::write(root.path().join("secret.mp4"), "").unwrap();
        fs::create_dir(folder.join("folder.mp4")).unwrap();
        let found = |exported: &str| exported_file(root.path(), exported);
        assert_eq!(found("exports/Cut.mp4"), Some(folder.join("Cut.mp4")));
        assert_eq!(finished(root.path()), ["exports/Cut.mp4"]);
        for bad in [
            "",
            "Cut.mp4",
            "exports/",
            "exports/Gone.mp4",
            "exports/Run.command",
            "exports/page.html",
            "exports/plain",
            "exports/folder.mp4",
            "exports/../secret.mp4",
            "exports//etc/x.mp4",
            "../secret.mp4",
            "exports/a\\b.mp4",
        ] {
            assert_eq!(found(bad), None, "{bad:?}");
        }
        #[cfg(unix)]
        {
            let link = folder.join("link.mp4");
            std::os::unix::fs::symlink(root.path().join("secret.mp4"), link).unwrap();
            assert_eq!(found("exports/link.mp4"), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_no_export_folder() {
        let (root, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::os::unix::fs::symlink(elsewhere.path(), root.path().join(FOLDER)).unwrap();
        let refused = place(root.path(), "cut", Some("mp4")).unwrap_err();
        assert_eq!(refused.code, Code::Refused);
        // A file that is a link counts as taken, wherever it leads.
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(FOLDER)).unwrap();
        let link = root.path().join("exports/cut.mp4");
        std::os::unix::fs::symlink(elsewhere.path().join("gone"), link).unwrap();
        assert!(
            place(root.path(), "cut", Some("mp4"))
                .unwrap()
                .ends_with("cut-2.mp4")
        );
    }
}
