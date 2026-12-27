//! Turns a page into a graphic: every box, word and picture a layer that can be changed by hand.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use reframe_core::graphic::{
    Cap, Coat, Graphic, Hold, ImageFit, LineAlign, Matte, Node, NodeKind, NodeProperty, Outline,
    Paint, Pin, Place, Stop, TextFit,
};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::property::PropertyPath;
use reframe_core::speed::Speed;
use reframe_core::text::{Align, Shadow, Span, TextBox, TextContent};
use reframe_core::visual::BlendMode;
use reframe_core::{AssetKind, Clip, ClipKind, Id, Operation, Project, Rgba, Ticks};
use reframe_media::{CancelToken, MediaError};
use reframe_render::parts::{Dash, Fill, Letters, Look, Lost, Part, Side, Words};
use reframe_render::values::{self, Gradient};
use reframe_render::{Layers, RenderOptions, Renderer};
use serde_json::json;

use super::motion;
use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::shelf::Plan;
use crate::state::EditorState;
use crate::vector::keep;

/// Moments looked at in one second: most times that pages use fall on one of them.
const MOMENTS: i64 = 120;
const MOST_MOMENTS: i64 = 1_200;
const KEYS_AT_ONCE: usize = 500;
/// Nodes made of an SVG get ids from here on, those of the page lie below.
const FIRST_OF_DRAWINGS: u64 = 1 << 32;
/// Numbers of pictures that are not in the project yet, far above those that are.
const FIRST_OF_PICTURES: u64 = 1 << 40;

impl EditorState {
    /// Puts a graphic in the place of a page, with everything in it a layer of its own, as one undo step.
    /// It no longer lays itself out: its boxes stay where they are now. `data.notes` says what is not as
    /// it was.
    ///
    /// # Errors
    /// When the page cannot be shown or is too much for a graphic; nothing has changed then.
    pub fn page_to_layers(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.page_clip(clip)?;
        let clip = self.clip(id)?;
        if !matches!(clip.kind, ClipKind::Page(_)) {
            return Err(AppError::state("select an HTML scene first"));
        }
        let renderer = Renderer::new(self.root(), RenderOptions::default())?;
        let maker = Maker {
            draws: self.folder().is_some(),
            ..Maker::default()
        };
        let mut made = made_of(&renderer, self.project(), &clip, maker)?;
        if made.count > reframe_core::graphic::MAX_NODES {
            return Err(AppError::invalid(
                "there is too much in this page to make layers of it",
            ));
        }
        let mut before = Vec::new();
        made.graphic.visit(&mut |node| before.push(node.id));

        let grouped = self.gesture_active();
        if !grouped {
            self.begin_gesture();
        }
        let revision = self.revision();
        let done = self.put_layers(id, &mut made, &before);
        if !grouped {
            self.end_gesture();
        }
        // Half of a page is of no use to anybody.
        if done.is_err() && !grouped && self.revision() != revision {
            self.undo()?;
        }
        done?;
        let mut done = self.selecting(Outcome::created(&[id]));
        done.data = json!({ "layers": made.count, "notes": made.notes });
        Ok(done)
    }

    fn put_layers(&mut self, clip: Id, made: &mut Made, before: &[Id]) -> Result<()> {
        let mut plan = Plan::new(self);
        let mut assets = Vec::with_capacity(made.pictures.len());
        for picture in &made.pictures {
            let file = keep(picture).map_err(|error| AppError::io("keeping a picture", error))?;
            assets.push(self.import_into(&mut plan, &file, AssetKind::Image, None)?);
        }
        made.graphic.visit_images(&mut |asset| {
            let place = asset.0.checked_sub(FIRST_OF_PICTURES + 1);
            let place = place.and_then(|place| usize::try_from(place).ok());
            if let Some(real) = place.and_then(|place| assets.get(place)) {
                *asset = *real;
            }
        });
        plan.ops.push(Operation::PageToGraphic {
            clip,
            graphic: Box::new(made.graphic.clone()),
        });
        self.finish_plan(plan, &[clip])?;
        let ClipKind::Graphic(placed) = &self.clip(clip)?.kind else {
            return Err(AppError::state("the graphic is not there"));
        };
        // The project gave out new ids, in the same order.
        let mut after = Vec::new();
        placed.visit(&mut |node| after.push(node.id));
        let real: HashMap<Id, Id> = before.iter().copied().zip(after).collect();
        let keys = made
            .keys
            .iter()
            .filter_map(|(node, property, time, value, curve)| {
                Some(Operation::SetKeyframe {
                    clip,
                    path: PropertyPath::Node {
                        node: *real.get(node)?,
                        property: *property,
                    },
                    time: *time,
                    value: *value,
                    interpolation: *curve,
                })
            });
        let keys: Vec<Operation> = keys.collect();
        for some in keys.chunks(KEYS_AT_ONCE) {
            self.batch(some.to_vec())?;
        }
        Ok(())
    }
}

/// What a page would be as a graphic, with its movement. `tight` makes texts only as wide as their
/// letters.
fn made_of(renderer: &Renderer, project: &Project, clip: &Clip, maker: Maker) -> Result<Made> {
    let nothing = || AppError::invalid("there is nothing to show in this page");
    let ClipKind::Page(page) = &clip.kind else {
        return Err(nothing());
    };
    let read = |times: &[Ticks]| {
        let layers = renderer.page_layers(project, clip.id, times)?;
        layers.ok_or_else(nothing)
    };
    let mut times = vec![Ticks::ZERO];
    let mut layers = read(&times)?;
    if page.length().is_some() {
        times = moments(clip, &layers.whole, &motion::offsets(page.html()));
        layers = read(&times)?;
    }
    let mut made = maker.graphic(&layers);
    made.graphic.fit = page.fit;
    made.graphic.source.clone_from(&page.source);
    let curves = motion::curves(page.html());
    for (key, moved) in &made.moved {
        let all = layers.looks.iter();
        let looks: Option<Vec<&Look>> = all
            .map(|all| all.iter().find(|look| look.key == *key))
            .collect();
        // Something that is not there all the time has no movement.
        if let Some(looks) = looks {
            made.keys.extend(moved.keys(&looks, &times, &curves));
        }
    }
    Ok(made)
}

/// The project with a graphic in the place of every page that can be shown, and which clips these are.
/// For looking it over: a graphic says where its texts are. Nobody gets to see it.
pub(crate) fn as_graphics(
    project: &Project,
    root: &Path,
    cancel: &CancelToken,
) -> Result<Option<(Project, HashSet<Id>)>> {
    let is_page = |clip: &&Clip| matches!(clip.kind, ClipKind::Page(_));
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    let pages: Vec<&Clip> = clips.filter(is_page).collect();
    if pages.is_empty() {
        return Ok(None);
    }
    let renderer = Renderer::new(root, RenderOptions::default())?;
    let mut shown = project.clone();
    let mut done = HashSet::new();
    for clip in pages {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled.into());
        }
        let look_over = Maker {
            tight: true,
            ..Maker::default()
        };
        // One that cannot be drawn is told elsewhere.
        let Ok(made) = made_of(&renderer, project, clip, look_over) else {
            continue;
        };
        let timeline = &mut shown.timeline;
        let tracks = timeline.overlay.iter_mut().chain([&mut timeline.main]);
        let mut clips = tracks.flat_map(|track| &mut track.clips);
        let Some(own) = clips.find(|own| own.id == clip.id) else {
            continue;
        };
        let mut keys: BTreeMap<PropertyPath, Vec<Keyframe<KeyValue>>> = BTreeMap::new();
        for (node, property, time, value, interpolation) in made.keys {
            let path = PropertyPath::Node { node, property };
            keys.entry(path).or_default().push(Keyframe {
                time,
                value,
                interpolation,
            });
        }
        for (path, keys) in keys {
            if let Ok(track) = KeyframeTrack::new(keys) {
                own.keyframes.insert(path, track);
            }
        }
        own.kind = ClipKind::Graphic(Box::new(made.graphic));
        own.trim_in = Ticks::ZERO;
        own.speed = Speed::default();
        done.insert(clip.id);
    }
    Ok(Some((shown, done)))
}

/// The moments to look at, from the start of the clip: many each second, and those at which something
/// begins, ends or turns.
fn moments(clip: &Clip, whole: &Part, offsets: &[f64]) -> Vec<Ticks> {
    let second = reframe_core::time::TICKS_PER_SECOND;
    let duration = clip.duration.0;
    let last = (duration - 1).max(0);
    let step = (second / MOMENTS).max(duration / MOST_MOMENTS).max(1);
    let mut times: BTreeSet<i64> = (0..)
        .map(|index| index * step)
        .take_while(|at| *at < last)
        .collect();
    times.insert(last);
    // With another speed the moments of the page fall anywhere.
    if clip.speed == Speed::default() {
        let mut open = vec![whole];
        while let Some(part) = open.pop() {
            open.extend(&part.children);
            for [delay, round, count] in &part.runs {
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let rounds = count.clamp(0.0, 100.0).ceil() as usize;
                for index in 0..rounds {
                    for offset in offsets {
                        let at = delay + round * (index as f64 + offset);
                        #[expect(clippy::cast_possible_truncation)]
                        let at = (at * second as f64).round() as i64 - clip.trim_in.0;
                        if (0..last).contains(&at) && times.len() < 2 * MOST_MOMENTS as usize {
                            times.insert(at);
                        }
                    }
                }
            }
        }
    }
    times.into_iter().map(Ticks).collect()
}

struct Made {
    graphic: Graphic,
    count: usize,
    notes: Vec<String>,
    moved: Vec<(u64, Moved)>,
    keys: Vec<Key>,
    /// PNG files. An image node names its place in here, counted from [`FIRST_OF_PICTURES`].
    pictures: Vec<Vec<u8>>,
}

/// The nodes that show a part.
struct Moved {
    /// Has its place, its size and how clear it is.
    whole: Id,
    /// Those as large as the box, which grow with it.
    sized: Vec<Id>,
    fill: Option<Id>,
    line: Option<Id>,
    text: Option<Id>,
    /// A part without a node of its own around it: from the upper left corner of the part to the node.
    inside: [f64; 2],
}

type Key = (Id, NodeProperty, Ticks, KeyValue, Interpolation);

impl Moved {
    fn keys(&self, looks: &[&Look], times: &[Ticks], curves: &[Interpolation]) -> Vec<Key> {
        let mut found = Vec::new();
        let mut numbers = |node: Id, property, values: Vec<[f64; 1]>, slack| {
            for (index, curve) in motion::keys(times, &values, slack, curves) {
                let value = KeyValue::Number(rounded(values[index][0]));
                found.push((node, property, times[index], value, curve));
            }
        };
        let mut turn = 0.0;
        let mut poses: Vec<Pose> = looks
            .iter()
            .map(|look| pose(look.place, look.size))
            .collect();
        for pose in &mut poses {
            // The short way round from the moment before.
            pose.rotation += ((turn - pose.rotation) / 360.0).round() * 360.0;
            turn = pose.rotation;
        }
        let of = |get: &dyn Fn(&Pose) -> f64| poses.iter().map(|pose| [get(pose)]).collect();
        numbers(
            self.whole,
            NodeProperty::Rotation,
            of(&|pose| pose.rotation),
            0.05,
        );
        numbers(
            self.whole,
            NodeProperty::ScaleX,
            of(&|pose| pose.scale[0]),
            0.002,
        );
        numbers(
            self.whole,
            NodeProperty::ScaleY,
            of(&|pose| pose.scale[1]),
            0.002,
        );
        let of =
            |get: &dyn Fn(&Look) -> f64| looks.iter().map(|look| [get(look)]).collect::<Vec<_>>();
        numbers(
            self.whole,
            NodeProperty::Opacity,
            of(&|look| look.opacity),
            0.004,
        );
        numbers(self.whole, NodeProperty::Blur, of(&|look| look.blur), 0.05);
        for node in &self.sized {
            numbers(*node, NodeProperty::Width, of(&|look| look.size[0]), 0.1);
            numbers(*node, NodeProperty::Height, of(&|look| look.size[1]), 0.1);
        }
        let places: Vec<[f64; 2]> = poses
            .iter()
            .map(|pose| [pose.at[0] + self.inside[0], pose.at[1] + self.inside[1]])
            .collect();
        for (index, curve) in motion::keys(times, &places, 0.1, curves) {
            let value = KeyValue::Point {
                point: places[index].map(rounded),
            };
            found.push((
                self.whole,
                NodeProperty::Position,
                times[index],
                value,
                curve,
            ));
        }
        let mut colors = |node: Option<Id>,
                          property,
                          get: &dyn Fn(&Look) -> Option<values::Color>| {
            let values: Option<Vec<values::Color>> = looks.iter().map(|look| get(look)).collect();
            let (Some(node), Some(values)) = (node, values) else {
                return;
            };
            for (index, curve) in motion::keys(times, &values, 0.006, curves) {
                let value = KeyValue::Color {
                    color: rgba(values[index]),
                };
                found.push((node, property, times[index], value, curve));
            }
        };
        colors(self.fill, NodeProperty::FillColor, &|look| look.fill);
        colors(self.line, NodeProperty::StrokeColor, &|look| {
            Some(look.line)
        });
        colors(self.text, NodeProperty::TextColor, &|look| look.text);
        found
    }
}

/// Curves of the engine end at something like 1e-19.
fn rounded(value: f64) -> f64 {
    (value * 1e4).round() / 1e4
}

/// How a node has to be placed to be where a part is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    at: [f64; 2],
    scale: [f64; 2],
    rotation: f64,
    is_skewed: bool,
}

/// Turned and scaled about its middle, as nodes are.
fn pose([a, b, c, d, e, f]: [f64; 6], [w, h]: [f64; 2]) -> Pose {
    let middle = [a * w / 2.0 + c * h / 2.0 + e, b * w / 2.0 + d * h / 2.0 + f];
    let (across, down) = (a.hypot(b), c.hypot(d));
    let is_flat = across < 1e-6;
    // Something as thin as a line across still tells which way it is turned.
    let rotation = match is_flat {
        true if down < 1e-6 => 0.0,
        true => (-c).atan2(d),
        false => b.atan2(a),
    };
    let sign = if a * d - b * c < 0.0 { -1.0 } else { 1.0 };
    Pose {
        at: [middle[0] - w / 2.0, middle[1] - h / 2.0],
        scale: [across, down * sign],
        rotation: rotation.to_degrees(),
        is_skewed: (a * c + b * d).abs() > 0.01 * across.max(1e-6) * down.max(1e-6),
    }
}

fn rgba(color: values::Color) -> Rgba {
    let [r, g, b, a] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    Rgba::new(r, g, b, a)
}

fn stops(stops: &[(f64, values::Color)], by: f64) -> Vec<Stop> {
    let mut found: Vec<Stop> = Vec::new();
    let mut before: Option<(f64, values::Color)> = None;
    for (at, color) in stops {
        let at = at * by;
        // What lies outside of the line is cut where it enters or leaves it.
        if let Some((from, own)) = before
            && at > from
        {
            for edge in [0.0, 1.0] {
                if from < edge && at > edge {
                    let share = (edge - from) / (at - from);
                    let mixed =
                        std::array::from_fn(|part| own[part] + (color[part] - own[part]) * share);
                    found.push(Stop {
                        at: edge,
                        color: rgba(mixed),
                    });
                }
            }
        }
        if (0.0..=1.0).contains(&at) {
            found.push(Stop {
                at,
                color: rgba(*color),
            });
        }
        before = Some((at, *color));
    }
    if found.is_empty()
        && let (Some((first, own)), Some((_, last))) = (stops.first(), stops.last())
    {
        let color = if first * by > 1.0 { *own } else { *last };
        found.push(Stop {
            at: 0.0,
            color: rgba(color),
        });
    }
    if found.len() == 1 {
        found.push(Stop {
            at: 1.0,
            ..found[0]
        });
    }
    found = with_clear(&found);
    found.truncate(reframe_core::graphic::MAX_STOPS);
    found
}

/// On a page a colour fades out as it is. Here a clear stop has a colour, too, so it takes those of its
/// neighbours, one on each side.
fn with_clear(stops: &[Stop]) -> Vec<Stop> {
    let mut found = Vec::with_capacity(stops.len());
    for (index, stop) in stops.iter().enumerate() {
        if stop.color.a > 0 {
            found.push(*stop);
            continue;
        }
        let seen = |stop: &&Stop| stop.color.a > 0;
        let sides = [
            stops[..index].last().filter(seen),
            stops[index + 1..].first().filter(seen),
        ];
        let before = found.len();
        for side in sides.into_iter().flatten() {
            let Rgba { r, g, b, .. } = side.color;
            let color = Rgba::new(r, g, b, 0);
            if found[before..]
                .iter()
                .all(|known: &Stop| known.color != color)
            {
                found.push(Stop { at: stop.at, color });
            }
        }
        if found.len() == before {
            found.push(*stop);
        }
    }
    found
}

fn blend(name: &str) -> BlendMode {
    match name {
        "multiply" => BlendMode::Multiply,
        "screen" => BlendMode::Screen,
        "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken,
        "lighten" => BlendMode::Lighten,
        "color-dodge" => BlendMode::ColorDodge,
        "color-burn" => BlendMode::ColorBurn,
        "hard-light" => BlendMode::HardLight,
        "soft-light" => BlendMode::SoftLight,
        "difference" => BlendMode::Difference,
        "exclusion" => BlendMode::Exclusion,
        "plus-lighter" => BlendMode::Add,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

/// The first of these fonts that is there, by the names the drawing of pages uses for general ones.
fn family(wanted: &[String]) -> String {
    let own = wanted.iter().find_map(|name| {
        let name = match name.to_ascii_lowercase().as_str() {
            "sans-serif" | "system-ui" | "ui-sans-serif" => "Inter",
            "serif" | "ui-serif" => "Playfair Display",
            "monospace" | "ui-monospace" => "JetBrains Mono",
            "cursive" => "Caveat",
            _ => name.as_str(),
        };
        reframe_fx::text::has_own_family(name).then(|| name.to_owned())
    });
    own.unwrap_or_else(|| "Inter".to_owned())
}

#[derive(Default)]
struct Maker {
    /// For looking over only: nothing is drawn, and texts are as wide as their letters.
    tight: bool,
    /// Whether boxes may become pictures, which need a place in the project.
    draws: bool,
    pictures: Vec<Vec<u8>>,
    next: u64,
    drawings: u64,
    count: usize,
    lost: BTreeSet<Lost>,
    moved: Vec<(u64, Moved)>,
    /// Parts that look different at another moment.
    moving: HashSet<u64>,
    /// Those that are turned or scaled at a moment, which goes about their middle.
    turning: HashSet<u64>,
}

impl Maker {
    fn graphic(mut self, layers: &Layers) -> Made {
        let [width, height] = layers.size.map(f64::from);
        let mut first: HashMap<u64, &Look> = HashMap::new();
        for look in layers.looks.iter().flatten() {
            let known = first.entry(look.key).or_insert(look);
            if look.place[..4] != [1.0, 0.0, 0.0, 1.0] {
                self.turning.insert(look.key);
            }
            if *known != look {
                self.moving.insert(look.key);
                if known.rest != look.rest {
                    self.lost.insert(Lost::Changes);
                }
            }
        }
        let mut whole = layers.whole.clone();
        let mut graphic = Graphic::new(width, height);
        // The background of the page, or else that of its body, covers all of the picture.
        let behind = match whole.fills.is_empty() {
            false => std::mem::take(&mut whole.fills),
            true => {
                let body = whole
                    .children
                    .iter_mut()
                    .find(|part| part.name == "body" && !part.is_named);
                let body = body.filter(|part| !self.moving.contains(&part.key));
                body.map(|part| std::mem::take(&mut part.fills))
                    .unwrap_or_default()
            }
        };
        let back = self.fills(&behind, [width, height], [0.0; 4]);
        graphic.nodes.extend(back.into_iter().map(|mut node| {
            node.name = "Background".to_owned();
            node.pin = Pin {
                x: Hold::Stretch,
                y: Hold::Stretch,
            };
            node
        }));
        let nodes = self.part(&whole, [0.0; 2]);
        graphic.nodes.extend(nodes);
        let mut count = 0;
        graphic.visit(&mut |_| count += 1);
        let notes = self.lost.iter().map(ToString::to_string);
        Made {
            graphic,
            count,
            notes: notes.collect(),
            moved: self.moved,
            keys: Vec::new(),
            pictures: self.pictures,
        }
    }

    fn node(&mut self, kind: NodeKind, [x, y]: [f64; 2], size: Option<[f64; 2]>) -> Node {
        self.next += 1;
        self.count += 1;
        let mut node = Node::new(kind);
        node.id = Id(self.next);
        (node.x, node.y) = (x, y);
        (node.width, node.height) = (size.map(|size| size[0]), size.map(|size| size[1]));
        node
    }

    fn group(&mut self, at: [f64; 2], size: [f64; 2], clip: bool, mut children: Vec<Node>) -> Node {
        // They stay where they are in it when it grows.
        for child in &mut children {
            if child.width.is_some() {
                child.pin.x = Hold::Start;
            }
            if child.height.is_some() {
                child.pin.y = Hold::Start;
            }
        }
        let kind = NodeKind::Group {
            stack: None,
            clip,
            combine: None,
            children,
        };
        self.node(kind, at, Some(size))
    }

    /// The nodes of a part, from the bottom to the top. `shift` is where the part around it is in the node
    /// around them.
    fn part(&mut self, part: &Part, shift: [f64; 2]) -> Vec<Node> {
        let drawn = self.drawn(part);
        let has_picture = drawn.is_some();
        if has_picture {
            // Drawn as it is: only what lies around or in the box can be missing.
            let of_box = [Lost::Repeats, Lost::Pattern, Lost::Inside, Lost::Dashed];
            let of_all = [Lost::Shape, Lost::Filter];
            let is_empty = part.children.is_empty() && part.words.is_empty();
            let missing = part
                .lost
                .iter()
                .filter(|lost| !(of_box.contains(lost) || is_empty && of_all.contains(lost)));
            self.lost.extend(missing.copied());
        } else {
            self.lost.extend(part.lost.iter().copied());
        }
        let mut place = part.place;
        place[4] += shift[0];
        place[5] += shift[1];
        let pose = pose(place, part.size);
        if pose.is_skewed {
            self.lost.insert(Lost::Slanted);
        }
        let is_moving = self.moving.contains(&part.key);
        let is_plain = place[..4] == [1.0, 0.0, 0.0, 1.0]
            && part.opacity >= 1.0
            && part.blur <= 0.0
            && !part.cuts
            && blend(&part.blend) == BlendMode::Normal;
        let shapes = match drawn {
            Some(node) => self.with_picture(part, node),
            None => self.box_of(part),
        };
        let (boxes, looks): (Vec<Id>, Looks) = (shapes.ids, shapes.looks);
        let mut nodes = shapes.nodes;
        let mut content: Vec<Node> = self.content(part).into_iter().collect();
        let mut text = None;
        for words in &part.words {
            let node = self.words(words);
            text.get_or_insert(node.id);
            content.push(node);
        }
        if part.cuts && part.words.iter().any(|words| leaves(words, part.size)) {
            content = self.cut(part.size, part.corners, content);
        }
        nodes.extend(content);
        let is_only_a_box = nodes.is_empty();
        let mut inside = Vec::new();
        // A part that only holds others is not a layer of its own.
        let is_nothing = is_only_a_box && is_plain && !is_moving && !part.is_named;
        let own_shift = if is_nothing {
            [place[4], place[5]]
        } else {
            [0.0; 2]
        };
        for child in &part.children {
            inside.extend(self.part(child, own_shift));
        }
        if is_nothing {
            return inside;
        }
        if part.cuts && !inside.is_empty() {
            let cut = self.cut(part.size, part.corners, inside);
            nodes.extend(cut);
        } else {
            nodes.extend(inside);
        }
        if nodes.is_empty() {
            return nodes;
        }
        let is_single = nodes.len() == 1 && part.children.is_empty();
        // One thing needs no group around it, unless it is turned about the middle of a larger box.
        let as_large = nodes.iter().all(|node| boxes.contains(&node.id));
        let is_turning = self.turning.contains(&part.key);
        let mut whole = match (nodes.pop(), is_single && (as_large || !is_turning)) {
            (Some(only), true) => only,
            (last, _) => {
                nodes.extend(last);
                self.group([0.0; 2], part.size, false, nodes)
            }
        };
        let inside = [whole.x + shift[0], whole.y + shift[1]];
        whole.x += pose.at[0];
        whole.y += pose.at[1];
        whole.rotation = pose.rotation;
        whole.scale_x *= pose.scale[0];
        whole.scale_y *= pose.scale[1];
        whole.opacity = part.opacity.clamp(0.0, 1.0);
        // In the picture of an empty box all filters are drawn.
        let is_blurred = has_picture && part.children.is_empty() && part.words.is_empty();
        let is_blurred = is_blurred && part.lost.contains(&Lost::Filter);
        whole.blur = if is_blurred {
            0.0
        } else {
            part.blur.clamp(0.0, 500.0)
        };
        whole.blend = blend(&part.blend);
        whole.name = name(part);
        if is_moving {
            let mut sized = boxes;
            if matches!(whole.kind, NodeKind::Group { .. }) && part.drawing.is_none() {
                sized.push(whole.id);
            }
            self.moved.push((
                part.key,
                Moved {
                    whole: whole.id,
                    sized,
                    fill: looks.fill,
                    line: looks.line,
                    text,
                    inside,
                },
            ));
        }
        vec![whole]
    }

    /// Shows only what lies in a box, which may have round corners.
    fn cut(&mut self, size: [f64; 2], corners: [f64; 4], inside: Vec<Node>) -> Vec<Node> {
        if corners == [0.0; 4] {
            return vec![self.group([0.0; 2], size, true, inside)];
        }
        let mut shape = self.rectangle(size, corners);
        shape.name = "Cut".to_owned();
        shape.fill = Some(Paint::solid(Rgba::WHITE));
        let mut group = self.group([0.0; 2], size, false, inside);
        group.matte = Some(Matte {
            node: shape.id,
            by: Default::default(),
            invert: false,
        });
        vec![shape, group]
    }

    fn rectangle(&mut self, size: [f64; 2], corners: [f64; 4]) -> Node {
        let [one, ..] = corners;
        let is_even = corners.iter().all(|corner| *corner == one);
        let kind = NodeKind::Rectangle {
            corner_radius: if is_even { one } else { 0.0 },
        };
        let mut node = self.node(kind, [0.0; 2], Some(size));
        node.corners = (!is_even).then_some(corners);
        node.fill = None;
        node
    }

    /// A box with looks that a graphic does not have, as a picture.
    fn drawn(&mut self, part: &Part) -> Option<Node> {
        let styles = part.styles.as_ref().filter(|_| self.draws)?;
        let (frame, size) = reframe_render::page_box(styles, part.size)?;
        let file = reframe_media::encode_png(&frame).ok()?;
        self.pictures.push(file);
        let media = FIRST_OF_PICTURES + self.pictures.len() as u64;
        let mut node = self.picture(media, ImageFit::Stretch, size, [0.0; 4]);
        node.name = "Box".to_owned();
        Some(node)
    }

    /// Shadows below a picture of the box.
    fn with_picture(&mut self, part: &Part, node: Node) -> Shapes {
        let bare = Part {
            fills: Vec::new(),
            sides: part.sides.map(|side| Side { width: 0.0, ..side }),
            children: Vec::new(),
            words: Vec::new(),
            ..part.clone()
        };
        let mut found = self.box_of(&bare);
        if [node.width, node.height] == part.size.map(Some) {
            found.ids.push(node.id);
        }
        found.nodes.push(node);
        found
    }

    /// Shadows, fills and lines.
    fn box_of(&mut self, part: &Part) -> Shapes {
        let mut found = Shapes::default();
        let mut nodes = Vec::new();
        let mut shadow = None;
        let outside: Vec<_> = part
            .shadows
            .iter()
            .filter(|shadow| !shadow.inside)
            .collect();
        let covers = match part.fills.first() {
            Some(Fill::Plain(color)) => color[3] >= 1.0,
            _ => false,
        };
        match outside.as_slice() {
            [one] if one.spread == 0.0 && covers => {
                shadow = Some(Shadow {
                    color: rgba(one.color),
                    dx: one.offset[0],
                    dy: one.offset[1],
                    blur: one.blur / 2.0,
                });
            }
            all => {
                for one in all.iter().rev() {
                    let grown = part.size.map(|side| (side + 2.0 * one.spread).max(0.0));
                    let corners = part.corners.map(|corner| match corner > 0.0 {
                        true => (corner + one.spread).max(0.0),
                        false => 0.0,
                    });
                    let mut node = self.rectangle(grown, corners);
                    (node.x, node.y) = (one.offset[0] - one.spread, one.offset[1] - one.spread);
                    node.fill = Some(Paint::solid(rgba(one.color)));
                    node.blur = one.blur / 2.0;
                    node.name = "Shadow".to_owned();
                    nodes.push(node);
                }
            }
        }
        let mut fills = self.fills(&part.fills, part.size, part.corners);
        let first = fills.first().map(|node| node.id);
        if matches!(part.fills.first(), Some(Fill::Plain(_))) {
            found.looks.fill = first;
        }
        let [top, others @ ..] = &part.sides;
        let is_even = others.iter().all(|side| side == top);
        if is_even && top.width > 0.0 {
            // On the last fill, so that a plain card with a line stays one thing.
            let mut node = match fills.pop() {
                Some(node) if matches!(node.kind, NodeKind::Rectangle { .. }) => node,
                other => {
                    fills.extend(other);
                    self.rectangle(part.size, part.corners)
                }
            };
            node.stroke = Some(line(top.width, rgba(top.color), top.dash));
            found.looks.line = Some(node.id);
            fills.push(node);
        }
        if let Some(node) = fills.first_mut() {
            node.shadow = shadow;
        }
        if part.is_round {
            for node in &mut fills {
                if matches!(node.kind, NodeKind::Rectangle { .. }) {
                    node.kind = NodeKind::Ellipse {};
                    node.corners = None;
                }
            }
        }
        found.ids = fills.iter().map(|node| node.id).collect();
        nodes.extend(fills);
        if !is_even {
            nodes.extend(self.sides(part));
        }
        for node in &mut nodes {
            if node.name.is_empty() {
                node.name = "Box".to_owned();
            }
        }
        found.nodes = nodes;
        found
    }

    /// Lines that are not the same on all sides, each as a bar.
    fn sides(&mut self, part: &Part) -> Vec<Node> {
        let [w, h] = part.size;
        let [top, right, bottom, left] = part.sides;
        let bars = [
            (top, [0.0, 0.0], [w, top.width]),
            (right, [w - right.width, 0.0], [right.width, h]),
            (bottom, [0.0, h - bottom.width], [w, bottom.width]),
            (left, [0.0, 0.0], [left.width, h]),
        ];
        let mut nodes = Vec::new();
        for (side, at, size) in bars {
            if side.width <= 0.0 {
                continue;
            }
            let mut bar = self.rectangle(size, [0.0; 4]);
            [bar.x, bar.y] = at;
            bar.fill = Some(Paint::solid(rgba(side.color)));
            bar.name = "Line".to_owned();
            nodes.push(bar);
        }
        match part.corners == [0.0; 4] || nodes.is_empty() {
            true => nodes,
            false => self.cut(part.size, part.corners, nodes),
        }
    }

    fn fills(&mut self, fills: &[Fill], size: [f64; 2], corners: [f64; 4]) -> Vec<Node> {
        let mut nodes: Vec<Node> = Vec::new();
        for fill in fills {
            let paint = match fill {
                Fill::Plain(color) => Paint::solid(rgba(*color)),
                Fill::Gradient(gradient) => match self.paint(gradient, size) {
                    Some(paint) => paint,
                    None => {
                        let round = self.round(gradient, size);
                        nodes.extend(self.cut(size, corners, vec![round]));
                        continue;
                    }
                },
                Fill::Picture { media, covers } => {
                    let fit = match covers {
                        true => ImageFit::Cover,
                        false => ImageFit::Contain,
                    };
                    nodes.push(self.picture(*media, fit, size, corners));
                    continue;
                }
            };
            match nodes.last_mut() {
                Some(node)
                    if matches!(node.kind, NodeKind::Rectangle { .. }) && node.fill.is_some() =>
                {
                    node.fills.push(Coat {
                        look: paint,
                        opacity: 1.0,
                        blend: BlendMode::Normal,
                        hidden: false,
                    });
                }
                _ => {
                    let mut node = self.rectangle(size, corners);
                    node.fill = Some(paint);
                    nodes.push(node);
                }
            }
        }
        nodes
    }

    /// `None` for a circle in a box that is not square, which a paint cannot have.
    fn paint(&mut self, gradient: &Gradient, [w, h]: [f64; 2]) -> Option<Paint> {
        Some(match gradient {
            Gradient::Linear {
                from,
                to,
                stops: own,
            } => {
                // The line is made longer for stops that lie beyond it.
                let last = own.last().map_or(1.0, |(at, _)| at.max(1.0));
                let to = std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * last);
                Paint::Linear {
                    from: *from,
                    to,
                    stops: stops(own, 1.0 / last),
                }
            }
            Gradient::Radial {
                center,
                radius,
                stops: own,
            } => {
                let shares = [radius[0] / w.max(1.0), radius[1] / h.max(1.0)];
                if (shares[0] - shares[1]).abs() > 0.01 * shares[0].max(shares[1]) {
                    return None;
                }
                let last = own.last().map_or(1.0, |(at, _)| *at).max(0.001);
                Paint::Radial {
                    center: *center,
                    radius: (shares[0] * last).max(0.001),
                    stops: stops(own, 1.0 / last),
                }
            }
            Gradient::Conic {
                center,
                angle,
                stops: own,
            } => Paint::Angular {
                center: *center,
                angle: *angle,
                stops: stops(own, 1.0),
            },
        })
    }

    /// A circle or ellipse of its own shape: a rectangle that is large enough for all of the box and has
    /// its shape.
    fn round(&mut self, gradient: &Gradient, [w, h]: [f64; 2]) -> Node {
        let Gradient::Radial {
            center,
            radius,
            stops: own,
        } = gradient
        else {
            return self.rectangle([w, h], [0.0; 4]);
        };
        let (x, y) = (center[0] * w, center[1] * h);
        let radius = radius.map(|side| side.max(0.5));
        let reach = [x, w - x, y, h - y].map(f64::abs);
        let across = reach[0].max(reach[1]) / radius[0];
        let down = reach[2].max(reach[3]) / radius[1];
        let last = own.last().map_or(1.0, |(at, _)| *at).max(0.001);
        // Half of a side, in radiuses.
        let half = across.max(down).max(last);
        let sides = radius.map(|side| 2.0 * half * side);
        let mut node = self.rectangle(sides, [0.0; 4]);
        (node.x, node.y) = (x - sides[0] / 2.0, y - sides[1] / 2.0);
        node.fill = Some(Paint::Radial {
            center: [0.5, 0.5],
            radius: last / (2.0 * half),
            stops: stops(own, 1.0 / last),
        });
        node.name = "Glow".to_owned();
        node
    }

    fn picture(&mut self, media: u64, fit: ImageFit, size: [f64; 2], corners: [f64; 4]) -> Node {
        let [one, ..] = corners;
        let is_even = corners.iter().all(|corner| *corner == one);
        let kind = NodeKind::Image {
            asset: Id(media),
            fit,
            corner_radius: if is_even { one } else { 0.0 },
        };
        let mut node = self.node(kind, [0.0; 2], Some(size));
        node.corners = (!is_even).then_some(corners);
        node.name = "Picture".to_owned();
        node
    }

    fn content(&mut self, part: &Part) -> Option<Node> {
        if let Some((media, [x, y, w, h], fit)) = &part.picture {
            let fit = match *fit {
                "cover" => ImageFit::Cover,
                "contain" => ImageFit::Contain,
                _ => ImageFit::Stretch,
            };
            let mut node = self.picture(*media, fit, [*w, *h], part.corners);
            (node.x, node.y) = (*x, *y);
            return Some(node);
        }
        let (svg, [x, y, w, h]) = part.drawing.as_ref()?;
        let Ok(read) = reframe_vector::svg::read(svg.as_bytes()) else {
            self.lost.insert(Lost::Drawing);
            return None;
        };
        if !read.notes.is_empty() || !read.pictures.is_empty() {
            self.lost.insert(Lost::Drawing);
        }
        let mut graphic = read.graphic;
        graphic.refresh_ids(&mut || {
            self.drawings += 1;
            self.count += 1;
            Id(FIRST_OF_DRAWINGS + self.drawings)
        });
        // It keeps its shape, in the middle of its box.
        let by = (w / graphic.width.max(0.001)).min(h / graphic.height.max(0.001));
        let size = [graphic.width, graphic.height];
        let mut group = self.group([0.0; 2], size, false, graphic.nodes);
        (group.scale_x, group.scale_y) = (by, by);
        (group.pivot_x, group.pivot_y) = (0.0, 0.0);
        let own = size.map(|side| side * by);
        (group.x, group.y) = (x + (w - own[0]) / 2.0, y + (h - own[1]) / 2.0);
        group.name = "Drawing".to_owned();
        Some(group)
    }

    fn words(&mut self, words: &Words) -> Node {
        // The largest letters make the height of a line.
        let size = |letters: &Letters| (letters.size * 10.0).round();
        let main = words.letters.iter().max_by(|a, b| {
            let sizes = size(a).total_cmp(&size(b));
            sizes.then(a.at.len().cmp(&b.at.len()))
        });
        let mut content = TextContent::new(&words.text);
        if let Some(main) = main {
            content.font_family = family(&main.fonts);
            content.size = main.size.clamp(1.0, 4_000.0);
            content.weight = main.weight;
            content.italic = main.italic;
            content.underline = main.underline;
            content.color = rgba(main.color);
            content.letter_spacing = main.spacing;
            // One line is as high as 1.2 times the letters without a word about it.
            content.line_spacing = (words.line / (1.2 * content.size)).clamp(0.1, 10.0);
            let spans = words.letters.iter().filter_map(|run| {
                let plain = Span::new(run.at.start, run.at.end);
                let font = family(&run.fonts);
                let mut span = plain.clone();
                span.font_family = (font != content.font_family).then_some(font);
                span.scale = (run.size != main.size).then(|| run.size / main.size.max(1.0));
                span.weight = (run.weight != main.weight).then_some(run.weight);
                span.italic = (run.italic != main.italic).then_some(run.italic);
                span.underline = (run.underline != main.underline).then_some(run.underline);
                span.color = (run.color != main.color).then(|| rgba(run.color));
                span.letter_spacing = (run.spacing != main.spacing).then_some(run.spacing);
                span.highlight = run.behind.map(|(color, corner)| TextBox {
                    color: rgba(color),
                    padding: 0.0,
                    corner_radius: corner,
                });
                (span != plain).then_some(span)
            });
            content.spans = spans.collect();
        }
        // The letters stand on the same line as on the page.
        let own = keep_lines(&mut content, words);
        let lower = own.map_or(0.0, |own| words.baseline - own);
        content.align = match words.align {
            0 => Align::Center,
            1 => Align::Right,
            _ => Align::Left,
        };
        content.shadow = words.shadow.map(|shadow| Shadow {
            color: rgba(shadow.color),
            dx: shadow.offset[0],
            dy: shadow.offset[1],
            blur: shadow.blur / 2.0,
        });
        let [x, y, w, h] = words.place;
        if let Some(gradient) = &words.fill {
            content.fill = self.paint(gradient, [w, h]);
        }
        let kind = NodeKind::Text {
            content: Box::new(content),
            fit: TextFit::Grow,
            vertical: Place::Start,
        };
        let mut node = self.node(kind, [x, y], None);
        node.pin.y = Hold::Start;
        node.pin.x = Hold::Start;
        // A line that stands alone gets the room it needs: it must not break when it is a little wider.
        let widest = words.widths.iter().copied().fold(0.0, f64::max);
        let room = match words.widths.len() {
            _ if self.tight && words.fill.is_none() => widest + 2.0,
            0 | 1 => w.max(widest * 1.04 + 4.0),
            _ => w + 1.0,
        };
        node.width = Some(room);
        node.x -= (room - w) * f64::from(words.align + 1) / 2.0;
        node.y += lower;
        node.name = short(&words.text);
        node
    }
}

#[derive(Default)]
struct Shapes {
    nodes: Vec<Node>,
    ids: Vec<Id>,
    looks: Looks,
}

#[derive(Default)]
struct Looks {
    fill: Option<Id>,
    line: Option<Id>,
}

fn line(width: f64, color: Rgba, dash: Dash) -> Outline {
    let mut line = Outline::new(color, width);
    line.align = LineAlign::Inside;
    match dash {
        Dash::Solid => {}
        // As browsers do it.
        Dash::Dashed if width >= 3.0 => line.dash = vec![2.0 * width, width],
        Dash::Dashed => line.dash = vec![3.0 * width, 2.0 * width],
        Dash::Dotted => {
            line.dash = vec![0.0, 2.0 * width];
            line.cap = Cap::Round;
        }
    }
    line
}

/// Whether words reach out of a box of this size. The room above and below letters does not count.
fn leaves(words: &Words, size: [f64; 2]) -> bool {
    let [x, y, w, h] = words.place;
    let widest = words.widths.iter().copied().fold(0.0, f64::max);
    let left = x + (w - widest) * f64::from(words.align + 1) / 2.0;
    let slack = words.line * 0.25;
    left < -1.0 || left + widest > size[0] + 1.0 || y < -slack || y + h > size[1] + slack
}

/// Makes the lines as wide as on the page, and lets them break at the same words. Our letters stand a
/// little wider or closer than those of the page.
///
/// Answers with the place of its first baseline.
fn keep_lines(content: &mut TextContent, words: &Words) -> Option<f64> {
    let mut signs: Vec<char> = words.text.chars().collect();
    for at in &words.breaks {
        if let Some(before) = at.checked_sub(1).and_then(|before| signs.get_mut(before))
            && before.is_whitespace()
        {
            *before = '\n';
        }
    }
    let broken: String = signs.into_iter().collect();
    let widest = words.widths.iter().copied().fold(0.0, f64::max);
    let style = |content: &TextContent, width: Option<f64>| {
        let mut style = reframe_render::text::style(content, 1.0, 1);
        #[expect(clippy::cast_possible_truncation)]
        let width = width.map(|width| width.clamp(1.0, 16_000.0) as f32);
        style.max_width = width;
        style
    };
    let measured = |more: f64| {
        let mut content = content.clone();
        space(&mut content, more);
        let size = reframe_fx::text::measure_text(&style(&content, None), &broken);
        size.ok().map(|size| f64::from(size.width))
    };
    if let (Some(own), Some(spaced)) = (measured(0.0), measured(1.0))
        && spaced > own
    {
        // More than this would be seen; then something else is wrong.
        let most = content.size * 0.08;
        space(
            content,
            ((widest - own) / (spaced - own)).clamp(-most, most),
        );
    }
    if !words.breaks.is_empty() {
        let style = style(content, Some(words.place[2] + 1.0));
        let breaks = reframe_fx::text::break_lines(&style, &words.text);
        if breaks.is_ok_and(|breaks| breaks != broken) {
            content.text = broken;
        }
    }
    let measured = reframe_fx::text::measure_text(&style(content, None), &content.text);
    measured.ok().map(|size| f64::from(size.baseline))
}

fn space(content: &mut TextContent, more: f64) {
    content.letter_spacing += more;
    for span in &mut content.spans {
        if let Some(spacing) = &mut span.letter_spacing {
            *spacing += more;
        }
    }
}

/// What stands in the list of layers.
fn name(part: &Part) -> String {
    if part.is_named {
        return short(&part.name);
    }
    if let [words] = part.words.as_slice()
        && part.children.is_empty()
    {
        return short(&words.text);
    }
    let name = match part.name.as_str() {
        "img" => "Picture",
        "svg" => "Drawing",
        "h1" | "h2" | "h3" => "Heading",
        "p" | "span" | "strong" | "em" | "b" | "i" => "Text",
        "ul" | "ol" => "List",
        "li" => "Point",
        "table" => "Table",
        "tr" => "Row",
        "td" | "th" => "Cell",
        "html" => "Page",
        "hr" => "Line",
        _ if part.children.is_empty() => "Box",
        _ => "Group",
    };
    name.to_owned()
}

fn short(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ");
    match text.char_indices().nth(40) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text,
    }
}
