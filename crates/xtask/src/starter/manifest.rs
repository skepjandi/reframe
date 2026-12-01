//! The pack manifest (`assets/packs/manifest.json`): the machine-readable catalog the app's
//! registry and the validity tests walk, plus the human `PROVENANCE.md` written beside it.
//! Every pack records where it came from, when, under what terms and that it regenerates
//! bit for bit (AGENTS.md invariant 10).

use serde::{Deserialize, Serialize};

use super::{DATE, LICENSE, SOURCE, VERSION};
use crate::error::XtaskError;

#[derive(Debug, Serialize, Deserialize)]
pub struct Provenance {
    pub source: String,
    pub version: u32,
    pub license: String,
    pub date: String,
    pub deterministic: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AssetEntry {
    /// Globally unique import key (`pack/stem`), the handle the app session action takes.
    pub key: String,
    pub name: String,
    /// Path under `assets/packs/`.
    pub file: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Pack {
    pub id: String,
    pub name: String,
    /// `lut`, `audio`, `image` or `template`; decides how the app offers the pack.
    pub kind: String,
    pub assets: Vec<AssetEntry>,
    pub provenance: Provenance,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub packs: Vec<Pack>,
}

impl Manifest {
    pub fn new(packs: Vec<Pack>) -> Manifest {
        Manifest { packs }
    }

    /// Pretty JSON; field order is the struct's, so the output is stable.
    pub fn json(&self) -> Result<String, XtaskError> {
        for pack in &self.packs {
            if pack.provenance.version != VERSION {
                return Err(XtaskError::Starter(format!(
                    "pack {} carries provenance version {} but the generator is {VERSION}",
                    pack.id, pack.provenance.version
                )));
            }
        }
        serde_json::to_string_pretty(self)
            .map_err(|e| XtaskError::Starter(format!("manifest serialization: {e}")))
    }

    /// The provenance record in human-readable form.
    pub fn provenance_md(&self) -> Result<String, XtaskError> {
        let mut out = String::from(
            "# Starter-asset provenance\n\n\
             Everything in this folder is generated in-repo by `cargo xtask starter-assets` — \
             original geometry, formulas and synthesis, no third-party or copied content, no \
             network and no clock. The generator is deterministic: regenerating writes \
             byte-identical files, and a test pins that (`crates/xtask/tests/starter_assets.rs`).\n\n\
             | Pack | Kind | Files | Source | Version | Date | Licence |\n\
             |------|------|-------|--------|---------|------|----------|\n",
        );
        for pack in &self.packs {
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} |\n",
                pack.name,
                pack.kind,
                pack.assets.len(),
                pack.provenance.source,
                pack.provenance.version,
                pack.provenance.date,
                pack.provenance.license,
            ));
        }
        out.push_str(
            "\nRegenerate with `cargo xtask starter-assets` (it writes this folder). Sizes are \
             budgeted: the audio pack stays under 2 MB, all packs together under 4 MB, checked by \
             the same test. The SVG files under `stickers/svg/` are the vector masters of the \
             shipped PNGs; the image path loads the PNG today.\n",
        );
        Ok(out)
    }
}

/// A pack's provenance, filled from the generator constants.
pub fn provenance() -> Provenance {
    Provenance {
        source: SOURCE.to_owned(),
        version: VERSION,
        license: LICENSE.to_owned(),
        date: DATE.to_owned(),
        deterministic: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest::new(vec![Pack {
            id: "luts".to_owned(),
            name: "Colour looks".to_owned(),
            kind: "lut".to_owned(),
            assets: vec![AssetEntry {
                key: "luts/warm-gold".to_owned(),
                name: "Warm gold".to_owned(),
                file: "luts/warm-gold.cube".to_owned(),
            }],
            provenance: provenance(),
        }])
    }

    #[test]
    fn the_manifest_serializes_stably() {
        let one = sample().json().unwrap();
        let two = sample().json().unwrap();
        assert_eq!(one, two);
        assert!(one.contains("\"deterministic\": true"));
        assert!(one.contains("\"key\": \"luts/warm-gold\""));
    }

    #[test]
    fn the_manifest_round_trips() {
        let text = sample().json().unwrap();
        let back: Manifest = serde_json::from_str(&text).unwrap();
        assert_eq!(back.packs.len(), 1);
        assert_eq!(back.packs[0].assets[0].key, "luts/warm-gold");
    }

    #[test]
    fn the_provenance_record_names_every_pack() {
        let record = sample().provenance_md().unwrap();
        assert!(record.contains("Colour looks"));
        assert!(record.contains(SOURCE));
        assert!(record.contains(DATE));
    }
}
