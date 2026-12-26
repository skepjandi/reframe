//! Still pictures of a project: thumbnails, covers, social cards and store screenshots.
//!
//! A still is a graphic with a size of its own. Its graphic is a clip that stands on no track, so
//! everything that changes the parts of a graphic works on it, too.

pub mod purpose;

use serde::{Deserialize, Serialize};

use crate::canvas::{Background, MAX_DIMENSION, MIN_DIMENSION};
use crate::clip::{Clip, ClipKind};
use crate::color::Rgba;
use crate::graphic::{Fit, Graphic, Hold, ImageFit, Node, NodeKind, Pin};
use crate::project::{Id, MAX_NAME_CHARS, Project};
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check};

pub const MAX_STILLS: usize = 200;
pub const MAX_SLICES: u32 = 10;
pub const MAX_LANGUAGES: usize = 60;
/// On each axis.
pub const MAX_GUIDES: usize = 100;
/// More than this a graphic is not drawn in full detail, and a wide picture would be blurred.
pub const MAX_PIXELS: u64 = 7680 * 4320;
pub const MAX_WIDTH: u32 = 2 * MAX_DIMENSION;
const MAX_WORDS_CHARS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Still {
    pub id: Id,
    pub name: String,
    /// In pixels, all slices together. The graphic adapts to it as a graphic does to a video.
    pub width: u32,
    pub height: u32,
    /// What it is for: the id of a [`purpose::Purpose`]. One that this version does not know is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// Written as so many pictures of the same width, side by side.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub slices: u32,
    /// Stills with the same name here are written and checked together, in their order.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub set: String,
    /// Behind the graphic. See-through when its alpha says so.
    pub background: Rgba,
    /// The words in other languages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<Translation>,
    /// Lines to put things along. They are never drawn into the picture.
    #[serde(default, skip_serializing_if = "Guides::is_empty")]
    pub guides: Guides,
    /// A graphic. Its times do not matter: a still shows it at rest.
    pub clip: Clip,
}

/// Where the lines lie, in pixels of the still from its left top corner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Guides {
    /// Upright ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub x: Vec<f64>,
    /// Level ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub y: Vec<f64>,
}

impl Guides {
    pub fn is_empty(&self) -> bool {
        self.x.is_empty() && self.y.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Translation {
    /// Such as `de` or `pt-BR`; also the name of its folder.
    pub language: String,
    /// Texts that are not here stay as they are.
    pub words: Vec<Words>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Words {
    pub node: Id,
    pub text: String,
}

fn one() -> u32 {
    1
}

fn is_one(slices: &u32) -> bool {
    *slices == 1
}

/// Letters, digits and hyphens: it names a folder.
pub fn is_language(text: &str) -> bool {
    let part = |part: &str| {
        (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    text.len() >= 2 && text.len() <= 35 && text.split('-').all(part)
}

/// Whether a still can have this size.
pub fn fits(width: u32, height: u32, slices: u32) -> FieldResult {
    let side = |side: u32, most: u32| (MIN_DIMENSION..=most).contains(&side);
    let pixels = u64::from(width) * u64::from(height);
    let sized = side(width, MAX_WIDTH) && side(height, MAX_DIMENSION) && pixels <= MAX_PIXELS;
    check(sized, "still.size")?;
    let whole = (1..=MAX_SLICES).contains(&slices) && width.is_multiple_of(slices);
    check(whole && width / slices >= MIN_DIMENSION, "still.slices")
}

/// The size that a still can have which is nearest to this one, in the same shape: smaller when it would have
/// too many pixels.
pub fn nearest_size(width: f64, height: f64) -> (u32, u32) {
    let most = (f64::from(MAX_WIDTH) / width)
        .min(f64::from(MAX_DIMENSION) / height)
        .min((MAX_PIXELS as f64 / (width * height)).sqrt());
    let side = |side: f64| match most < 1.0 {
        true => (side * most).floor(),
        false => side.round(),
    };
    let least = f64::from(MIN_DIMENSION);
    (
        side(width).max(least) as u32,
        side(height).max(least) as u32,
    )
}

/// A picture that fills all of a still, whatever shape it gets.
pub fn everywhere(asset: Id, width: f64, height: f64) -> Node {
    let kind = NodeKind::Image {
        asset,
        fit: ImageFit::Cover,
        corner_radius: 0.0,
    };
    Node {
        name: "picture".to_owned(),
        pin: Pin {
            x: Hold::Stretch,
            y: Hold::Stretch,
        },
        ..Node::new(kind).at(0.0, 0.0, width, height)
    }
}

/// The canvas for a video of a project that begins with a picture of this size: the same shape, as
/// far as a video can have it.
pub fn canvas_like(width: u32, height: u32) -> (u32, u32) {
    let even = |side: u32| (side & !1).clamp(MIN_DIMENSION, MAX_DIMENSION);
    (even(width), even(height))
}

impl Still {
    /// A still around a graphic, which is drawn over all of it. The project gives out the ids.
    pub fn new(name: impl Into<String>, width: u32, height: u32, graphic: Graphic) -> Still {
        let graphic = Graphic {
            fit: Fit::Canvas,
            ..graphic
        };
        let kind = ClipKind::Graphic(Box::new(graphic));
        Still {
            id: Id(0),
            name: name.into(),
            width,
            height,
            purpose: None,
            slices: 1,
            set: String::new(),
            background: Rgba::BLACK,
            languages: Vec::new(),
            guides: Guides::default(),
            clip: Clip::new(
                Id(0),
                kind,
                Ticks::ZERO,
                Ticks(TICKS_PER_SECOND),
                Ticks::ZERO,
            ),
        }
    }

    pub fn graphic(&self) -> Option<&Graphic> {
        match &self.clip.kind {
            ClipKind::Graphic(graphic) => Some(graphic),
            _ => None,
        }
    }

    pub fn purpose(&self) -> Option<&'static purpose::Purpose> {
        purpose::find(self.purpose.as_deref()?)
    }

    pub(crate) fn validate(&self) -> FieldResult {
        let name = |name: &str| name.chars().count() <= MAX_NAME_CHARS;
        check(
            !self.name.trim().is_empty() && name(&self.name),
            "still.name",
        )?;
        check(name(&self.set), "still.set")?;
        check(self.purpose.as_deref().is_none_or(name), "still.purpose")?;
        fits(self.width, self.height, self.slices)?;
        check(self.graphic().is_some(), "still.clip")?;
        let guides = [&self.guides.x, &self.guides.y];
        let far = f64::from(MAX_WIDTH);
        let near = |at: &f64| at.abs() <= far;
        let few = |lines: &&Vec<f64>| lines.len() <= MAX_GUIDES && lines.iter().all(near);
        check(guides.iter().all(few), "still.guides")?;
        check(self.languages.len() <= MAX_LANGUAGES, "still.languages")?;
        for (index, own) in self.languages.iter().enumerate() {
            let same = |other: &Translation| other.language.eq_ignore_ascii_case(&own.language);
            let once = !self.languages[..index].iter().any(same);
            check(once && is_language(&own.language), "still.language")?;
            let short = |words: &Words| words.text.chars().count() <= MAX_WORDS_CHARS;
            check(own.words.iter().all(short), "still.words")?;
        }
        Ok(())
    }

    pub(crate) fn collect_ids(&self, out: &mut Vec<Id>) {
        out.push(self.id);
        self.clip.collect_ids(out);
    }

    /// New ids for a copy. The words in other languages go on belonging to their texts.
    pub(crate) fn refresh_ids(&mut self, alloc: &mut dyn FnMut() -> Id) {
        self.id = alloc();
        let texts = |clip: &Clip| {
            let mut found = Vec::new();
            if let ClipKind::Graphic(graphic) = &clip.kind {
                graphic.visit(&mut |node| found.push(node.id));
            }
            found
        };
        let old = texts(&self.clip);
        self.clip.refresh_ids(alloc);
        let new = texts(&self.clip);
        let renamed = |id: Id| Some(new[old.iter().position(|before| *before == id)?]);
        for own in &mut self.languages {
            // Words whose text was deleted belong to nothing.
            own.words.retain_mut(|words| {
                let node = renamed(words.node);
                words.node = node.unwrap_or(words.node);
                node.is_some()
            });
        }
    }

    /// The project as if it showed only this still, in a language: what draws, checks and measures a
    /// video does so with a still, too.
    pub fn as_project(&self, project: &Project, language: Option<&str>) -> Project {
        let mut clip = Clip {
            start: Ticks::ZERO,
            animations: Vec::new(),
            keyframes: Default::default(),
            ..self.clip.clone()
        };
        let words = self.languages.iter();
        let mut words = words.filter(|own| Some(own.language.as_str()) == language);
        if let (Some(own), ClipKind::Graphic(graphic)) = (words.next(), &mut clip.kind) {
            graphic.visit_mut(&mut |node| {
                let said = own.words.iter().find(|words| words.node == node.id);
                if let (Some(said), NodeKind::Text { content, .. }) = (said, &mut node.kind) {
                    content.set_text(&said.text);
                }
            });
        }
        let mut shown = Project::untitled();
        shown.next_id = project.next_id;
        shown.name.clone_from(&project.name);
        shown.assets.clone_from(&project.assets);
        shown.brand.clone_from(&project.brand);
        shown.canvas.width = self.width;
        shown.canvas.height = self.height;
        shown.canvas.background = Background::Solid(self.background);
        shown.timeline.main.clips.push(clip);
        shown
    }
}

impl Project {
    pub fn still(&self, id: Id) -> Option<&Still> {
        self.stills.iter().find(|still| still.id == id)
    }

    /// The still that this clip is the picture of.
    pub fn still_of(&self, clip: Id) -> Option<&Still> {
        self.stills.iter().find(|still| still.clip.id == clip)
    }

    /// The size of the picture that a clip is in: of its still, or of the video.
    pub fn size_around(&self, clip: Id) -> [u32; 2] {
        let still = self.still_of(clip);
        still.map_or([self.canvas.width, self.canvas.height], |still| {
            [still.width, still.height]
        })
    }

    /// The names of the sets, in the order of their first stills.
    pub fn still_sets(&self) -> Vec<&str> {
        let mut sets: Vec<&str> = Vec::new();
        for set in self.stills.iter().map(|still| still.set.as_str()) {
            if !set.is_empty() && !sets.contains(&set) {
                sets.push(set);
            }
        }
        sets
    }
}
