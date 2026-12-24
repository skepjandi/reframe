//! Ready-made FFmpeg builds: `vendor/ffmpeg-prebuilt.toml` lists them, `install` downloads and checks
//! one, `package` makes one from a finished build.
//!
//! A build names the folder it was made in: in its pkg-config files, and on macOS in the libraries
//! themselves. `install` rewrites both for the folder it is put in.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::build::{Layout, host_tool, io_error, run, tool_path};
use crate::error::XtaskError;
use crate::fetch;

pub const LIST: &str = "vendor/ffmpeg-prebuilt.toml";
/// In a package: the folder the build was made in.
const MADE_IN: &str = ".reframe-prefix";
pub(crate) const STAMP: &str = ".reframe-stamp";

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    build: Vec<Prebuilt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prebuilt {
    pub target: String,
    pub url: String,
    pub sha256: String,
    pub stamp: String,
}

/// The build for `target` that was made from the present sources.
pub fn find(list: &str, target: &str, stamp: &str) -> Result<Option<Prebuilt>, XtaskError> {
    let list: List =
        toml::from_str(list).map_err(|e| XtaskError::Prebuilt(format!("{LIST}: {e}")))?;
    for build in &list.build {
        if !build.url.starts_with("https://") {
            return Err(XtaskError::Prebuilt(format!("{} is not https", build.url)));
        }
    }
    let fits = |build: &Prebuilt| build.target == target && build.stamp == stamp;
    Ok(list.build.into_iter().find(fits))
}

/// Downloads `build`, checks it and puts it where a build of our own would be.
pub fn install(build: &Prebuilt, layout: &Layout) -> Result<(), XtaskError> {
    println!("==> downloading FFmpeg for {}", build.target);
    let archive = fetch::fetch("prebuilt", &build.url, &build.sha256, &layout.downloads)?;
    unpack(&archive, &layout.prefix)
}

fn unpack(archive: &Path, prefix: &Path) -> Result<(), XtaskError> {
    let _ = std::fs::remove_dir_all(prefix);
    std::fs::create_dir_all(prefix).map_err(io_error(prefix))?;
    let mut tar = host_tool("tar");
    if cfg!(windows) {
        tar.arg("--force-local");
    }
    run(tar
        .arg("-xzf")
        .arg(tool_path(archive))
        .arg("-C")
        .arg(tool_path(prefix)))?;
    let made_in = prefix.join(MADE_IN);
    let old = std::fs::read_to_string(&made_in).map_err(io_error(&made_in))?;
    relocate(prefix, old.trim())?;
    std::fs::remove_file(&made_in).map_err(io_error(&made_in))
}

/// Writes `<out>` from the build at `prefix`, and returns the entry for the list.
pub fn package(target: &str, prefix: &Path, out: &Path) -> Result<String, XtaskError> {
    let stamp_path = prefix.join(STAMP);
    let stamp = std::fs::read_to_string(&stamp_path).map_err(io_error(&stamp_path))?;
    let made_in = prefix.join(MADE_IN);
    std::fs::write(&made_in, tool_path(prefix)).map_err(io_error(&made_in))?;
    let mut tar = host_tool("tar");
    if cfg!(windows) {
        tar.arg("--force-local");
    }
    let packed = run(tar
        .arg("-czf")
        .arg(tool_path(out))
        .arg("-C")
        .arg(tool_path(prefix))
        .arg("."));
    std::fs::remove_file(&made_in).map_err(io_error(&made_in))?;
    packed?;
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    Ok(format!(
        "[[build]]\ntarget = \"{target}\"\nurl = \"https://github.com/skepjandi/reframe/releases/download/<tag>/{name}\"\nsha256 = \"{}\"\nstamp = \"{}\"\n",
        fetch::sha256_file(out)?,
        stamp.trim()
    ))
}

fn files(folder: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let entries = std::fs::read_dir(folder).map_err(io_error(folder))?;
    let real = |entry: &std::fs::DirEntry| entry.file_type().is_ok_and(|kind| kind.is_file());
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(real)
        .map(|entry| entry.path())
        .collect();
    files.sort();
    Ok(files)
}

/// Replaces the folder `old` by `prefix` in everything that names it.
fn relocate(prefix: &Path, old: &str) -> Result<(), XtaskError> {
    let new = tool_path(prefix);
    if old == new {
        return Ok(());
    }
    let lib = prefix.join("lib");
    let has = |path: &Path, ending: &str| path.extension().is_some_and(|e| e == ending);
    let mut texts = files(&lib.join("pkgconfig"))?;
    texts.extend(files(&lib)?.into_iter().filter(|path| has(path, "la")));
    for path in texts {
        let text = std::fs::read_to_string(&path).map_err(io_error(&path))?;
        std::fs::write(&path, text.replace(old, &new)).map_err(io_error(&path))?;
    }
    for library in files(&lib)?.iter().filter(|path| has(path, "dylib")) {
        let output = Command::new("otool")
            .arg("-L")
            .arg(library)
            .output()
            .map_err(|source| XtaskError::CommandStart {
                command: "otool -L".to_owned(),
                source,
            })?;
        let mut rename = Command::new("install_name_tool");
        // The first line is the file, the second its own name, the others what it needs.
        for (line, text) in String::from_utf8_lossy(&output.stdout).lines().enumerate() {
            let name = text.trim().split(" (").next().unwrap_or_default();
            let Some(rest) = name.strip_prefix(old).filter(|_| line > 0) else {
                continue;
            };
            let renamed = format!("{new}{rest}");
            if line == 1 {
                rename.args(["-id", &renamed]);
            } else {
                rename.args(["-change", name, &renamed]);
            }
        }
        run(rename.arg(library))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = "[[build]]\ntarget = \"a\"\nurl = \"https://x/y.tar.gz\"\nsha256 = \"00\"\nstamp = \"s1\"\n";

    #[test]
    fn only_a_build_of_the_present_sources_is_used() {
        assert!(find(ENTRY, "a", "s1").unwrap().is_some());
        assert!(find(ENTRY, "a", "s2").unwrap().is_none());
        assert!(find(ENTRY, "b", "s1").unwrap().is_none());
        assert!(find("", "a", "s1").unwrap().is_none());
        assert!(find(&ENTRY.replace("https", "http"), "a", "s1").is_err());
        assert!(find("[[build]]\ntarget = 1\n", "a", "s1").is_err());
    }

    #[test]
    fn the_committed_list_can_be_read() {
        let list = std::fs::read_to_string(crate::repo_root().join(LIST)).unwrap();
        find(&list, "none", "none").unwrap();
    }

    #[test]
    fn a_package_works_in_another_folder() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        let pkgconfig = from.join("lib/pkgconfig");
        std::fs::create_dir_all(&pkgconfig).unwrap();
        let text = format!("prefix={}\nlibdir=${{prefix}}/lib\n", tool_path(&from));
        std::fs::write(pkgconfig.join("libavcodec.pc"), text).unwrap();
        std::fs::write(from.join(STAMP), "s1\n").unwrap();
        let archive = folder.path().join("build.tar.gz");
        let entry = package("a", &from, &archive).unwrap();
        let found = find(&entry, "a", "s1").unwrap().unwrap();
        assert_eq!(found.sha256, fetch::sha256_file(&archive).unwrap());
        assert!(!from.join(MADE_IN).exists());

        unpack(&archive, &to).unwrap();
        let moved = std::fs::read_to_string(to.join("lib/pkgconfig/libavcodec.pc")).unwrap();
        assert!(moved.contains(&tool_path(&to)), "{moved}");
        assert!(!moved.contains(&tool_path(&from)), "{moved}");
        assert!(to.join(STAMP).exists() && !to.join(MADE_IN).exists());
    }
}
