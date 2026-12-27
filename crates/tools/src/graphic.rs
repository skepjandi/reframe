//! Graphics by chat. A model draws in SVG, which it knows, and gives the parts names; every later
//! edit names a part. Nothing here knows how a graphic is stored beyond its operations.

use std::collections::{BTreeMap, HashSet};

use reframe_core::graphic::combine::Combine;
use reframe_core::graphic::hand::{Hand, Mark, MarkShape, Particles, Weather};
use reframe_core::graphic::{Fit, Graphic, Hold, Node, NodeKind, NodeProperty, Outline, Pin};
use reframe_core::keyframe::{CurveEnd, Interpolation};
use reframe_core::motion::{self, Animation, AnimationSlot, Order, Parts, Spread};
use reframe_core::property::PropertyPath;
use reframe_core::visual::{AdjustmentParam, BlendMode};
use reframe_core::{Clip, ClipKind, Id, Operation, Project, Rgba, TICKS_PER_SECOND, Ticks};
use reframe_fx::filters;
use reframe_session::state::EditorState;
use reframe_vector::svg;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::edit::{Change, Ref, Setting};
use crate::error::{Result, ToolError};
use crate::layers::{self, Side};
use crate::read::{id, short};
use crate::time::{Time, show};

/// Parts that are told about after an edit.
const MOST_TOLD: usize = 60;
/// SVG longer than this is left out of an answer.
const MOST_SVG: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditGraphic {
    /// A few words for the user
    pub label: String,
    pub base_revision: u64,
    /// A graphic, title or sticker to change; else a new one, from `svg` or empty
    pub clip: Option<Ref>,
    pub at: Option<Time>,
    pub duration: Option<Time>,
    /// A `viewBox` like the video covers it, another shape stands in the middle. The `id` of a part is its name here. On top of a graphic it needs the same `viewBox`
    pub svg: Option<String>,
    pub edits: Option<Vec<GraphicEdit>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum When {
    In,
    Out,
    Loop,
    Once,
}

impl From<When> for AnimationSlot {
    fn from(when: When) -> AnimationSlot {
        match when {
            When::In => AnimationSlot::In,
            When::Out => AnimationSlot::Out,
            When::Loop => AnimationSlot::Loop,
            When::Once => AnimationSlot::Once,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Each {
    Child,
    Letter,
    Word,
    Line,
}

/// Parts are named by their name or number.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(inline)]
pub enum GraphicEdit {
    /// x, y, scale, rotation, opacity, fill, stroke, text, font_size, hand and more: `list_catalog` graphic_properties
    Set {
        node: String,
        changes: Vec<Change>,
    },
    /// Another one for the same `when` replaces it. Without `node` the whole graphic
    Animate {
        node: Option<String>,
        /// From `list_catalog` animations
        preset: String,
        when: When,
        duration: Option<Time>,
        /// For `out` back from the end; with `after` it may be negative
        delay: Option<Time>,
        /// The part whose movement has to be over first
        after: Option<String>,
        /// `ease-out`, `cubic-bezier(…)`, `easeOutBack`, `spring`…
        ease: Option<String>,
        /// 1 is usual
        strength: Option<f64>,
        /// Of a group or text, one after the other
        each: Option<Each>,
        /// From the first to the last of them
        over: Option<Time>,
        /// SVG `d`: the way to go or the shape to become
        d: Option<String>,
    },
    /// Takes movement away
    Still {
        node: Option<String>,
        when: Option<When>,
    },
    /// Puts it next to another part, into its group if it has one
    Order {
        node: String,
        above: Option<String>,
        below: Option<String>,
    },
    Remove {
        node: String,
    },
    /// A picture, by its number from `find_media`, as a part on top; without a size in the middle
    Place {
        media: Ref,
        name: Option<String>,
        x: Option<f64>,
        y: Option<f64>,
        width: Option<f64>,
        height: Option<f64>,
    },
    /// Another picture in the same part; all else stays
    Replace {
        node: String,
        media: Ref,
    },
    Group {
        nodes: Vec<String>,
        name: Option<String>,
    },
    Ungroup {
        node: String,
    },
    /// Right over the first one
    Duplicate {
        node: String,
        name: Option<String>,
    },
    /// Shows `node` only where the part `by` is, or where that is bright. Without `by` all of it again
    Mask {
        node: String,
        by: Option<String>,
        bright: Option<bool>,
        invert: Option<bool>,
    },
    /// Lines parts up with each other, one with the whole graphic, or makes the gaps between them equal
    Align {
        nodes: Vec<String>,
        to: Side,
    },
    /// Marks a part, or words of a text, by hand; it goes along
    Mark {
        on: String,
        shape: Shape,
        name: Option<String>,
        color: Option<String>,
        width: Option<f64>,
        /// Counted from 0
        first_word: Option<u16>,
        last_word: Option<u16>,
    },
    Particles {
        look: Falling,
        count: Option<u16>,
        name: Option<String>,
        colors: Option<Vec<String>>,
        speed: Option<f64>,
        size: Option<f64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Shape {
    Underline,
    Circle,
    Box,
    CrossOut,
    Highlight,
    Arrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Falling {
    Snow,
    Rain,
    Dust,
    Confetti,
    Sparks,
    Bubbles,
}

/// What happened, besides the receipt.
pub struct Done {
    pub clip: Id,
    pub notes: Vec<String>,
}

pub fn run(state: &mut EditorState, args: &EditGraphic) -> Result<Done> {
    let mut notes = Vec::new();
    let known = match &args.clip {
        Some(clip) => nodes_of_still(state, id(clip, "clip")?),
        None => HashSet::new(),
    };
    let clip = match (&args.clip, &args.svg) {
        (Some(clip), _) => {
            let clip = opened(state, id(clip, "clip")?)?;
            if let Some(text) = &args.svg {
                let drawn = drawing(state, text, &mut notes)?;
                add(state, clip, drawn)?;
            }
            clip
        }
        (None, Some(text)) => {
            let drawn = drawing(state, text, &mut notes)?;
            new(state, args, drawn)?
        }
        // Snow over the video needs no drawing.
        (None, None) if args.edits.iter().flatten().next().is_some() => {
            let canvas = &state.project().canvas;
            let empty = Graphic::new(f64::from(canvas.width), f64::from(canvas.height));
            new(state, args, empty)?
        }
        (None, None) => {
            let reason = "give the `clip` to change, or `svg` for a new one";
            return Err(ToolError::invalid(reason).at("clip"));
        }
    };
    for (index, edit) in args.edits.iter().flatten().enumerate() {
        let mut work = Work {
            state: &mut *state,
            clip,
        };
        work.edit(edit).map_err(|error| ToolError {
            edit: Some(index + 1),
            ..error
        })?;
    }
    for node in nodes_of_still(state, clip).difference(&known) {
        let changes = [("by_agent".to_owned(), true.into())].into_iter().collect();
        let node = *node;
        state.apply(Operation::UpdateNode {
            clip,
            node,
            changes,
        })?;
    }
    Ok(Done { clip, notes })
}

/// Empty when the clip is in the video: only a design tells who made its layers.
fn nodes_of_still(state: &EditorState, clip: Id) -> HashSet<Id> {
    let still = state.project().still_of(clip);
    let mut nodes = HashSet::new();
    if let Some(graphic) = still.and_then(|still| still.graphic()) {
        graphic.visit(&mut |node| {
            nodes.insert(node.id);
        });
    }
    nodes
}

fn drawing(state: &EditorState, text: &str, notes: &mut Vec<String>) -> Result<Graphic> {
    let media = layers::media(state);
    let read = svg::read_with_media(text.as_bytes(), &media);
    let read = read.map_err(|error| ToolError::invalid(error.to_string()).at("svg"))?;
    if !read.pictures.is_empty() {
        let reason = "a picture comes from the project: <image href=\"media:12\" …>, with a number from `find_media`; filters and patterns cannot be drawn";
        return Err(ToolError::invalid(reason).at("svg"));
    }
    layers::known(&media, &read.graphic).map_err(|error| error.at("svg"))?;
    notes.extend(read.notes);
    if !read.keyframes.is_empty() {
        notes.push("the movement in the SVG is left out; use `animate`".to_owned());
    }
    Ok(read.graphic)
}

/// The clip, made a graphic when it was a title or a sticker.
fn opened(state: &mut EditorState, id: Id) -> Result<Id> {
    let project = state.project();
    let clip = project.clip(id).ok_or_else(|| {
        let tracks = project.timeline.tracks();
        let graphics = tracks.flat_map(|(track, _)| &track.clips);
        let graphics = graphics.filter(|clip| matches!(clip.kind, ClipKind::Graphic(_)));
        ToolError::unknown(
            "graphic",
            &id.to_string(),
            graphics.map(|c| c.id.to_string()),
        )
        .at("clip")
    })?;
    if !matches!(clip.kind, ClipKind::Graphic(_)) {
        state
            .apply(Operation::ConvertToGraphic { clip: id })
            .map_err(|error| ToolError::from(error).at("clip"))?;
    }
    Ok(id)
}

fn new(state: &mut EditorState, args: &EditGraphic, mut graphic: Graphic) -> Result<Id> {
    let canvas = &state.project().canvas;
    let rate = canvas.frame_rate;
    let shape = f64::from(canvas.width) / f64::from(canvas.height);
    let covers = (graphic.width / graphic.height / shape - 1.0).abs() < 0.02;
    graphic.fit = if covers { Fit::Canvas } else { Fit::Own };
    let time = |time: &Option<Time>, field: &str| {
        let time = time.as_ref().map(|time| time.ticks(rate));
        time.transpose().map_err(|error| error.at(field))
    };
    let at = time(&args.at, "at")?;
    let at = at.ok_or_else(|| ToolError::invalid("say when it begins").at("at"))?;
    let duration = time(&args.duration, "duration")?;
    let made = state.add_graphic(graphic, at, duration)?;
    let mut made = made.created.into_iter().map(Id);
    let clip = made.find(|id| state.project().clip(*id).is_some());
    clip.ok_or_else(|| ToolError::not_now("the graphic could not be placed"))
}

fn add(state: &mut EditorState, clip: Id, drawn: Graphic) -> Result<()> {
    let there = graphic(state, clip)?;
    let size = (there.width, there.height);
    if (drawn.width - size.0).abs() > 0.5 || (drawn.height - size.1).abs() > 0.5 {
        let reason = format!(
            "its viewBox has to be 0 0 {} {}, like the graphic",
            size.0, size.1
        );
        return Err(ToolError::invalid(reason).at("svg"));
    }
    // A shape that cuts its neighbour has to stay beside it.
    let cuts = drawn.nodes.iter().any(|node| node.matte.is_some());
    let nodes = match cuts {
        true => vec![Node::new(NodeKind::Group {
            combine: None,
            stack: None,
            clip: false,
            children: drawn.nodes,
        })],
        false => drawn.nodes,
    };
    for node in nodes {
        let op = Operation::AddNode {
            clip,
            parent: None,
            index: None,
            node: Box::new(node),
        };
        state
            .apply(op)
            .map_err(|error| ToolError::from(error).at("svg"))?;
    }
    Ok(())
}

fn graphic(state: &EditorState, clip: Id) -> Result<&Graphic> {
    match state.project().clip(clip).map(|clip| &clip.kind) {
        Some(ClipKind::Graphic(graphic)) => Ok(graphic),
        _ => Err(ToolError::invalid("this clip is no graphic").at("clip")),
    }
}

pub(crate) struct Work<'a> {
    pub state: &'a mut EditorState,
    pub clip: Id,
}

impl Work<'_> {
    pub fn graphic(&self) -> Result<&Graphic> {
        graphic(self.state, self.clip)
    }

    pub fn op(&mut self, op: Operation) -> Result<()> {
        self.state.apply(op)?;
        Ok(())
    }

    pub fn clip(&self) -> Result<&Clip> {
        let clip = self.state.project().clip(self.clip);
        clip.ok_or_else(|| ToolError::invalid("the graphic is gone").at("clip"))
    }

    /// The part with this name or number.
    pub fn node(&self, given: &str, field: &str) -> Result<Node> {
        part(self.graphic()?, given)
            .cloned()
            .map_err(|error| error.at(field))
    }

    fn edit(&mut self, edit: &GraphicEdit) -> Result<()> {
        match edit {
            GraphicEdit::Set { node, changes } => {
                if changes.is_empty() {
                    return Err(ToolError::invalid("nothing to change").at("changes"));
                }
                for change in changes {
                    let node = self.node(node, "node")?;
                    self.set(&node, change)
                        .map_err(|error| error.at(&change.property))?;
                }
                Ok(())
            }
            GraphicEdit::Animate { .. } => self.animate(edit),
            GraphicEdit::Still { node, when } => {
                let node = self.opt_node(node.as_deref())?;
                let slot = when.map(AnimationSlot::from);
                let animations = self.clip()?.animations.iter();
                let mine =
                    animations.filter(|a| a.node == node && slot.is_none_or(|slot| a.slot == slot));
                // From the last: an earlier one may be what a later one waits for.
                let ids: Vec<Id> = mine.map(|animation| animation.id).rev().collect();
                if ids.is_empty() {
                    return Err(ToolError::invalid("nothing moves it").at("node"));
                }
                for animation in ids {
                    self.op(Operation::RemoveAnimation {
                        clip: self.clip,
                        animation,
                    })?;
                }
                Ok(())
            }
            GraphicEdit::Order { node, above, below } => {
                let node = self.node(node, "node")?.id;
                let (parent, index) = self.beside(node, above.as_deref(), below.as_deref())?;
                self.op(Operation::MoveNode {
                    clip: self.clip,
                    node,
                    parent,
                    index: Some(index),
                })
            }
            GraphicEdit::Place {
                media,
                name,
                x,
                y,
                width,
                height,
            } => self.place(media, name.as_deref(), [*x, *y, *width, *height]),
            GraphicEdit::Replace { node, media } => self.replace(node, media),
            GraphicEdit::Group { nodes, name } => self.group(nodes, name.as_deref()),
            GraphicEdit::Ungroup { node } => self.ungroup(node),
            GraphicEdit::Duplicate { node, name } => self.duplicate(node, name.as_deref()),
            GraphicEdit::Mask {
                node,
                by,
                bright,
                invert,
            } => {
                let (bright, invert) = (*bright == Some(true), *invert == Some(true));
                self.mask(node, by.as_deref(), bright, invert)
            }
            GraphicEdit::Align { nodes, to } => self.align(nodes, *to),
            GraphicEdit::Mark {
                on,
                shape,
                name,
                color,
                width,
                first_word,
                last_word,
            } => {
                let on = self.node(on, "on")?;
                let first = first_word.or(*last_word);
                let words = first.map(|first| [first, last_word.unwrap_or(first)]);
                let color = color.as_deref().unwrap_or("#ff5252");
                let color = hex(color).ok_or_else(|| {
                    ToolError::invalid("a colour is written as #rrggbb").at("color")
                })?;
                let nodes = &self.graphic()?.nodes;
                let (parent, order) = around(nodes, None, on.id)
                    .ok_or_else(|| ToolError::invalid("this part is gone").at("on"))?;
                let place = order.iter().position(|id| *id == on.id);
                let usual = place_size(&on);
                let node = Node {
                    name: name.clone().unwrap_or_default(),
                    stroke: Some(Outline::new(color, width.unwrap_or(usual * 0.08))),
                    hand: Some(Hand {
                        rough: 1.0,
                        ..Hand::default()
                    }),
                    ..Node::new(NodeKind::Mark(Mark {
                        on: on.id,
                        shape: match shape {
                            Shape::Underline => MarkShape::Underline,
                            Shape::Circle => MarkShape::Circle,
                            Shape::Box => MarkShape::Box,
                            Shape::CrossOut => MarkShape::CrossOut,
                            Shape::Highlight => MarkShape::Highlight,
                            Shape::Arrow => MarkShape::Arrow,
                        },
                        words,
                        gap: 0.0,
                    }))
                };
                // A highlighter is under the letters, everything else over them.
                let over = usize::from(*shape != Shape::Highlight);
                self.op(Operation::AddNode {
                    clip: self.clip,
                    parent,
                    index: place.map(|place| place + over),
                    node: Box::new(node),
                })
            }
            GraphicEdit::Particles {
                look,
                count,
                name,
                colors,
                speed,
                size,
            } => {
                let colors = colors.iter().flatten().map(|color| hex(color));
                let colors: Option<Vec<Rgba>> = colors.collect();
                let colors = colors.ok_or_else(|| {
                    ToolError::invalid("a colour is written as #rrggbb").at("colors")
                })?;
                let graphic = self.graphic()?;
                let (width, height) = (graphic.width, graphic.height);
                let particles = Particles {
                    look: match look {
                        Falling::Snow => Weather::Snow,
                        Falling::Rain => Weather::Rain,
                        Falling::Dust => Weather::Dust,
                        Falling::Confetti => Weather::Confetti,
                        Falling::Sparks => Weather::Sparks,
                        Falling::Bubbles => Weather::Bubbles,
                    },
                    count: count.unwrap_or(120),
                    speed: speed.unwrap_or(1.0),
                    size: size.unwrap_or(1.0),
                    wind: 0.0,
                    colors,
                    seed: 0,
                };
                let node = Node {
                    name: name.clone().unwrap_or_default(),
                    pin: Pin {
                        x: Hold::Stretch,
                        y: Hold::Stretch,
                    },
                    ..Node::new(NodeKind::Particles(particles)).at(0.0, 0.0, width, height)
                };
                self.op(Operation::AddNode {
                    clip: self.clip,
                    parent: None,
                    index: None,
                    node: Box::new(node),
                })
            }
            GraphicEdit::Remove { node } => {
                let node = self.node(node, "node")?.id;
                self.op(Operation::DeleteNode {
                    clip: self.clip,
                    node,
                })
            }
        }
    }

    fn opt_node(&self, given: Option<&str>) -> Result<Option<Id>> {
        given
            .map(|given| Ok(self.node(given, "node")?.id))
            .transpose()
    }

    fn set(&mut self, node: &Node, change: &Change) -> Result<()> {
        if change.property == "d" {
            let Setting::Text(data) = &change.value else {
                return Err(ToolError::invalid("`d` is an SVG path"));
            };
            self.state.set_path(self.clip, node.id, data)?;
            return Ok(());
        }
        if change.property == "combine"
            && matches!(&change.value, Setting::Text(how) if how == "flatten")
        {
            self.state.flatten_node(self.clip, node.id)?;
            return Ok(());
        }
        if change.property == "cutout" && Value::from(&change.value) == true {
            self.state.ready_to_cut_out()?;
        }
        let (moving, changes) = changed(node, &change.property, &change.value)?;
        let keyframes = &self.clip()?.keyframes;
        let keyed = |property: &&NodeProperty| {
            keyframes.contains_key(&PropertyPath::Node {
                node: node.id,
                property: **property,
            })
        };
        if let Some(property) = moving.iter().find(keyed) {
            let path = PropertyPath::Node {
                node: node.id,
                property: *property,
            };
            let reason = format!("{path} has keyframes, which win; change those");
            return Err(ToolError::invalid(reason));
        }
        self.op(Operation::UpdateNode {
            clip: self.clip,
            node: node.id,
            changes,
        })
    }

    fn animate(&mut self, edit: &GraphicEdit) -> Result<()> {
        let GraphicEdit::Animate {
            node,
            preset,
            when,
            duration,
            delay,
            after,
            ease,
            strength,
            each,
            over,
            d,
        } = edit
        else {
            return Ok(());
        };
        let rate = self.state.project().canvas.frame_rate;
        let slot = AnimationSlot::from(*when);
        if !motion::is_known(slot, preset) {
            let known = known(slot);
            return Err(ToolError::unknown("animation", preset, known).at("preset"));
        }
        shape_for(preset, d.as_deref()).map_err(|error| error.at("d"))?;
        let node = self.opt_node(node.as_deref())?;
        let time = |time: &Option<Time>, field: &str, usual: i64| -> Result<Ticks> {
            let time = time.as_ref().map(|time| time.signed(rate)).transpose();
            Ok(time.map_err(|e| e.at(field))?.unwrap_or(Ticks(usual)))
        };
        let usual = match slot {
            AnimationSlot::In => TICKS_PER_SECOND / 2,
            AnimationSlot::Out => TICKS_PER_SECOND * 3 / 10,
            AnimationSlot::Loop => TICKS_PER_SECOND * 2,
            // A camera move is as long as the clip, whatever this is.
            AnimationSlot::Once | AnimationSlot::Whole => TICKS_PER_SECOND * 4 / 5,
        };
        let mut new = Animation::new(preset, slot, time(duration, "duration", usual)?);
        new.node = node;
        new.delay = time(delay, "delay", 0)?;
        new.strength = strength.unwrap_or(1.0);
        new.path.clone_from(d);
        new.ease = ease.as_deref().map(ease_of).transpose()?;
        if let Some(each) = each {
            new.spread = Some(Spread {
                over: match each {
                    Each::Child => Parts::Children,
                    Each::Letter => Parts::Letters,
                    Each::Word => Parts::Words,
                    Each::Line => Parts::Lines,
                },
                time: time(over, "over", TICKS_PER_SECOND / 2)?,
                from: Order::First,
            });
        }
        let animations = &self.clip()?.animations;
        let same = |a: &&Animation| a.node == node && a.slot == slot;
        let old = animations.iter().find(same);
        let old = old.filter(|_| slot != AnimationSlot::Once);
        if let Some(after) = after {
            let other = self.node(after, "after")?.id;
            let leaves = |slot| slot == AnimationSlot::Out;
            // One that is replaced keeps its place in the list, and can only wait for one before it.
            let until = old.and_then(|old| animations.iter().position(|a| a.id == old.id));
            let mut before = animations[..until.unwrap_or(animations.len())].iter().rev();
            let other = before.find(|a| a.node == Some(other) && leaves(a.slot) == leaves(slot));
            let other = other.ok_or_else(|| {
                let reason =
                    format!("{after:?} has no movement of this kind yet; animate it first");
                ToolError::invalid(reason).at("after")
            })?;
            new.after = Some(motion::After {
                animation: other.id,
                at: motion::Mark::End,
            });
        } else if new.delay < Ticks::ZERO {
            let reason = "only with `after` it can begin earlier";
            return Err(ToolError::invalid(reason).at("delay"));
        }
        let Some(old) = old.map(|old| old.id) else {
            return self.op(Operation::AddAnimations {
                clip: self.clip,
                animations: vec![new],
            });
        };
        // The same animation with other values, so that what waits for it goes on waiting.
        let written = serde_json::to_value(&new).ok();
        let Some(Value::Object(mut changes)) = written else {
            return Err(ToolError::invalid("this movement cannot be written down"));
        };
        changes.remove("id");
        for field in [
            "delay", "ease", "strength", "seed", "hold", "spread", "after", "path", "turn",
            "listen",
        ] {
            changes.entry(field).or_insert(Value::Null);
        }
        self.op(Operation::UpdateAnimation {
            clip: self.clip,
            animation: old,
            changes,
        })
    }
}

/// How high the letters of a part are, or something like it.
fn place_size(node: &Node) -> f64 {
    match &node.kind {
        NodeKind::Text { content, .. } => content.size,
        _ => node.height.unwrap_or(40.0).clamp(20.0, 100.0),
    }
}

/// A colour as CSS writes it in digits, the short way too.
fn hex(text: &str) -> Option<Rgba> {
    let digits = text.trim().trim_start_matches('#');
    let long: String = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        _ => digits.to_owned(),
    };
    format!("#{long}").parse().ok()
}

/// The list a node is in, from the bottom to the top, and the group that has it.
pub fn around(nodes: &[Node], parent: Option<Id>, id: Id) -> Option<(Option<Id>, Vec<Id>)> {
    if nodes.iter().any(|node| node.id == id) {
        return Some((parent, nodes.iter().map(|node| node.id).collect()));
    }
    let mut groups = nodes.iter();
    groups.find_map(|node| around(node.children(), Some(node.id), id))
}

pub fn known(slot: AnimationSlot) -> Vec<String> {
    let names: Vec<&str> = match slot {
        AnimationSlot::In | AnimationSlot::Out => {
            [&motion::IN_OUT[..], &motion::IN_OUT_PARTS[..]].concat()
        }
        AnimationSlot::Loop => motion::LOOPS.to_vec(),
        AnimationSlot::Once => motion::ONCE.to_vec(),
        // Camera moves are edits of the timeline.
        AnimationSlot::Whole => Vec::new(),
    };
    let names = names.into_iter().chain(motion::PATHS);
    names.map(str::to_owned).collect()
}

/// A part of a graphic, by its number or its name.
pub fn part<'a>(graphic: &'a Graphic, given: &str) -> Result<&'a Node> {
    let number = given.parse().ok().map(Id);
    let mut all: Vec<&Node> = Vec::new();
    graphic.visit(&mut |node| all.push(node));
    if let Some(node) = all.iter().find(|node| Some(node.id) == number) {
        return Ok(node);
    }
    let named: Vec<&&Node> = all.iter().filter(|node| node.name == given).collect();
    match named.as_slice() {
        [one] => Ok(one),
        [] => {
            let known = all.iter().map(|node| match node.name.as_str() {
                "" => node.id.to_string(),
                name => name.to_owned(),
            });
            Err(ToolError::unknown("part", given, known))
        }
        many => {
            let ids: Vec<String> = many.iter().map(|node| node.id.to_string()).collect();
            let reason = format!("{given:?} is the name of parts {}", ids.join(" and "));
            Err(ToolError::invalid(reason))
        }
    }
}

/// What `set` can change, for `list_catalog`.
pub fn properties() -> Vec<Value> {
    let about = |name: &str| match name {
        "scale" => "1 is as drawn",
        "radius" => {
            "of the corners of a rectangle or picture; or four: upper left, upper right, lower right, lower left"
        }
        "safe" => "true: stays off the edges of the video",
        "depth" => "with a camera move: 0 stands still, 1 goes along, more is in front",
        "pin_x" | "pin_y" => {
            "start, center, end, stretch or scale: what it holds on to when the video gets another shape"
        }
        "hand" => "pen, marker, pencil, chalk or none: looks drawn by hand",
        "shading" => "solid, hachure, cross or scribble, for a shape with a hand",
        "rough" => "how far the lines of a hand stray, 1 is usual",
        "boil" => "seconds for each drawing, so that the lines tremble; 0 stands still",
        "scroll_x" | "scroll_y" => "units a second: a group with a size runs by without an end",
        "fill" | "stroke" => {
            "#rrggbb, linear-gradient(90deg, #rrggbb, #rrggbb 80%), radial-gradient(#rrggbb, #rrggbb), conic-gradient(from 90deg, #rrggbb, #rrggbb) or none"
        }
        "more_fills" => {
            "over `fill`, from the lowest, with `;` between: a colour or gradient, then a blend mode and a strength if wanted, such as #ff0000 multiply 50%; none"
        }
        "more_strokes" => {
            "over `stroke`, the same way with the width and the side after the colour, such as #ffffff 12; #000000 4 inside 50%; none"
        }
        "exposure" | "brightness" | "contrast" | "highlights" | "shadows" | "saturation"
        | "temperature" | "tint" => "of a picture, -100 to 100",
        "sharpen" | "vignette" | "grain" => "of a picture, 0 to 100",
        "hue" => "of a picture, -180 to 180 degrees",
        "crop" => {
            "of a picture: what is cut off as parts of it, top, right, bottom and left, such as 0.1 0 0.1 0; none"
        }
        "straighten" => "of a picture: clockwise degrees, -45 to 45; its corners stay filled",
        "quarter_turns" => "of a picture: 0 to 3, clockwise",
        "mirror" => "of a picture: across, down, both or none",
        "focus" => {
            "of a picture that is larger than its box: which part is seen, across and down, 0 to 1, such as 0.5 0"
        }
        "filter" => "of a picture: one of the catalogue and its strength, such as mono 80%; none",
        "lut" => "of a picture: the number of a LUT in the media; none",
        "cutout" => "of a picture: true shows only the subject",
        "parts" => {
            "of a picture, changes to parts of it with `;` between: circle, linear, mirror, rectangle or heart, middle x and y, width and height as parts of the picture, softness, then what changes, such as circle 0.3 0.4 0.5 0.5 40 exposure 20 contrast 10; invert after the shape means everything else; none"
        }
        "hide" => {
            "hides parts under strokes with `;` between: breadth and softness, both 0 to 1, a colon, then points across and down as parts of its box, such as 0.1 0.5: 0.2 0.3, 0.4 0.5; none shows everything"
        }
        "repairs" => {
            "of a picture, covers places with others, with `;` between: heal (matched to its surroundings) or clone, breadth, how far right and down it takes from, a colon, then points across and down, all as parts of the picture, such as heal 0.05 0.1 0: 0.4 0.5, 0.45 0.5; none"
        }
        "stroke_align" => "center, inside or outside of the edge of a closed shape",
        "padding" => {
            "of a stack: room inside of its edges, one number or top, right, bottom and left"
        }
        "wrap" => "true: a stack with a size goes on in another row when it is full",
        "grow" => {
            "of a part in a stack: across, down, both or none; it takes the room that is left"
        }
        "pivot_x" | "pivot_y" => "what it turns about, 0 to 1 of its box",
        "blend" => "normal, multiply, screen, overlay, soft_light and the others known from photos",
        "shadow" => "right, down, blur and colour, such as 4 6 12 #00000080, or none",
        "dash" => "lengths of dashes and gaps, such as 12 6, or none",
        "cap" => "butt, round or square",
        "join" => "miter, round or bevel",
        "fit" => "of a picture in its box: contain, cover or stretch",
        "clip" => "true: a group hides what is outside of its box",
        "stack" => "row, column or none: a group lays its parts out one after the other",
        "gap" => "between the parts of a stack",
        "align" => "left, center or right",
        "combine" => {
            "of a group: unite, subtract (from the lowest), intersect or exclude makes one shape of what is in it, with its own fill and stroke; none; flatten makes one path"
        }
        "d" => "the outline of a shape or path as an SVG path, from the corner of its box",
        _ => "",
    };
    let entry = |name: &&str| match about(name) {
        "" => json!(name),
        about => json!({ "property": name, "is": about }),
    };
    PROPERTIES.iter().map(entry).collect()
}

/// Whether `d` is there for the presets that need one, and for no other.
fn shape_for(preset: &str, d: Option<&str>) -> Result<()> {
    let what = match preset {
        "path" => "the way to go",
        "morph" => "the shape to become",
        _ if d.is_some() => {
            let only = motion::PATHS.map(|preset| format!("`{preset}`"));
            let reason = format!("`d` is only for {}", only.join(" and "));
            return Err(ToolError::invalid(reason));
        }
        _ => return Ok(()),
    };
    let Some(d) = d else {
        let reason =
            format!("`{preset}` needs `d`: {what} as an SVG path, such as \"M0 0 L100 50\"");
        return Err(ToolError::invalid(reason));
    };
    let read = reframe_core::graphic::path::Path::parse(d).map(drop);
    read.map_err(|error| ToolError::invalid(format!("`d` is no SVG path: {error}")))
}

/// A change as `UpdateNode` takes it, and the values with keyframes of their own that it is about.
fn changed(
    node: &Node,
    property: &str,
    value: &Setting,
) -> Result<(Vec<NodeProperty>, Map<String, Value>)> {
    use NodeProperty as P;
    let is_text = matches!(node.kind, NodeKind::Text { .. });
    let plain = Value::from(value);
    let nothing = matches!(value, Setting::Text(text) if text == "none" || text.is_empty());
    let color = || -> Result<Value> {
        let Setting::Text(text) = value else {
            return Err(ToolError::invalid("a colour is written as #rrggbb"));
        };
        let color = hex(text);
        let color = color.ok_or_else(|| ToolError::invalid("a colour is written as #rrggbb"))?;
        Ok(color.to_string().into())
    };
    let paint = || match value {
        Setting::Text(text) => paint_of(text),
        _ => Err(ToolError::invalid(NO_PAINT)),
    };
    let content = |field: &str, value: Value| {
        if is_text {
            Ok(json!({ "kind": { "content": { field: value } } }))
        } else {
            Err(ToolError::invalid(format!("`{property}` is for text")))
        }
    };
    let (moving, changes) = match property {
        "x" | "y" | "name" | "hidden" | "safe" => (vec![], json!({ property: plain })),
        "width" => (vec![P::Width], json!({ property: plain })),
        "height" => (vec![P::Height], json!({ property: plain })),
        "rotation" => (vec![P::Rotation], json!({ property: plain })),
        "opacity" => (vec![P::Opacity], json!({ property: plain })),
        "depth" => (vec![], json!({ property: plain })),
        "blur" => (vec![P::Blur], json!({ property: plain })),
        "scale" => (
            vec![P::ScaleX, P::ScaleY],
            json!({ "scale_x": plain, "scale_y": plain }),
        ),
        "scale_x" => (vec![P::ScaleX], json!({ property: plain })),
        "scale_y" => (vec![P::ScaleY], json!({ property: plain })),
        "pivot_x" | "pivot_y" => (vec![], json!({ property: plain })),
        "blend" => {
            let known = serde_json::from_value::<BlendMode>(plain.clone()).is_ok();
            if !known {
                let all = BlendMode::ALL
                    .iter()
                    .filter_map(|mode| serde_json::to_value(mode).ok());
                let all = all.filter_map(|mode| mode.as_str().map(str::to_owned));
                let given = plain.as_str().unwrap_or_default();
                return Err(ToolError::unknown("blend mode", given, all));
            }
            (vec![], json!({ "blend": plain }))
        }
        "shadow" if is_text => {
            let shadow = if nothing {
                Value::Null
            } else {
                shadow_of(value)?
            };
            (vec![], content("shadow", shadow)?)
        }
        "shadow" if nothing => (vec![], json!({ "shadow": null })),
        "shadow" => (vec![], json!({ "shadow": shadow_of(value)? })),
        "dash" | "cap" | "join" | "stroke_align" if node.stroke.is_none() => {
            return Err(ToolError::invalid("give it a `stroke` first"));
        }
        "dash" => {
            let lengths = plain.to_string();
            let lengths = lengths.trim_matches('"').split([' ', ',']);
            let lengths = lengths.filter(|part| !part.is_empty() && *part != "none");
            let lengths: Option<Vec<f64>> = lengths.map(|part| part.parse().ok()).collect();
            let lengths = lengths.ok_or_else(|| {
                ToolError::invalid("lengths of dashes and gaps, such as \"12 6\", or none")
            })?;
            (vec![], json!({ "stroke": { "dash": lengths } }))
        }
        "cap" | "join" => (vec![], json!({ "stroke": { property: plain } })),
        "stroke_align" => (vec![], json!({ "stroke": { "align": plain } })),
        "more_fills" | "more_strokes" => {
            let Setting::Text(text) = value else {
                return Err(ToolError::invalid(NO_PAINT));
            };
            let parts = text.split(';').map(str::trim);
            let parts = parts.filter(|part| !part.is_empty() && *part != "none");
            let line = property == "more_strokes";
            let coats: Result<Vec<Value>> = parts.map(|part| coat_of(part, line)).collect();
            let field = if line { "strokes" } else { "fills" };
            (vec![], json!({ field: coats? }))
        }
        "hide" => {
            let strokes = listed(&plain, |text| {
                let (look, way) = stroke_of(text)?;
                let [size, softness] = look[..] else {
                    return Err(ToolError::invalid(NO_STROKE));
                };
                Ok(json!({ "points": way, "size": size, "softness": softness, "erase": true }))
            })?;
            let brush = match strokes.is_empty() {
                true => Value::Null,
                false => json!({ "full": true, "strokes": strokes }),
            };
            (vec![], json!({ "brush": brush }))
        }
        _ if PHOTO.contains(&property) => {
            if !matches!(node.kind, NodeKind::Image { .. }) {
                let reason = format!("`{property}` is for pictures");
                return Err(ToolError::invalid(reason));
            }
            let (moving, photo) = photo_change(node, property, value, &plain, nothing)?;
            (moving, json!({ "photo": photo }))
        }
        "fit" if matches!(node.kind, NodeKind::Image { .. }) => {
            (vec![], json!({ "kind": { "fit": plain } }))
        }
        "fit" => return Err(ToolError::invalid("only pictures have a `fit`")),
        "clip" | "gap" | "stack" | "combine" | "padding" | "wrap"
            if !matches!(node.kind, NodeKind::Group { .. }) =>
        {
            return Err(ToolError::invalid(format!("`{property}` is for groups")));
        }
        "combine" if nothing => (
            vec![],
            json!({
                "kind": { "combine": null },
                "fill": null, "stroke": null, "fills": null, "strokes": null,
            }),
        ),
        "combine" => {
            let how = plain.as_str().unwrap_or_default();
            let all = Combine::ALL.map(|how| how.name().to_owned());
            let how = Combine::from_name(how)
                .ok_or_else(|| ToolError::unknown("way to combine", how, all))?;
            (vec![], json!({ "kind": { "combine": how } }))
        }
        "clip" => (vec![], json!({ "kind": { "clip": plain } })),
        "stack" if nothing => (vec![], json!({ "kind": { "stack": null } })),
        "stack" => (
            vec![],
            json!({ "kind": { "stack": { "direction": plain } } }),
        ),
        "gap" | "padding" | "wrap" => match &node.kind {
            NodeKind::Group { stack: Some(_), .. } => {
                let value = match property {
                    "padding" => json!(four(value, "padding")?),
                    _ => plain,
                };
                (vec![], json!({ "kind": { "stack": { property: value } } }))
            }
            _ => return Err(ToolError::invalid("make it a `stack` first")),
        },
        "grow" => {
            let [x, y] = sides(&plain)?;
            (vec![], json!({ "grow": { "x": x, "y": y } }))
        }
        "pin_x" => (vec![], json!({ "pin": { "x": plain } })),
        "pin_y" => (vec![], json!({ "pin": { "y": plain } })),
        "fill" if is_text => {
            let paint = paint()?;
            let (color, fill) = match paint["type"].as_str() {
                Some("solid") => (paint["color"].clone(), Value::Null),
                _ => (paint["stops"][0]["color"].clone(), paint),
            };
            let look = json!({ "color": color, "fill": fill });
            (vec![P::TextColor], json!({ "kind": { "content": look } }))
        }
        "fill" if nothing => (vec![P::FillColor], json!({ "fill": null })),
        "fill" => (vec![P::FillColor], json!({ "fill": paint()? })),
        "stroke" if nothing && is_text => (vec![], content("stroke", Value::Null)?),
        "stroke" if nothing => (vec![P::StrokeColor], json!({ "stroke": null })),
        "stroke" if is_text => {
            let width = text_stroke(node).map_or(4.0, |stroke| stroke.width);
            let stroke = json!({ "color": color()?, "width": width });
            (vec![], content("stroke", stroke)?)
        }
        "stroke" => {
            let width = node.stroke.as_ref().map_or(4.0, |stroke| stroke.width);
            (
                vec![P::StrokeColor],
                json!({ "stroke": { "paint": paint()?, "width": width } }),
            )
        }
        "stroke_width" if is_text && text_stroke(node).is_some() => {
            (vec![], content("stroke", json!({ "width": plain }))?)
        }
        "stroke_width" if node.stroke.is_some() => (
            vec![P::StrokeWidth],
            json!({ "stroke": { "width": plain } }),
        ),
        "stroke_width" => return Err(ToolError::invalid("give it a `stroke` first")),
        "radius" => match node.kind {
            NodeKind::Rectangle { .. } | NodeKind::Image { .. } => {
                let radii = four(value, "radius")?;
                match radii.iter().all(|radius| *radius == radii[0]) {
                    true => (
                        vec![P::CornerRadius],
                        json!({ "kind": { "corner_radius": radii[0] }, "corners": null }),
                    ),
                    false => (vec![P::CornerRadius], json!({ "corners": radii })),
                }
            }
            _ => {
                return Err(ToolError::invalid(
                    "only rectangles and pictures have corners",
                ));
            }
        },
        "hand" if nothing => (vec![], json!({ "hand": null })),
        "hand" => (vec![], json!({ "hand": { "tool": plain } })),
        "shading" | "rough" if node.hand.is_none() => {
            return Err(ToolError::invalid("choose a `hand` first"));
        }
        "boil" if node.hand.is_none() => {
            return Err(ToolError::invalid("choose a `hand` first"));
        }
        "shading" | "rough" => (vec![], json!({ "hand": { property: plain } })),
        "boil" => {
            let seconds = plain.as_f64().filter(|s| (0.0..=10.0).contains(s));
            let seconds = seconds.ok_or_else(|| ToolError::invalid("0 to 10 seconds"))?;
            let ticks = (seconds * TICKS_PER_SECOND as f64).round() as i64;
            (vec![], json!({ "hand": { "boil": ticks } }))
        }
        "scroll_x" | "scroll_y" => {
            let mut scroll = node.scroll.unwrap_or_default();
            let speed = plain.as_f64();
            let speed = speed.ok_or_else(|| ToolError::invalid("units for each second"))?;
            scroll[usize::from(property == "scroll_y")] = speed;
            (vec![], json!({ "scroll": scroll }))
        }
        "text" => (vec![], content("text", plain)?),
        "font_family" => (vec![], content("font_family", plain)?),
        "font_size" => (vec![P::TextSize], content("size", plain)?),
        "font_weight" => (vec![P::TextWeight], content("weight", plain)?),
        "italic" | "align" | "letter_spacing" | "line_spacing" => {
            (vec![], content(property, plain)?)
        }
        _ => {
            let known = PROPERTIES.iter().map(|name| (*name).to_owned());
            return Err(ToolError::unknown("property", property, known));
        }
    };
    match changes {
        Value::Object(changes) => Ok((moving, changes)),
        _ => Err(ToolError::invalid("this cannot be changed")),
    }
}

pub(crate) const PROPERTIES: [&str; 76] = [
    "depth",
    "x",
    "y",
    "width",
    "height",
    "scale",
    "rotation",
    "opacity",
    "blur",
    "fill",
    "stroke",
    "stroke_width",
    "radius",
    "text",
    "font_family",
    "font_size",
    "font_weight",
    "italic",
    "align",
    "letter_spacing",
    "line_spacing",
    "hidden",
    "safe",
    "name",
    "pin_x",
    "pin_y",
    "hand",
    "shading",
    "rough",
    "boil",
    "scroll_x",
    "scroll_y",
    "scale_x",
    "scale_y",
    "pivot_x",
    "pivot_y",
    "blend",
    "shadow",
    "dash",
    "cap",
    "join",
    "fit",
    "clip",
    "stack",
    "gap",
    "d",
    "combine",
    "more_fills",
    "more_strokes",
    "stroke_align",
    "padding",
    "wrap",
    "grow",
    "exposure",
    "brightness",
    "contrast",
    "highlights",
    "shadows",
    "saturation",
    "temperature",
    "tint",
    "hue",
    "sharpen",
    "vignette",
    "grain",
    "crop",
    "straighten",
    "quarter_turns",
    "mirror",
    "focus",
    "filter",
    "lut",
    "cutout",
    "parts",
    "repairs",
    "hide",
];
/// Those of a picture.
const PHOTO: [&str; 22] = [
    "exposure",
    "brightness",
    "contrast",
    "highlights",
    "shadows",
    "saturation",
    "temperature",
    "tint",
    "hue",
    "sharpen",
    "vignette",
    "grain",
    "crop",
    "straighten",
    "quarter_turns",
    "mirror",
    "focus",
    "filter",
    "lut",
    "cutout",
    "parts",
    "repairs",
];

const NO_PAINT: &str = "a colour is written as #rrggbb, a gradient as linear-gradient(90deg, #rrggbb, #rrggbb 80%), radial-gradient(#rrggbb, #rrggbb) or conic-gradient(from 90deg, #rrggbb, #rrggbb)";

/// A colour or a gradient, as CSS writes them.
fn paint_of(text: &str) -> Result<Value> {
    let wrong = || ToolError::invalid(NO_PAINT);
    let text = text.trim();
    let inside = |name: &str| {
        text.strip_prefix(name)?
            .trim()
            .strip_prefix('(')?
            .strip_suffix(')')
    };
    let kinds = ["linear-gradient", "radial-gradient", "conic-gradient"];
    let found = kinds
        .into_iter()
        .find_map(|kind| Some((kind, inside(kind)?)));
    let Some((kind, parts)) = found else {
        let color = hex(text).ok_or_else(wrong)?;
        return Ok(json!({ "type": "solid", "color": color.to_string() }));
    };
    let (radial, conic) = (kind == kinds[1], kind == kinds[2]);
    let mut parts: Vec<&str> = parts.split(',').map(str::trim).collect();
    let angle = match parts.first().copied().unwrap_or_default() {
        "to top" => Some(0.0),
        "to right" => Some(90.0),
        "to bottom" => Some(180.0),
        "to left" => Some(270.0),
        first => first
            .strip_prefix("from ")
            .filter(|_| conic)
            .unwrap_or(first)
            .strip_suffix("deg")
            .and_then(|angle| angle.trim().parse().ok()),
    };
    if angle.is_some() {
        parts.remove(0);
    }
    let last = parts.len().saturating_sub(1);
    if radial && angle.is_some() || last == 0 {
        return Err(wrong());
    }
    let mut stops = Vec::new();
    for (index, part) in parts.into_iter().enumerate() {
        let (color, at) = part.split_once(' ').unwrap_or((part, ""));
        let at = match at.trim().strip_suffix('%') {
            Some(at) => at.trim().parse::<f64>().map_err(|_| wrong())? / 100.0,
            None if at.trim().is_empty() => index as f64 / last as f64,
            None => return Err(wrong()),
        };
        let color = hex(color).ok_or_else(wrong)?;
        stops.push(json!({ "at": at.clamp(0.0, 1.0), "color": color.to_string() }));
    }
    if radial {
        let center = [0.5, 0.5];
        return Ok(json!({ "type": "radial", "center": center, "radius": 0.5, "stops": stops }));
    }
    if conic {
        // 0 points up in CSS, and to the right here.
        let from = (angle.unwrap_or(0.0_f64) - 90.0).rem_euclid(360.0);
        let center = [0.5, 0.5];
        return Ok(json!({ "type": "angular", "center": center, "angle": from, "stops": stops }));
    }
    // From one side of the box to the other, as CSS does; 0 points up.
    let (across, up) = angle.unwrap_or(180.0_f64).to_radians().sin_cos();
    let half = (across.abs() + up.abs()) / 2.0;
    let end = |way: f64| [0.5 + way * across * half, 0.5 - way * up * half];
    Ok(json!({ "type": "linear", "from": end(-1.0), "to": end(1.0), "stops": stops }))
}

/// What is done to a picture, as changes of its `photo`.
fn photo_change(
    node: &Node,
    property: &str,
    value: &Setting,
    plain: &Value,
    nothing: bool,
) -> Result<(Vec<NodeProperty>, Value)> {
    use NodeProperty as P;
    if let Some(param) = AdjustmentParam::from_name(property) {
        let photo = json!({ "adjustments": { property: plain } });
        return Ok((vec![P::Adjust(param)], photo));
    }
    let photo = node.photo.as_deref().cloned().unwrap_or_default();
    Ok(match property {
        "crop" => {
            let [top, right, bottom, left] = match nothing {
                true => [0.0; 4],
                false => four(value, "crop")?,
            };
            let crop = json!({ "left": left, "top": top, "right": right, "bottom": bottom });
            let moving = vec![P::CropLeft, P::CropTop, P::CropRight, P::CropBottom];
            (moving, json!({ "crop": crop }))
        }
        "straighten" => (vec![P::Straighten], json!({ "straighten": plain })),
        "quarter_turns" => {
            let turns = plain.as_f64().unwrap_or(-1.0);
            (vec![], json!({ "turns": turns.max(0.0) as u8 }))
        }
        "mirror" => {
            let [across, down] = sides(plain)?;
            (vec![], json!({ "flip_h": across, "flip_v": down }))
        }
        "focus" => {
            let text = plain.as_str().unwrap_or_default();
            let parts = text.split([' ', ',']).filter(|part| !part.is_empty());
            let parts: Option<Vec<f64>> = parts.map(|part| part.parse().ok()).collect();
            let parts = parts.filter(|parts| parts.len() == 2);
            let parts = parts
                .ok_or_else(|| ToolError::invalid("across and down, 0 to 1, such as \"0.5 0\""))?;
            (vec![P::FocusX, P::FocusY], json!({ "focus": parts }))
        }
        "filter" if nothing => (vec![], json!({ "filter": null })),
        "filter" => {
            let text = plain.as_str().unwrap_or_default();
            let (id, strength) = text.split_once(' ').unwrap_or((text, "100%"));
            let known = || filters::all().iter().map(|filter| filter.id.to_owned());
            if filters::get(id).is_none() {
                return Err(ToolError::unknown("filter", id, known()));
            }
            let strength = strength.trim().trim_end_matches('%').parse::<f64>();
            let strength =
                strength.map_err(|_| ToolError::invalid("a strength is written as 80%"))?;
            let filter = json!({ "id": id, "intensity": strength / 100.0 });
            (vec![], json!({ "filter": filter }))
        }
        "lut" if nothing => (vec![], json!({ "lut": null })),
        "lut" => {
            let id = plain.as_f64().or_else(|| plain.as_str()?.parse().ok());
            let id = id.ok_or_else(|| ToolError::invalid("the number of a LUT in the media"))?;
            (vec![], json!({ "lut": id as u64 }))
        }
        "parts" => {
            let text = plain.as_str().unwrap_or_default();
            let parts = text.split(';').map(str::trim);
            let parts = parts.filter(|part| !part.is_empty() && *part != "none");
            let parts: Result<Vec<Value>> = parts.map(part_of_picture).collect();
            (vec![], json!({ "local": parts? }))
        }
        "repairs" => {
            let repairs = listed(plain, |text| {
                let (heal, rest) = match text.split_once(' ') {
                    Some(("heal", rest)) => (true, rest),
                    Some(("clone", rest)) => (false, rest),
                    _ => return Err(ToolError::invalid(NO_REPAIR)),
                };
                let (look, way) = stroke_of(rest)?;
                let [size, right, down] = look[..] else {
                    return Err(ToolError::invalid(NO_REPAIR));
                };
                let stroke = json!({ "points": way, "size": size, "softness": 0.3 });
                Ok(json!({ "stroke": stroke, "from": [right, down], "heal": heal }))
            })?;
            (vec![], json!({ "repairs": repairs }))
        }
        _ => {
            debug_assert_eq!(property, "cutout");
            let on = plain.as_bool().unwrap_or(photo.cutout);
            (vec![], json!({ "cutout": on }))
        }
    })
}

const NO_STROKE: &str =
    "breadth and softness, a colon and points, such as \"0.1 0.5: 0.2 0.3, 0.4 0.5\"";
const NO_REPAIR: &str = "heal or clone, breadth, how far right and down it takes from, a colon and points, such as \"heal 0.05 0.1 0: 0.4 0.5, 0.45 0.5\"";

/// What stands between semicolons; nothing for `none`.
fn listed(plain: &Value, read: impl Fn(&str) -> Result<Value>) -> Result<Vec<Value>> {
    let text = plain.as_str().unwrap_or_default();
    let parts = text.split(';').map(str::trim);
    let parts = parts.filter(|part| !part.is_empty() && *part != "none");
    parts.map(read).collect()
}

/// The numbers before the colon, and the points after it.
fn stroke_of(text: &str) -> Result<(Vec<f64>, String)> {
    let wrong = || ToolError::invalid(NO_STROKE);
    let (look, way) = text.split_once(':').ok_or_else(wrong)?;
    let look: Option<Vec<f64>> = look
        .split_whitespace()
        .map(|word| word.parse().ok())
        .collect();
    Ok((look.ok_or_else(wrong)?, way.trim().to_owned()))
}

/// `across`, `down`, `both` or `none`.
fn sides(value: &Value) -> Result<[bool; 2]> {
    match value.as_str().unwrap_or_default() {
        "across" => Ok([true, false]),
        "down" => Ok([false, true]),
        "both" => Ok([true, true]),
        "none" => Ok([false, false]),
        _ => Err(ToolError::invalid("across, down, both or none")),
    }
}

/// `circle 0.3 0.4 0.5 0.5 40 exposure 20 contrast 10`.
fn part_of_picture(text: &str) -> Result<Value> {
    let wrong = || {
        let reason = "a shape, its middle and size as parts of the picture, a softness and what changes, such as \"circle 0.3 0.4 0.5 0.5 40 exposure 20\"";
        ToolError::invalid(reason)
    };
    let mut words = text.split_whitespace().peekable();
    let shape = match words.next() {
        Some("rectangle") => json!({ "rectangle": { "corner_radius": 0.0 } }),
        Some(shape @ ("circle" | "linear" | "mirror" | "heart")) => json!(shape),
        _ => return Err(wrong()),
    };
    let invert = words.next_if_eq(&"invert").is_some();
    let mut numbers = [0.0; 5];
    for number in &mut numbers {
        let word = words.next().ok_or_else(wrong)?;
        *number = word.parse().map_err(|_| wrong())?;
    }
    let mut adjustments = Map::new();
    while let Some(name) = words.next() {
        if AdjustmentParam::from_name(name).is_none() {
            let known = AdjustmentParam::ALL.map(|param| param.name().to_owned());
            return Err(ToolError::unknown("change", name, known));
        }
        let value: f64 = words
            .next()
            .and_then(|word| word.parse().ok())
            .ok_or_else(wrong)?;
        adjustments.insert(name.to_owned(), json!(value));
    }
    let [x, y, width, height, feather] = numbers;
    let mask = json!({
        "shape": shape, "center_x": x, "center_y": y,
        "width": width, "height": height, "feather": feather, "invert": invert,
    });
    Ok(json!({ "mask": mask, "adjustments": adjustments }))
}

/// One number for all four, or each of them.
fn four(value: &Setting, property: &str) -> Result<[f64; 4]> {
    let wrong = || {
        let reason = format!("`{property}` is one number, or four such as \"8 8 0 0\"");
        ToolError::invalid(reason)
    };
    let text = Value::from(value).to_string();
    let parts = text.trim_matches('"').split([' ', ',']);
    let parts = parts.filter(|part| !part.is_empty());
    let numbers: Option<Vec<f64>> = parts.map(|part| part.parse().ok()).collect();
    match numbers.as_deref() {
        Some([one]) => Ok([*one; 4]),
        Some([a, b, c, d]) => Ok([*a, *b, *c, *d]),
        _ => Err(wrong()),
    }
}

/// `#ff0000 multiply 50%`, and for a line `#ff0000 4 inside multiply 50%`.
fn coat_of(text: &str, line: bool) -> Result<Value> {
    // The paint ends with its bracket, or at the first space.
    let end = text.rfind(')').map(|at| at + 1);
    let end = end.or_else(|| text.find(' ')).unwrap_or(text.len());
    let (paint, rest) = text.split_at(end);
    let paint = paint_of(paint)?;
    let (mut width, mut align) = (4.0, "center");
    let mut coat = Map::new();
    for word in rest.split_whitespace() {
        if let Some(part) = word.strip_suffix('%') {
            let part: f64 = part
                .parse()
                .map_err(|_| ToolError::invalid("a strength is written as 50%"))?;
            coat.insert("opacity".into(), json!(part / 100.0));
        } else if let Some(number) = word.parse().ok().filter(|_| line) {
            width = number;
        } else if line && ["center", "inside", "outside"].contains(&word) {
            align = word;
        } else if serde_json::from_value::<BlendMode>(json!(word)).is_ok() {
            coat.insert("blend".into(), json!(word));
        } else {
            let reason = format!("{word:?} is no blend mode, strength, width or side");
            return Err(ToolError::invalid(reason));
        }
    }
    let look = match line {
        true => json!({ "paint": paint, "width": width, "align": align }),
        false => paint,
    };
    coat.insert("look".into(), look);
    Ok(coat.into())
}

/// `4 6 12 #00000080`: how far right and down, how soft, and the colour.
fn shadow_of(value: &Setting) -> Result<Value> {
    let wrong = || {
        ToolError::invalid("right, down, blur and colour, such as \"4 6 12 #00000080\", or none")
    };
    let Setting::Text(text) = value else {
        return Err(wrong());
    };
    let parts: Vec<&str> = text.split_whitespace().collect();
    let [right, down, blur, color] = parts[..] else {
        return Err(wrong());
    };
    let number = |text: &str| {
        text.trim_end_matches("px")
            .parse::<f64>()
            .map_err(|_| wrong())
    };
    let color = hex(color).ok_or_else(wrong)?.to_string();
    Ok(json!({ "dx": number(right)?, "dy": number(down)?, "blur": number(blur)?, "color": color }))
}

fn text_stroke(node: &Node) -> Option<reframe_core::text::Stroke> {
    match &node.kind {
        NodeKind::Text { content, .. } => content.stroke,
        _ => None,
    }
}

/// An ease as CSS or an animation library names it.
fn ease_of(text: &str) -> Result<Interpolation> {
    let plain: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect();
    let wrong = || {
        let reason = "use linear, ease-in, ease-out, ease-in-out, cubic-bezier(a, b, c, d), steps(n), spring, or easeOut with Sine, Quad, Cubic, Quart, Quint, Expo, Circ, Back, Elastic or Bounce";
        ToolError::invalid(reason).at("ease")
    };
    let numbers = |name: &str| -> Option<Vec<f64>> {
        // Not from `plain`: a minus counts here.
        let inner = text.trim().to_lowercase();
        let inner = inner.strip_prefix(name)?.trim().strip_prefix('(')?;
        let inner = inner.strip_suffix(')')?.split(',');
        inner.map(|number| number.trim().parse().ok()).collect()
    };
    if let Some(numbers) = numbers("cubic-bezier") {
        let [x1, y1, x2, y2] = numbers[..] else {
            return Err(wrong());
        };
        return Ok(Interpolation::Cubic { x1, y1, x2, y2 });
    }
    if let Some(numbers) = numbers("steps") {
        let count = numbers.first().map(|count| count.clamp(2.0, 64.0) as u8);
        return Ok(Interpolation::Steps {
            count: count.ok_or_else(wrong)?,
        });
    }
    match plain.as_str() {
        "linear" => return Ok(Interpolation::Linear),
        "ease" | "easeinout" => return Ok(Interpolation::EaseInOut),
        "easein" => return Ok(Interpolation::EaseIn),
        "easeout" => return Ok(Interpolation::EaseOut),
        "anticipate" => return Ok(Interpolation::Anticipate),
        "spring" => {
            return Ok(Interpolation::Spring {
                duration: Ticks(TICKS_PER_SECOND / 2),
                bounce: 0.3,
            });
        }
        _ => {}
    }
    let named = plain.strip_prefix("ease").unwrap_or(&plain);
    let ends = [
        ("inout", CurveEnd::InOut),
        ("in", CurveEnd::In),
        ("out", CurveEnd::Out),
    ];
    let (end, kind) = ends
        .into_iter()
        .find_map(|(name, end)| Some((end, named.strip_prefix(name)?)))
        .unwrap_or((CurveEnd::Out, named));
    let power = |exponent| Interpolation::Power { exponent, end };
    Ok(match kind {
        "sine" => Interpolation::Sine { end },
        "quad" => power(2.0),
        "cubic" => power(3.0),
        "quart" => power(4.0),
        "quint" => power(5.0),
        "expo" => Interpolation::Expo { end },
        "circ" => Interpolation::Circ { end },
        "back" => Interpolation::Back {
            overshoot: 1.70158,
            end,
        },
        "elastic" => Interpolation::Elastic {
            amplitude: 1.0,
            period: 0.3,
            end,
        },
        "bounce" => Interpolation::Bounce { end },
        _ => return Err(wrong()),
    })
}

/// What a graphic is made of, in short: every part with its number, the group it is in, its place and
/// movement, what covers it, and whether the user locked it. From the bottom to the top.
pub fn parts(project: &Project, clip: &Clip) -> Value {
    let ClipKind::Graphic(graphic) = &clip.kind else {
        return Value::Null;
    };
    let times = clip.animation_times();
    let mut moves: BTreeMap<Option<Id>, Vec<Value>> = BTreeMap::new();
    for (animation, (from, to)) in clip.animations.iter().zip(times) {
        let at = |time: Ticks| show(Ticks(clip.start.0 + time.0));
        moves.entry(animation.node).or_default().push(json!({
            "preset": animation.preset, "when": animation.slot, "from": at(from), "to": at(to),
        }));
    }
    let mut tree = Tree {
        places: layers::places(project, clip),
        moves: &mut moves,
        found: Vec::new(),
        count: 0,
    };
    tree.walk(&graphic.nodes, None);
    let (found, count) = (tree.found, tree.count);
    let mut out = json!({ "size": [graphic.width, graphic.height], "parts": found });
    if let Some(moves) = moves.remove(&None) {
        out["moves"] = moves.into();
    }
    if count > MOST_TOLD {
        out["parts_in_all"] = count.into();
    }
    out
}

struct Tree<'a> {
    places: BTreeMap<Id, ([f64; 4], Vec<Id>)>,
    moves: &'a mut BTreeMap<Option<Id>, Vec<Value>>,
    found: Vec<Value>,
    count: usize,
}

impl Tree<'_> {
    fn walk(&mut self, nodes: &[Node], group: Option<Id>) {
        for node in nodes {
            self.count += 1;
            if self.found.len() < MOST_TOLD {
                let told = self.told(node, group);
                self.found.push(told);
            }
            self.walk(node.children(), Some(node.id));
        }
    }

    fn told(&mut self, node: &Node, group: Option<Id>) -> Value {
        let kind = serde_json::to_value(&node.kind).ok();
        let kind = kind.and_then(|kind| kind.get("type").cloned());
        let mut part =
            json!({ "node": node.id.0, "kind": kind, "x": round(node.x), "y": round(node.y) });
        if !node.name.is_empty() {
            part["name"] = short(&node.name).into();
        }
        if let (Some(width), Some(height)) = (node.width, node.height) {
            part["size"] = json!([round(width), round(height)]);
        }
        if let Some(group) = group {
            part["in"] = group.0.into();
        }
        if node.hidden {
            part["hidden"] = true.into();
        }
        if node.locked {
            part["locked"] = "by the user; it cannot be changed".into();
        }
        if node.by_agent {
            part["made_by_agent"] = true.into();
        }
        if let Some(matte) = node.matte {
            part["cut_by"] = matte.node.0.into();
        }
        if let Some(how) = node.combined() {
            part["combine"] = how.name().into();
        }
        if let Some(photo) = &node.photo {
            let mut told = json!(photo);
            if let Some(light) = told["adjustments"].as_object_mut() {
                light.retain(|_, value| *value != 0.0);
            }
            // Of strokes only how many: they say nothing in numbers and are many.
            for field in ["repairs", "cutout_strokes"] {
                if let Some(strokes) = told[field].as_array() {
                    told[field] = strokes.len().into();
                }
            }
            for local in told["local"].as_array_mut().into_iter().flatten() {
                if let Some(strokes) = local["brush"]["strokes"].as_array() {
                    local["brush"] = json!({ "strokes": strokes.len() });
                }
            }
            part["photo"] = told;
        }
        if let Some(brush) = &node.brush {
            part["hidden_by_strokes"] = brush.strokes.len().into();
        }
        match &node.kind {
            NodeKind::Text { content, .. } => {
                part["text"] = short(&content.text).into();
                part["font_size"] = round(content.size).into();
            }
            NodeKind::Image { asset, .. } if asset.0 != 0 => part["media"] = asset.0.into(),
            _ => {}
        }
        if let Some((area, over)) = self.places.remove(&node.id) {
            part["shows_at"] = json!(area.map(round));
            if !over.is_empty() {
                let over = over.into_iter().map(|id| id.0);
                part["under"] = over.collect::<Vec<_>>().into();
            }
        }
        if let Some(moves) = self.moves.remove(&Some(node.id)) {
            part["moves"] = moves.into();
        }
        part
    }
}

fn round(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// The graphic as SVG, to read it as it was written. Pictures stand in it as `media:12`.
pub fn as_svg(graphic: &Graphic) -> Value {
    let (text, notes) = svg::write_with_media(graphic, &reframe_render::text_shape);
    if text.len() > MOST_SVG {
        return json!({ "left_out": format!("{} letters of SVG", text.len()) });
    }
    match notes.is_empty() {
        true => text.into(),
        false => json!({ "svg": text, "not_in_it": notes }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_are_read_as_people_name_them() {
        let same = |a: &str, b: &str| assert_eq!(ease_of(a).unwrap(), ease_of(b).unwrap());
        same("ease-in-out", "easeInOut");
        same("easeOutBack", "ease_out_back");
        same("back", "easeOutBack");
        assert_eq!(
            ease_of("cubic-bezier(0.2, -0.5, 0.8, 1.5)").unwrap(),
            Interpolation::Cubic {
                x1: 0.2,
                y1: -0.5,
                x2: 0.8,
                y2: 1.5
            }
        );
        assert_eq!(
            ease_of("easeInOutQuint").unwrap(),
            Interpolation::Power {
                exponent: 5.0,
                end: CurveEnd::InOut
            }
        );
        for wrong in [
            "",
            "fast",
            "cubic-bezier(1, 2)",
            "cubic-bezier(a,b,c,d)",
            "steps()",
        ] {
            assert!(ease_of(wrong).is_err(), "{wrong}");
        }
    }
}
