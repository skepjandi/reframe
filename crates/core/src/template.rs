//! Templates: a graphic with controls in a file of its own, ready to be put into any project.
//!
//! A template is data from anyone. It holds no assets and names none: its pictures are empty until
//! somebody chooses one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clip::{Clip, ClipKind};
use crate::graphic::device::Screen;
use crate::graphic::{Graphic, NodeKind, refresh_nodes};
use crate::keyframe::{KeyValue, KeyframeTrack};
use crate::motion::Animation;
use crate::op::OpError;
use crate::project::{Id, MAX_NAME_CHARS, Project};
use crate::property::PropertyPath;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{check, is_default};

pub const MAX_TEMPLATE_BYTES: usize = 4 * 1024 * 1024;
/// The format this build writes and the newest it reads.
pub const TEMPLATE_VERSION: u32 = 1;
const MAX_LENGTH: Ticks = Ticks(60 * 60 * TICKS_PER_SECOND);

/// The templates that come with reframe.
const INCLUDED: [(&str, &str); 15] = [
    (
        "title",
        include_str!("../../../assets/templates/title.json"),
    ),
    (
        "kinetic-title",
        include_str!("../../../assets/templates/kinetic-title.json"),
    ),
    (
        "lower-third",
        include_str!("../../../assets/templates/lower-third.json"),
    ),
    (
        "name-tag",
        include_str!("../../../assets/templates/name-tag.json"),
    ),
    (
        "quote",
        include_str!("../../../assets/templates/quote.json"),
    ),
    (
        "big-number",
        include_str!("../../../assets/templates/big-number.json"),
    ),
    ("list", include_str!("../../../assets/templates/list.json")),
    (
        "comparison",
        include_str!("../../../assets/templates/comparison.json"),
    ),
    (
        "call-to-action",
        include_str!("../../../assets/templates/call-to-action.json"),
    ),
    (
        "end-card",
        include_str!("../../../assets/templates/end-card.json"),
    ),
    (
        "logo-reveal",
        include_str!("../../../assets/templates/logo-reveal.json"),
    ),
    (
        "callout",
        include_str!("../../../assets/templates/callout.json"),
    ),
    (
        "highlight-box",
        include_str!("../../../assets/templates/highlight-box.json"),
    ),
    (
        "progress",
        include_str!("../../../assets/templates/progress.json"),
    ),
    (
        "chapter-card",
        include_str!("../../../assets/templates/chapter-card.json"),
    ),
];

pub fn template_ids() -> impl Iterator<Item = &'static str> {
    INCLUDED.iter().map(|(id, _)| *id)
}

pub fn template(id: &str) -> Option<Template> {
    let (_, text) = INCLUDED.iter().find(|(known, _)| *known == id)?;
    Template::parse(text.as_bytes()).ok()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub template_version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// How long it is unless something else is asked for.
    pub duration: Ticks,
    pub graphic: Graphic,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<Animation>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub keyframes: BTreeMap<PropertyPath, KeyframeTrack<KeyValue>>,
}

#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    #[error("a template has at most {MAX_TEMPLATE_BYTES} bytes")]
    TooLarge,
    #[error("this is not a template: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("the template needs a newer version of reframe")]
    Newer,
    #[error("the template has a value that is not allowed: {0}")]
    Invalid(String),
}

impl Template {
    /// Reads a template file, from anyone.
    pub fn parse(data: &[u8]) -> Result<Template, TemplateError> {
        if data.len() > MAX_TEMPLATE_BYTES {
            return Err(TemplateError::TooLarge);
        }
        // The version first: a newer file may have fields that are not known here.
        #[derive(Deserialize)]
        struct Version {
            template_version: u32,
        }
        let Version { template_version } = serde_json::from_slice(data)?;
        if template_version > TEMPLATE_VERSION {
            return Err(TemplateError::Newer);
        }
        let template: Template = serde_json::from_slice(data)?;
        template.validate()?;
        Ok(template)
    }

    /// Whether it can be put into a project, by doing so.
    pub fn validate(&self) -> Result<(), TemplateError> {
        let invalid = |field: &str| TemplateError::Invalid(field.to_owned());
        let named = |text: &str| text.chars().count() <= MAX_NAME_CHARS && !text.contains('\0');
        let good = !self.name.trim().is_empty() && named(&self.name) && named(&self.description);
        check(good, "template.name").map_err(invalid)?;
        let length = self.duration > Ticks::ZERO && self.duration <= MAX_LENGTH;
        check(length, "template.duration").map_err(invalid)?;
        let known = (1..=TEMPLATE_VERSION).contains(&self.template_version);
        check(known, "template.version").map_err(invalid)?;
        let assets = self.graphic.assets().is_empty() && self.graphic.luts().is_empty();
        check(assets, "template.graphic: it names a picture").map_err(invalid)?;
        let mut tidy = self.graphic.clone();
        tidy.tidy_controls();
        let pointing = tidy.controls == self.graphic.controls;
        check(pointing, "template.graphic: a control points at nothing").map_err(invalid)?;
        let mut project = Project::scratch();
        let track = project.timeline.main.id;
        let add = crate::op::Operation::AddTemplate {
            track,
            start: Ticks::ZERO,
            duration: None,
            template: Box::new(self.clone()),
            values: BTreeMap::new(),
        };
        let added = crate::apply::apply(&mut project, add);
        added.map(drop).map_err(|e| invalid(&e.to_string()))
    }

    /// The clip for a project, with ids of that project and its controls set to `values`.
    pub(crate) fn clip(
        &self,
        start: Ticks,
        duration: Option<Ticks>,
        values: &BTreeMap<String, Value>,
        alloc: &mut dyn FnMut() -> Id,
    ) -> Result<Clip, OpError> {
        let mut graphic = self.graphic.clone();
        let mut renames = BTreeMap::new();
        let id = alloc();
        refresh_nodes(&mut graphic.nodes, alloc, &mut renames);
        graphic.rename_targets(&renames);
        for (name, value) in values {
            graphic.set_control(name, value)?;
        }
        let kind = ClipKind::Graphic(Box::new(graphic));
        let duration = duration.unwrap_or(self.duration);
        let mut clip = Clip::new(id, kind, start, duration, Ticks::ZERO);
        let fresh = |node: Id| {
            renames
                .get(&node)
                .copied()
                .ok_or(OpError::MissingNode(node))
        };
        for (path, track) in &self.keyframes {
            let path = match path.clone() {
                PropertyPath::Node { node, property } => PropertyPath::Node {
                    node: fresh(node)?,
                    property,
                },
                other => other,
            };
            clip.keyframes.insert(path, track.clone());
        }
        let mut animations = self.animations.clone();
        for animation in &mut animations {
            if let Some(node) = animation.node {
                animation.node = Some(fresh(node)?);
            }
            if let Some(aim) = &mut animation.aim {
                aim.from = aim.from.map(fresh).transpose()?;
                aim.to = aim.to.map(fresh).transpose()?;
            }
        }
        crate::motion::edit::add(&mut clip, &animations, alloc)?;
        Ok(clip)
    }

    /// A template of a graphic clip as it is now. Its pictures become empty ones.
    pub fn of(clip: &Clip, name: &str) -> Option<Template> {
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return None;
        };
        let mut graphic = (**graphic).clone();
        graphic.visit_mut(&mut |node| match &mut node.kind {
            NodeKind::Image { asset, .. } => *asset = Id(0),
            NodeKind::Device(device) => {
                if let Some(Screen::Media { asset, from, .. }) = &mut device.screen {
                    (*asset, *from) = (Id(0), Ticks::ZERO);
                }
            }
            _ => {}
        });
        if graphic.controls.is_empty() {
            graphic.controls = graphic.suggested_controls();
        }
        let inside = |path: &PropertyPath| {
            matches!(path, PropertyPath::Node { .. } | PropertyPath::Camera(_))
        };
        let keyframes = clip.keyframes.iter().filter(|(path, _)| inside(path));
        // Those that listen need a sound of this project.
        let animations = clip.animations.iter().filter(|a| a.listen.is_none());
        Some(Template {
            template_version: TEMPLATE_VERSION,
            name: name.to_owned(),
            description: String::new(),
            duration: clip.duration,
            graphic,
            animations: animations.cloned().collect(),
            keyframes: keyframes
                .map(|(path, track)| (path.clone(), track.clone()))
                .collect(),
        })
    }
}
