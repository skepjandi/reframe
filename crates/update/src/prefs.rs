//! The user's update choices: a small JSON file in the app's config directory. Checking for
//! updates is **off until the user turns it on**; a missing or damaged file reads as the defaults.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, UpdateError};

pub const PREFS_FILE: &str = "updates.json";
/// An automatic check runs at most this often.
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const MAX_FILE_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Look for a newer release when the app starts.
    pub auto_check: bool,
    /// Unix time of the last check, automatic or manual.
    pub last_check: u64,
}

fn file(dir: &Path) -> PathBuf {
    dir.join(PREFS_FILE)
}

impl Prefs {
    pub fn load(dir: &Path) -> Prefs {
        let path = file(dir);
        match fs::metadata(&path) {
            Ok(meta) if meta.len() <= MAX_FILE_BYTES => fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default(),
            _ => Prefs::default(),
        }
    }

    /// Writes the file atomically (`.part`, then rename).
    pub fn store(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).map_err(|e| UpdateError::io(dir.display().to_string(), e))?;
        let json =
            serde_json::to_string_pretty(self).map_err(|e| UpdateError::Release(e.to_string()))?;
        let target = file(dir);
        let part = dir.join(format!("{PREFS_FILE}.part"));
        fs::write(&part, json).map_err(|e| UpdateError::io(part.display().to_string(), e))?;
        fs::rename(&part, &target).map_err(|e| UpdateError::io(target.display().to_string(), e))
    }

    /// Whether the start-up check should run at unix time `now`.
    pub fn check_due(&self, now: u64) -> bool {
        self.auto_check && now.saturating_sub(self.last_check) >= CHECK_INTERVAL_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_is_off_by_default_and_for_damaged_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!Prefs::load(dir.path()).auto_check);
        for bad in ["", "{", "[]", "null", "{\"auto_check\":\"yes\"}"] {
            fs::write(dir.path().join(PREFS_FILE), bad).unwrap();
            assert_eq!(Prefs::load(dir.path()), Prefs::default(), "{bad:?}");
        }
        fs::write(dir.path().join(PREFS_FILE), "x".repeat(20_000)).unwrap();
        assert_eq!(Prefs::load(dir.path()), Prefs::default());
    }

    #[test]
    fn prefs_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = Prefs {
            auto_check: true,
            last_check: 1234,
        };
        prefs.store(&dir.path().join("nested")).unwrap();
        assert_eq!(Prefs::load(&dir.path().join("nested")), prefs);
    }

    #[test]
    fn an_automatic_check_is_due_once_a_day_and_only_when_enabled() {
        let on = Prefs {
            auto_check: true,
            last_check: 1000,
        };
        assert!(!on.check_due(1000 + CHECK_INTERVAL_SECS - 1));
        assert!(on.check_due(1000 + CHECK_INTERVAL_SECS));
        assert!(!Prefs::default().check_due(u64::MAX));
        assert!(!on.check_due(0), "a clock set back never panics");
    }
}
