//! What the desktop hands to the app when it starts it: "Open with Reframe", or files on the command line.

use std::path::{Path, PathBuf};

use reframe_core::AssetKind;
use reframe_core::store::{PROJECT_FILE, ProjectStore};
use serde::Serialize;

use crate::dispatch::path_from_url;

/// A project to open, or files to import into a new one.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Opened {
    pub project: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    /// The only file, when it is a picture: it may be a photo to work on.
    pub photo: Option<PathBuf>,
    /// The only file, when it is an SVG: a design to work on.
    pub drawing: Option<PathBuf>,
}

/// Reads the arguments that are no options. Paths are taken from `folder` on, where the app was started. A
/// project, by its folder or its `project.json`, wins over files. A file that is not there stays in the
/// list, so that the import can say so.
pub fn opened_with(arguments: &[String], folder: &Path) -> Opened {
    let paths = arguments
        .iter()
        .filter(|argument| !argument.is_empty() && !argument.starts_with('-'))
        .map(|argument| folder.join(path_from_url(argument)));
    let mut opened = Opened::default();
    for path in paths {
        let of_file = path.parent().filter(|_| path.ends_with(PROJECT_FILE));
        let place = of_file.unwrap_or(&path);
        if place.join(PROJECT_FILE).is_file() {
            opened.project.get_or_insert(place.to_owned());
        } else {
            opened.files.push(path);
        }
    }
    if opened.project.is_some() {
        opened.files.clear();
    }
    if let [file] = &opened.files[..]
        && ProjectStore::media_kind(file) == Some(AssetKind::Image)
    {
        opened.photo = Some(file.clone());
    }
    if let [file] = &opened.files[..]
        && file
            .extension()
            .is_some_and(|ending| ending.eq_ignore_ascii_case("svg"))
    {
        opened.drawing = Some(file.clone());
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_projects_are_told_apart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("My film");
        std::fs::create_dir(&project).expect("folder");
        std::fs::write(project.join(PROJECT_FILE), "{}").expect("project");
        std::fs::write(dir.path().join("a b.mp4"), "").expect("file");
        let open = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|a| (*a).to_owned()).collect();
            opened_with(&arguments, dir.path())
        };
        assert_eq!(open(&[]), Opened::default());
        assert_eq!(open(&["--selftest", ""]), Opened::default());
        let file = dir.path().join("a b.mp4");
        let url = format!("file://{}", file.display()).replace(' ', "%20");
        for argument in ["a b.mp4", file.to_str().expect("text"), &url] {
            assert_eq!(open(&[argument]).files, [file.as_path()], "{argument}");
        }
        assert_eq!(open(&["gone.mp4"]).files, [dir.path().join("gone.mp4")]);
        // One picture may be a photo to work on; several, or a video, are media.
        assert_eq!(open(&["a.JPG"]).photo, Some(dir.path().join("a.JPG")));
        assert_eq!(open(&["a.jpg", "b.jpg"]).photo, None);
        assert_eq!(open(&["a.svg"]).drawing, Some(dir.path().join("a.svg")));
        assert_eq!(open(&["a.svg", "b.jpg"]).drawing, None);
        assert_eq!(open(&["gone.mp4"]).photo, None);
        for argument in ["My film", "My film/project.json"] {
            let opened = open(&["a b.mp4", argument]);
            assert_eq!(opened.project.as_deref(), Some(project.as_path()));
            assert!(opened.files.is_empty());
        }
    }
}
