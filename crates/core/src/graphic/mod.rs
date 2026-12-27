//! Graphic clips: a small vector scene held by one timeline clip.
//!
//! A [`Graphic`] is a tree of [`Node`]s drawn for one size, the design size. Positions are where a
//! node lies at that size; its [`Pin`] says what happens to it when the canvas has another shape
//! ([`layout`]). Animated values are keyframes of the clip under `node.<id>.<property>`, so
//! trimming, splitting and undo treat them like any other.

pub mod affine;
pub mod arrange;
pub mod brush;
pub mod chart;
pub mod combine;
pub mod control;
pub mod device;
pub(crate) mod edit;
pub mod hand;
pub mod layout;
pub mod path;
pub mod photo;
pub mod points;
pub mod trace;

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use self::chart::Chart;
use self::combine::Combine;
use self::control::Control;
use crate::camera::{self, Camera};
use crate::color::Rgba;
use crate::keyframe::{KeyValue, ValueKind};
use crate::project::{Id, MAX_NAME_CHARS};
use crate::text::{Shadow, TextContent};
use crate::visual::{
    AdjustmentParam, BlendMode, FieldResult, check, in_range, is_default, is_one, one,
};
use hand::{Hand, MAX_SCROLL, Mark, Particles};

use device::{Device, Screen};

pub const MAX_NODES: usize = 2_000;
/// How deep groups nest.
pub const MAX_DEPTH: usize = 16;
/// Path data of one graphic, all its paths together.
pub const MAX_PATH_BYTES: usize = 1024 * 1024;
pub const MAX_STOPS: usize = 16;
pub const MAX_DASHES: usize = 16;
/// Fills, and lines, of one shape.
pub const MAX_COATS: usize = 8;
pub const MAX_SIDE: f64 = 32_768.0;
const MAX_POSITION: f64 = 100_000.0;

/// How a graphic meets a canvas that is not its design size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// It covers the canvas: the shorter sides match, and pins place the nodes along the longer.
    #[default]
    Canvas,
    /// It keeps its own shape, one unit to a canvas pixel, like a sticker.
    Own,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Graphic {
    /// The size the nodes were placed for.
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: Fit,
    /// Moves the topmost nodes, each by its depth.
    #[serde(default, skip_serializing_if = "is_default")]
    pub camera: Camera,
    /// From the bottom to the top.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<Node>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// What is meant to be changed, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Control>,
}

/// Where a graphic was imported from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The name of the file, without its folder.
    pub file: String,
    /// Author and licence, in the user's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub credit: String,
}

/// The most letters of each text in [`Source`].
pub const MAX_SOURCE_CHARS: usize = 500;

impl Source {
    pub(crate) fn validate(&self) -> FieldResult {
        let short = |text: &String| text.chars().count() <= MAX_SOURCE_CHARS;
        check(short(&self.file) && short(&self.credit), "source")
    }
}

/// What one side of a node holds on to when its parent is wider or narrower than designed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// The left or top edge.
    Start,
    #[default]
    Center,
    /// The right or bottom edge.
    End,
    /// Both edges: the node grows and shrinks with its parent.
    Stretch,
    /// Position and size in proportion to the parent.
    Scale,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Pin {
    pub x: Hold,
    pub y: Hold,
}

/// Whether a node in a row or column takes the room that is left there, across and down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Grow {
    pub x: bool,
    pub y: bool,
}

/// One more fill or line of a shape, above those before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Coat<T> {
    pub look: T,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// With what the shape has below it, not with what lies under the shape.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: BlendMode,
    #[serde(default, skip_serializing_if = "is_default")]
    pub hidden: bool,
}

/// Cuts a node to the shape of the node beside it with this id, which is not drawn itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Matte {
    pub node: Id,
    #[serde(default, skip_serializing_if = "is_default")]
    pub by: MatteBy,
    #[serde(default, skip_serializing_if = "is_default")]
    pub invert: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MatteBy {
    /// Shown where the other node is opaque.
    #[default]
    Alpha,
    /// Shown where the other node is bright.
    Brightness,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Given out by the project. In an operation that adds nodes it only tells them apart, and may
    /// be left out.
    #[serde(default = "unset")]
    pub id: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub kind: NodeKind,
    #[serde(default, skip_serializing_if = "is_default")]
    pub hidden: bool,
    /// Not to be selected or changed by hand on the picture.
    #[serde(default, skip_serializing_if = "is_default")]
    pub locked: bool,
    /// An agent made it, and not the user. Only told about the layers of a still.
    #[serde(default, skip_serializing_if = "is_default")]
    pub by_agent: bool,
    /// The upper left corner in the parent. On an axis without a size, where the pin holds: the
    /// left edge, the middle or the right edge.
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    /// Absent: as big as the content. Text and groups only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub pin: Pin,
    /// Kept inside the safe area of the canvas: moved, and made smaller if it must be. Only for
    /// nodes that are not in a group.
    #[serde(default, skip_serializing_if = "is_default")]
    pub safe: bool,
    /// How much it moves with the camera of the graphic: 0 stays still, 1 moves with it, and more
    /// is in front. Only the topmost nodes have one.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub depth: f64,
    /// Clockwise degrees about the pivot.
    #[serde(default, skip_serializing_if = "is_default")]
    pub rotation: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale_x: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale_y: f64,
    /// A fraction of the node's box.
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub pivot_x: f64,
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub pivot_y: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: BlendMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte: Option<Matte>,
    /// Gaussian blur radius.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blur: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// Shapes only; text has its own colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Paint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Outline>,
    /// More fills over `fill`, from the bottom to the top.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Coat<Paint>>,
    /// More lines over `stroke`, from the bottom to the top.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Coat<Outline>>,
    /// Rectangles and pictures only: the radius of the upper left, upper right, lower right and lower left
    /// corner, in place of `corner_radius`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<[f64; 4]>,
    /// Pictures only: how it is cropped, and its light and colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<Box<photo::Photo>>,
    /// In a row or column only: takes the room that is left there, in place of its own size.
    #[serde(default, skip_serializing_if = "is_default")]
    pub grow: Grow,
    /// Which parts are seen, painted. Places are fractions of its box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<Box<brush::Brush>>,
    /// Drawn as if by hand. Not for groups: each thing is drawn by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<Hand>,
    /// Groups with a size only: what is in it runs by without an end, so many units a second to the
    /// right and down. What leaves on one side comes in on the other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeKind {
    Group {
        /// Lays the children out one after the other; their positions then shift them from there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stack: Option<Stack>,
        /// Hides what lies outside the group's box.
        #[serde(default, skip_serializing_if = "is_default")]
        clip: bool,
        /// Makes one shape of the shapes, texts and groups in it, with the group's own fill and line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        combine: Option<Combine>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<Node>,
    },
    Rectangle {
        #[serde(default, skip_serializing_if = "is_default")]
        corner_radius: f64,
    },
    Ellipse {},
    /// A regular polygon, or a star when it has an inner radius.
    Polygon {
        points: u8,
        /// The inner radius of a star as a fraction of the outer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inner_ratio: Option<f64>,
    },
    Path {
        /// SVG path data.
        data: String,
        /// The size of the coordinates in `data`, stretched to the node's box. Absent: they are
        /// the node's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "is_default")]
        rule: FillRule,
    },
    Text {
        content: Box<TextContent>,
        #[serde(default, skip_serializing_if = "is_default")]
        fit: TextFit,
        /// Where the text sits in a box that is higher.
        #[serde(default, skip_serializing_if = "is_default")]
        vertical: Place,
    },
    /// Has no place of its own: it lies on what it marks. Drawn with the stroke.
    Mark(Mark),
    Particles(Particles),
    /// Painted by hand in its box, over which it may reach.
    Painting {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        strokes: Vec<brush::Stroke>,
    },
    Image {
        asset: Id,
        #[serde(default, skip_serializing_if = "is_default")]
        fit: ImageFit,
        #[serde(default, skip_serializing_if = "is_default")]
        corner_radius: f64,
    },
    /// Numbers, drawn as a chart.
    Chart {
        chart: Box<Chart>,
    },
    /// A phone, tablet, laptop or monitor with something on its screen, fitted into the box.
    Device(Box<Device>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TextFit {
    /// The box gets as high as the text needs.
    #[default]
    Grow,
    /// The letters get as small as the box needs.
    Shrink,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    /// All of the picture, inside the box.
    #[default]
    Contain,
    /// All of the box, the picture cut.
    Cover,
    Stretch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stack {
    pub direction: Direction,
    #[serde(default, skip_serializing_if = "is_default")]
    pub gap: f64,
    /// Across the direction.
    #[serde(default, skip_serializing_if = "is_default")]
    pub align: Place,
    /// Room inside of the group's edges: top, right, bottom and left.
    #[serde(default, skip_serializing_if = "is_default")]
    pub padding: [f64; 4],
    /// Goes on in another row or column when the group's size is used up. The gap is between them, too.
    #[serde(default, skip_serializing_if = "is_default")]
    pub wrap: bool,
}

impl Stack {
    /// One after the other with nothing between them.
    pub fn new(direction: Direction) -> Stack {
        Stack {
            direction,
            gap: 0.0,
            align: Place::Center,
            padding: [0.0; 4],
            wrap: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Row,
    Column,
}

/// Points of a gradient are fractions of the node's box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Paint {
    Solid {
        color: Rgba,
    },
    Linear {
        from: [f64; 2],
        to: [f64; 2],
        stops: Vec<Stop>,
    },
    Radial {
        center: [f64; 2],
        /// A fraction of the box on each axis, so the gradient is as wide and as high as the box.
        radius: f64,
        stops: Vec<Stop>,
    },
    /// Runs clockwise around the centre.
    Angular {
        center: [f64; 2],
        /// Where it starts, in clockwise degrees from the right. Always written, so that a paint put in place
        /// of another one takes nothing of that.
        #[serde(default)]
        angle: f64,
        stops: Vec<Stop>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// 0 to 1.
    pub at: f64,
    pub color: Rgba,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub paint: Paint,
    pub width: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub cap: Cap,
    #[serde(default, skip_serializing_if = "is_default")]
    pub join: Join,
    /// Where it lies on a closed shape. An open line, one drawn by hand and a mark lie in the middle.
    #[serde(default, skip_serializing_if = "is_default")]
    pub align: LineAlign,
    /// Lengths of dashes and gaps in turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dash: Vec<f64>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub dash_offset: f64,
    /// The drawn part of the line, 0 to 1 of its length: animate the end to draw it on.
    #[serde(default, skip_serializing_if = "is_default")]
    pub trim_start: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub trim_end: f64,
    /// Moves the drawn part along the line, in turns.
    #[serde(default, skip_serializing_if = "is_default")]
    pub trim_offset: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

/// Which side of the edge a line is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LineAlign {
    #[default]
    Center,
    Inside,
    Outside,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

fn unset() -> Id {
    Id(0)
}

fn half() -> f64 {
    0.5
}

fn is_half(v: &f64) -> bool {
    *v == 0.5
}

/// A value of a node that keyframes can animate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeProperty {
    Position,
    Width,
    Height,
    Rotation,
    ScaleX,
    ScaleY,
    Opacity,
    Blur,
    CornerRadius,
    /// The colour of a plain fill.
    FillColor,
    StrokeColor,
    StrokeWidth,
    DashOffset,
    TrimStart,
    TrimEnd,
    TrimOffset,
    TextColor,
    TextSize,
    TextWeight,
    /// Which numbers a chart shows.
    ChartState,
    DeviceTurn,
    DeviceTilt,
    DeviceRoll,
    DeviceZoom,
    DeviceLens,
    DeviceLight,
    DeviceShadow,
    DeviceGlare,
    DeviceScroll,
    DeviceFinish,
    /// Light and colour of a picture.
    Adjust(AdjustmentParam),
    CropLeft,
    CropTop,
    CropRight,
    CropBottom,
    Straighten,
    /// Which part of a picture that is larger than its box is seen.
    FocusX,
    FocusY,
}

impl NodeProperty {
    /// Those of a [`photo::Photo`].
    pub const PHOTO: [NodeProperty; 19] = [
        NodeProperty::Adjust(AdjustmentParam::Brightness),
        NodeProperty::Adjust(AdjustmentParam::Contrast),
        NodeProperty::Adjust(AdjustmentParam::Saturation),
        NodeProperty::Adjust(AdjustmentParam::Exposure),
        NodeProperty::Adjust(AdjustmentParam::Temperature),
        NodeProperty::Adjust(AdjustmentParam::Tint),
        NodeProperty::Adjust(AdjustmentParam::Highlights),
        NodeProperty::Adjust(AdjustmentParam::Shadows),
        NodeProperty::Adjust(AdjustmentParam::Sharpen),
        NodeProperty::Adjust(AdjustmentParam::Vignette),
        NodeProperty::Adjust(AdjustmentParam::Grain),
        NodeProperty::Adjust(AdjustmentParam::Hue),
        NodeProperty::CropLeft,
        NodeProperty::CropTop,
        NodeProperty::CropRight,
        NodeProperty::CropBottom,
        NodeProperty::Straighten,
        NodeProperty::FocusX,
        NodeProperty::FocusY,
    ];
    const OTHERS: [NodeProperty; 30] = [
        NodeProperty::Position,
        NodeProperty::Width,
        NodeProperty::Height,
        NodeProperty::Rotation,
        NodeProperty::ScaleX,
        NodeProperty::ScaleY,
        NodeProperty::Opacity,
        NodeProperty::Blur,
        NodeProperty::CornerRadius,
        NodeProperty::FillColor,
        NodeProperty::StrokeColor,
        NodeProperty::StrokeWidth,
        NodeProperty::DashOffset,
        NodeProperty::TrimStart,
        NodeProperty::TrimEnd,
        NodeProperty::TrimOffset,
        NodeProperty::TextColor,
        NodeProperty::TextSize,
        NodeProperty::TextWeight,
        NodeProperty::ChartState,
        NodeProperty::DeviceTurn,
        NodeProperty::DeviceTilt,
        NodeProperty::DeviceRoll,
        NodeProperty::DeviceZoom,
        NodeProperty::DeviceLens,
        NodeProperty::DeviceLight,
        NodeProperty::DeviceShadow,
        NodeProperty::DeviceGlare,
        NodeProperty::DeviceScroll,
        NodeProperty::DeviceFinish,
    ];

    pub fn all() -> impl Iterator<Item = NodeProperty> {
        NodeProperty::OTHERS.into_iter().chain(NodeProperty::PHOTO)
    }

    pub fn name(self) -> &'static str {
        match self {
            NodeProperty::Position => "position",
            NodeProperty::Width => "width",
            NodeProperty::Height => "height",
            NodeProperty::Rotation => "rotation",
            NodeProperty::ScaleX => "scale_x",
            NodeProperty::ScaleY => "scale_y",
            NodeProperty::Opacity => "opacity",
            NodeProperty::Blur => "blur",
            NodeProperty::CornerRadius => "corner_radius",
            NodeProperty::FillColor => "fill.color",
            NodeProperty::StrokeColor => "stroke.color",
            NodeProperty::StrokeWidth => "stroke.width",
            NodeProperty::DashOffset => "stroke.dash_offset",
            NodeProperty::TrimStart => "stroke.trim_start",
            NodeProperty::TrimEnd => "stroke.trim_end",
            NodeProperty::TrimOffset => "stroke.trim_offset",
            NodeProperty::TextColor => "text.color",
            NodeProperty::TextSize => "text.size",
            NodeProperty::TextWeight => "text.weight",
            NodeProperty::ChartState => "chart.state",
            NodeProperty::DeviceTurn => "device.turn",
            NodeProperty::DeviceTilt => "device.tilt",
            NodeProperty::DeviceRoll => "device.roll",
            NodeProperty::DeviceZoom => "device.zoom",
            NodeProperty::DeviceLens => "device.lens",
            NodeProperty::DeviceLight => "device.light",
            NodeProperty::DeviceShadow => "device.shadow",
            NodeProperty::DeviceGlare => "device.glare",
            NodeProperty::DeviceScroll => "device.scroll",
            NodeProperty::DeviceFinish => "device.finish",
            NodeProperty::Adjust(param) => match param {
                AdjustmentParam::Brightness => "photo.brightness",
                AdjustmentParam::Contrast => "photo.contrast",
                AdjustmentParam::Saturation => "photo.saturation",
                AdjustmentParam::Exposure => "photo.exposure",
                AdjustmentParam::Temperature => "photo.temperature",
                AdjustmentParam::Tint => "photo.tint",
                AdjustmentParam::Highlights => "photo.highlights",
                AdjustmentParam::Shadows => "photo.shadows",
                AdjustmentParam::Sharpen => "photo.sharpen",
                AdjustmentParam::Vignette => "photo.vignette",
                AdjustmentParam::Grain => "photo.grain",
                AdjustmentParam::Hue => "photo.hue",
            },
            NodeProperty::CropLeft => "photo.crop_left",
            NodeProperty::CropTop => "photo.crop_top",
            NodeProperty::CropRight => "photo.crop_right",
            NodeProperty::CropBottom => "photo.crop_bottom",
            NodeProperty::Straighten => "photo.straighten",
            NodeProperty::FocusX => "photo.focus_x",
            NodeProperty::FocusY => "photo.focus_y",
        }
    }

    pub fn kind(self) -> ValueKind {
        match self {
            NodeProperty::Position => ValueKind::Point,
            NodeProperty::FillColor
            | NodeProperty::StrokeColor
            | NodeProperty::TextColor
            | NodeProperty::DeviceFinish => ValueKind::Color,
            _ => ValueKind::Number,
        }
    }

    pub fn range(self) -> (f64, f64) {
        match self {
            NodeProperty::Position => (-MAX_POSITION, MAX_POSITION),
            NodeProperty::Width | NodeProperty::Height => (0.0, MAX_POSITION),
            NodeProperty::Rotation => (-36_000.0, 36_000.0),
            NodeProperty::ScaleX | NodeProperty::ScaleY => (-100.0, 100.0),
            NodeProperty::Blur => (0.0, 500.0),
            NodeProperty::CornerRadius => (0.0, MAX_SIDE),
            NodeProperty::StrokeWidth => (0.0, 2_000.0),
            NodeProperty::DashOffset => (-MAX_POSITION, MAX_POSITION),
            NodeProperty::TrimOffset => (-100.0, 100.0),
            NodeProperty::TextSize => (1.0, 4_000.0),
            NodeProperty::TextWeight => (100.0, 900.0),
            NodeProperty::ChartState => (0.0, chart::MAX_STATES as f64),
            NodeProperty::DeviceTurn | NodeProperty::DeviceTilt | NodeProperty::DeviceRoll => {
                (-device::MAX_TURN, device::MAX_TURN)
            }
            NodeProperty::DeviceZoom => device::ZOOM.into(),
            NodeProperty::DeviceLens => device::LENS.into(),
            NodeProperty::DeviceLight => (-device::MAX_LIGHT, device::MAX_LIGHT),
            NodeProperty::Adjust(param) => param.range(),
            NodeProperty::CropLeft
            | NodeProperty::CropTop
            | NodeProperty::CropRight
            | NodeProperty::CropBottom => (0.0, 0.99),
            NodeProperty::Straighten => (-photo::MAX_STRAIGHTEN, photo::MAX_STRAIGHTEN),
            NodeProperty::Opacity
            | NodeProperty::FocusX
            | NodeProperty::FocusY
            | NodeProperty::DeviceShadow
            | NodeProperty::DeviceGlare
            | NodeProperty::DeviceScroll
            | NodeProperty::DeviceFinish
            | NodeProperty::TrimStart
            | NodeProperty::TrimEnd
            | NodeProperty::FillColor
            | NodeProperty::StrokeColor
            | NodeProperty::TextColor => (0.0, 1.0),
        }
    }

    fn accepts(self, value: f64, field: &'static str) -> FieldResult {
        let (min, max) = self.range();
        check(in_range(value, min, max), field)
    }
}

impl fmt::Display for NodeProperty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for NodeProperty {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        let mut all = NodeProperty::all();
        all.find(|p| p.name() == text).ok_or(())
    }
}

/// What is wrong with a graphic: the node, `Id(0)` for the graphic itself, and the field.
pub(crate) type NodeResult = Result<(), (Id, &'static str)>;

impl Graphic {
    pub fn new(width: f64, height: f64) -> Graphic {
        Graphic {
            width,
            height,
            fit: Fit::Canvas,
            camera: Camera::default(),
            nodes: Vec::new(),
            source: None,
            controls: Vec::new(),
        }
    }

    /// Gives every node an id of its own. What names another node follows it.
    pub fn refresh_ids(&mut self, alloc: &mut dyn FnMut() -> Id) {
        let mut renames = BTreeMap::new();
        refresh_nodes(&mut self.nodes, alloc, &mut renames);
        self.rename_targets(&renames);
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        fn find(nodes: &[Node], id: Id) -> Option<&Node> {
            nodes.iter().find_map(|node| {
                if node.id == id {
                    Some(node)
                } else {
                    find(node.children(), id)
                }
            })
        }
        find(&self.nodes, id)
    }

    /// Every node, each before its children.
    pub(crate) fn needs_v8(&self) -> bool {
        self.nodes.iter().any(Node::needs_v8)
    }

    /// Makes everything invisible but these nodes, what is in them and what cuts them. Nothing moves.
    pub fn show_only(&mut self, ids: &[Id]) {
        fn walk(nodes: &mut [Node], ids: &[Id]) -> bool {
            let mut any = false;
            let wanted = |node: &Node| ids.contains(&node.id);
            let helpers: Vec<Id> = nodes
                .iter()
                .filter(|node| wanted(node) || node.children().iter().any(|own| holds(own, ids)))
                .filter_map(|node| node.matte.map(|matte| matte.node))
                .collect();
            for node in nodes {
                if wanted(node) || helpers.contains(&node.id) {
                    any = true;
                    continue;
                }
                let inside = match &mut node.kind {
                    NodeKind::Group {
                        children,
                        combine: None,
                        ..
                    } => walk(children, ids),
                    _ => false,
                };
                if !inside {
                    node.opacity = 0.0;
                }
                any |= inside;
            }
            any
        }
        fn holds(node: &Node, ids: &[Id]) -> bool {
            ids.contains(&node.id) || node.children().iter().any(|own| holds(own, ids))
        }
        walk(&mut self.nodes, ids);
    }

    pub fn visit<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        self.nodes.iter().for_each(|node| node.visit(f));
    }

    /// The asset of every picture in it.
    pub fn visit_images(&mut self, f: &mut dyn FnMut(&mut Id)) {
        self.visit_mut(&mut |node| {
            if let NodeKind::Image { asset, .. } = &mut node.kind {
                f(asset);
            }
        });
    }

    pub(crate) fn visit_mut(&mut self, f: &mut dyn FnMut(&mut Node)) {
        visit_nodes_mut(&mut self.nodes, f);
    }

    /// The pictures and videos it draws, in no particular order and with repeats. One that is still to
    /// be chosen (`0`) is none.
    pub fn assets(&self) -> Vec<Id> {
        let mut found = Vec::new();
        self.visit(&mut |node| match &node.kind {
            NodeKind::Image { asset, .. } => found.extend(Some(*asset).filter(|id| id.0 != 0)),
            NodeKind::Device(device) => found.extend(device.asset()),
            _ => {}
        });
        found
    }

    /// The LUTs of its pictures.
    pub fn luts(&self) -> Vec<Id> {
        let mut found = Vec::new();
        self.visit(&mut |node| found.extend(node.photo.as_ref().and_then(|photo| photo.lut)));
        found
    }

    /// Whether it shows only the subject of a picture, which needs a model.
    pub fn cuts_out(&self) -> bool {
        let mut any = false;
        self.visit(&mut |node| any |= node.photo.as_ref().is_some_and(|photo| photo.cutout));
        any
    }

    /// The videos and pictures on screens of devices.
    pub fn on_screens(&self) -> Vec<Id> {
        let mut found = Vec::new();
        self.visit(&mut |node| {
            if let NodeKind::Device(device) = &node.kind {
                found.extend(device.asset());
            }
        });
        found
    }

    /// The first text in it, which tells it from others.
    pub fn first_words(&self) -> Option<&str> {
        let mut words = None;
        self.visit(&mut |node| match &node.kind {
            NodeKind::Text { content, .. } => {
                words.get_or_insert(content.text.as_str());
            }
            NodeKind::Chart { chart } if !chart.title.is_empty() => {
                words.get_or_insert(chart.title.as_str());
            }
            _ => {}
        });
        words
    }

    pub(crate) fn validate(&self) -> NodeResult {
        let side = |v: f64| in_range(v, 1.0, MAX_SIDE);
        check(side(self.width) && side(self.height), "graphic.size").map_err(|f| (Id(0), f))?;
        let source = self.source.as_ref().map_or(Ok(()), Source::validate);
        source.map_err(|f| (Id(0), f))?;
        self.camera.validate().map_err(|f| (Id(0), f))?;
        self.validate_controls().map_err(|f| (Id(0), f))?;
        let mut seen = Seen::default();
        validate_nodes(&self.nodes, 0, &mut seen)
    }
}

pub(crate) fn visit_nodes_mut(nodes: &mut [Node], f: &mut dyn FnMut(&mut Node)) {
    for node in nodes {
        f(node);
        if let Some(children) = node.children_mut() {
            visit_nodes_mut(children, f);
        }
    }
}

#[derive(Default)]
struct Seen {
    nodes: usize,
    path_bytes: usize,
}

fn validate_nodes(nodes: &[Node], depth: usize, seen: &mut Seen) -> NodeResult {
    if nodes.is_empty() {
        return Ok(());
    }
    let limit = |ok, field| check(ok, field).map_err(|f| (nodes[0].id, f));
    limit(depth < MAX_DEPTH, "node.nesting")?;
    seen.nodes = seen.nodes.saturating_add(nodes.len());
    limit(seen.nodes <= MAX_NODES, "graphic.nodes")?;
    let cut: HashSet<Id> = nodes
        .iter()
        .filter(|node| node.matte.is_some())
        .map(|node| node.id)
        .collect();
    let beside: HashSet<Id> = nodes.iter().map(|node| node.id).collect();
    for node in nodes {
        let own = |result: FieldResult| result.map_err(|field| (node.id, field));
        own(check(node.id.0 != 0, "node.id"))?;
        own(node.validate())?;
        own(check(depth == 0 || !node.safe, "node.safe"))?;
        own(check(depth == 0 || node.depth == 1.0, "node.depth"))?;
        if let Some(matte) = node.matte {
            // One that is cut itself is refused, so mattes cannot go in a circle.
            let usable = beside.contains(&matte.node) && !cut.contains(&matte.node);
            own(check(usable, "node.matte"))?;
        }
        if let NodeKind::Mark(mark) = &node.kind {
            // Marks do not lie on marks, so they cannot go in a circle.
            let on = nodes.iter().find(|other| other.id == mark.on);
            let usable = on.is_some_and(|other| !matches!(other.kind, NodeKind::Mark(_)));
            own(check(usable, "mark.on"))?;
        }
        if let NodeKind::Device(device) = &node.kind
            && let Some(shown) = device.shown()
        {
            // Not another device, nor one that is cut, so screens cannot show each other in a circle.
            let there = |other: &Node| {
                other.id == shown
                    && other.matte.is_none()
                    && !matches!(other.kind, NodeKind::Device(_))
            };
            own(check(nodes.iter().any(there), "device.screen"))?;
        }
        if let NodeKind::Path { data, .. } = &node.kind {
            seen.path_bytes = seen.path_bytes.saturating_add(data.len());
            own(check(seen.path_bytes <= MAX_PATH_BYTES, "graphic.paths"))?;
            own(path::Path::parse(data).map(drop).map_err(|_| "node.path"))?;
        }
        validate_nodes(node.children(), depth + 1, seen)?;
    }
    Ok(())
}

impl Paint {
    pub fn solid(color: Rgba) -> Paint {
        Paint::Solid { color }
    }

    fn color(&self) -> Option<Rgba> {
        match self {
            Paint::Solid { color } => Some(*color),
            _ => None,
        }
    }

    /// The colours of a gradient.
    pub fn stops(&self) -> Option<&[Stop]> {
        match self {
            Paint::Solid { .. } => None,
            Paint::Linear { stops, .. }
            | Paint::Radial { stops, .. }
            | Paint::Angular { stops, .. } => Some(stops),
        }
    }

    pub fn stops_mut(&mut self) -> Option<&mut Vec<Stop>> {
        match self {
            Paint::Solid { .. } => None,
            Paint::Linear { stops, .. }
            | Paint::Radial { stops, .. }
            | Paint::Angular { stops, .. } => Some(stops),
        }
    }

    /// Whether builds before format version 8 cannot read it.
    pub(crate) fn needs_v8(&self) -> bool {
        matches!(self, Paint::Angular { .. })
    }

    pub(crate) fn validate(&self) -> FieldResult {
        let point = |p: &[f64; 2]| p.iter().all(|v| in_range(*v, -10.0, 10.0));
        let stops = match self {
            Paint::Solid { .. } => return Ok(()),
            Paint::Linear { from, to, stops } => {
                check(point(from) && point(to) && from != to, "paint.points")?;
                stops
            }
            Paint::Radial {
                center,
                radius,
                stops,
            } => {
                check(point(center), "paint.points")?;
                check(in_range(*radius, 0.001, 10.0), "paint.radius")?;
                stops
            }
            Paint::Angular {
                center,
                angle,
                stops,
            } => {
                check(point(center), "paint.points")?;
                check(in_range(*angle, -360.0, 360.0), "paint.angle")?;
                stops
            }
        };
        check((2..=MAX_STOPS).contains(&stops.len()), "paint.stops")?;
        check(
            stops.iter().all(|s| in_range(s.at, 0.0, 1.0))
                && stops.windows(2).all(|w| w[0].at <= w[1].at),
            "paint.stops",
        )
    }
}

impl Outline {
    pub fn new(color: Rgba, width: f64) -> Outline {
        Outline {
            paint: Paint::solid(color),
            width,
            cap: Cap::Butt,
            join: Join::Miter,
            align: LineAlign::Center,
            dash: Vec::new(),
            dash_offset: 0.0,
            trim_start: 0.0,
            trim_end: 1.0,
            trim_offset: 0.0,
        }
    }

    fn validate(&self) -> FieldResult {
        self.paint.validate()?;
        NodeProperty::StrokeWidth.accepts(self.width, "stroke.width")?;
        NodeProperty::DashOffset.accepts(self.dash_offset, "stroke.dash_offset")?;
        NodeProperty::TrimStart.accepts(self.trim_start, "stroke.trim_start")?;
        NodeProperty::TrimEnd.accepts(self.trim_end, "stroke.trim_end")?;
        NodeProperty::TrimOffset.accepts(self.trim_offset, "stroke.trim_offset")?;
        let lengths = self.dash.iter().all(|v| in_range(*v, 0.0, MAX_POSITION));
        let some = self.dash.is_empty() || self.dash.iter().sum::<f64>() >= 0.1;
        check(
            self.dash.len() <= MAX_DASHES && lengths && some,
            "stroke.dash",
        )
    }
}

impl Node {
    /// The node and everything in it, each before its children.
    pub fn visit<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        f(self);
        self.children().iter().for_each(|node| node.visit(f));
    }

    /// A node of its natural look at the upper left corner. The operation that adds it gives it an
    /// id.
    pub fn new(kind: NodeKind) -> Node {
        Node {
            id: unset(),
            name: String::new(),
            kind,
            hidden: false,
            locked: false,
            by_agent: false,
            x: 0.0,
            y: 0.0,
            width: None,
            height: None,
            pin: Pin::default(),
            safe: false,
            depth: 1.0,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            pivot_x: 0.5,
            pivot_y: 0.5,
            opacity: 1.0,
            blend: BlendMode::Normal,
            matte: None,
            blur: 0.0,
            shadow: None,
            fill: None,
            stroke: None,
            fills: Vec::new(),
            strokes: Vec::new(),
            corners: None,
            photo: None,
            grow: Grow::default(),
            brush: None,
            hand: None,
            scroll: None,
        }
    }

    /// The box of the text becomes that of the node.
    pub fn text(mut content: TextContent) -> Node {
        if let Some(area) = content.area.take() {
            return Node {
                width: Some(area.width),
                height: area.height,
                ..Node::new(NodeKind::Text {
                    content: Box::new(content),
                    fit: area.fit,
                    vertical: area.vertical,
                })
            };
        }
        Node::new(NodeKind::Text {
            content: Box::new(content),
            fit: TextFit::Grow,
            vertical: Place::Center,
        })
    }

    pub fn group(children: Vec<Node>) -> Node {
        Node::new(NodeKind::Group {
            combine: None,
            stack: None,
            clip: false,
            children,
        })
    }

    /// The node at this place and of this size.
    pub fn at(self, x: f64, y: f64, width: f64, height: f64) -> Node {
        Node {
            x,
            y,
            width: Some(width),
            height: Some(height),
            ..self
        }
    }

    pub fn children(&self) -> &[Node] {
        match &self.kind {
            NodeKind::Group { children, .. } => children,
            _ => &[],
        }
    }

    pub(crate) fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match &mut self.kind {
            NodeKind::Group { children, .. } => Some(children),
            _ => None,
        }
    }

    /// The value that keyframes of `property` replace; `None` when the node has no such thing.
    pub fn base_value(&self, property: NodeProperty) -> Option<KeyValue> {
        use NodeProperty as P;
        let stroke = self.stroke.as_ref();
        let text = match &self.kind {
            NodeKind::Text { content, .. } => Some(content),
            _ => None,
        };
        let device = match &self.kind {
            NodeKind::Device(device) => Some(device),
            _ => None,
        };
        let number = match property {
            P::Position => {
                return Some(KeyValue::Point {
                    point: [self.x, self.y],
                });
            }
            P::FillColor => return Some(self.fill.as_ref()?.color()?.into()),
            P::StrokeColor => return Some(stroke?.paint.color()?.into()),
            P::TextColor => return Some(text?.color.into()),
            P::Width => self.width?,
            P::Height => self.height?,
            P::Rotation => self.rotation,
            P::ScaleX => self.scale_x,
            P::ScaleY => self.scale_y,
            P::Opacity => self.opacity,
            P::Blur => self.blur,
            P::CornerRadius => match self.kind {
                NodeKind::Rectangle { corner_radius } | NodeKind::Image { corner_radius, .. } => {
                    corner_radius
                }
                _ => return None,
            },
            P::StrokeWidth => stroke?.width,
            P::DashOffset => stroke?.dash_offset,
            P::TrimStart => stroke?.trim_start,
            P::TrimEnd => stroke?.trim_end,
            P::TrimOffset => stroke?.trim_offset,
            P::TextSize => text?.size,
            P::TextWeight => f64::from(text?.weight),
            P::ChartState => match &self.kind {
                NodeKind::Chart { chart } => chart.state,
                _ => return None,
            },
            P::DeviceFinish => return Some(device?.finish.into()),
            P::DeviceTurn
            | P::DeviceTilt
            | P::DeviceRoll
            | P::DeviceZoom
            | P::DeviceLens
            | P::DeviceLight
            | P::DeviceShadow
            | P::DeviceGlare
            | P::DeviceScroll => device?.number(property)?,
            P::Adjust(_)
            | P::CropLeft
            | P::CropTop
            | P::CropRight
            | P::CropBottom
            | P::Straighten
            | P::FocusX
            | P::FocusY => match self.kind {
                NodeKind::Image { .. } => match &self.photo {
                    Some(photo) => photo.get(property)?,
                    None => photo::Photo::default().get(property)?,
                },
                _ => return None,
            },
        };
        Some(number.into())
    }

    /// Whether it can be combined with others.
    pub fn has_area(&self) -> bool {
        match &self.kind {
            NodeKind::Rectangle { .. }
            | NodeKind::Ellipse {}
            | NodeKind::Polygon { .. }
            | NodeKind::Path { .. }
            | NodeKind::Text { .. } => true,
            NodeKind::Group { children, .. } => children.iter().all(Node::has_area),
            _ => false,
        }
    }

    /// How what is in it is made one shape.
    pub fn combined(&self) -> Option<Combine> {
        match self.kind {
            NodeKind::Group { combine, .. } => combine,
            _ => None,
        }
    }

    /// Whether builds before format version 8 cannot read it.
    fn needs_v8(&self) -> bool {
        let line = |line: &Outline| line.align != LineAlign::Center || line.paint.needs_v8();
        let inside = match &self.kind {
            NodeKind::Group {
                stack: Some(stack), ..
            } => stack.wrap || stack.padding != [0.0; 4],
            NodeKind::Text { content, .. } => content.needs_v8(),
            NodeKind::Painting { .. } => true,
            _ => false,
        };
        inside
            || self.by_agent
            || self.combined().is_some()
            || self.corners.is_some()
            || self.photo.is_some()
            || self.brush.is_some()
            || self.grow != Grow::default()
            || !(self.fills.is_empty() && self.strokes.is_empty())
            || self.fill.as_ref().is_some_and(Paint::needs_v8)
            || self.stroke.as_ref().is_some_and(line)
            || self.children().iter().any(Node::needs_v8)
    }

    /// The radii of the corners as they are seen in a box of this size: upper left, upper right, lower
    /// right, lower left. `radius` is the one for all of them.
    pub fn radii(&self, [w, h]: [f64; 2], radius: f64) -> [f64; 4] {
        let radii = self.corners.unwrap_or([radius; 4]).map(|r| r.max(0.0));
        let [a, b, c, d] = radii;
        // Two that meet get smaller, all by as much.
        let sides = [(w, a + b), (h, b + c), (w, c + d), (h, d + a)];
        let by = sides
            .into_iter()
            .filter(|(side, both)| both > side)
            .map(|(side, both)| side / both)
            .fold(1.0, f64::min);
        radii.map(|r| r * by)
    }

    /// Every fill that is seen, from the bottom to the top.
    pub fn all_fills(&self) -> impl Iterator<Item = &Paint> {
        let more = self.fills.iter().filter(|coat| !coat.hidden);
        self.fill.iter().chain(more.map(|coat| &coat.look))
    }

    /// Every line that is seen, from the bottom to the top.
    pub fn all_strokes(&self) -> impl Iterator<Item = &Outline> {
        let more = self.strokes.iter().filter(|coat| !coat.hidden);
        self.stroke.iter().chain(more.map(|coat| &coat.look))
    }

    /// How far its lines reach out of its edge; `width` is what the lowest has now.
    pub fn line_reach(&self, width: f64) -> f64 {
        let out = |line: &Outline, width: f64| match line.align {
            LineAlign::Center => width / 2.0,
            LineAlign::Inside => 0.0,
            LineAlign::Outside => width,
        };
        let lowest = self.stroke.as_ref().map_or(0.0, |line| out(line, width));
        let more = self.strokes.iter().filter(|coat| !coat.hidden);
        more.map(|coat| out(&coat.look, coat.look.width))
            .fold(lowest, f64::max)
    }

    /// Everything about the node alone; its place in the tree is checked by the graphic.
    fn validate(&self) -> FieldResult {
        use NodeProperty as P;
        check(self.name.chars().count() <= MAX_NAME_CHARS, "node.name")?;
        P::Position.accepts(self.x, "node.x")?;
        P::Position.accepts(self.y, "node.y")?;
        for side in [self.width, self.height].into_iter().flatten() {
            P::Width.accepts(side, "node.size")?;
        }
        check(in_range(self.depth, 0.0, camera::MAX_DEPTH), "node.depth")?;
        P::Rotation.accepts(self.rotation, "node.rotation")?;
        P::ScaleX.accepts(self.scale_x, "node.scale_x")?;
        P::ScaleY.accepts(self.scale_y, "node.scale_y")?;
        let pivot = |v: f64| in_range(v, -10.0, 10.0);
        check(pivot(self.pivot_x) && pivot(self.pivot_y), "node.pivot")?;
        P::Opacity.accepts(self.opacity, "node.opacity")?;
        P::Blur.accepts(self.blur, "node.blur")?;
        if let Some(shadow) = &self.shadow {
            shadow.validate("node.shadow")?;
        }
        if let Some(fill) = &self.fill {
            fill.validate()?;
        }
        if let Some(stroke) = &self.stroke {
            stroke.validate()?;
        }
        let coats = |more: usize, first: bool| more + usize::from(first) <= MAX_COATS;
        check(coats(self.fills.len(), self.fill.is_some()), "node.fills")?;
        check(
            coats(self.strokes.len(), self.stroke.is_some()),
            "node.strokes",
        )?;
        for coat in &self.fills {
            P::Opacity.accepts(coat.opacity, "node.fills")?;
            coat.look.validate()?;
        }
        for coat in &self.strokes {
            P::Opacity.accepts(coat.opacity, "node.strokes")?;
            coat.look.validate()?;
        }
        if let Some(corners) = self.corners {
            let round = matches!(
                self.kind,
                NodeKind::Rectangle { .. } | NodeKind::Image { .. }
            );
            check(round, "node.corners")?;
            for radius in corners {
                P::CornerRadius.accepts(radius, "node.corners")?;
            }
        }
        if let Some(photo) = &self.photo {
            check(matches!(self.kind, NodeKind::Image { .. }), "node.photo")?;
            photo.validate()?;
        }
        if let Some(brush) = &self.brush {
            brush::validate_strokes(&brush.strokes)?;
        }
        let sized = self.width.is_some() && self.height.is_some();
        let group = matches!(self.kind, NodeKind::Group { .. });
        if let Some(hand) = &self.hand {
            check(
                !group && !matches!(self.kind, NodeKind::Particles(_)),
                "node.hand",
            )?;
            hand.validate()?;
        }
        if let Some(scroll) = &self.scroll {
            let speeds = scroll.iter().all(|v| in_range(*v, -MAX_SCROLL, MAX_SCROLL));
            check(group && sized && speeds, "node.scroll")?;
        }
        let shape = match &self.kind {
            NodeKind::Group {
                stack,
                combine,
                children,
                ..
            } => {
                let gap = stack.is_none_or(|s| in_range(s.gap, -MAX_POSITION, MAX_POSITION));
                check(gap, "stack.gap")?;
                let room = |s: &Stack| s.padding.iter().all(|v| in_range(*v, 0.0, MAX_SIDE));
                check(stack.as_ref().is_none_or(room), "stack.padding")?;
                if combine.is_some() {
                    check(children.iter().all(Node::has_area), "group.combine")?;
                    check(self.scroll.is_none(), "group.combine")?;
                    // Its size may be that of what is in it.
                    return Ok(());
                }
                false
            }
            NodeKind::Text { content, fit, .. } => {
                content.validate()?;
                check(content.area.is_none(), "text.area")?;
                check(*fit == TextFit::Grow || sized, "node.size")?;
                false
            }
            NodeKind::Image { corner_radius, .. } => {
                P::CornerRadius.accepts(*corner_radius, "node.corner_radius")?;
                check(sized, "node.size")?;
                false
            }
            NodeKind::Chart { chart } => {
                chart.validate()?;
                check(sized, "node.size")?;
                false
            }
            NodeKind::Device(device) => {
                device.validate()?;
                check(sized, "node.size")?;
                false
            }
            NodeKind::Rectangle { corner_radius } => {
                P::CornerRadius.accepts(*corner_radius, "node.corner_radius")?;
                true
            }
            NodeKind::Ellipse {} => true,
            NodeKind::Mark(mark) => {
                mark.validate()?;
                check(self.fill.is_none() && self.fills.is_empty(), "node.fill")?;
                check(self.strokes.is_empty(), "node.strokes")?;
                return check(self.stroke.is_some(), "node.stroke");
            }
            NodeKind::Particles(particles) => {
                particles.validate()?;
                check(sized, "node.size")?;
                false
            }
            NodeKind::Painting { strokes } => {
                brush::validate_strokes(strokes)?;
                check(sized, "node.size")?;
                false
            }
            NodeKind::Polygon {
                points,
                inner_ratio,
            } => {
                check((3..=64).contains(points), "polygon.points")?;
                let ratio = inner_ratio.is_none_or(|v| in_range(v, 0.01, 1.0));
                check(ratio, "polygon.inner_ratio")?;
                true
            }
            NodeKind::Path { view, .. } => {
                let sides = view.is_none_or(|v| v.iter().all(|s| in_range(*s, 0.001, 1e6)));
                check(sides, "path.view")?;
                true
            }
        };
        check(!shape || sized, "node.size")?;
        check(shape || self.fill.is_none(), "node.fill")?;
        check(shape || self.stroke.is_none(), "node.stroke")?;
        check(shape || self.fills.is_empty(), "node.fills")?;
        check(shape || self.strokes.is_empty(), "node.strokes")
    }
}

/// Gives the nodes fresh ids and points the mattes among them at the new ones. `renames` collects
/// what changed.
pub(crate) fn refresh_nodes(
    nodes: &mut [Node],
    alloc: &mut dyn FnMut() -> Id,
    renames: &mut BTreeMap<Id, Id>,
) {
    visit_nodes_mut(nodes, &mut |node| {
        let old = std::mem::replace(&mut node.id, alloc());
        if old != unset() {
            renames.insert(old, node.id);
        }
    });
    visit_nodes_mut(nodes, &mut |node| {
        if let Some(matte) = &mut node.matte
            && let Some(fresh) = renames.get(&matte.node)
        {
            matte.node = *fresh;
        }
        if let NodeKind::Mark(mark) = &mut node.kind
            && let Some(fresh) = renames.get(&mark.on)
        {
            mark.on = *fresh;
        }
        if let NodeKind::Device(device) = &mut node.kind
            && let Some(Screen::Node { node }) = &mut device.screen
            && let Some(fresh) = renames.get(node)
        {
            *node = *fresh;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_names_round_trip() {
        for property in NodeProperty::all() {
            assert_eq!(property.name().parse(), Ok(property));
            let (min, max) = property.range();
            assert!(min < max);
        }
        assert!("nope".parse::<NodeProperty>().is_err());
    }

    #[test]
    fn a_plain_node_is_written_short() {
        let node = Node::new(NodeKind::Ellipse {}).at(1.0, 2.0, 3.0, 4.0);
        assert_eq!(
            serde_json::to_value(&node).unwrap(),
            serde_json::json!({
                "id": 0, "kind": {"type": "ellipse"},
                "x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0,
            })
        );
    }

    #[test]
    fn unknown_fields_of_every_kind_are_refused() {
        for kind in [
            r#"{"type":"ellipse","x":1}"#,
            r#"{"type":"group","children":[],"script":"x"}"#,
            r#"{"type":"html"}"#,
        ] {
            assert!(serde_json::from_str::<NodeKind>(kind).is_err(), "{kind}");
        }
    }
}
