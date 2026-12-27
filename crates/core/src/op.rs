//! The operation vocabulary: every change to a project is one [`Operation`], applied by
//! [`crate::apply::apply`], which returns its inverse and a [`ChangeSet`].
//!
//! Operations are plain serializable data so the GUI, the CLI, scripts, journals and templates all
//! speak the same language. Ids are allocated sequentially from [`crate::Project::next_id`]; the
//! ids an operation created are reported in [`Applied::created`]. Inside a `Batch` the n-th
//! allocation receives `next_id + n`, so a batch can refer to what its earlier steps created.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::brand::Brand;
use crate::brief::Brief;
use crate::camera::Camera;
use crate::canvas::{Background, Canvas, ColorSettings};
use crate::caption::Captions;
use crate::caption::{CaptionStyle, Cue};
use crate::clip::{ClipKind, SourceColor};
use crate::color::Rgba;
use crate::credit::Credit;
use crate::effects::ParamValue;
use crate::graphic::control::Control;
use crate::graphic::device::Device;
use crate::graphic::{Fit, Graphic, Node};
use crate::keyframe::{Interpolation, KeyValue, KeyframeError};
use crate::motion::{Animation, AnimationPreset, AnimationSlot};
use crate::pin::Pin;
use crate::project::{
    Asset, AssetKind, Group, Id, LutColors, Made, Marker, ProjectError, ProjectKind, Track,
    TrackKind,
};
use crate::property::PropertyPath;
use crate::rational::Rational;
use crate::speed::{SpeedCurve, SpeedError};
use crate::still::Still;
use crate::teleprompter::Teleprompter;
use crate::template::Template;
use crate::text::TextContent;
use crate::time::{Ticks, TimeError};
use crate::visual::{
    Adjustments, BlendMode, ChromaKey, CropRect, Filter, Mask, Transform, Transition,
};

/// The most operations one `Batch` may hold, and how deep batches may nest.
pub const MAX_BATCH: usize = 10_000;
pub const MAX_BATCH_DEPTH: usize = 4;

/// Which end of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// The start of the clip (transition-in).
    Head,
    /// The end of the clip (transition-out).
    Tail,
}

/// A track's on/off switch. Locked and muted fit any track; hidden is for picture tracks (an
/// audio track is never drawn) and solo for audio tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSwitch {
    Locked,
    Muted,
    Hidden,
    Solo,
}
/// One recorded sample of a motion track: the attached clip's transform at `time`, relative to
/// the clip's start exactly like a keyframe. Analysis front ends compute these with the
/// classical tracker (`reframe-ai`); the op only stores and validates them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackKey {
    pub time: Ticks,
    pub position_x: f64,
    pub position_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    /// Clockwise degrees.
    pub rotation: f64,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OpError {
    #[error("clip {0} does not exist")]
    MissingClip(Id),
    #[error("track {0} does not exist")]
    MissingTrack(Id),
    #[error("asset {0} does not exist")]
    MissingAsset(Id),
    #[error("marker {0} does not exist")]
    MissingMarker(Id),
    #[error("note {0} does not exist")]
    MissingPin(Id),
    #[error("there is no still {0}")]
    MissingStill(Id),
    #[error("a still does not move")]
    StillMoves,
    #[error("caption cue {0} does not exist")]
    MissingCue(Id),
    #[error("clip {clip} has no effect {uid}")]
    MissingEffect { clip: Id, uid: Id },
    #[error("clip {0} is not a graphic")]
    NotAGraphic(Id),
    #[error("clip {0} is not a page")]
    NotAPage(Id),
    #[error("the page is not shown: {0}")]
    BadPage(String),
    #[error("the page has no element with the id {0:?}")]
    MissingElement(String),
    #[error("the graphic has no node {0}")]
    MissingNode(Id),
    #[error("node {0} is not a group")]
    NotAGroup(Id),
    #[error("the node cannot be changed: {0}")]
    BadNode(String),
    #[error("the graphic has no control {0:?}")]
    MissingControl(String),
    #[error("control {name:?}: {why}")]
    BadControl { name: String, why: String },
    #[error("clip {clip} has no animation {animation}")]
    MissingAnimation { clip: Id, animation: Id },
    #[error("the animation cannot be changed: {0}")]
    BadAnimation(String),
    #[error("the main track cannot be added, removed or reordered")]
    MainTrack,
    #[error("track {0} is locked")]
    TrackLocked(Id),
    #[error("clip {clip} would overlap clip {other} on track {track}")]
    Overlap { track: Id, clip: Id, other: Id },
    #[error(
        "clip {0} is linked to or grouped with this one and held in place by the main track: move that clip instead, unlink it, or move this one alone"
    )]
    HeldByMain(Id),
    #[error(
        "clip {0} cannot be linked: linked clips play video or sound at the same time and speed, at most one of them on the main track"
    )]
    CannotLink(Id),
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("an asset with path {0:?} already exists")]
    DuplicateAsset(String),
    #[error(
        "an operation batch holds at most {MAX_BATCH} operations and nests {MAX_BATCH_DEPTH} deep"
    )]
    BatchTooLarge,
    #[error("the patch does not match the project it is applied to")]
    BadPatch,
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Time(#[from] TimeError),
    #[error(transparent)]
    Speed(#[from] SpeedError),
    #[error(transparent)]
    Keyframe(#[from] KeyframeError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    // ---- assets ----
    /// Register a media file already inside the project's `media/` folder.
    ImportAsset {
        kind: AssetKind,
        path: String,
        /// Set when a service generated the file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made: Option<Made>,
    },
    /// Says whose work a file is; without `credit` nobody knows.
    SetCredit {
        asset: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credit: Option<Credit>,
    },
    /// Fails while any clip, LUT slot or background still uses the asset.
    RemoveAsset {
        asset: Id,
    },

    // ---- tracks ----
    /// Add an overlay or audio track. `index` is its position within that group (overlays are
    /// listed top to bottom); `None` puts overlays on top and audio last.
    AddTrack {
        kind: TrackKind,
        #[serde(default)]
        index: Option<usize>,
    },
    RemoveTrack {
        track: Id,
    },
    ReorderTrack {
        track: Id,
        index: usize,
    },
    /// Main-track magnet: while on, the main track stays gapless and inserts ripple.
    SetMagnet {
        on: bool,
    },
    /// One on/off switch of a track: locked, muted, hidden or solo.
    SetTrackSwitch {
        track: Id,
        switch: TrackSwitch,
        on: bool,
    },

    // ---- clip structure ----
    AddClip {
        track: Id,
        kind: ClipKind,
        start: Ticks,
        duration: Ticks,
        #[serde(default)]
        trim_in: Ticks,
    },
    MoveClip {
        clip: Id,
        track: Id,
        start: Ticks,
    },
    /// Move one edge by `delta` ticks (positive moves it later). `ripple` shifts the clips after
    /// it; on a magnetic main track that always happens.
    TrimClip {
        clip: Id,
        edge: Edge,
        delta: Ticks,
        #[serde(default)]
        ripple: bool,
    },
    /// Cut at an absolute timeline time strictly inside the clip.
    SplitClip {
        clip: Id,
        at: Ticks,
    },
    DeleteClip {
        clip: Id,
        #[serde(default)]
        ripple: bool,
    },
    DuplicateClip {
        clip: Id,
        #[serde(default)]
        track: Option<Id>,
        #[serde(default)]
        start: Option<Ticks>,
    },

    // ---- look ----
    SetTransform {
        clip: Id,
        transform: Transform,
    },
    SetOpacity {
        clip: Id,
        opacity: f64,
    },
    SetBlend {
        clip: Id,
        blend: BlendMode,
    },
    SetCrop {
        clip: Id,
        crop: CropRect,
    },
    SetMask {
        clip: Id,
        #[serde(default)]
        mask: Option<Mask>,
    },
    SetChromaKey {
        clip: Id,
        #[serde(default)]
        chroma_key: Option<ChromaKey>,
    },
    SetSourceColor {
        clip: Id,
        source_color: SourceColor,
    },
    /// How long the shutter is open, 0 to 1 frame.
    SetMotionBlur {
        clip: Id,
        shutter: f64,
    },
    SetAdjustment {
        clip: Id,
        adjustments: Adjustments,
    },
    SetFilter {
        clip: Id,
        #[serde(default)]
        filter: Option<Filter>,
    },
    SetLut {
        clip: Id,
        #[serde(default)]
        lut: Option<Id>,
    },
    /// What the LUT expects and gives, for every clip that uses it.
    SetLutColors {
        asset: Id,
        colors: LutColors,
    },
    SetTransition {
        clip: Id,
        edge: Edge,
        #[serde(default)]
        transition: Option<Transition>,
    },
    /// How the clip as a whole comes, goes or moves: one preset per slot, in place of what is there.
    SetAnimation {
        clip: Id,
        slot: AnimationSlot,
        #[serde(default)]
        animation: Option<AnimationPreset>,
    },
    /// Adds to what is there. Ids in the list only tell its members apart, for `after`.
    AddAnimations {
        clip: Id,
        animations: Vec<Animation>,
    },
    /// Changes the fields that are named, as in the project file; `null` returns one to its
    /// default.
    UpdateAnimation {
        clip: Id,
        animation: Id,
        changes: serde_json::Map<String, serde_json::Value>,
    },
    RemoveAnimation {
        clip: Id,
        animation: Id,
    },
    /// Replaces one animation, or all that can be, by keyframes that look the same.
    AnimationsToKeyframes {
        clip: Id,
        #[serde(default)]
        animation: Option<Id>,
    },

    // ---- speed ----
    /// A constant rate; the clip keeps its source range, so its timeline length follows.
    SetSpeed {
        clip: Id,
        rate: Rational,
    },
    SetSpeedCurve {
        clip: Id,
        #[serde(default)]
        curve: Option<SpeedCurve>,
    },
    Reverse {
        clip: Id,
        reverse: bool,
    },
    /// Hold the frame at timeline time `at` for `duration`, splitting the clip around it.
    Freeze {
        clip: Id,
        at: Ticks,
        duration: Ticks,
    },

    // ---- effects ----
    AddEffect {
        clip: Id,
        id: String,
        #[serde(default)]
        params: BTreeMap<String, ParamValue>,
        #[serde(default)]
        index: Option<usize>,
    },
    RemoveEffect {
        clip: Id,
        uid: Id,
    },
    UpdateEffect {
        clip: Id,
        uid: Id,
        #[serde(default)]
        params: Option<BTreeMap<String, ParamValue>>,
        #[serde(default)]
        enabled: Option<bool>,
    },
    ReorderEffect {
        clip: Id,
        uid: Id,
        index: usize,
    },

    // ---- keyframes ----
    /// Set (or replace) a key; `time` is relative to the clip's start.
    SetKeyframe {
        clip: Id,
        path: PropertyPath,
        time: Ticks,
        value: KeyValue,
        #[serde(default = "linear")]
        interpolation: Interpolation,
    },
    RemoveKeyframe {
        clip: Id,
        path: PropertyPath,
        time: Ticks,
    },
    /// Attach a motion track to a text or sticker clip: replace the clip's position/scale/
    /// rotation keyframes with `keys`, one undo step. Empty `keys` detaches the track again.
    AttachTrack {
        clip: Id,
        keys: Vec<TrackKey>,
    },

    // ---- text and stickers ----
    AddText {
        track: Id,
        content: TextContent,
        start: Ticks,
        duration: Ticks,
    },
    UpdateText {
        clip: Id,
        content: TextContent,
    },
    AddSticker {
        track: Id,
        asset: Id,
        start: Ticks,
        duration: Ticks,
    },

    // ---- graphics ----
    // A graphic clip is made by `AddClip`. The ids in the nodes it brings only tell them apart; the
    // project gives them new ones, each node before its children.
    /// Adds a node, with what is in it, on top of the others or at `index` from the bottom.
    AddNode {
        clip: Id,
        /// The group it goes into; absent for the graphic itself.
        #[serde(default)]
        parent: Option<Id>,
        #[serde(default)]
        index: Option<usize>,
        node: Box<Node>,
    },
    /// Changes the fields that are named, as in the project file; `null` returns one to its
    /// default. Objects are changed field by field too, unless their `type` is another.
    UpdateNode {
        clip: Id,
        node: Id,
        changes: serde_json::Map<String, serde_json::Value>,
    },
    /// Puts a node elsewhere in the tree: another order, another group.
    MoveNode {
        clip: Id,
        node: Id,
        #[serde(default)]
        parent: Option<Id>,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Puts several nodes elsewhere at once, one above the other in this order. What hangs on another
    /// one of them, such as a mark, goes along; one by one it would be lost on the way.
    MoveNodes {
        clip: Id,
        nodes: Vec<Id>,
        #[serde(default)]
        parent: Option<Id>,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Deletes a node with everything in it and its keyframes.
    DeleteNode {
        clip: Id,
        node: Id,
    },
    /// The size a graphic is designed for. The nodes keep their places.
    SetGraphicSize {
        clip: Id,
        width: f64,
        height: f64,
        #[serde(default)]
        fit: Option<Fit>,
    },
    /// Where the camera of a graphic looks. Animations move it from there.
    SetGraphicCamera {
        clip: Id,
        camera: Camera,
    },
    /// Puts what a clip shows on the screen of a device: a video, a photo, a sticker, a text or a
    /// graphic. The clip becomes a graphic; what `device` has on its screen does not count.
    PutOnDevice {
        clip: Id,
        #[serde(default)]
        device: Device,
    },
    /// Turns a text, picture sticker or photo clip into a graphic that looks the same.
    ConvertToGraphic {
        clip: Id,
    },

    // ---- markers ----
    AddMarker {
        time: Ticks,
        label: String,
        #[serde(default = "marker_color")]
        color: Rgba,
        /// Keep its place on the main-track clip under it.
        #[serde(default)]
        follow: bool,
    },
    MoveMarker {
        marker: Id,
        time: Ticks,
    },
    RemoveMarker {
        marker: Id,
    },

    // ---- notes on the picture ----
    /// Adds a note. Its id does not count; the project gives it one.
    AddPin {
        pin: Box<Pin>,
    },
    /// Puts this in the place of the note with the same id.
    SetPin {
        pin: Box<Pin>,
    },
    RemovePin {
        pin: Id,
    },

    // ---- stills ----
    /// Adds a still. Its ids do not count; the project gives it new ones, so that a still can be
    /// copied with another size.
    AddStill {
        still: Box<Still>,
    },
    /// Puts this in the place of the still with the same id.
    SetStill {
        still: Box<Still>,
    },
    RemoveStill {
        still: Id,
    },
    MoveStill {
        still: Id,
        index: usize,
    },

    // ---- project ----
    SetCanvas {
        canvas: Canvas,
    },
    SetBackground {
        background: Background,
    },
    /// Changes how the colours of the whole project are calculated. No clip is touched, so undo and
    /// a second change bring back the look exactly.
    SetColor {
        color: ColorSettings,
    },
    RenameProject {
        name: String,
    },

    // ---- audio ----
    SetAudioProps {
        clip: Id,
        audio: crate::audio::AudioProps,
    },
    SetSmartProcessing {
        clip: Id,
        stabilization: Option<crate::clip::Stabilization>,
        deflicker: Option<crate::clip::Deflicker>,
        slowmo: bool,
        cutout: bool,
    },
    /// Copy a video clip's sound to an audio-track clip and mute the original.
    ExtractAudio {
        clip: Id,
        #[serde(default)]
        track: Option<Id>,
    },

    // ---- compounds ----
    /// Group clips of one track into a compound clip holding them as a nested timeline.
    CreateCompound {
        clips: Vec<Id>,
    },
    /// Dissolve a compound back into its clips (the compound's own styling is dropped).
    Ungroup {
        clip: Id,
    },

    // ---- captions ----
    // The times of a cue that belongs to clips are in the source of those clips; see
    // [`crate::caption::CaptionSet`].
    /// Adds cues in timeline time. `replace` first removes every caption, those of clips too.
    ImportCaptions {
        cues: Vec<Cue>,
        #[serde(default)]
        replace: bool,
    },
    AddCue {
        cue: Cue,
    },
    /// Replace the cue with the same id.
    UpdateCue {
        cue: Cue,
    },
    RemoveCue {
        cue: Id,
    },
    SplitCue {
        cue: Id,
        at: Ticks,
    },
    MergeCues {
        first: Id,
        second: Id,
    },
    StyleCues {
        cues: Vec<Id>,
        #[serde(default)]
        style: Option<CaptionStyle>,
    },
    /// Gives media clips that play one asset the captions `cues`, in source time. They take the
    /// place of what the clips had in the same lanes; other lanes stay.
    CaptionClips {
        clips: Vec<Id>,
        cues: Vec<Cue>,
    },
    /// Moves timeline cues into a media clip, each where it is heard now. A cue outside the clip is
    /// refused.
    AttachCues {
        clip: Id,
        cues: Vec<Id>,
    },
    /// Turns the captions a clip shows into timeline cues and takes them from the clip.
    ReleaseCaptions {
        clip: Id,
    },

    // ---- clips that belong together ----
    /// Keeps two or more clips in sync from now on, as they are placed now. Every edit of one that
    /// changes its time is made to all of them.
    LinkClips {
        clips: Vec<Id>,
    },
    UnlinkClips {
        clips: Vec<Id>,
    },
    /// Moves the clips linked to `clip` so that they play in sync again.
    SyncLink {
        clip: Id,
    },
    /// Groups clips so that moving one moves all. A group inside `clips` stays one, inside the new.
    GroupClips {
        clips: Vec<Id>,
        #[serde(default)]
        name: Option<String>,
    },
    ReleaseGroup {
        group: Id,
    },
    /// Whether a clip or marker keeps its place on the main-track clip under it.
    SetFollow {
        item: Id,
        on: bool,
    },
    /// A batch that edits only the clips it names, not those linked to them or grouped with them.
    Alone {
        ops: Vec<Operation>,
    },

    // ---- teleprompter ----
    /// Sets the presenter's script and scroll settings (an empty script clears the prompter).
    SetTeleprompter {
        teleprompter: Teleprompter,
    },
    /// Says what is shown first when the project is opened.
    SetProjectKind {
        kind: ProjectKind,
    },
    /// Sets what the video is for. Whoever builds it goes by [`Brief::change`].
    SetBrief {
        brief: Box<Brief>,
    },
    /// Gives the project a brand kit, or takes it away. Everything with a role follows; without a
    /// kit it stays as it looks.
    SetBrand {
        #[serde(default)]
        brand: Option<Box<Brand>>,
    },

    // ---- composition ----
    /// A graphic clip from a template, with its controls set to `values`.
    AddTemplate {
        track: Id,
        start: Ticks,
        #[serde(default)]
        duration: Option<Ticks>,
        template: Box<Template>,
        #[serde(default)]
        values: BTreeMap<String, serde_json::Value>,
    },
    /// Puts another page in the place of this one. The clip keeps its place, its length and its
    /// looks.
    SetPage {
        clip: Id,
        html: String,
        #[serde(default)]
        fit: Option<Fit>,
    },
    /// Puts HTML in the place of one element of a page, by its `id`. Nothing takes it away.
    SetPageElement {
        clip: Id,
        element: String,
        html: String,
    },
    /// Shows another picture wherever a page shows `old`.
    SetPagePicture {
        clip: Id,
        old: Id,
        new: Id,
    },
    /// Puts a graphic in the place of a page: what it is made of, each thing on its own. The clip keeps
    /// its place, its length and its looks. The nodes get ids of the project.
    PageToGraphic {
        clip: Id,
        graphic: Box<Graphic>,
    },
    /// Changes what a control of a graphic points at, or a text or CSS variable of a page, and
    /// nothing else.
    SetControl {
        clip: Id,
        name: String,
        value: serde_json::Value,
    },
    /// Says what of a graphic is meant to be changed. Without any it is a plain graphic.
    SetControls {
        clip: Id,
        controls: Vec<Control>,
    },
    /// All of `ops` or none; one undo step.
    Batch {
        ops: Vec<Operation>,
    },
    /// The inverse of any other operation: put back the recorded parts of the project.
    Restore {
        patch: Box<Patch>,
    },
}

fn marker_color() -> Rgba {
    Rgba::GREEN
}

fn linear() -> Interpolation {
    Interpolation::Linear
}

impl Operation {
    /// The clip whose time this operation changes, when clips linked to it change with it. Moves
    /// are not among them: those are settled by position.
    pub(crate) fn retimed_clip(&self) -> Option<Id> {
        match self {
            Operation::TrimClip { clip, .. }
            | Operation::SplitClip { clip, .. }
            | Operation::DeleteClip { clip, .. }
            | Operation::DuplicateClip { clip, .. }
            | Operation::SetSpeed { clip, .. }
            | Operation::SetSpeedCurve { clip, .. }
            | Operation::Reverse { clip, .. }
            | Operation::Freeze { clip, .. } => Some(*clip),
            _ => None,
        }
    }

    pub(crate) fn changes_speed(&self) -> bool {
        matches!(
            self,
            Operation::SetSpeed { .. }
                | Operation::SetSpeedCurve { .. }
                | Operation::Reverse { .. }
        )
    }

    /// The snake_case operation name (the `op` tag).
    pub fn name(&self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::Object(map)) => map
                .get("op")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown")
                .to_owned(),
            _ => "unknown".to_owned(),
        }
    }
}

/// What a kind of change touched; the engine uses this to decide what to re-render or re-decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Assets,
    TrackStructure,
    TrackSwitches,
    Clips,
    Canvas,
    Markers,
    Pins,
    Stills,
    Captions,
    Meta,
    Magnet,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSet {
    /// Tracks added, removed, reordered, switched (lock, mute, hide, solo) or whose clips changed.
    pub tracks: Vec<Id>,
    /// Clips added, removed or changed in any way (including moves).
    pub clips: Vec<Id>,
    /// The timeline span `[start, end)` whose picture or sound may differ; `None` if no timeline
    /// content changed.
    pub time_range: Option<(Ticks, Ticks)>,
    pub kinds: Vec<ChangeKind>,
}

impl ChangeSet {
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// Fold `later` into `self` (used when history coalesces a gesture).
    pub fn merge(&mut self, later: &ChangeSet) {
        for id in &later.tracks {
            if !self.tracks.contains(id) {
                self.tracks.push(*id);
            }
        }
        for id in &later.clips {
            if !self.clips.contains(id) {
                self.clips.push(*id);
            }
        }
        self.time_range = match (self.time_range, later.time_range) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (a, b) => a.or(b),
        };
        for kind in &later.kinds {
            if !self.kinds.contains(kind) {
                self.kinds.push(*kind);
            }
        }
        self.kinds.sort();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// Applying this returns the project to its state before the operation.
    pub inverse: Operation,
    pub changes: ChangeSet,
    /// Ids allocated by the operation, in allocation order.
    pub created: Vec<Id>,
}

/// The order of overlay and audio tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub overlay: Vec<Id>,
    pub audio: Vec<Id>,
}

/// A track as it was: `None` means the track did not exist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackPatch {
    pub id: Id,
    pub track: Option<Track>,
}

/// The previous value of every part of a project an operation changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ProjectKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Canvas>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<Asset>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers: Option<Vec<Marker>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<Vec<Pin>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stills: Option<Vec<Still>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<Captions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<Group>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teleprompter: Option<Teleprompter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<Brief>,
    /// `null` is a project without a kit; absent, the kit did not change.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub brand: Option<Option<Box<Brand>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnet: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackPatch>,
    pub next_id: u64,
}

/// Reads a value that may be `null` and is there.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

impl Patch {
    /// A rough size, for history memory bounds: clips held plus one.
    pub fn weight(&self) -> usize {
        1 + self
            .tracks
            .iter()
            .filter_map(|t| t.track.as_ref())
            .map(|t| t.clips.len())
            .sum::<usize>()
    }

    /// Extends this patch, which undoes an earlier operation, so that it also undoes the operation
    /// `later` reverses. Parts both recorded keep this patch's value, the older one; only parts
    /// new to this patch are copied.
    pub fn absorb(&mut self, later: &Patch) {
        fn keep_older<T: Clone>(older: &mut Option<T>, later: &Option<T>) {
            if older.is_none() {
                older.clone_from(later);
            }
        }
        let Patch {
            name,
            kind,
            canvas,
            assets,
            markers,
            pins,
            stills,
            captions,
            groups,
            teleprompter,
            brief,
            brand,
            magnet,
            layout,
            tracks,
            next_id: _,
        } = later;
        keep_older(&mut self.name, name);
        keep_older(&mut self.kind, kind);
        keep_older(&mut self.canvas, canvas);
        keep_older(&mut self.assets, assets);
        keep_older(&mut self.markers, markers);
        keep_older(&mut self.pins, pins);
        keep_older(&mut self.stills, stills);
        keep_older(&mut self.captions, captions);
        keep_older(&mut self.groups, groups);
        keep_older(&mut self.teleprompter, teleprompter);
        keep_older(&mut self.brief, brief);
        keep_older(&mut self.brand, brand);
        keep_older(&mut self.magnet, magnet);
        keep_older(&mut self.layout, layout);
        for entry in tracks {
            if self.tracks.iter().all(|known| known.id != entry.id) {
                self.tracks.push(entry.clone());
            }
        }
    }
}
