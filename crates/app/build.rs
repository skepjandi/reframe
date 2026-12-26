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

/// Compiled by `shaders/build.sh`.
const SHADERS: &[&str] = &["shaders/hdr_view.frag.qsb"];
/// Picture assets used by the included sticker picker.
const STICKERS: &[&str] = &[
    "assets/packs/stickers/arrow.png",
    "assets/packs/stickers/burst.png",
    "assets/packs/stickers/frame.png",
    "assets/packs/stickers/heart.png",
    "assets/packs/stickers/speech-bubble.png",
    "assets/packs/stickers/star.png",
];

/// Qt's headers for what draws a window. They are beside the public ones, in a folder named after
/// the version. `cpp/hdr_window.cpp` does without when they are missing.
fn rendering_headers() -> Option<std::path::PathBuf> {
    let programs = std::env::var("QMAKE").into_iter();
    let programs = programs.chain(["qmake6", "qmake"].map(str::to_owned));
    let query = |program: &str, what: &str| {
        let output = std::process::Command::new(program)
            .args(["-query", what])
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
        (output.status.success() && !text.is_empty()).then_some(text)
    };
    let (program, version) = programs
        .into_iter()
        .find_map(|program| query(&program, "QT_VERSION").map(|version| (program, version)))?;
    let libraries =
        query(&program, "QT_INSTALL_LIBS").map(|libs| libs + "/QtGui.framework/Headers");
    let headers = query(&program, "QT_INSTALL_HEADERS").map(|headers| headers + "/QtGui");
    [libraries, headers]
        .into_iter()
        .flatten()
        .map(|folder| std::path::Path::new(&folder).join(&version).join("QtGui"))
        .find(|folder| folder.join("rhi/qrhi.h").exists())
}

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

/// The compiled catalogues of all languages (`scripts/update-translations.sh`).
fn catalogues() -> Vec<String> {
    println!("cargo::rerun-if-changed=i18n");
    let files = fs::read_dir("i18n").into_iter().flatten();
    let names = files.filter_map(|file| file.ok()?.file_name().into_string().ok());
    let mut names: Vec<_> = names.filter(|name| name.ends_with(".qm")).collect();
    names.sort();
    names
        .into_iter()
        .map(|name| format!("i18n/{name}"))
        .collect()
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        embed_windows_resources();
    }
    let module = QmlModule::new("org.reframe.app").qml_files(qml_files());
    let mut builder = CxxQtBuilder::new_qml_module(module)
        .qrc_resources(FONTS.iter().chain(BRAND).chain(SHADERS).chain(STICKERS).copied())
        .qrc_resources(catalogues());
    for module in QT_MODULES {
        builder = builder.qt_module(module);
    }
    // The JNI glue of the Import pickers and of work in the background; for iOS both are Objective-C++
    // files in `ios/`, linked by CMake.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        builder = builder
            .cpp_file("cpp/media_picker_android.cpp")
            .cpp_file("cpp/background_android.cpp");
    }
    // What Qt cannot say about the frame of the window (qml/WindowChrome.qml).
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => {
            builder = builder.cpp_file("cpp/window_chrome_macos.mm");
            println!("cargo::rustc-link-lib=framework=AppKit");
        }
        Ok("windows") => {
            builder = builder.cpp_file("cpp/window_chrome_windows.cpp");
            println!("cargo::rustc-link-lib=user32");
            println!("cargo::rustc-link-lib=shell32");
        }
        _ => {}
    }
    // Without it MSVC reads our sources in the code page of the computer.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // SAFETY: it only says how the sources are written.
        builder = unsafe {
            builder.cc_builder(|cc| {
                cc.flag("/utf-8");
            })
        };
    }
    if let Some(headers) = rendering_headers() {
        // SAFETY: it only adds a folder to look for headers in.
        builder = unsafe {
            builder.cc_builder(|cc| {
                cc.include(&headers);
            })
        };
    }
    builder
        .files([
            "src/editor.rs",
            "src/app_args.rs",
            "src/language.rs",
            "src/ui_driver.rs",
            "src/updater.rs",
        ])
        .cpp_file("cpp/language.cpp")
        .cpp_file("cpp/ui_driver.cpp")
        .cpp_file("cpp/frame_provider.cpp")
        .cpp_file("cpp/hdr_window.cpp")
        .include_dir("cpp")
        .build();
}
