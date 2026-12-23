#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use image::GenericImageView;
use reframe_xtask::starter::{self, AUDIO_BUDGET_BYTES, TOTAL_BUDGET_BYTES};
use serde::Deserialize;

#[derive(Deserialize)]
struct Manifest {
    packs: Vec<Pack>,
}

#[derive(Deserialize)]
struct Pack {
    id: String,
    name: String,
    kind: String,
    assets: Vec<Entry>,
    provenance: Provenance,
}

#[derive(Deserialize)]
struct Entry {
    key: String,
    file: String,
}

#[derive(Deserialize)]
struct Provenance {
    source: String,
    version: u32,
    license: String,
    date: String,
    deterministic: bool,
}

fn committed_packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs")
}

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}

fn manifest(root: &Path) -> Manifest {
    serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap()
}

#[test]
fn regeneration_is_byte_identical_to_each_other_and_the_committed_pack() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    starter::generate(first.path()).unwrap();
    starter::generate(second.path()).unwrap();
    let expected = files(&committed_packs());
    let same = |made: &Path, what: &str| {
        let made = files(made);
        let names = |files: &BTreeMap<PathBuf, Vec<u8>>| files.keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&made), names(&expected), "{what}");
        let differing: Vec<_> = made
            .iter()
            .filter(|(name, bytes)| expected[*name] != **bytes)
            .map(|(name, _)| name)
            .collect();
        assert!(differing.is_empty(), "{what}: {differing:?}");
    };
    same(first.path(), "generator differs from committed outputs");
    same(second.path(), "two generator runs differ");
}

#[test]
fn every_listed_asset_validates_with_its_real_format_parser() {
    let root = committed_packs();
    let manifest = manifest(&root);
    let mut count = 0;
    for pack in manifest.packs {
        for entry in pack.assets {
            let path = root.join(&entry.file);
            assert!(path.is_file(), "{} has no file", entry.key);
            count += 1;
            match pack.kind.as_str() {
                "lut" => {
                    let lut = reframe_fx::lut::Lut::parse_cube_bytes(&fs::read(path).unwrap())
                        .unwrap_or_else(|e| panic!("{}: {e}", entry.key));
                    assert_eq!(lut.size, 17, "{}", entry.key);
                }
                "template" => {
                    let template: reframe_core::template::Template =
                        serde_json::from_slice(&fs::read(path).unwrap())
                            .unwrap_or_else(|e| panic!("{}: {e}", entry.key));
                    template
                        .validate()
                        .unwrap_or_else(|e| panic!("{}: {e}", entry.key));
                }
                "audio" => {
                    // The decode itself uses the real FFmpeg-backed AudioDecoder in
                    // crates/media/tests/bundled_packs.rs; here pin the PCM container header.
                    let bytes = fs::read(path).unwrap();
                    assert_eq!(&bytes[..4], b"RIFF", "{}", entry.key);
                    assert_eq!(&bytes[8..12], b"WAVE", "{}", entry.key);
                    assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16);
                }
                "image" => {
                    let image = image::open(path).unwrap_or_else(|e| panic!("{}: {e}", entry.key));
                    assert_eq!(image.dimensions(), (512, 512), "{}", entry.key);
                }
                kind => panic!("unknown pack kind {kind:?}"),
            }
        }
    }
    assert_eq!(count, 26);
}

#[test]
fn provenance_is_present_per_pack_and_sizes_stay_in_budget() {
    let root = committed_packs();
    let manifest = manifest(&root);
    assert_eq!(manifest.packs.len(), 5);
    for pack in &manifest.packs {
        assert_eq!(pack.provenance.version, starter::VERSION, "{}", pack.id);
        assert!(pack.provenance.source.contains("crates/xtask/src/starter"));
        assert!(pack.provenance.license.contains("no third-party content"));
        assert_eq!(pack.provenance.date, starter::DATE);
        assert!(pack.provenance.deterministic);
    }
    let audio_bytes: u64 = manifest
        .packs
        .iter()
        .filter(|p| p.kind == "audio")
        .flat_map(|p| &p.assets)
        .map(|a| fs::metadata(root.join(&a.file)).unwrap().len())
        .sum();
    let total_bytes: u64 = files(&root).values().map(|b| b.len() as u64).sum();
    assert!(
        audio_bytes <= AUDIO_BUDGET_BYTES,
        "audio pack is {audio_bytes} bytes"
    );
    assert!(
        total_bytes <= TOTAL_BUDGET_BYTES,
        "all packs are {total_bytes} bytes"
    );

    let provenance = fs::read_to_string(root.join("PROVENANCE.md")).unwrap();
    for pack in manifest.packs {
        assert!(
            provenance.contains(&pack.name),
            "missing provenance for {}",
            pack.id
        );
    }
}

#[test]
fn each_svg_master_is_well_formed_and_has_only_generated_polygons() {
    let root = committed_packs();
    for entry in fs::read_dir(root.join("stickers/svg")).unwrap() {
        let path = entry.unwrap().path();
        let svg = fs::read_to_string(&path).unwrap();
        assert!(svg.starts_with("<svg "), "{}", path.display());
        assert!(svg.ends_with("</svg>\n"), "{}", path.display());
        assert_eq!(svg.matches("<svg ").count(), 1);
        assert_eq!(svg.matches("</svg>").count(), 1);
        assert_eq!(svg.matches("<polygon ").count(), svg.matches("/>").count());
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("href="));
    }
}
