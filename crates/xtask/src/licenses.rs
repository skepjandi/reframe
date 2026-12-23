//! The `licenses/` folder every download carries: the licence texts of the components it
//! contains, `index.json` describing them, and `README.txt` for the dynamically linked Qt and
//! FFmpeg libraries.

mod collect;
mod crates;
mod shipped;
mod spdx;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::XtaskError;
use crate::manifest::{Manifest, Source};

pub use collect::{FFMPEG_TEXTS, collect};
pub use shipped::check;

pub const INDEX_VERSION: u32 = 1;
pub const INDEX_FILE: &str = "index.json";
pub const README_FILE: &str = "README.txt";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    Library,
    Font,
    Asset,
    Crate,
}

/// A component of the download and the licence texts to copy for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub name: String,
    pub version: String,
    pub license: String,
    pub source: String,
    /// Lower-case stems of the shared libraries this component explains, without the `lib`
    /// prefix (`avcodec-reframe`). Empty when the component ships none.
    pub libraries: Vec<String>,
    /// Licence texts to copy into the component's folder, keeping their file names.
    pub texts: Vec<PathBuf>,
}

#[derive(Serialize)]
struct Component<'a> {
    name: &'a str,
    version: &'a str,
    license: &'a str,
    kind: Kind,
    source: &'a str,
    files: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    libraries: Vec<&'a str>,
}

#[derive(Serialize)]
struct Index<'a> {
    version: u32,
    target: &'a str,
    components: Vec<Component<'a>>,
}

/// Replaces `out` with the licences folder: each component's texts under `<folder>/`, then
/// `index.json` and `README.txt`. Components are sorted by kind, then name.
pub fn write(
    out: &Path,
    target: &str,
    mut entries: Vec<Entry>,
    readme: &str,
) -> Result<(), XtaskError> {
    entries.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    reset(out)?;
    let mut folders = BTreeSet::new();
    let mut components = Vec::with_capacity(entries.len());
    for entry in &entries {
        // One download can hold two versions of a crate.
        let folder = match entry.kind {
            Kind::Crate => folder_name(&format!("{}-{}", entry.name, entry.version))?,
            _ => folder_name(&entry.name)?,
        };
        if !folders.insert(folder.clone()) {
            return Err(licences(format!(
                "two components share the folder {folder}"
            )));
        }
        let dir = out.join(&folder);
        create_dir(&dir)?;
        let mut file_names = BTreeSet::new();
        let mut files = Vec::with_capacity(entry.texts.len());
        for text in &entry.texts {
            let file_name = text
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| licences(format!("{}: not a file name", text.display())))?;
            if !file_names.insert(file_name) {
                return Err(licences(format!("{folder}: two texts named {file_name}")));
            }
            std::fs::copy(text, dir.join(file_name))
                .map(|_| ())
                .map_err(|source| io(text, source))?;
            files.push(format!("{folder}/{file_name}"));
        }
        components.push(Component {
            name: &entry.name,
            version: &entry.version,
            license: &entry.license,
            kind: entry.kind,
            source: &entry.source,
            files,
            libraries: entry.libraries.iter().map(String::as_str).collect(),
        });
    }
    let index = Index {
        version: INDEX_VERSION,
        target,
        components,
    };
    let mut index_text = serde_json::to_string_pretty(&index)
        .map_err(|err| licences(format!("{INDEX_FILE}: {err}")))?;
    index_text.push('\n');
    write_file(&out.join(INDEX_FILE), &index_text)?;
    write_file(&out.join(README_FILE), readme)
}

/// Entries for the FFmpeg build and every pinned library in `manifest`, with their licence texts
/// under `work` (the directory the archives are extracted into). `ffmpeg_libraries` are the
/// shared-library file names FFmpeg ships.
pub fn from_manifest(manifest: &Manifest, work: &Path, ffmpeg_libraries: &[&str]) -> Vec<Entry> {
    let mut entries = vec![Entry {
        kind: Kind::Library,
        name: "FFmpeg".to_owned(),
        version: manifest.ffmpeg.version.clone(),
        license: manifest.ffmpeg.license.clone(),
        source: manifest.ffmpeg.url.clone(),
        libraries: library_stems(ffmpeg_libraries.iter().copied()),
        texts: texts_in(work, &manifest.ffmpeg.dir, &manifest.ffmpeg.license_files),
    }];
    entries.extend(manifest.lib.iter().map(|lib| Entry {
        kind: Kind::Library,
        name: lib.name.clone(),
        version: lib.version.clone(),
        license: lib.license.clone(),
        source: lib.url.clone(),
        libraries: Vec::new(),
        texts: texts_in(work, &lib.dir, &lib.license_files),
    }));
    entries
}

/// Lower-case stems of the `-reframe` shared libraries among `file_names`:
/// `libavcodec-reframe.63.dylib`, `libavcodec-reframe.so.63` and `avcodec-reframe-63.dll` all
/// give `avcodec-reframe`. Other files are ignored.
pub fn library_stems<'a>(file_names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut stems: Vec<String> = file_names
        .into_iter()
        .filter_map(|name| {
            let base = name.split('.').next()?;
            let base = base.strip_prefix("lib").unwrap_or(base);
            let base = match base.rsplit_once('-') {
                Some((stem, digits))
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    stem
                }
                _ => base,
            };
            base.contains("-reframe").then(|| base.to_ascii_lowercase())
        })
        .collect();
    stems.sort();
    stems.dedup();
    stems
}

/// The README shipped beside `index.json`: the exact Qt and FFmpeg versions, where their sources
/// are, and how to replace their libraries.
pub fn readme(target: &str, qt_version: &str, ffmpeg: &Source) -> String {
    format!(
        "Reframe licences\n\
         ================\n\
         \n\
         This folder holds the licence texts of everything in this download (target {target}).\n\
         index.json lists each component with its version, licence, kind, source and the files\n\
         holding its licence text (paths relative to this folder). A shared library a component\n\
         explains is named in its \"libraries\" list.\n\
         \n\
         Qt {qt_version}\n\
         \x20 Licence: LGPL-3.0-only (Reframe links only Qt modules offered under LGPLv3).\n\
         \x20 Source: https://download.qt.io/official_releases/qt/\n\
         \x20 Replacing: Qt is linked dynamically. Build Qt {qt_version} from the source above with\n\
         \x20 the same modules and copy its libraries over the ones in this download. A replacement\n\
         \x20 must keep the same version and binary interface.\n\
         \n\
         FFmpeg {ffmpeg_version}\n\
         \x20 Licence: {ffmpeg_license} (LGPL only: no GPL or non-free options).\n\
         \x20 Source: {ffmpeg_url}\n\
         \x20 Replacing: FFmpeg is linked dynamically. `cargo xtask ffmpeg` builds the pinned\n\
         \x20 version from vendor/ffmpeg.toml; copy its shared libraries over the ones in this\n\
         \x20 download.\n",
        ffmpeg_version = ffmpeg.version,
        ffmpeg_license = ffmpeg.license,
        ffmpeg_url = ffmpeg.url,
    )
}

/// A folder name for a component: lower-case ASCII letters, digits, `-` and `_`; every other
/// character becomes `-`. It never contains a path separator or a dot, so it cannot escape
/// `licenses/`.
pub fn folder_name(name: &str) -> Result<String, XtaskError> {
    let folder: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '-' | '_' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            _ => '-',
        })
        .collect();
    if folder.is_empty() {
        return Err(licences("a component has an empty name".to_owned()));
    }
    Ok(folder)
}

fn texts_in(work: &Path, dir: &str, files: &[String]) -> Vec<PathBuf> {
    files.iter().map(|file| work.join(dir).join(file)).collect()
}

fn reset(out: &Path) -> Result<(), XtaskError> {
    std::fs::remove_dir_all(out).or_else(|source| match source.kind() {
        std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(io(out, source)),
    })?;
    create_dir(out)
}

fn create_dir(dir: &Path) -> Result<(), XtaskError> {
    std::fs::create_dir_all(dir).map_err(|source| io(dir, source))
}

fn write_file(path: &Path, contents: &str) -> Result<(), XtaskError> {
    std::fs::write(path, contents).map_err(|source| io(path, source))
}

fn io(path: &Path, source: std::io::Error) -> XtaskError {
    XtaskError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn licences(message: String) -> XtaskError {
    XtaskError::Licences(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("{name} licence text")).unwrap();
        path
    }

    fn entry(kind: Kind, name: &str, texts: Vec<PathBuf>, libraries: &[&str]) -> Entry {
        Entry {
            kind,
            name: name.to_owned(),
            version: "1.0".to_owned(),
            license: "MIT".to_owned(),
            source: "https://example.test/src".to_owned(),
            libraries: libraries.iter().map(|lib| (*lib).to_owned()).collect(),
            texts,
        }
    }

    #[test]
    fn write_sorts_components_and_copies_their_texts() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let root = out.path().join("licenses");
        let entries = vec![
            entry(
                Kind::Crate,
                "serde",
                vec![text(src.path(), "serde-LICENSE")],
                &[],
            ),
            entry(
                Kind::Library,
                "opus",
                vec![text(src.path(), "opus-COPYING")],
                &[],
            ),
            entry(
                Kind::App,
                "Reframe",
                vec![text(src.path(), "reframe-LICENSE")],
                &[],
            ),
            entry(
                Kind::Library,
                "FFmpeg",
                vec![text(src.path(), "COPYING.LGPLv2.1")],
                &["avcodec-reframe"],
            ),
            entry(Kind::Font, "Inter", vec![text(src.path(), "OFL.txt")], &[]),
        ];

        write(&root, "x86_64-apple-darwin", entries, "readme body").unwrap();

        let index: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join(INDEX_FILE)).unwrap()).unwrap();
        assert_eq!(index["version"], 1);
        assert_eq!(index["target"], "x86_64-apple-darwin");
        let components = index["components"].as_array().unwrap();
        let names: Vec<&str> = components
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Reframe", "FFmpeg", "opus", "Inter", "serde"]);
        assert_eq!(components[0]["kind"], "app");
        assert_eq!(
            components[1]["files"],
            serde_json::json!(["ffmpeg/COPYING.LGPLv2.1"])
        );
        assert_eq!(
            components[1]["libraries"],
            serde_json::json!(["avcodec-reframe"])
        );
        assert!(components[2].get("libraries").is_none());
        assert_eq!(
            std::fs::read_to_string(root.join("ffmpeg").join("COPYING.LGPLv2.1")).unwrap(),
            "COPYING.LGPLv2.1 licence text"
        );
        assert_eq!(
            std::fs::read_to_string(root.join(README_FILE)).unwrap(),
            "readme body"
        );
    }

    #[test]
    fn write_rejects_a_missing_licence_text() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let entries = vec![entry(
            Kind::Library,
            "opus",
            vec![src.path().join("missing")],
            &[],
        )];

        let err = write(&out.path().join("licenses"), "t", entries, "r").unwrap_err();
        assert!(matches!(err, XtaskError::Io { .. }), "got {err:?}");
    }

    #[test]
    fn write_rejects_two_components_that_share_a_folder() {
        let out = tempfile::tempdir().unwrap();
        let entries = vec![
            entry(Kind::Library, "FFmpeg", Vec::new(), &[]),
            entry(Kind::Library, "ffmpeg", Vec::new(), &[]),
        ];

        let err = write(&out.path().join("licenses"), "t", entries, "r").unwrap_err();
        assert!(matches!(err, XtaskError::Licences(_)), "got {err:?}");
    }

    #[test]
    fn folder_name_never_contains_a_separator_or_a_dot() {
        for name in ["../../etc", "a/b", "C:\\x", "Qt 6.9", "FFmpeg"] {
            let folder = folder_name(name).unwrap();
            assert!(!folder.contains(['/', '\\', '.']), "{name} gave {folder}");
        }
        assert_eq!(folder_name("FFmpeg").unwrap(), "ffmpeg");
        assert!(folder_name("").is_err());
    }

    #[test]
    fn library_stems_keep_only_reframe_libraries_without_version_or_prefix() {
        let stems = library_stems([
            "libavcodec-reframe.63.dylib",
            "libavcodec-reframe.so.63",
            "avutil-reframe-61.dll",
            "libc++.dylib",
            "Qt6Core.dll",
        ]);
        assert_eq!(stems, ["avcodec-reframe", "avutil-reframe"]);
    }

    #[test]
    fn readme_names_the_versions_and_sources() {
        let ffmpeg = Source {
            version: "9.1".to_owned(),
            url: "https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz".to_owned(),
            sha256: "00".to_owned(),
            license: "LGPL-2.1-or-later".to_owned(),
            dir: "ffmpeg-9.1".to_owned(),
            license_files: vec!["COPYING.LGPLv2.1".to_owned()],
        };

        let text = readme("aarch64-apple-darwin", "6.9.2", &ffmpeg);
        assert!(text.contains("Qt 6.9.2"));
        assert!(text.contains("FFmpeg 9.1"));
        assert!(text.contains("https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz"));
        assert!(text.contains("aarch64-apple-darwin"));
    }

    #[test]
    fn manifest_components_each_name_texts_under_their_archive_dir() {
        let manifest = Manifest::parse(include_str!("../../../vendor/ffmpeg.toml")).unwrap();
        let work = Path::new("/work");

        let entries = from_manifest(&manifest, work, &[]);

        assert_eq!(entries.len(), 1 + manifest.lib.len());
        let ffmpeg = entries.iter().find(|e| e.name == "FFmpeg").unwrap();
        assert_eq!(
            ffmpeg.texts[0],
            work.join("ffmpeg-9.1").join("COPYING.LGPLv2.1")
        );
        for entry in &entries {
            assert!(
                !entry.texts.is_empty(),
                "{} has no licence text",
                entry.name
            );
            assert!(entry.texts.iter().all(|text| text.starts_with(work)));
        }
    }
}
