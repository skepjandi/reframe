//! Reframe editor: a Qt Quick window over the Rust core. The binary is a thin `main` over
//! [`run`]; the code lives in this library so tests link the generated Qt glue.

pub mod app_args;
pub mod background;
pub mod clipboard;
pub mod device;
pub mod editor;
pub mod language;
pub mod media_picker;
pub mod messages;
pub mod portal;
pub mod providers;
pub mod share;
pub mod ui_driver;
pub mod updater;

use cxx_qt_lib::{QFont, QQmlApplicationEngine, QQuickStyle, QString, QUrl};

const QML_ROOT: &str = "qrc:/qt/qml/org/reframe/app/qml/";
/// The family `Theme.fontFamily` names (registered from the bundled files by `Theme.qml`).
const UI_FONT_FAMILY: &str = "Instrument Sans";

unsafe extern "C" {
    /// Defined in `cpp/frame_provider.cpp`.
    fn reframe_register_image_providers(engine: *mut core::ffi::c_void);
    /// Defined in `cpp/frame_provider.cpp`: the Reframe icon for windows, the dock and the taskbar.
    fn reframe_set_window_icon();
    /// Defined in `cpp/frame_provider.cpp`. Before the application, which starts threads.
    fn reframe_choose_qml_code();
    /// Defined in `cpp/hdr_window.cpp`.
    fn reframe_watch_hdr_windows();
    /// Defined in `cpp/language.cpp`: the engine whose texts change with the language.
    fn reframe_language_engine(engine: *mut core::ffi::c_void);
}

#[cfg(any(windows, target_os = "macos"))]
unsafe extern "C" {
    /// Defined in `cpp/window_chrome_macos.mm` and `cpp/window_chrome_windows.cpp`.
    fn reframe_adopt_window_chrome();
}

#[cfg(target_os = "android")]
unsafe extern "C" {
    /// Defined in `cpp/media_picker_android.cpp`.
    fn reframe_android_context(
        machine: *mut *mut core::ffi::c_void,
        context: *mut *mut core::ffi::c_void,
    ) -> bool;
}

/// Lets the key store reach Android's Keystore.
#[cfg(target_os = "android")]
fn share_android_context() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (mut machine, mut context) = (core::ptr::null_mut(), core::ptr::null_mut());
        // SAFETY: both pointers are valid for writing; the function writes them only when it
        // returns true.
        if unsafe { reframe_android_context(&raw mut machine, &raw mut context) } {
            // SAFETY: `machine` is the process's JavaVM and `context` a global reference that is
            // never released, so both outlive every use. `Once` keeps this from running twice.
            unsafe { ndk_context::initialize_android_context(machine, context) };
        }
    });
}

/// `reframe-app mcp --project <folder> [--read-only]`: serves a project to another program over
/// standard input and output, without a window. The packages hold no separate command line tool.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn serve_project<S: AsRef<str>>(args: &[S]) -> Option<i32> {
    use reframe_tools::policy::Mode;
    let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
    let (folder, mode) = match args.as_slice() {
        ["mcp", "--project", folder] => (folder, Mode::Edit),
        ["mcp", "--project", folder, "--read-only"] => (folder, Mode::Plan),
        ["mcp", ..] => {
            eprintln!("usage: reframe-app mcp --project <folder> [--read-only]");
            return Some(2);
        }
        _ => return None,
    };
    let own = reframe_mcp::Folders {
        settings: settings_folder(),
        models: None,
    };
    match reframe_mcp::serve_folder(std::path::Path::new(folder), mode, own) {
        Ok(()) => Some(0),
        Err(error) => {
            eprintln!("{error}");
            Some(1)
        }
    }
}

/// Where the window keeps its settings: `StandardPaths.AppConfigLocation` in `main.qml`, or the folder
/// that `REFRAME_CONFIG_DIR` names.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn settings_folder() -> Option<std::path::PathBuf> {
    let named = std::env::var_os("REFRAME_CONFIG_DIR").map(std::path::PathBuf::from);
    named.or_else(|| {
        let program = std::env::args().next().unwrap_or_default();
        let folder = language::qobject::settings_folder(&program);
        (!folder.is_empty()).then(|| folder.into())
    })
}

/// Which window the process opens, chosen from the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The editor (`--selftest` makes it quit once loaded).
    Editor,
    /// `--gallery`: every UI component in every state and layout class.
    Gallery,
    /// `--selftest-ui`: the scripted UI session; exits with its failure count.
    SelfTestUi,
}

impl Mode {
    /// The mode for the given arguments (program name excluded). `--selftest-ui` wins over
    /// `--gallery`, which wins over the plain editor.
    pub fn from_args<S: AsRef<str>>(args: &[S]) -> Mode {
        let has = |flag: &str| args.iter().any(|a| a.as_ref() == flag);
        if has("--selftest-ui") {
            Mode::SelfTestUi
        } else if has("--gallery") {
            Mode::Gallery
        } else {
            Mode::Editor
        }
    }

    /// The `qrc:` URL of the window this mode opens.
    pub fn qml_url(self) -> String {
        let file = match self {
            Mode::Editor => "main.qml",
            Mode::Gallery => "GalleryWindow.qml",
            Mode::SelfTestUi => "UiSelfTest.qml",
        };
        format!("{QML_ROOT}{file}")
    }
}

/// Opens the editor window and runs the event loop with the process arguments. Returns the exit code.
pub fn run() -> i32 {
    run_with_args(std::env::args_os().map(|arg| arg.into_encoded_bytes()))
}

/// Like [`run`] with explicit arguments: Qt's Android loader hands them to `main` instead of the process.
pub fn run_with_args<I, A>(args: I) -> i32
where
    I: IntoIterator<Item = A>,
    A: AsRef<[u8]>,
{
    // The Qt glue of each crate registers itself through an initializer. Linux links those in
    // whole, so the program must say which ones it uses; macOS only keeps what is referenced.
    cxx_qt::init_crate!(cxx_qt);
    cxx_qt::init_crate!(cxx_qt_lib);
    cxx_qt::init_crate!(reframe_app);
    cxx_qt::init_qml_module!("org.reframe.app");
    let args: Vec<Vec<u8>> = args.into_iter().map(|a| a.as_ref().to_vec()).collect();
    let text_args: Vec<String> = args
        .iter()
        .skip(1)
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if let Some(code) = serve_project(&text_args) {
        return code;
    }
    let mode = Mode::from_args(&text_args);
    // SAFETY: takes no arguments and sets an environment variable, which must not meet a thread that
    // reads one. Qt starts its threads with the application below, and we have started none. On Android
    // there are those of the system, where Qt's own loader sets variables in the same way.
    unsafe { reframe_choose_qml_code() };
    #[cfg(target_os = "linux")]
    if let Some(theme) = portal::theme(&|name| std::env::var_os(name)) {
        // SAFETY: as above, no other thread exists yet that could read the environment.
        unsafe { std::env::set_var(portal::THEME, theme) };
    }
    let mut app = app_args::gui_application_with_args(args);
    #[cfg(target_os = "android")]
    share_android_context();
    // The native styles cannot be restyled; the basic style takes our theme.
    QQuickStyle::set_style(&QString::from("Basic"));
    // The shipped sans is the application font, so nothing falls back to the platform's default
    // ("Sans Serif" does not exist on every platform and Qt warns when it has to resolve it).
    // SAFETY: takes no arguments and only calls `QGuiApplication::setWindowIcon`, which needs the
    // application constructed above.
    unsafe { reframe_set_window_icon() };
    // SAFETY: the application object exists, and this is its thread.
    unsafe { reframe_watch_hdr_windows() };
    #[cfg(any(windows, target_os = "macos"))]
    // SAFETY: the application object exists, and this is its thread.
    unsafe {
        reframe_adopt_window_chrome();
    }
    if let Some(app) = app.as_mut() {
        let mut font = QFont::default();
        font.set_family(&QString::from(UI_FONT_FAMILY));
        app.set_application_font(&font);
    }
    let mut engine = QQmlApplicationEngine::new();
    // The preview and thumbnail providers must exist before any QML asks for `image://frames/..`.
    // SAFETY: the pointer is the live engine owned by `engine` for the whole call; the C++ side
    // only calls `addImageProvider` on it.
    unsafe { reframe_register_image_providers(engine.as_mut_ptr().cast()) };
    // SAFETY: the pointer is the live engine; the C++ side forgets it when it is destroyed.
    unsafe { reframe_language_engine(engine.as_mut_ptr().cast()) };
    if let Some(mut engine) = engine.as_mut() {
        engine
            .as_mut()
            .on_object_creation_failed(|_, url| {
                eprintln!("could not load {url}");
                std::process::exit(3);
            })
            .release();
        engine.as_mut().load(&QUrl::from(mode.qml_url().as_str()));
    }
    match app.as_mut() {
        Some(app) => app.exec(),
        None => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_application_font_is_the_theme_font() {
        let theme = include_str!("../qml/Theme.qml");
        assert!(
            theme.contains(&format!("fontFamily: \"{UI_FONT_FAMILY}\"")),
            "Theme.fontFamily and UI_FONT_FAMILY disagree"
        );
    }

    #[test]
    fn no_flags_opens_the_editor() {
        assert_eq!(Mode::from_args::<&str>(&[]), Mode::Editor);
        assert_eq!(Mode::from_args(&["--selftest"]), Mode::Editor);
        assert_eq!(Mode::Editor.qml_url(), format!("{QML_ROOT}main.qml"));
    }

    #[test]
    fn gallery_and_ui_selftest_are_selected_by_flag() {
        assert_eq!(Mode::from_args(&["--gallery"]), Mode::Gallery);
        assert_eq!(Mode::from_args(&["--selftest-ui"]), Mode::SelfTestUi);
        assert_eq!(
            Mode::from_args(&["--gallery".to_owned(), "--selftest-ui".to_owned()]),
            Mode::SelfTestUi
        );
        assert!(Mode::Gallery.qml_url().ends_with("/qml/GalleryWindow.qml"));
        assert!(Mode::SelfTestUi.qml_url().ends_with("/qml/UiSelfTest.qml"));
    }
}
