//! `UiDriver`: the scripted session's hands. It synthesizes pointer, touch, wheel and key events
//! into the window, renders on demand, reads pixels, captures Qt's warning log and reports results
//! on stdout. The event synthesis is C++ (`cpp/ui_driver.cpp`); this file is the QML-facing glue.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[namespace = "reframe_ui"]
    unsafe extern "C++" {
        include!("ui_driver.h");
        #[cxx_name = "install_log_capture"]
        fn ui_install_log_capture();
        #[cxx_name = "captured_log"]
        fn ui_captured_log() -> String;
        #[cxx_name = "clear_log"]
        fn ui_clear_log();
        #[cxx_name = "mouse"]
        fn ui_mouse(kind: i32, x: f64, y: f64, button: i32, mods: i32) -> bool;
        #[cxx_name = "wheel"]
        fn ui_wheel(x: f64, y: f64, dx: f64, dy: f64, mods: i32) -> bool;
        #[cxx_name = "key"]
        fn ui_key(kind: i32, key: i32, mods: i32, text: &str) -> bool;
        #[cxx_name = "touch"]
        fn ui_touch(kind: i32, id: i32, x: f64, y: f64) -> bool;
        #[cxx_name = "pixel"]
        fn ui_pixel(x: i32, y: i32) -> u32;
        #[cxx_name = "settle"]
        fn ui_settle();
        #[cxx_name = "wait_ms"]
        fn ui_wait(ms: i32);
        #[cxx_name = "a11y_scan"]
        fn ui_a11y_scan() -> String;
        #[cxx_name = "focus_name"]
        fn ui_focus_name() -> String;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        type UiDriver = super::UiDriverRust;

        #[qinvokable]
        fn mouse(self: &UiDriver, kind: i32, x: f64, y: f64, button: i32, mods: i32) -> bool;
        #[qinvokable]
        fn wheel(self: &UiDriver, x: f64, y: f64, dx: f64, dy: f64, mods: i32) -> bool;
        #[qinvokable]
        fn key(self: &UiDriver, kind: i32, key: i32, mods: i32, text: &QString) -> bool;
        #[qinvokable]
        fn touch(self: &UiDriver, kind: i32, id: i32, x: f64, y: f64) -> bool;
        #[qinvokable]
        fn pixel(self: &UiDriver, x: i32, y: i32) -> u32;
        #[qinvokable]
        fn settle(self: &UiDriver);
        #[qinvokable]
        fn wait(self: &UiDriver, ms: i32);
        #[qinvokable]
        #[cxx_name = "a11yScan"]
        fn a11y_scan(self: &UiDriver) -> QString;
        #[qinvokable]
        #[cxx_name = "focusName"]
        fn focus_name(self: &UiDriver) -> QString;
        #[qinvokable]
        #[cxx_name = "captureLog"]
        fn capture_log(self: &UiDriver);
        #[qinvokable]
        fn log(self: &UiDriver) -> QString;
        #[qinvokable]
        #[cxx_name = "clearLog"]
        fn clear_log(self: &UiDriver);
        #[qinvokable]
        fn report(self: &UiDriver, line: &QString);
    }
}

use cxx_qt_lib::QString;

/// No state: every call goes straight to the window.
#[derive(Default)]
pub struct UiDriverRust;

impl qobject::UiDriver {
    pub fn mouse(&self, kind: i32, x: f64, y: f64, button: i32, mods: i32) -> bool {
        qobject::ui_mouse(kind, x, y, button, mods)
    }
    pub fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64, mods: i32) -> bool {
        qobject::ui_wheel(x, y, dx, dy, mods)
    }
    pub fn key(&self, kind: i32, key: i32, mods: i32, text: &QString) -> bool {
        qobject::ui_key(kind, key, mods, &text.to_string())
    }
    pub fn touch(&self, kind: i32, id: i32, x: f64, y: f64) -> bool {
        qobject::ui_touch(kind, id, x, y)
    }
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        qobject::ui_pixel(x, y)
    }
    pub fn settle(&self) {
        qobject::ui_settle();
    }
    /// Runs the event loop for `ms` milliseconds so transitions and timers finish.
    pub fn wait(&self, ms: i32) {
        qobject::ui_wait(ms);
    }
    pub fn a11y_scan(&self) -> QString {
        QString::from(&qobject::ui_a11y_scan())
    }
    pub fn focus_name(&self) -> QString {
        QString::from(&qobject::ui_focus_name())
    }
    pub fn capture_log(&self) {
        qobject::ui_install_log_capture();
    }
    pub fn log(&self) -> QString {
        QString::from(&qobject::ui_captured_log())
    }
    pub fn clear_log(&self) {
        qobject::ui_clear_log();
    }
    /// One result line on stdout, prefixed so the Rust test can tell it from Qt's own log lines.
    pub fn report(&self, line: &QString) {
        println!("UITEST {line}");
    }
}
