//! Errors a model can act on: a stable code, where the mistake is, and what would have been valid.

use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use reframe_core::{OpError, ProjectError};
use reframe_session::downloads::together;
use reframe_session::error::AppError;
use reframe_session::state::EditorState;
use serde::Serialize;

/// Stable names; the message may change, these may not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// No such tool.
    UnknownTool,
    /// The arguments do not fit the schema.
    InvalidArguments,
    /// A value is out of range or of the wrong kind.
    InvalidValue,
    /// A clip, track, media file, caption or catalogue entry that does not exist.
    NotFound,
    /// The project changed since it was read.
    Stale,
    /// Not possible at the moment, for example while another job runs.
    NotNow,
    /// Something has to be installed or worked out first.
    Missing,
    /// The user or the permissions said no.
    Refused,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct ToolError {
    pub code: Code,
    pub message: String,
    /// The argument that is wrong.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Which edit of a batch failed, counted from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<usize>,
    /// Valid values close to the one given.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Models that have to be installed first. For the desk, which can ask the user.
    #[serde(skip)]
    pub models: Vec<String>,
}

pub type Result<T, E = ToolError> = std::result::Result<T, E>;

const MAX_CHOICES: usize = 8;

impl ToolError {
    pub fn new(code: Code, message: impl Into<String>) -> ToolError {
        ToolError {
            code,
            message: message.into(),
            field: None,
            edit: None,
            choices: Vec::new(),
            models: Vec::new(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> ToolError {
        ToolError::new(Code::InvalidValue, message)
    }

    pub fn not_now(message: impl Into<String>) -> ToolError {
        ToolError::new(Code::NotNow, message)
    }

    #[must_use]
    pub fn at(mut self, field: &str) -> ToolError {
        self.field.get_or_insert_with(|| field.to_owned());
        self
    }

    /// `given` is not one of `valid`.
    pub fn unknown<S: AsRef<str>>(
        what: &str,
        given: &str,
        valid: impl IntoIterator<Item = S>,
    ) -> ToolError {
        let mut near: Vec<(usize, String)> = valid
            .into_iter()
            .map(|name| (distance(given, name.as_ref()), name.as_ref().to_owned()))
            .collect();
        near.sort();
        let choices = near.into_iter().map(|(_, name)| name).take(MAX_CHOICES);
        ToolError {
            choices: choices.collect(),
            ..ToolError::new(Code::NotFound, format!("there is no {what} {given:?}"))
        }
    }
}

/// The folders that no answer may name: where the project lies, and the home folder with the name of
/// the account. An agent's provider reads every answer.
pub(crate) struct PrivateFolders(Vec<(String, &'static str)>);

impl PrivateFolders {
    pub(crate) fn of(state: &EditorState) -> PrivateFolders {
        PrivateFolders::new(&state.root(), std::env::home_dir())
    }

    fn new(project: &Path, home: Option<PathBuf>) -> PrivateFolders {
        let mut folders = Vec::new();
        let mut add = |folder: &Path, name| {
            // An error may name a folder with its links followed.
            for folder in folder
                .canonicalize()
                .iter()
                .map(PathBuf::as_path)
                .chain([folder])
            {
                if folder.is_absolute() && folder.parent().is_some() {
                    folders.push((folder.display().to_string(), name));
                }
            }
        };
        add(project, "");
        if let Some(home) = &home {
            add(home, "~");
        }
        // The longest first: a folder may lie inside another one.
        folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
        PrivateFolders(folders)
    }

    /// Files of the project keep the name they have in it.
    pub(crate) fn hide(&self, mut error: ToolError) -> ToolError {
        for (folder, name) in &self.0 {
            if !error.message.contains(folder) {
                continue;
            }
            let (inside, itself) = match *name {
                "" => (String::new(), "the project folder"),
                name => (format!("{name}{MAIN_SEPARATOR}"), name),
            };
            error.message = error
                .message
                .replace(&format!("{folder}{MAIN_SEPARATOR}"), &inside)
                .replace(folder, itself);
        }
        error
    }
}

/// How many letters differ. Names that contain one another are close.
fn distance(a: &str, b: &str) -> usize {
    // What a model sends may be long; only the start decides.
    let a: Vec<char> = a.chars().take(64).flat_map(char::to_lowercase).collect();
    let b: Vec<char> = b.chars().take(64).flat_map(char::to_lowercase).collect();
    let (left, right): (String, String) = (a.iter().collect(), b.iter().collect());
    if !left.is_empty() && (right.contains(&left) || left.contains(&right)) {
        return 1;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            corner = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()] + 2
}

impl From<AppError> for ToolError {
    fn from(error: AppError) -> ToolError {
        let code = match &error {
            AppError::Invalid(_) | AppError::Time(_) | AppError::Caption(_) => Code::InvalidValue,
            AppError::NotFound(_) => Code::NotFound,
            AppError::Stale(_) => Code::Stale,
            AppError::ModelMissing { .. } => Code::Missing,
            AppError::Op(op) => op_code(op),
            AppError::State(_) => Code::NotNow,
            error if error.is_cancelled() => Code::Cancelled,
            _ => Code::Failed,
        };
        // Paths of this computer are nobody's business, least of all a provider's.
        let message = match &error {
            AppError::ModelMissing { model, .. } => {
                format!("the model {model} is not installed; the user can install it in Settings")
            }
            AppError::Io { source, .. } => source.to_string(),
            AppError::Store(_) => "the project folder could not be read or written".to_owned(),
            AppError::Op(op) => refused_field(op)
                .map_or_else(|| op.to_string(), |(owner, field)| told(owner, field)),
            other => other.to_string(),
        };
        let models = match &error {
            AppError::ModelMissing { model, .. } => together(model),
            _ => Vec::new(),
        };
        ToolError {
            models: models.into_iter().map(str::to_owned).collect(),
            ..ToolError::new(code, message)
        }
    }
}

/// The field that the core refused without a reason, and the number of what it belongs to.
pub(crate) fn refused_field(error: &OpError) -> Option<(Option<u64>, &'static str)> {
    match error {
        OpError::Invalid(field) => Some((None, field)),
        OpError::Project(ProjectError::InvalidField { owner, field }) => {
            Some((Some(*owner), field))
        }
        _ => None,
    }
}

/// `graphic.stroke_width` as an agent can read it.
fn told(owner: Option<u64>, field: &str) -> String {
    let words = field.replace(['.', '_'], " ");
    // The project itself is number 0.
    let of = owner.filter(|owner| *owner > 0);
    let of = of.map_or_else(String::new, |owner| format!(" of number {owner}"));
    format!("the {words}{of} is out of range or does not fit; nothing was changed")
}

fn op_code(error: &OpError) -> Code {
    match error {
        OpError::MissingClip(_)
        | OpError::MissingTrack(_)
        | OpError::MissingAsset(_)
        | OpError::MissingMarker(_)
        | OpError::MissingCue(_)
        | OpError::MissingEffect { .. } => Code::NotFound,
        _ => Code::InvalidValue,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_names_come_first() {
        let valid = ["dissolve", "wipe_left", "wipe_right", "zoom", "slide_up"];
        let error = ToolError::unknown("transition", "disolve", valid);
        assert_eq!(error.choices[0], "dissolve");
        let error = ToolError::unknown("transition", "wipe", valid);
        assert!(
            error.choices[..2]
                .iter()
                .all(|name| name.starts_with("wipe"))
        );
        assert_eq!(error.code, Code::NotFound);
    }

    #[test]
    fn a_path_never_reaches_the_model() {
        let source = std::io::Error::other("disk full");
        let error = ToolError::from(AppError::io("/Users/someone/video", source));
        assert!(!error.message.contains("someone"));
    }

    #[test]
    fn folders_are_hidden_and_files_of_the_project_stay_named() {
        let base = std::env::temp_dir();
        let home = base.join("someone");
        let project = home.join("Films").join("trip");
        let folders = PrivateFolders::new(&project, Some(home.clone()));
        let hidden = |text: String| folders.hide(ToolError::invalid(text)).message;
        let file = Path::new("media").join("a.mp4");
        assert_eq!(
            hidden(format!("{} does not exist", project.join(&file).display())),
            format!("{} does not exist", file.display())
        );
        assert_eq!(
            hidden(format!("cannot write to {}", project.display())),
            "cannot write to the project folder"
        );
        let model = hidden(format!("cannot open {}", home.join("m.onnx").display()));
        assert_eq!(model, format!("cannot open ~{MAIN_SEPARATOR}m.onnx"));
        // A project that is not saved has no folder of its own.
        let unsaved = PrivateFolders::new(Path::new("."), None);
        let error = ToolError::invalid("0.1 to 60 seconds.");
        assert_eq!(unsaved.hide(error.clone()), error);
    }
}
