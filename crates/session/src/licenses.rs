//! The licence texts every download carries: a `licenses/` folder beside the app (see
//! `docs/wiki/app-session.md`). This module reads its `index.json` and serves single texts; the
//! dispatch layer exposes both to the Licences dialog. Without a usable folder it serves the copy
//! `build.rs` compiled in from `REFRAME_LICENSES_DIR`, and without that the reframe licence texts
//! compiled into the build, so the dialog always has something to show.
//!
//! Everything a request names is checked against the index first: a text outside the index, a
//! path with `..`, or a symlink that leaves the folder is refused, never read.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

/// The folder name, next to the executable (Windows, Linux AppImage `usr/bin`) or in the macOS
/// bundle's `Contents/Resources`.
pub const FOLDER: &str = "licenses";
/// The index file inside the folder.
pub const INDEX: &str = "index.json";

const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_COMPONENTS: usize = 5_000;
/// The format version this build reads.
const VERSION: u32 = 1;

/// The reframe licence texts compiled into every build. Their keys are the `file` values the
/// dialog requests; they are used when the folder is missing or unreadable.
const BUILT_IN: &[(&str, &str)] = &[
    ("builtin/LICENSE", include_str!("../../../LICENSE")),
    ("builtin/NOTICE.md", include_str!("../../../NOTICE.md")),
];

/// The index and texts `build.rs` compiled in from `REFRAME_LICENSES_DIR`. Both are empty when the
/// build named no folder. `files` pairs each text's `file` key with its contents.
struct Embedded<'a> {
    index: Option<&'a str>,
    files: &'a [(&'a str, &'a str)],
}

include!(concat!(env!("OUT_DIR"), "/embedded_licenses.rs"));

/// Why the licence folder or one of its texts could not be served.
#[derive(Debug, thiserror::Error)]
pub enum LicenceError {
    #[error("the licence index {path} could not be read: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the licence index is larger than 4 MiB")]
    IndexTooLarge,
    #[error("the licence index is not valid: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("the licence index has version {0}; this build reads version 1")]
    Version(u32),
    #[error("the licence index lists more than 5000 components")]
    TooManyComponents,
    #[error("the licence index lists {0}, which is not a relative path inside the folder")]
    UnsafePath(String),
    #[error("{0} is not a text the licence index lists")]
    NotListed(String),
    #[error("{0} is outside the licences folder")]
    Outside(String),
    #[error("{0} is larger than 2 MiB")]
    TextTooLarge(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    version: u32,
    target: String,
    components: Vec<Component>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    name: String,
    version: String,
    license: String,
    kind: Kind,
    source: String,
    files: Vec<String>,
    #[serde(default)]
    libraries: Vec<String>,
}

/// The sort order of the list: the variants are declared in the order the dialog shows them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    App,
    Library,
    Font,
    Asset,
    Crate,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Library => "library",
            Kind::Font => "font",
            Kind::Asset => "asset",
            Kind::Crate => "crate",
        }
    }
}

/// The licence folder that ships with this executable, or the one in the working directory's
/// ancestors (a development checkout after the packaging step has run).
pub fn installed_root() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| root_for_exe(&exe))
        .or_else(|| std::env::current_dir().ok().and_then(|dir| root_from(&dir)))
}

fn root_for_exe(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let beside = dir.join(FOLDER);
    if has_index(&beside) {
        return Some(beside);
    }
    // macOS: Contents/MacOS/reframe, with the folder in Contents/Resources
    let resources = dir.parent()?.join("Resources").join(FOLDER);
    has_index(&resources).then_some(resources)
}

fn root_from(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|dir| dir.join(FOLDER))
        .find(|candidate| has_index(candidate))
}

fn has_index(folder: &Path) -> bool {
    folder.join(INDEX).is_file()
}

/// The dialog's catalogue: the components of the folder beside the app, or else of the copy compiled
/// into the build, with their texts listed by path. Without either it lists the built-in reframe
/// texts and says why.
pub fn catalog_json() -> Value {
    catalog_in(installed_root().as_deref(), &EMBEDDED)
}

/// One licence text, by the `file` value the catalogue lists.
pub fn text(file: &str) -> Result<String, LicenceError> {
    text_in(installed_root().as_deref(), &EMBEDDED, file)
}

/// Where the catalogue and the texts come from: the folder beside the app, or the copy compiled in.
enum Source<'a> {
    Folder(&'a Path),
    Embedded(&'a [(&'a str, &'a str)]),
}

/// The index in use, where its texts come from, and why the folder copy was not used.
struct Resolved<'a> {
    index: Index,
    source: Source<'a>,
    error: Option<String>,
}

fn catalog_in(root: Option<&Path>, embedded: &Embedded<'_>) -> Value {
    match resolve(root, embedded) {
        Ok(resolved) => json!({
            "installed": true,
            "error": resolved.error,
            "target": resolved.index.target,
            "components": resolved.index.components.iter().map(component_json).collect::<Vec<_>>(),
        }),
        Err(error) => fallback(error),
    }
}

/// The folder if it is usable, else the copy compiled in. `Err` carries the reason when neither is
/// usable; it is `None` when there is no folder and the build embedded nothing.
fn resolve<'a>(
    root: Option<&'a Path>,
    embedded: &Embedded<'a>,
) -> Result<Resolved<'a>, Option<String>> {
    let mut error = None;
    if let Some(root) = root {
        match read_index(root) {
            Ok(index) => {
                return Ok(Resolved {
                    index,
                    source: Source::Folder(root),
                    error: None,
                });
            }
            Err(folder_error) => error = Some(folder_error.to_string()),
        }
    }
    let Some(text) = embedded.index else {
        return Err(error);
    };
    match parse_index(text.as_bytes()) {
        Ok(index) => Ok(Resolved {
            index,
            source: Source::Embedded(embedded.files),
            error,
        }),
        Err(embedded_error) => Err(error.or_else(|| Some(embedded_error.to_string()))),
    }
}

fn fallback(error: Option<String>) -> Value {
    json!({
        "installed": false,
        "error": error,
        "target": "",
        "components": [{
            "name": "reframe",
            "version": env!("CARGO_PKG_VERSION"),
            "license": "MPL-2.0",
            "kind": "app",
            "source": "",
            "files": BUILT_IN.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
            "libraries": [],
        }],
    })
}

fn component_json(component: &Component) -> Value {
    json!({
        "name": component.name,
        "version": component.version,
        "license": component.license,
        "kind": component.kind.label(),
        "source": component.source,
        "files": component.files,
        "libraries": component.libraries,
    })
}

fn text_in(
    root: Option<&Path>,
    embedded: &Embedded<'_>,
    file: &str,
) -> Result<String, LicenceError> {
    if let Some((_, text)) = BUILT_IN.iter().find(|(key, _)| *key == file) {
        return Ok((*text).to_owned());
    }
    let resolved = resolve(root, embedded).map_err(|_| LicenceError::NotListed(file.to_owned()))?;
    if !resolved
        .index
        .components
        .iter()
        .any(|c| c.files.iter().any(|listed| listed == file))
    {
        return Err(LicenceError::NotListed(file.to_owned()));
    }
    match resolved.source {
        Source::Folder(folder) => read_file(folder, file),
        Source::Embedded(files) => embedded_text(files, file),
    }
}

fn embedded_text(files: &[(&str, &str)], file: &str) -> Result<String, LicenceError> {
    files
        .iter()
        .find(|(key, _)| *key == file)
        .map(|(_, text)| (*text).to_owned())
        .ok_or_else(|| LicenceError::NotListed(file.to_owned()))
}

/// Reads the folder's index, at most the size limit plus one byte, then checks it.
fn read_index(root: &Path) -> Result<Index, LicenceError> {
    let path = root.join(INDEX);
    let file = fs::File::open(&path).map_err(|source| LicenceError::Read {
        path: path.clone(),
        source,
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_INDEX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| LicenceError::Read {
            path: path.clone(),
            source,
        })?;
    parse_index(&bytes)
}

/// Parses and checks an index. Components come back sorted by kind, then name.
fn parse_index(bytes: &[u8]) -> Result<Index, LicenceError> {
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return Err(LicenceError::IndexTooLarge);
    }
    let mut index: Index = serde_json::from_slice(bytes)?;
    if index.version != VERSION {
        return Err(LicenceError::Version(index.version));
    }
    if index.components.len() > MAX_COMPONENTS {
        return Err(LicenceError::TooManyComponents);
    }
    for component in &index.components {
        if let Some(bad) = component.files.iter().find(|file| !is_relative(file)) {
            return Err(LicenceError::UnsafePath(bad.clone()));
        }
    }
    index
        .components
        .sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    Ok(index)
}

/// A forward-slash path of plain segments: no root, no `.` or `..` segment, no empty segment, no
/// backslash, no drive prefix.
fn is_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn read_file(root: &Path, file: &str) -> Result<String, LicenceError> {
    let read_error = |path: &Path| {
        let path = path.to_path_buf();
        move |source: std::io::Error| LicenceError::Read { path, source }
    };
    let folder = root.join(file);
    let base = root.canonicalize().map_err(|source| LicenceError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    let resolved = folder.canonicalize().map_err(read_error(&folder))?;
    if !resolved.starts_with(&base) {
        return Err(LicenceError::Outside(file.to_owned()));
    }
    let handle = fs::File::open(&resolved).map_err(read_error(&resolved))?;
    let mut bytes = Vec::new();
    handle
        .take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error(&resolved))?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Err(LicenceError::TextTooLarge(file.to_owned()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_EMBEDDED: Embedded<'static> = Embedded {
        index: None,
        files: &[],
    };

    fn folder_with(index: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join(INDEX), index).expect("index");
        dir
    }

    fn write_text(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        fs::write(path, text).expect("text");
    }

    const TWO: &str = r#"{
        "version": 1, "target": "aarch64-apple-darwin",
        "components": [
            {"name": "zlib", "version": "1.3", "license": "Zlib", "kind": "crate",
             "source": "https://example.com/z", "files": ["crates/zlib/LICENSE.txt"]},
            {"name": "FFmpeg", "version": "9.1", "license": "LGPL-2.1-or-later", "kind": "library",
             "source": "https://example.com/f", "files": ["ffmpeg/COPYING.LGPLv2.1"],
             "libraries": ["avcodec-reframe", "avutil-reframe"]},
            {"name": "reframe", "version": "0.1", "license": "MPL-2.0", "kind": "app",
             "source": "", "files": ["reframe/LICENSE"]}
        ]
    }"#;

    #[test]
    fn components_are_sorted_by_kind_then_name_and_keep_their_libraries() {
        let dir = folder_with(TWO);
        let catalog = catalog_in(Some(dir.path()), &NO_EMBEDDED);
        assert_eq!(catalog["installed"], true);
        let kinds: Vec<&str> = catalog["components"]
            .as_array()
            .expect("list")
            .iter()
            .map(|c| c["name"].as_str().expect("name"))
            .collect();
        assert_eq!(kinds, ["reframe", "FFmpeg", "zlib"]);
        assert_eq!(catalog["components"][1]["libraries"][0], "avcodec-reframe");
        assert_eq!(catalog["components"][2]["libraries"], json!([]));
    }

    #[test]
    fn an_index_with_an_unknown_field_is_refused_and_the_dialog_is_told_why() {
        let dir = folder_with(&TWO.replace("\"source\": \"\"", "\"source\": \"\", \"extra\": 1"));
        let catalog = catalog_in(Some(dir.path()), &NO_EMBEDDED);
        assert_eq!(catalog["installed"], false);
        assert!(
            catalog["error"]
                .as_str()
                .expect("error")
                .contains("not valid")
        );
        assert_eq!(catalog["components"][0]["name"], "reframe");
    }

    #[test]
    fn an_index_with_another_version_is_refused() {
        let dir = folder_with(&TWO.replace("\"version\": 1", "\"version\": 2"));
        assert!(matches!(
            read_index(dir.path()),
            Err(LicenceError::Version(2))
        ));
    }

    #[test]
    fn a_path_that_leaves_the_folder_is_refused_at_the_index() {
        for bad in [
            "../secret.txt",
            "/etc/passwd",
            "a/./b.txt",
            "a\\\\b.txt",
            "",
        ] {
            let index = TWO.replace("reframe/LICENSE", bad);
            let dir = folder_with(&index);
            assert!(
                matches!(read_index(dir.path()), Err(LicenceError::UnsafePath(_))),
                "{bad:?} must be refused"
            );
        }
    }

    #[test]
    fn more_than_5000_components_are_refused() {
        let one = r#"{"name":"c","version":"1","license":"MIT","kind":"crate","source":"","files":["c/LICENSE"]}"#;
        let list = vec![one; MAX_COMPONENTS + 1].join(",");
        let dir = folder_with(&format!(
            r#"{{"version":1,"target":"t","components":[{list}]}}"#
        ));
        assert!(matches!(
            read_index(dir.path()),
            Err(LicenceError::TooManyComponents)
        ));
    }

    #[test]
    fn a_listed_text_is_read_and_an_unlisted_file_is_not() {
        let dir = folder_with(TWO);
        write_text(dir.path(), "ffmpeg/COPYING.LGPLv2.1", "LGPL text");
        write_text(dir.path(), "secret.txt", "not listed");
        assert_eq!(
            text_in(Some(dir.path()), &NO_EMBEDDED, "ffmpeg/COPYING.LGPLv2.1").expect("text"),
            "LGPL text"
        );
        assert!(matches!(
            text_in(Some(dir.path()), &NO_EMBEDDED, "secret.txt"),
            Err(LicenceError::NotListed(_))
        ));
    }

    #[test]
    fn a_listed_file_that_is_missing_on_disk_is_a_read_error() {
        let dir = folder_with(TWO);
        assert!(matches!(
            text_in(Some(dir.path()), &NO_EMBEDDED, "crates/zlib/LICENSE.txt"),
            Err(LicenceError::Read { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_that_leaves_the_folder_is_refused() {
        let outside = tempfile::tempdir().expect("outside");
        fs::write(outside.path().join("secret.txt"), "outside").expect("secret");
        let dir = folder_with(TWO);
        fs::create_dir_all(dir.path().join("crates/zlib")).expect("dirs");
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            dir.path().join("crates/zlib/LICENSE.txt"),
        )
        .expect("link");
        assert!(matches!(
            text_in(Some(dir.path()), &NO_EMBEDDED, "crates/zlib/LICENSE.txt"),
            Err(LicenceError::Outside(_))
        ));
    }

    #[test]
    fn a_text_larger_than_2_mib_is_refused() {
        let dir = folder_with(TWO);
        write_text(
            dir.path(),
            "crates/zlib/LICENSE.txt",
            &"x".repeat(MAX_TEXT_BYTES as usize + 1),
        );
        assert!(matches!(
            text_in(Some(dir.path()), &NO_EMBEDDED, "crates/zlib/LICENSE.txt"),
            Err(LicenceError::TextTooLarge(_))
        ));
    }

    #[test]
    fn without_a_folder_the_built_in_texts_are_served() {
        let catalog = catalog_in(None, &NO_EMBEDDED);
        assert_eq!(catalog["installed"], false);
        assert_eq!(catalog["error"], Value::Null);
        assert_eq!(
            catalog["components"][0]["files"],
            json!(["builtin/LICENSE", "builtin/NOTICE.md"])
        );
        assert!(
            text_in(None, &NO_EMBEDDED, "builtin/LICENSE")
                .expect("licence")
                .contains("Mozilla Public License")
        );
        assert!(matches!(
            text_in(None, &NO_EMBEDDED, "crates/zlib/LICENSE.txt"),
            Err(LicenceError::NotListed(_))
        ));
    }

    #[test]
    fn a_usable_folder_beats_the_embedded_copy() {
        let dir = folder_with(TWO);
        write_text(dir.path(), "ffmpeg/COPYING.LGPLv2.1", "from the folder");
        let embedded = Embedded {
            index: Some(TWO),
            files: &[("ffmpeg/COPYING.LGPLv2.1", "from the build")],
        };
        assert_eq!(
            text_in(Some(dir.path()), &embedded, "ffmpeg/COPYING.LGPLv2.1").expect("text"),
            "from the folder"
        );
    }

    #[test]
    fn with_no_folder_the_embedded_copy_is_served() {
        let embedded = Embedded {
            index: Some(TWO),
            files: &[("ffmpeg/COPYING.LGPLv2.1", "from the build")],
        };
        let catalog = catalog_in(None, &embedded);
        assert_eq!(catalog["installed"], true);
        assert_eq!(catalog["error"], Value::Null);
        assert_eq!(catalog["components"][1]["name"], "FFmpeg");
        assert_eq!(
            text_in(None, &embedded, "ffmpeg/COPYING.LGPLv2.1").expect("text"),
            "from the build"
        );
    }

    #[test]
    fn a_broken_folder_falls_back_to_the_embedded_copy_and_says_why() {
        let dir = folder_with(&TWO.replace("\"source\": \"\"", "\"source\": \"\", \"extra\": 1"));
        let embedded = Embedded {
            index: Some(TWO),
            files: &[("crates/zlib/LICENSE.txt", "zlib text")],
        };
        let catalog = catalog_in(Some(dir.path()), &embedded);
        assert_eq!(catalog["installed"], true);
        assert!(
            catalog["error"]
                .as_str()
                .expect("error")
                .contains("not valid")
        );
        assert_eq!(
            text_in(Some(dir.path()), &embedded, "crates/zlib/LICENSE.txt").expect("text"),
            "zlib text"
        );
    }

    #[test]
    fn an_embedded_text_the_index_does_not_list_is_refused() {
        let embedded = Embedded {
            index: Some(TWO),
            files: &[("secret.txt", "not listed")],
        };
        assert!(matches!(
            text_in(None, &embedded, "secret.txt"),
            Err(LicenceError::NotListed(_))
        ));
    }

    #[test]
    fn the_folder_is_found_in_a_macos_bundle_and_beside_the_executable() {
        let app = tempfile::tempdir().expect("app");
        let resources = app.path().join("Reframe.app/Contents/Resources/licenses");
        fs::create_dir_all(&resources).expect("resources");
        fs::write(resources.join(INDEX), TWO).expect("index");
        let exe = app.path().join("Reframe.app/Contents/MacOS/reframe");
        assert_eq!(root_for_exe(&exe), Some(resources));

        let beside = app.path().join("win/licenses");
        fs::create_dir_all(&beside).expect("beside");
        fs::write(beside.join(INDEX), TWO).expect("index");
        assert_eq!(
            root_for_exe(&app.path().join("win/reframe.exe")),
            Some(beside)
        );
    }
}
