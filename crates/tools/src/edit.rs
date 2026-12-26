//! The edits an agent can write. Every edit names its clips, so nothing depends on what the user
//! has selected or where the playhead is. Doc comments here are what the model reads.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::time::Time;

/// The number of a clip, track, media file, caption, marker or effect, or `"$name"` for something
/// an earlier edit of the same batch made with `as`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(
    untagged,
    expecting = "expected a number, or a name such as \"$title\" that an earlier edit of this batch gave with `as`"
)]
pub enum Ref {
    Id(u64),
    Name(String),
}

impl JsonSchema for Ref {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Ref".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "anyOf": [{ "type": "integer" }, { "type": "string" }] })
    }
}

/// A property's value: a number, a switch, or text (also colours, as `#rrggbb`).
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected a number, true or false, or text")]
#[schemars(inline)]
pub enum Setting {
    On(bool),
    Number(f64),
    Text(String),
}

impl From<&Setting> for serde_json::Value {
    fn from(setting: &Setting) -> serde_json::Value {
        match setting {
            Setting::On(on) => (*on).into(),
            Setting::Number(number) => (*number).into(),
            Setting::Text(text) => text.as_str().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Change {
    pub property: String,
    pub value: Setting,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct ControlValue {
    pub control: String,
    /// A picture is the number of a media item
    pub value: Given,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "expected a number, true or false, text, or a list of texts"
)]
#[schemars(inline)]
pub enum Given {
    Switch(bool),
    // Before `Number`: the number of a media item is whole.
    Whole(i64),
    Number(f64),
    Text(String),
    Lines(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Key {
    /// Timeline time
    pub at: Time,
    pub value: Setting,
    /// How it moves on to the next key; linear by default
    pub ease: Option<Ease>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Ease {
    Linear,
    Hold,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Layer {
    /// One after the other; the base of the video
    Main,
    /// On top of the main track
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum NewTrack {
    Overlay,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Side {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Slot {
    In,
    Out,
    Loop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ChartKind {
    Bar,
    Line,
    Area,
    Donut,
    Progress,
    Number,
    Table,
    Scatter,
    Race,
}

/// A point of a colour curve, both from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct StillWords {
    pub node: String,
    pub text: String,
}

/// One edit. `do` says which.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(inline)]
pub enum AgentEdit {
    // ---- placing ----
    /// Place a media file. Without `at` it goes to the end of the main track, sounds to the start
    AddMedia {
        media: Ref,
        at: Option<Time>,
        /// Use only this part of the file, in its own time
        from: Option<Time>,
        to: Option<Time>,
        /// Where a picture goes; main by default
        layer: Option<Layer>,
        track: Option<Ref>,
        r#as: Option<String>,
    },
    /// Text on top of the picture
    AddText {
        text: String,
        at: Time,
        duration: Option<Time>,
        /// From `list_catalog` text_presets
        preset: Option<String>,
        /// `text.*` and other clip properties to set at once
        changes: Option<Vec<Change>>,
        track: Option<Ref>,
        r#as: Option<String>,
    },
    /// A chart that keeps its numbers. `data` is a table as CSV: names of the series in the first row, labels in the first column
    AddChart {
        data: String,
        kind: ChartKind,
        title: Option<String>,
        /// Where the numbers are from
        source: Option<String>,
        at: Time,
        duration: Option<Time>,
        r#as: Option<String>,
    },
    /// Changes a chart
    SetChart {
        clip: Ref,
        data: Option<String>,
        kind: Option<ChartKind>,
        title: Option<String>,
        source: Option<String>,
        /// Writes the numbers beside what they belong to
        values: Option<bool>,
        stacked: Option<bool>,
        horizontal: Option<bool>,
    },
    /// A finished graphic (`list_catalog` templates). `values` sets its controls; points of a list are an array. For a control marked
    /// `fact` use what the user or the project says, or ask
    AddTemplate {
        template: String,
        #[serde(default)]
        values: Vec<ControlValue>,
        at: Time,
        duration: Option<Time>,
        r#as: Option<String>,
    },
    /// Changes controls of a graphic (`get_clips` shows them)
    SetControls {
        clip: Ref,
        values: Vec<ControlValue>,
    },
    /// An image or video as a sticker
    AddSticker {
        media: Ref,
        at: Time,
        duration: Option<Time>,
        track: Option<Ref>,
        r#as: Option<String>,
    },
    /// An icon, shape, sticker, background, music or sound of `list_catalog` library, by its `key`. A background goes to the end of the main track
    AddFromLibrary {
        key: String,
        at: Time,
        colors: Option<Vec<String>>,
        r#as: Option<String>,
    },
    // ---- cutting and moving ----
    /// Cut away a part of the whole timeline and close the gap
    RemoveRange {
        from: Time,
        to: Time,
    },
    /// Cut a clip in two; `as` names the later part
    Split {
        clip: Ref,
        at: Time,
        r#as: Option<String>,
    },
    /// Shorten or lengthen a clip: its first and last moment, in timeline time
    Trim {
        clip: Ref,
        start: Option<Time>,
        end: Option<Time>,
        /// Shift the clips after it (always so on a magnetic main track)
        ripple: Option<bool>,
        /// Leave linked and grouped clips as they are
        alone: Option<bool>,
    },
    /// `ripple` closes the gap (always so on a magnetic main track)
    Delete {
        clips: Vec<Ref>,
        ripple: Option<bool>,
        alone: Option<bool>,
    },
    Move {
        clip: Ref,
        to: Time,
        track: Option<Ref>,
        alone: Option<bool>,
    },
    /// Move several clips by the same time, back with `-1.5`
    MoveBy {
        clips: Vec<Ref>,
        by: Time,
        alone: Option<bool>,
    },
    /// Copy a clip, right behind it without `at`
    Duplicate {
        clip: Ref,
        at: Option<Time>,
        track: Option<Ref>,
        r#as: Option<String>,
    },
    /// Hold the picture at a moment for a while
    Freeze {
        clip: Ref,
        at: Time,
        duration: Time,
        r#as: Option<String>,
    },
    // ---- properties ----
    /// Set properties; `get_clips` shows every property a clip has
    Set {
        clips: Vec<Ref>,
        changes: Vec<Change>,
    },
    /// Move a property over time. Replaces the keys it had
    Keyframes {
        clip: Ref,
        property: String,
        keys: Vec<Key>,
    },
    /// Stop a property from moving
    RemoveKeyframes {
        clip: Ref,
        property: String,
    },
    // ---- look ----
    /// Leave `filter` out to remove it
    Filter {
        clips: Vec<Ref>,
        filter: Option<String>,
        intensity: Option<f64>,
    },
    /// Colour table from a .cube file of the project; leave `media` out to remove it
    Lut {
        clip: Ref,
        media: Option<Ref>,
    },
    /// Tone curves from x 0 to 1; a curve left out is straight
    Curves {
        clip: Ref,
        master: Option<Vec<Point>>,
        red: Option<Vec<Point>>,
        green: Option<Vec<Point>>,
        blue: Option<Vec<Point>>,
    },
    /// Change one range of colours (`list_catalog` hsl_ranges)
    Hsl {
        clip: Ref,
        range: String,
        hue: Option<f64>,
        saturation: Option<f64>,
        luminance: Option<f64>,
    },
    AddEffect {
        clip: Ref,
        effect: String,
        params: Option<Vec<Change>>,
        r#as: Option<String>,
    },
    RemoveEffect {
        clip: Ref,
        effect: Ref,
    },
    /// Effects apply in order, 0 first
    MoveEffect {
        clip: Ref,
        effect: Ref,
        index: usize,
    },
    /// Between a clip and its neighbour; leave `transition` out to remove it
    Transition {
        clip: Ref,
        side: Side,
        transition: Option<String>,
        duration: Option<Time>,
    },
    /// Leave `animation` out to remove it
    Animation {
        clip: Ref,
        slot: Slot,
        animation: Option<String>,
        duration: Option<Time>,
    },
    /// Over the whole clip; leave `preset` out to remove it. `travel` goes `from` a node of a
    /// graphic `to` another; a missing one is the whole picture
    CameraMove {
        clip: Ref,
        preset: Option<String>,
        from: Option<Ref>,
        to: Option<Ref>,
        /// Keeps the texts of a graphic still
        still_text: Option<bool>,
    },
    /// Show a clip on the screen of a `phone`, `phone_punch_hole`, `tablet`, `laptop` or
    /// `monitor`; then set `device.*`
    Device {
        clip: Ref,
        /// What suits the clip without it
        model: Option<String>,
    },
    /// Then set `mask.*`; leave `shape` out to remove it
    Mask {
        clip: Ref,
        shape: Option<String>,
    },
    /// Make a colour see-through; leave `color` out to remove it
    ChromaKey {
        clip: Ref,
        color: Option<String>,
        intensity: Option<f64>,
        shadow: Option<f64>,
    },
    /// Cut out the person
    Cutout {
        clip: Ref,
        on: bool,
    },
    /// Half speed with invented pictures in between
    SmoothSlowMotion {
        clip: Ref,
    },
    /// Move the sound of a video to a clip of its own
    ExtractAudio {
        clip: Ref,
        r#as: Option<String>,
    },
    // ---- tracks ----
    AddTrack {
        kind: NewTrack,
        /// 0 is on top
        index: Option<usize>,
        r#as: Option<String>,
    },
    RemoveTrack {
        track: Ref,
    },
    MoveTrack {
        track: Ref,
        index: usize,
    },
    SetTrack {
        track: Ref,
        muted: Option<bool>,
        hidden: Option<bool>,
        locked: Option<bool>,
        solo: Option<bool>,
    },
    // ---- clips that belong together ----
    /// Keep clips in sync, such as a video and its sound
    Link {
        clips: Vec<Ref>,
    },
    Unlink {
        clips: Vec<Ref>,
    },
    /// Bring a linked clip that slipped back in sync
    SyncLink {
        clip: Ref,
    },
    /// Move and select clips together
    Group {
        clips: Vec<Ref>,
        name: Option<String>,
    },
    Ungroup {
        clip: Ref,
    },
    /// Put clips into one clip
    MakeCompound {
        clips: Vec<Ref>,
        r#as: Option<String>,
    },
    OpenCompound {
        clip: Ref,
    },
    /// Whether a clip or marker stays with the main clip under it
    Follow {
        item: Ref,
        on: bool,
    },
    // ---- markers ----
    AddMarker {
        at: Time,
        label: Option<String>,
        color: Option<String>,
        r#as: Option<String>,
    },
    MoveMarker {
        marker: Ref,
        to: Time,
    },
    RemoveMarkers {
        markers: Vec<Ref>,
    },
    // ---- notes on the picture ----
    /// Marks a note of the user as done
    AnswerNote {
        note: Ref,
        /// What you did about it, or why not, in a few words for the user
        answer: String,
    },
    // ---- captions ----
    AddCaption {
        text: String,
        from: Time,
        to: Time,
        /// 0 is the main one, 1 a translation above it
        lane: Option<u8>,
        language: Option<String>,
        r#as: Option<String>,
    },
    /// Many captions at once, as the text of an SRT, VTT, ASS or LRC file
    ImportCaptions {
        text: String,
        format: String,
        /// Remove those there are
        replace: Option<bool>,
        lane: Option<u8>,
        language: Option<String>,
    },
    SetCaption {
        caption: Ref,
        text: Option<String>,
        from: Option<Time>,
        to: Option<Time>,
    },
    SplitCaption {
        caption: Ref,
        at: Time,
    },
    /// Join a caption with the next one
    JoinCaption {
        caption: Ref,
    },
    RemoveCaptions {
        captions: Vec<Ref>,
    },
    RemoveAllCaptions,
    /// Without `captions`, all of them. Properties: font_family, size, color, outline_color,
    /// highlight_color, bold, italic, underline, align
    StyleCaptions {
        captions: Option<Vec<Ref>>,
        changes: Vec<Change>,
    },
    /// Let captions that are fixed to the timeline move with the clips that are heard
    AttachCaptions,
    // ---- project ----
    Rename {
        name: String,
    },
    /// Size in pixels and pictures per second. Or `aspect` from `list_catalog` aspect_presets
    Canvas {
        width: Option<u32>,
        height: Option<u32>,
        fps: Option<f64>,
        aspect: Option<String>,
    },
    /// Behind everything: a colour, an image file, or the main track enlarged and blurred (0 to 100)
    Background {
        color: Option<String>,
        media: Option<Ref>,
        blur: Option<f64>,
    },
    /// Whether the main track closes its gaps by itself
    Magnet {
        on: bool,
    },
    /// What the teleprompter shows
    Script {
        text: String,
    },
    /// What the video is for, as you understood the user. What they set themselves (`by_user`) stays; an empty text, list or a length of 0 clears a part. `aspect` from `list_catalog` aspect_presets
    Brief {
        purpose: Option<String>,
        audience: Option<String>,
        platform: Option<String>,
        tone: Option<String>,
        length: Option<Time>,
        aspect: Option<String>,
        must_include: Option<Vec<String>>,
        must_avoid: Option<Vec<String>>,
        /// A video of the project the user wants this one to be like, 0 for none
        reference: Option<u64>,
    },
    /// A thumbnail, cover or store screenshot: a graphic that is not in the video. Without `clip` a new one, like another, from a template or with the video `at` a moment; then `edit_graphic`
    Still {
        clip: Option<Ref>,
        like: Option<Ref>,
        /// From `list_catalog` still_purposes; it gives the size
        purpose: Option<String>,
        width: Option<u32>,
        height: Option<u32>,
        at: Option<Time>,
        template: Option<String>,
        title: Option<String>,
        name: Option<String>,
        set: Option<String>,
        slices: Option<u32>,
        r#as: Option<String>,
    },
    /// All its texts in another language; none remove it
    TranslateStill {
        clip: Ref,
        /// Like `pt-BR`
        language: String,
        words: Vec<StillWords>,
    },
    RemoveStill {
        clip: Ref,
    },
    /// Gives the project one of the brand kits of `list_catalog` brand_kits; everything with a role follows. Only when asked for
    BrandKit {
        kit: String,
    },
}
