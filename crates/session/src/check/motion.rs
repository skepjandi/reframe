//! Mistakes in how the parts of graphics move, measured from where they really are at each moment.
//! Whether a movement is beautiful is not told.

use std::collections::{BTreeSet, HashMap};

use reframe_core::graphic::{Graphic, Node, NodeKind, NodeProperty};
use reframe_core::keyframe::{Interpolation, KeyValue};
use reframe_core::motion::{Animation, AnimationSlot, Parts};
use reframe_core::property::PropertyPath;
use reframe_core::{Clip, ClipKind, Id, TICKS_PER_SECOND, Ticks};
use reframe_media::CancelToken;
use reframe_render::node_places;

use super::picture::visible;
use super::{Bench, Code, seconds, stop};
use crate::error::Result;

/// Moments that are looked at in one graphic.
const LOOKS: i64 = 150;
/// More parts than this that begin at once are a crowd.
const CROWD: usize = 5;
/// What begins within this time looks as if it began together.
const TOGETHER: i64 = TICKS_PER_SECOND * 3 / 20;
/// Less apart than this nobody sees that one came after the other.
const AT_ONCE: i64 = TICKS_PER_SECOND / 25;
/// A part is seen from here on.
const SEEN: f64 = 0.5;
/// So much of the smaller of two texts may be covered.
const COVERED: f64 = 0.15;
/// Presets that move, turn or grow; the others only fade, uncover or count.
const MOVES: [&str; 10] = [
    "slide_left",
    "slide_right",
    "slide_up",
    "slide_down",
    "rise",
    "fall",
    "zoom",
    "grow",
    "spin",
    "path",
];

/// What a page changes when it moves something.
const MOVING: [NodeProperty; 7] = [
    NodeProperty::Position,
    NodeProperty::Rotation,
    NodeProperty::ScaleX,
    NodeProperty::ScaleY,
    NodeProperty::Width,
    NodeProperty::Height,
    NodeProperty::Opacity,
];

/// Something that is drawn, and everything it is in; `None` is the clip.
pub struct Leaf<'a> {
    pub node: &'a Node,
    pub chain: Vec<Option<Id>>,
}

/// Everything in a graphic that is no group, from the bottom to the top.
pub fn leaves(graphic: &Graphic) -> Vec<Leaf<'_>> {
    fn walk<'a>(nodes: &'a [Node], chain: &[Option<Id>], found: &mut Vec<Leaf<'a>>) {
        for node in nodes.iter().filter(|node| !node.hidden) {
            let mut chain = chain.to_vec();
            chain.push(Some(node.id));
            match &node.kind {
                NodeKind::Group { children, .. } => walk(children, &chain, found),
                _ => found.push(Leaf { node, chain }),
            }
        }
    }
    let mut found = Vec::new();
    walk(&graphic.nodes, &[None], &mut found);
    found
}

/// From when to when, after the start of the clip, nothing makes it come or go.
pub fn rest(clip: &Clip, times: &[(Ticks, Ticks)], chain: &[Option<Id>]) -> (Ticks, Ticks) {
    let mut rest = (Ticks::ZERO, clip.duration);
    for (animation, (from, to)) in clip.animations.iter().zip(times) {
        if chain.contains(&animation.node) {
            match animation.slot {
                AnimationSlot::In => rest.0 = rest.0.max(*to),
                AnimationSlot::Out => rest.1 = rest.1.min(*from),
                AnimationSlot::Loop | AnimationSlot::Once | AnimationSlot::Whole => {}
            }
        }
    }
    rest
}

/// The longest time in which it is seen and no keyframe moves or fades it, for a page that was turned into a graphic.
/// `None` when it never stands still.
pub fn still(clip: &Clip, chain: &[Option<Id>]) -> Option<(Ticks, Ticks)> {
    let mut moves: Vec<(Ticks, Ticks)> =
        changes(clip, |node| chain.contains(&Some(node))).collect();
    moves.sort();
    let mut free = Ticks::ZERO;
    let mut gaps = Vec::new();
    for (from, to) in moves {
        if from > free {
            gaps.push((free, from));
        }
        free = free.max(to);
    }
    if clip.duration > free {
        gaps.push((free, clip.duration));
    }
    let is_seen = |(from, to): &(Ticks, Ticks)| {
        let middle = Ticks(from.0 + (to.0 - from.0) / 2);
        chain.iter().flatten().all(|node| {
            let path = PropertyPath::Node {
                node: *node,
                property: NodeProperty::Opacity,
            };
            let now = clip.keyframes.get(&path);
            let now = now.and_then(|track| track.sample(middle)?.number());
            now.is_none_or(|opacity| opacity > 0.05)
        })
    };
    // Of two that are as long, the later one: it has arrived by then.
    gaps.into_iter()
        .filter(is_seen)
        .max_by_key(|(from, to)| to.0 - from.0)
}

/// From when to when keyframes move, size or fade a node.
fn changes(clip: &Clip, wanted: impl Fn(Id) -> bool) -> impl Iterator<Item = (Ticks, Ticks)> {
    let tracks = clip.keyframes.iter().filter(move |(path, _)| match path {
        PropertyPath::Node { node, property } => MOVING.contains(property) && wanted(*node),
        _ => false,
    });
    tracks.flat_map(|(_, track)| {
        let pairs = track.keys().windows(2);
        let pairs = pairs.filter(|pair| pair[0].value != pair[1].value);
        pairs.map(|pair| (pair[0].time, pair[1].time))
    })
}

/// Whether a camera moves over what is in the clip, or over the clip.
pub fn is_filmed(clip: &Clip) -> bool {
    let by_hand = |path: &PropertyPath| matches!(path, PropertyPath::Camera(_));
    clip.animation(AnimationSlot::Whole).is_some() || clip.keyframes.keys().any(by_hand)
}

/// What to call a part, for people and with its number for an agent.
pub fn called(node: &Node) -> String {
    let words = match &node.kind {
        NodeKind::Text { content, .. } => content.text.chars().take(30).collect(),
        _ => String::new(),
    };
    let name = [node.name.as_str(), words.trim()];
    let name = name.into_iter().find(|name| !name.is_empty());
    match name {
        Some(name) => format!("{name:?} (part {})", node.id.0),
        None => format!("part {}", node.id.0),
    }
}

pub fn watch(bench: &mut Bench, cancel: &CancelToken) -> Result<()> {
    let project = bench.project;
    for clip in visible(project) {
        if let ClipKind::Graphic(graphic) = &clip.kind {
            stop(cancel)?;
            let times = clip.animation_times();
            if bench.pages.contains(&clip.id) {
                at_once(bench, clip, graphic);
            }
            stops_dead(bench, clip, graphic);
            begins(bench, clip, graphic, &times);
            elsewhere(bench, clip, graphic);
            on_the_way(bench, clip, graphic, &times, cancel)?;
        }
    }
    Ok(())
}

fn span(clip: &Clip, from: Ticks, to: Ticks) -> (Ticks, Ticks) {
    (Ticks(clip.start.0 + from.0), Ticks(clip.start.0 + to.0))
}

fn name_of(graphic: &Graphic, id: Option<Id>) -> String {
    let mut name = "the graphic".to_owned();
    graphic.visit(&mut |node| {
        if Some(node.id) == id {
            name = called(node);
        }
    });
    name
}

/// Even speed until a sudden halt.
fn stops_dead(bench: &mut Bench, clip: &Clip, graphic: &Graphic) {
    let times = clip.animation_times();
    for (animation, (from, to)) in clip.animations.iter().zip(times) {
        let arrives = animation.slot == AnimationSlot::In;
        let moves = MOVES.contains(&animation.preset.as_str());
        let even = animation.ease == Some(Interpolation::Linear);
        // Letters that come one by one are too short to be seen slowing down.
        let long = animation.duration.0 >= TICKS_PER_SECOND / 5;
        if arrives && moves && even && long {
            let name = name_of(graphic, animation.node);
            let message = format!("{name} moves at an even speed and halts at once");
            bench.add(Code::StopsDead, span(clip, from, to), &[clip.id], message);
        }
    }
}

/// How many things an animation sets off.
fn crowd(graphic: &Graphic, animation: &Animation) -> usize {
    let spread = animation.spread;
    if !spread.is_some_and(|s| s.over == Parts::Children && s.time.0 < TOGETHER) {
        return 1;
    }
    let mut children = graphic.nodes.len();
    graphic.visit(&mut |node| {
        if Some(node.id) == animation.node {
            children = node.children().len();
        }
    });
    children
}

/// Many at once, and two that nearly begin together.
fn begins(bench: &mut Bench, clip: &Clip, graphic: &Graphic, times: &[(Ticks, Ticks)]) {
    let starts = clip.animations.iter().zip(times);
    let mut starts: Vec<(&Animation, Ticks)> = starts
        .filter(|(a, _)| matches!(a.slot, AnimationSlot::In | AnimationSlot::Once))
        .map(|(animation, (from, _))| (animation, *from))
        .collect();
    starts.sort_by_key(|(_, from)| *from);
    let mut told = Ticks(-1);
    for (index, (_, from)) in starts.iter().enumerate() {
        let near = starts[index..].iter();
        let near = near.take_while(|(_, other)| other.0 - from.0 < TOGETHER);
        let mut seen = BTreeSet::new();
        let count: usize = near
            .filter(|(animation, _)| seen.insert(animation.node))
            .map(|(animation, _)| crowd(graphic, animation))
            .sum();
        if count > CROWD && *from > told {
            let message =
                format!("{count} things begin to move at once; nobody knows where to look");
            let to = Ticks(from.0 + TOGETHER);
            bench.add(
                Code::TooMuchAtOnce,
                span(clip, *from, to),
                &[clip.id],
                message,
            );
            told = to;
        }
    }
    let frame = bench.project.canvas.frame_rate.ticks_per_frame().0;
    let gap = |index: usize| Some(starts.get(index + 1)?.1.0 - starts.get(index)?.1.0);
    for index in 0..starts.len().saturating_sub(1) {
        let (one, other) = (starts[index], starts[index + 1]);
        let Some(apart) = gap(index).filter(|apart| (1..=2 * frame).contains(apart)) else {
            continue;
        };
        // Steps of the same size are a row of things that is meant to be one.
        let before = index.checked_sub(1).and_then(gap);
        let stepped = [before, gap(index + 1)].contains(&Some(apart));
        if !stepped && one.0.node != other.0.node {
            let (first, second) = (name_of(graphic, one.0.node), name_of(graphic, other.0.node));
            let apart = seconds(Ticks(apart));
            let message =
                format!("{first} and {second} begin {apart} s apart, which looks like a mistake");
            bench.add(
                Code::AlmostTogether,
                span(clip, one.1, other.1),
                &[clip.id],
                message,
            );
        }
    }
}

/// Many things of a page that begin at once.
fn at_once(bench: &mut Bench, clip: &Clip, graphic: &Graphic) {
    let mut starts = Vec::new();
    graphic.visit(&mut |node| {
        let first = changes(clip, |id| id == node.id)
            .map(|(from, _)| from)
            .min();
        starts.extend(first);
    });
    starts.sort();
    for (index, from) in starts.iter().enumerate() {
        let near = starts[index..].iter();
        // Lines that come one after the other are one thing, however fast.
        let count = near.take_while(|other| other.0 - from.0 < AT_ONCE).count();
        if count > CROWD {
            let message =
                format!("{count} things begin to move at once; nobody knows where to look");
            let to = Ticks(from.0 + TOGETHER);
            bench.add(
                Code::TooMuchAtOnce,
                span(clip, *from, to),
                &[clip.id],
                message,
            );
            return;
        }
    }
}

/// Keyframes that never pass the place the part was given.
fn elsewhere(bench: &mut Bench, clip: &Clip, graphic: &Graphic) {
    let near = (graphic.width.min(graphic.height)) * 0.01;
    for leaf in leaves(graphic) {
        let path = PropertyPath::Node {
            node: leaf.node.id,
            property: NodeProperty::Position,
        };
        let Some(track) = clip.keyframes.get(&path) else {
            continue;
        };
        let home = [leaf.node.x, leaf.node.y];
        let at_home = track.keys().iter().any(|key| match key.value {
            KeyValue::Point { point } => (0..2).all(|i| (point[i] - home[i]).abs() <= near),
            _ => true,
        });
        if !at_home {
            let message = format!(
                "{} is designed for {:.0}, {:.0} and its movement never gets there",
                called(leaf.node),
                home[0],
                home[1]
            );
            let whole = span(clip, Ticks::ZERO, clip.duration);
            bench.add(Code::EndsElsewhere, whole, &[clip.id], message);
        }
    }
}

fn size([left, top, right, bottom]: [f64; 4]) -> f64 {
    (right - left).max(0.0) * (bottom - top).max(0.0)
}

fn common(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Parts that leave the picture, and texts that run into one another, while something moves.
fn on_the_way(
    bench: &mut Bench,
    clip: &Clip,
    graphic: &Graphic,
    times: &[(Ticks, Ticks)],
    cancel: &CancelToken,
) -> Result<()> {
    if clip.animations.is_empty() && clip.keyframes.is_empty() {
        return Ok(());
    }
    let canvas = &bench.project.canvas;
    let canvas = [f64::from(canvas.width), f64::from(canvas.height)];
    let picture = [0.0, 0.0, canvas[0], canvas[1]];
    // A camera that travels leaves things behind on purpose.
    let filmed = is_filmed(clip);
    let parts = leaves(graphic);
    let rests: HashMap<Id, (Ticks, Ticks)> = parts
        .iter()
        .map(|leaf| {
            let still = bench
                .pages
                .contains(&clip.id)
                .then(|| still(clip, &leaf.chain));
            let resting = still
                .flatten()
                .unwrap_or_else(|| rest(clip, times, &leaf.chain));
            (leaf.node.id, resting)
        })
        .collect();
    let of: HashMap<Id, &Leaf<'_>> = parts.iter().map(|leaf| (leaf.node.id, leaf)).collect();
    let is_text = |id: Id| {
        of.get(&id)
            .is_some_and(|l| matches!(l.node.kind, NodeKind::Text { .. }))
    };
    let mut outside: BTreeSet<Id> = BTreeSet::new();
    let mut hit: BTreeSet<(Id, Id)> = BTreeSet::new();
    // Where everything rests: what is there already is no matter of movement.
    // A loop never rests, so the animations stay out of it.
    let still = Clip {
        animations: Vec::new(),
        ..clip.clone()
    };
    let middle = |id: Id| rests.get(&id).map(|(a, b)| Ticks(a.0 + (b.0 - a.0) / 2));
    let at_rest = |id: Id| {
        let places = node_places(canvas, &still, middle(id)?);
        places.into_iter().find(|place| place.node == id)
    };
    let homes: HashMap<Id, [f64; 4]> = parts
        .iter()
        .take(200)
        .filter_map(|leaf| Some((leaf.node.id, at_rest(leaf.node.id)?.area)))
        .collect();
    let step = (clip.duration.0 / LOOKS).max(TICKS_PER_SECOND / 15);
    let mut now = 0;
    while now < clip.duration.0 {
        stop(cancel)?;
        let rel = Ticks(now);
        now += step;
        let places = node_places(canvas, clip, rel);
        let seen: Vec<_> = places.iter().filter(|p| p.opacity > SEEN).collect();
        for (index, place) in seen.iter().enumerate() {
            let (Some(home), Some(rest)) = (homes.get(&place.node), rests.get(&place.node)) else {
                continue;
            };
            let resting = rest.0 <= rel && rel < rest.1;
            let inside = |area: [f64; 4]| size(common(area, picture)) / size(area).max(1.0);
            if resting
                && !filmed
                && inside(*home) > 0.99
                && inside(place.area) < 0.75
                && outside.insert(place.node)
            {
                let message = format!(
                    "{} moves out of the picture while it should be seen",
                    called(of[&place.node].node)
                );
                let at = span(clip, rel, Ticks(rel.0 + step));
                bench.add(Code::LeavesPicture, at, &[clip.id], message);
            }
            for other in &seen[index + 1..] {
                let pair = (place.node, other.node);
                let Some(others) = homes.get(&other.node) else {
                    continue;
                };
                let covered =
                    |a: [f64; 4], b: [f64; 4]| size(common(a, b)) > size(a).min(size(b)) * COVERED;
                if is_text(pair.0)
                    && is_text(pair.1)
                    && !covered(*home, *others)
                    && covered(place.area, other.area)
                    && hit.insert(pair)
                {
                    let message = format!(
                        "{} and {} run into one another on their way",
                        called(of[&pair.0].node),
                        called(of[&pair.1].node)
                    );
                    let at = span(clip, rel, Ticks(rel.0 + step));
                    bench.add(Code::PartsCollide, at, &[clip.id], message);
                }
            }
        }
    }
    Ok(())
}
