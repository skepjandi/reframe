//! Checks a finished package: every shared library in it is explained by a licence text.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::{INDEX_FILE, INDEX_VERSION, io, licences};
use crate::error::XtaskError;

/// Where each platform's package keeps the folder.
const PLACES: &[&str] = &[
    "licenses",
    "usr/bin/licenses",
    "Contents/Resources/licenses",
];
/// Texts of operating-system libraries that a packaging script copied, `<library file>.txt`.
const SYSTEM: &str = "system";
/// Folders that hold only plug-ins of Qt, in the names its deployment tools use.
const QT_PLUGIN_FOLDERS: &[&str] = &[
    "plugins",
    "qml",
    "platforms",
    "platforminputcontexts",
    "platformthemes",
    "imageformats",
    "iconengines",
    "styles",
    "generic",
    "networkinformation",
    "tls",
    "xcbglintegrations",
    "egldeviceintegrations",
    "wayland-shell-integration",
];

#[derive(Debug, Deserialize)]
struct Index {
    version: u32,
    components: Vec<Component>,
}

#[derive(Debug, Deserialize)]
struct Component {
    name: String,
    files: Vec<String>,
    #[serde(default)]
    libraries: Vec<String>,
}

/// Checks `package` and returns how many shared libraries it holds.
///
/// # Errors
/// Names every library without a text, and every text that is missing or empty.
pub fn check(package: &Path) -> Result<usize, XtaskError> {
    let folder = PLACES
        .iter()
        .map(|place| package.join(place))
        .find(|folder| folder.join(INDEX_FILE).is_file())
        .ok_or_else(|| licences(format!("{} has no licenses folder", package.display())))?;
    let path = folder.join(INDEX_FILE);
    let text = std::fs::read_to_string(&path).map_err(|source| io(&path, source))?;
    let index: Index =
        serde_json::from_str(&text).map_err(|e| licences(format!("{INDEX_FILE}: {e}")))?;
    if index.version != INDEX_VERSION {
        return Err(licences(format!("{INDEX_FILE}: unknown version")));
    }

    let mut problems = Vec::new();
    for component in &index.components {
        if component.files.is_empty() {
            problems.push(format!("{} has no licence text", component.name));
        }
        for file in &component.files {
            if !has_text(&folder.join(file)) {
                problems.push(format!("{}: {file} is missing or empty", component.name));
            }
        }
    }
    let stems: Vec<&str> = index
        .components
        .iter()
        .flat_map(|c| c.libraries.iter().map(String::as_str))
        .collect();
    let mut libraries = Vec::new();
    find_libraries(package, &mut libraries)?;
    for library in &libraries {
        let inside = library.strip_prefix(package).unwrap_or(library);
        let name = library.file_name().unwrap_or_default().to_string_lossy();
        let explained = stems.iter().any(|stem| matches(stem, &stem_of(&name)))
            || is_qt_plugin(inside)
            || has_text(&folder.join(SYSTEM).join(format!("{name}.txt")));
        if !explained {
            problems.push(format!("{} has no licence text", inside.display()));
        }
    }
    if problems.is_empty() {
        Ok(libraries.len())
    } else {
        problems.sort();
        Err(licences(problems.join("; ")))
    }
}

/// `libraries` entries name a stem, or its beginning followed by `*`.
fn matches(pattern: &str, stem: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(start) => stem.starts_with(start),
        None => pattern == stem,
    }
}

/// `libQt6Core.so.6`, `Qt6Core.dll` and `Qt6Core-6.dll` all give `qt6core`.
fn stem_of(file_name: &str) -> String {
    let name = file_name.to_ascii_lowercase();
    let base = name.split('.').next().unwrap_or_default();
    let base = base.strip_prefix("lib").unwrap_or(base);
    match base.rsplit_once('-') {
        Some((stem, digits)) if digits.bytes().all(|b| b.is_ascii_digit()) => stem.to_owned(),
        _ => base.to_owned(),
    }
}

fn is_qt_plugin(inside: &Path) -> bool {
    inside.parent().is_some_and(|folders| {
        folders.iter().any(|folder| {
            let folder = folder.to_string_lossy().to_ascii_lowercase();
            QT_PLUGIN_FOLDERS.contains(&folder.as_str())
        })
    })
}

fn has_text(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| !text.trim().is_empty())
}

fn find_libraries(folder: &Path, found: &mut Vec<PathBuf>) -> Result<(), XtaskError> {
    for entry in std::fs::read_dir(folder).map_err(|source| io(folder, source))? {
        let entry = entry.map_err(|source| io(folder, source))?;
        let kind = entry.file_type().map_err(|source| io(folder, source))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if kind.is_dir() {
            match name.strip_suffix(".framework") {
                Some(_) => found.push(path),
                None => find_libraries(&path, found)?,
            }
        } else if kind.is_file() && is_library(&name) {
            found.push(path);
        }
    }
    Ok(())
}

fn is_library(name: &str) -> bool {
    name.ends_with(".dll")
        || name.ends_with(".dylib")
        || name.ends_with(".so")
        || name
            .rsplit_once(".so.")
            .is_some_and(|(_, version)| version.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"{"version":1,"target":"t","components":[
        {"name":"Qt","version":"6","license":"LGPL-3.0-only","kind":"library","source":"s","files":["qt/LGPL.txt"],"libraries":["qt*"]},
        {"name":"FFmpeg","version":"9","license":"LGPL-2.1-or-later","kind":"library","source":"s","files":["ffmpeg/COPYING"],"libraries":["avcodec-reframe"]}]}"#;

    fn package(place: &str, libraries: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let put = |path: String, text: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        put(format!("{place}/index.json"), INDEX);
        put(format!("{place}/qt/LGPL.txt"), "text");
        put(format!("{place}/ffmpeg/COPYING"), "text");
        put(format!("{place}/system/libdbus-1.so.3.txt"), "text");
        for library in libraries {
            put((*library).to_owned(), "binary");
        }
        dir
    }

    #[test]
    fn complete_packages_of_every_platform_pass() {
        let linux = [
            "usr/lib/libQt6Core.so.6",
            "usr/lib/libavcodec-reframe.so.63",
            "usr/lib/libdbus-1.so.3",
            "usr/plugins/platforms/libqxcb.so",
            "usr/qml/QtQuick/libqtquick2plugin.so",
            "usr/bin/reframe-app",
        ];
        assert_eq!(
            check(package("usr/bin/licenses", &linux).path()).unwrap(),
            5
        );
        let windows = [
            "Qt6Core.dll",
            "avcodec-reframe-63.dll",
            "platforms/qwindows.dll",
        ];
        assert_eq!(check(package("licenses", &windows).path()).unwrap(), 3);
        let mac = [
            "Contents/Frameworks/QtCore.framework/Versions/A/QtCore",
            "Contents/Frameworks/libavcodec-reframe.63.dylib",
            "Contents/PlugIns/platforms/libqcocoa.dylib",
        ];
        let mac = package("Contents/Resources/licenses", &mac);
        assert_eq!(check(mac.path()).unwrap(), 3);
    }

    #[test]
    fn an_unexplained_library_fails_and_is_named() {
        for library in [
            "usr/lib/libmystery.so.1",
            "surprise.dll",
            "x/libsneaky.dylib",
            "Contents/Frameworks/Mystery.framework/Mystery",
            // Looks like ours but is another build.
            "usr/lib/libavcodec.so.63",
        ] {
            let error = check(package("licenses", &[library]).path())
                .unwrap_err()
                .to_string();
            let name = Path::new(library).iter().next_back().unwrap();
            let name = name
                .to_string_lossy()
                .replace("Mystery", "Mystery.framework");
            assert!(error.contains(&name), "{error}");
        }
    }

    #[test]
    fn a_missing_or_empty_text_and_a_missing_folder_fail() {
        let dir = package("licenses", &[]);
        std::fs::remove_file(dir.path().join("licenses/qt/LGPL.txt")).unwrap();
        std::fs::write(dir.path().join("licenses/ffmpeg/COPYING"), " \n").unwrap();
        let error = check(dir.path()).unwrap_err().to_string();
        assert!(error.contains("qt/LGPL.txt") && error.contains("ffmpeg/COPYING"));
        assert!(check(tempfile::tempdir().unwrap().path()).is_err());
    }
}
