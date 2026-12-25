//! Conditions on what is drawn: which texts and parts there are, where they rest, how large they are
//! and how they move.

use reframe_core::graphic::hand::{MarkShape, Weather};
use reframe_core::graphic::{Node, NodeKind, Paint};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::{Clip, ClipKind, Id, Operation, Project, Rgba, TICKS_PER_SECOND, Ticks};
use reframe_render::node_places;
use serde::Deserialize;

/// Something that is drawn, by its name or by words in it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    pub part: Option<String>,
    pub text: Option<String>,
}

/// A node with the clip it is in and everything around it.
pub struct Found<'a> {
    clip: &'a Clip,
    pub node: &'a Node,
    chain: Vec<Option<Id>>,
}

fn seconds(time: Ticks) -> f64 {
    time.0 as f64 / TICKS_PER_SECOND as f64
}

fn walk<'a>(clip: &'a Clip, nodes: &'a [Node], chain: &[Option<Id>], found: &mut Vec<Found<'a>>) {
    for node in nodes.iter().filter(|node| !node.hidden) {
        let mut chain = chain.to_vec();
        chain.push(Some(node.id));
        walk(clip, node.children(), &chain, found);
        found.push(Found { clip, node, chain });
    }
}

/// The project with its titles as graphics: whether something is one or the other does not matter.
pub fn drawn(project: &Project) -> Project {
    let mut out = project.clone();
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    for clip in clips.filter(|clip| matches!(clip.kind, ClipKind::Text(_))) {
        // One that cannot be converted is left as it is, and then not found.
        let _ = reframe_core::apply(&mut out, Operation::ConvertToGraphic { clip: clip.id });
    }
    out
}

pub fn all(project: &Project) -> Vec<Found<'_>> {
    let mut found = Vec::new();
    for clip in project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips)
    {
        if let ClipKind::Graphic(graphic) = &clip.kind {
            walk(clip, &graphic.nodes, &[None], &mut found);
        }
    }
    found
}

fn words(node: &Node) -> &str {
    match &node.kind {
        NodeKind::Text { content, .. } => &content.text,
        _ => "",
    }
}

fn has(node: &Node, text: &str) -> bool {
    let plain = |text: &str| {
        let words: Vec<&str> = text.split_whitespace().collect();
        words.join(" ").to_lowercase()
    };
    plain(words(node)).contains(&plain(text))
}

pub fn find<'a, 'p>(all: &'a [Found<'p>], part: &Part) -> Result<&'a Found<'p>, String> {
    let is = |found: &&Found<'_>| match (&part.part, &part.text) {
        (Some(name), _) => found.node.name == *name,
        (None, Some(text)) => has(found.node, text),
        (None, None) => false,
    };
    let found = all.iter().find(is);
    let name = part.part.as_ref().or(part.text.as_ref());
    found.ok_or_else(|| format!("{:?} is not drawn", name.map_or("", String::as_str)))
}

impl Found<'_> {
    fn moves(&self) -> impl Iterator<Item = (&Animation, (Ticks, Ticks))> {
        let times = self.clip.animation_times();
        let all = self.clip.animations.iter().zip(times);
        all.filter(|(animation, _)| self.chain.contains(&animation.node))
    }

    /// On the timeline: from when to when nothing makes it come or go, in seconds.
    pub fn rests(&self) -> (f64, f64) {
        let mut rest = (Ticks::ZERO, self.clip.duration);
        for (animation, (from, to)) in self.moves() {
            match animation.slot {
                AnimationSlot::In => rest.0 = rest.0.max(to),
                AnimationSlot::Out => rest.1 = rest.1.min(from),
                AnimationSlot::Loop | AnimationSlot::Once | AnimationSlot::Whole => {}
            }
        }
        let start = seconds(self.clip.start);
        (start + seconds(rest.0), start + seconds(rest.1))
    }

    /// When it begins to appear, on the timeline.
    pub fn begins(&self) -> f64 {
        let comes = self.moves().filter(|(a, _)| a.slot == AnimationSlot::In);
        let first = comes.map(|(_, (from, _))| from).max();
        seconds(self.clip.start) + seconds(first.unwrap_or_default())
    }

    /// Its own movement of this kind: the preset, and how long it takes.
    pub fn movement(&self, slot: AnimationSlot) -> Option<(&str, f64)> {
        let mut own = self.moves().filter(|(a, _)| a.slot == slot);
        own.next()
            .map(|(a, (from, to))| (a.preset.as_str(), seconds(Ticks(to.0 - from.0))))
    }

    /// Where it rests, in shares of the picture, and how high its letters are there, as a share of
    /// the shorter side.
    pub fn place(&self, project: &Project) -> Option<([f64; 4], f64)> {
        let canvas = [project.canvas.width, project.canvas.height].map(f64::from);
        let (from, to) = self.rests();
        let start = seconds(self.clip.start);
        let middle = (((from + to) / 2.0 - start) * TICKS_PER_SECOND as f64) as i64;
        let places = node_places(canvas, self.clip, Ticks(middle));
        let place = places.iter().find(|place| place.node == self.node.id)?;
        let size = match &self.node.kind {
            NodeKind::Text { content, .. } => content.size * place.scale,
            _ => place.area[3] - place.area[1],
        };
        let [left, top, right, bottom] = place.area;
        let shares = [
            left / canvas[0],
            top / canvas[1],
            right / canvas[0],
            bottom / canvas[1],
        ];
        Some((shares, size / canvas[0].min(canvas[1])))
    }

    pub fn color(&self) -> Option<Rgba> {
        match (&self.node.kind, &self.node.fill) {
            (NodeKind::Text { content, .. }, _) => Some(content.color),
            (_, Some(Paint::Solid { color })) => Some(*color),
            _ => None,
        }
    }
}

/// A mark of one of these shapes on a word.
pub fn marked(all: &[Found<'_>], word: &str, shapes: &[MarkShape]) -> bool {
    all.iter().any(|found| {
        let NodeKind::Mark(mark) = &found.node.kind else {
            return false;
        };
        let on = all.iter().find(|other| other.node.id == mark.on);
        let Some(on) = on.filter(|_| shapes.contains(&mark.shape)) else {
            return false;
        };
        let text: Vec<&str> = words(on.node).split_whitespace().collect();
        let [first, last] = mark
            .words
            .map_or([0, text.len().max(1) - 1], |w| w.map(usize::from));
        let covered = text.get(first..=last.min(text.len().max(1) - 1));
        let is = |other: &&str| other.trim_matches(|c: char| !c.is_alphanumeric()) == word;
        // Not half of the text, when one word was asked for.
        covered.is_some_and(|words| words.len() <= 2 && words.iter().any(is))
    })
}

pub fn falls(all: &[Found<'_>], look: Weather) -> bool {
    all.iter()
        .any(|found| matches!(&found.node.kind, NodeKind::Particles(p) if p.look == look))
}
