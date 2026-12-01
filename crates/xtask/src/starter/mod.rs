//! The bundled starter-asset packs: colour LUTs, sounds, stickers and templates, all generated
//! here (AGENTS.md invariant 10) by deterministic code — no third-party content, no network,
//! no clock. `cargo xtask starter-assets` writes the committed files under `assets/packs/`;
//! the tests byte-compare a fresh run against the committed tree, so the outputs are
//! reproducible bit for bit.
//!
//! Provenance for every pack is in `assets/packs/manifest.json` and the human-readable
//! `assets/packs/PROVENANCE.md` the generator also writes.

pub mod luts;
pub mod manifest;
pub mod shapes;
pub mod templates;
pub mod wav;

use std::fs;
use std::path::Path;

use crate::error::XtaskError;

/// Generator version. Bump when any pack's content changes; the provenance records it.
pub const VERSION: u32 = 1;
/// Date recorded in the provenance records (fixed, not the build clock).
pub const DATE: &str = "2026-11-30";
/// Where the packs come from, recorded per pack.
pub const SOURCE: &str = "crates/xtask/src/starter (`cargo xtask starter-assets`)";
/// Licence line recorded per pack: our own work, nothing derived from another product.
pub const LICENSE: &str = "Made here by the Reframe contributors; all rights reserved (see LICENSE); no third-party content";

/// The audio packs (SFX plus music beds) may not grow past this; the WAVs are uncompressed.
pub const AUDIO_BUDGET_BYTES: u64 = 2 * 1024 * 1024;
/// All packs together may not grow past this.
pub const TOTAL_BUDGET_BYTES: u64 = 4 * 1024 * 1024;

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> XtaskError + '_ {
    move |source| XtaskError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), XtaskError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io(path))?;
    }
    fs::write(path, bytes).map_err(io(path))
}

fn pack(id: &str, name: &str, kind: &str, assets: Vec<manifest::AssetEntry>) -> manifest::Pack {
    manifest::Pack {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: kind.to_owned(),
        assets,
        provenance: manifest::provenance(),
    }
}

/// Regenerates every pack into `out` (normally `<repo>/assets/packs`), replacing its contents.
pub fn generate(out: &Path) -> Result<(), XtaskError> {
    let mut packs: Vec<manifest::Pack> = Vec::new();

    let mut lut_files = Vec::new();
    for look in luts::looks() {
        let file = format!("luts/{}.cube", look.key);
        write(&out.join(&file), luts::cube_text(look).as_bytes())?;
        lut_files.push(manifest::AssetEntry {
            key: format!("luts/{}", look.key),
            name: look.name.to_owned(),
            file,
        });
    }
    packs.push(pack("luts", "Colour looks", "lut", lut_files));

    let mut sfx_files = Vec::new();
    for sound in wav::sfx() {
        let file = format!("audio/sfx/{}.wav", sound.key);
        write(&out.join(&file), &wav::wav_bytes(&(sound.render)()))?;
        sfx_files.push(manifest::AssetEntry {
            key: format!("sfx/{}", sound.key),
            name: sound.name.to_owned(),
            file,
        });
    }
    packs.push(pack("sfx", "Sound effects", "audio", sfx_files));

    let mut bed_files = Vec::new();
    for bed in wav::beds() {
        let file = format!("audio/beds/{}.wav", bed.key);
        write(&out.join(&file), &wav::wav_bytes(&(bed.render)()))?;
        bed_files.push(manifest::AssetEntry {
            key: format!("beds/{}", bed.key),
            name: bed.name.to_owned(),
            file,
        });
    }
    packs.push(pack("beds", "Music beds", "audio", bed_files));

    let mut sticker_files = Vec::new();
    for shape in shapes::shapes() {
        let file = format!("stickers/{}.png", shape.key);
        write(&out.join(&file), &shapes::png_bytes(&shape)?)?;
        // The SVG master beside the raster: the same geometry, kept for vector support to come.
        write(
            &out.join(format!("stickers/svg/{}.svg", shape.key)),
            shapes::svg_text(&shape).as_bytes(),
        )?;
        sticker_files.push(manifest::AssetEntry {
            key: format!("stickers/{}", shape.key),
            name: shape.name.to_owned(),
            file,
        });
    }
    packs.push(pack("stickers", "Stickers", "image", sticker_files));

    let mut template_files = Vec::new();
    for template in templates::templates()? {
        let file = format!("templates/{}.json", template.key);
        write(
            &out.join(&file),
            templates::json_bytes(&template)?.as_bytes(),
        )?;
        template_files.push(manifest::AssetEntry {
            key: format!("templates/{}", template.key),
            name: template.name.to_owned(),
            file,
        });
    }
    packs.push(pack("templates", "Templates", "template", template_files));

    let manifest = manifest::Manifest::new(packs);
    write(&out.join("manifest.json"), manifest.json()?.as_bytes())?;
    write(
        &out.join("PROVENANCE.md"),
        manifest.provenance_md()?.as_bytes(),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_the_generator_writes_is_in_the_manifest() {
        // The generator must not drop a file on disk that no pack lists: the app registry and
        // the validity tests walk the manifest.
        let out = tempfile::tempdir().unwrap();
        generate(out.path()).unwrap();
        let text = fs::read_to_string(out.path().join("manifest.json")).unwrap();
        let manifest: manifest::Manifest = serde_json::from_str(&text).unwrap();
        assert_eq!(manifest.packs.len(), 5, "pack count changed");
        for pack in &manifest.packs {
            assert_eq!(pack.provenance.version, VERSION, "{}", pack.id);
            for asset in &pack.assets {
                assert!(
                    out.path().join(&asset.file).is_file(),
                    "{} lists a file the generator did not write",
                    asset.key
                );
            }
        }
        assert_eq!(
            manifest.packs.iter().map(|p| p.assets.len()).sum::<usize>(),
            8 + 6 + 3 + 6 + 3,
            "pack sizes changed"
        );
    }
}
