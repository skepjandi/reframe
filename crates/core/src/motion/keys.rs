//! Turning animations into keyframes, for full control by hand.

use super::{Animation, AnimationSlot, DEAF, Motion, Motions, Parts, SOUND, edit};
use crate::canvas::Canvas;
use crate::clip::{Clip, ClipKind};
use crate::graphic::NodeProperty;
use crate::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack, MAX_KEYFRAMES};
use crate::op::OpError;
use crate::project::Id;
use crate::property::PropertyPath;
use crate::time::Ticks;

/// Frames of all things together that are looked at. A minute of a hundred things at 60 per second.
const MAX_SAMPLES: i64 = 400_000;

/// Whether keyframes can say everything the animation does.
fn has_keys(animation: &Animation, clip: &Clip) -> bool {
    let preset = animation.preset.as_str();
    let letters = animation.spread.is_some_and(|s| s.over != Parts::Children);
    let on_node = animation.node.is_some() || animation.spread.is_some();
    let drawable = || {
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return false;
        };
        let stroked = |id| graphic.node(id).is_some_and(|node| node.stroke.is_some());
        animation.spread.is_none() && animation.node.is_some_and(stroked)
    };
    let known = super::is_known(animation.slot, preset);
    let lost = SOUND.contains(&preset)
        || preset.starts_with("wipe_")
        || matches!(preset, "morph" | "highlight" | "count" | "dive");
    let scene = animation.slot == AnimationSlot::Whole && super::is_scene(&clip.kind);
    known
        && !scene
        && !letters
        && !lost
        && match preset {
            "blur" => on_node,
            "draw" => drawable(),
            _ => true,
        }
}

/// A thing that moves: the clip, or a node, and the animations that move it.
struct Target {
    node: Option<Id>,
    /// Each by its place in the list, with the part it moves and how many parts there are.
    by: Vec<(usize, usize, usize)>,
}

fn targets(clip: &Clip, chosen: &[Id]) -> Vec<Target> {
    let mut targets: Vec<Target> = Vec::new();
    let mut add = |node: Option<Id>, by| match targets.iter_mut().find(|t| t.node == node) {
        Some(target) => target.by.push(by),
        None => targets.push(Target { node, by: vec![by] }),
    };
    for (index, animation) in clip.animations.iter().enumerate() {
        if !chosen.contains(&animation.id) {
            continue;
        }
        if animation.spread.is_none() {
            add(animation.node, (index, 0, 1));
            continue;
        }
        let ClipKind::Graphic(graphic) = &clip.kind else {
            continue;
        };
        let group = animation.node.and_then(|id| graphic.node(id));
        let children = group.map_or(&graphic.nodes[..], |node| node.children());
        let shown: Vec<Id> = children
            .iter()
            .filter(|child| !child.hidden)
            .map(|child| child.id)
            .collect();
        for (part, child) in shown.iter().enumerate() {
            add(Some(*child), (index, part, shown.len()));
        }
    }
    targets
}

pub(crate) fn to_keyframes(
    clip: &mut Clip,
    canvas: &Canvas,
    which: Option<Id>,
) -> Result<(), OpError> {
    if let Some(id) = which
        && !clip.animations.iter().any(|a| a.id == id)
    {
        return Err(OpError::MissingAnimation {
            clip: clip.id,
            animation: id,
        });
    }
    let wanted = clip
        .animations
        .iter()
        .filter(|a| which.is_none_or(|id| a.id == id));
    let chosen: Vec<Id> = wanted.filter(|a| has_keys(a, clip)).map(|a| a.id).collect();
    if chosen.is_empty() {
        let why = "what it does cannot be said with keyframes";
        return Err(OpError::BadAnimation(why.to_owned()));
    }
    let step = canvas.frame_rate.ticks_per_frame().0;
    let last = clip.duration.0 - 1;
    let frames = last / step + 1;
    let targets = targets(clip, &chosen);
    if frames.saturating_mul(targets.len() as i64) > MAX_SAMPLES {
        let why = "the clip is too long for keyframes; make it shorter first";
        return Err(OpError::BadAnimation(why.to_owned()));
    }
    let times: Vec<Ticks> = (0..frames).map(|i| Ticks(i * step)).collect();
    let moments: Vec<Motions<'_>> = times.iter().map(|t| clip.motions(*t, DEAF)).collect();
    let size = [f64::from(canvas.width), f64::from(canvas.height)];
    let frame = match &clip.kind {
        ClipKind::Graphic(graphic) => graphic.frame(size).0,
        _ => size,
    };
    let mut tracks = Vec::new();
    for target in &targets {
        let motions: Vec<Motion> = moments
            .iter()
            .map(|moment| {
                let parts = target.by.iter();
                parts.fold(Motion::REST, |motion, (index, part, parts)| {
                    motion.then(moment.motion(*index, *part, *parts))
                })
            })
            .collect();
        let unit = if target.node.is_some() { frame } else { size };
        for (path, tolerance, change) in properties(target.node, unit) {
            if motions.iter().all(|m| change(m).is_rest()) {
                continue;
            }
            let (min, max) = path.range();
            let values = times.iter().zip(&motions).filter_map(|(time, motion)| {
                let base = clip.key_value_at(&path, *time)?;
                Some(change(motion).on(base, min, max))
            });
            let resting: Vec<bool> = motions.iter().map(|m| change(m).is_rest()).collect();
            let track = thin_out(&times, &values.collect::<Vec<_>>(), &resting, tolerance)?;
            tracks.push((path, track));
        }
    }
    drop(moments);
    clip.keyframes.extend(tracks);
    edit::retain(clip, |animation| !chosen.contains(&animation.id));
    Ok(())
}

/// What a motion does to one property.
enum Change {
    Add([f64; 2]),
    Multiply(f64),
}

impl Change {
    fn is_rest(&self) -> bool {
        match self {
            Change::Add(by) => *by == [0.0, 0.0],
            Change::Multiply(by) => *by == 1.0,
        }
    }

    fn on(&self, base: KeyValue, min: f64, max: f64) -> KeyValue {
        match (self, base) {
            (Change::Add(by), KeyValue::Point { point }) => KeyValue::Point {
                point: [0, 1].map(|i| (point[i] + by[i]).clamp(min, max)),
            },
            (Change::Add(by), KeyValue::Number(value)) => (value + by[0]).clamp(min, max).into(),
            (Change::Multiply(by), KeyValue::Number(value)) => (value * by).clamp(min, max).into(),
            (_, other) => other,
        }
    }
}

type Rule<'a> = (PropertyPath, f64, Box<dyn Fn(&Motion) -> Change + 'a>);

/// The properties a motion reaches, how far keys may be off, and what it does to each.
fn properties<'a>(node: Option<Id>, unit: [f64; 2]) -> Vec<Rule<'a>> {
    let add = |value: f64| Change::Add([value, 0.0]);
    let on = |property| node.map(|node| PropertyPath::Node { node, property });
    let or = |property, path: PropertyPath| on(property).unwrap_or(path);
    let mut rules: Vec<Rule<'a>> = vec![
        (
            or(NodeProperty::ScaleX, PropertyPath::ScaleX),
            0.001,
            Box::new(|m| Change::Multiply(m.scale)),
        ),
        (
            or(NodeProperty::ScaleY, PropertyPath::ScaleY),
            0.001,
            Box::new(|m| Change::Multiply(m.scale)),
        ),
        (
            or(NodeProperty::Rotation, PropertyPath::Rotation),
            0.05,
            Box::new(move |m| add(m.rotation)),
        ),
        (
            or(NodeProperty::Opacity, PropertyPath::Opacity),
            0.002,
            Box::new(|m| Change::Multiply(m.opacity)),
        ),
    ];
    match (
        on(NodeProperty::Position),
        on(NodeProperty::Blur),
        on(NodeProperty::TrimEnd),
    ) {
        (Some(position), Some(blur), Some(end)) => {
            let side = unit[0].min(unit[1]);
            rules.push((
                position,
                0.25,
                Box::new(move |m| Change::Add(m.offset(unit))),
            ));
            rules.push((blur, 0.1, Box::new(move |m| add(m.blur * side))));
            rules.push((end, 0.001, Box::new(|m| Change::Multiply(m.drawn))));
            let turns = [on(NodeProperty::DeviceTurn), on(NodeProperty::DeviceTilt)];
            for (axis, path) in turns.into_iter().enumerate() {
                let turn = move |m: &Motion| add(m.turn[axis]);
                rules.extend(path.map(|path| (path, 0.05, Box::new(turn) as _)));
            }
        }
        _ => {
            let x = move |m: &Motion| add(m.offset(unit)[0]);
            let y = move |m: &Motion| add(m.offset(unit)[1]);
            rules.push((PropertyPath::PositionX, 0.25, Box::new(x)));
            rules.push((PropertyPath::PositionY, 0.25, Box::new(y)));
        }
    }
    rules
}

/// The fewest keys with straight lines between them that stay within `tolerance` of every value, and
/// meet it exactly where the thing begins and ends to rest.
fn thin_out(
    times: &[Ticks],
    values: &[KeyValue],
    resting: &[bool],
    tolerance: f64,
) -> Result<KeyframeTrack<KeyValue>, OpError> {
    let numbers: Vec<[f64; 2]> = values
        .iter()
        .map(|value| match value {
            KeyValue::Number(value) => [*value, 0.0],
            KeyValue::Point { point } => *point,
            KeyValue::Switch(_) | KeyValue::Color { .. } => [0.0, 0.0],
        })
        .collect();
    let mut keep = vec![false; numbers.len()];
    let last = numbers.len().saturating_sub(1);
    for i in 0..numbers.len() {
        let turns = |j: usize| resting[i] && !resting[j];
        keep[i] = i == 0 || i == last || turns(i - 1) || turns(i + 1);
    }
    let fixed: Vec<usize> = (0..keep.len()).filter(|i| keep[*i]).collect();
    let mut open: Vec<_> = fixed.windows(2).map(|pair| (pair[0], pair[1])).collect();
    while let Some((from, to)) = open.pop() {
        let mut worst = (tolerance, None);
        for i in from + 1..to {
            let part = (i - from) as f64 / (to - from) as f64;
            let line = |axis: usize| {
                let (a, b) = (numbers[from][axis], numbers[to][axis]);
                numbers[i][axis] - (a + (b - a) * part)
            };
            let off = line(0).hypot(line(1));
            if off > worst.0 {
                worst = (off, Some(i));
            }
        }
        if let Some(i) = worst.1 {
            keep[i] = true;
            open.extend([(from, i), (i, to)]);
        }
    }
    let kept = keep.iter().zip(times.iter().zip(values));
    let keys: Vec<Keyframe<KeyValue>> = kept
        .filter(|(keep, _)| **keep)
        .map(|(_, (time, value))| Keyframe {
            time: *time,
            value: *value,
            interpolation: Interpolation::Linear,
        })
        .collect();
    if keys.len() > MAX_KEYFRAMES {
        let why = "it moves too often for keyframes; make the clip shorter first";
        return Err(OpError::BadAnimation(why.to_owned()));
    }
    let track = KeyframeTrack::new(keys);
    track.map_err(|e| OpError::BadAnimation(e.to_string()))
}
