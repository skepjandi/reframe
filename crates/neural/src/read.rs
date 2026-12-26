//! Reading the text in a picture with PP-OCRv6 (small) on tract: one network finds the lines, another reads
//! each of them.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use reframe_frame::Frame;
use tract_onnx::prelude::*;

use crate::error::{NeuralError, Result};

/// The longer side of the picture in which lines are looked for.
const LOOK_SIDE: usize = 1280;
/// The network takes sides of this step.
const STEP: usize = 32;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
/// Above this a pixel is text, and above the other one a line is.
const TEXT: f32 = 0.2;
const LINE: f32 = 0.45;
/// The network draws lines thinner than they are.
const GROW: f64 = 1.4;
const MOST_LINES: usize = 300;
/// Height of a line as the second network reads it, and the widths it is given.
const READ_HEIGHT: usize = 48;
const WIDTHS: [usize; 8] = [160, 320, 480, 640, 960, 1280, 1920, 3200];

/// A line of text in a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    /// 0 to 1.
    pub sure: f32,
    /// In pixels: where it begins above, where it ends above, and the same below.
    pub corners: [[f64; 2]; 4],
}

type Plan = Arc<TypedSimplePlan>;

pub struct TextReader {
    finder: InferenceModel,
    reader: InferenceModel,
    letters: Vec<String>,
    readers: Mutex<BTreeMap<usize, Plan>>,
}

impl std::fmt::Debug for TextReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextReader").finish_non_exhaustive()
    }
}

fn load(path: &Path) -> Result<InferenceModel> {
    let framework = tract_onnx::onnx()
        .with_ignore_output_shapes(true)
        .with_ignore_value_info(true);
    framework.model_for_path(path).map_err(NeuralError::runtime)
}

fn plan(model: &InferenceModel, height: usize, width: usize) -> TractResult<Plan> {
    let model = model.clone();
    let model = model.with_input_fact(0, f32::fact([1, 3, height, width]).into())?;
    model.into_optimized()?.into_runnable()
}

fn ask(
    plan: &Plan,
    input: &[f32],
    height: usize,
    width: usize,
) -> TractResult<(Vec<usize>, Vec<f32>)> {
    let input = Tensor::from_shape(&[1, 3, height, width], input)?;
    let out = plan.run(tvec!(input.into()))?;
    let view = out[0].to_plain_array_view::<f32>()?;
    Ok((view.shape().to_vec(), view.iter().copied().collect()))
}

/// The letters of the network, from the list in its settings: a line `  - x` for each.
fn letters(settings: &str) -> Vec<String> {
    let list = settings
        .split_once("character_dict:")
        .map_or("", |(_, list)| list);
    let items = list.lines().filter_map(|line| line.strip_prefix("  - "));
    let mut letters = vec![String::new()];
    letters.extend(items.map(|item| {
        let inside = |quote: char| {
            let inner = item.strip_prefix(quote)?.strip_suffix(quote)?;
            (item.len() > 1).then_some(inner)
        };
        if let Some(inner) = inside('\'') {
            return inner.replace("''", "'");
        }
        match inside('"') {
            Some(inner) => unescaped(inner),
            None => item.to_owned(),
        }
    }));
    letters.push(" ".to_owned());
    letters
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.chars();
    while let Some(letter) = rest.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        let digits = match rest.next() {
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            Some('t') => {
                out.push('\t');
                continue;
            }
            Some('_') => {
                out.push('\u{a0}');
                continue;
            }
            Some(other) => {
                out.push(other);
                continue;
            }
            None => break,
        };
        let code: String = rest.by_ref().take(digits).collect();
        let code = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32);
        out.extend(code);
    }
    out
}

/// A rectangle that may be turned: its middle, half of its length and height, and the way it runs.
#[derive(Debug, Clone, Copy)]
struct Turned {
    middle: [f64; 2],
    half: [f64; 2],
    along: [f64; 2],
}

/// The points that hold all others.
fn hull(mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let turn = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let half = |points: &mut dyn Iterator<Item = [f64; 2]>| {
        let mut out: Vec<[f64; 2]> = Vec::new();
        for point in points {
            while let [.., a, b] = out[..]
                && turn(a, b, point) <= 0.0
            {
                out.pop();
            }
            out.push(point);
        }
        out.pop();
        out
    };
    let mut out = half(&mut points.iter().copied());
    out.extend(half(&mut points.iter().rev().copied()));
    out
}

/// The smallest rectangle around points, running as nearly to the right as it can.
fn around(points: Vec<[f64; 2]>) -> Option<Turned> {
    let hull = hull(points);
    let ends = hull.iter().cycle().skip(1);
    let mut best: Option<(f64, Turned)> = None;
    for (a, b) in hull.iter().zip(ends) {
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        if long <= 0.0 {
            continue;
        }
        let along = [(b[0] - a[0]) / long, (b[1] - a[1]) / long];
        let across = [-along[1], along[0]];
        let span = |way: [f64; 2]| {
            let on = hull.iter().map(|p| p[0] * way[0] + p[1] * way[1]);
            on.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| {
                (low.min(v), high.max(v))
            })
        };
        let ((l0, l1), (h0, h1)) = (span(along), span(across));
        let area = (l1 - l0) * (h1 - h0);
        if best.is_some_and(|(known, _)| known <= area) {
            continue;
        }
        let (l, h) = (f64::midpoint(l0, l1), f64::midpoint(h0, h1));
        let middle = [l * along[0] + h * across[0], l * along[1] + h * across[1]];
        let half = [(l1 - l0) / 2.0, (h1 - h0) / 2.0];
        best = Some((
            area,
            Turned {
                middle,
                half,
                along,
            },
        ));
    }
    best.map(|(_, mut own)| {
        // A quarter turn at a time, until it runs to the right.
        for _ in 0..3 {
            if own.along[0] > 0.7 {
                break;
            }
            own.along = [-own.along[1], own.along[0]];
            own.half.swap(0, 1);
        }
        own
    })
}

/// The lines in what the first network gave, with its sides.
fn lines(map: &[f32], w: usize) -> Vec<Turned> {
    let h = map.len() / w.max(1);
    let mut seen = vec![false; map.len()];
    let mut found = Vec::new();
    for start in 0..map.len() {
        if seen[start] || map[start] <= TEXT {
            continue;
        }
        seen[start] = true;
        let (mut open, mut edge) = (vec![start], Vec::new());
        let (mut count, mut sum) = (0usize, 0f64);
        while let Some(at) = open.pop() {
            let (x, y) = (at % w, at / w);
            count += 1;
            sum += f64::from(map[at]);
            let mut inside = x > 0 && y > 0 && x + 1 < w && y + 1 < h;
            for (dx, dy) in [
                (-1i64, 0i64),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, 1),
                (-1, 1),
                (1, -1),
            ] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let next = ny as usize * w + nx as usize;
                if map[next] <= TEXT {
                    inside = false;
                } else if !seen[next] {
                    seen[next] = true;
                    open.push(next);
                }
            }
            if !inside {
                let (x, y) = (x as f64, y as f64);
                edge.extend([[x, y], [x + 1.0, y], [x, y + 1.0], [x + 1.0, y + 1.0]]);
            }
        }
        if count < 10 || sum / (count as f64) < f64::from(LINE) {
            continue;
        }
        let Some(mut own) = around(edge) else {
            continue;
        };
        let [l, t] = own.half;
        let more = l * t * 4.0 * GROW / (4.0 * (l + t));
        own.half = [l + more, t + more];
        if own.half[0].min(own.half[1]) >= 2.0 {
            found.push(own);
        }
    }
    // As they are read.
    found.sort_by(|a, b| a.middle[1].total_cmp(&b.middle[1]));
    found.truncate(MOST_LINES);
    found
}

impl TextReader {
    /// From the two networks and the settings of the second, which hold its letters.
    pub fn load(finder: &Path, reader: &Path, settings: &Path) -> Result<TextReader> {
        let text = std::fs::read_to_string(settings);
        let text = text.map_err(|error| NeuralError::io("reading the letters", error))?;
        let letters = letters(&text);
        if letters.len() < 100 {
            return Err(NeuralError::ModelOutput("the letters are missing".into()));
        }
        Ok(TextReader {
            finder: load(finder)?,
            reader: load(reader)?,
            letters,
            readers: Mutex::default(),
        })
    }

    /// All lines that were found and could be read, from the top.
    pub fn read(&self, frame: &Frame, cancelled: &dyn Fn() -> bool) -> Result<Vec<Line>> {
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        let by = (LOOK_SIDE as f64 / w.max(h) as f64).min(1.0);
        let side = |v: usize| ((v as f64 * by / STEP as f64).round() as usize).max(1) * STEP;
        let (sw, sh) = (side(w), side(h));
        let (fx, fy) = (w as f64 / sw as f64, h as f64 / sh as f64);
        let mut input = vec![0f32; 3 * sw * sh];
        for y in 0..sh {
            for x in 0..sw {
                let at = [(x as f64 + 0.5) * fx, (y as f64 + 0.5) * fy];
                let color = sample(frame, at, [fx, 0.0], [0.0, fy]);
                for c in 0..3 {
                    // Blue comes first.
                    input[(c * sh + y) * sw + x] = (color[2 - c] / 255.0 - MEAN[c]) / STD[c];
                }
            }
        }
        let (_, map) = plan(&self.finder, sh, sw)
            .and_then(|plan| ask(&plan, &input, sh, sw))
            .map_err(NeuralError::runtime)?;
        if map.len() != sw * sh {
            return Err(NeuralError::ModelOutput("no map of the lines".into()));
        }
        let mut out = Vec::new();
        for own in lines(&map, sw) {
            if cancelled() {
                break;
            }
            let corner = |l: f64, t: f64| {
                let ([x, y], [ax, ay]) = (own.middle, own.along);
                let (l, t) = (l * own.half[0], t * own.half[1]);
                [(x + ax * l - ay * t) * fx, (y + ay * l + ax * t) * fy]
            };
            let mut corners = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(-1.0, 1.0),
                corner(1.0, 1.0),
            ];
            if own.half[1] > own.half[0] * 1.5 {
                // It runs down: the network reads it turned to the left.
                let [a, b, c, d] = corners;
                corners = [b, d, a, c];
            }
            let (text, sure) = self.line(frame, &corners)?;
            if !text.trim().is_empty() {
                out.push(Line {
                    text: text.trim().to_owned(),
                    sure,
                    corners,
                });
            }
        }
        Ok(out)
    }

    fn line(&self, frame: &Frame, corners: &[[f64; 2]; 4]) -> Result<(String, f32)> {
        let [start, end, below, _] = *corners;
        let way = |to: [f64; 2]| [to[0] - start[0], to[1] - start[1]];
        let (along, down) = (way(end), way(below));
        let (long, high) = (along[0].hypot(along[1]), down[0].hypot(down[1]));
        let most = WIDTHS[WIDTHS.len() - 1];
        let width = ((READ_HEIGHT as f64 * long / high.max(1.0)).ceil() as usize).clamp(8, most);
        let room = WIDTHS
            .into_iter()
            .find(|room| *room >= width)
            .unwrap_or(most);
        let step = |way: [f64; 2], count: usize| way.map(|v| v / count as f64);
        let (dx, dy) = (step(along, width), step(down, READ_HEIGHT));
        let mut input = vec![0f32; 3 * READ_HEIGHT * room];
        for y in 0..READ_HEIGHT {
            for x in 0..width {
                let (l, t) = (x as f64 + 0.5, y as f64 + 0.5);
                let at = [
                    start[0] + dx[0] * l + dy[0] * t,
                    start[1] + dx[1] * l + dy[1] * t,
                ];
                let color = sample(frame, at, dx, dy);
                for c in 0..3 {
                    input[(c * READ_HEIGHT + y) * room + x] = color[2 - c] / 127.5 - 1.0;
                }
            }
        }
        let mut readers = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
        let plan = match readers.get(&room) {
            Some(known) => Arc::clone(known),
            None => {
                let new = plan(&self.reader, READ_HEIGHT, room).map_err(NeuralError::runtime)?;
                readers.insert(room, Arc::clone(&new));
                new
            }
        };
        drop(readers);
        let (shape, scores) =
            ask(&plan, &input, READ_HEIGHT, room).map_err(NeuralError::runtime)?;
        if shape.last() != Some(&self.letters.len()) {
            return Err(NeuralError::ModelOutput(
                "it has other letters than its list".into(),
            ));
        }
        let (mut text, mut last) = (String::new(), 0);
        let (mut sum, mut count) = (0f32, 0u32);
        for scores in scores.chunks_exact(self.letters.len()) {
            let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
            let (letter, sure) = best.map_or((0, 0.0), |(letter, sure)| (letter, *sure));
            if letter != last && letter != 0 {
                text.push_str(&self.letters[letter]);
                (sum, count) = (sum + sure, count + 1);
            }
            last = letter;
        }
        Ok((text, sum / count.max(1) as f32))
    }
}

/// The mean colour of a small parallelogram with its middle at `at`.
fn sample(frame: &Frame, at: [f64; 2], dx: [f64; 2], dy: [f64; 2]) -> [f32; 3] {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let pixels = frame.data().as_chunks::<4>().0;
    let count = |way: [f64; 2]| (way[0].hypot(way[1]).ceil() as usize).clamp(1, 8);
    let (nx, ny) = (count(dx), count(dy));
    let mut sum = [0f32; 3];
    for j in 0..ny {
        for i in 0..nx {
            let l = (i as f64 + 0.5) / nx as f64 - 0.5;
            let t = (j as f64 + 0.5) / ny as f64 - 0.5;
            let x = at[0] + dx[0] * l + dy[0] * t - 0.5;
            let y = at[1] + dx[1] * l + dy[1] * t - 0.5;
            let (x, y) = (x.clamp(0.0, (w - 1) as f64), y.clamp(0.0, (h - 1) as f64));
            let (x0, y0) = (x as usize, y as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = (x.fract() as f32, y.fract() as f32);
            for (c, sum) in sum.iter_mut().enumerate() {
                let value = |x: usize, y: usize| f32::from(pixels[y * w + x][c]);
                let top = value(x0, y0) * (1.0 - fx) + value(x1, y0) * fx;
                let bottom = value(x0, y1) * (1.0 - fx) + value(x1, y1) * fx;
                *sum += top * (1.0 - fy) + bottom * fy;
            }
        }
    }
    sum.map(|v| v / (nx * ny) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letters_are_read_as_they_are_written_there() {
        let list = letters(
            "a: 1\n  character_dict:\n  - '!'\n  - ''''\n  - $\n  - \"\\u3000\"\n  - \"\\\\\"\n",
        );
        assert_eq!(list, ["", "!", "'", "$", "\u{3000}", "\\", " "]);
    }

    #[test]
    fn a_turned_line_is_found_with_its_angle() {
        let (w, h) = (300, 200);
        let (sin, cos) = 20f64.to_radians().sin_cos();
        let mut map = vec![0f32; w * h];
        for (at, value) in map.iter_mut().enumerate() {
            let (x, y) = ((at % w) as f64 + 0.5 - 150.0, (at / w) as f64 + 0.5 - 100.0);
            let (l, t) = (x * cos + y * sin, y * cos - x * sin);
            *value = if l.abs() < 80.0 && t.abs() < 10.0 {
                0.9
            } else {
                0.0
            };
        }
        map[0] = 0.9;
        let [one] = lines(&map, w)[..] else {
            panic!("not one line");
        };
        let angle = one.along[1].atan2(one.along[0]).to_degrees();
        assert!((angle - 20.0).abs() < 1.5, "{angle}");
        assert!((one.middle[0] - 150.0).abs() < 1.0 && (one.middle[1] - 100.0).abs() < 1.0);
        let more = 80.0 * 10.0 * GROW / 90.0;
        assert!((one.half[0] - 80.0 - more).abs() < 2.0 && (one.half[1] - 10.0 - more).abs() < 2.0);
    }
}
