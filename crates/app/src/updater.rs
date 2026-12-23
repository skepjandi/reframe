//! The QObject behind the Updates dialog. All logic lives in `reframe-update` (a Qt-free state
//! machine plus the check and install jobs); this file starts the jobs on worker threads and
//! publishes the state as JSON for QML.
//!
//! Nothing touches the network until the user opens the dialog and checks, or has turned on the
//! check at start-up (`Updates` preferences, off by default). Store builds and development runs
//! publish `supported: false` and QML hides the entry.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, state)]
        type Updater = super::UpdaterRust;

        /// Where the update preferences are kept; runs the start-up check when the user enabled it.
        #[qinvokable]
        #[cxx_name = "setConfigDir"]
        fn set_config_dir(self: Pin<&mut Self>, dir: &QString);

        /// Looks for a newer release.
        #[qinvokable]
        fn check(self: Pin<&mut Self>);

        /// Downloads, verifies and installs the release `check` found.
        #[qinvokable]
        fn install(self: Pin<&mut Self>);

        /// Turns the check at start-up on or off.
        #[qinvokable]
        #[cxx_name = "setAutoCheck"]
        fn set_auto_check(self: Pin<&mut Self>, on: bool);

        /// Starts the installed version. When it returns `true` the caller quits.
        #[qinvokable]
        fn restart(self: Pin<&mut Self>) -> bool;
    }

    impl cxx_qt::Threading for Updater {}
}

use core::pin::Pin;
use std::time::{SystemTime, UNIX_EPOCH};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use reframe_update::{Controller, Fetch, Result, Target, UpdateError, Version};

use reframe_session::dispatch::path_from_url;

pub struct UpdaterRust {
    controller: Controller,
    state: QString,
}

impl Default for UpdaterRust {
    fn default() -> Self {
        let current = env!("CARGO_PKG_VERSION")
            .parse()
            .unwrap_or_else(|_| Version::default());
        let controller = Controller::new(current, Target::current());
        UpdaterRust {
            state: QString::from(&controller.snapshot_json()),
            controller,
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The HTTPS transport exists only in the builds that ship on GitHub Releases.
#[cfg(any(windows, target_os = "linux"))]
fn transport() -> Result<Box<dyn Fetch>> {
    Ok(Box::new(reframe_update::Http::new()?))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn transport() -> Result<Box<dyn Fetch>> {
    Err(UpdateError::Unsupported(
        "this build has no update transport",
    ))
}

fn spawn(name: &str, job: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(job)
        .map(|_| ())
}

impl qobject::Updater {
    fn publish(mut self: Pin<&mut Self>) {
        let json = self.rust().controller.snapshot_json();
        self.as_mut().set_state(QString::from(&json));
    }

    fn start_check(mut self: Pin<&mut Self>) {
        let Some((current, platform)) = self.as_mut().rust_mut().controller.begin_check() else {
            return;
        };
        let notify = self.qt_thread();
        let started = spawn("reframe-update-check", move || {
            let result =
                transport().and_then(|fetch| reframe_update::check(&*fetch, current, platform));
            let _ = notify.queue(move |mut updater| {
                updater
                    .as_mut()
                    .rust_mut()
                    .controller
                    .finish_check(result, now());
                updater.publish();
            });
        });
        if let Err(error) = started {
            let failure = Err(UpdateError::Network(error.to_string()));
            self.as_mut()
                .rust_mut()
                .controller
                .finish_check(failure, now());
        }
        self.publish();
    }

    pub fn set_config_dir(mut self: Pin<&mut Self>, dir: &QString) {
        let dir = path_from_url(&dir.to_string());
        self.as_mut().rust_mut().controller.set_config_dir(dir);
        if let Some(target) = self.rust().controller.target().cloned() {
            let _ = spawn("reframe-update-cleanup", move || target.clean_leftovers());
        }
        if self.rust().controller.check_due(now()) {
            self.as_mut().start_check();
        }
        self.publish();
    }

    pub fn check(self: Pin<&mut Self>) {
        self.start_check();
    }

    pub fn install(mut self: Pin<&mut Self>) {
        let Some((offer, target)) = self.as_mut().rust_mut().controller.begin_install() else {
            return;
        };
        let notify = self.qt_thread();
        let started = spawn("reframe-update-install", move || {
            let progress_notify = notify.clone();
            let total = offer.asset.size.max(1);
            let mut last_percent = u64::MAX;
            let mut progress = move |done: u64| {
                let percent = done * 100 / total;
                if percent != last_percent {
                    last_percent = percent;
                    let _ = progress_notify.queue(move |mut updater| {
                        updater.as_mut().rust_mut().controller.progress(done);
                        updater.publish();
                    });
                }
            };
            let result = transport()
                .and_then(|fetch| reframe_update::apply(&*fetch, &offer, &target, &mut progress));
            let _ = notify.queue(move |mut updater| {
                updater
                    .as_mut()
                    .rust_mut()
                    .controller
                    .finish_install(result);
                updater.publish();
            });
        });
        if let Err(error) = started {
            let failure = Err(UpdateError::Network(error.to_string()));
            self.as_mut().rust_mut().controller.finish_install(failure);
        }
        self.publish();
    }

    pub fn set_auto_check(mut self: Pin<&mut Self>, on: bool) {
        self.as_mut().rust_mut().controller.set_auto_check(on);
        self.publish();
    }

    pub fn restart(mut self: Pin<&mut Self>) -> bool {
        let started = self.as_mut().rust_mut().controller.relaunch();
        self.publish();
        started
    }
}
