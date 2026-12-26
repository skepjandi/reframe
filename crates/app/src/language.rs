//! `Language`: which language the interface is shown in. Text in QML goes through `qsTr`; names and
//! messages from Rust go through `Language.of`, which finds them by their English text.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[namespace = "reframe_ui"]
    unsafe extern "C++" {
        include!("language.h");
        fn set_language(code: &str) -> String;
        fn languages() -> Vec<String>;
        fn right_to_left() -> bool;
        fn translated(text: &str) -> String;
        fn settings_folder(program: &str) -> String;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// `shown` is the language on screen; it changes after `choose`.
        #[qproperty(QString, shown)]
        #[qproperty(bool, mirrored)]
        type Language = super::LanguageRust;

        /// Shows another language at once. `""` follows the system.
        #[qinvokable]
        fn choose(self: Pin<&mut Language>, code: &QString);
        /// The codes that can be chosen.
        #[qinvokable]
        fn known(self: &Language) -> QStringList;
        /// A name or a message from Rust in the shown language. `_shown` makes a binding follow it.
        #[qinvokable]
        fn of(self: &Language, text: &QString, _shown: &QString) -> QString;
    }
}

use std::pin::Pin;

use cxx_qt_lib::{QString, QStringList};

pub struct LanguageRust {
    shown: QString,
    mirrored: bool,
}

impl Default for LanguageRust {
    fn default() -> LanguageRust {
        LanguageRust {
            shown: QString::from("en"),
            mirrored: false,
        }
    }
}

impl qobject::Language {
    pub fn choose(mut self: Pin<&mut Self>, code: &QString) {
        let shown = qobject::set_language(&code.to_string());
        self.as_mut().set_mirrored(qobject::right_to_left());
        self.set_shown(QString::from(&shown));
    }

    pub fn known(&self) -> QStringList {
        let mut known = QStringList::default();
        for code in qobject::languages() {
            known.append(QString::from(&code));
        }
        known
    }

    pub fn of(&self, text: &QString, _shown: &QString) -> QString {
        let translate = |text: &str| qobject::translated(text);
        QString::from(&crate::messages::translated(&text.to_string(), &translate))
    }
}
