//! Values over time. What a node can say is taken over with its eases; everything else (curved ways,
//! an ease for each axis, a moving anchor) is sampled at every frame, so it is right at every frame.

use reframe_core::Ticks;
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack, MAX_KEYFRAMES};
use serde_json::Value;

use crate::VectorError;

/// How fast a composition runs inside of the file's.
#[derive(Debug, Clone, Copy)]
pub(super) struct Clock {
    /// The file's frame at which this one begins, counted from the start of the clip.
    pub start: f64,
    /// Frames of the file for one of its own.
    pub rate: f64,
    pub ticks_per_frame: f64,
    /// The file's length in frames.
    pub end: f64,
}

impl Clock {
    /// The file's frame for one of this composition.
    pub fn outer(&self, frame: f64) -> f64 {
        self.start + frame * self.rate
    }

    fn inner(&self, frame: f64) -> f64 {
        (frame - self.start) / self.rate
    }

    pub fn ticks(&self, frame: f64) -> Ticks {
        #[expect(clippy::cast_possible_truncation)]
        let ticks = (self.outer(frame) * self.ticks_per_frame).round() as i64;
        Ticks(ticks)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Key {
    frame: f64,
    value: Vec<f64>,
    /// Where it goes until the next key.
    end: Vec<f64>,
    hold: bool,
    /// For each axis; the last one counts for the rest.
    eases: Vec<[f64; 4]>,
    /// Handles of a curved way, from its ends.
    bend: Option<[[f64; 2]; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Anim {
    still: Vec<f64>,
    keys: Vec<Key>,
}

pub(super) fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.is_finite())
}

fn numbers(value: &Value) -> Result<Vec<f64>, VectorError> {
    let wrong = VectorError::NotReadable("a value is not a number");
    match value {
        Value::Array(items) => {
            let all = items.iter().map(|item| number(item).ok_or(wrong.clone()));
            all.collect()
        }
        value => Ok(vec![number(value).ok_or(wrong)?]),
    }
}

fn handles(key: &Value, axis: usize) -> [f64; 4] {
    let part = |side: &str, name: &str, usual: f64| {
        let value = &key[side][name];
        let found = match value {
            Value::Array(items) => items.get(axis).or(items.last()).and_then(number),
            value => number(value),
        };
        found.unwrap_or(usual)
    };
    let x = |side, usual| part(side, "x", usual).clamp(0.0, 1.0);
    [
        x("o", 0.0),
        part("o", "y", 0.0),
        x("i", 1.0),
        part("i", "y", 1.0),
    ]
}

fn pair(value: &Value) -> Option<[f64; 2]> {
    Some([number(&value[0])?, number(&value[1])?])
}

impl Anim {
    pub fn still(values: &[f64]) -> Anim {
        Anim {
            still: values.to_vec(),
            keys: Vec::new(),
        }
    }

    /// `usual` is for a property that is not there, and for axes that it leaves out.
    pub fn read(property: &Value, usual: &[f64]) -> Result<Anim, VectorError> {
        let value = match property.get("k") {
            Some(value) => value,
            None if property.is_null() || property.is_object() => return Ok(Anim::still(usual)),
            None => property,
        };
        let whole = |mut values: Vec<f64>| {
            let missing = usual.get(values.len()..).unwrap_or_default();
            values.extend_from_slice(missing);
            values
        };
        let keyed = value
            .as_array()
            .filter(|items| items.first().is_some_and(Value::is_object));
        let Some(items) = keyed else {
            return Ok(Anim::still(&whole(numbers(value)?)));
        };
        if items.len() > MAX_KEYFRAMES {
            return Err(VectorError::TooMuch("keyframes"));
        }
        let mut keys: Vec<Key> = Vec::with_capacity(items.len());
        for item in items {
            let frame = number(&item["t"]);
            let frame = frame.ok_or(VectorError::NotReadable("a keyframe has no time"))?;
            // Older files leave the value of the last key to the end of the one before.
            let value = match (item.get("s"), keys.last()) {
                (Some(value), _) => whole(numbers(value)?),
                (None, Some(before)) if before.end.is_empty() => before.value.clone(),
                (None, Some(before)) => before.end.clone(),
                (None, None) => whole(Vec::new()),
            };
            if let Some(before) = keys.last_mut() {
                if frame < before.frame {
                    return Err(VectorError::NotReadable("keyframes are not in order"));
                }
                if before.end.is_empty() {
                    before.end.clone_from(&value);
                }
            }
            let end = item.get("e").map(numbers).transpose()?.map(whole);
            let bend = pair(&item["to"]).zip(pair(&item["ti"]));
            let bend = bend.filter(|(to, ti)| to.iter().chain(ti).any(|side| side.abs() > 1e-6));
            keys.push(Key {
                frame,
                eases: (0..value.len().clamp(1, 4))
                    .map(|axis| handles(item, axis))
                    .collect(),
                value,
                end: end.unwrap_or_default(),
                hold: number(&item["h"]).is_some_and(|hold| hold != 0.0),
                bend: bend.map(|(to, ti)| [to, ti]),
            });
        }
        if let Some(last) = keys.last_mut() {
            last.end.clone_from(&last.value);
        }
        // Of two keys at one time the later one counts.
        let mut kept: Vec<Key> = Vec::with_capacity(keys.len());
        for key in keys {
            match kept.last_mut() {
                Some(last) if last.frame == key.frame => *last = key,
                _ => kept.push(key),
            }
        }
        match kept.len() {
            0 | 1 => Ok(Anim::still(kept.first().map_or(usual, |key| &key.value))),
            _ => Ok(Anim {
                still: Vec::new(),
                keys: kept,
            }),
        }
    }

    pub fn moves(&self) -> bool {
        !self.keys.is_empty()
    }

    /// What it is at the start of the clip.
    pub fn first(&self, clock: &Clock) -> Vec<f64> {
        self.sample(clock.inner(0.0))
    }

    pub fn sample(&self, frame: f64) -> Vec<f64> {
        let at = self.keys.partition_point(|key| key.frame <= frame);
        let Some(key) = at.checked_sub(1).and_then(|at| self.keys.get(at)) else {
            return self
                .keys
                .first()
                .map_or(&self.still, |key| &key.value)
                .clone();
        };
        let Some(next) = self.keys.get(at).filter(|_| !key.hold) else {
            return key.value.clone();
        };
        let part = (frame - key.frame) / (next.frame - key.frame);
        let ease = |axis: usize| {
            let ease = key.eases.get(axis).or(key.eases.last());
            let [x1, y1, x2, y2] = ease.copied().unwrap_or([0.0, 0.0, 1.0, 1.0]);
            Interpolation::Cubic { x1, y1, x2, y2 }.progress(part)
        };
        if let (Some([to, ti]), [x, y, ..], [ex, ey, ..]) = (key.bend, &key.value[..], &key.end[..])
        {
            let handles = [[x + to[0], y + to[1]], [ex + ti[0], ey + ti[1]]];
            let way = [[*x, *y], handles[0], handles[1], [*ex, *ey]];
            return along(way, ease(0)).to_vec();
        }
        let ends = key.end.iter().chain(std::iter::repeat(&0.0));
        let values = key.value.iter().zip(ends).enumerate();
        values
            .map(|(axis, (from, to))| from + (to - from) * ease(axis))
            .collect()
    }

    /// Whether keys of the core say the same, with one ease for each.
    fn is_plain(&self, clock: &Clock) -> bool {
        let early = self
            .keys
            .first()
            .is_some_and(|key| clock.outer(key.frame) < 0.0);
        let plain = |key: &Key| {
            let same = key.eases.windows(2).all(|two| two[0] == two[1]);
            let fits = key
                .eases
                .iter()
                .all(|ease| ease[1].abs() <= 4.0 && ease[3].abs() <= 4.0);
            key.hold || (key.bend.is_none() && same && fits)
        };
        // An end that is not the next value is a jump.
        let joins = |two: &[Key]| two[0].hold || two[0].end == two[1].value;
        !early && self.keys.iter().all(plain) && self.keys.windows(2).all(joins)
    }
}

/// The point at a share of the length of a curve.
fn along(way: [[f64; 2]; 4], share: f64) -> [f64; 2] {
    const STEPS: usize = 64;
    let point = |t: f64| {
        let u = 1.0 - t;
        let by = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        [0, 1].map(|axis| (0..4).map(|i| by[i] * way[i][axis]).sum::<f64>())
    };
    #[expect(clippy::cast_precision_loss)]
    let points: [[f64; 2]; STEPS + 1] = std::array::from_fn(|i| point(i as f64 / STEPS as f64));
    let far = |two: &[[f64; 2]]| (two[1][0] - two[0][0]).hypot(two[1][1] - two[0][1]);
    let whole: f64 = points.windows(2).map(far).sum();
    let mut left = whole * share;
    // An ease may go past both ends.
    if !(0.0..=whole).contains(&left) || whole == 0.0 {
        return [0, 1].map(|axis| way[0][axis] + (way[3][axis] - way[0][axis]) * share);
    }
    for two in points.windows(2) {
        let length = far(two);
        if left <= length {
            let part = if length > 0.0 { left / length } else { 0.0 };
            return [0, 1].map(|axis| two[0][axis] + (two[1][axis] - two[0][axis]) * part);
        }
        left -= length;
    }
    way[3]
}

/// Keyframes of all `parts` together. `value` makes the core's value of them and has to be linear
/// in each. `None` when nothing moves.
pub(super) fn track(
    parts: &[&Anim],
    clock: &Clock,
    value: &dyn Fn(&[Vec<f64>]) -> KeyValue,
) -> Option<KeyframeTrack<KeyValue>> {
    let moving: Vec<&&Anim> = parts.iter().filter(|part| part.moves()).collect();
    if let [only] = moving[..]
        && only.is_plain(clock)
    {
        let keys = only.keys.iter().map(|key| {
            let all = parts.iter().map(|part| match part.moves() {
                true => key.value.clone(),
                false => part.still.clone(),
            });
            let ease = key.eases.first().copied().unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let [x1, y1, x2, y2] = ease;
            Keyframe {
                time: clock.ticks(key.frame),
                value: value(&all.collect::<Vec<_>>()),
                interpolation: match key.hold {
                    true => Interpolation::Hold,
                    false if x1 == y1 && x2 == y2 => Interpolation::Linear,
                    false => Interpolation::Cubic { x1, y1, x2, y2 },
                },
            }
        });
        return KeyframeTrack::new(keys.collect()).ok();
    }
    let ends = moving
        .iter()
        .filter_map(|part| Some((part.keys.first()?, part.keys.last()?)));
    let ends = ends.map(|(first, last)| (clock.outer(first.frame), clock.outer(last.frame)));
    let (from, to) = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
    let (from, to) = (from.max(0.0).floor(), to.min(clock.end).ceil());
    #[expect(clippy::cast_precision_loss)]
    let step = ((to - from) / (MAX_KEYFRAMES - 2) as f64).ceil().max(1.0);
    let mut keys: Vec<Keyframe<KeyValue>> = Vec::new();
    let mut frame = from;
    loop {
        let inside = clock.inner(frame);
        let all: Vec<_> = parts.iter().map(|part| part.sample(inside)).collect();
        let now = value(&all);
        // A stretch in which nothing changes needs its two ends only.
        if let [.., a, b] = &mut keys[..]
            && a.value == now
            && b.value == now
        {
            keys.pop();
        }
        keys.push(Keyframe {
            time: clock.ticks(inside),
            value: now,
            interpolation: Interpolation::Linear,
        });
        if frame >= to {
            break;
        }
        frame = (frame + step).min(to);
    }
    KeyframeTrack::new(keys).ok()
}
