//! Animations: how a clip, a node of a graphic or the letters of a text come, go and move.
//!
//! An [`Animation`] says what happens and when. What it does at a moment, a [`Motion`], is worked
//! out from the time alone and is an offset from where the thing rests, so moving, resizing and
//! retiming never break it. Entrances hold on to the start of the clip and exits to its end. When
//! both do not fit, both get shorter while the clip is that short; what is stored stays.

pub(crate) mod edit;
mod keys;
mod presets;

pub(crate) use keys::to_keyframes;
use presets::heard;
pub(crate) use presets::smooth_noise;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::camera::{self, Aim, View};
use crate::clip::{Clip, ClipKind};
use crate::effects::valid_identifier;
use crate::graphic::path::Path;
use crate::graphic::{Fit, NodeKind};
use crate::keyframe::{CurveEnd, Interpolation};
use crate::project::Id;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check, in_range, is_default, is_one, one};

pub const MAX_ANIMATIONS: usize = 2_000;
pub const MAX_STRENGTH: f64 = 10.0;

/// Presets that bring something in or take it away. They need nothing but themselves.
pub const IN_OUT: [&str; 16] = [
    "fade",
    "slide_left",
    "slide_right",
    "slide_up",
    "slide_down",
    "zoom",
    "grow",
    "spin",
    "rise",
    "fall",
    "pop",
    "blur",
    "wipe_left",
    "wipe_right",
    "wipe_up",
    "wipe_down",
];
/// Presets that repeat; the duration is that of one round.
pub const LOOPS: [&str; 8] = [
    "pulse", "sway", "float", "spin", "shake", "blink", "drift", "wiggle",
];
/// Presets that draw attention once and leave things as they were.
pub const ONCE: [&str; 4] = ["pulse", "shake", "highlight", "spin"];
/// More ways in and out: letters appear one after another, an outline is drawn, or the numbers in a
/// text count up.
pub const IN_OUT_PARTS: [&str; 3] = ["type", "draw", "count"];
/// Presets that follow a sound, which they name.
pub const SOUND: [&str; 4] = ["sound_size", "sound_glow", "sound_move", "sound_opacity"];
/// Ways a device comes and goes: it turns into view, or the picture moves into its screen until
/// that fills the frame.
pub const DEVICE_IN_OUT: [&str; 2] = ["reveal", "dive"];
/// Ways a device goes on moving.
pub const DEVICE_LOOPS: [&str; 2] = ["turntable", "hover"];
/// Presets with a path of their own: a way to follow, or a shape to turn into.
pub const PATHS: [&str; 2] = ["path", "morph"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AnimationSlot {
    /// Ends where the thing rests. Counted from the start of the clip.
    In,
    /// Starts where the thing rests. Counted back from the end of the clip.
    Out,
    /// Goes on until the end of the clip.
    Loop,
    /// Starts and ends where the thing rests. Counted from the start of the clip.
    Once,
    /// A move of the camera, from the start of the clip to its end however long that is. Only for
    /// the whole clip; the duration means nothing. In a graphic that covers the canvas each of the
    /// topmost nodes follows by its depth.
    Whole,
}

/// Whether this build has the preset for the slot.
pub fn is_known(slot: AnimationSlot, preset: &str) -> bool {
    match slot {
        AnimationSlot::Whole => camera::PRESETS.contains(&preset) || preset == camera::TRAVEL,
        _ if PATHS.contains(&preset) => true,
        AnimationSlot::In | AnimationSlot::Out => [&IN_OUT[..], &IN_OUT_PARTS, &DEVICE_IN_OUT]
            .iter()
            .any(|presets| presets.contains(&preset)),
        AnimationSlot::Loop => [&LOOPS[..], &SOUND, &DEVICE_LOOPS]
            .iter()
            .any(|presets| presets.contains(&preset)),
        AnimationSlot::Once => ONCE.contains(&preset),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Animation {
    /// Given out by the project; left out in an operation that adds one.
    #[serde(default = "unset")]
    pub id: Id,
    pub preset: String,
    pub slot: AnimationSlot,
    /// The node of the graphic that moves. Absent: the whole clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<Id>,
    /// How long after the start of the clip it begins, or how long before the end an exit is over.
    /// With `after` it is counted from there and may be negative.
    #[serde(default, skip_serializing_if = "is_default")]
    pub delay: Ticks,
    /// Of one part, or of one round of a loop.
    pub duration: Ticks,
    /// How it gets there; an exit is the entrance backwards. Absent: what suits the preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<Interpolation>,
    /// How far it moves, turns and grows; 1 is the usual amount.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// Another number gives other random movements.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
    /// Shows each pose for this long, like drawings made for every second or third frame.
    #[serde(default, skip_serializing_if = "is_default")]
    pub hold: Ticks,
    /// Animates parts one after the other instead of the whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<Spread>,
    /// Begins with, or after, another animation of the clip that is before it in the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<After>,
    /// SVG path data. For `path` the way to follow, in canvas pixels or the units of the graphic;
    /// only its shape counts, not where it is. For `morph` the other shape, in the node's own
    /// units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Turns along the path.
    #[serde(default, skip_serializing_if = "is_default")]
    pub turn: bool,
    /// The sound to follow, for the `sound_` presets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<Listen>,
    /// What `travel` goes between: nodes of the graphic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<Aim>,
}

fn unset() -> Id {
    Id(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Spread {
    pub over: Parts,
    /// From the start of the first part to the start of the last one, however many there are.
    pub time: Ticks,
    #[serde(default, skip_serializing_if = "is_default")]
    pub from: Order,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Parts {
    /// The nodes directly in a group, or in the graphic.
    Children,
    Letters,
    Words,
    Lines,
}

/// Which part goes first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    First,
    Last,
    Center,
    Edges,
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct After {
    /// An exit can only go by another exit, everything else only by what is not an exit.
    pub animation: Id,
    #[serde(default, skip_serializing_if = "is_default")]
    pub at: Mark,
}

/// For exits, which are counted backwards, the end is where the other one begins to leave.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Start,
    #[default]
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// A clip with sound. Nothing moves while it does not play, or when it is gone.
    pub clip: Id,
    #[serde(default, skip_serializing_if = "is_default")]
    pub to: Heard,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Heard {
    #[default]
    Loudness,
    Bass,
    /// 1 on a beat, falling to 0 before the next.
    Beats,
}

/// How much of the length that the animations of a clip were made for was cut away with the clip.
/// A split leaves both halves looking as before. An edge that was not cut is 0, and what is
/// anchored to it moves with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Cut {
    #[serde(default, skip_serializing_if = "is_default")]
    pub head: Ticks,
    #[serde(default, skip_serializing_if = "is_default")]
    pub tail: Ticks,
}

impl Cut {
    pub(crate) fn validate(self) -> FieldResult {
        let ok = self.head >= Ticks::ZERO && self.tail >= Ticks::ZERO;
        let whole = self.head.checked_add(self.tail).is_ok();
        check(ok && whole, "animation_cut")
    }
}

/// A preset with the length it is given: what [`crate::Operation::SetAnimation`] takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AnimationPreset {
    pub id: String,
    pub duration: Ticks,
}

impl Animation {
    pub fn new(preset: &str, slot: AnimationSlot, duration: Ticks) -> Animation {
        Animation {
            id: unset(),
            preset: preset.to_owned(),
            slot,
            node: None,
            delay: Ticks::ZERO,
            duration,
            ease: None,
            strength: 1.0,
            seed: 0,
            hold: Ticks::ZERO,
            spread: None,
            after: None,
            path: None,
            turn: false,
            listen: None,
            aim: None,
        }
    }

    fn validate(&self) -> FieldResult {
        check(valid_identifier(&self.preset), "animation.preset")?;
        check(self.duration > Ticks::ZERO, "animation.duration")?;
        check(
            self.delay >= Ticks::ZERO || self.after.is_some(),
            "animation.delay",
        )?;
        let ease = self.ease.is_none_or(|ease| ease.validate().is_ok());
        check(ease, "animation.ease")?;
        check(
            in_range(self.strength, -MAX_STRENGTH, MAX_STRENGTH),
            "animation.strength",
        )?;
        check(self.hold >= Ticks::ZERO, "animation.hold")?;
        let spread = self.spread.is_none_or(|spread| spread.time >= Ticks::ZERO);
        check(spread, "animation.spread")?;
        let needs_path = PATHS.contains(&self.preset.as_str());
        let path = match &self.path {
            Some(data) => needs_path && Path::parse(data).is_ok(),
            None => !needs_path,
        };
        check(path, "animation.path")?;
        let travels = self.slot == AnimationSlot::Whole && self.preset == camera::TRAVEL;
        let aimed = self
            .aim
            .is_some_and(|aim| aim.from.is_some() || aim.to.is_some());
        check(
            travels == aimed && travels == self.aim.is_some(),
            "animation.aim",
        )?;
        if self.slot == AnimationSlot::Whole {
            let alone = self.node.is_none() && self.spread.is_none() && self.after.is_none();
            check(alone && self.delay == Ticks::ZERO, "animation.slot")?;
        }
        let hears = SOUND.contains(&self.preset.as_str());
        check(hears == self.listen.is_some(), "animation.listen")
    }

    fn ease(&self) -> Interpolation {
        self.ease.unwrap_or(match self.preset.as_str() {
            _ if self.slot == AnimationSlot::Whole => Interpolation::EaseInOut,
            "pop" => Interpolation::Back {
                overshoot: 1.70158,
                end: CurveEnd::Out,
            },
            "type" => Interpolation::Linear,
            "draw" | "path" | "morph" | "count" | "dive" => Interpolation::EaseInOut,
            _ => Interpolation::Power {
                exponent: 3.0,
                end: CurveEnd::Out,
            },
        })
    }
}

/// Checks the animations of a clip together: ids they name, and what they need to work on.
pub(crate) fn validate(clip: &Clip) -> FieldResult {
    clip.animation_cut.validate()?;
    check(clip.animations.len() <= MAX_ANIMATIONS, "animations")?;
    let mut before: BTreeMap<Id, AnimationSlot> = BTreeMap::new();
    let kinds = Kinds::of(clip);
    let leaves = |slot| slot == AnimationSlot::Out;
    for animation in &clip.animations {
        animation.validate()?;
        if let Some(after) = &animation.after {
            let other = before.get(&after.animation).copied();
            check(
                other.is_some_and(|slot| leaves(slot) == leaves(animation.slot)),
                "animation.after",
            )?;
        }
        before.insert(animation.id, animation.slot);
        kinds.fits(animation)?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Thing {
    Group,
    Text,
    Shape,
    Device,
    Other,
}

/// What the clip and its nodes are, for the animations that work only on some.
pub(crate) struct Kinds {
    clip: Thing,
    nodes: BTreeMap<Id, Thing>,
    scene: bool,
}

impl Kinds {
    pub(crate) fn of(clip: &Clip) -> Kinds {
        let mut nodes = BTreeMap::new();
        if !clip.animations.is_empty()
            && let ClipKind::Graphic(graphic) = &clip.kind
        {
            graphic.visit(&mut |node| {
                let thing = match node.kind {
                    NodeKind::Group { .. } => Thing::Group,
                    NodeKind::Text { .. } => Thing::Text,
                    NodeKind::Image { .. }
                    | NodeKind::Chart { .. }
                    | NodeKind::Particles(_)
                    | NodeKind::Painting { .. } => Thing::Other,
                    NodeKind::Device(_) => Thing::Device,
                    _ => Thing::Shape,
                };
                nodes.insert(node.id, thing);
            });
        }
        let clip_kind = &clip.kind;
        let clip = match clip_kind {
            ClipKind::Graphic(_) => Thing::Group,
            ClipKind::Text(_) => Thing::Text,
            _ => Thing::Other,
        };
        Kinds {
            clip,
            nodes,
            scene: is_scene(clip_kind),
        }
    }

    pub(crate) fn fits(&self, animation: &Animation) -> FieldResult {
        let thing = match &animation.node {
            Some(id) => self.nodes.get(id).copied().ok_or("animation.node")?,
            None => self.clip,
        };
        if let Some(aim) = &animation.aim {
            let mut aims = aim.from.iter().chain(&aim.to);
            let there = aims.all(|id| self.nodes.contains_key(id));
            check(self.scene && there, "animation.aim")?;
        }
        let morphs = animation.preset == "morph";
        let counts = animation.preset == "count";
        let preset = animation.preset.as_str();
        let turns = DEVICE_IN_OUT.contains(&preset) || DEVICE_LOOPS.contains(&preset);
        if let Some(spread) = &animation.spread {
            let children = spread.over == Parts::Children;
            let wanted = match children {
                true => Thing::Group,
                false => Thing::Text,
            };
            let whole = animation.listen.is_some() || morphs || counts || turns;
            return check(thing == wanted && (children || !whole), "animation.spread");
        }
        let fits = (!morphs || thing == Thing::Shape)
            && (!counts || thing == Thing::Text)
            && (!turns || thing == Thing::Device);
        check(fits, "animation.node")
    }
}

/// Whether the camera moves what is in the clip and not the clip.
fn is_scene(kind: &ClipKind) -> bool {
    matches!(kind, ClipKind::Graphic(graphic) if graphic.fit == Fit::Canvas)
}

/// What animations do to a thing at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// Offset as a fraction of the frame's width and height.
    pub shift: [f64; 2],
    /// Offset in canvas pixels, or in the units of a graphic.
    pub along: [f64; 2],
    pub scale: f64,
    /// Clockwise degrees.
    pub rotation: f64,
    pub opacity: f64,
    /// As a fraction of the frame's shorter side.
    pub blur: f64,
    /// From 0 to 1: how strongly it shines beyond its edges.
    pub glow: f64,
    pub wipe: Option<Wipe>,
    /// How much of an outline is drawn, 1 for all of it.
    pub drawn: f64,
    /// The part of its value that every number in a text has reached.
    pub count: f64,
    pub morph: Option<Morph>,
    /// Degrees a device turns and tilts.
    pub turn: [f64; 2],
    /// How far the picture has moved into the screen of a device, 1 when that fills the frame.
    pub dive: f64,
}

/// Shows only the part next to one side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wipe {
    pub from: Side,
    pub shown: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// On the way to the path of an animation, given by its place in [`Clip::animations`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Morph {
    pub animation: usize,
    pub amount: f64,
}

impl Motion {
    pub const REST: Motion = Motion {
        shift: [0.0, 0.0],
        along: [0.0, 0.0],
        scale: 1.0,
        rotation: 0.0,
        opacity: 1.0,
        blur: 0.0,
        glow: 0.0,
        wipe: None,
        drawn: 1.0,
        count: 1.0,
        morph: None,
        turn: [0.0, 0.0],
        dive: 0.0,
    };

    /// Both at once.
    pub fn then(self, other: Motion) -> Motion {
        let add = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
        Motion {
            shift: add(self.shift, other.shift),
            along: add(self.along, other.along),
            scale: self.scale * other.scale,
            rotation: self.rotation + other.rotation,
            opacity: self.opacity * other.opacity,
            blur: self.blur + other.blur,
            glow: self.glow.max(other.glow),
            wipe: match (self.wipe, other.wipe) {
                (Some(a), Some(b)) if a.shown <= b.shown => Some(a),
                (a, b) => b.or(a),
            },
            drawn: self.drawn * other.drawn,
            count: self.count * other.count,
            morph: other.morph.or(self.morph),
            turn: add(self.turn, other.turn),
            dive: self.dive.max(other.dive),
        }
    }

    /// Where the offset is, in units of a frame of this size.
    pub fn offset(&self, frame: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|i| self.shift[i] * frame[i] + self.along[i])
    }
}

/// How loud a clip is at a time after the start of the animated clip, from 0 to 1.
pub type Ears<'e> = &'e dyn Fn(&Listen, Ticks) -> f64;

/// For where there is nothing to hear.
pub const DEAF: Ears<'static> = &|_, _| 0.0;

/// When an animation happens, counted from its side of the clip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    from: i64,
    duration: i64,
    spread: i64,
}

impl Span {
    fn end(self) -> i64 {
        self.from
            .saturating_add(self.duration)
            .saturating_add(self.spread)
    }
}

/// When each animation of a clip would happen if the clip was long enough.
fn laid_out(clip: &Clip) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::with_capacity(clip.animations.len());
    let mut places: BTreeMap<Id, usize> = BTreeMap::new();
    for (index, animation) in clip.animations.iter().enumerate() {
        let base = animation.after.as_ref().and_then(|after| {
            let span = spans[*places.get(&after.animation)?];
            Some(match after.at {
                Mark::Start => span.from,
                Mark::End => span.end(),
            })
        });
        spans.push(Span {
            from: base.unwrap_or(0).saturating_add(animation.delay.0).max(0),
            duration: animation.duration.0.max(1),
            spread: animation.spread.map_or(0, |spread| spread.time.0.max(0)),
        });
        places.insert(animation.id, index);
    }
    spans
}

/// When each animation of a clip happens, how long the clip would be if nothing was cut, and whether
/// the animations had to be shortened.
fn spans(clip: &Clip) -> (Vec<Span>, i64, bool) {
    let mut spans = laid_out(clip);
    let cut = clip.animation_cut;
    let whole = cut
        .head
        .0
        .saturating_add(clip.duration.0)
        .saturating_add(cut.tail.0)
        .max(1);
    let mut longest: BTreeMap<Option<Id>, [i64; 2]> = BTreeMap::new();
    for (animation, span) in clip.animations.iter().zip(&spans) {
        let side = match animation.slot {
            AnimationSlot::In => 0,
            AnimationSlot::Out => 1,
            AnimationSlot::Loop | AnimationSlot::Once | AnimationSlot::Whole => continue,
        };
        let sides = longest.entry(animation.node).or_default();
        sides[side] = sides[side].max(span.end());
    }
    let needed = longest.values().map(|[a, b]| a.saturating_add(*b)).max();
    let needed = needed.filter(|needed| *needed > whole);
    if let Some(needed) = needed {
        let part = |ticks: i64| (i128::from(ticks) * i128::from(whole) / i128::from(needed)) as i64;
        for (animation, span) in clip.animations.iter().zip(&mut spans) {
            span.from = part(span.from);
            span.spread = part(span.spread);
            if animation.slot != AnimationSlot::Loop {
                span.duration = part(span.duration).max(1);
            }
        }
    }
    (spans, whole, needed.is_some())
}

/// The animations of a clip at one moment.
pub struct Motions<'a> {
    animations: &'a [Animation],
    spans: Vec<Span>,
    /// How long the clip would be if nothing was cut away.
    whole: i64,
    /// The moment, counted from the start of that length.
    now: i64,
    rel: Ticks,
    of: BTreeMap<Option<Id>, Vec<usize>>,
    ears: Ears<'a>,
    scene: bool,
}

impl Clip {
    /// Its animations at `rel` after its start.
    pub fn motions<'a>(&'a self, rel: Ticks, ears: Ears<'a>) -> Motions<'a> {
        let (spans, whole, _) = spans(self);
        let mut of: BTreeMap<Option<Id>, Vec<usize>> = BTreeMap::new();
        for (index, animation) in self.animations.iter().enumerate() {
            of.entry(animation.node).or_default().push(index);
        }
        Motions {
            animations: &self.animations,
            spans,
            whole,
            now: rel.0.saturating_add(self.animation_cut.head.0),
            rel,
            of,
            ears,
            scene: is_scene(&self.kind),
        }
    }

    /// When each of its animations happens, after its start and inside its length, all parts of a
    /// spread together. A loop goes on to the end.
    pub fn animation_times(&self) -> Vec<(Ticks, Ticks)> {
        let (spans, whole, _) = spans(self);
        let inside =
            |time: i64| Ticks((time - self.animation_cut.head.0).clamp(0, self.duration.0));
        let times = self.animations.iter().zip(&spans);
        let times = times.map(|(animation, span)| match animation.slot {
            AnimationSlot::In | AnimationSlot::Once => (inside(span.from), inside(span.end())),
            AnimationSlot::Loop => (inside(span.from), self.duration),
            AnimationSlot::Whole => (Ticks::ZERO, self.duration),
            AnimationSlot::Out => (inside(whole - span.end()), inside(whole - span.from)),
        });
        times.collect()
    }

    /// The first animation of the whole clip in this slot.
    pub fn animation(&self, slot: AnimationSlot) -> Option<&Animation> {
        let mut whole = self.animations.iter().filter(|a| a.node.is_none());
        whole.find(|a| a.slot == slot)
    }
}

impl<'a> Motions<'a> {
    /// Nothing moves.
    pub fn rest() -> Motions<'static> {
        Motions {
            animations: &[],
            spans: Vec::new(),
            whole: 1,
            now: 0,
            rel: Ticks::ZERO,
            of: BTreeMap::new(),
            ears: DEAF,
            scene: false,
        }
    }

    /// Leaves out how the clip as a whole comes and goes, for a clip that stands in for the
    /// missing side of a transition.
    pub fn without_ends(mut self) -> Motions<'a> {
        let animations = self.animations;
        if let Some(whole) = self.of.get_mut(&None) {
            whole.retain(|index| {
                !matches!(
                    animations[*index].slot,
                    AnimationSlot::In | AnimationSlot::Out
                )
            });
        }
        self
    }

    fn all(&self, node: Option<Id>) -> impl Iterator<Item = usize> + '_ {
        self.of.get(&node).into_iter().flatten().copied()
    }

    /// Whether a camera moves the topmost nodes of the graphic.
    pub fn films(&self) -> bool {
        self.scene && self.all(None).any(|index| self.is_camera(index))
    }

    fn is_camera(&self, index: usize) -> bool {
        self.animations[index].slot == AnimationSlot::Whole
    }

    /// What a camera move does to the clip as one picture; nothing in a scene.
    pub fn camera_only(&self) -> Motion {
        let moves = self
            .all(None)
            .filter(|index| !self.scene && self.is_camera(*index));
        moves.fold(Motion::REST, |motion, index| {
            motion.then(self.motion(index, 0, 1))
        })
    }

    /// Whether the camera travels to a node, whose place it must know.
    pub(crate) fn travels(&self) -> bool {
        self.scene && self.animations.iter().any(|a| a.aim.is_some())
    }

    /// Where the camera moves of a graphic look. `onto` is the view of a node.
    pub(crate) fn camera(&self, frame: [f64; 2], onto: &dyn Fn(Id) -> Option<View>) -> View {
        if !self.scene {
            return View::REST;
        }
        let moves = self.all(None).filter(|index| self.is_camera(*index));
        moves.fold(View::REST, |view, index| {
            let animation = &self.animations[index];
            let Some(aim) = &animation.aim else {
                return view.then(View::from_motion(&self.motion(index, 0, 1), frame));
            };
            let end = |id: Option<Id>| {
                let there = id.and_then(onto).unwrap_or(View::REST);
                View::REST.toward(there, animation.strength.clamp(0.0, 1.0))
            };
            let part = self.pieces_of(index).through();
            view.then(end(aim.from).toward(end(aim.to), part))
        })
    }

    /// What moves the whole of a node, or of the clip.
    pub fn of(&self, node: Option<Id>) -> Motion {
        let whole = self.all(node).filter(|index| {
            self.animations[*index].spread.is_none() && !(self.scene && self.is_camera(*index))
        });
        whole.fold(Motion::REST, |motion, index| {
            motion.then(self.motion(index, 0, 1))
        })
    }

    /// What moves the child at `index` of `count` because of its group, or of the graphic.
    pub fn child(&self, group: Option<Id>, index: usize, count: usize) -> Motion {
        let children = self.all(group).filter(|animation| {
            let spread = &self.animations[*animation].spread;
            spread.is_some_and(|spread| spread.over == Parts::Children)
        });
        children.fold(Motion::REST, |motion, animation| {
            motion.then(self.motion(animation, index, count))
        })
    }

    /// What moves the letters, words and lines of a text now; nothing while all of them rest.
    pub fn pieces(&self, node: Option<Id>) -> Vec<Pieces<'a>> {
        let letters = self.all(node).filter_map(|index| {
            let pieces = self.pieces_of(index);
            (pieces.over != Parts::Children && !pieces.rests()).then_some(pieces)
        });
        letters.collect()
    }

    /// Whether nothing that is put on the node, or on what is in it, moves anything now.
    pub fn rests(&self, node: Id) -> bool {
        self.all(Some(node))
            .all(|index| self.pieces_of(index).rests())
    }

    /// Whether the children of a group, or of the graphic, stay where they rest.
    pub fn children_rest(&self, group: Option<Id>) -> bool {
        let spread = |index: &usize| self.animations[*index].spread.is_some();
        let mut spread = self.all(group).filter(spread);
        spread.all(|index| self.pieces_of(index).rests())
    }

    fn pieces_of(&self, index: usize) -> Pieces<'a> {
        let animation = &self.animations[index];
        Pieces {
            over: animation
                .spread
                .map_or(Parts::Children, |spread| spread.over),
            animation,
            index,
            span: self.spans[index],
            whole: self.whole,
            now: self.now,
        }
    }

    fn motion(&self, index: usize, part: usize, parts: usize) -> Motion {
        let animation = &self.animations[index];
        if let Some(listen) = &animation.listen {
            let late = rank(animation, part, parts) * self.spans[index].spread as f64;
            let time = Ticks(self.rel.0.saturating_sub(late as i64));
            let begun = self.now >= self.spans[index].from;
            return match begun {
                true => heard(animation, (self.ears)(listen, time)),
                false => Motion::REST,
            };
        }
        self.pieces_of(index).motion(part, parts)
    }
}

/// An animation whose parts are only known where the text is laid out.
#[derive(Debug, Clone, PartialEq)]
pub struct Pieces<'a> {
    pub over: Parts,
    animation: &'a Animation,
    index: usize,
    span: Span,
    whole: i64,
    now: i64,
}

impl Pieces<'_> {
    /// The time since the animation began, on its own side of the clip.
    fn elapsed(&self, now: i64) -> i64 {
        match self.animation.slot {
            AnimationSlot::Out => self.whole.saturating_sub(now),
            _ => now,
        }
        .saturating_sub(self.span.from)
    }

    fn rests(&self) -> bool {
        let elapsed = self.elapsed(self.now);
        let over = elapsed >= self.span.duration.saturating_add(self.span.spread);
        match self.animation.slot {
            AnimationSlot::In | AnimationSlot::Out => over,
            AnimationSlot::Once => over || elapsed <= 0,
            AnimationSlot::Loop => elapsed <= 0,
            AnimationSlot::Whole => false,
        }
    }

    /// How far a move over the whole clip is, from 0 to 1 and eased.
    fn through(&self) -> f64 {
        let hold = self.animation.hold.0.max(1);
        let posed = self.now - self.now.rem_euclid(hold);
        let part = posed as f64 / self.whole as f64;
        let ease = self.animation.ease();
        ease.progress_over(part.clamp(0.0, 1.0), Ticks(self.whole))
    }

    /// What moves the part at `index` of `count`.
    pub fn motion(&self, index: usize, count: usize) -> Motion {
        let (a, span) = (self.animation, self.span);
        if a.slot == AnimationSlot::Whole {
            let now = self.now.clamp(0, self.whole);
            let seconds = |ticks: i64| ticks as f64 / TICKS_PER_SECOND as f64;
            let ends = [seconds(now), seconds(self.whole - now)];
            return camera::motion(&a.preset, self.through(), ends, a.strength, a.seed);
        }
        let late = (rank(a, index, count) * span.spread as f64) as i64;
        let duration = span.duration;
        let real = self.elapsed(self.now).saturating_sub(late);
        let posed = match a.hold.0 {
            hold if hold > 0 => {
                let pose = self.now - self.now.rem_euclid(hold);
                self.elapsed(pose).saturating_sub(late)
            }
            _ => real,
        };
        let part = |ticks: i64| ticks as f64 / duration as f64;
        let progress = |ticks: i64| a.ease().progress_over(part(ticks), Ticks(duration));
        match a.slot {
            AnimationSlot::In | AnimationSlot::Out => {
                if real >= duration {
                    return Motion::REST;
                }
                let away = 1.0 - progress(posed.clamp(0, duration));
                self.away(away, posed > 0)
            }
            AnimationSlot::Once => {
                if real <= 0 || real >= duration {
                    return Motion::REST;
                }
                self.once(part(posed.clamp(0, duration)), progress(posed))
            }
            AnimationSlot::Loop => {
                if real < 0 {
                    return Motion::REST;
                }
                let posed = posed.max(0);
                self.round(part(posed.rem_euclid(duration)), part(posed), index)
            }
            AnimationSlot::Whole => Motion::REST,
        }
    }
}

/// When a part begins, from 0 for the first ones to 1 for the last ones.
fn rank(animation: &Animation, index: usize, count: usize) -> f64 {
    let Some(spread) = animation.spread.filter(|_| count > 1) else {
        return 0.0;
    };
    let last = count - 1;
    let index = index.min(last);
    // From the middle, which lies between two parts when their number is even.
    let from_middle = (2 * index).abs_diff(last);
    let nearest = last % 2;
    let place = |i: usize, of: usize| i as f64 / of.max(1) as f64;
    match spread.from {
        Order::First => place(index, last),
        Order::Last => place(last - index, last),
        Order::Center => place(from_middle - nearest, last - nearest),
        Order::Edges => place(last - from_middle, last - nearest),
        Order::Random => {
            let salt = u64::from(animation.seed) << 32;
            let own = hash(salt ^ index as u64);
            let earlier = |i: &usize| {
                let other = hash(salt ^ *i as u64);
                (other, *i) < (own, index)
            };
            place((0..count).filter(earlier).count(), last)
        }
    }
}

/// SplitMix64's output step.
pub(crate) fn hash(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Divides the animations between the halves of a clip that is cut at `offset`, so that every
/// frame stays what it was. What does not happen in a half is left out of it.
pub(crate) fn split(clip: &Clip, offset: Ticks) -> [(Vec<Animation>, Cut); 2] {
    let (spans, whole, shortened) = spans(clip);
    let head = clip.animation_cut.head.0;
    let at = head.saturating_add(offset.0);
    let mut halves = [(Vec::new(), Cut::default()), (Vec::new(), Cut::default())];
    let mut kept = [Vec::new(), Vec::new()];
    for (animation, span) in clip.animations.iter().zip(&spans) {
        let (begins, ends) = match animation.slot {
            AnimationSlot::Out => (whole - span.end(), i64::MAX),
            AnimationSlot::In => (i64::MIN, span.end()),
            AnimationSlot::Once => (span.from, span.end()),
            AnimationSlot::Loop => (span.from, i64::MAX),
            AnimationSlot::Whole => (i64::MIN, i64::MAX),
        };
        let needs = [begins < at, ends > at];
        for half in [0, 1] {
            if !needs[half] {
                continue;
            }
            let gone = animation
                .after
                .is_some_and(|after| !kept[half].contains(&after.animation));
            let mut part = Animation {
                duration: Ticks(span.duration),
                ..animation.clone()
            };
            if let Some(spread) = &mut part.spread {
                spread.time = Ticks(span.spread);
            }
            // Counted from the clip instead of from one that is gone or was squeezed.
            if gone || shortened {
                (part.after, part.delay) = (None, Ticks(span.from));
            }
            kept[half].push(animation.id);
            halves[half].0.push(part);
            let cut = &mut halves[half].1;
            match (half, animation.slot) {
                (0, AnimationSlot::Loop) => {}
                (0, AnimationSlot::Out) => cut.tail = Ticks(whole - at),
                (0, _) if ends > at => cut.tail = Ticks(whole - at),
                (1, AnimationSlot::Out) if begins >= at => {}
                (1, _) => cut.head = Ticks(at),
                _ => {}
            }
        }
    }
    // The edges that this cut did not make.
    if !halves[0].0.is_empty() {
        halves[0].1.head = clip.animation_cut.head;
    }
    if !halves[1].0.is_empty() {
        halves[1].1.tail = clip.animation_cut.tail;
    }
    halves
}
