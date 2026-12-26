//! Stills as files. All of them are made in a folder beside the target and checked; only when nothing
//! is wrong do they go where they belong.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::graphic::NodeKind;
use reframe_core::still::Still;
use reframe_core::still::purpose::{Format, Made};
use reframe_core::{Id, Project, Ticks};
use reframe_frame::Frame;
use reframe_media::{CameraData, CancelToken, camera_data, encode_picture_with, kept_camera_data};
use reframe_render::{RenderOptions, Renderer, node_places};

use crate::check::still_flaws;
use crate::error::{AppError, Result};
use crate::files::file_stem;

/// What a JPEG is tried with until it is small enough.
const QUALITIES: [u8; 6] = [92, 85, 78, 70, 62, 54];
/// Letters may touch the edge of their shape.
const SPARE: f64 = 2.0;
/// More problems than this are counted and not named.
const NAMED: usize = 12;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StillExport {
    /// All of them when empty.
    pub stills: Vec<Id>,
    pub folder: PathBuf,
    /// Without one, what the purpose takes; PNG when there is none.
    pub format: Option<Format>,
    /// Write also when words are cut off or lie on one another. Rules hold in any case.
    pub anyway: bool,
    /// Put new files in the place of old ones with the same names.
    pub replace: bool,
    /// What the camera wrote into a photo, for a still with just one.
    pub camera: CameraData,
}

/// One picture of a still in one language.
struct Page<'a> {
    still: &'a Still,
    /// `None` for the words it was made with.
    language: Option<&'a str>,
    /// Where it goes, without the number of the slice and the extension.
    stem: PathBuf,
}

pub struct Job {
    project: Project,
    root: PathBuf,
    wanted: StillExport,
}

/// The name of a file as messages say it: with `/` on every system.
fn said(file: &Path) -> String {
    let parts = file.iter().map(|part| part.to_string_lossy());
    parts.collect::<Vec<_>>().join("/")
}

/// Every still in every language: `set/de/01-name`.
fn pages<'a>(stills: &[&'a Still]) -> Vec<Page<'a>> {
    let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut taken: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for still in stills {
        let mut file = file_stem(&still.name, "picture");
        if !still.set.is_empty() {
            let number = numbers.entry(still.set.as_str()).or_default();
            *number += 1;
            // Stores show them in the order of their names.
            file = format!("{number:02}-{file}");
        }
        let mut folder = PathBuf::new();
        if !still.set.is_empty() {
            folder.push(file_stem(&still.set, "set"));
        }
        let others = still
            .languages
            .iter()
            .map(|own| Some(own.language.as_str()));
        for language in [None].into_iter().chain(others) {
            let mut stem = folder.clone();
            stem.extend(language);
            stem.push(&file);
            let again = taken.entry(stem.clone()).or_default();
            *again += 1;
            if *again > 1 {
                stem.set_file_name(format!("{file}-{again}"));
            }
            out.push(Page {
                still,
                language,
                stem,
            });
        }
    }
    out
}

fn is_see_through(frame: &Frame) -> bool {
    frame.data().as_chunks::<4>().0.iter().any(|p| p[3] < 255)
}

/// The part of a picture between two columns.
fn slice(picture: &Frame, index: u32, slices: u32) -> Result<Frame> {
    let width = picture.width() / slices;
    let from = (index * width) as usize * 4;
    let rows = picture.data().chunks_exact(picture.row_len());
    let data = rows.flat_map(|row| &row[from..from + width as usize * 4]);
    Frame::from_rgba(width, picture.height(), data.copied().collect())
        .map_err(|error| AppError::state(error.to_string()))
}

/// Texts that stood inside of a shape, such as a button, and grow out of it in this language.
fn out_of_shape(still: &Still, project: &Project, language: &str) -> Vec<String> {
    let canvas = [f64::from(still.width), f64::from(still.height)];
    let places = |language: Option<&str>| {
        let shown = still.as_project(project, language);
        let clip = shown.timeline.main.clips.first();
        clip.map(|clip| node_places(canvas, clip, Ticks::ZERO))
            .unwrap_or_default()
    };
    let (before, after) = (places(None), places(Some(language)));
    let mut kinds = BTreeMap::new();
    if let Some(graphic) = still.graphic() {
        graphic.visit(&mut |node| {
            let text = match &node.kind {
                NodeKind::Text { content, .. } => Some(content.text.clone()),
                NodeKind::Rectangle { .. } | NodeKind::Ellipse {} | NodeKind::Path { .. } => None,
                _ => return,
            };
            kinds.insert(node.id, text);
        });
    }
    let inside = |inner: [f64; 4], outer: [f64; 4]| {
        inner[0] >= outer[0] - SPARE
            && inner[1] >= outer[1] - SPARE
            && inner[2] <= outer[2] + SPARE
            && inner[3] <= outer[3] + SPARE
    };
    let size = |a: [f64; 4]| (a[2] - a[0]) * (a[3] - a[1]);
    let mut told = Vec::new();
    for text in &before {
        let Some(Some(words)) = kinds.get(&text.node) else {
            continue;
        };
        let shapes = before
            .iter()
            .filter(|place| kinds.get(&place.node) == Some(&None) && inside(text.area, place.area));
        let Some(shape) = shapes.min_by(|a, b| size(a.area).total_cmp(&size(b.area))) else {
            continue;
        };
        let now = |id: Id| after.iter().find(|place| place.node == id);
        if let (Some(text), Some(shape)) = (now(text.node), now(shape.node))
            && !inside(text.area, shape.area)
        {
            told.push(format!("{words:?} grows out of the shape it stands in"));
        }
    }
    told
}

impl Job {
    pub fn new(project: &Project, root: PathBuf, wanted: StillExport) -> Result<Job> {
        if let Some(lost) = wanted
            .stills
            .iter()
            .find(|id| project.still(**id).is_none())
        {
            return Err(AppError::missing(format!("still {lost} does not exist")));
        }
        if project.stills.is_empty() {
            return Err(AppError::state("the project has no stills"));
        }
        if !wanted.folder.is_absolute() {
            return Err(AppError::invalid("choose a folder"));
        }
        Ok(Job {
            project: project.clone(),
            root,
            wanted,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.wanted.folder
    }

    /// Makes, checks and moves the files; returns the folder. `progress` gets how many are done and
    /// how many there are.
    pub fn run(&self, cancel: &CancelToken, progress: &mut dyn FnMut(u64, u64)) -> Result<String> {
        let folder = &self.wanted.folder;
        let new = !folder.exists();
        let making = folder.with_extension("making");
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error| AppError::io(path, error)
        };
        let _ = fs::remove_dir_all(&making);
        fs::create_dir_all(&making).map_err(failed(&making))?;
        let made = self.make(&making, cancel, progress).and_then(|files| {
            if !self.wanted.replace {
                let old = files.iter().filter(|file| folder.join(file).exists());
                let old: Vec<String> = old.map(|file| said(file)).collect();
                if !old.is_empty() {
                    return Err(AppError::invalid(format!(
                        "these files are there already: {}",
                        old.join(", ")
                    )));
                }
            }
            for file in &files {
                let to = folder.join(file);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(failed(parent))?;
                }
                fs::rename(making.join(file), &to).map_err(failed(&to))?;
            }
            Ok(())
        });
        let _ = fs::remove_dir_all(&making);
        if made.is_err() && new {
            // Only when it is empty.
            let _ = fs::remove_dir(folder);
        }
        made.map(|()| folder.display().to_string())
    }

    /// The files in `making`, by their names in it, or everything that is wrong with them.
    fn make(
        &self,
        making: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Vec<PathBuf>> {
        let wanted = &self.wanted.stills;
        let stills = self.project.stills.iter();
        let stills: Vec<&Still> = stills
            .filter(|still| wanted.is_empty() || wanted.contains(&still.id))
            .collect();
        let renderer = Renderer::new(&self.root, RenderOptions::default())?;
        let pages = pages(&stills);
        let mut problems: Vec<String> = Vec::new();
        let mut files = Vec::new();
        // The files of each set in each language, by what they are for.
        let mut counts: BTreeMap<(&str, Option<&str>, &str), usize> = BTreeMap::new();
        for (done, page) in pages.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(AppError::Media(reframe_media::MediaError::Cancelled));
            }
            let still = page.still;
            let shown = still.as_project(&self.project, page.language);
            let called = said(&page.stem);
            if !self.wanted.anyway {
                let mut flaws = still_flaws(&shown, &self.root, cancel)?;
                if let Some(language) = page.language {
                    flaws.extend(out_of_shape(still, &self.project, language));
                }
                problems.extend(flaws.into_iter().map(|flaw| format!("{called}: {flaw}")));
            }
            let picture = renderer.render_frame(&shown, Ticks::ZERO)?;
            let exif = self.camera_data(still);
            for index in 0..still.slices {
                let part = match still.slices {
                    1 => picture.clone(),
                    slices => slice(&picture, index, slices)?,
                };
                let mut name = page.stem.clone().into_os_string();
                if still.slices > 1 {
                    name.push(format!("-{}", index + 1));
                }
                let (made, bytes) = self.encode(still, &part, exif.as_deref())?;
                name.push(format!(".{}", made.format.extension()));
                let file = PathBuf::from(name);
                if let Some(purpose) = still.purpose() {
                    let of = (still.set.as_str(), page.language, purpose.id);
                    // Stills without a set are for themselves.
                    if !still.set.is_empty() {
                        *counts.entry(of).or_default() += 1;
                    }
                    if let Some(rule) = purpose.refuses(&made) {
                        problems.push(format!("{}: {rule}", said(&file)));
                    }
                }
                let to = making.join(&file);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| AppError::io(parent.display().to_string(), e))?;
                }
                fs::write(&to, bytes).map_err(|e| AppError::io(to.display().to_string(), e))?;
                files.push(file);
            }
            progress(done as u64 + 1, pages.len() as u64);
        }
        // Choosing one of a set writes a part of it on purpose.
        for ((set, language, purpose), count) in counts.iter().filter(|_| wanted.is_empty()) {
            let purpose = reframe_core::still::purpose::find(purpose);
            if let Some(rule) = purpose.and_then(|purpose| purpose.refuses_count(*count)) {
                let language = language.map(|l| format!(" ({l})")).unwrap_or_default();
                problems.push(format!("{set}{language}: {rule}"));
            }
        }
        if problems.is_empty() {
            return Ok(files);
        }
        let more = problems.len().saturating_sub(NAMED);
        problems.truncate(NAMED);
        if more > 0 {
            problems.push(format!("and {more} more"));
        }
        Err(AppError::invalid(format!(
            "Nothing was written.\n{}",
            problems.join("\n")
        )))
    }

    /// What is wanted of the data of the only photo in a still.
    fn camera_data(&self, still: &Still) -> Option<Vec<u8>> {
        if self.wanted.camera == CameraData::None {
            return None;
        }
        let assets = still.graphic()?.assets();
        let [asset] = assets.as_slice() else {
            return None;
        };
        let file = self.project.asset(*asset)?.path.as_str();
        kept_camera_data(&camera_data(&self.root.join(file))?, self.wanted.camera)
    }

    /// In the format that was asked for, or in the first one of the purpose that is small enough.
    fn encode(
        &self,
        still: &Still,
        picture: &Frame,
        exif: Option<&[u8]>,
    ) -> Result<(Made, Vec<u8>)> {
        let purpose = still.purpose();
        let see_through = is_see_through(picture);
        let formats: Vec<Format> = match (self.wanted.format, purpose) {
            (Some(format), _) => vec![format],
            (None, Some(purpose)) => purpose.formats.to_vec(),
            (None, None) => vec![Format::Png],
        };
        let most = purpose.map_or(u64::MAX, |purpose| purpose.bytes);
        let mut last = None;
        for format in formats {
            let qualities: &[u8] = match format {
                Format::Jpeg => &QUALITIES,
                Format::Png | Format::Webp => &[100],
            };
            for quality in qualities {
                let format_there = media_format(format);
                let bytes = encode_picture_with(picture, format_there, *quality, exif)?;
                let made = Made {
                    name: still.name.clone(),
                    width: picture.width(),
                    height: picture.height(),
                    bytes: bytes.len() as u64,
                    format,
                    see_through: see_through && format != Format::Jpeg,
                };
                let fits = made.bytes <= most;
                last = Some((made, bytes));
                if fits {
                    return last.ok_or_else(|| AppError::state("no picture was made"));
                }
            }
        }
        last.ok_or_else(|| AppError::state("no picture was made"))
    }
}

fn media_format(format: Format) -> reframe_media::PictureFormat {
    match format {
        Format::Png => reframe_media::PictureFormat::Png,
        Format::Jpeg => reframe_media::PictureFormat::Jpeg,
        Format::Webp => reframe_media::PictureFormat::Webp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::graphic::Graphic;
    use reframe_core::still::Translation;

    #[test]
    fn files_are_named_by_set_language_and_order() {
        let still = |name: &str, set: &str, languages: &[&str]| {
            let mut still = Still::new(name, 100, 100, Graphic::new(100.0, 100.0));
            still.set = set.to_owned();
            let languages = languages.iter().map(|language| Translation {
                language: (*language).to_owned(),
                words: Vec::new(),
            });
            still.languages = languages.collect();
            still
        };
        let stills = [
            still("Cover", "", &[]),
            still("Cover!", "", &[]),
            still("First: über", "App Store", &["de"]),
            still("../..", "App Store", &[]),
        ];
        let pages = pages(&stills.iter().collect::<Vec<_>>());
        let named: Vec<String> = pages.iter().map(|page| said(&page.stem)).collect();
        assert_eq!(
            named,
            [
                "cover",
                "cover-2",
                "app-store/01-first-über",
                "app-store/de/01-first-über",
                "app-store/02-picture",
            ]
        );
    }

    #[test]
    fn slices_line_up_to_the_pixel() {
        let mut wide = Frame::filled(90, 4, [0, 0, 0, 255]).unwrap();
        for (x, y) in (0..4).flat_map(|y| (0..90).map(move |x| (x, y))) {
            wide.set_pixel(x, y, [x as u8, y as u8, 7, 255]);
        }
        let parts: Vec<Frame> = (0..3).map(|n| slice(&wide, n, 3).unwrap()).collect();
        for (x, y) in (0..4).flat_map(|y| (0..90).map(move |x| (x, y))) {
            assert_eq!(parts[(x / 30) as usize].pixel(x % 30, y), wide.pixel(x, y));
        }
    }
}
