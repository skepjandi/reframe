//! What generated media cost, and which services the user connected.
//!
//! What was begun is written down before it is sent, so that after a crash it counts as paid and is
//! told, and is never sent a second time by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use reframe_agent::generate::{Studio, dollars};
use serde::{Deserialize, Serialize};

use super::Outcome;

const FILE: &str = "generated.json";
const MAX_BYTES: u64 = 1 << 20;
const MAX_NOTES: usize = 20;
/// Cents for one project, until the user sets something else.
const LIMIT: u64 = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Spending {
    cents: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u64>,
}

/// A request that is under way.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Begun {
    number: u64,
    project: PathBuf,
    what: String,
    cents: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Record {
    on: bool,
    /// Pictures of the user may go to services. They are asked every time all the same.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pictures: bool,
    next: u64,
    projects: BTreeMap<PathBuf, Spending>,
    begun: Vec<Begun>,
    /// What the user should know: something may have been charged, or a file waits.
    notes: Vec<String>,
    /// The services the user gave a key for, or an address.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    connected: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<OwnServer>,
}

/// A server of the user that makes media, on their computer or in their network.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OwnServer {
    pub address: String,
    /// The names of its models. Many servers have one and need none.
    pub picture: String,
    pub speech: String,
}

/// What the interface shows.
pub(crate) struct Told {
    pub on: bool,
    pub pictures: bool,
    pub cents: u64,
    pub limit: u64,
    pub notes: Vec<String>,
}

/// What generated media cost, in the app's settings folder.
#[derive(Default)]
pub(crate) struct Purse {
    folder: Option<PathBuf>,
    record: Mutex<Record>,
}

impl Record {
    fn note(&mut self, text: String) {
        self.notes.push(text);
        let more = self.notes.len().saturating_sub(MAX_NOTES);
        self.notes.drain(..more);
    }

    /// Counts a request whose end is not known as paid.
    fn count(&mut self, begun: &Begun) {
        self.projects
            .entry(begun.project.clone())
            .or_default()
            .cents += begun.cents;
    }
}

impl Purse {
    pub fn load(folder: &Path) -> Purse {
        let file = folder.join(FILE);
        let small = fs::metadata(&file).is_ok_and(|meta| meta.len() <= MAX_BYTES);
        let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
        // Damaged means off: nothing is spent before the user switches it on again.
        let record = text.and_then(|text| serde_json::from_str(&text).ok());
        let mut record: Record = record.unwrap_or_default();
        // It was switched on when Google was the only service, and had no list of them.
        if record.on && record.connected.is_empty() {
            record.connected.insert(Studio::Gemini.id().to_owned());
        }
        for begun in std::mem::take(&mut record.begun) {
            record.count(&begun);
            record.note(format!(
                "{} was under way when the app ended. It may have cost {} and was not repeated.",
                begun.what,
                money(begun.cents)
            ));
        }
        let purse = Purse {
            folder: Some(folder.to_path_buf()),
            record: Mutex::new(record),
        };
        // If it cannot be written, the same is told again next time.
        let _ = purse.change(|_| Ok(()));
        purse
    }

    /// Changes the record and writes it down. When that fails, nothing has changed.
    fn change<T>(&self, change: impl FnOnce(&mut Record) -> Outcome<T>) -> Outcome<T> {
        let mut record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        let before = serde_json::to_value(&*record).map_err(|error| error.to_string())?;
        let done = change(&mut record).and_then(|done| {
            let written = self.write(&record).map(|()| done);
            written.map_err(|error| format!("this could not be written down: {error}"))
        });
        if done.is_err() {
            *record = serde_json::from_value(before).unwrap_or_default();
        }
        done
    }

    fn write(&self, record: &Record) -> io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        fs::create_dir_all(folder)?;
        let text = serde_json::to_string_pretty(record).map_err(io::Error::other)?;
        let part = folder.join(format!("{FILE}.part"));
        fs::write(&part, text)?;
        fs::rename(part, folder.join(FILE))
    }

    pub fn is_on(&self) -> bool {
        self.record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .on
    }

    pub fn sends_pictures(&self) -> bool {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        record.pictures
    }

    pub fn send_pictures(&self, on: bool) -> Outcome {
        self.change(|record| {
            record.pictures = on;
            Ok(())
        })
    }

    pub fn switch(&self, on: bool) -> Outcome {
        self.change(|record| {
            record.on = on;
            Ok(())
        })
    }

    pub fn set_limit(&self, project: &Path, cents: u64) -> Outcome {
        self.change(|record| {
            let spending = record.projects.entry(project.to_path_buf()).or_default();
            spending.limit = Some(cents);
            Ok(())
        })
    }

    pub fn forget_notes(&self) -> Outcome {
        self.change(|record| {
            record.notes.clear();
            Ok(())
        })
    }

    pub fn told(&self, project: Option<&Path>) -> Told {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        let spending = project.and_then(|project| record.projects.get(project).cloned());
        let spending = spending.unwrap_or_default();
        Told {
            on: record.on,
            pictures: record.pictures,
            cents: spending.cents,
            limit: spending.limit.unwrap_or(LIMIT),
            notes: record.notes.clone(),
        }
    }

    pub fn connect(&self, studio: Studio, server: Option<OwnServer>) -> Outcome {
        self.change(|record| {
            record.connected.insert(studio.id().to_owned());
            if server.is_some() {
                record.server = server;
            }
            Ok(())
        })
    }

    pub fn disconnect(&self, studio: Studio) -> Outcome {
        self.change(|record| {
            record.connected.remove(studio.id());
            if studio == Studio::Server {
                record.server = None;
            }
            Ok(())
        })
    }

    pub fn is_connected(&self, studio: Studio) -> bool {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        record.connected.contains(studio.id())
    }

    pub fn server(&self) -> Option<OwnServer> {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        record.server.clone()
    }

    /// Whether so much more stays within the limit, with what is under way.
    fn fits(record: &Record, project: &Path, cents: u64) -> Outcome {
        let spending = record.projects.get(project).cloned().unwrap_or_default();
        let here = |begun: &&Begun| begun.project == project;
        let under_way: u64 = record
            .begun
            .iter()
            .filter(here)
            .map(|begun| begun.cents)
            .sum();
        let (used, limit) = (spending.cents + under_way, spending.limit.unwrap_or(LIMIT));
        if used + cents <= limit {
            return Ok(());
        }
        Err(format!(
            "this would cost {}, and {} of the {} the user set for this project are used; only the user can change that, in the settings",
            money(cents),
            money(used),
            money(limit)
        ))
    }

    pub fn check(&self, project: &Path, cents: u64) -> Outcome {
        let record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        Purse::fits(&record, project, cents)
    }

    /// Written down before anything is sent.
    pub fn begin(&self, project: &Path, what: &str, cents: u64) -> Outcome<u64> {
        self.change(|record| {
            Purse::fits(record, project, cents)?;
            record.next += 1;
            record.begun.push(Begun {
                number: record.next,
                project: project.to_path_buf(),
                what: what.to_owned(),
                cents,
            });
            Ok(record.next)
        })
    }

    /// `paid` is what it cost, as far as anybody knows.
    pub fn end(&self, number: u64, paid: Option<u64>, note: Option<String>) -> Outcome {
        self.change(|record| {
            let at = record.begun.iter().position(|begun| begun.number == number);
            if let (Some(mut begun), Some(cents)) = (at.map(|at| record.begun.remove(at)), paid) {
                begun.cents = cents;
                record.count(&begun);
            }
            if let Some(note) = note {
                record.note(note);
            }
            Ok(())
        })
    }
}

pub(crate) fn money(cents: u64) -> String {
    format!("${:.2}", dollars(cents))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_the_app_did_not_live_to_see_counts_as_paid() {
        let folder = tempfile::tempdir().unwrap();
        let project = Path::new("/films/one");
        let purse = Purse::load(folder.path());
        assert!(!purse.is_on(), "off until the user switches it on");
        purse.switch(true).unwrap();
        purse.begin(project, "lyria-4", 11).unwrap();
        drop(purse);

        for _ in 0..2 {
            let purse = Purse::load(folder.path());
            let told = purse.told(Some(project));
            assert_eq!((told.on, told.cents), (true, 11));
            assert_eq!(told.notes.len(), 1, "told once: {:?}", told.notes);
        }
        let purse = Purse::load(folder.path());
        purse.forget_notes().unwrap();
        assert!(purse.told(Some(project)).notes.is_empty());
        // From the time when Google was the only service.
        assert!(purse.is_connected(Studio::Gemini) && !purse.is_connected(Studio::Fal));

        fs::write(folder.path().join(FILE), "{ half").unwrap();
        assert!(!Purse::load(folder.path()).is_on());
    }

    #[test]
    fn the_limit_counts_what_is_under_way_and_holds_for_one_project() {
        let folder = tempfile::tempdir().unwrap();
        let (one, two) = (Path::new("/films/one"), Path::new("/films/two"));
        let purse = Purse::load(folder.path());
        purse.set_limit(one, 20).unwrap();
        let first = purse.begin(one, "lyria-4", 11).unwrap();
        assert!(
            purse
                .begin(one, "lyria-4", 11)
                .unwrap_err()
                .contains("$0.20")
        );
        purse.begin(two, "lyria-4", 11).unwrap();
        // What was refused there cost nothing.
        purse.end(first, None, None).unwrap();
        let second = purse.begin(one, "lyria-4", 11).unwrap();
        purse.end(second, Some(11), None).unwrap();
        assert!(purse.check(one, 10).is_err());
        assert!(purse.check(one, 9).is_ok());
    }
}
