//! The updater's state machine, free of Qt and of threads. The app's QObject owns one, starts the
//! `begin_*` jobs on worker threads and feeds the results to the `finish_*` methods; QML reads the
//! [`Controller::snapshot_json`].

use std::path::PathBuf;

use serde::Serialize;

use crate::error::{Result, UpdateError};
use crate::install::Target;
use crate::prefs::Prefs;
use crate::release::{Offer, Platform};
use crate::version::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    /// Installed; the new version runs after a restart.
    Ready,
    Failed,
}

#[derive(Serialize)]
struct Snapshot<'a> {
    supported: bool,
    reason: &'a str,
    auto_check: bool,
    phase: Phase,
    current: String,
    latest: String,
    notes: &'a str,
    downloaded: u64,
    total: u64,
    error: &'a str,
}

pub struct Controller {
    current: Version,
    target: Option<Target>,
    reason: String,
    config_dir: Option<PathBuf>,
    prefs: Prefs,
    phase: Phase,
    offer: Option<Offer>,
    downloaded: u64,
    error: String,
}

impl Controller {
    /// `target` is the installation to update, or why there is none.
    pub fn new(current: Version, target: Result<Target>) -> Controller {
        let (target, reason) = match target {
            Ok(target) => (Some(target), String::new()),
            Err(error) => (None, error.to_string()),
        };
        Controller {
            current,
            target,
            reason,
            config_dir: None,
            prefs: Prefs::default(),
            phase: Phase::Idle,
            offer: None,
            downloaded: 0,
            error: String::new(),
        }
    }

    pub fn supported(&self) -> bool {
        self.target.is_some()
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    /// Loads the user's choices from `dir` (and keeps writing them there).
    pub fn set_config_dir(&mut self, dir: PathBuf) {
        self.prefs = Prefs::load(&dir);
        self.config_dir = Some(dir);
    }

    pub fn check_due(&self, now: u64) -> bool {
        self.supported() && self.prefs.check_due(now)
    }

    pub fn set_auto_check(&mut self, on: bool) {
        self.prefs.auto_check = on;
        self.error = self
            .save_prefs()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
    }

    fn save_prefs(&self) -> Result<()> {
        self.config_dir
            .as_ref()
            .map_or(Ok(()), |dir| self.prefs.store(dir))
    }

    fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Checking | Phase::Downloading | Phase::Ready
        )
    }

    /// Starts a check; `None` when unsupported or something is already running.
    pub fn begin_check(&mut self) -> Option<(Version, Platform)> {
        let platform = self.target.as_ref()?.platform();
        if self.busy() {
            return None;
        }
        self.phase = Phase::Checking;
        self.error.clear();
        Some((self.current, platform))
    }

    pub fn finish_check(&mut self, result: Result<Option<Offer>>, now: u64) {
        match result {
            Ok(Some(offer)) => {
                self.offer = Some(offer);
                self.phase = Phase::Available;
            }
            Ok(None) => {
                self.offer = None;
                self.phase = Phase::UpToDate;
            }
            Err(error) => self.fail(&error),
        }
        if self.phase != Phase::Failed {
            self.prefs.last_check = now;
            let _ = self.save_prefs();
        }
    }

    /// Starts the install of the offered release; `None` unless one is waiting.
    pub fn begin_install(&mut self) -> Option<(Offer, Target)> {
        if self.phase != Phase::Available {
            return None;
        }
        let (offer, target) = (self.offer.clone()?, self.target.clone()?);
        self.phase = Phase::Downloading;
        self.downloaded = 0;
        self.error.clear();
        Some((offer, target))
    }

    pub fn progress(&mut self, downloaded: u64) {
        self.downloaded = downloaded;
    }

    pub fn finish_install(&mut self, result: Result<()>) {
        match result {
            Ok(()) => self.phase = Phase::Ready,
            Err(error) => self.fail(&error),
        }
    }

    fn fail(&mut self, error: &UpdateError) {
        self.phase = Phase::Failed;
        self.error = error.to_string();
    }

    /// Starts the installed version as a new process; only after a finished install. `false` (with
    /// the reason in the snapshot) when it could not be started: the caller then must not quit.
    pub fn relaunch(&mut self) -> bool {
        let result = match (&self.target, self.phase) {
            (Some(target), Phase::Ready) => target.relaunch(),
            _ => Err(UpdateError::Unsupported("no update has been installed")),
        };
        match result {
            Ok(()) => true,
            Err(error) => {
                self.error = error.to_string();
                false
            }
        }
    }

    pub fn snapshot_json(&self) -> String {
        let offer = self.offer.as_ref();
        let snapshot = Snapshot {
            supported: self.supported(),
            reason: &self.reason,
            auto_check: self.prefs.auto_check,
            phase: self.phase,
            current: self.current.to_string(),
            latest: offer.map(|o| o.version.to_string()).unwrap_or_default(),
            notes: offer.map_or("", |o| o.notes.as_str()),
            downloaded: self.downloaded,
            total: offer.map_or(0, |o| o.asset.size),
            error: &self.error,
        };
        serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::Asset;

    fn offer() -> Offer {
        Offer {
            version: "1.1.0".parse().unwrap(),
            notes: "fixes".into(),
            asset: Asset {
                name: "Reframe-linux-x86_64.AppImage",
                url: "https://dl/app".into(),
                size: 500,
            },
            checksums_url: "https://dl/sums".into(),
            signature_url: "https://dl/sums.sig".into(),
        }
    }

    fn supported() -> Controller {
        let target = Target::AppImage(PathBuf::from("/tmp/Reframe.AppImage"));
        Controller::new("1.0.0".parse().unwrap(), Ok(target))
    }

    fn json(controller: &Controller) -> serde_json::Value {
        serde_json::from_str(&controller.snapshot_json()).unwrap()
    }

    #[test]
    fn an_unsupported_install_never_starts_anything() {
        let mut c = Controller::new(
            "1.0.0".parse().unwrap(),
            Err(UpdateError::Unsupported(
                "it is distributed through a store",
            )),
        );
        assert!(c.begin_check().is_none());
        assert!(c.begin_install().is_none());
        assert!(!c.check_due(u64::MAX));
        let snapshot = json(&c);
        assert_eq!(snapshot["supported"], false);
        assert!(snapshot["reason"].as_str().unwrap().contains("store"));
    }

    #[test]
    fn check_then_install_walks_the_phases() {
        let mut c = supported();
        let (current, platform) = c.begin_check().unwrap();
        assert_eq!(
            (current.to_string(), platform),
            ("1.0.0".into(), Platform::LinuxX64)
        );
        assert_eq!(json(&c)["phase"], "checking");
        assert!(c.begin_check().is_none(), "one check at a time");

        c.finish_check(Ok(Some(offer())), 10);
        let snapshot = json(&c);
        assert_eq!(snapshot["phase"], "available");
        assert_eq!(
            (snapshot["latest"].as_str(), snapshot["total"].as_u64()),
            (Some("1.1.0"), Some(500))
        );

        let (offered, _) = c.begin_install().unwrap();
        assert_eq!(offered.version.to_string(), "1.1.0");
        c.progress(250);
        assert_eq!(json(&c)["downloaded"], 250);
        assert!(c.begin_check().is_none() && c.begin_install().is_none());

        c.finish_install(Ok(()));
        assert_eq!(c.phase(), Phase::Ready);
        assert!(c.begin_check().is_none(), "a restart is pending");
    }

    #[test]
    fn failures_are_reported_and_allow_another_check() {
        let mut c = supported();
        c.begin_check().unwrap();
        c.finish_check(Err(UpdateError::Network("offline".into())), 10);
        let snapshot = json(&c);
        assert_eq!(snapshot["phase"], "failed");
        assert!(snapshot["error"].as_str().unwrap().contains("offline"));
        assert!(c.begin_check().is_some());
        assert_eq!(json(&c)["error"], "");

        c.finish_check(Ok(Some(offer())), 10);
        c.begin_install().unwrap();
        c.finish_install(Err(UpdateError::ChecksumMismatch));
        assert_eq!(c.phase(), Phase::Failed);
        assert!(c.begin_install().is_none());
    }

    #[test]
    fn up_to_date_clears_the_offer() {
        let mut c = supported();
        c.begin_check().unwrap();
        c.finish_check(Ok(Some(offer())), 10);
        c.begin_check().unwrap();
        c.finish_check(Ok(None), 20);
        assert_eq!(json(&c)["phase"], "up_to_date");
        assert!(c.begin_install().is_none());
    }

    #[test]
    fn relaunch_is_refused_before_an_install_finished() {
        let mut c = supported();
        assert!(!c.relaunch());
        assert!(json(&c)["error"].as_str().unwrap().contains("no update"));
    }

    #[test]
    fn choices_persist_and_throttle_the_automatic_check() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = supported();
        c.set_config_dir(dir.path().into());
        assert!(!c.check_due(u64::MAX), "off until the user opts in");

        c.set_auto_check(true);
        assert!(c.check_due(1_000_000));
        c.begin_check().unwrap();
        c.finish_check(Ok(None), 1_000_000);
        assert!(!c.check_due(1_000_001));

        let mut restarted = supported();
        restarted.set_config_dir(dir.path().into());
        assert_eq!(json(&restarted)["auto_check"], true);
        assert!(!restarted.check_due(1_000_001));
        assert!(restarted.check_due(1_000_000 + crate::prefs::CHECK_INTERVAL_SECS));
    }

    #[test]
    fn a_failed_check_does_not_postpone_the_next_automatic_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = supported();
        c.set_config_dir(dir.path().into());
        c.set_auto_check(true);
        c.begin_check().unwrap();
        c.finish_check(Err(UpdateError::Network("offline".into())), 1_000_000);
        assert!(c.check_due(1_000_001));
    }
}
