//! A clip: something placed on a track for a span of timeline time, plus everything that styles it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::audio::AudioProps;
use crate::effects::EffectInstance;
use crate::extensions::Extensions;
use crate::keyframe::{KeyValue, KeyframeTrack};
use crate::project::{Id, Timeline};
use crate::property::PropertyPath;
use crate::speed::{Speed, SpeedError, TimeMap};
use crate::text::TextContent;
use crate::time::{TICKS_PER_SECOND, Ticks, TimeError};
use crate::visual::{
    Adjustments, Animation, BlendMode, ChromaKey, Filter, Mask, Transform, Transition, is_default,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StabilizeSample {
    /// The source time of the frame this correction is for.
    pub at: Ticks,
    /// Source pixels the picture's centre moves right.
    pub translate_x: f64,
    /// Source pixels the picture's centre moves down.
    pub translate_y: f64,
    /// Clockwise radians about the picture's centre.
    pub rotation: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stabilization {
    /// One correction per measured source time, in ascending `at` order.
    pub samples: Vec<StabilizeSample>,
    pub zoom: f64,
}

impl Stabilization {
    pub fn validate(&self) -> bool {
        (1..=1_000_000).contains(&self.samples.len())
            && self.zoom.is_finite()
            && (1.0..=10.0).contains(&self.zoom)
            && ascending(self.samples.iter().map(|s| s.at))
            && self.samples.iter().all(|s| {
                s.translate_x.is_finite()
                    && s.translate_y.is_finite()
                    && s.rotation.is_finite()
                    && s.scale.is_finite()
                    && (0.1..=10.0).contains(&s.scale)
            })
    }

    /// The correction for the source frame shown at `at`: the last measured one at or before it,
    /// else the first.
    pub fn sample_at(&self, at: Ticks) -> Option<&StabilizeSample> {
        latest_at_or_before(&self.samples, |s| s.at, at)
    }
}

/// The deflicker gain of one measured source time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeflickerGain {
    pub at: Ticks,
    pub gain: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Deflicker {
    /// One gain per measured source time, in ascending `at` order.
    pub gains: Vec<DeflickerGain>,
}

impl Deflicker {
    pub fn validate(&self) -> bool {
        (1..=1_000_000).contains(&self.gains.len())
            && ascending(self.gains.iter().map(|g| g.at))
            && self
                .gains
                .iter()
                .all(|g| g.gain.is_finite() && (0.0..=16.0).contains(&g.gain))
    }

    /// The gain for the source frame shown at `at`: the last measured one at or before it, else
    /// the first.
    pub fn gain_at(&self, at: Ticks) -> Option<f64> {
        latest_at_or_before(&self.gains, |g| g.at, at).map(|g| g.gain)
    }
}

/// Whether every time is non-negative and each is later than the one before it.
fn ascending(times: impl Iterator<Item = Ticks>) -> bool {
    let mut previous = None;
    for at in times {
        if at < Ticks::ZERO || previous.is_some_and(|p| at <= p) {
            return false;
        }
        previous = Some(at);
    }
    true
}

/// The last item whose time is at or before `at` in a list sorted by time. Before the first item
/// the first item is used, so a query earlier than the analysis still has a value.
fn latest_at_or_before<T>(items: &[T], time: impl Fn(&T) -> Ticks, at: Ticks) -> Option<&T> {
    let after = items.partition_point(|item| time(item) <= at);
    after
        .checked_sub(1)
        .and_then(|i| items.get(i))
        .or(items.first())
}

/// Orders items by source time and keeps the first item for each time. `Stabilization` and
/// `Deflicker` accept only strictly ascending times, so a freeze (one source frame shown many
/// times) and a reverse (times running backwards) are both brought into that order here.
pub fn keyed_by_source_time<T>(mut items: Vec<T>, at: impl Fn(&T) -> Ticks) -> Vec<T> {
    items.sort_by_key(|item| at(item));
    items.dedup_by_key(|item| at(&*item));
    items
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_in: Option<Animation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_out: Option<Animation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_loop: Option<Animation>,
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
    /// Analysis that must be run again because a format upgrade could not carry its saved values
    /// over (they were keyed by clip frame). Each kind is flagged on its own.
    #[serde(default, skip_serializing_if = "AnalyseAgain::is_empty")]
    pub analyse_again: AnalyseAgain,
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

/// The analysis kinds a clip must run again after a format upgrade dropped their saved values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AnalyseAgain {
    #[serde(default, skip_serializing_if = "is_false")]
    pub stabilize: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deflicker: bool,
}

impl AnalyseAgain {
    pub fn is_empty(&self) -> bool {
        !self.stabilize && !self.deflicker
    }
}

/// The source time whose frame is shown at clip-relative time `rel` of a clip lasting
/// `duration`: the map's time (the clip's last source time when the map cannot reach `rel`),
/// stepped back by [`REVERSE_STEP`] when reversed. Analysis is sampled with this same function,
/// so saved values and the renderer's lookup always agree.
pub fn shown_source_time(
    map: &TimeMap,
    duration: Ticks,
    reverse: bool,
    rel: Ticks,
) -> Result<Ticks, TimeError> {
    let t = match map.source_time(rel) {
        Ok(t) => t,
        Err(_) => map.source_time(duration)?,
    };
    Ok(if reverse {
        Ticks(t.0.saturating_sub(REVERSE_STEP.0).max(0))
    } else {
        t
    })
}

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
            animation_in: None,
            animation_out: None,
            animation_loop: None,
            audio: AudioProps::default(),
            stabilization: None,
            deflicker: None,
            slowmo: false,
            cutout: false,
            analyse_again: AnalyseAgain::default(),
            captions: None,
            link: None,
            group: None,
            follow: false,
            source_color: SourceColor::Automatic,
            extensions: Extensions::default(),
        }
    }

    pub fn media(id: Id, asset: Id, start: Ticks, duration: Ticks, trim_in: Ticks) -> Clip {
        Clip::new(id, ClipKind::Media { asset }, start, duration, trim_in)
    }

    pub fn end(&self) -> Result<Ticks, TimeError> {
        self.start.checked_add(self.duration)
    }

    /// The source time whose frame is shown at clip-relative time `rel`; see [`shown_source_time`].
    pub fn shown_source_time(&self, map: &TimeMap, rel: Ticks) -> Result<Ticks, TimeError> {
        shown_source_time(map, self.duration, self.speed.reverse, rel)
    }

    /// The asset a media, sticker or freeze clip draws from.
    pub fn asset(&self) -> Option<Id> {
        match &self.kind {
            ClipKind::Media { asset }
            | ClipKind::Sticker { asset }
            | ClipKind::Freeze { asset, .. } => Some(*asset),
            ClipKind::Text(_) | ClipKind::Effect | ClipKind::Compound { .. } => None,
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
            PropertyPath::TextColor => matches!(self.kind, ClipKind::Text(_)),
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
            _ => self.base_value(path).map(KeyValue::from),
        }
    }

    /// The un-animated value of a property that is a number.
    pub fn base_value(&self, path: &PropertyPath) -> Option<f64> {
        use crate::property::MaskParam as M;
        Some(match path {
            PropertyPath::FlipH | PropertyPath::FlipV | PropertyPath::TextColor => return None,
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

    /// Append every id owned by this clip (its own, effect uids, nested timeline ids).
    pub fn collect_ids(&self, out: &mut Vec<Id>) {
        out.push(self.id);
        out.extend(self.effects.iter().map(|e| e.uid));
        if let ClipKind::Compound { timeline } = &self.kind {
            timeline.collect_ids(out);
        }
    }

    /// Give this clip, its effect instances and any nested timeline fresh ids (keyframe paths that
    /// name effects follow their effect). Used when copying clips.
    pub fn refresh_ids(&mut self, alloc: &mut dyn FnMut() -> Id) {
        self.id = alloc();
        let mut renames = BTreeMap::new();
        for effect in &mut self.effects {
            let fresh = alloc();
            renames.insert(effect.uid, fresh);
            effect.uid = fresh;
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
                    other => (other, track),
                })
                .collect();
        }
        if let ClipKind::Compound { timeline } = &mut self.kind {
            timeline.refresh_ids(alloc);
        }
    }
}
