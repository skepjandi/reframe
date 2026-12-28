//! Model manifest and the on-disk model store.
//!
//! The manifest is plain data (`models.toml`). The store never touches the network. A model enters
//! it through [`ModelStore::install_from_file`], which copies a file, or through
//! [`ModelStore::install_part`], which takes over what the app downloaded. Both verify size and
//! SHA-256 before they rename. Manifest file names are validated so a hostile
//! manifest cannot escape the store directory.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

use crate::error::{NeuralError, Result};

/// Largest model the store accepts (8 GiB).
pub const MAX_MODEL_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// Largest manifest text accepted by [`Manifest::parse`].
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 512;

const BUILTIN: &str = include_str!("../models.toml");

/// One installable model file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelEntry {
    pub id: String,
    /// What a person calls it.
    pub name: String,
    /// Product feature this model serves (`transcribe`, `voice-activity`, `matte`, `faces`,
    /// `speak`, `paint`).
    pub feature: String,
    /// File name inside the store directory (no path separators).
    pub file: String,
    pub size: u64,
    /// Lower-case hex SHA-256 of the file.
    pub sha256: String,
    /// SPDX identifier of the model licence.
    pub license: String,
    pub license_url: String,
    pub source_url: String,
    /// Text for the About screen.
    pub attribution: String,
    /// Runtime that loads the file (`tract-onnx`, `tract-tflite`, `whisper.cpp`, `candle`).
    pub runtime: String,
}

/// A component compiled into the app that still needs a visible notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    pub name: String,
    pub feature: String,
    pub license: String,
    pub license_url: String,
    pub attribution: String,
}

/// Files that are only of use together, which a person sees as one model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSet {
    pub id: String,
    pub name: String,
    pub feature: String,
    /// Bytes of memory a device needs to work with it.
    pub memory: u64,
    pub models: Vec<String>,
}

impl ModelSet {
    /// Whether this device has the memory for it.
    pub fn fits(&self) -> bool {
        self.memory <= memory()
    }
}

/// Bytes of memory a model may count on. A phone ends an app long before it has used all there is.
fn memory() -> u64 {
    static ALL: OnceLock<u64> = OnceLock::new();
    let all = *ALL.get_or_init(|| {
        let known = MemoryRefreshKind::nothing().with_ram();
        let known = RefreshKind::nothing().with_memory(known);
        System::new_with_specifics(known).map_or(0, |system| system.total_memory())
    });
    match cfg!(any(target_os = "ios", target_os = "android")) {
        true => all / 2,
        false => all,
    }
}

/// Validated list of models and notices.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default, rename = "model")]
    pub models: Vec<ModelEntry>,
    #[serde(default, rename = "set")]
    pub sets: Vec<ModelSet>,
    #[serde(default, rename = "notice")]
    pub notices: Vec<Notice>,
}

fn bad(msg: impl Into<String>) -> NeuralError {
    NeuralError::Manifest(msg.into())
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn valid_file(file: &str) -> bool {
    (1..=128).contains(&file.len())
        && !file.starts_with('.')
        && !file.ends_with(".part")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

fn valid_sha256(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_text(what: &str, value: &str, max: usize) -> Result<()> {
    if value.is_empty() || value.chars().count() > max || value.contains('\0') {
        return Err(bad(format!("{what} must be 1..={max} characters")));
    }
    Ok(())
}

fn check_https(what: &str, url: &str) -> Result<()> {
    check_text(what, url, 500)?;
    if !url.starts_with("https://") || url.chars().any(|c| c.is_whitespace()) {
        return Err(bad(format!("{what} must be an https URL")));
    }
    Ok(())
}

impl ModelEntry {
    /// Checks every field against the manifest rules.
    pub fn validate(&self) -> Result<()> {
        if !valid_id(&self.id) {
            return Err(bad(format!("invalid id `{}`", self.id)));
        }
        if !valid_file(&self.file) {
            return Err(bad(format!("invalid file name `{}`", self.file)));
        }
        if self.size == 0 || self.size > MAX_MODEL_BYTES {
            return Err(bad(format!("size of `{}` out of range", self.id)));
        }
        if !valid_sha256(&self.sha256) {
            return Err(bad(format!(
                "sha256 of `{}` is not 64 lower-case hex",
                self.id
            )));
        }
        check_text("name", &self.name, 64)?;
        check_text("feature", &self.feature, 64)?;
        check_text("license", &self.license, 100)?;
        check_text("attribution", &self.attribution, 2000)?;
        check_text("runtime", &self.runtime, 64)?;
        check_https("license_url", &self.license_url)?;
        check_https("source_url", &self.source_url)
    }
}

impl Notice {
    fn validate(&self) -> Result<()> {
        check_text("notice name", &self.name, 200)?;
        check_text("notice feature", &self.feature, 64)?;
        check_text("notice license", &self.license, 100)?;
        check_text("notice attribution", &self.attribution, 2000)?;
        check_https("notice license_url", &self.license_url)
    }
}

impl Manifest {
    /// The manifest checked into the crate.
    ///
    /// # Errors
    /// Never in a released build (a unit test pins this); the signature stays honest.
    pub fn builtin() -> Result<Manifest> {
        Manifest::parse(BUILTIN)
    }

    /// Parses and validates a TOML manifest.
    ///
    /// # Errors
    /// [`NeuralError::Manifest`] for oversize text, TOML errors, rule violations or duplicates.
    pub fn parse(text: &str) -> Result<Manifest> {
        if text.len() > MAX_MANIFEST_BYTES {
            return Err(bad("manifest too large"));
        }
        let manifest: Manifest = toml::from_str(text).map_err(|e| bad(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates entries and uniqueness of ids and file names.
    pub fn validate(&self) -> Result<()> {
        if self.models.len() > MAX_ENTRIES || self.notices.len() > MAX_ENTRIES {
            return Err(bad("too many entries"));
        }
        for (i, entry) in self.models.iter().enumerate() {
            entry.validate()?;
            for other in &self.models[..i] {
                if other.id == entry.id {
                    return Err(bad(format!("duplicate id `{}`", entry.id)));
                }
                if other.file == entry.file {
                    return Err(bad(format!("duplicate file `{}`", entry.file)));
                }
            }
        }
        for (i, set) in self.sets.iter().enumerate() {
            self.check_set(set, &self.sets[..i])?;
        }
        self.notices.iter().try_for_each(Notice::validate)
    }

    fn check_set(&self, set: &ModelSet, before: &[ModelSet]) -> Result<()> {
        let taken = self.get(&set.id).is_some() || before.iter().any(|other| other.id == set.id);
        if !valid_id(&set.id) || taken {
            return Err(bad(format!("invalid or duplicate set id `{}`", set.id)));
        }
        check_text("set name", &set.name, 64)?;
        check_text("set feature", &set.feature, 64)?;
        let known = set.models.iter().all(|id| self.get(id).is_some());
        if set.models.is_empty() || !known {
            return Err(bad(format!("set `{}` names a model that is none", set.id)));
        }
        Ok(())
    }

    /// Looks an entry up by id.
    pub fn get(&self, id: &str) -> Option<&ModelEntry> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn set(&self, id: &str) -> Option<&ModelSet> {
        self.sets.iter().find(|set| set.id == id)
    }

    /// The file of `set` that stands first in the manifest.
    pub fn first_of(&self, set: &ModelSet) -> Option<&String> {
        let mut ids = self.models.iter().map(|entry| &entry.id);
        ids.find(|id| set.models.contains(id))
    }

    /// The set a model is part of.
    pub fn set_of(&self, model: &str) -> Option<&ModelSet> {
        let has = |set: &&ModelSet| set.models.iter().any(|id| id == model);
        self.sets.iter().find(has)
    }
}

/// Installation state of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelStatus {
    Missing,
    Installed,
    /// A file exists but its size is not the manifest size (damaged or foreign).
    Corrupt,
}

/// A manifest entry together with its state, for settings screens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub entry: ModelEntry,
    pub status: ModelStatus,
}

/// One line of the About screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribution {
    pub name: String,
    pub license: String,
    pub license_url: String,
    pub text: String,
}

/// Directory of verified model files described by a [`Manifest`].
#[derive(Debug, Clone)]
pub struct ModelStore {
    dir: PathBuf,
    manifest: Manifest,
}

impl ModelStore {
    /// Opens (creating if needed) a store with the built-in manifest.
    pub fn open(dir: impl AsRef<Path>) -> Result<ModelStore> {
        ModelStore::open_with(dir, Manifest::builtin()?)
    }

    /// Opens a store with an explicit, re-validated manifest.
    pub fn open_with(dir: impl AsRef<Path>, manifest: Manifest) -> Result<ModelStore> {
        manifest.validate()?;
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)
            .map_err(|e| NeuralError::io(format!("create {}", dir.display()), e))?;
        Ok(ModelStore { dir, manifest })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn entry(&self, id: &str) -> Result<&ModelEntry> {
        self.manifest
            .get(id)
            .ok_or_else(|| NeuralError::UnknownModel(id.to_owned()))
    }

    fn final_path(&self, entry: &ModelEntry) -> PathBuf {
        self.dir.join(&entry.file)
    }

    /// Cheap state check: existence and size (no hashing; see [`ModelStore::verify`]).
    pub fn status(&self, id: &str) -> Result<ModelStatus> {
        let entry = self.entry(id)?;
        Ok(match fs::symlink_metadata(self.final_path(entry)) {
            Ok(meta) if meta.is_file() && meta.len() == entry.size => ModelStatus::Installed,
            Ok(_) => ModelStatus::Corrupt,
            Err(_) => ModelStatus::Missing,
        })
    }

    /// Re-hashes the installed file against the manifest.
    pub fn verify(&self, id: &str) -> Result<()> {
        let entry = self.entry(id)?;
        if self.status(id)? != ModelStatus::Installed {
            return Err(NeuralError::NotInstalled(id.to_owned()));
        }
        check_file(entry, &self.final_path(entry))
    }

    /// Where a download of this model is collected, inside of the store, so that it can go on after
    /// a restart. No model can have this name.
    pub fn part_path(&self, id: &str) -> Result<PathBuf> {
        let entry = self.entry(id)?;
        Ok(self.dir.join(format!("{}.download.part", entry.file)))
    }

    /// Makes the finished download at [`ModelStore::part_path`] the installed model. One with
    /// another size or hash is deleted, and an existing installation stays.
    pub fn install_part(&self, id: &str) -> Result<PathBuf> {
        let entry = self.entry(id)?;
        let part = self.part_path(id)?;
        let at = |context: &str| format!("{context} {}", part.display());
        let meta = fs::symlink_metadata(&part).map_err(|e| NeuralError::io(at("stat"), e))?;
        let checked = match (meta.is_file(), meta.len()) {
            (false, _) => Err(NeuralError::NotRegularFile(part.clone())),
            (true, size) if size != entry.size => Err(NeuralError::SizeMismatch {
                expected: entry.size,
                actual: size,
            }),
            _ => check_file(entry, &part),
        };
        if let Err(error) = checked {
            let _ = fs::remove_file(&part);
            return Err(error);
        }
        let dest = self.final_path(entry);
        let synced = OpenOptions::new().append(true).open(&part);
        synced
            .and_then(|file| file.sync_all())
            .and_then(|()| fs::rename(&part, &dest))
            .map_err(|e| NeuralError::io(at("install"), e))?;
        Ok(dest)
    }

    /// Path of an installed model.
    ///
    /// # Errors
    /// [`NeuralError::NotInstalled`] unless [`ModelStatus::Installed`].
    pub fn path(&self, id: &str) -> Result<PathBuf> {
        let entry = self.entry(id)?;
        match self.status(id)? {
            ModelStatus::Installed => Ok(self.final_path(entry)),
            _ => Err(NeuralError::NotInstalled(id.to_owned())),
        }
    }

    /// Copies `source` into the store after verifying its size and SHA-256.
    ///
    /// The source must be a regular file (symlinks are refused). Bytes go to a private `.part`
    /// file that is renamed over the final name only after the hash matches; on any failure the
    /// partial file is removed and an existing installation is left untouched.
    pub fn install_from_file(&self, id: &str, source: impl AsRef<Path>) -> Result<PathBuf> {
        let entry = self.entry(id)?;
        let source = source.as_ref();
        let meta = fs::symlink_metadata(source)
            .map_err(|e| NeuralError::io(format!("stat {}", source.display()), e))?;
        if !meta.is_file() {
            return Err(NeuralError::NotRegularFile(source.to_path_buf()));
        }
        if meta.len() != entry.size {
            return Err(NeuralError::SizeMismatch {
                expected: entry.size,
                actual: meta.len(),
            });
        }
        let mut input = File::open(source)
            .map_err(|e| NeuralError::io(format!("open {}", source.display()), e))?;
        let part = self
            .dir
            .join(format!("{}.{}.part", entry.file, std::process::id()));
        let result = copy_verified(entry, &mut input, &part);
        match result {
            Ok(()) => {
                let dest = self.final_path(entry);
                fs::rename(&part, &dest).map_err(|e| {
                    let _ = fs::remove_file(&part);
                    NeuralError::io(format!("rename to {}", dest.display()), e)
                })?;
                Ok(dest)
            }
            Err(err) => {
                let _ = fs::remove_file(&part);
                Err(err)
            }
        }
    }

    /// Deletes an installed model. Returns whether a file was removed.
    pub fn remove(&self, id: &str) -> Result<bool> {
        let entry = self.entry(id)?;
        let path = self.final_path(entry);
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(NeuralError::io(format!("remove {}", path.display()), e)),
        }
    }

    /// Every manifest model with its state, in manifest order.
    pub fn list(&self) -> Vec<ModelInfo> {
        self.manifest
            .models
            .iter()
            .map(|entry| ModelInfo {
                status: self.status(&entry.id).unwrap_or(ModelStatus::Missing),
                entry: entry.clone(),
            })
            .collect()
    }

    /// About-screen attributions: installed models first-class, plus compiled-in notices.
    pub fn attributions(&self) -> Vec<Attribution> {
        let installed = self
            .manifest
            .models
            .iter()
            .filter(|m| matches!(self.status(&m.id), Ok(ModelStatus::Installed)));
        let models = installed.map(|m| Attribution {
            name: m.id.clone(),
            license: m.license.clone(),
            license_url: m.license_url.clone(),
            text: m.attribution.clone(),
        });
        let notices = self.manifest.notices.iter().map(|n| Attribution {
            name: n.name.clone(),
            license: n.license.clone(),
            license_url: n.license_url.clone(),
            text: n.attribution.clone(),
        });
        models.chain(notices).collect()
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn check_file(entry: &ModelEntry, path: &Path) -> Result<()> {
    let reading = |e| NeuralError::io(format!("read {}", path.display()), e);
    let mut file = File::open(path).map_err(reading)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).map_err(reading)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    check_hash(entry, hasher.finalize().as_slice())
}

fn check_hash(entry: &ModelEntry, digest: &[u8]) -> Result<()> {
    let actual = hex(digest);
    if actual == entry.sha256 {
        Ok(())
    } else {
        Err(NeuralError::HashMismatch {
            expected: entry.sha256.clone(),
            actual,
        })
    }
}

fn copy_verified(entry: &ModelEntry, input: &mut File, part: &Path) -> Result<()> {
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part)
        .map_err(|e| NeuralError::io(format!("create {}", part.display()), e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 1 << 16];
    let mut total: u64 = 0;
    // Read at most size + 1 bytes: a file that grew after the metadata check is caught.
    let mut limited = input.take(entry.size.saturating_add(1));
    loop {
        let n = limited
            .read(&mut buf)
            .map_err(|e| NeuralError::io("read source", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| NeuralError::io(format!("write {}", part.display()), e))?;
        total += n as u64;
    }
    if total != entry.size {
        return Err(NeuralError::SizeMismatch {
            expected: entry.size,
            actual: total,
        });
    }
    check_hash(entry, hasher.finalize().as_slice())?;
    out.sync_all()
        .map_err(|e| NeuralError::io(format!("sync {}", part.display()), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sha(bytes: &[u8]) -> String {
        hex(Sha256::digest(bytes).as_slice())
    }

    fn entry(id: &str, file: &str, bytes: &[u8]) -> ModelEntry {
        ModelEntry {
            id: id.into(),
            name: id.into(),
            feature: "test".into(),
            file: file.into(),
            size: bytes.len() as u64,
            sha256: sha(bytes),
            license: "MIT".into(),
            license_url: "https://example.org/LICENSE".into(),
            source_url: "https://example.org/m.bin".into(),
            attribution: "Test (c) someone".into(),
            runtime: "tract-onnx".into(),
        }
    }

    fn store_with(bytes: &[u8]) -> (tempfile::TempDir, ModelStore) {
        let dir = tempfile::tempdir().expect("tmp");
        let manifest = Manifest {
            models: vec![entry("m", "m.bin", bytes)],
            sets: Vec::new(),
            notices: vec![Notice {
                name: "Embedded".into(),
                feature: "denoise".into(),
                license: "BSD-3-Clause".into(),
                license_url: "https://example.org/L".into(),
                attribution: "notice text".into(),
            }],
        };
        let store = ModelStore::open_with(dir.path().join("store"), manifest).expect("open");
        (dir, store)
    }

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, bytes).expect("write");
        p
    }

    #[test]
    fn builtin_manifest_is_valid_and_complete() {
        let m = Manifest::builtin().expect("builtin");
        for id in [
            "whisper-tiny-q5_1",
            "whisper-base-q5_1",
            "silero-vad-ggml",
            "u2netp",
            "face-landmarker",
        ] {
            let e = m.get(id).expect(id);
            assert!(e.license == "MIT" || e.license == "Apache-2.0");
            assert!(e.size > 0);
        }
        assert_eq!(m.notices.len(), 1);
        assert!(m.get("nope").is_none());
    }

    #[test]
    fn a_set_names_models_that_exist_and_shares_no_id() {
        let model = |id: &str| entry(id, &format!("{id}.bin"), b"x");
        let with = |id: &str, models: &[&str]| Manifest {
            models: vec![model("a"), model("b")],
            sets: vec![ModelSet {
                id: id.to_owned(),
                name: "Both".to_owned(),
                feature: "test".to_owned(),
                memory: 1,
                models: models.iter().map(|id| (*id).to_owned()).collect(),
            }],
            notices: Vec::new(),
        };
        let good = with("both", &["b", "a"]);
        good.validate().unwrap();
        assert_eq!(good.first_of(&good.sets[0]).unwrap(), "a");
        assert_eq!(good.set_of("b").unwrap().id, "both");
        for bad in [
            with("both", &["a", "c"]),
            with("a", &["b"]),
            with("both", &[]),
        ] {
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn parse_rejects_bad_manifests() {
        assert!(matches!(
            Manifest::parse("not toml ["),
            Err(NeuralError::Manifest(_))
        ));
        assert!(matches!(
            Manifest::parse(&" ".repeat(MAX_MANIFEST_BYTES + 1)),
            Err(NeuralError::Manifest(_))
        ));
        assert!(matches!(
            Manifest::parse("[[model]]\nid = \"a\"\n"),
            Err(NeuralError::Manifest(_))
        ));
        assert!(matches!(
            Manifest::parse("bogus = 1"),
            Err(NeuralError::Manifest(_))
        ));
        assert_eq!(Manifest::parse("").expect("empty ok"), Manifest::default());
    }

    #[test]
    fn entry_validation_covers_every_field() {
        let good = entry("ok-id_1", "file.bin", b"abc");
        assert!(good.validate().is_ok());
        type Mutation = Box<dyn Fn(&mut ModelEntry)>;
        let cases: Vec<Mutation> = vec![
            Box::new(|e| e.id = String::new()),
            Box::new(|e| e.id = "Upper".into()),
            Box::new(|e| e.id = "a".repeat(65)),
            Box::new(|e| e.file = "../evil.bin".into()),
            Box::new(|e| e.file = "dir/evil.bin".into()),
            Box::new(|e| e.file = "back\\slash.bin".into()),
            Box::new(|e| e.file = ".hidden".into()),
            Box::new(|e| e.file = "x.part".into()),
            Box::new(|e| e.file = String::new()),
            Box::new(|e| e.file = "a".repeat(129)),
            Box::new(|e| e.file = "nul\0.bin".into()),
            Box::new(|e| e.size = 0),
            Box::new(|e| e.size = MAX_MODEL_BYTES + 1),
            Box::new(|e| e.sha256 = "abc".into()),
            Box::new(|e| e.sha256 = "G".repeat(64)),
            Box::new(|e| e.sha256 = "A".repeat(64)),
            Box::new(|e| e.feature = String::new()),
            Box::new(|e| e.license = String::new()),
            Box::new(|e| e.attribution = "x".repeat(2001)),
            Box::new(|e| e.runtime = String::new()),
            Box::new(|e| e.license_url = "http://insecure".into()),
            Box::new(|e| e.source_url = "https://a b".into()),
            Box::new(|e| e.source_url = "file:///etc/passwd".into()),
            Box::new(|e| e.license_url = "\0".into()),
        ];
        for (i, mutate) in cases.iter().enumerate() {
            let mut e = good.clone();
            mutate(&mut e);
            assert!(
                matches!(e.validate(), Err(NeuralError::Manifest(_))),
                "case {i} accepted"
            );
        }
    }

    #[test]
    fn manifest_rejects_duplicates_and_bad_notices() {
        let a = entry("a", "a.bin", b"1");
        let mut dup_id = Manifest {
            models: vec![a.clone(), entry("a", "b.bin", b"2")],
            sets: Vec::new(),
            notices: vec![],
        };
        assert!(dup_id.validate().is_err());
        dup_id.models[1] = entry("b", "a.bin", b"2");
        assert!(dup_id.validate().is_err());
        let notice = Notice {
            name: "n".into(),
            feature: "f".into(),
            license: "MIT".into(),
            license_url: "https://x.org".into(),
            attribution: "a".into(),
        };
        let mut bad = notice.clone();
        bad.name = String::new();
        let m = Manifest {
            models: vec![a.clone()],
            sets: Vec::new(),
            notices: vec![bad],
        };
        assert!(m.validate().is_err());
        let many = Manifest {
            models: vec![],
            sets: Vec::new(),
            notices: vec![notice; MAX_ENTRIES + 1],
        };
        assert!(many.validate().is_err());
        let many_models = Manifest {
            models: (0..=MAX_ENTRIES)
                .map(|i| entry(&format!("m{i}"), &format!("f{i}.bin"), b"x"))
                .collect(),
            sets: Vec::new(),
            notices: vec![],
        };
        assert!(many_models.validate().is_err());
    }

    #[test]
    fn open_with_rejects_traversal_manifest() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut e = entry("a", "a.bin", b"1");
        e.file = "../../etc/passwd".into();
        let m = Manifest {
            models: vec![e],
            sets: Vec::new(),
            notices: vec![],
        };
        assert!(ModelStore::open_with(dir.path(), m).is_err());
    }

    #[test]
    fn install_status_path_verify_remove_roundtrip() {
        let payload = b"model bytes";
        let (dir, store) = store_with(payload);
        assert_eq!(store.status("m").expect("s"), ModelStatus::Missing);
        assert!(matches!(store.path("m"), Err(NeuralError::NotInstalled(_))));
        assert!(matches!(
            store.verify("m"),
            Err(NeuralError::NotInstalled(_))
        ));
        let src = write(dir.path(), "src.bin", payload);
        let dest = store.install_from_file("m", &src).expect("install");
        assert_eq!(dest, store.path("m").expect("path"));
        assert_eq!(fs::read(&dest).expect("read"), payload);
        assert_eq!(store.status("m").expect("s"), ModelStatus::Installed);
        store.verify("m").expect("verify");
        // Reinstall over an existing file works.
        store.install_from_file("m", &src).expect("reinstall");
        assert!(store.remove("m").expect("remove"));
        assert!(!store.remove("m").expect("remove again"));
        assert_eq!(store.status("m").expect("s"), ModelStatus::Missing);
        assert_eq!(store.dir(), dir.path().join("store"));
        assert_eq!(store.manifest().models.len(), 1);
    }

    #[test]
    fn unknown_ids_are_typed_errors() {
        let (dir, store) = store_with(b"x");
        let src = write(dir.path(), "s", b"x");
        for r in [
            store.status("../etc").map(|_| ()),
            store.path("zzz").map(|_| ()),
            store.verify("zzz"),
            store.install_from_file("zzz", &src).map(|_| ()),
            store.remove("zzz").map(|_| ()),
        ] {
            assert!(matches!(r, Err(NeuralError::UnknownModel(_))));
        }
    }

    #[test]
    fn wrong_hash_is_refused_and_leaves_no_part_file() {
        let (dir, store) = store_with(b"good data");
        let src = write(dir.path(), "s", b"evil data"); // same length, other bytes
        let err = store.install_from_file("m", &src).expect_err("hash");
        assert!(matches!(err, NeuralError::HashMismatch { .. }));
        assert_eq!(store.status("m").expect("s"), ModelStatus::Missing);
        let leftovers: Vec<_> = fs::read_dir(store.dir()).expect("ls").collect();
        assert!(leftovers.is_empty(), "left {leftovers:?}");
    }

    #[test]
    fn failed_reinstall_keeps_existing_model() {
        let (dir, store) = store_with(b"good data");
        store
            .install_from_file("m", write(dir.path(), "g", b"good data"))
            .expect("ok");
        assert!(
            store
                .install_from_file("m", write(dir.path(), "b", b"evil data"))
                .is_err()
        );
        store.verify("m").expect("still valid");
    }

    #[test]
    fn truncated_and_oversized_sources_are_refused() {
        let (dir, store) = store_with(b"0123456789");
        let short = write(dir.path(), "short", b"01234");
        assert!(matches!(
            store.install_from_file("m", &short),
            Err(NeuralError::SizeMismatch {
                expected: 10,
                actual: 5
            })
        ));
        let long = write(dir.path(), "long", &[0_u8; 4096]);
        assert!(matches!(
            store.install_from_file("m", &long),
            Err(NeuralError::SizeMismatch { .. })
        ));
        let empty = write(dir.path(), "empty", b"");
        assert!(matches!(
            store.install_from_file("m", &empty),
            Err(NeuralError::SizeMismatch { .. })
        ));
        assert_eq!(store.status("m").expect("s"), ModelStatus::Missing);
    }

    #[test]
    fn missing_directory_and_special_sources_are_refused() {
        let (dir, store) = store_with(b"abc");
        assert!(matches!(
            store.install_from_file("m", dir.path().join("absent")),
            Err(NeuralError::Io { .. })
        ));
        assert!(matches!(
            store.install_from_file("m", dir.path()),
            Err(NeuralError::NotRegularFile(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_sources_are_refused() {
        let (dir, store) = store_with(b"abc");
        let real = write(dir.path(), "real", b"abc");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        assert!(matches!(
            store.install_from_file("m", &link),
            Err(NeuralError::NotRegularFile(_))
        ));
        // A symlink planted at the destination is reported as corrupt, never followed as installed.
        let dest = store.dir().join("m.bin");
        std::os::unix::fs::symlink(&real, &dest).expect("symlink");
        assert_eq!(store.status("m").expect("s"), ModelStatus::Corrupt);
        assert!(matches!(store.path("m"), Err(NeuralError::NotInstalled(_))));
    }

    #[test]
    fn corrupt_files_are_detected() {
        let (_dir, store) = store_with(b"abcdef");
        fs::write(store.dir().join("m.bin"), b"abc").expect("w");
        assert_eq!(store.status("m").expect("s"), ModelStatus::Corrupt);
        assert!(matches!(
            store.verify("m"),
            Err(NeuralError::NotInstalled(_))
        ));
        // Same size, wrong content: status looks fine, verify catches it.
        fs::write(store.dir().join("m.bin"), b"abcdeX").expect("w");
        assert_eq!(store.status("m").expect("s"), ModelStatus::Installed);
        assert!(matches!(
            store.verify("m"),
            Err(NeuralError::HashMismatch { .. })
        ));
        // A directory squatting on the name is corrupt too.
        fs::remove_file(store.dir().join("m.bin")).expect("rm");
        fs::create_dir(store.dir().join("m.bin")).expect("mkdir");
        assert_eq!(store.status("m").expect("s"), ModelStatus::Corrupt);
    }

    #[test]
    fn list_and_attributions() {
        let (dir, store) = store_with(b"abc");
        let listing = store.list();
        assert_eq!(listing.len(), 1);
        assert_eq!(listing[0].status, ModelStatus::Missing);
        let before = store.attributions();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].name, "Embedded");
        store
            .install_from_file("m", write(dir.path(), "s", b"abc"))
            .expect("install");
        assert_eq!(store.list()[0].status, ModelStatus::Installed);
        let after = store.attributions();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].name, "m");
        assert_eq!(after[0].license, "MIT");
        assert_eq!(after[0].text, "Test (c) someone");
    }

    #[test]
    fn open_fails_when_dir_is_a_file() {
        let dir = tempfile::tempdir().expect("tmp");
        let file = write(dir.path(), "f", b"x");
        assert!(matches!(
            ModelStore::open(&file),
            Err(NeuralError::Io { .. })
        ));
    }

    #[test]
    fn open_with_builtin_manifest() {
        let dir = tempfile::tempdir().expect("tmp");
        let store = ModelStore::open(dir.path()).expect("open");
        assert!(
            store
                .list()
                .iter()
                .all(|m| m.status == ModelStatus::Missing)
        );
    }

    #[test]
    fn hex_encodes_lowercase() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }

    proptest! {
        #[test]
        fn parse_never_panics(text in ".{0,400}") {
            let _ = Manifest::parse(&text);
        }

        #[test]
        fn ids_and_files_with_separators_never_validate(prefix in "[a-z]{0,5}", suffix in "[a-z]{0,5}", sep in prop::sample::select(vec!['/', '\\', '\0', ':'])) {
            let mut e = entry("a", "a.bin", b"x");
            e.file = format!("{prefix}{sep}{suffix}");
            prop_assert!(e.validate().is_err());
        }

        #[test]
        fn install_accepts_exactly_the_manifest_bytes(data in prop::collection::vec(any::<u8>(), 1..200), flip in any::<usize>()) {
            let (dir, store) = store_with(&data);
            let good = write(dir.path(), "g", &data);
            prop_assert!(store.install_from_file("m", &good).is_ok());
            let mut bad = data.clone();
            let i = flip % bad.len();
            bad[i] ^= 0x01;
            let bad_path = write(dir.path(), "b", &bad);
            prop_assert!(store.install_from_file("m", &bad_path).is_err());
        }
    }
}
