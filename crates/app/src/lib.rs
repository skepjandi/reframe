//! Reframe editor: a Qt Quick window over the Rust core. The binary is a thin `main` over
//! [`run`]; the code lives in this library so tests link the generated Qt glue.

pub mod app_args;
pub mod editor;
pub mod state;

use cxx_qt_lib::{QQmlApplicationEngine, QQuickStyle, QString, QUrl};

const MAIN_QML: &str = "qrc:/qt/qml/org/reframe/app/qml/main.qml";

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
    let mut app = app_args::gui_application_with_args(args);
    // The native styles cannot be restyled; the basic style takes our theme.
    QQuickStyle::set_style(&QString::from("Basic"));
    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        engine
            .as_mut()
            .on_object_creation_failed(|_, url| {
                eprintln!("could not load {url}");
                std::process::exit(3);
            })
            .release();
        engine.as_mut().load(&QUrl::from(MAIN_QML));
    }
    match app.as_mut() {
        Some(app) => app.exec(),
        None => 1,
    }
}
