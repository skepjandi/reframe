//! Templates: a project plus named, replaceable slots. A template is data only (no scripts); it is
//! applied through the `ApplyTemplate` operation, so it is validated like any other edit.
//!
//! Applying a template replaces the target project's canvas, timeline, markers and captions with
//! the template's, with every id re-allocated from the target project. The template's own assets
//! are appended to the target's assets. Slots let the user drop their media or text into the
//! template's clips; slots left unfilled keep the template's placeholder content.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipKind};
use crate::graphic::NodeKind;
use crate::project::{Asset, AssetKind, Id, Project, ProjectError, Timeline};

pub const MAX_SLOTS: usize = 256;
pub const MAX_SLOT_NAME: usize = 64;
pub const MAX_FILL_TEXT_CHARS: usize = crate::text::MAX_TEXT_CHARS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    /// A media, sticker or freeze clip whose asset the user replaces.
    Media,
    /// A text clip whose words the user replaces.
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub name: String,
    /// A clip of the template's project.
    pub clip: Id,
    pub kind: SlotKind,
}

/// What the user puts into a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SlotFill {
    /// An asset of the project the template is applied to.
    Asset {
        asset: Id,
    },
    Text {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub name: String,
    pub project: Project,
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("template project is invalid: {0}")]
    Project(ProjectError),
    #[error("template has more than {MAX_SLOTS} slots")]
    TooManySlots,
    #[error("slot name {0:?} is empty, too long or used twice")]
    BadSlotName(String),
    #[error("slot {0:?} names a clip that is not in the template, or of the wrong kind")]
    BadSlotClip(String),
    #[error("there is no slot named {0:?}")]
    UnknownSlot(String),
    #[error("slot {0:?} cannot take that kind of fill")]
    WrongFill(String),
    #[error("slot {slot:?}: asset {asset:?} is missing or of the wrong kind")]
    BadFillAsset { slot: String, asset: Id },
    #[error("slot {0:?}: text is too long")]
    FillTooLong(String),
}

pub(crate) fn visit_clips(timeline: &mut Timeline, f: &mut dyn FnMut(&mut Clip)) {
    let tracks = std::iter::once(&mut timeline.main)
        .chain(timeline.overlay.iter_mut())
        .chain(timeline.audio.iter_mut());
    for track in tracks {
        for clip in &mut track.clips {
            f(clip);
            if let ClipKind::Compound { timeline } = &mut clip.kind {
                visit_clips(timeline, f);
            }
        }
    }
}

fn find_clip(timeline: &Timeline, id: Id) -> Option<&Clip> {
    for (track, _) in timeline.tracks() {
        for clip in &track.clips {
            if clip.id == id {
                return Some(clip);
            }
            if let ClipKind::Compound { timeline } = &clip.kind
                && let Some(found) = find_clip(timeline, id)
            {
                return Some(found);
            }
        }
    }
    None
}

fn slot_fits(clip: &Clip, kind: SlotKind) -> bool {
    match kind {
        SlotKind::Media => matches!(
            clip.kind,
            ClipKind::Media { .. } | ClipKind::Sticker { .. } | ClipKind::Freeze { .. }
        ),
        SlotKind::Text => matches!(clip.kind, ClipKind::Text(_)),
    }
}

impl Template {
    pub fn validate(&self) -> Result<(), TemplateError> {
        self.project.validate().map_err(TemplateError::Project)?;
        if self.slots.len() > MAX_SLOTS {
            return Err(TemplateError::TooManySlots);
        }
        let mut names = BTreeSet::new();
        for slot in &self.slots {
            let name_ok = !slot.name.is_empty()
                && slot.name.chars().count() <= MAX_SLOT_NAME
                && slot.name.chars().all(|c| !c.is_control());
            if !name_ok || !names.insert(slot.name.as_str()) {
                return Err(TemplateError::BadSlotName(slot.name.clone()));
            }
            let fits = find_clip(&self.project.timeline, slot.clip)
                .is_some_and(|clip| slot_fits(clip, slot.kind));
            if !fits {
                return Err(TemplateError::BadSlotClip(slot.name.clone()));
            }
        }
        Ok(())
    }

    fn slot(&self, name: &str) -> Result<&Slot, TemplateError> {
        self.slots
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| TemplateError::UnknownSlot(name.to_owned()))
    }
}

/// Replace `target`'s canvas, timeline, markers and captions with the template's, filled from
/// `fills`. Allocates ids from `target`; the caller validates the result and discards it on error.
pub(crate) fn instantiate(
    target: &mut Project,
    template: &Template,
    fills: &BTreeMap<String, SlotFill>,
) -> Result<(), TemplateError> {
    template.validate()?;
    let mut timeline = template.project.timeline.clone();

    let mut asset_map = BTreeMap::new();
    let mut new_assets = Vec::new();
    for asset in &template.project.assets {
        let id = target.alloc_id();
        asset_map.insert(asset.id, id);
        new_assets.push(Asset {
            id,
            ..asset.clone()
        });
    }

    // Fills are keyed by the template's own clip ids, before ids are replaced.
    let mut asset_fills: BTreeMap<Id, Id> = BTreeMap::new();
    let mut text_fills: BTreeMap<Id, String> = BTreeMap::new();
    for (name, fill) in fills {
        let slot = template.slot(name)?;
        match (slot.kind, fill) {
            (SlotKind::Media, SlotFill::Asset { asset }) => {
                let usable = target
                    .asset(*asset)
                    .is_some_and(|a| matches!(a.kind, AssetKind::Video | AssetKind::Image));
                if !usable {
                    return Err(TemplateError::BadFillAsset {
                        slot: name.clone(),
                        asset: *asset,
                    });
                }
                asset_fills.insert(slot.clip, *asset);
            }
            (SlotKind::Text, SlotFill::Text { text }) => {
                if text.chars().count() > MAX_FILL_TEXT_CHARS {
                    return Err(TemplateError::FillTooLong(name.clone()));
                }
                text_fills.insert(slot.clip, text.clone());
            }
            _ => return Err(TemplateError::WrongFill(name.clone())),
        }
    }

    let remap = |id: Id| asset_map.get(&id).copied().unwrap_or(id);
    visit_clips(&mut timeline, &mut |clip| {
        if let Some(asset) = asset_fills.get(&clip.id) {
            // What was said in the template's own file is not said in the new one.
            clip.captions = None;
            match &mut clip.kind {
                ClipKind::Media { asset: a }
                | ClipKind::Sticker { asset: a }
                | ClipKind::Freeze { asset: a, .. } => *a = *asset,
                _ => {}
            }
        } else {
            match &mut clip.kind {
                ClipKind::Media { asset }
                | ClipKind::Sticker { asset }
                | ClipKind::Freeze { asset, .. } => *asset = remap(*asset),
                ClipKind::Graphic(graphic) => graphic.visit_mut(&mut |node| {
                    if let NodeKind::Image { asset, .. } = &mut node.kind {
                        *asset = remap(*asset);
                    }
                }),
                _ => {}
            }
        }
        if let (Some(text), ClipKind::Text(content)) = (text_fills.get(&clip.id), &mut clip.kind) {
            content.text.clone_from(text);
        }
        clip.lut = clip.lut.map(remap);
    });

    let mut old_ids = Vec::new();
    timeline.collect_ids(&mut old_ids);
    let main_id = target.timeline.main.id;
    timeline.refresh_ids(&mut || target.alloc_id());
    timeline.main.id = main_id;
    let mut new_ids = Vec::new();
    timeline.collect_ids(&mut new_ids);
    let id_map: BTreeMap<Id, Id> = old_ids.into_iter().zip(new_ids).collect();
    visit_clips(&mut timeline, &mut |clip| {
        if let Some(from) = clip.audio.extracted_from {
            clip.audio.extracted_from = id_map.get(&from).copied();
        }
    });

    let mut markers = template.project.markers.clone();
    for marker in &mut markers {
        marker.id = target.alloc_id();
    }
    let mut captions = template.project.captions.clone();
    let mut set_ids = BTreeMap::new();
    for set in &mut captions.sets {
        let id = target.alloc_id();
        set_ids.insert(std::mem::replace(&mut set.id, id), id);
    }
    let in_sets = captions.sets.iter_mut().flat_map(|set| &mut set.cues);
    for cue in captions.cues.iter_mut().chain(in_sets) {
        cue.id = target.alloc_id();
    }
    let mut groups = template.project.groups.clone();
    let mut group_ids = BTreeMap::new();
    for group in &mut groups {
        let id = target.alloc_id();
        group_ids.insert(std::mem::replace(&mut group.id, id), id);
    }
    for group in &mut groups {
        group.parent = group.parent.and_then(|id| group_ids.get(&id).copied());
    }
    let mut link_ids = BTreeMap::new();
    visit_clips(&mut timeline, &mut |clip| {
        clip.group = clip.group.and_then(|id| group_ids.get(&id).copied());
        if let Some(link) = &mut clip.link {
            link.id = *link_ids.entry(link.id).or_insert_with(|| target.alloc_id());
        }
        clip.captions = clip.captions.and_then(|set| set_ids.get(&set).copied());
    });

    target.assets.extend(new_assets);
    target.canvas = template.project.canvas.clone();
    target.timeline = timeline;
    target.markers = markers;
    // Notes are about the video that was there before.
    target.pins = Vec::new();
    target.captions = captions;
    target.groups = groups;
    Ok(())
}

/// Build the validated `ApplyTemplate` operation for `project`: the template is instantiated on a
/// scratch copy first, so an operation returned here applies cleanly to this project state.
pub fn apply_template(
    project: &Project,
    template: &Template,
    fills: BTreeMap<String, SlotFill>,
) -> Result<crate::op::Operation, crate::op::OpError> {
    let operation = crate::op::Operation::ApplyTemplate {
        template: Box::new(template.clone()),
        fills,
    };
    let mut scratch = project.clone();
    crate::apply::apply(&mut scratch, operation.clone())?;
    Ok(operation)
}
