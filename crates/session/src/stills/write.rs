//! Stills as files. All of them are made in a folder beside the target and checked; only when nothing
//! is wrong do they go where they belong.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reframe_core::canvas::Background;
use reframe_core::graphic::layout::Placed;
use reframe_core::graphic::{Fit, Node, NodeKind};
use reframe_core::still::purpose::{Format, Made};
use reframe_core::still::{Still, fits};
use reframe_core::{ClipKind, Id, Project, Rgba, Ticks};
use reframe_frame::Frame;
use reframe_media::{CameraData, CancelToken, camera_data, encode_picture_with, kept_camera_data};
use reframe_render::{
    CutoutResolver, RenderOptions, Renderer, Sheet, node_places, part_of, visible_part,
};
use reframe_vector::svg;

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
    pub format: Option<Output>,
    /// Only these layers of a single still, cut to their size and without its background.
    pub layers: Vec<Id>,
    /// How many times larger than it is.
    pub scale: Option<f64>,
    /// Write also when words are cut off or lie on one another. Rules hold in any case.
    pub anyway: bool,
    /// Put new files in the place of old ones with the same names.
    pub replace: bool,
    /// What the camera wrote into a photo, for a still with just one.
    pub camera: CameraData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Pixels(Format),
    Svg,
    /// One file with a page for each still.
    Pdf,
}

impl Output {
    pub fn parse(name: &str) -> Option<Output> {
        let name = name.to_ascii_lowercase();
        let pixels = |format: &Format| format.name().eq_ignore_ascii_case(&name);
        match name.as_str() {
            "svg" => Some(Output::Svg),
            "pdf" => Some(Output::Pdf),
            _ => Format::ALL.into_iter().find(pixels).map(Output::Pixels),
        }
    }
}

/// Where the files went, and what in them is not as in the project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Written {
    pub place: String,
    pub notes: Vec<String>,
}

impl From<String> for Written {
    fn from(place: String) -> Written {
        Written {
            place,
            notes: Vec::new(),
        }
    }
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
    cutout: Option<Arc<dyn CutoutResolver>>,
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

/// A still as a project that shows only it. A graphic that keeps its own size lies in the middle of one that
/// is as large as the still, so that all of it can be enlarged.
fn shown(still: &Still, project: &Project, language: Option<&str>) -> Project {
    let mut shown = still.as_project(project, language);
    let group = shown.alloc_id();
    let (w, h) = (f64::from(still.width), f64::from(still.height));
    let clip = shown.timeline.main.clips.first_mut();
    if let Some(ClipKind::Graphic(graphic)) = clip.map(|clip| &mut clip.kind)
        && graphic.fit == Fit::Own
    {
        let own = [graphic.width, graphic.height];
        let nodes = std::mem::take(&mut graphic.nodes);
        let kind = NodeKind::Group {
            stack: None,
            clip: false,
            combine: None,
            children: nodes,
        };
        let (x, y) = ((w - own[0]) / 2.0, (h - own[1]) / 2.0);
        graphic.nodes.push(Node {
            id: group,
            ..Node::new(kind).at(x, y, own[0], own[1])
        });
        (graphic.width, graphic.height, graphic.fit) = (w, h, Fit::Canvas);
    }
    shown
}

fn said_once(notes: &mut Vec<String>, more: Vec<String>) {
    for note in more {
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
}

fn put(making: &Path, file: &Path, bytes: &[u8]) -> Result<()> {
    let to = making.join(file);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::io(parent.display().to_string(), e))?;
    }
    fs::write(&to, bytes).map_err(|e| AppError::io(to.display().to_string(), e))
}

/// The only graphic of a project as an SVG file, and what is not in it.
pub(crate) fn as_svg(
    shown: &Project,
    renderer: &Renderer,
    view: Option<[u32; 4]>,
    scale: f64,
) -> Result<(String, Vec<String>)> {
    let clip = shown.timeline.main.clips.first();
    let Some(ClipKind::Graphic(graphic)) = clip.map(|clip| &clip.kind) else {
        return Err(AppError::state("there is no graphic"));
    };
    let background = match shown.canvas.background {
        Background::Solid(ground) => ground,
        _ => Rgba::new(0, 0, 0, 0),
    };
    let mut failed = None;
    let written = renderer.parts(shown, |parts| {
        let mut pictures = |placed: &Placed<'_>, beside: &[Placed<'_>], only_shadow: bool| {
            let drawn = parts.picture(placed, beside, None, only_shadow);
            let file = drawn.map(|drawn| {
                let drawn = drawn?;
                let format = match is_see_through(&drawn.frame) {
                    true => reframe_media::PictureFormat::Png,
                    false => reframe_media::PictureFormat::Jpeg,
                };
                let file = reframe_media::encode_picture(&drawn.frame, format, QUALITIES[0]);
                Some(file.map(|file| svg::Picture {
                    area: drawn.area,
                    file,
                }))
            });
            match file {
                Ok(None) => None,
                Ok(Some(Ok(picture))) => Some(picture),
                Ok(Some(Err(error))) => {
                    failed = Some(AppError::from(error));
                    None
                }
                Err(error) => {
                    failed = Some(AppError::from(error));
                    None
                }
            }
        };
        Ok(svg::write_whole(
            graphic,
            svg::Whole {
                canvas: [
                    f64::from(shown.canvas.width),
                    f64::from(shown.canvas.height),
                ],
                view: view.map(|view| view.map(f64::from)),
                scale,
                background,
                letters: &reframe_render::text_shape,
                measure: &reframe_render::node_text_size,
                pictures: &mut pictures,
            },
        ))
    })?;
    match failed {
        Some(error) => Err(error),
        None => Ok(written),
    }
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
    /// Of a still that is in `project`, and layers that are in it. Without a folder it writes no files.
    pub fn new_for_clipboard(
        project: Project,
        root: PathBuf,
        wanted: StillExport,
        cutout: Option<Arc<dyn CutoutResolver>>,
    ) -> Job {
        Job {
            project,
            root,
            wanted,
            cutout,
        }
    }

    pub fn new(
        project: &Project,
        root: PathBuf,
        wanted: StillExport,
        cutout: Option<Arc<dyn CutoutResolver>>,
    ) -> Result<Job> {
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
        if !wanted.layers.is_empty() && wanted.stills.len() != 1 {
            return Err(AppError::invalid("choose the still that the layers are in"));
        }
        let known = |scale: f64| (0.01..=100.0).contains(&scale);
        if !wanted.scale.is_none_or(known) {
            return Err(AppError::invalid("it cannot be this small or large"));
        }
        if !wanted.folder.is_absolute() {
            return Err(AppError::invalid("choose a folder"));
        }
        Ok(Job {
            project: project.clone(),
            root,
            wanted,
            cutout,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.wanted.folder
    }

    /// Makes, checks and moves the files; returns the folder. `progress` gets how many are done and
    /// how many there are.
    pub fn run(&self, cancel: &CancelToken, progress: &mut dyn FnMut(u64, u64)) -> Result<Written> {
        let folder = &self.wanted.folder;
        let new = !folder.exists();
        let making = folder.with_extension("making");
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error| AppError::io(path, error)
        };
        let _ = fs::remove_dir_all(&making);
        fs::create_dir_all(&making).map_err(failed(&making))?;
        let mut notes = Vec::new();
        let made = self
            .make(&making, cancel, progress, &mut notes)
            .and_then(|files| {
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
        made.map(|()| Written {
            place: folder.display().to_string(),
            notes,
        })
    }

    /// The files in `making`, by their names in it, or everything that is wrong with them.
    fn make(
        &self,
        making: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u64, u64),
        notes: &mut Vec<String>,
    ) -> Result<Vec<PathBuf>> {
        let wanted = &self.wanted.stills;
        let stills = self.project.stills.iter();
        let stills: Vec<&Still> = stills
            .filter(|still| wanted.is_empty() || wanted.contains(&still.id))
            .collect();
        let renderer = self.renderer()?;
        let pages = pages(&stills);
        let mut problems: Vec<String> = Vec::new();
        let mut files = Vec::new();
        // The pages of each language, for a PDF.
        let mut sheets: BTreeMap<Option<&str>, Vec<Sheet>> = BTreeMap::new();
        // The files of each set in each language, by what they are for.
        let mut counts: BTreeMap<(&str, Option<&str>, &str), usize> = BTreeMap::new();
        for (done, page) in pages.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(AppError::Media(reframe_media::MediaError::Cancelled));
            }
            let still = page.still;
            let mut shown = shown(still, &self.project, page.language);
            let called = said(&page.stem);
            // A part is taken as it is.
            if !self.wanted.anyway && self.wanted.layers.is_empty() {
                let mut flaws = still_flaws(&shown, &self.root, cancel)?;
                if let Some(language) = page.language {
                    flaws.extend(out_of_shape(still, &self.project, language));
                }
                problems.extend(flaws.into_iter().map(|flaw| format!("{called}: {flaw}")));
            }
            let view = self.only_layers(&mut shown, &renderer)?;
            let mut write = |file: PathBuf, bytes: &[u8]| {
                put(making, &file, bytes)?;
                files.push(file);
                Ok::<_, AppError>(())
            };
            match self.wanted.format {
                Some(Output::Svg) => {
                    let (text, missing) = as_svg(&shown, &renderer, view, self.scale())?;
                    said_once(notes, missing);
                    let mut name = page.stem.clone().into_os_string();
                    name.push(".svg");
                    write(name.into(), text.as_bytes())?;
                    progress(done as u64 + 1, pages.len() as u64);
                    continue;
                }
                Some(Output::Pdf) => {
                    sheets.entry(page.language).or_default().push(Sheet {
                        project: shown,
                        view,
                        scale: self.scale(),
                    });
                    progress(done as u64 + 1, pages.len() as u64);
                    continue;
                }
                _ => {}
            }
            let picture = self.pixels(shown, &renderer, view)?;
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
                write(file, &bytes)?;
            }
            progress(done as u64 + 1, pages.len() as u64);
        }
        for (language, sheets) in sheets {
            let name = match stills.as_slice() {
                [still] => &still.name,
                _ => &self.project.name,
            };
            let (bytes, missing) = renderer.pdf(&sheets, name)?;
            said_once(notes, missing);
            let mut file: PathBuf = language.into_iter().collect();
            file.push(format!("{}.pdf", file_stem(name, "pictures")));
            put(making, &file, &bytes)?;
            files.push(file);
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

    fn renderer(&self) -> Result<Renderer> {
        Ok(match &self.cutout {
            Some(cutout) => Renderer::with_cutout_resolver(
                &self.root,
                RenderOptions::default(),
                Arc::clone(cutout),
            )?,
            None => Renderer::new(&self.root, RenderOptions::default())?,
        })
    }

    /// The only still that is wanted, as it is shown.
    fn single(&self, renderer: &Renderer) -> Result<(Project, Option<[u32; 4]>)> {
        let still = self.wanted.stills.first();
        let still = still.and_then(|id| self.project.still(*id));
        let still = still.ok_or_else(|| AppError::state("open a picture first"))?;
        let mut shown = shown(still, &self.project, None);
        let view = self.only_layers(&mut shown, renderer)?;
        Ok((shown, view))
    }

    pub fn text(&self) -> Result<(String, Vec<String>)> {
        let renderer = self.renderer()?;
        let (shown, view) = self.single(&renderer)?;
        as_svg(&shown, &renderer, view, self.scale())
    }

    /// A PNG in the folder for temporary files.
    pub fn picture(&self) -> Result<PathBuf> {
        let renderer = self.renderer()?;
        let (shown, view) = self.single(&renderer)?;
        let picture = self.pixels(shown, &renderer, view)?;
        let bytes = reframe_media::encode_png(&picture)?;
        let failed = |error| AppError::io("the picture for the clipboard", error);
        let mut file = tempfile::Builder::new()
            .prefix("reframe-copy-")
            .suffix(".png")
            .tempfile()
            .map_err(failed)?;
        std::io::Write::write_all(&mut file, &bytes).map_err(failed)?;
        let (_, path) = file.keep().map_err(|error| failed(error.error))?;
        Ok(path)
    }

    fn scale(&self) -> f64 {
        self.wanted.scale.unwrap_or(1.0)
    }

    /// Leaves only the wanted layers to be seen, and says where they are in pixels of the still. `None` when
    /// all of it is wanted.
    fn only_layers(&self, shown: &mut Project, renderer: &Renderer) -> Result<Option<[u32; 4]>> {
        if self.wanted.layers.is_empty() {
            return Ok(None);
        }
        shown.canvas.background = Background::Solid(Rgba::new(0, 0, 0, 0));
        for clip in &mut shown.timeline.main.clips {
            if let ClipKind::Graphic(graphic) = &mut clip.kind {
                graphic.show_only(&self.wanted.layers);
            }
        }
        let picture = renderer.render_frame(shown, Ticks::ZERO)?;
        visible_part(&picture)
            .map(Some)
            .ok_or_else(|| AppError::state("there is nothing to see in what is selected"))
    }

    /// As large as it is wanted, and only the part in `view`.
    fn pixels(
        &self,
        mut shown: Project,
        renderer: &Renderer,
        view: Option<[u32; 4]>,
    ) -> Result<Frame> {
        let scale = self.scale();
        if scale != 1.0 {
            let side = |side: u32| (f64::from(side) * scale).round().max(1.0) as u32;
            (shown.canvas.width, shown.canvas.height) =
                (side(shown.canvas.width), side(shown.canvas.height));
            let fits = fits(shown.canvas.width, shown.canvas.height, 1);
            fits.map_err(|_| AppError::invalid("it cannot be this small or large"))?;
        }
        let picture = renderer.render_frame(&shown, Ticks::ZERO)?;
        let Some([left, top, width, height]) = view else {
            return Ok(picture);
        };
        let at = |v: u32, most: u32| ((f64::from(v) * scale) as u32).min(most - 1);
        let (left, top) = (at(left, picture.width()), at(top, picture.height()));
        let side = |v: u32, room: u32| ((f64::from(v) * scale).ceil() as u32).clamp(1, room);
        let width = side(width, picture.width() - left);
        let height = side(height, picture.height() - top);
        Ok(part_of(&picture, [left, top, width, height])?)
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
            (Some(Output::Pixels(format)), _) => vec![format],
            (None, Some(purpose)) => purpose.formats.to_vec(),
            _ => vec![Format::Png],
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
