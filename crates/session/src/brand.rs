//! Brand kits: those that come with reframe, the user's own as files in the config directory, and a
//! palette suggested from a picture. A kit file may come from anyone, so [`Brand::parse`] reads it.

use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::brand::{Brand, MAX_KIT_BYTES, Palette, READABLE, VISIBLE, kit, kit_ids};
use reframe_core::{AssetKind, Id, Operation, Rgba, Ticks};
use reframe_frame::Frame;
use reframe_media::ImageSource;
use serde_json::{Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

const FOLDER: &str = "brand-kits";
const DEFAULT: &str = "default-kit";
const MAX_OWN: usize = 100;
const OWN: &str = "own:";

/// The file name of a kit: what is left of its name when only letters and digits stay.
fn file_stem(name: &str) -> String {
    let safe = |c: char| if c.is_alphanumeric() { c } else { '-' };
    let text: String = name.trim().to_lowercase().chars().map(safe).collect();
    let words: Vec<&str> = text.split('-').filter(|word| !word.is_empty()).collect();
    let stem: String = words.join("-").chars().take(60).collect();
    if stem.is_empty() { "kit".into() } else { stem }
}

fn read(path: &Path) -> Result<Brand> {
    let shown = || path.display().to_string();
    let meta = fs::metadata(path).map_err(|e| AppError::io(shown(), e))?;
    if !meta.is_file() || meta.len() > MAX_KIT_BYTES as u64 {
        return Err(AppError::invalid(format!("{} is not a brand kit", shown())));
    }
    let data = fs::read(path).map_err(|e| AppError::io(shown(), e))?;
    Brand::parse(&data).map_err(|e| AppError::invalid(format!("{}: {e}", shown())))
}

fn write(path: &Path, text: &str) -> Result<()> {
    let part = path.with_extension("part");
    fs::write(&part, text).map_err(|e| AppError::io(part.display().to_string(), e))?;
    fs::rename(&part, path).map_err(|e| AppError::io(path.display().to_string(), e))
}

/// A kit as a file. Logos stay behind: they are pictures of one project.
fn to_text(brand: &Brand) -> Result<String> {
    let brand = Brand {
        logos: Vec::new(),
        ..brand.clone()
    };
    serde_json::to_string_pretty(&brand).map_err(|e| AppError::invalid(e.to_string()))
}

fn listed(id: &str, brand: &Brand, own: bool) -> Value {
    json!({ "id": id, "name": brand.name, "own": own, "brand": brand })
}

/// Moves a colour towards black or white until it can be read on both others.
fn readable(color: Rgba, on: [Rgba; 2], least: f64) -> Rgba {
    let enough = |color: Rgba| on.iter().all(|on| color.contrast(*on) >= least);
    let ends = [Rgba::BLACK, Rgba::WHITE];
    let steps = (0..=20).map(|step| f64::from(step) / 20.0);
    let mut tries = steps.flat_map(|part| ends.map(|end| color.blend(end, part)));
    tries.find(|color| enough(*color)).unwrap_or(color)
}

/// Colours for a kit from a picture: its most common colour behind, its strongest one as accent,
/// and text that can be read on them. `None` when nothing of the picture can be seen.
pub fn palette_of(picture: &Frame) -> Option<Palette> {
    const LEVELS: usize = 8;
    #[derive(Clone, Copy, Default)]
    struct Bin {
        count: u64,
        sum: [u64; 3],
    }
    let mut bins = vec![Bin::default(); LEVELS * LEVELS * LEVELS];
    let step = (picture.width().max(picture.height()) / 256).max(1) as usize;
    let mut seen = 0_u64;
    for y in (0..picture.height()).step_by(step) {
        for x in (0..picture.width()).step_by(step) {
            // Clear parts of a logo are not one of its colours.
            let Some([r, g, b, _]) = picture.pixel(x, y).filter(|pixel| pixel[3] >= 128) else {
                continue;
            };
            let at = [r, g, b].map(|v| usize::from(v) * LEVELS / 256);
            let bin = &mut bins[(at[0] * LEVELS + at[1]) * LEVELS + at[2]];
            bin.count += 1;
            for (sum, v) in bin.sum.iter_mut().zip([r, g, b]) {
                *sum += u64::from(v);
            }
            seen += 1;
        }
    }
    let mut colors: Vec<(u64, Rgba)> = bins
        .iter()
        .filter(|bin| bin.count > 0)
        .map(|bin| {
            let [r, g, b] = bin.sum.map(|sum| (sum / bin.count) as u8);
            (bin.count, Rgba::new(r, g, b, 255))
        })
        .collect();
    colors.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    let background = colors.first()?.1;
    let strength = |color: Rgba| {
        let parts = [color.r, color.g, color.b];
        let (most, least) = (parts.iter().max(), parts.iter().min());
        f64::from(most.unwrap_or(&0) - least.unwrap_or(&0)) / 255.0
    };
    // A speck is not a colour of the picture, however strong it is.
    let common = colors.iter().filter(|(count, _)| count * 200 >= seen);
    let score = |(count, color): &(u64, Rgba)| {
        strength(*color)
            * (*count as f64 / seen as f64).powf(0.25)
            * color.contrast(background).ln()
    };
    let accent = common
        .max_by(|a, b| score(a).total_cmp(&score(b)))
        .map_or(background, |(_, color)| *color);
    let dark = background.contrast(Rgba::WHITE) > background.contrast(Rgba::BLACK);
    let (ink, paper) = match dark {
        true => (Rgba::WHITE, Rgba::BLACK),
        false => (Rgba::BLACK, Rgba::WHITE),
    };
    // Away from the ink, so that text stays as readable on cards.
    let surface = background.blend(paper, 0.25);
    let on = [background, surface];
    Some(Palette {
        background,
        surface,
        text: readable(ink.blend(accent, 0.08), on, READABLE),
        muted: readable(ink.blend(background, 0.35), on, READABLE),
        accent: readable(accent, on, VISIBLE),
    })
}

impl EditorState {
    fn kit_folder(&self) -> Option<PathBuf> {
        Some(self.config_dir.as_ref()?.join(FOLDER))
    }

    fn own_kits(&self) -> Vec<(String, Brand)> {
        let Some(entries) = self.kit_folder().and_then(|dir| fs::read_dir(dir).ok()) else {
            return Vec::new();
        };
        let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
        let paths = paths.filter(|path| path.extension().is_some_and(|e| e == "json"));
        let mut kits: Vec<(String, Brand)> = paths
            .take(MAX_OWN)
            .filter_map(|path| {
                let id = format!("{OWN}{}", path.file_stem()?.to_str()?);
                Some((id, read(&path).ok()?))
            })
            .collect();
        kits.sort_by(|a, b| (&a.1.name, &a.0).cmp(&(&b.1.name, &b.0)));
        kits
    }

    /// The file of one of the user's kits. Only names from the list lead to a file.
    fn own_kit(&self, id: &str) -> Result<PathBuf> {
        let missing = || AppError::missing("there is no such brand kit");
        let stem = id.strip_prefix(OWN).ok_or_else(missing)?;
        if stem != file_stem(stem) {
            return Err(missing());
        }
        let path = self.kit_folder().ok_or_else(missing)?;
        let path = path.join(format!("{stem}.json"));
        path.is_file().then_some(path).ok_or_else(missing)
    }

    fn find_kit(&self, id: &str) -> Result<Brand> {
        match kit(id) {
            Some(brand) => Ok(brand),
            None => read(&self.own_kit(id)?),
        }
    }

    /// Every kit to choose from, and which one new projects get.
    pub fn kits(&self) -> Value {
        let included = kit_ids().filter_map(|id| Some(listed(id, &kit(id)?, false)));
        let own = self.own_kits();
        let own = own.iter().map(|(id, brand)| listed(id, brand, true));
        let all: Vec<Value> = included.chain(own).collect();
        json!({ "kits": all, "default": self.default_kit() })
    }

    /// Gives the project a kit, or takes it away. Everything with a role follows, in one step.
    pub fn set_brand(&mut self, brand: Option<Brand>) -> Result<Outcome> {
        if self.project().brand.as_deref() == brand.as_ref() {
            return Ok(Outcome::none());
        }
        let brand = brand.map(Box::new);
        let applied = self.apply_keyed(Operation::SetBrand { brand }, "brand")?;
        Ok(Outcome::created(&applied.created))
    }

    /// Takes a kit from the list. The logos of the project stay.
    pub fn use_kit(&mut self, id: &str) -> Result<Outcome> {
        let mut brand = self.find_kit(id)?;
        if let Some(now) = &self.project().brand {
            brand.logos.clone_from(&now.logos);
        }
        self.set_brand(Some(brand))
    }

    /// Keeps the kit of the project for others. One with the same name is replaced.
    pub fn save_kit(&self) -> Result<Outcome> {
        let brand = self.project().brand.as_ref();
        let brand = brand.ok_or_else(|| AppError::state("the project has no brand kit"))?;
        let folder = self.kit_folder();
        let folder = folder.ok_or_else(|| AppError::state("there is no place for settings"))?;
        fs::create_dir_all(&folder).map_err(|e| AppError::io(folder.display().to_string(), e))?;
        let stem = file_stem(&brand.name);
        write(&folder.join(format!("{stem}.json")), &to_text(brand)?)?;
        Ok(Outcome::data(json!({ "id": format!("{OWN}{stem}") })))
    }

    pub fn delete_kit(&self, id: &str) -> Result<Outcome> {
        let path = self.own_kit(id)?;
        fs::remove_file(&path).map_err(|e| AppError::io(path.display().to_string(), e))?;
        Ok(Outcome::none())
    }

    /// Writes the kit of the project to a file to share.
    pub fn export_kit(&self, path: &Path) -> Result<Outcome> {
        let brand = self.project().brand.as_ref();
        let brand = brand.ok_or_else(|| AppError::state("the project has no brand kit"))?;
        write(path, &to_text(brand)?)?;
        Ok(Outcome::none())
    }

    /// Reads a kit file, from anyone, and gives it to the project.
    pub fn import_kit(&mut self, path: &Path) -> Result<Outcome> {
        let mut brand = read(path)?;
        if let Some(now) = &self.project().brand {
            brand.logos.clone_from(&now.logos);
        }
        self.set_brand(Some(brand))
    }

    fn default_kit(&self) -> Option<String> {
        let path = self.config_dir.as_ref()?.join(DEFAULT);
        let id = fs::read_to_string(path).ok()?.trim().to_owned();
        self.find_kit(&id).is_ok().then_some(id)
    }

    /// Chooses the kit that new projects begin with, or none.
    pub fn set_default_kit(&self, id: Option<&str>) -> Result<Outcome> {
        let folder = self.config_dir.as_ref();
        let folder = folder.ok_or_else(|| AppError::state("there is no place for settings"))?;
        if let Some(id) = id {
            self.find_kit(id)?;
        }
        fs::create_dir_all(folder).map_err(|e| AppError::io(folder.display().to_string(), e))?;
        write(&folder.join(DEFAULT), id.unwrap_or_default())?;
        Ok(Outcome::none())
    }

    /// The kit a new project begins with.
    pub(crate) fn first_brand(&self) -> Option<Box<Brand>> {
        let id = self.default_kit()?;
        self.find_kit(&id).ok().map(Box::new)
    }

    /// Suggests colours from a picture of the project. Nothing changes and nothing leaves the
    /// device.
    pub fn suggest_palette(&self, asset: Id) -> Result<Outcome> {
        let picture = self.asset_info(asset);
        if picture.is_none_or(|info| info.kind != AssetKind::Image || info.missing) {
            return Err(AppError::missing("that is not a picture of this project"));
        }
        let image = ImageSource::open(self.media_path(asset)?)?;
        let palette = palette_of(image.frame_at(Ticks::ZERO));
        let palette = palette.ok_or_else(|| AppError::state("the picture is empty"))?;
        Ok(Outcome::data(json!({ "colors": palette })))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn picture(parts: &[([u8; 4], u32)]) -> Frame {
        let width = parts.iter().map(|(_, columns)| columns).sum();
        let mut frame = Frame::filled(width, 10, [0; 4]).unwrap();
        let mut from = 0;
        for (color, columns) in parts {
            for x in from..from + columns {
                for y in 0..10 {
                    assert!(frame.set_pixel(x, y, *color));
                }
            }
            from += columns;
        }
        frame
    }

    #[test]
    fn a_palette_from_any_picture_can_be_read() {
        let orange = [240, 90, 20, 255];
        let logo = palette_of(&picture(&[([250, 250, 250, 255], 80), (orange, 20)])).unwrap();
        assert_eq!(logo.background, Rgba::new(250, 250, 250, 255));
        assert!(
            logo.accent.r > 180 && logo.accent.b < 80,
            "{:?}",
            logo.accent
        );
        for parts in [
            vec![([128, 128, 128, 255], 100)],
            vec![([0, 0, 0, 255], 60), ([20, 20, 60, 255], 40)],
            vec![([255, 255, 0, 255], 50), ([255, 230, 0, 255], 50)],
            vec![([0, 0, 0, 0], 90), ([200, 0, 90, 255], 10)],
            vec![([90, 120, 100, 255], 50), ([130, 110, 120, 255], 50)],
        ] {
            let colors = palette_of(&picture(&parts)).unwrap();
            let brand = Brand {
                colors,
                ..kit("studio").unwrap()
            };
            assert_eq!(brand.hard_to_read(), [], "{parts:?}");
            brand.validate().unwrap();
        }
        assert!(palette_of(&picture(&[([9, 9, 9, 0], 10)])).is_none());
    }

    #[test]
    fn names_of_files_cannot_leave_the_folder() {
        for (name, stem) in [
            ("My Brand!", "my-brand"),
            ("../../etc/passwd", "etc-passwd"),
            ("...", "kit"),
            ("Café 2", "café-2"),
        ] {
            assert_eq!(file_stem(name), stem);
        }
    }
}
