//! Bringing an SVG or Lottie file onto the timeline as a graphic that can be edited.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use reframe_core::graphic::{Graphic, Source};
use reframe_core::property::PropertyPath;
use reframe_core::{ClipKind, Id, Operation, Ticks};
use reframe_vector::{Imported, MAX_BYTES, lottie, svg};
use serde_json::json;

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::media::STILL_DURATION;
use crate::state::EditorState;

/// Keyframes set in one operation.
const KEYS_AT_ONCE: usize = 500;

pub const ENDINGS: [&str; 3] = ["svg", "lottie", "json"];

/// Whether a file is one for [`EditorState::import_vector`], going by its name.
pub fn is_vector(path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| {
        let mut known = ENDINGS.iter();
        known.any(|known| ending.eq_ignore_ascii_case(known))
    })
}

pub(crate) fn read(path: &Path) -> Result<Imported> {
    let file = std::fs::File::open(path);
    let file = file.map_err(|error| AppError::io("opening the file", error))?;
    let mut bytes = Vec::new();
    let read = file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes);
    read.map_err(|error| AppError::io("reading the file", error))?;
    let ending = path.extension().and_then(|ending| ending.to_str());
    let moves = ending.is_some_and(|ending| !ending.to_ascii_lowercase().starts_with("svg"));
    let imported = match moves {
        true => lottie::read(&bytes),
        false => svg::read(&bytes),
    };
    imported.map_err(|error| AppError::invalid(error.to_string()))
}

/// Gives the pictures of an imported graphic their places in the project.
pub(crate) fn take_pictures(graphic: &mut Graphic, assets: &[Id]) {
    graphic.visit_images(&mut |asset| {
        let place = usize::try_from(asset.0).unwrap_or(usize::MAX);
        if let Some(real) = place.checked_sub(1).and_then(|place| assets.get(place)) {
            *asset = *real;
        }
    });
}

/// The ids of all nodes, in the order in which they are visited.
fn ids(graphic: &Graphic) -> Vec<Id> {
    let mut ids = Vec::new();
    graphic.visit(&mut |node| ids.push(node.id));
    ids
}

impl EditorState {
    /// Puts the file on the timeline at `start` (the playhead), as one undo step. Pictures in it
    /// become media of the project. `data.notes` says what is not as in the file.
    ///
    /// # Errors
    /// When the file is refused; nothing has changed then.
    pub fn import_vector(
        &mut self,
        path: &Path,
        credit: &str,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let imported = read(path)?;
        if !imported.pictures.is_empty() && self.folder().is_none() {
            return Err(AppError::state(
                "save the project to a folder before importing media",
            ));
        }
        let name = path.file_name().map(|name| name.to_string_lossy());
        let source = Source {
            file: name.unwrap_or_default().chars().take(200).collect(),
            credit: credit.trim().to_owned(),
        };
        let grouped = self.gesture_active();
        if !grouped {
            self.begin_gesture();
        }
        let revision = self.revision();
        let placed = self.place_vector(imported, source, start);
        if !grouped {
            self.end_gesture();
        }
        // A part of a graphic is of no use to anybody.
        if placed.is_err() && !grouped && self.revision() != revision {
            self.undo()?;
        }
        placed
    }

    /// Puts the text of an SVG file into the open graphic, in its middle and not larger than it; without one
    /// onto the timeline. The same checks apply as to a file.
    pub fn paste_svg(&mut self, text: &str) -> Result<Outcome> {
        if text.len() > MAX_BYTES {
            return Err(AppError::invalid("this is too large"));
        }
        let imported = svg::read(text.as_bytes());
        let imported = imported.map_err(|error| AppError::invalid(error.to_string()))?;
        if !imported.pictures.is_empty() && self.folder().is_none() {
            let reason = "save the project to a folder before importing media";
            return Err(AppError::state(reason));
        }
        let grouped = self.gesture_active();
        if !grouped {
            self.begin_gesture();
        }
        let revision = self.revision();
        let done = match self.open_graphic_clip() {
            Some(_) => self.put_vector(imported),
            None => {
                let source = Source {
                    file: "SVG".to_owned(),
                    credit: String::new(),
                };
                self.place_vector(imported, source, None)
            }
        };
        if !grouped {
            self.end_gesture();
        }
        if done.is_err() && !grouped && self.revision() != revision {
            self.undo()?;
        }
        done
    }

    fn put_vector(&mut self, imported: Imported) -> Result<Outcome> {
        let assets = self.keep_pictures(&imported.pictures)?;
        let mut graphic = imported.graphic;
        take_pictures(&mut graphic, &assets);
        self.put_drawing(graphic)?;
        Ok(Outcome::data(json!({ "notes": imported.notes })))
    }

    fn keep_pictures(&mut self, pictures: &[Vec<u8>]) -> Result<Vec<Id>> {
        let mut assets = Vec::with_capacity(pictures.len());
        for picture in pictures {
            let kept = keep(picture).map_err(|error| AppError::io("keeping a picture", error))?;
            let report = self.import_media(&[PathBuf::from(&*kept)])?;
            let asset = report.imported.first().copied();
            assets.push(asset.ok_or_else(|| AppError::invalid("a picture in it is damaged"))?);
        }
        Ok(assets)
    }

    fn place_vector(
        &mut self,
        imported: Imported,
        source: Source,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let Imported {
            mut graphic,
            keyframes,
            duration,
            pictures,
            notes,
        } = imported;
        let assets = self.keep_pictures(&pictures)?;
        take_pictures(&mut graphic, &assets);
        graphic.source = Some(source);
        let before = ids(&graphic);
        let start = start.unwrap_or(self.playhead());
        let duration = duration.unwrap_or(STILL_DURATION);
        let (track, mut ops) = self.overlay_for(start, duration, None);
        ops.push(Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(graphic)),
            start,
            duration,
            trim_in: Ticks::ZERO,
        });
        let made = self.batch(ops)?;
        let timeline = &self.project().timeline;
        let mut clips = made.created.iter().filter_map(|id| timeline.clip(Id(*id)));
        let clip = clips.find(|clip| matches!(clip.kind, ClipKind::Graphic(_)));
        let clip = clip.ok_or_else(|| AppError::state("the graphic is not there"))?;
        let ClipKind::Graphic(placed) = &clip.kind else {
            return Err(AppError::state("the graphic is not there"));
        };
        // The project gave out new ids, in the same order.
        let clip = clip.id;
        let real: std::collections::HashMap<Id, Id> = before.into_iter().zip(ids(placed)).collect();
        let keys = keyframes.iter().flat_map(|(node, property, track)| {
            let node = real.get(node).copied();
            track.keys().iter().filter_map(move |key| {
                Some(Operation::SetKeyframe {
                    clip,
                    path: PropertyPath::Node {
                        node: node?,
                        property: *property,
                    },
                    time: key.time,
                    value: key.value,
                    interpolation: key.interpolation,
                })
            })
        });
        let keys: Vec<Operation> = keys.collect();
        for some in keys.chunks(KEYS_AT_ONCE) {
            self.batch(some.to_vec())?;
        }
        let mut made = self.selecting(Outcome::created(&[clip]));
        made.data = json!({ "notes": notes });
        Ok(made)
    }
}

impl EditorState {
    /// Writes a graphic clip to `path` as SVG, as it is at rest. `data.notes` says what is missing.
    pub fn save_vector(&self, clip: Id, path: &Path) -> Result<Outcome> {
        if self.folder().is_some_and(|folder| path.starts_with(folder)) {
            return Err(AppError::invalid(
                "choose a place outside of the project folder",
            ));
        }
        let (text, notes) = self.graphic_as_svg(clip)?;
        std::fs::write(path, text).map_err(|error| AppError::io("writing the file", error))?;
        Ok(Outcome::data(json!({ "notes": notes })))
    }
}

pub(crate) fn keep(picture: &[u8]) -> std::io::Result<tempfile::TempPath> {
    let ending = match picture {
        _ if picture.starts_with(&[0xff, 0xd8]) => ".jpg",
        _ if picture.starts_with(b"RIFF") => ".webp",
        _ => ".png",
    };
    let mut file = tempfile::Builder::new()
        .prefix("graphic-")
        .suffix(ending)
        .tempfile()?;
    file.write_all(picture)?;
    Ok(file.into_temp_path())
}
