//! The Rust crates inside the app, from `cargo metadata`, with their licence texts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::{Entry, Kind, create_dir, io, licences, spdx, write_file};
use crate::error::XtaskError;

const ROOT: &str = "reframe-app";

#[derive(Debug, Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Debug, Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    /// `None` for a crate of this workspace.
    source: Option<String>,
    license: Option<String>,
    repository: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    manifest_path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Debug, Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<DependencyKind>,
}

#[derive(Debug, Deserialize)]
struct DependencyKind {
    /// `None` for a normal dependency; build and development ones are not in the app.
    kind: Option<String>,
}

/// The licences `deny.toml` allows, so there is one list for the whole project.
#[derive(Debug, Default)]
pub struct Allowed {
    everywhere: BTreeSet<String>,
    exceptions: BTreeMap<String, BTreeSet<String>>,
}

impl Allowed {
    pub fn parse(deny: &str) -> Result<Allowed, XtaskError> {
        #[derive(Deserialize)]
        struct Deny {
            licenses: Licenses,
        }
        #[derive(Deserialize)]
        struct Licenses {
            allow: BTreeSet<String>,
            #[serde(default)]
            exceptions: Vec<Exception>,
        }
        #[derive(Deserialize)]
        struct Exception {
            name: String,
            allow: BTreeSet<String>,
        }
        let deny: Deny =
            toml::from_str(deny).map_err(|e| licences(format!("deny.toml: {}", e.message())))?;
        Ok(Allowed {
            everywhere: deny.licenses.allow,
            exceptions: deny
                .licenses
                .exceptions
                .into_iter()
                .map(|e| (e.name, e.allow))
                .collect(),
        })
    }

    fn covers(&self, package: &str, licence: &str) -> bool {
        self.everywhere.contains(licence)
            || self
                .exceptions
                .get(package)
                .is_some_and(|allowed| allowed.contains(licence))
    }
}

/// `cargo metadata` for the crates built for `target`.
pub fn metadata(root: &Path, target: &str) -> Result<String, XtaskError> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", target])
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|source| XtaskError::CommandStart {
            command: "cargo metadata".to_owned(),
            source,
        })?;
    if !output.status.success() {
        return Err(XtaskError::CommandFailed {
            command: "cargo metadata".to_owned(),
            status: output.status.to_string(),
        });
    }
    String::from_utf8(output.stdout).map_err(|_| licences("cargo metadata is not text".to_owned()))
}

/// One entry per crate from outside this workspace that ends up in the app. Texts that have to be
/// written or renamed are put into `work`; `spdx_texts` holds the canonical licence texts.
pub fn entries(
    metadata: &str,
    allowed: &Allowed,
    spdx_texts: &Path,
    work: &Path,
) -> Result<Vec<Entry>, XtaskError> {
    let metadata: Metadata = serde_json::from_str(metadata)
        .map_err(|e| licences(format!("cargo metadata was not understood: {e}")))?;
    shipped(&metadata)?
        .into_iter()
        .map(|package| entry(package, allowed, spdx_texts, work))
        .collect()
}

fn shipped(metadata: &Metadata) -> Result<Vec<&Package>, XtaskError> {
    let packages: BTreeMap<&str, &Package> = metadata
        .packages
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let nodes: BTreeMap<&str, &Node> = metadata
        .resolve
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n))
        .collect();
    let root = metadata
        .packages
        .iter()
        .find(|p| p.name == ROOT && p.source.is_none())
        .ok_or_else(|| licences(format!("cargo metadata has no {ROOT}")))?;
    let mut seen = BTreeSet::new();
    let mut open = vec![root.id.as_str()];
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        let dependencies = nodes.get(id).map_or(&[][..], |node| &node.deps);
        open.extend(
            dependencies
                .iter()
                .filter(|d| d.dep_kinds.iter().any(|k| k.kind.is_none()))
                .map(|d| d.pkg.as_str()),
        );
    }
    Ok(seen
        .into_iter()
        .filter_map(|id| packages.get(id).copied())
        .filter(|package| package.source.is_some())
        .collect())
}

fn entry(
    package: &Package,
    allowed: &Allowed,
    spdx_texts: &Path,
    work: &Path,
) -> Result<Entry, XtaskError> {
    let label = format!("{} {}", package.name, package.version);
    let expression = package.license.as_deref().unwrap_or_default();
    let chosen =
        spdx::choose(expression, &|id| allowed.covers(&package.name, id)).ok_or_else(|| {
            licences(format!(
                "{label}: no licence deny.toml allows in {expression:?}"
            ))
        })?;
    let folder = package
        .manifest_path
        .parent()
        .ok_or_else(|| licences(format!("{label}: has no folder")))?;
    let work = work.join(format!("{}-{}", package.name, package.version));
    // A `-sys` crate carries the C sources it builds, with licences of their own.
    let depth = if package.name.ends_with("-sys") { 2 } else { 0 };
    let mut own = Vec::new();
    find_texts(folder, "", depth, &mut own)?;
    let mut texts = Vec::new();
    for (prefix, path) in own {
        if prefix.is_empty() {
            texts.push(path);
            continue;
        }
        create_dir(&work)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let renamed = work.join(format!("{prefix}{name}"));
        std::fs::copy(&path, &renamed).map_err(|source| io(&path, source))?;
        texts.push(renamed);
    }
    let has_own = texts.iter().any(|t| t.parent() == Some(folder));
    if !has_own {
        create_dir(&work)?;
        for licence in &chosen {
            for path in
                spdx::texts(licence, spdx_texts).map_err(|e| licences(format!("{label}: {e}")))?
            {
                let text = std::fs::read_to_string(&path).map_err(|source| io(&path, source))?;
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let out = work.join(name.as_ref());
                write_file(&out, &format!("{}{text}", heading(package, &label)))?;
                texts.push(out);
            }
        }
    }
    texts.sort();
    Ok(Entry {
        kind: Kind::Crate,
        name: package.name.clone(),
        version: package.version.clone(),
        license: expression.to_owned(),
        source: format!(
            "https://crates.io/crates/{}/{}",
            package.name, package.version
        ),
        libraries: Vec::new(),
        texts,
    })
}

/// Who made a crate that names its licence but does not carry the text.
fn heading(package: &Package, label: &str) -> String {
    let mut heading = format!("{label}\n");
    if !package.authors.is_empty() {
        heading.push_str(&format!("Authors: {}\n", package.authors.join(", ")));
    }
    if let Some(repository) = &package.repository {
        heading.push_str(&format!("{repository}\n"));
    }
    heading.push_str("The crate names this licence but does not carry its text.\n\n");
    heading
}

/// Licence files in `folder` and `depth` levels below it, each with its folder as a prefix.
fn find_texts(
    folder: &Path,
    prefix: &str,
    depth: usize,
    found: &mut Vec<(String, PathBuf)>,
) -> Result<(), XtaskError> {
    let entries = std::fs::read_dir(folder).map_err(|source| io(folder, source))?;
    for entry in entries {
        let entry = entry.map_err(|source| io(folder, source))?;
        let kind = entry.file_type().map_err(|source| io(folder, source))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_file() && is_licence_file(&name) {
            found.push((prefix.to_owned(), entry.path()));
        } else if kind.is_dir() && depth > 0 {
            find_texts(&entry.path(), &format!("{prefix}{name}-"), depth - 1, found)?;
        }
    }
    Ok(())
}

fn is_licence_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    // Not source code such as `license.rs`.
    let source = [".rs", ".py", ".toml", ".c", ".h", ".sh", ".json"];
    [
        "license",
        "licence",
        "copying",
        "notice",
        "copyright",
        "unlicense",
    ]
    .iter()
    .any(|start| name.starts_with(start))
        && !source.iter().any(|end| name.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DENY: &str = r#"
[graph]
all-features = true
[licenses]
version = 2
allow = ["MIT", "Apache-2.0"]
[[licenses.exceptions]]
name = "odd-sys"
allow = ["Unlicense"]
"#;

    struct Fixture {
        dir: tempfile::TempDir,
        packages: Vec<String>,
        links: Vec<String>,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let app = r#"{"id":"app","name":"reframe-app","version":"1.0.0","source":null,"license":"MPL-2.0","repository":null,"manifest_path":"/x/Cargo.toml"}"#;
            Fixture {
                dir,
                packages: vec![app.to_owned()],
                links: Vec::new(),
            }
        }

        /// A crate the app depends on in the given way, with these files.
        fn with(mut self, name: &str, licence: &str, kind: &str, files: &[&str]) -> Fixture {
            let folder = self.dir.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            for file in files {
                let path = folder.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, format!("{name} {file}")).unwrap();
            }
            let manifest = serde_json::to_string(&folder.join("Cargo.toml")).unwrap();
            self.packages.push(format!(
                r#"{{"id":"{name}","name":"{name}","version":"0.1.0","source":"registry","license":{licence},"repository":"https://example.com/{name}","authors":["Ann"],"manifest_path":{manifest}}}"#
            ));
            self.links.push(format!(
                r#"{{"pkg":"{name}","dep_kinds":[{{"kind":{kind}}}]}}"#
            ));
            self
        }

        fn entries(&self) -> Result<Vec<Entry>, XtaskError> {
            let metadata = format!(
                r#"{{"packages":[{}],"resolve":{{"nodes":[{{"id":"app","deps":[{}]}}]}}}}"#,
                self.packages.join(","),
                self.links.join(",")
            );
            entries(
                &metadata,
                &Allowed::parse(DENY).unwrap(),
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("spdx"),
                &self.dir.path().join("work"),
            )
        }
    }

    fn names(entry: &Entry) -> Vec<String> {
        let name = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        entry.texts.iter().map(name).collect()
    }

    #[test]
    fn a_crates_own_files_are_used_and_build_dependencies_left_out() {
        let found = Fixture::new()
            .with(
                "a",
                r#""MIT""#,
                "null",
                &["LICENSE-MIT", "NOTICE", "license.rs"],
            )
            .with("tool", r#""MIT""#, r#""build""#, &["LICENSE"])
            .with("tests", r#""MIT""#, r#""dev""#, &["LICENSE"])
            .entries()
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "a");
        assert_eq!(names(&found[0]), ["LICENSE-MIT", "NOTICE"]);
    }

    #[test]
    fn a_crate_without_a_file_gets_the_canonical_text_with_its_name() {
        let fixture = Fixture::new().with("bare", r#""GPL-3.0-only OR MIT""#, "null", &[]);
        let found = fixture.entries().unwrap();
        assert_eq!(names(&found[0]), ["MIT.txt"]);
        let text = std::fs::read_to_string(&found[0].texts[0]).unwrap();
        assert!(text.starts_with("bare 0.1.0\nAuthors: Ann\nhttps://example.com/bare\n"));
        assert!(text.contains("Permission is hereby granted"));
    }

    #[test]
    fn c_sources_inside_a_sys_crate_bring_their_licences() {
        let files = [
            "engine/LICENSE",
            "engine/deep/COPYING",
            "engine/deep/er/LICENSE",
        ];
        let found = Fixture::new()
            .with("odd-sys", r#""Unlicense""#, "null", &files)
            .entries()
            .unwrap();
        // The crate itself has no text, so its own licence is added to those it carries.
        assert_eq!(
            names(&found[0]),
            ["Unlicense.txt", "engine-LICENSE", "engine-deep-COPYING"]
        );
    }

    #[test]
    fn an_unknown_or_missing_licence_fails_and_names_the_crate() {
        for licence in [r#""GPL-3.0-only""#, "null", r#""""#, r#""Unlicense""#] {
            let error = Fixture::new()
                .with("newcomer", licence, "null", &["LICENSE"])
                .entries()
                .unwrap_err()
                .to_string();
            assert!(error.contains("newcomer 0.1.0"), "{error}");
        }
    }
}
