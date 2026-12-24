//! Bringing a media file into a project's `media/` folder. The byte work lives in [`ImportPlan`],
//! which holds no store and can run on any thread; the project store decides the name, records the
//! asset and undoes it (`ProjectStore::plan_import` and `ProjectStore::finish_import`).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::project::{AssetKind, Id};

/// Bytes read or written per step. Progress and cancellation are checked between steps.
pub const BLOCK_BYTES: usize = 4 * 1024 * 1024;

/// Whether an import goes on. The progress callback returns [`Step::Stop`] to cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Continue,
    Stop,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
    #[error("{path} grew past the import limit of {limit} bytes while it was copied")]
    Grew { path: PathBuf, limit: u64 },
    #[error("the import needs {needed} bytes of free space and {free} are free")]
    NoSpace { needed: u64, free: u64 },
    #[error("the import was cancelled")]
    Cancelled,
}

/// What an import found or made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// The file's bytes are already an asset of the project. Nothing was written.
    Existing(Id),
    /// Published as `media/<name>`. `cloned` is true when the bytes share storage with the source
    /// (a copy-on-write clone) or was moved, instead of being copied.
    New {
        kind: AssetKind,
        name: String,
        cloned: bool,
    },
}

/// A checked import, ready to run on any thread. Built by `ProjectStore::plan_import`.
#[derive(Debug)]
pub struct ImportPlan {
    pub source: PathBuf,
    pub(crate) media_dir: PathBuf,
    /// From the file's extension; who looks inside the file may correct it.
    pub kind: AssetKind,
    /// The source is a temporary copy of ours: move it instead of copying it.
    pub take: bool,
    pub(crate) stem: String,
    pub(crate) extension: String,
    pub(crate) size: u64,
    pub(crate) max_bytes: u64,
    /// Existing assets of the same size, whose bytes may already be this file.
    pub(crate) candidates: Vec<(PathBuf, Id, AssetKind)>,
}

impl ImportPlan {
    /// Does the byte work. `progress(done, total)` reports bytes handled so far and returns
    /// [`Step::Stop`] to cancel; progress restarts at zero for each comparison and for the copy.
    /// Nothing is published unless this returns `Ok`, so a cancelled import leaves no file behind.
    pub fn run(&self, progress: &mut dyn FnMut(u64, u64) -> Step) -> Result<Imported, ImportError> {
        report(progress, 0, self.size)?;
        let alike = self
            .candidates
            .iter()
            .filter(|(_, _, kind)| *kind == self.kind);
        for (candidate, id, _) in alike {
            if same_bytes(candidate, &self.source, self.size, progress)? {
                self.drop_taken();
                return Ok(Imported::Existing(*id));
            }
        }
        let mut scratch = Scratch {
            part: self.media_dir.join(part_name()),
            reserved: None,
        };
        let moved = self.take && fs::rename(&self.source, &scratch.part).is_ok();
        let cloned = if moved || try_clone(&self.source, &scratch.part).is_ok() {
            true
        } else {
            ensure_space(&self.media_dir, self.size)?;
            copy(
                &self.source,
                &scratch.part,
                self.size,
                self.max_bytes,
                progress,
            )?;
            false
        };
        let written = fs::metadata(&scratch.part)
            .map_err(io_at(&scratch.part))?
            .len();
        if written > self.max_bytes {
            return Err(ImportError::Grew {
                path: self.source.clone(),
                limit: self.max_bytes,
            });
        }
        report(progress, self.size, self.size)?;
        let name = publish(&mut scratch, &self.media_dir, &self.stem, &self.extension)?;
        self.drop_taken();
        Ok(Imported::New {
            kind: self.kind,
            name,
            cloned,
        })
    }

    /// Deletes a temporary source that is no longer needed. It may have been moved already.
    fn drop_taken(&self) {
        if self.take {
            let _ = fs::remove_file(&self.source);
        }
    }
}

/// Removes parts left by an import that never published (a crash or kill in between). Call only
/// while holding the project lock, so no live import is affected.
pub(crate) fn remove_stale_parts(media_dir: &Path) -> Result<(), ImportError> {
    let entries = match fs::read_dir(media_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_at(media_dir)(e)),
    };
    for entry in entries {
        let entry = entry.map_err(io_at(media_dir))?;
        let is_part = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(".import-") && name.ends_with(".part"));
        if is_part {
            let path = entry.path();
            fs::remove_file(&path).map_err(io_at(&path))?;
        }
    }
    Ok(())
}

/// Owns the in-progress file. Dropping it on any path (cancel, error, panic) removes what this
/// import created; a publish that succeeded has moved the part away and cleared `reserved`.
struct Scratch {
    part: PathBuf,
    reserved: Option<PathBuf>,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part);
        if let Some(path) = &self.reserved {
            let _ = fs::remove_file(path);
        }
    }
}

static PART_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn part_name() -> String {
    format!(
        ".import-{}-{}.part",
        std::process::id(),
        PART_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> ImportError + '_ {
    move |source| ImportError::Io {
        context: path.display().to_string(),
        source,
    }
}

fn report(
    progress: &mut dyn FnMut(u64, u64) -> Step,
    done: u64,
    total: u64,
) -> Result<(), ImportError> {
    match progress(done, total) {
        Step::Continue => Ok(()),
        Step::Stop => Err(ImportError::Cancelled),
    }
}

/// Reads until the buffer is full or the input ends, so a short count means end of input.
fn fill(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

fn same_bytes(
    candidate: &Path,
    source: &Path,
    size: u64,
    progress: &mut dyn FnMut(u64, u64) -> Step,
) -> Result<bool, ImportError> {
    let mut left = File::open(candidate).map_err(io_at(candidate))?;
    let mut right = File::open(source).map_err(io_at(source))?;
    let mut left_block = vec![0u8; BLOCK_BYTES];
    let mut right_block = vec![0u8; BLOCK_BYTES];
    let mut compared = 0u64;
    loop {
        let left_read = fill(&mut left, &mut left_block).map_err(io_at(candidate))?;
        let right_read = fill(&mut right, &mut right_block).map_err(io_at(source))?;
        if left_read != right_read || left_block[..left_read] != right_block[..right_read] {
            return Ok(false);
        }
        if left_read == 0 {
            return Ok(true);
        }
        compared += left_read as u64;
        report(progress, compared, size)?;
    }
}

fn copy(
    source: &Path,
    part: &Path,
    size: u64,
    max_bytes: u64,
    progress: &mut dyn FnMut(u64, u64) -> Step,
) -> Result<(), ImportError> {
    let input = File::open(source).map_err(io_at(source))?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part)
        .map_err(io_at(part))?;
    let mut limited = input.take(max_bytes.saturating_add(1));
    let mut block = vec![0u8; BLOCK_BYTES];
    let mut copied = 0u64;
    report(progress, 0, size)?;
    loop {
        let read = fill(&mut limited, &mut block).map_err(io_at(source))?;
        if read == 0 {
            return output.sync_all().map_err(io_at(part));
        }
        output.write_all(&block[..read]).map_err(io_at(part))?;
        copied += read as u64;
        if copied > max_bytes {
            return Err(ImportError::Grew {
                path: source.to_path_buf(),
                limit: max_bytes,
            });
        }
        report(progress, copied, size)?;
    }
}

/// Copy-on-write clone. Any failure means "not here": the caller copies instead.
#[cfg(any(target_os = "macos", target_os = "ios"))]
fn try_clone(source: &Path, part: &Path) -> io::Result<()> {
    let input = File::open(source)?;
    let result = rustix::fs::fclonefileat(
        &input,
        rustix::fs::CWD,
        part,
        rustix::fs::CloneFlags::empty(),
    )
    .map_err(io::Error::from);
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn try_clone(source: &Path, part: &Path) -> io::Result<()> {
    let input = File::open(source)?;
    let output = OpenOptions::new().write(true).create_new(true).open(part)?;
    match rustix::fs::ioctl_ficlone(&output, &input).map_err(io::Error::from) {
        Ok(()) => Ok(()),
        Err(e) => {
            drop(output);
            let _ = fs::remove_file(part);
            Err(e)
        }
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "android"
)))]
fn try_clone(_source: &Path, _part: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Refuses with [`ImportError::NoSpace`] when `dir` has less than `needed` bytes free.
#[cfg(unix)]
pub fn ensure_space(dir: &Path, needed: u64) -> Result<(), ImportError> {
    let stat = rustix::fs::statvfs(dir)
        .map_err(io::Error::from)
        .map_err(io_at(dir))?;
    let free = stat.f_bavail.saturating_mul(stat.f_frsize);
    if free < needed {
        return Err(ImportError::NoSpace { needed, free });
    }
    Ok(())
}

/// Free space is not queried off Unix yet; the copy then fails with the OS error if the disk fills.
#[cfg(not(unix))]
pub fn ensure_space(_dir: &Path, _needed: u64) -> Result<(), ImportError> {
    Ok(())
}

fn media_name(stem: &str, extension: &str, attempt: u32) -> String {
    match (attempt, extension.is_empty()) {
        (0, true) => stem.to_owned(),
        (0, false) => format!("{stem}.{extension}"),
        (n, true) => format!("{stem}-{n}"),
        (n, false) => format!("{stem}-{n}.{extension}"),
    }
}

/// Moves the part to the first free name. Creating the target first reserves the name, so an
/// existing file is never overwritten; the rename then replaces only our own empty placeholder.
fn publish(
    scratch: &mut Scratch,
    media_dir: &Path,
    stem: &str,
    extension: &str,
) -> Result<String, ImportError> {
    for attempt in 0..u32::MAX {
        let name = media_name(stem, extension, attempt);
        let target = media_dir.join(&name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(_) => {
                scratch.reserved = Some(target.clone());
                fs::rename(&scratch.part, &target).map_err(io_at(&target))?;
                scratch.reserved = None;
                return Ok(name);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_at(&target)(e)),
        }
    }
    Err(ImportError::Io {
        context: media_dir.display().to_string(),
        source: io::Error::other("no free name for the imported file"),
    })
}
