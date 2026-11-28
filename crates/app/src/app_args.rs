//! Construction of the `QGuiApplication` from explicit arguments.
//!
//! `QGuiApplication::new()` in cxx-qt-lib reads `std::env::args_os()`, which is empty in a library
//! that Qt's Android loader `dlopen`s (Rust's std only captures `argv` for executables and glibc).
//! This binds the very C++ function `new()` calls, so the arguments Qt hands to `main` can be passed
//! through. Upstreamable as `QGuiApplication::with_args` in cxx-qt-lib.

#[cxx_qt::bridge]
pub mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
        include!("cxx-qt-lib/core/qvector/qvector_QByteArray.h");
        type QVector_QByteArray = cxx_qt_lib::QVector<QByteArray>;
        include!("cxx-qt-lib/qguiapplication.h");
        type QGuiApplication = cxx_qt_lib::QGuiApplication;
    }

    #[namespace = "rust::cxxqtlib1"]
    unsafe extern "C++" {
        #[rust_name = "gui_application_from_args"]
        fn qguiapplicationNew(args: &QVector_QByteArray) -> UniquePtr<QGuiApplication>;
    }
}

use cxx_qt_lib::{QByteArray, QGuiApplication, QVector};

/// Builds the application from raw argument bytes (the first entry is the program name, as in `argv`).
pub fn gui_application_with_args<I, A>(args: I) -> cxx::UniquePtr<QGuiApplication>
where
    I: IntoIterator<Item = A>,
    A: AsRef<[u8]>,
{
    let mut vector = QVector::<QByteArray>::default();
    for arg in args {
        vector.append(QByteArray::from(arg.as_ref()));
    }
    ffi::gui_application_from_args(&vector)
}
