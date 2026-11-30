use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};
use std::fs;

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

fn main() {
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
