use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// The Qt modules the editor links. This list is the licensing allowlist from AGENTS.md invariant
/// 11: every entry must be offered under the LGPLv3. Adding one needs a licensing check in the PR.
const QT_MODULES: &[&str] = &["Quick", "Test"];

/// Fonts bundled into the binary (the licence texts and PROVENANCE stay in the tree).
const FONTS: &[&str] = &[
    "assets/fonts/InstrumentSans-Regular.ttf",
    "assets/fonts/InstrumentSans-Medium.ttf",
    "assets/fonts/InstrumentSans-SemiBold.ttf",
    "assets/fonts/InstrumentSans-Bold.ttf",
    "assets/fonts/JetBrainsMono-Regular.ttf",
    "assets/fonts/JetBrainsMono-Medium.ttf",
    "assets/fonts/JetBrainsMono-Bold.ttf",
];

/// The window icon (set in `lib.rs`); the rest of the brand assets are for the platform packages.
const BRAND: &[&str] = &["assets/brand/icon-256.png"];

/// Every `qml/*.qml` file. Capitalised names become component types; a file containing
/// `pragma Singleton` is registered as a singleton. New components need no edit here.
fn qml_files() -> Vec<QmlFile> {
    println!("cargo::rerun-if-changed=qml");
    let mut paths: Vec<String> = fs::read_dir("qml")
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "qml"))
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let singleton = fs::read_to_string(&path)
                .map(|text| text.contains("pragma Singleton"))
                .unwrap_or(false);
            QmlFile::from(path.as_str()).singleton(singleton)
        })
        .collect()
}

/// Embeds the Windows resources into `reframe-app.exe`: the icon Explorer, the Start menu, the taskbar
/// (pinned or running), Alt+Tab and the installer's shortcuts show, and the version block Task Manager
/// and the file's Properties page read. The window icon set at run time (`lib.rs`) covers only the
/// open window; without these resources the executable itself had no icon at all.
#[cfg(windows)]
fn embed_windows_resources() {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let mut numbers = version
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let mut next = || numbers.next().unwrap_or(0);
    let (major, minor, patch) = (next(), next(), next());
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let icon = format!("{manifest_dir}/assets/brand/reframe.ico").replace('\\', "/");
    let out_dir = std::env::var("OUT_DIR").unwrap_or_default();
    let script = std::path::Path::new(&out_dir).join("reframe.rc");
    let resource = format!(
        "1 ICON \"{icon}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {major},{minor},{patch},0\n\
         PRODUCTVERSION {major},{minor},{patch},0\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"Reframe contributors\"\n\
               VALUE \"FileDescription\", \"Reframe\"\n\
               VALUE \"FileVersion\", \"{version}\"\n\
               VALUE \"InternalName\", \"reframe-app\"\n\
               VALUE \"LegalCopyright\", \"Mozilla Public License 2.0\"\n\
               VALUE \"OriginalFilename\", \"reframe-app.exe\"\n\
               VALUE \"ProductName\", \"Reframe\"\n\
               VALUE \"ProductVersion\", \"{version}\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x409, 1200\n\
           END\n\
         END\n"
    );
    println!("cargo::rerun-if-changed=assets/brand/reframe.ico");
    if fs::write(&script, resource).is_err() {
        println!("cargo::error=could not write the Windows resource script");
        return;
    }
    embed_resource::compile(&script, embed_resource::NONE)
        .manifest_required()
        .unwrap_or_else(|error| println!("cargo::error=could not embed the Windows icon: {error}"));
}

#[cfg(not(windows))]
fn embed_windows_resources() {}

/// The licence folder whose index and texts the build embeds. `scripts/android-build.sh` and
/// `scripts/ios-build.sh` point it at the folder `cargo xtask licenses` writes. Without it the build
/// embeds no texts and `licenses.rs` serves the built-in reframe texts.
const LICENSES_DIR: &str = "REFRAME_LICENSES_DIR";

/// Writes `embedded_licenses.rs` into `OUT_DIR`, which `licenses.rs` includes. Every text the index
/// lists must be in the folder, inside it and UTF-8; a broken folder fails the build.
fn embed_licenses() -> Result<(), String> {
    println!("cargo::rerun-if-env-changed={LICENSES_DIR}");
    let out_dir = std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    let table = match std::env::var_os(LICENSES_DIR) {
        None => {
            "const EMBEDDED: Embedded<'static> = Embedded { index: None, files: &[] };\n".to_owned()
        }
        Some(dir) => {
            let dir = std::path::absolute(&dir)
                .map_err(|error| format!("{LICENSES_DIR} is not a usable path: {error}"))?;
            licenses_table(&dir)?
        }
    };
    let path = Path::new(&out_dir).join("embedded_licenses.rs");
    fs::write(&path, table).map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn licenses_table(dir: &Path) -> Result<String, String> {
    let index_path = dir.join("index.json");
    println!("cargo::rerun-if-changed={}", index_path.display());
    let text = fs::read_to_string(&index_path).map_err(|error| {
        format!(
            "the licence index {} could not be read: {error}",
            index_path.display()
        )
    })?;
    let index: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("the licence index is not valid: {error}"))?;
    if index["version"] != 1 {
        return Err("the licence index must have version 1".to_owned());
    }
    let components = index["components"]
        .as_array()
        .ok_or("the licence index has no components list")?;
    let mut files = BTreeSet::new();
    for component in components {
        let listed = component["files"]
            .as_array()
            .ok_or("a licence component has no files list")?;
        for file in listed {
            let file = file
                .as_str()
                .ok_or("a licence index file entry is not a string")?;
            if !is_relative(file) {
                return Err(format!(
                    "the licence index lists {file}, which is not a relative path inside the folder"
                ));
            }
            files.insert(file.to_owned());
        }
    }
    let root = fs::canonicalize(dir)
        .map_err(|error| format!("{} could not be read: {error}", dir.display()))?;
    let mut entries = String::new();
    for file in &files {
        let path = dir.join(file);
        println!("cargo::rerun-if-changed={}", path.display());
        let resolved = fs::canonicalize(&path)
            .map_err(|error| format!("the licence text {file} is listed but missing: {error}"))?;
        if !resolved.starts_with(&root) {
            return Err(format!(
                "the licence text {file} is outside the licences folder"
            ));
        }
        fs::read_to_string(&resolved)
            .map_err(|error| format!("the licence text {file} is not UTF-8: {error}"))?;
        entries.push_str(&format!(
            "        ({file:?}, include_str!({:?})),\n",
            path.to_string_lossy()
        ));
    }
    Ok(format!(
        "const EMBEDDED: Embedded<'static> = Embedded {{\n    index: Some(include_str!({:?})),\n    files: &[\n{entries}    ],\n}};\n",
        index_path.to_string_lossy()
    ))
}

/// The rule `licenses.rs` applies to every index path at run time.
fn is_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn main() {
    if let Err(error) = embed_licenses() {
        println!("cargo::error={error}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        embed_windows_resources();
    }
    let module = QmlModule::new("org.reframe.app").qml_files(qml_files());
    let mut builder = CxxQtBuilder::new_qml_module(module)
        .qrc_resources(FONTS.iter().chain(BRAND.iter()).copied());
    for module in QT_MODULES {
        builder = builder.qt_module(module);
    }
    // The Android Import pickers' JNI glue; the iOS one is `ios/media_picker.mm`, linked by CMake.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        builder = builder.cpp_file("cpp/media_picker_android.cpp");
    }
    builder
        .files([
            "src/editor.rs",
            "src/app_args.rs",
            "src/ui_driver.rs",
            "src/updater.rs",
        ])
        .cpp_file("cpp/ui_driver.cpp")
        .cpp_file("cpp/frame_provider.cpp")
        .include_dir("cpp")
        .build();
}
