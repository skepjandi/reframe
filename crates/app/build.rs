use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

/// The Qt modules the editor links. This list is the licensing allowlist from AGENTS.md invariant
/// 11: every entry must be offered under the LGPLv3. Adding one needs a licensing check in the PR.
const QT_MODULES: &[&str] = &["Quick"];

fn main() {
    let module = QmlModule::new("org.reframe.app")
        .qml_file("qml/main.qml")
        .qml_file(QmlFile::from("qml/Theme.qml").singleton(true))
        .qml_files(["qml/Panel.qml"]);
    let mut builder = CxxQtBuilder::new_qml_module(module);
    for module in QT_MODULES {
        builder = builder.qt_module(module);
    }
    builder.files(["src/editor.rs", "src/app_args.rs"]).build();
}
