//! Puts together the `licenses/` folder of one platform's package.

use std::path::{Path, PathBuf};

use super::crates::{self, Allowed};
use super::{Entry, Kind, from_manifest, io, library_stems, licences, readme, write};
use crate::build::Layout;
use crate::error::XtaskError;
use crate::manifest::Manifest;
use crate::{platform, skills};

/// Where `cargo xtask ffmpeg` keeps the licence texts of what it built, one folder per component.
pub const FFMPEG_TEXTS: &str = "share/licenses";

/// Folders of bundled files, each with its licence beside it.
const BUNDLED: &[(&str, &str, Kind, &str)] = &[
    (
        "Noto Sans and twelve display fonts",
        "OFL-1.1",
        Kind::Font,
        "assets/fonts",
    ),
    (
        "Instrument Sans and JetBrains Mono",
        "OFL-1.1",
        Kind::Font,
        "crates/app/assets/fonts",
    ),
    (
        "Lucide icons",
        "ISC AND MIT",
        Kind::Asset,
        "crates/app/assets/icons",
    ),
    (
        "CMU Pronouncing Dictionary",
        "BSD-2-Clause",
        Kind::Asset,
        "crates/generate/data",
    ),
];

/// Writes the folder for `target` to `out`. `qt_version` is the Qt inside the package.
pub fn collect(
    root: &Path,
    target: &str,
    qt_version: &str,
    out: &Path,
) -> Result<usize, XtaskError> {
    let qt = qt_version.split('.').map(str::parse::<u32>);
    if qt_version.split('.').count() != 3 || qt.into_iter().any(|part| part.is_err()) {
        return Err(licences(format!("{qt_version} is not a Qt version")));
    }
    let read = |path: PathBuf| std::fs::read_to_string(&path).map_err(|source| io(&path, source));
    let manifest = Manifest::parse(&read(root.join("vendor/ffmpeg.toml"))?)?;
    let spdx = root.join("crates/xtask/spdx");
    let work = tempfile::tempdir().map_err(|source| io(Path::new("a temporary folder"), source))?;

    let mut entries = vec![app(root)];
    entries.extend(ffmpeg(&manifest, root, target)?);
    entries.push(qt_entry(qt_version, &spdx));
    if platform::os_of(target)? == platform::Os::Linux {
        entries.push(icu(&spdx));
    }
    for (name, licence, kind, folder) in BUNDLED {
        entries.push(bundled(name, licence, *kind, &root.join(folder))?);
    }
    entries.extend(community_skills(root)?);
    let allowed = Allowed::parse(&read(root.join("deny.toml"))?)?;
    let metadata = crates::metadata(root, target)?;
    entries.extend(crates::entries(&metadata, &allowed, &spdx, work.path())?);

    if let Some(bare) = entries.iter().find(|e| e.texts.is_empty()) {
        return Err(licences(format!("{} has no licence text", bare.name)));
    }
    let count = entries.len();
    write(
        out,
        target,
        entries,
        &readme(target, qt_version, &manifest.ffmpeg),
    )?;
    Ok(count)
}

fn community_skills(root: &Path) -> Result<Vec<Entry>, XtaskError> {
    let packed = skills::packed(root)?;
    let entries = packed.skills.into_iter().map(|skill| Entry {
        kind: Kind::Asset,
        texts: vec![
            root.join(skills::FOLDER)
                .join(&skill.name)
                .join(skills::NOTICE),
        ],
        name: format!("Skill {}", skill.name),
        version: skill.commit,
        license: skill.license,
        source: format!("https://github.com/{}", skill.repository),
        libraries: Vec::new(),
    });
    Ok(entries.collect())
}

fn app(root: &Path) -> Entry {
    Entry {
        kind: Kind::App,
        name: "reframe".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        license: "MPL-2.0".to_owned(),
        source: "https://github.com/skepjandi/reframe".to_owned(),
        libraries: Vec::new(),
        texts: vec![root.join("LICENSE"), root.join("NOTICE.md")],
    }
}

fn ffmpeg(manifest: &Manifest, root: &Path, target: &str) -> Result<Vec<Entry>, XtaskError> {
    let prefix = Layout::new(root, target).prefix;
    let texts = prefix.join(FFMPEG_TEXTS);
    if !texts.is_dir() {
        return Err(licences(format!(
            "{} has no licence texts; run `cargo xtask ffmpeg` again",
            prefix.display()
        )));
    }
    let mut names = Vec::new();
    for folder in ["lib", "bin", "Frameworks"] {
        let folder = prefix.join(folder);
        let Ok(files) = std::fs::read_dir(&folder) else {
            continue;
        };
        for file in files {
            let file = file.map_err(|source| io(&folder, source))?;
            names.push(file.file_name().to_string_lossy().into_owned());
        }
    }
    let libraries = library_stems(names.iter().map(String::as_str));
    if libraries.is_empty() {
        return Err(licences(format!("{} holds no libraries", prefix.display())));
    }
    let skipped = |name: &str| {
        manifest
            .lib
            .iter()
            .any(|lib| lib.name == name && lib.skipped_on(target).is_some())
    };
    let mut entries = from_manifest(manifest, &texts, &[]);
    entries.retain(|entry| !skipped(&entry.name));
    if let Some(first) = entries.first_mut() {
        first.libraries = libraries;
    }
    Ok(entries)
}

fn qt_entry(version: &str, spdx: &Path) -> Entry {
    let minor = version.rsplit_once('.').map_or(version, |(minor, _)| minor);
    Entry {
        kind: Kind::Library,
        name: "Qt".to_owned(),
        version: version.to_owned(),
        license: "LGPL-3.0-only".to_owned(),
        source: format!("https://download.qt.io/official_releases/qt/{minor}/{version}/single/"),
        libraries: vec!["qt*".to_owned()],
        // The LGPL adds permissions to the GPL and refers to its text.
        texts: vec![
            spdx.join("LGPL-3.0-only.txt"),
            spdx.join("GPL-3.0-only.txt"),
        ],
    }
}

/// Qt's own Linux build brings ICU along.
fn icu(spdx: &Path) -> Entry {
    Entry {
        kind: Kind::Library,
        name: "ICU".to_owned(),
        version: "as shipped with Qt".to_owned(),
        license: "Unicode-3.0".to_owned(),
        source: "https://github.com/unicode-org/icu".to_owned(),
        libraries: vec!["icu*".to_owned()],
        texts: vec![spdx.join("Unicode-3.0.txt")],
    }
}

/// The licence and provenance files in `folder`. A folder without a licence is an error.
fn bundled(name: &str, licence: &str, kind: Kind, folder: &Path) -> Result<Entry, XtaskError> {
    let mut texts = Vec::new();
    let mut licensed = false;
    for file in std::fs::read_dir(folder).map_err(|source| io(folder, source))? {
        let file = file.map_err(|source| io(folder, source))?;
        let file_name = file.file_name().to_string_lossy().into_owned();
        let is_licence = file_name.contains("OFL") || file_name.starts_with("LICENSE");
        licensed |= is_licence;
        if is_licence || file_name.starts_with("PROVENANCE") {
            texts.push(file.path());
        }
    }
    if !licensed {
        return Err(licences(format!(
            "{} has no licence file",
            folder.display()
        )));
    }
    texts.sort();
    Ok(Entry {
        kind,
        name: name.to_owned(),
        version: String::new(),
        license: licence.to_owned(),
        source: String::new(),
        libraries: Vec::new(),
        texts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundled_folder_needs_its_licence() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Font.ttf"), "x").unwrap();
        std::fs::write(dir.path().join("PROVENANCE"), "x").unwrap();
        assert!(bundled("f", "OFL-1.1", Kind::Font, dir.path()).is_err());
        std::fs::write(dir.path().join("Font-OFL.txt"), "x").unwrap();
        let entry = bundled("f", "OFL-1.1", Kind::Font, dir.path()).unwrap();
        assert_eq!(entry.texts.len(), 2);
    }

    #[test]
    fn a_malformed_qt_version_is_refused_first() {
        let dir = tempfile::tempdir().unwrap();
        for version in ["", "6", "6.8", "6.8.x", "v6.8.3"] {
            let error = collect(dir.path(), "t", version, dir.path()).unwrap_err();
            assert!(error.to_string().contains("Qt version"), "{version}");
        }
    }

    /// The whole folder for this machine, from the real sources: needs the network once.
    #[test]
    #[ignore = "downloads the pinned FFmpeg archives; run by hand after changing versions"]
    fn the_real_folder_for_this_machine_is_complete() {
        let root = crate::repo_root();
        let target = crate::build::host_triple().unwrap();
        let text = std::fs::read_to_string(root.join("vendor/ffmpeg.toml")).unwrap();
        let manifest = Manifest::parse(&text).unwrap();
        let work = tempfile::tempdir().unwrap();
        crate::build::keep_all_licences(&manifest, &root, &target, work.path()).unwrap();
        for entry in from_manifest(&manifest, &work.path().join(FFMPEG_TEXTS), &[]) {
            assert!(!entry.texts.is_empty());
            for text in entry.texts {
                assert!(std::fs::metadata(&text).unwrap().len() > 200, "{text:?}");
            }
        }
        let metadata = crates::metadata(&root, &target).unwrap();
        let deny = std::fs::read_to_string(root.join("deny.toml")).unwrap();
        let allowed = Allowed::parse(&deny).unwrap();
        let spdx = root.join("crates/xtask/spdx");
        let found = crates::entries(&metadata, &allowed, &spdx, work.path()).unwrap();
        assert!(found.len() > 150, "{}", found.len());
        assert!(found.iter().all(|entry| !entry.texts.is_empty()));
        let whisper = found.iter().find(|e| e.name == "whisper-rs-sys").unwrap();
        assert!(
            whisper
                .texts
                .iter()
                .any(|t| t.ends_with("whisper.cpp-LICENSE"))
        );
    }
}
