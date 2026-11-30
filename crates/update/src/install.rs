//! Replacing the running installation with a downloaded package.
//!
//! * **Linux** ships one file, the AppImage. The new file is written next to it and renamed over
//!   it: atomic, and the running process keeps the old inode.
//! * **Windows** ships a folder (`reframe-app.exe`, Qt and FFmpeg DLLs). Windows will not let a
//!   running program's files be overwritten or deleted, but it does let them be renamed. So every
//!   old file is renamed to `<name>.reframe-old`, the new files are moved in, and the leftovers are
//!   deleted at the next start. A failure part-way renames everything back.
//!
//! Which installs may update themselves is decided by [`Target::detect`]: a development build run
//! from `target/` is never touched.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use zip::ZipArchive;

use crate::error::{Result, UpdateError};
use crate::release::Platform;

/// Written into the Windows package by `scripts/package-windows.sh`; only a folder that carries it
/// is a Reframe installation the updater may rewrite.
pub const PACKAGE_MARKER: &str = "reframe-package.txt";
/// Suffix of a replaced file waiting to be deleted.
pub const OLD_SUFFIX: &str = ".reframe-old";
/// The files the updater installed, one relative path per line; written into the folder with each
/// update so the next one removes exactly those and nothing the user put there.
const MANIFEST: &str = ".reframe-files";
/// The exact backup files (`*.reframe-old`) the updater created and has not deleted yet. Only these
/// are ever deleted, so a user's own file with that suffix is safe.
const JOURNAL: &str = ".reframe-old-files";
const STAGING: &str = ".update-staging";
const EXTRACTED: &str = "new";
const PACKAGE_ROOT: &str = "Reframe";
const MAIN_BINARY: &str = "reframe-app.exe";
const MAX_ENTRIES: usize = 20_000;
/// Largest unpacked size accepted (4 GiB): a zip bomb must not fill the disk.
const MAX_UNPACKED_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// The installation an update replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The AppImage file the user launched.
    AppImage(PathBuf),
    /// The folder holding `reframe-app.exe` and its libraries.
    Folder(PathBuf),
}

fn unsupported(reason: &'static str) -> UpdateError {
    UpdateError::Unsupported(reason)
}

impl Target {
    /// The installation this process runs from.
    ///
    /// # Errors
    /// [`UpdateError::Unsupported`] on store platforms and on installs that are not a release
    /// package.
    pub fn current() -> Result<Target> {
        let platform =
            Platform::current().ok_or(unsupported("it is distributed through a store"))?;
        let exe = std::env::current_exe().map_err(|e| UpdateError::io("current executable", e))?;
        Target::detect(platform, std::env::var_os("APPIMAGE"), &exe)
    }

    /// The installation for `platform`, given the `APPIMAGE` variable and the executable's path.
    pub fn detect(platform: Platform, appimage: Option<OsString>, exe: &Path) -> Result<Target> {
        match platform {
            Platform::LinuxX64 => {
                let path =
                    PathBuf::from(appimage.ok_or(unsupported("it is not running as an AppImage"))?);
                if path.is_file() {
                    Ok(Target::AppImage(path))
                } else {
                    Err(unsupported(
                        "the AppImage file is not where it was started from",
                    ))
                }
            }
            Platform::WindowsX64 => {
                let dir = exe
                    .parent()
                    .ok_or(unsupported("the executable has no folder"))?;
                if dir.join(PACKAGE_MARKER).is_file() {
                    Ok(Target::Folder(dir.to_path_buf()))
                } else {
                    Err(unsupported("it is not an installed release package"))
                }
            }
        }
    }

    /// The release platform this installation belongs to.
    pub fn platform(&self) -> Platform {
        match self {
            Target::AppImage(_) => Platform::LinuxX64,
            Target::Folder(_) => Platform::WindowsX64,
        }
    }

    /// Where the package is downloaded: on the same volume as the installation, so installing is
    /// a rename.
    pub fn download_dir(&self) -> PathBuf {
        match self {
            Target::AppImage(path) => path.parent().map_or_else(PathBuf::new, Path::to_path_buf),
            Target::Folder(dir) => dir.join(STAGING),
        }
    }

    /// Replaces the installation with the verified `package`.
    ///
    /// # Errors
    /// [`UpdateError::Package`] for a package that is not a Reframe desktop package,
    /// [`UpdateError::Io`] when the installation is not writable. The old installation is intact
    /// whenever this fails.
    pub fn install(&self, package: &Path) -> Result<()> {
        match self {
            Target::AppImage(path) => install_appimage(package, path),
            Target::Folder(dir) => install_folder(package, dir),
        }
    }

    /// Removes what a failed or finished download left behind.
    pub fn discard_staging(&self) {
        if let Target::Folder(dir) = self {
            let _ = fs::remove_dir_all(dir.join(STAGING));
        }
    }

    /// Deletes the backups a previous update journaled; call once at start-up. A backup still
    /// locked stays in the journal and is retried at the next start.
    pub fn clean_leftovers(&self) {
        if let Target::Folder(dir) = self {
            let _ = fs::remove_dir_all(dir.join(STAGING));
            let kept: Vec<PathBuf> = read_list(dir, JOURNAL)
                .into_iter()
                .filter(|backup| {
                    fs::remove_file(dir.join(backup))
                        .is_err_and(|e| e.kind() != io::ErrorKind::NotFound)
                })
                .collect();
            let _ = write_list(dir, JOURNAL, &kept);
        }
    }

    /// Starts the installed program as a separate process. The caller then quits.
    pub fn relaunch(&self) -> Result<()> {
        let program = match self {
            Target::AppImage(path) => path.clone(),
            Target::Folder(dir) => dir.join(MAIN_BINARY),
        };
        let mut command = Command::new(&program);
        // The AppImage runtime sets these for the new instance; the old values name a mount about to vanish.
        for var in ["APPDIR", "ARGV0", "OWD"] {
            command.env_remove(var);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            command.creation_flags(DETACHED_PROCESS);
        }
        command
            .spawn()
            .map(|_| ())
            .map_err(|e| UpdateError::io(format!("start {}", program.display()), e))
    }
}

fn install_appimage(package: &Path, target: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(target)
            .map(|m| m.permissions().mode())
            .unwrap_or(0o755);
        fs::set_permissions(package, fs::Permissions::from_mode(mode | 0o111))
            .map_err(|e| UpdateError::io(package.display().to_string(), e))?;
    }
    fs::rename(package, target).map_err(|e| UpdateError::io(target.display().to_string(), e))
}

fn package_error(message: impl Into<String>) -> UpdateError {
    UpdateError::Package(message.into())
}

fn install_folder(package: &Path, dir: &Path) -> Result<()> {
    let staging = dir.join(STAGING);
    let fresh = staging.join(EXTRACTED);
    if fresh.exists() {
        fs::remove_dir_all(&fresh).map_err(|e| UpdateError::io(fresh.display().to_string(), e))?;
    }
    extract(package, &fresh)?;
    for required in [MAIN_BINARY, PACKAGE_MARKER] {
        if !fresh.join(required).is_file() {
            return Err(package_error(format!("{required} is missing")));
        }
    }
    write_manifest(&fresh)?;
    swap_in(dir, &fresh)?;
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

/// Unpacks the zip's `Reframe/` folder into `into`, refusing paths that escape, links, oversized
/// archives and entries outside `Reframe/`.
fn extract(package: &Path, into: &Path) -> Result<()> {
    let file =
        File::open(package).map_err(|e| UpdateError::io(package.display().to_string(), e))?;
    let mut zip = ZipArchive::new(file).map_err(|e| package_error(e.to_string()))?;
    if zip.is_empty() || zip.len() > MAX_ENTRIES {
        return Err(package_error("unexpected number of entries"));
    }
    let mut budget = MAX_UNPACKED_BYTES;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|e| package_error(e.to_string()))?;
        if entry.is_symlink() {
            return Err(package_error("links are not allowed"));
        }
        let path = entry
            .enclosed_name()
            .ok_or_else(|| package_error("an entry path escapes the package"))?;
        let relative = path.strip_prefix(PACKAGE_ROOT).map_err(|_| {
            package_error(format!("`{}` is outside {PACKAGE_ROOT}/", path.display()))
        })?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let out = into.join(relative);
        let io_err = |e| UpdateError::io(out.display().to_string(), e);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(io_err)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        let mut file = File::create(&out).map_err(io_err)?;
        let written = io::copy(&mut (&mut entry).take(budget + 1), &mut file).map_err(io_err)?;
        if written > budget {
            return Err(UpdateError::TooLarge {
                what: "the unpacked package",
                limit: MAX_UNPACKED_BYTES,
            });
        }
        budget -= written;
    }
    Ok(())
}

/// Every file under `root` (relative paths), backups excluded.
fn list_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                pending.push(path);
            } else if !path.as_os_str().to_string_lossy().ends_with(OLD_SUFFIX)
                && let Ok(relative) = path.strip_prefix(root)
            {
                found.push(relative.to_path_buf());
            }
        }
    }
    Ok(found)
}

fn old_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(OLD_SUFFIX);
    PathBuf::from(name)
}

fn write_manifest(fresh: &Path) -> Result<()> {
    let mut files =
        list_files(fresh).map_err(|e| UpdateError::io(fresh.display().to_string(), e))?;
    files.push(PathBuf::from(MANIFEST));
    write_list(fresh, MANIFEST, &files)
        .map_err(|e| UpdateError::io(fresh.join(MANIFEST).display().to_string(), e))
}

/// Writes `paths` (one per line, forward slashes) to `dir/name`; an empty list removes the file.
fn write_list(dir: &Path, name: &str, paths: &[PathBuf]) -> io::Result<()> {
    let path = dir.join(name);
    if paths.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut lines: Vec<String> = paths
        .iter()
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect();
    lines.sort();
    fs::write(path, lines.join("\n"))
}

/// The paths listed in `dir/name`. Entries that are not plain relative paths inside the folder are
/// dropped, so a damaged file can never point the updater at other files.
fn read_list(dir: &Path, name: &str) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(dir.join(name)) else {
        return Vec::new();
    };
    text.lines()
        .map(PathBuf::from)
        .filter(|path| {
            !path.as_os_str().is_empty()
                && path
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
                && !path.starts_with(STAGING)
        })
        .collect()
}

/// Renames aside the files of the new package and of the previous update (nothing else in `dir` is
/// touched: files the user added stay), then moves the files of `fresh` in. On any failure
/// everything is put back and the error returned.
fn swap_in(dir: &Path, fresh: &Path) -> Result<()> {
    let new_files =
        list_files(fresh).map_err(|e| UpdateError::io(fresh.display().to_string(), e))?;
    let owned: BTreeSet<PathBuf> = new_files
        .iter()
        .cloned()
        .chain(read_list(dir, MANIFEST))
        .collect();
    let old_files: Vec<PathBuf> = owned
        .into_iter()
        .filter(|relative| {
            !relative.as_os_str().to_string_lossy().ends_with(OLD_SUFFIX)
                && fs::symlink_metadata(dir.join(relative)).is_ok_and(|meta| !meta.is_dir())
        })
        .collect();
    let journal = read_list(dir, JOURNAL);
    for relative in &old_files {
        let backup = old_name(relative);
        if dir.join(&backup).exists() && !journal.contains(&backup) {
            return Err(package_error(format!(
                "`{}` already exists and is not an updater backup",
                backup.display()
            )));
        }
    }
    let mut aside: Vec<&PathBuf> = Vec::new();
    let mut placed: Vec<&PathBuf> = Vec::new();
    let result = (|| {
        for relative in &old_files {
            let from = dir.join(relative);
            fs::rename(&from, old_name(&from))
                .map_err(|e| UpdateError::io(from.display().to_string(), e))?;
            aside.push(relative);
        }
        for relative in &new_files {
            let to = dir.join(relative);
            let io_err = |e| UpdateError::io(to.display().to_string(), e);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(io_err)?;
            }
            fs::rename(fresh.join(relative), &to).map_err(io_err)?;
            placed.push(relative);
        }
        Ok(())
    })();
    if result.is_err() {
        for relative in placed.iter().rev() {
            let _ = fs::rename(dir.join(relative), fresh.join(relative));
        }
        for relative in aside.iter().rev() {
            let original = dir.join(relative);
            let _ = fs::rename(old_name(&original), original);
        }
    } else {
        let backups: BTreeSet<PathBuf> = journal
            .into_iter()
            .chain(old_files.iter().map(|relative| old_name(relative)))
            .collect();
        let backups: Vec<PathBuf> = backups.into_iter().collect();
        let _ = write_list(dir, JOURNAL, &backups);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    fn zip_with(path: &Path, files: &[(&str, &str)]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, body) in files {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }

    fn installation(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }
        dir
    }

    fn text(dir: &Path, name: &str) -> Option<String> {
        fs::read_to_string(dir.join(name)).ok()
    }

    const NEW_PACKAGE: &[(&str, &str)] = &[
        ("Reframe/reframe-app.exe", "new exe"),
        ("Reframe/reframe-package.txt", "1.1.0"),
        ("Reframe/Qt6Core.dll", "new qt"),
        ("Reframe/platforms/qwindows.dll", "new platform"),
    ];

    #[test]
    fn the_folder_install_replaces_files_and_drops_stale_ones() {
        let dir = installation(&[
            ("reframe-app.exe", "old exe"),
            ("reframe-package.txt", "1.0.0"),
            ("Qt6Core.dll", "old qt"),
            ("stale.dll", "gone in the new version"),
            ("platforms/qwindows.dll", "old platform"),
            (MANIFEST, "reframe-app.exe\nstale.dll"),
        ]);
        let package = dir.path().join(STAGING).join("p.zip");
        fs::create_dir_all(package.parent().unwrap()).unwrap();
        zip_with(&package, NEW_PACKAGE);

        Target::Folder(dir.path().into()).install(&package).unwrap();

        assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), "new exe");
        assert_eq!(text(dir.path(), "reframe-package.txt").unwrap(), "1.1.0");
        assert_eq!(
            text(dir.path(), "platforms/qwindows.dll").unwrap(),
            "new platform"
        );
        assert_eq!(text(dir.path(), "stale.dll"), None);
        assert_eq!(
            text(dir.path(), "stale.dll.reframe-old").unwrap(),
            "gone in the new version"
        );
        assert!(!dir.path().join(STAGING).exists());

        Target::Folder(dir.path().into()).clean_leftovers();
        assert_eq!(text(dir.path(), "stale.dll.reframe-old"), None);
        assert_eq!(text(dir.path(), "reframe-app.exe.reframe-old"), None);
        assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), "new exe");
    }

    #[test]
    fn files_the_updater_did_not_install_are_never_touched() {
        let dir = installation(&[
            ("reframe-app.exe", "old exe"),
            ("reframe-package.txt", "1.0.0"),
            ("my notes.txt", "user file"),
            ("plugins/mine.dll", "user plugin"),
            ("notes.reframe-old", "user file that merely has our suffix"),
        ]);
        let target = Target::Folder(dir.path().into());
        for version in ["1.1.0", "1.2.0"] {
            let package = dir.path().join(STAGING).join("p.zip");
            fs::create_dir_all(package.parent().unwrap()).unwrap();
            let marker = format!("Reframe/{PACKAGE_MARKER}");
            let files = [
                ("Reframe/reframe-app.exe", version),
                (marker.as_str(), version),
            ];
            zip_with(&package, &files);
            target.install(&package).unwrap();
            target.clean_leftovers();
            assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), version);
            assert_eq!(text(dir.path(), "my notes.txt").unwrap(), "user file");
            assert_eq!(text(dir.path(), "plugins/mine.dll").unwrap(), "user plugin");
            assert_eq!(
                text(dir.path(), "notes.reframe-old").unwrap(),
                "user file that merely has our suffix"
            );
            assert_eq!(text(dir.path(), "reframe-app.exe.reframe-old"), None);
        }
        let manifest = text(dir.path(), MANIFEST).unwrap();
        assert!(manifest.contains("reframe-app.exe") && !manifest.contains("notes"));
    }

    #[test]
    fn a_user_file_on_a_backup_name_blocks_the_install_instead_of_being_overwritten() {
        let dir = installation(&[
            ("reframe-app.exe", "old exe"),
            ("reframe-app.exe.reframe-old", "user file"),
        ]);
        let package = dir.path().join("p.zip");
        zip_with(&package, NEW_PACKAGE);
        assert!(Target::Folder(dir.path().into()).install(&package).is_err());
        assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), "old exe");
        assert_eq!(
            text(dir.path(), "reframe-app.exe.reframe-old").unwrap(),
            "user file"
        );
    }

    #[test]
    fn a_damaged_manifest_cannot_point_outside_the_folder() {
        let dir = installation(&[(MANIFEST, "../outside.txt\n/abs.txt\n\nok.dll")]);
        assert_eq!(read_list(dir.path(), MANIFEST), [PathBuf::from("ok.dll")]);
    }

    #[test]
    fn a_package_without_the_executable_or_marker_changes_nothing() {
        for missing in ["Reframe/reframe-app.exe", "Reframe/reframe-package.txt"] {
            let dir = installation(&[
                ("reframe-app.exe", "old exe"),
                ("reframe-package.txt", "1.0.0"),
            ]);
            let package = dir.path().join("p.zip");
            let files: Vec<_> = NEW_PACKAGE
                .iter()
                .filter(|(n, _)| *n != missing)
                .copied()
                .collect();
            zip_with(&package, &files);
            let error = Target::Folder(dir.path().into())
                .install(&package)
                .unwrap_err();
            assert!(
                matches!(error, UpdateError::Package(_)),
                "{missing}: {error}"
            );
            assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), "old exe");
            assert_eq!(text(dir.path(), "reframe-package.txt").unwrap(), "1.0.0");
        }
    }

    #[test]
    fn hostile_archives_are_refused_before_anything_moves() {
        let hostile: &[&[(&str, &str)]] = &[
            &[
                ("Reframe/../evil.txt", "x"),
                ("Reframe/reframe-app.exe", "x"),
            ],
            &[("../evil.txt", "x")],
            &[("/etc/evil.txt", "x")],
            &[("Other/reframe-app.exe", "x")],
            &[],
        ];
        for files in hostile {
            let dir = installation(&[("reframe-app.exe", "old exe")]);
            let package = dir.path().join("p.zip");
            zip_with(&package, files);
            assert!(Target::Folder(dir.path().into()).install(&package).is_err());
            assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), "old exe");
            assert!(!dir.path().parent().unwrap().join("evil.txt").exists());
        }
    }

    #[test]
    fn a_failed_swap_puts_the_old_files_back() {
        let dir = installation(&[("reframe-app.exe", "old exe"), ("Qt6Core.dll", "old qt")]);
        let fresh = dir.path().join(STAGING).join(EXTRACTED);
        fs::create_dir_all(&fresh).unwrap();
        fs::write(fresh.join("reframe-app.exe"), "new exe").unwrap();
        // a directory where the second new file must go makes its move fail
        fs::create_dir_all(dir.path().join("zzz")).unwrap();
        fs::write(fresh.join("zzz"), "collides with a directory").unwrap();

        assert!(swap_in(dir.path(), &fresh).is_err());

        assert_eq!(text(dir.path(), "reframe-app.exe").unwrap(), "old exe");
        assert_eq!(text(dir.path(), "Qt6Core.dll").unwrap(), "old qt");
        assert_eq!(text(dir.path(), "reframe-app.exe.reframe-old"), None);
    }

    #[test]
    fn detect_updates_only_release_packages() {
        let dir = installation(&[("reframe-app.exe", "exe")]);
        let exe = dir.path().join("reframe-app.exe");
        assert!(matches!(
            Target::detect(Platform::WindowsX64, None, &exe),
            Err(UpdateError::Unsupported(_))
        ));
        fs::write(dir.path().join(PACKAGE_MARKER), "1.0.0").unwrap();
        assert_eq!(
            Target::detect(Platform::WindowsX64, None, &exe).unwrap(),
            Target::Folder(dir.path().into())
        );

        let image = dir.path().join("Reframe.AppImage");
        assert!(Target::detect(Platform::LinuxX64, None, &exe).is_err());
        assert!(Target::detect(Platform::LinuxX64, Some(image.clone().into()), &exe).is_err());
        fs::write(&image, "image").unwrap();
        assert_eq!(
            Target::detect(Platform::LinuxX64, Some(image.clone().into()), &exe).unwrap(),
            Target::AppImage(image)
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_appimage_is_replaced_atomically_and_stays_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = installation(&[("Reframe.AppImage", "old image")]);
        let image = dir.path().join("Reframe.AppImage");
        fs::set_permissions(&image, fs::Permissions::from_mode(0o750)).unwrap();
        let package = dir.path().join(".Reframe.AppImage.part");
        fs::write(&package, "new image").unwrap();

        Target::AppImage(image.clone()).install(&package).unwrap();

        assert_eq!(fs::read_to_string(&image).unwrap(), "new image");
        assert!(!package.exists());
        let mode = fs::metadata(&image).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        assert_eq!(mode & 0o777, 0o751);
    }
}
