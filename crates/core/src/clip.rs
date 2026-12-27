//! A clip: something placed on a track for a span of timeline time, plus everything that styles it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::analysis::AnalysisKey;
use crate::audio::AudioProps;
use crate::effects::EffectInstance;
use crate::extensions::Extensions;
use crate::graphic::control::Control;
use crate::graphic::{Graphic, refresh_nodes};
use crate::keyframe::{KeyValue, KeyframeTrack};
use crate::motion::{Animation, Cut};
use crate::page::Page;
use crate::project::{Id, Timeline};
use crate::property::PropertyPath;
use crate::speed::{Speed, SpeedError, TimeMap};
use crate::text::TextContent;
use crate::time::{TICKS_PER_SECOND, Ticks, TimeError};
use crate::visual::{
    Adjustments, BlendMode, ChromaKey, Filter, Mask, Transform, Transition, is_default, is_one, one,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClipKind {
    /// A video, image or audio asset.
    Media {
        asset: Id,
    },
    Text(Box<TextContent>),
    /// An image or animated (video) asset placed as a sticker.
    Sticker {
        asset: Id,
    },
    /// An adjustment layer: its effects, filter and adjustments apply to everything below it.
    Effect,
    /// A nested timeline, flattened on demand.
    Compound {
        timeline: Box<Timeline>,
    },
    /// A still of `source_time` in a video or image asset held for the clip's duration.
    Freeze {
        asset: Id,
        source_time: Ticks,
    },
    /// A small vector scene, drawn on the device.
    Graphic(Box<Graphic>),
    /// A scene in HTML and CSS, drawn on the device.
    Page(Box<Page>),
}

impl ClipKind {
    /// What can be changed by name, with what it stands at.
    pub fn controls(&self) -> Vec<(Control, serde_json::Value)> {
        match self {
            ClipKind::Graphic(graphic) => graphic.controls_now(),
            ClipKind::Page(page) => page.controls(),
            _ => Vec::new(),
        }
    }
}

impl Clip {
    /// Whether the clip shows or plays this file, or takes its colours from it.
    pub fn uses(&self, asset: Id) -> bool {
        match &self.kind {
            ClipKind::Graphic(graphic) => {
                graphic.assets().contains(&asset) || graphic.luts().contains(&asset)
            }
            ClipKind::Page(page) => page.assets().contains(&asset),
            _ => self.asset() == Some(asset),
        }
    }
}

/// Holds the picture still against a shaking camera.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stabilization {
    /// From 0, the picture as it was taken, to 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// The measured camera movement; without one the clip is shown as it was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<AnalysisKey>,
}

/// Evens out light that flickers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Deflicker {
    /// The measured brightness; without it the clip is shown as it was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<AnalysisKey>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: Id,
    pub kind: ClipKind,
    /// Where the clip begins on the timeline.
    pub start: Ticks,
    /// How long it occupies the timeline.
    pub duration: Ticks,
    /// Where in the source (media) or nested timeline (compound) it begins playing.
    pub trim_in: Ticks,
    #[serde(default, skip_serializing_if = "Speed::is_default")]
    pub speed: Speed,
    #[serde(default, skip_serializing_if = "is_default")]
    pub transform: Transform,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: BlendMode,
    /// Animated properties; key times are relative to the clip's start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keyframes: BTreeMap<PropertyPath, KeyframeTrack<KeyValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chroma_key: Option<ChromaKey>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub adjustments: Adjustments,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    /// A LUT asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_out: Option<Transition>,
    /// How it, or a part of it, comes, goes and moves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<Animation>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub animation_cut: Cut,
    #[serde(default, skip_serializing_if = "AudioProps::is_default")]
    pub audio: AudioProps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilization: Option<Stabilization>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deflicker: Option<Deflicker>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub slowmo: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub cutout: bool,
    /// The captions of what this clip plays: a [`crate::caption::CaptionSet`] of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// The [`crate::project::Group`] this clip is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    /// Keeps its place on the main-track clip under its start when that one moves. Not used on the
    /// main track itself.
    #[serde(default, skip_serializing_if = "is_false")]
    pub follow: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub source_color: SourceColor,
    /// How long the shutter is open, as a part of a frame: 0 is sharp, 0.5 looks like film. Blurs
    /// what keyframes and animations move, not what moves in a video.
    #[serde(default, skip_serializing_if = "is_default")]
    pub motion_blur: f64,
    /// Kept and written back unchanged ([`Extensions`]).
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

/// How a clip reads the colour labels of its video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SourceColor {
    /// HDR and wide-colour video is converted to the project's colours.
    #[default]
    Automatic,
    /// The labels are ignored: some files carry wrong ones.
    Off,
}

/// Ties a clip to others that play in sync with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// Clips with the same id belong together.
    pub id: Id,
    /// How much further on this clip's source is than that of the link's reference clip at the same
    /// moment. Zero when both play the same recording.
    #[serde(default, skip_serializing_if = "is_default")]
    pub sync: Ticks,
}

/// How far before the consumed end of a reversed clip the picture is looked up: 1 ms, because
/// containers such as Matroska store timestamps in milliseconds.
pub const REVERSE_STEP: Ticks = Ticks(TICKS_PER_SECOND / 1000);

impl Clip {
    pub fn new(id: Id, kind: ClipKind, start: Ticks, duration: Ticks, trim_in: Ticks) -> Clip {
        Clip {
            id,
            kind,
            start,
            duration,
            trim_in,
            speed: Speed::default(),
            transform: Transform::default(),
            opacity: 1.0,
            blend: BlendMode::Normal,
            keyframes: BTreeMap::new(),
            effects: Vec::new(),
            mask: None,
            chroma_key: None,
            adjustments: Adjustments::default(),
            filter: None,
            lut: None,
            transition_in: None,
            transition_out: None,
            animations: Vec::new(),
            animation_cut: Cut::default(),
            audio: AudioProps::default(),
            stabilization: None,
            deflicker: None,
            slowmo: false,
            cutout: false,
            captions: None,
            link: None,
            group: None,
            follow: false,
            source_color: SourceColor::Automatic,
            motion_blur: 0.0,
            extensions: Extensions::default(),
        }
    }

    pub fn media(id: Id, asset: Id, start: Ticks, duration: Ticks, trim_in: Ticks) -> Clip {
        Clip::new(id, ClipKind::Media { asset }, start, duration, trim_in)
    }

    pub fn end(&self) -> Result<Ticks, TimeError> {
        self.start.checked_add(self.duration)
    }

    /// The source time whose frame is shown at clip-relative time `rel`: the map's time (the clip's
    /// last source time when the map cannot reach `rel`), stepped back by [`REVERSE_STEP`] when
    /// reversed.
    pub fn shown_source_time(&self, map: &TimeMap, rel: Ticks) -> Result<Ticks, TimeError> {
        let t = match map.source_time(rel) {
            Ok(t) => t,
            Err(_) => map.source_time(self.duration)?,
        };
        Ok(if self.speed.reverse {
            Ticks(t.0.saturating_sub(REVERSE_STEP.0).max(0))
        } else {
            t
        })
    }

    /// The part of its source that the clip shows.
    pub fn source_range(&self) -> Result<(Ticks, Ticks), SpeedError> {
        let span = self.time_map()?.source_span();
        Ok((self.trim_in, self.trim_in.checked_add(span)?))
    }

    /// The asset a media, sticker or freeze clip draws from. A graphic may draw several:
    /// [`Graphic::assets`].
    pub fn asset(&self) -> Option<Id> {
        match &self.kind {
            ClipKind::Media { asset }
            | ClipKind::Sticker { asset }
            | ClipKind::Freeze { asset, .. } => Some(*asset),
            ClipKind::Text(_)
            | ClipKind::Effect
            | ClipKind::Compound { .. }
            | ClipKind::Graphic(_)
            | ClipKind::Page(_) => None,
        }
    }

    pub fn time_map(&self) -> Result<TimeMap, SpeedError> {
        TimeMap::new(&self.speed, self.trim_in, self.duration)
    }

    pub fn effect(&self, uid: Id) -> Option<&EffectInstance> {
        self.effects.iter().find(|e| e.uid == uid)
    }

    /// Whether `path` names something this clip currently has.
    pub fn has_property(&self, path: &PropertyPath) -> bool {
        match path {
            PropertyPath::Effect { uid, param } => self
                .effect(*uid)
                .is_some_and(|e| e.params.get(param).is_some_and(|v| v.as_f64().is_some())),
            PropertyPath::Mask(_) => self.mask.is_some(),
            PropertyPath::TextColor
            | PropertyPath::TextWeight
            | PropertyPath::Camera(_)
            | PropertyPath::Node { .. } => self.base_key_value(path).is_some(),
            _ => true,
        }
    }

    /// The un-animated value of a property, whatever its kind.
    pub fn base_key_value(&self, path: &PropertyPath) -> Option<KeyValue> {
        match path {
            PropertyPath::FlipH => Some(self.transform.flip_h.into()),
            PropertyPath::FlipV => Some(self.transform.flip_v.into()),
            PropertyPath::TextColor => match &self.kind {
                ClipKind::Text(content) => Some(content.color.into()),
                _ => None,
            },
            PropertyPath::TextWeight => match &self.kind {
                ClipKind::Text(content) => Some(f64::from(content.weight).into()),
                _ => None,
            },
            PropertyPath::Node { node, property } => match &self.kind {
                ClipKind::Graphic(graphic) => graphic.node(*node)?.base_value(*property),
                _ => None,
            },
            _ => self.base_value(path).map(KeyValue::from),
        }
    }

    /// The un-animated value of a property that is a number.
    pub fn base_value(&self, path: &PropertyPath) -> Option<f64> {
        use crate::property::MaskParam as M;
        Some(match path {
            PropertyPath::FlipH
            | PropertyPath::FlipV
            | PropertyPath::TextColor
            | PropertyPath::TextWeight
            | PropertyPath::Node { .. } => return self.base_key_value(path)?.number(),
            PropertyPath::Opacity => self.opacity,
            PropertyPath::PositionX => self.transform.position_x,
            PropertyPath::PositionY => self.transform.position_y,
            PropertyPath::ScaleX => self.transform.scale_x,
            PropertyPath::ScaleY => self.transform.scale_y,
            PropertyPath::Rotation => self.transform.rotation,
            PropertyPath::CropLeft => self.transform.crop.left,
            PropertyPath::CropTop => self.transform.crop.top,
            PropertyPath::CropRight => self.transform.crop.right,
            PropertyPath::CropBottom => self.transform.crop.bottom,
            PropertyPath::Volume => self.audio.gain_db,
            PropertyPath::Pan => self.audio.pan,
            PropertyPath::Adjustment(param) => self.adjustments.get(*param),
            PropertyPath::Effect { uid, param } => {
                self.effect(*uid)?.params.get(param)?.as_f64()?
            }
            PropertyPath::Camera(param) => match &self.kind {
                ClipKind::Graphic(graphic) => graphic.camera.get(*param),
                _ => return None,
            },
            PropertyPath::Mask(param) => {
                let mask = self.mask.as_ref()?;
                match param {
                    M::CenterX => mask.center_x,
                    M::CenterY => mask.center_y,
                    M::Width => mask.width,
                    M::Height => mask.height,
                    M::Rotation => mask.rotation,
                    M::Feather => mask.feather,
                    M::Expansion => mask.expansion,
                }
            }
        })
    }

    /// The value at clip-relative time `relative`: the keyframe track if there is one, else the
    /// base value.
    pub fn key_value_at(&self, path: &PropertyPath, relative: Ticks) -> Option<KeyValue> {
        self.keyframes
            .get(path)
            .and_then(|track| track.sample(relative))
            .or_else(|| self.base_key_value(path))
    }

    /// [`Clip::key_value_at`] for a property that is a number.
    pub fn value_at(&self, path: &PropertyPath, relative: Ticks) -> Option<f64> {
        self.key_value_at(path, relative)?.number()
    }

    /// Moves the keys of a position with the place it is animated around.
    pub(crate) fn shift_keys(&mut self, path: &PropertyPath, by: [f64; 2]) {
        if by == [0.0, 0.0] {
            return;
        }
        if let Some(track) = self.keyframes.get_mut(path) {
            track.map(|value| match value {
                KeyValue::Number(number) => *number += by[0],
                KeyValue::Point { point } => *point = [point[0] + by[0], point[1] + by[1]],
                KeyValue::Switch(_) | KeyValue::Color { .. } => {}
            });
        }
    }

    /// Append every id owned by this clip (its own, effect uids, nested timeline and node ids).
    pub fn collect_ids(&self, out: &mut Vec<Id>) {
        out.push(self.id);
        out.extend(self.effects.iter().map(|e| e.uid));
        out.extend(self.animations.iter().map(|a| a.id));
        match &self.kind {
            ClipKind::Compound { timeline } => timeline.collect_ids(out),
            ClipKind::Graphic(graphic) => graphic.visit(&mut |node| out.push(node.id)),
            _ => {}
        }
    }

    /// Give this clip, its effect instances, nodes and any nested timeline fresh ids (keyframe
    /// paths that name effects and nodes follow them). Used when copying clips.
    pub fn refresh_ids(&mut self, alloc: &mut dyn FnMut() -> Id) {
        self.id = alloc();
        let mut renames = BTreeMap::new();
        for effect in &mut self.effects {
            let fresh = alloc();
            renames.insert(effect.uid, fresh);
            effect.uid = fresh;
        }
        for animation in &mut self.animations {
            let fresh = alloc();
            renames.insert(animation.id, fresh);
            animation.id = fresh;
        }
        match &mut self.kind {
            ClipKind::Compound { timeline } => timeline.refresh_ids(alloc),
            ClipKind::Graphic(graphic) => {
                refresh_nodes(&mut graphic.nodes, alloc, &mut renames);
                graphic.rename_targets(&renames);
            }
            _ => {}
        }
        for animation in &mut self.animations {
            let after = animation.after.as_mut().map(|after| &mut after.animation);
            let aim = animation.aim.as_mut();
            let aims = aim.into_iter().flat_map(|aim| [&mut aim.from, &mut aim.to]);
            let nodes = aims.flatten().chain(&mut animation.node);
            for id in after.into_iter().chain(nodes) {
                *id = renames.get(id).copied().unwrap_or(*id);
            }
        }
        if !renames.is_empty() {
            let old = std::mem::take(&mut self.keyframes);
            self.keyframes = old
                .into_iter()
                .map(|(path, track)| match path {
                    PropertyPath::Effect { uid, param } => {
                        let uid = renames.get(&uid).copied().unwrap_or(uid);
                        (PropertyPath::Effect { uid, param }, track)
                    }
                    PropertyPath::Node { node, property } => {
                        let node = renames.get(&node).copied().unwrap_or(node);
                        (PropertyPath::Node { node, property }, track)
                    }
                    other => (other, track),
                })
                .collect();
        }
    }
}
