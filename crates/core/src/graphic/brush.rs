//! What is painted by hand: strokes, kept as data. They are small, sharp at every size, and one step back is
//! one stroke. Pixels are made of them when they are drawn and are never stored.
//!
//! Places are fractions of a box: that of the node, or for a picture the picture of its file. Sizes are
//! fractions of its shorter side.

use std::fmt::Write;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::affine::Affine;
use crate::color::Rgba;
use crate::visual::{FieldResult, check, in_range, is_default, is_one, one};

/// Strokes of one mask or painting.
pub const MAX_STROKES: usize = 2_000;
/// Points of one stroke.
pub const MAX_POINTS: usize = 4_000;
/// Points of all strokes of one mask or painting.
pub const MAX_ALL_POINTS: usize = 60_000;
/// Repairs of one picture.
pub const MAX_REPAIRS: usize = 500;

/// A mask that is painted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Brush {
    /// It holds everything before the first stroke, and strokes that erase take from it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub full: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Stroke>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub points: Track,
    /// How broad it is where the pen presses fully.
    pub size: f64,
    /// 0 has a sharp edge, 1 fades from the middle on.
    #[serde(default, skip_serializing_if = "is_default")]
    pub softness: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// Takes away instead of putting on.
    #[serde(default, skip_serializing_if = "is_default")]
    pub erase: bool,
    /// What its way goes around is covered as well.
    #[serde(default, skip_serializing_if = "is_default")]
    pub area: bool,
    /// Of a painting. A mask has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgba>,
}

/// Covers a part of a picture with another part of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Repair {
    pub stroke: Stroke,
    /// From a covered place to the one that is seen there instead.
    pub from: [f64; 2],
    /// Matched to the light and colour around it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub heal: bool,
}

/// The way of a stroke: across, down and how hard it presses, 0 to 1. As text it is `0.1 0.2,0.15 0.22 0.5`,
/// without the pressure where that is 1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track(pub Vec<[f64; 3]>);

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Track {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Track".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "Points of a stroke with commas between: across, down and, where it is not 1, how hard it presses.",
            "pattern": "^[-0-9. ,]+$"
        })
    }
}

impl Track {
    fn text(&self) -> String {
        let mut out = String::with_capacity(self.0.len() * 14);
        for (i, [x, y, press]) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            number(&mut out, *x);
            out.push(' ');
            number(&mut out, *y);
            if *press < 1.0 {
                out.push(' ');
                number(&mut out, *press);
            }
        }
        out
    }

    fn parse(text: &str) -> Option<Track> {
        let mut points = Vec::new();
        for point in text.split(',') {
            if points.len() == MAX_POINTS {
                return None;
            }
            let mut numbers = point.split_whitespace().map(str::parse::<f64>);
            let (x, y) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
            let press = numbers.next().transpose().ok()?.unwrap_or(1.0);
            if numbers.next().is_some() {
                return None;
            }
            points.push([x, y, press]);
        }
        Some(Track(points))
    }

    /// As it is after it was written and read.
    pub fn rounded(self) -> Track {
        let round = |v: f64| (v * 1e5).round() / 1e5;
        Track(self.0.into_iter().map(|point| point.map(round)).collect())
    }

    /// Without the points that a line between others passes within `most`. How hard they press counts as if
    /// all of it were `press` long.
    pub fn straightened(&self, most: f64, press: f64) -> Track {
        if self.0.len() < 3 {
            return self.clone();
        }
        let scaled: Vec<[f64; 3]> = self.0.iter().map(|[x, y, p]| [*x, *y, p * press]).collect();
        let mut out = Vec::new();
        bends(&scaled, most, &mut out);
        let press = press.max(1e-9);
        Track(
            out.into_iter()
                .map(|[x, y, p]| [x, y, (p / press).min(1.0)])
                .collect(),
        )
    }

    /// Fewer points: those nearer to the last one than `apart` are left out, but never the end.
    pub fn thinned(&self, apart: f64) -> Track {
        let mut kept: Vec<[f64; 3]> = Vec::new();
        for point in &self.0 {
            let far = kept.last().is_none_or(|last| {
                (last[0] - point[0]).hypot(last[1] - point[1]) >= apart
                    || (last[2] - point[2]).abs() > 0.1
            });
            if far {
                kept.push(*point);
            }
        }
        if let Some(end) = self.0.last()
            && kept.last() != Some(end)
        {
            if kept.len() > 1 {
                kept.pop();
            }
            kept.push(*end);
        }
        Track(kept)
    }
}

/// The points from which no other is further than `most`.
fn bends(points: &[[f64; 3]], most: f64, out: &mut Vec<[f64; 3]>) {
    // Those still to be looked at, the first on top: this can be as deep as there are points.
    let mut open = vec![(0, points.len() - 1)];
    out.push(points[0]);
    while let Some((from, to)) = open.pop() {
        let (a, b) = (points[from], points[to]);
        let along = [0, 1, 2].map(|i| b[i] - a[i]);
        let long: f64 = along.iter().map(|v| v * v).sum();
        let far = |p: &[f64; 3]| {
            let q = [0, 1, 2].map(|i| p[i] - a[i]);
            let on: f64 = q.iter().zip(along).map(|(q, v)| q * v).sum();
            let t = if long > 0.0 {
                (on / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off = [0, 1, 2].map(|i| q[i] - along[i] * t);
            off.iter().map(|v| v * v).sum::<f64>()
        };
        let between = points[from + 1..to].iter().map(far).enumerate();
        match between.max_by(|a, b| a.1.total_cmp(&b.1)) {
            Some((index, off)) if off > most * most => {
                let middle = from + 1 + index;
                open.push((middle, to));
                open.push((from, middle));
            }
            _ => out.push(b),
        }
    }
}

/// With five digits after the point at most.
fn number(out: &mut String, value: f64) {
    let from = out.len();
    let _ = write!(out, "{value:.5}");
    let short = out.trim_end_matches('0').trim_end_matches('.').len();
    out.truncate(short.max(from + 1));
}

impl Serialize for Track {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for Track {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Track, D::Error> {
        let text = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
        Track::parse(&text).ok_or_else(|| {
            serde::de::Error::custom("a stroke has points such as \"0.1 0.2,0.3 0.4\"")
        })
    }
}

impl Stroke {
    fn validate(&self) -> FieldResult {
        let points = &self.points.0;
        check((1..=MAX_POINTS).contains(&points.len()), "stroke.points")?;
        let near = |p: &[f64; 3]| {
            in_range(p[0], -5.0, 6.0) && in_range(p[1], -5.0, 6.0) && in_range(p[2], 0.0, 1.0)
        };
        check(points.iter().all(near), "stroke.points")?;
        check(in_range(self.size, 1e-5, 4.0), "stroke.size")?;
        check(in_range(self.softness, 0.0, 1.0), "stroke.softness")?;
        check(in_range(self.strength, 0.0, 1.0), "stroke.strength")
    }
}

/// Strokes that are painted one over the other.
pub(crate) fn validate_strokes(strokes: &[Stroke]) -> FieldResult {
    check(strokes.len() <= MAX_STROKES, "brush.strokes")?;
    let points: usize = strokes.iter().map(|stroke| stroke.points.0.len()).sum();
    check(points <= MAX_ALL_POINTS, "brush.points")?;
    strokes.iter().try_for_each(Stroke::validate)
}

pub(super) fn validate_repairs(repairs: &[Repair]) -> FieldResult {
    check(repairs.len() <= MAX_REPAIRS, "photo.repairs")?;
    let points: usize = repairs.iter().map(|own| own.stroke.points.0.len()).sum();
    check(points <= MAX_ALL_POINTS, "photo.repairs")?;
    for repair in repairs {
        repair.stroke.validate()?;
        let near = repair.from.iter().all(|v| in_range(*v, -1.0, 1.0));
        check(near, "photo.repairs")?;
    }
    Ok(())
}

/// How much of each pixel a stroke covers, in a part of a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Cover {
    /// Left and top in pixels.
    pub at: [u32; 2],
    pub size: [u32; 2],
    /// Row by row, 0 to 255.
    pub data: Vec<u8>,
}

impl Stroke {
    /// Whether a point of a box of `room`, or one so near to it, is on it.
    pub fn touches(&self, at: [f64; 2], room: [f64; 2], reach: f64) -> bool {
        let points = &self.points.0;
        let half = self.size * room[0].min(room[1]) / 2.0;
        let place = |p: [f64; 3]| ([p[0] * room[0], p[1] * room[1]], half * p[2]);
        let near = |a: [f64; 3], b: [f64; 3]| {
            let ((a, from), (b, to)) = (place(a), place(b));
            let along = [b[0] - a[0], b[1] - a[1]];
            let q = [at[0] - a[0], at[1] - a[1]];
            let long = along[0] * along[0] + along[1] * along[1];
            let t = match long > 0.0 {
                true => ((q[0] * along[0] + q[1] * along[1]) / long).clamp(0.0, 1.0),
                false => 0.0,
            };
            let far = (q[0] - along[0] * t).hypot(q[1] - along[1] * t);
            far <= from + (to - from) * t + reach
        };
        let within = || {
            let mut points = points.iter().map(|p| [p[0] * room[0], p[1] * room[1]]);
            let mut inside = false;
            if let Some(first) = points.next() {
                let mut last = first;
                for next in points.chain([first]) {
                    if (last[1] > at[1]) != (next[1] > at[1]) {
                        let along = (at[1] - last[1]) / (next[1] - last[1]);
                        inside ^= at[0] < last[0] + (next[0] - last[0]) * along;
                    }
                    last = next;
                }
            }
            inside
        };
        let way = !self.erase
            && match points.as_slice() {
                [one] => near(*one, *one),
                points => points.windows(2).any(|two| near(two[0], two[1])),
            };
        way || (self.area && !self.erase && within())
    }

    /// What it covers of a picture of `size` pixels, before its strength. `place` goes from a box of `room`
    /// to those pixels. `None` when it is nowhere in it.
    pub fn cover(&self, room: [f64; 2], place: Affine, size: [u32; 2]) -> Option<Cover> {
        let back = place.inverse()?;
        let short = room[0].min(room[1]);
        let radius = self.size * short / 2.0;
        // A line needs an edge of about a pixel, or it has steps.
        let pixel = (back.a * back.d - back.b * back.c).abs().sqrt();
        let points: Vec<[f64; 3]> = self
            .points
            .0
            .iter()
            .map(|[x, y, press]| [x * room[0], y * room[1], (radius * press).max(pixel * 0.35)])
            .collect();
        let stretch = place.a.hypot(place.b).max(place.c.hypot(place.d));
        let around = |[x, y, r]: [f64; 3]| {
            let [px, py] = place.apply([x, y]);
            let reach = r * stretch + 1.5;
            [px - reach, py - reach, px + reach, py + reach]
        };
        let grown = |a: [f64; 4], b: [f64; 4]| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        };
        let within = |[left, top, right, bottom]: [f64; 4]| {
            let low = |v: f64, most: u32| v.floor().clamp(0.0, f64::from(most)) as u32;
            let high = |v: f64, most: u32| v.ceil().clamp(0.0, f64::from(most)) as u32;
            [
                low(left, size[0]),
                low(top, size[1]),
                high(right, size[0]),
                high(bottom, size[1]),
            ]
        };
        let all = points.iter().copied().map(around).reduce(grown)?;
        let [left, top, right, bottom] = within(all);
        if left >= right || top >= bottom {
            return None;
        }
        let (width, height) = (right - left, bottom - top);
        let mut data = vec![0u8; width as usize * height as usize];
        let pairs = points.windows(2).map(|two| (two[0], two[1]));
        let single = (points.len() == 1).then(|| (points[0], points[0]));
        for (a, b) in pairs.chain(single) {
            let [x0, y0, x1, y1] = within(grown(around(a), around(b)));
            let along = [b[0] - a[0], b[1] - a[1]];
            let long = along[0] * along[0] + along[1] * along[1];
            for y in y0..y1 {
                let row = (y - top) as usize * width as usize;
                let row = &mut data[row + (x0 - left) as usize..row + (x1 - left) as usize];
                let mut p = back.apply([f64::from(x0) + 0.5, f64::from(y) + 0.5]);
                for value in row {
                    let q = [p[0] - a[0], p[1] - a[1]];
                    p = [p[0] + back.a, p[1] + back.b];
                    if *value == 255 {
                        continue;
                    }
                    let t = match long > 0.0 {
                        true => ((q[0] * along[0] + q[1] * along[1]) / long).clamp(0.0, 1.0),
                        false => 0.0,
                    };
                    let radius = a[2] + (b[2] - a[2]) * t;
                    // From the full middle to the edge, at least a pixel wide.
                    let fade = (radius * self.softness).max(pixel);
                    let edge = radius + (pixel - radius * self.softness).max(0.0) / 2.0;
                    let off = [q[0] - along[0] * t, q[1] - along[1] * t];
                    let far = off[0] * off[0] + off[1] * off[1];
                    if far >= edge * edge {
                        continue;
                    }
                    let far = far.sqrt();
                    let part = ((edge - far) / fade).clamp(0.0, 1.0);
                    let part = match self.softness > 0.0 {
                        true => part * part * (3.0 - 2.0 * part),
                        false => part,
                    };
                    *value = (*value).max((part * 255.0).round() as u8);
                }
            }
        }
        if self.area {
            let corners = points.iter().map(|[x, y, _]| place.apply([*x, *y]));
            fill(&mut data, &corners.collect::<Vec<_>>(), [left, top], width);
        }
        Some(Cover {
            at: [left, top],
            size: [width, height],
            data,
        })
    }
}

/// Covers every pixel whose middle is inside of a closed way.
fn fill(data: &mut [u8], corners: &[[f64; 2]], [left, top]: [u32; 2], width: u32) {
    let width = width as usize;
    let rows = data.len() / width.max(1);
    // Where the way crosses the middle of each row.
    let mut crossings = vec![Vec::new(); rows];
    let ends = corners.iter().cycle().skip(1);
    for (a, b) in corners.iter().zip(ends) {
        let (low, high) = if a[1] <= b[1] { (a, b) } else { (b, a) };
        let row = |y: f64| (y - f64::from(top) - 0.5).ceil().clamp(0.0, rows as f64) as usize;
        let slope = (high[0] - low[0]) / (high[1] - low[1]);
        for (index, row) in crossings
            .iter_mut()
            .enumerate()
            .take(row(high[1]))
            .skip(row(low[1]))
        {
            let y = f64::from(top) + index as f64 + 0.5;
            row.push(low[0] + (y - low[1]) * slope);
        }
    }
    for (row, mut found) in data.chunks_exact_mut(width).zip(crossings) {
        found.sort_by(f64::total_cmp);
        let column = |x: f64| (x - f64::from(left) - 0.5).ceil().clamp(0.0, width as f64) as usize;
        for pair in found.as_chunks::<2>().0 {
            row[column(pair[0])..column(pair[1])].fill(255);
        }
    }
}

/// Paints strokes on a picture of `size` pixels: a mask with one byte for each, or a painting with four,
/// whose colours are multiplied by their alpha.
pub fn paint(
    picture: &mut [u8],
    strokes: &[Stroke],
    room: [f64; 2],
    place: Affine,
    size: [u32; 2],
) {
    let rows = size[1] as usize;
    let most = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = match size[0] as usize * rows > ALONE {
        true => most.min(8).min(rows),
        false => 1,
    };
    if threads <= 1 {
        return paint_part(picture, strokes, room, place, size);
    }
    // Each thread has a band of the picture, which is a picture of its own further up.
    let high = rows.div_ceil(threads);
    let row = picture.len() / rows;
    std::thread::scope(|scope| {
        for (index, band) in picture.chunks_mut(high * row).enumerate() {
            let size = [size[0], (band.len() / row) as u32];
            let place = Affine::translate(0.0, -((index * high) as f64)).after(place);
            scope.spawn(move || paint_part(band, strokes, room, place, size));
        }
    });
}

/// Up to so many pixels one thread is as fast as several.
const ALONE: usize = 100_000;

fn paint_part(
    picture: &mut [u8],
    strokes: &[Stroke],
    room: [f64; 2],
    place: Affine,
    size: [u32; 2],
) {
    let pixels = size[0] as usize * size[1] as usize;
    let each = picture.len() / pixels.max(1);
    for stroke in strokes {
        let Some(cover) = stroke.cover(room, place, size) else {
            continue;
        };
        let [r, g, b, a] = stroke.color.map_or([255; 4], |c| [c.r, c.g, c.b, c.a]);
        let own = match (stroke.erase, each) {
            (true, _) => [0; 4],
            (false, 1) => [255; 4],
            (false, _) => [r, g, b, 255].map(u32::from),
        };
        let clear = if each == 1 || stroke.erase { 255 } else { a };
        let strength = (stroke.strength * f64::from(clear)).round() as u32;
        let width = cover.size[0] as usize;
        for (y, row) in cover.data.chunks_exact(width).enumerate() {
            let from = (cover.at[1] as usize + y) * size[0] as usize + cover.at[0] as usize;
            let Some(under) = picture.get_mut(from * each..(from + width) * each) else {
                break;
            };
            for (pixel, part) in under.chunks_exact_mut(each).zip(row) {
                let part = (u32::from(*part) * strength + 127) / 255;
                if part == 0 {
                    continue;
                }
                for (value, own) in pixel.iter_mut().zip(own) {
                    *value = ((u32::from(*value) * (255 - part) + own * part + 127) / 255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(points: &[[f64; 3]], size: f64) -> Stroke {
        Stroke {
            points: Track(points.to_vec()),
            size,
            softness: 0.0,
            strength: 1.0,
            erase: false,
            area: false,
            color: None,
        }
    }

    const SIDE: u32 = 100;

    fn painted(strokes: &[Stroke]) -> Vec<u8> {
        let mut mask = vec![0; (SIDE * SIDE) as usize];
        let place = Affine::scale(f64::from(SIDE), f64::from(SIDE));
        paint(&mut mask, strokes, [1.0, 1.0], place, [SIDE; 2]);
        mask
    }

    fn at(mask: &[u8], x: usize, y: usize) -> u8 {
        mask[y * SIDE as usize + x]
    }

    #[test]
    fn a_track_is_short_text_and_comes_back() {
        let track = Track(vec![
            [0.1, 0.2, 1.0],
            [0.5, 1.0 / 3.0, 0.25],
            [-0.5, 0.0, 1.0],
        ]);
        let text = serde_json::to_string(&track).unwrap();
        assert_eq!(text, "\"0.1 0.2,0.5 0.33333 0.25,-0.5 0\"");
        let back: Track = serde_json::from_str(&text).unwrap();
        assert_eq!(back, track.rounded());
        for bad in ["", "1", "1 2 3 4", "a b", "1 2,,3 4", "NaN 1 x"] {
            assert!(
                serde_json::from_value::<Track>(bad.into()).is_err(),
                "{bad}"
            );
        }
        let many = vec!["0 0"; MAX_POINTS + 1].join(",");
        assert!(serde_json::from_value::<Track>(many.into()).is_err());
    }

    #[test]
    fn a_stroke_covers_its_breadth_and_no_more() {
        let mask = painted(&[stroke(&[[0.2, 0.5, 1.0], [0.8, 0.5, 1.0]], 0.2)]);
        for (x, y, covered) in [
            (50, 50, 255),
            (50, 41, 255),
            (50, 38, 0),
            (12, 50, 255),
            (8, 50, 0),
        ] {
            assert_eq!(at(&mask, x, y), covered, "{x} {y}");
        }
        // One point is a dot, and pressing less makes it smaller.
        let mask = painted(&[stroke(&[[0.5, 0.5, 0.5]], 0.4)]);
        assert_eq!((at(&mask, 50, 58), at(&mask, 50, 62)), (255, 0));
    }

    #[test]
    fn softness_strength_and_the_eraser() {
        let soft = Stroke {
            softness: 1.0,
            ..stroke(&[[0.5, 0.5, 1.0]], 0.8)
        };
        let mask = painted(std::slice::from_ref(&soft));
        let line: Vec<u8> = (50..92).map(|x| at(&mask, x, 50)).collect();
        assert!(line[0] > 250 && line[41] == 0);
        assert!(line.windows(2).all(|two| two[0] >= two[1]), "{line:?}");
        // Going over the same place in one stroke does not add up.
        let there_and_back = [[0.2, 0.5, 1.0], [0.8, 0.5, 1.0], [0.2, 0.5, 1.0]];
        let half = Stroke {
            strength: 0.5,
            ..stroke(&there_and_back, 0.2)
        };
        let once = painted(std::slice::from_ref(&half));
        assert!(at(&once, 50, 50).abs_diff(128) <= 1);
        let twice = painted(&[half.clone(), half]);
        assert!(at(&twice, 50, 50).abs_diff(192) <= 1);
        let erase = Stroke {
            erase: true,
            ..stroke(&[[0.5, 0.5, 1.0]], 0.1)
        };
        let mask = painted(&[stroke(&there_and_back, 0.4), erase]);
        assert_eq!((at(&mask, 50, 50), at(&mask, 30, 50)), (0, 255));
    }

    #[test]
    fn a_painting_has_colours_multiplied_by_their_alpha() {
        let red = Stroke {
            color: Some(Rgba::new(200, 0, 0, 128)),
            ..stroke(&[[0.5, 0.5, 1.0]], 0.8)
        };
        let mut picture = vec![0; (SIDE * SIDE * 4) as usize];
        let place = Affine::scale(f64::from(SIDE), f64::from(SIDE));
        paint(&mut picture, &[red], [1.0, 1.0], place, [SIDE; 2]);
        let middle = (50 * SIDE as usize + 50) * 4;
        assert_eq!(picture[middle..middle + 4], [100, 0, 0, 128]);
        assert_eq!(picture[..4], [0; 4]);
    }

    #[test]
    fn it_is_the_same_wherever_and_however_large_it_is_drawn() {
        let own = stroke(&[[0.2, 0.2, 1.0], [0.7, 0.8, 0.4]], 0.15);
        let whole = own
            .cover([200.0, 100.0], Affine::scale(4.0, 4.0), [800, 400])
            .unwrap();
        // A part of it: everything 300 to the left and 150 up.
        let place = Affine::translate(-300.0, -150.0).after(Affine::scale(4.0, 4.0));
        let part = own.cover([200.0, 100.0], place, [200, 100]).unwrap();
        for y in 0..part.size[1] {
            for x in 0..part.size[0] {
                let there = [
                    x + part.at[0] + 300 - whole.at[0],
                    y + part.at[1] + 150 - whole.at[1],
                ];
                let a = part.data[(y * part.size[0] + x) as usize];
                let b = whole.data[(there[1] * whole.size[0] + there[0]) as usize];
                assert_eq!(a, b, "{x} {y}");
            }
        }
        assert!(
            own.cover([1.0, 1.0], Affine::translate(900.0, 0.0), [50, 50])
                .is_none()
        );
    }

    #[test]
    fn thinned_it_keeps_its_ends() {
        let line = Track(
            (0..=100)
                .map(|i| [f64::from(i) / 100.0, 0.5, 1.0])
                .collect(),
        );
        let thin = line.thinned(0.095);
        assert_eq!(
            (thin.0.len(), thin.0[0][0], thin.0.last().unwrap()[0]),
            (11, 0.0, 1.0)
        );
        // Of a straight line only the ends are needed, of a corner that as well.
        assert_eq!(line.straightened(1e-6, 0.1).0.len(), 2);
        let corner = Track([line.0.clone(), vec![[1.0, 0.9, 1.0], [1.0, 1.0, 1.0]]].concat());
        assert_eq!(
            corner.straightened(1e-6, 0.1).0,
            [[0.0, 0.5, 1.0], [1.0, 0.5, 1.0], [1.0, 1.0, 1.0]]
        );
        let dot = Track(vec![[0.5, 0.5, 1.0], [0.501, 0.5, 1.0]]);
        assert_eq!(dot.thinned(0.1).0.len(), 2);
    }

    #[test]
    fn an_area_covers_what_its_way_goes_around() {
        let square = [
            [0.2, 0.2, 1.0],
            [0.8, 0.2, 1.0],
            [0.8, 0.8, 1.0],
            [0.2, 0.8, 1.0],
        ];
        let mut closed = square.to_vec();
        closed.push(square[0]);
        let area = Stroke {
            area: true,
            ..stroke(&closed, 0.001)
        };
        let hole = Stroke {
            erase: true,
            points: Track(
                closed
                    .iter()
                    .map(|[x, y, p]| [x / 2.0 + 0.25, y / 2.0 + 0.25, *p])
                    .collect(),
            ),
            ..area.clone()
        };
        let mask = painted(&[area.clone(), hole]);
        let at = |x: usize, y: usize| mask[y * SIDE as usize + x];
        assert_eq!(
            (at(25, 50), at(75, 25), at(50, 50), at(10, 50), at(90, 90)),
            (255, 255, 0, 0, 0)
        );
        assert!(area.touches([50.0, 50.0], [100.0, 100.0], 0.0));
        assert!(!area.touches([10.0, 50.0], [100.0, 100.0], 0.0));
        // Hardly in the picture.
        let place = Affine::translate(-79.0, 0.0).after(Affine::scale(100.0, 100.0));
        let cover = area.cover([1.0, 1.0], place, [SIDE; 2]).unwrap();
        assert!(cover.size[0] <= 4 && cover.data.contains(&255));
    }
}
