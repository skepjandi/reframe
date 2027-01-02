//! Thumbnails, covers and store screenshots of the project: making them, showing one in the player,
//! and what the interface knows of them.

mod moments;
mod write;

use std::path::PathBuf;

use reframe_core::brand::TypeRole;
use reframe_core::color::Role;
use reframe_core::graphic::control::{Control, ControlKind};
use reframe_core::graphic::{Fit, Graphic, Hold, Node, NodeKind, Paint, Pin};
use reframe_core::still::purpose::{self, Covered, Purpose};
use reframe_core::still::{Guides, Still, Translation, Words, nearest_size};
use reframe_core::text::{Align, Shadow, TextContent};
use reframe_core::{ClipKind, Id, Operation, Project, Rgba, Ticks};
use reframe_render::{RenderOptions, Renderer, Window};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::models::{FACE_MODEL, model_missing};
use crate::selection::SelectMode;
use crate::state::EditorState;

use moments::MomentJob;
pub(crate) use moments::without_words;
pub use moments::{Moment, Room};
pub use write::{Output, StillExport, Written};

/// A picture of the video is kept as a JPEG of this quality.
const QUALITY: u8 = 95;

/// Which still the player shows, and what is looked for in the video.
#[derive(Default)]
pub(crate) struct Shown {
    open: Option<(Id, Option<String>)>,
    /// The part of the open one that is looked at.
    window: Option<Window>,
    moments: MomentJob,
}

/// The largest side of the player, in pixels of the screen.
const MAX_WINDOW: u32 = 8192;
/// Pixels of the screen for one of the still. A screen may have four for each unit of its zoom.
const MIN_ZOOM: f64 = 0.005;
const MAX_ZOOM: f64 = 256.0;

/// Writes stills to files; see [`EditorState::export_stills`].
pub fn export(
    project: &Project,
    root: &std::path::Path,
    wanted: StillExport,
    cancel: &reframe_media::CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Written> {
    write::Job::new(project, root.to_owned(), wanted, None)?.run(cancel, progress)
}

/// What a new still is made from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewStill {
    /// The id of a purpose. It gives the size when none is given.
    pub purpose: Option<String>,
    pub size: Option<(u32, u32)>,
    pub name: Option<String>,
    /// With the picture of the video at this moment, without its titles and captions.
    pub at: Option<Ticks>,
    /// With the design of a template, on top of the picture.
    pub template: Option<String>,
    /// A line of text in the project's style, where the picture is calm. In a template it is the first
    /// text that can be changed.
    pub title: Option<String>,
    /// Next to these in one set.
    pub set: Option<String>,
}

/// What can be changed of a still, besides its picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StillChange {
    pub name: Option<String>,
    /// All slices together.
    pub size: Option<(u32, u32)>,
    /// `Some(None)`: for nothing in particular.
    pub purpose: Option<Option<String>>,
    pub slices: Option<u32>,
    pub set: Option<String>,
    pub background: Option<Rgba>,
    pub guides: Option<Guides>,
    /// Its place in the list.
    pub index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StillJson {
    pub id: u64,
    /// The graphic: what is selected and edited while the still is open.
    pub clip: u64,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub slices: u32,
    pub set: String,
    /// Empty when it is for nothing in particular.
    pub purpose: String,
    /// Such as "YouTube thumbnail, 3840 × 2160".
    pub about: String,
    /// The first rule it breaks, or empty.
    pub problem: String,
    /// The words of its parts, to translate them.
    pub texts: Vec<Words>,
    pub languages: Vec<Translation>,
    pub guides: Guides,
    /// What others cover: `{by, x, y, width, height}`, as fractions of the picture.
    pub covered: Value,
}

/// What the player shows in place of the video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenStillJson {
    #[serde(flatten)]
    pub still: StillJson,
    /// Empty for the words it was made with.
    pub language: String,
}

fn bad_purpose(id: &str) -> AppError {
    let known: Vec<&str> = purpose::PURPOSES.iter().map(|p| p.id).collect();
    AppError::missing(format!("no purpose {id:?}; there are {}", known.join(", ")))
}

fn find_purpose(id: &str) -> Result<&'static Purpose> {
    purpose::find(id).ok_or_else(|| bad_purpose(id))
}

/// The purposes for the interface and for agents, with their rules and where these are from.
pub fn purposes() -> Value {
    let all = purpose::PURPOSES.iter().map(|purpose| {
        json!({
            "id": purpose.id,
            "name": purpose.name,
            "sizes": purpose.sizes,
            "formats": purpose.formats,
            "count": purpose.count,
            "megabytes": (purpose.bytes < u64::MAX).then(|| purpose.bytes as f64 / 1e6),
            "source": purpose.source,
            "checked": purpose.checked,
        })
    });
    all.collect()
}

/// A line of text that holds on to the side where there is room for it.
fn title(text: &str, room: Room, width: f64, height: f64, project: &Project) -> Node {
    let mut content = TextContent::new(text);
    content.size = (width.min(height) * 0.14).round();
    content.weight = 700;
    content.balance = true;
    content.color = Rgba::WHITE;
    if let Some(brand) = &project.brand {
        content.role = Some(TypeRole::Heading);
        let font = brand.get(TypeRole::Heading);
        content.font_family.clone_from(&font.family);
        content.weight = font.weight;
    }
    // It has to be read on any picture.
    content.shadow = Some(Shadow {
        color: Rgba::new(0, 0, 0, 200),
        dx: 0.0,
        dy: content.size * 0.04,
        blur: content.size * 0.2,
    });
    let margin = (width.min(height) * 0.08).round();
    let half = (width / 2.0 - margin).round();
    let whole = width - 2.0 * margin;
    let (middle, end) = (height / 2.0, height - margin);
    let (x, y, wide, align, pin) = match room {
        Room::Left => (
            margin,
            middle,
            half,
            Align::Left,
            [Hold::Start, Hold::Center],
        ),
        Room::Right => (
            width / 2.0,
            middle,
            half,
            Align::Left,
            [Hold::End, Hold::Center],
        ),
        Room::Top => (
            margin,
            margin,
            whole,
            Align::Center,
            [Hold::Stretch, Hold::Start],
        ),
        Room::Bottom => (
            margin,
            end,
            whole,
            Align::Center,
            [Hold::Stretch, Hold::End],
        ),
    };
    content.align = align;
    let mut node = Node::new(NodeKind::Text {
        content: Box::new(content),
        fit: Default::default(),
        vertical: Default::default(),
    });
    node.name = "title".to_owned();
    (node.x, node.y, node.width) = (x, y, Some(wide));
    node.pin = Pin {
        x: pin[0],
        y: pin[1],
    };
    node.safe = true;
    node
}

impl EditorState {
    fn still(&self, id: Id) -> Result<&Still> {
        let missing = || AppError::missing(format!("still {id} does not exist"));
        self.project().still(id).ok_or_else(missing)
    }

    /// Makes a still. A picture of the video is a media file of the project from then on.
    pub fn add_still(&mut self, wanted: &NewStill) -> Result<Outcome> {
        let purpose = wanted.purpose.as_deref().map(find_purpose).transpose()?;
        let offered = purpose.and_then(|p| p.sizes.first()).map(|[w, h]| (*w, *h));
        let canvas = &self.project().canvas;
        let (width, height) = wanted
            .size
            .or(offered)
            .unwrap_or((canvas.width, canvas.height));
        reframe_core::still::fits(width, height, 1).map_err(|_| {
            AppError::invalid(format!("no still can have {width} × {height} pixels"))
        })?;
        let (wide, high) = (f64::from(width), f64::from(height));
        let mut graphic = Graphic::new(wide, high);
        let mut room = Room::Left;
        let mut picture = None;
        if let Some(at) = wanted.at {
            let frame = self.picture_at(at)?;
            room = moments::judge(&moments::small(&frame), wide / high).map_or(room, |j| j.room);
            let jpeg = reframe_media::encode_jpeg(&frame, QUALITY)?;
            let asset = self.keep_picture(&jpeg, at)?;
            graphic
                .nodes
                .push(reframe_core::still::everywhere(asset, wide, high));
            picture = Some(asset);
        }
        let text = wanted.title.as_deref().map(str::trim);
        let text = text.filter(|text| !text.is_empty());
        if let Some(id) = &wanted.template {
            let mut design = self.find_template(id)?.graphic;
            if let Some(text) = text {
                let is_text = |control: &&Control| matches!(control.kind, ControlKind::Text {});
                let first = design.controls.iter().find(is_text);
                if let Some(name) = first.map(|control| control.name.clone()) {
                    design.set_control(&name, &text.into())?;
                }
            }
            // The design keeps its own size and adapts; the picture lies under all of it.
            for node in &mut graphic.nodes {
                (node.width, node.height) = (Some(design.width), Some(design.height));
            }
            design.nodes.splice(0..0, graphic.nodes);
            graphic = design;
        } else if let Some(text) = text {
            let node = title(text, room, wide, high, self.project());
            graphic.nodes.push(node);
        }
        let name = wanted
            .name
            .clone()
            .or_else(|| purpose.map(|p| p.name.to_owned()));
        let name = name.unwrap_or_else(|| "Picture".to_owned());
        let mut still = Still::new(name, width, height, graphic);
        still.purpose = purpose.map(|p| p.id.to_owned());
        still.set = wanted.set.clone().unwrap_or_default();
        if let Some(brand) = &self.project().brand {
            still.background = brand
                .colors
                .get(Role::Background)
                .with_role(Role::Background);
        }
        let mut made = self.put_still(still)?;
        if let Some(asset) = picture {
            made.created.push(asset.0);
        }
        Ok(made)
    }

    /// The first id that was created is that of the still, the second that of its graphic.
    fn put_still(&mut self, still: Still) -> Result<Outcome> {
        self.batch(vec![Operation::AddStill {
            still: Box::new(still),
        }])?;
        let made = self.project().stills.last();
        let made = made.map(|still| (still.id.0, still.clip.id.0));
        let (id, clip) = made.ok_or_else(|| AppError::state("the still was not added"))?;
        Ok(Outcome {
            created: vec![id, clip],
            data: json!({ "still": id }),
        })
    }

    /// Puts a picture of the video into the project folder.
    fn keep_picture(&mut self, jpeg: &[u8], at: Ticks) -> Result<Id> {
        let cache = self.root().join("cache");
        std::fs::create_dir_all(&cache)
            .map_err(|e| AppError::io(cache.display().to_string(), e))?;
        let rate = self.project().canvas.frame_rate;
        let file = cache.join(format!("picture-{}.jpg", rate.frame_index(at)));
        let kept = std::fs::write(&file, jpeg)
            .map_err(|e| AppError::io(file.display().to_string(), e))
            .and_then(|()| self.import_media(std::slice::from_ref(&file)));
        let _ = std::fs::remove_file(&file);
        let kept = kept?.imported.first().copied();
        kept.ok_or_else(|| AppError::state("the picture could not be kept"))
    }

    /// The video at a moment as an export would show it, without what is written on it.
    fn picture_at(&self, at: Ticks) -> Result<reframe_frame::Frame> {
        let project = moments::without_words(self.project());
        let end = project.duration();
        if at < Ticks::ZERO || at > end || end == Ticks::ZERO {
            return Err(AppError::invalid("there is no picture at this moment"));
        }
        let options = RenderOptions::default();
        let renderer = match self.cutout_for(&project) {
            Some(cutout) => Renderer::with_cutout_resolver(self.root(), options, cutout),
            None => Renderer::new(self.root(), options),
        };
        Ok(renderer?.render_frame(&project, project.picture_time(at))?)
    }

    /// The same still again, for something else or in another size: its parts move to where they hold
    /// on, and can then be changed without changing the first one.
    pub fn copy_still(
        &mut self,
        id: Id,
        purpose: Option<&str>,
        size: Option<(u32, u32)>,
    ) -> Result<Outcome> {
        let mut copy = self.still(id)?.clone();
        let before = copy.purpose().map(|p| p.name);
        if let Some(purpose) = purpose.map(find_purpose).transpose()? {
            copy.purpose = Some(purpose.id.to_owned());
            if Some(copy.name.as_str()) == before {
                purpose.name.clone_into(&mut copy.name);
            }
            if let Some([width, height]) = purpose.sizes.first().copied() {
                (copy.width, copy.height, copy.slices) = (width, height, 1);
            }
            // What belongs to one set is for one thing.
            copy.set.clear();
        }
        if let Some((width, height)) = size {
            (copy.width, copy.height) = (width, height);
        }
        self.put_still(copy)
    }

    pub fn set_still(&mut self, id: Id, change: &StillChange) -> Result<Outcome> {
        let mut still = Box::new(self.still(id)?.clone());
        if let Some(name) = &change.name {
            name.trim().clone_into(&mut still.name);
        }
        if let Some((width, height)) = change.size {
            (still.width, still.height) = (width, height);
        }
        if let Some(purpose) = &change.purpose {
            purpose.as_deref().map(find_purpose).transpose()?;
            still.purpose.clone_from(purpose);
        }
        if let Some(slices) = change.slices {
            // The size of one of them stays.
            still.width = (still.width / still.slices.max(1)).saturating_mul(slices);
            still.slices = slices;
        }
        if let Some(set) = &change.set {
            set.trim().clone_into(&mut still.set);
        }
        if let Some(background) = change.background {
            still.background = background;
        }
        if let Some(guides) = &change.guides {
            still.guides.clone_from(guides);
        }
        reframe_core::still::fits(still.width, still.height, still.slices).map_err(|_| {
            let (width, height, slices) = (still.width, still.height, still.slices);
            AppError::invalid(format!(
                "no still can have {width} × {height} pixels in {slices} slices"
            ))
        })?;
        let mut ops = vec![Operation::SetStill { still }];
        if let Some(index) = change.index {
            ops.push(Operation::MoveStill { still: id, index });
        }
        self.batch(ops)
    }

    /// The words of a still in another language, for the parts they belong to. No words remove it.
    pub fn translate_still(
        &mut self,
        id: Id,
        language: &str,
        words: &[(Id, String)],
    ) -> Result<Outcome> {
        let language = language.trim();
        if !reframe_core::still::is_language(language) {
            return Err(AppError::invalid(format!(
                "{language:?} is no language; write it like de or pt-BR"
            )));
        }
        let mut still = Box::new(self.still(id)?.clone());
        let texts = texts(&still);
        let known = |node: &Id| texts.iter().any(|text| text.node == *node);
        if let Some((lost, _)) = words.iter().find(|(node, _)| !known(node)) {
            return Err(AppError::missing(format!(
                "part {lost} is no text of this still"
            )));
        }
        let same = |own: &Translation| own.language.eq_ignore_ascii_case(language);
        let known = still.languages.iter().position(same);
        let words = words.iter().map(|(node, text)| Words {
            node: *node,
            text: text.clone(),
        });
        let translation = Translation {
            language: language.to_owned(),
            words: words.collect(),
        };
        match (known, translation.words.is_empty()) {
            (Some(at), true) => {
                still.languages.remove(at);
            }
            (None, true) => return Ok(Outcome::none()),
            (Some(at), false) => still.languages[at] = translation,
            (None, false) => still.languages.push(translation),
        }
        self.batch(vec![Operation::SetStill { still }])
    }

    pub fn remove_still(&mut self, id: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemoveStill { still: id }])
    }

    /// Shows a still in the player in place of the video and opens its graphic, to be edited by hand and
    /// by all else that edits a graphic. `None` shows the video again.
    pub fn open_still(&mut self, id: Option<Id>, language: Option<&str>) -> Result<()> {
        let clip = match id {
            Some(id) => {
                let still = self.still(id)?;
                let known = |language: &&str| {
                    let mut all = still.languages.iter();
                    all.any(|own| own.language == **language)
                };
                let language = language.filter(|language| !language.is_empty());
                if let Some(lost) = language.filter(|language| !known(language)) {
                    return Err(AppError::missing(format!(
                        "this still has no words in {lost}"
                    )));
                }
                let clip = still.clip.id;
                self.pause();
                if self
                    .stills
                    .open
                    .as_ref()
                    .is_none_or(|(open, _)| *open != id)
                {
                    self.stills.window = None;
                }
                self.stills.open = Some((id, language.map(str::to_owned)));
                Some(clip)
            }
            None => {
                self.stills.open = None;
                self.stills.window = None;
                None
            }
        };
        let clips: Vec<Id> = clip.into_iter().collect();
        self.close_graphic();
        self.select(&clips, SelectMode::Replace);
        // What is drawn and typed belongs to the first language.
        if clip.is_some() && language.is_none_or(str::is_empty) {
            self.open_graphic(clip)?;
        }
        self.changed.project = true;
        self.request_preview();
        Ok(())
    }

    pub(crate) fn clip_of_open_still(&self) -> Option<Id> {
        let (id, _) = self.stills.open.as_ref()?;
        Some(self.project().still(*id)?.clip.id)
    }

    /// The still in the player, as a project of its own.
    pub(crate) fn still_in_player(&self) -> Option<Project> {
        let (id, language) = self.stills.open.as_ref()?;
        let still = self.project().still(*id)?;
        Some(still.as_project(self.project(), language.as_deref()))
    }

    /// Which part of the open still the player shows, and how large. The project and what is exported
    /// know nothing of it. `None` for all of it.
    pub fn look_at(&mut self, window: Option<Window>) -> Result<()> {
        if self.stills.open.is_none() {
            return Err(AppError::state("open a still first"));
        }
        if let Some(window) = &window {
            let sides = [window.width, window.height];
            let far = f64::from(reframe_core::still::MAX_WIDTH) * 4.0;
            let sized = sides.iter().all(|side| (1..=MAX_WINDOW).contains(side));
            let near = window.x.abs() <= far && window.y.abs() <= far;
            if !(sized && near && (MIN_ZOOM..=MAX_ZOOM).contains(&window.scale)) {
                return Err(AppError::invalid("nothing can be looked at like that"));
            }
        }
        if self.stills.window != window {
            self.stills.window = window;
            self.request_preview();
        }
        Ok(())
    }

    pub(crate) fn window(&self) -> Option<Window> {
        self.stills.open.as_ref()?;
        self.stills.window
    }

    /// Closes a still that an undo or an edit took away. A project of pictures shows another one.
    pub(crate) fn prune_still(&mut self) {
        let gone = |(id, _): &(Id, Option<String>)| self.project().still(*id).is_none();
        if self.stills.open.as_ref().is_some_and(gone) {
            self.stills.open = None;
            self.changed.project = true;
            self.show_first_picture();
        }
    }

    /// Looks for moments of the video that make a good picture, in the background. The project's
    /// snapshot follows it. With the model for faces people have their eyes open in them; `eyes` asks
    /// for the model when it is not here.
    pub fn start_moments(&mut self, eyes: bool) -> Result<()> {
        let project = moments::without_words(self.project());
        if project.duration() <= Ticks::ZERO {
            return Err(AppError::state("the timeline is empty"));
        }
        let faces = self.model_store().ok();
        let faces = faces.and_then(|store| store.path(FACE_MODEL).ok());
        if eyes && faces.is_none() {
            return Err(model_missing(FACE_MODEL, &self.models_dir()?));
        }
        let cutout = self.cutout_for(&project);
        self.jobs += 1;
        let sink = self.events.sink();
        let job = MomentJob::start(self.jobs, project, self.root(), cutout, faces, sink)?;
        self.stills.moments = job;
        self.changed.project = true;
        Ok(())
    }

    pub fn close_moments(&mut self) {
        self.stills.moments = MomentJob::default();
        self.changed.project = true;
    }

    pub(crate) fn finish_moments(
        &mut self,
        id: u64,
        found: std::result::Result<Vec<Moment>, String>,
    ) {
        if self.stills.moments.finish(id, found) {
            self.changed.project = true;
        }
    }

    /// `{state, error?, moments?}`, with `state` one of `idle`, `running`, `failed` and `finished`.
    pub(crate) fn moments_snapshot(&self) -> Value {
        self.stills.moments.json()
    }

    /// Writes stills to files, in the background and with the progress of an export. Nothing is
    /// written when one of them breaks a rule.
    pub fn export_stills(&mut self, wanted: StillExport) -> Result<()> {
        self.stop_cropping();
        let cutout = self.cutout_for_stills()?;
        let job = write::Job::new(self.project(), self.root(), wanted, cutout)?;
        let folder: PathBuf = job.folder().to_owned();
        self.write_files(folder, move |cancel, progress| job.run(cancel, progress))
    }

    /// The selected layers, or the open still when none are, as a file for the clipboard: a PNG in the
    /// folder for temporary files, or the text of an SVG.
    pub fn copy_as(&mut self, svg: bool, scale: f64) -> Result<Outcome> {
        let clip = self.open_graphic_clip();
        let clip = clip.ok_or_else(|| AppError::state("open a graphic first"))?;
        let job = self.job_for(clip, self.selected_nodes().to_vec(), scale)?;
        Ok(Outcome::data(match svg {
            true => {
                let (text, notes) = job.text()?;
                json!({ "text": text, "notes": notes })
            }
            false => {
                let file = job.picture()?;
                json!({ "file": file.display().to_string() })
            }
        }))
    }

    pub(crate) fn graphic_as_svg(&self, clip: Id) -> Result<(String, Vec<String>)> {
        self.job_for(clip, Vec::new(), 1.0)?.text()
    }

    /// Layers of a graphic, of a still or on the timeline, on their way to one file.
    fn job_for(&self, clip: Id, layers: Vec<Id>, scale: f64) -> Result<write::Job> {
        let mut project = self.project().clone();
        let still = match project.still_of(clip) {
            Some(still) => still.id,
            None => {
                let still = self.as_still(clip)?;
                let id = still.id;
                project.stills.push(still);
                id
            }
        };
        let graphic = project.still(still).and_then(|still| still.graphic());
        let cuts = graphic.is_some_and(|graphic| graphic.cuts_out());
        let cutout = cuts.then(|| self.export_cutout()).transpose()?;
        let wanted = StillExport {
            stills: vec![still],
            layers,
            scale: Some(scale),
            ..StillExport::default()
        };
        Ok(write::Job::new_for_clipboard(
            project,
            self.root(),
            wanted,
            cutout,
        ))
    }

    /// A graphic of the timeline as a still of the size of the video.
    fn as_still(&self, clip: Id) -> Result<Still> {
        let found = self.project().clip(clip).map(|clip| &clip.kind);
        let Some(ClipKind::Graphic(graphic)) = found else {
            return Err(AppError::state("open a graphic first"));
        };
        let canvas = &self.project().canvas;
        let (width, height) = match graphic.fit {
            Fit::Own => nearest_size(graphic.width, graphic.height),
            Fit::Canvas => (canvas.width, canvas.height),
        };
        let mut still = Still::new("Graphic", width, height, (**graphic).clone());
        still.id = Id(self.project().next_id());
        still.background = Rgba::new(0, 0, 0, 0);
        Ok(still)
    }

    /// Puts a still on the timeline at the playhead, as a graphic that can be moved. The still stays as it
    /// is, and does not follow what is done to the clip.
    pub fn still_to_video(&mut self, still: Option<Id>) -> Result<Outcome> {
        let open = self.stills.open.as_ref().map(|(id, _)| *id);
        let id = still.or(open);
        let id = id.ok_or_else(|| AppError::state("open a picture first"))?;
        let still = self.project().still(id).cloned();
        let still = still.ok_or_else(|| AppError::missing(format!("still {id} does not exist")))?;
        let start = self.playhead();
        let length = crate::media::STILL_DURATION;
        let (track, mut ops) = self.overlay_for(start, length, None);
        let mut kind = still.clip.kind.clone();
        if let ClipKind::Graphic(graphic) = &mut kind
            && still.background.a > 0
        {
            graphic.nodes.insert(
                0,
                Node {
                    name: "Background".into(),
                    fill: Some(Paint::solid(still.background)),
                    pin: Pin {
                        x: Hold::Stretch,
                        y: Hold::Stretch,
                    },
                    ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(
                        0.0,
                        0.0,
                        graphic.width,
                        graphic.height,
                    )
                },
            );
        }
        ops.push(Operation::AddClip {
            track,
            kind,
            start,
            duration: length,
            trim_in: Ticks::ZERO,
        });
        let made = self.batch(ops)?;
        self.open_still(None, None)?;
        self.selecting(made.clone());
        Ok(made)
    }

    pub(crate) fn stills_snapshot(&self) -> Vec<StillJson> {
        self.project().stills.iter().map(shown).collect()
    }

    pub(crate) fn open_still_snapshot(&self) -> Option<OpenStillJson> {
        let (id, language) = self.stills.open.as_ref()?;
        Some(OpenStillJson {
            still: shown(self.project().still(*id)?),
            language: language.clone().unwrap_or_default(),
        })
    }
}

fn texts(still: &Still) -> Vec<Words> {
    let mut found = Vec::new();
    if let Some(graphic) = still.graphic() {
        graphic.visit(&mut |node| {
            if let NodeKind::Text { content, .. } = &node.kind {
                found.push(Words {
                    node: node.id,
                    text: content.text.clone(),
                });
            }
        });
    }
    found
}

fn shown(still: &Still) -> StillJson {
    let purpose = still.purpose();
    let one = still.width / still.slices.max(1);
    let size = format!("{one} × {}", still.height);
    let covered: &[Covered] = purpose.map_or(&[], |p| p.covered);
    StillJson {
        id: still.id.0,
        clip: still.clip.id.0,
        name: still.name.clone(),
        width: still.width,
        height: still.height,
        slices: still.slices,
        set: still.set.clone(),
        purpose: still.purpose.clone().unwrap_or_default(),
        about: match purpose {
            Some(purpose) => format!("{}, {size}", purpose.name),
            None => size,
        },
        problem: purpose
            .filter(|purpose| !purpose.takes_size(one, still.height))
            .map(|purpose| {
                let sizes = purpose.sizes.iter().map(|[w, h]| format!("{w} × {h}"));
                let sizes: Vec<String> = sizes.collect();
                format!("{} asks for {}", purpose.name, sizes.join(", "))
            })
            .unwrap_or_default(),
        texts: texts(still),
        guides: still.guides.clone(),
        languages: still.languages.clone(),
        covered: json!(covered),
    }
}
