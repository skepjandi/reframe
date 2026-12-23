use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// The licence folder whose index and texts the build embeds. `scripts/android-build.sh` and
/// `scripts/ios-build.sh` point it at the folder `cargo xtask licenses` writes. Without it the build
/// embeds no texts and `licenses.rs` serves the built-in reframe texts.
const LICENSES_DIR: &str = "REFRAME_LICENSES_DIR";

/// Writes `embedded_licenses.rs` into `OUT_DIR`, which `licenses.rs` includes. Every text the index
/// lists must be in the folder, inside it and UTF-8; a broken folder fails the build.
fn embed_licenses() -> Result<(), String> {
    println!("cargo::rerun-if-env-changed={LICENSES_DIR}");
    let out_dir = std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    let table = match std::env::var_os(LICENSES_DIR) {
        None => {
            "const EMBEDDED: Embedded<'static> = Embedded { index: None, files: &[] };\n".to_owned()
        }
        Some(dir) => {
            let dir = std::path::absolute(&dir)
                .map_err(|error| format!("{LICENSES_DIR} is not a usable path: {error}"))?;
            licenses_table(&dir)?
        }
    };
    let path = Path::new(&out_dir).join("embedded_licenses.rs");
    fs::write(&path, table).map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn licenses_table(dir: &Path) -> Result<String, String> {
    let index_path = dir.join("index.json");
    println!("cargo::rerun-if-changed={}", index_path.display());
    let text = fs::read_to_string(&index_path).map_err(|error| {
        format!(
            "the licence index {} could not be read: {error}",
            index_path.display()
        )
    })?;
    let index: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("the licence index is not valid: {error}"))?;
    if index["version"] != 1 {
        return Err("the licence index must have version 1".to_owned());
    }
    let components = index["components"]
        .as_array()
        .ok_or("the licence index has no components list")?;
    let mut files = BTreeSet::new();
    for component in components {
        let listed = component["files"]
            .as_array()
            .ok_or("a licence component has no files list")?;
        for file in listed {
            let file = file
                .as_str()
                .ok_or("a licence index file entry is not a string")?;
            if !is_relative(file) {
                return Err(format!(
                    "the licence index lists {file}, which is not a relative path inside the folder"
                ));
            }
            files.insert(file.to_owned());
        }
    }
    let root = fs::canonicalize(dir)
        .map_err(|error| format!("{} could not be read: {error}", dir.display()))?;
    let mut entries = String::new();
    for file in &files {
        let path = dir.join(file);
        println!("cargo::rerun-if-changed={}", path.display());
        let resolved = fs::canonicalize(&path)
            .map_err(|error| format!("the licence text {file} is listed but missing: {error}"))?;
        if !resolved.starts_with(&root) {
            return Err(format!(
                "the licence text {file} is outside the licences folder"
            ));
        }
        fs::read_to_string(&resolved)
            .map_err(|error| format!("the licence text {file} is not UTF-8: {error}"))?;
        entries.push_str(&format!(
            "        ({file:?}, include_str!({:?})),\n",
            path.to_string_lossy()
        ));
    }
    Ok(format!(
        "const EMBEDDED: Embedded<'static> = Embedded {{\n    index: Some(include_str!({:?})),\n    files: &[\n{entries}    ],\n}};\n",
        index_path.to_string_lossy()
    ))
}

/// The rule `licenses.rs` applies to every index path at run time.
fn is_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn main() {
    if let Err(error) = embed_licenses() {
        println!("cargo::error={error}");
    }
}
