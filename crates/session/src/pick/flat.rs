//! Taking a flat picture apart: its text becomes text, plain shapes become shapes, and what is left stays a
//! picture without them.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use reframe_core::graphic::{Node, NodeKind, Paint};
use reframe_core::text::{Align, TextContent};
use reframe_core::{AssetKind, ClipKind, Id, Operation, Project, Rgba};
use reframe_engine::{ResizeFilter, resize};
use reframe_frame::Frame;
use reframe_neural::matte::Alpha;
use reframe_neural::models::ModelStore;
use reframe_neural::read::{Line, TextReader};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{AppError, Result};
use crate::photo;
use crate::smart::{SmartContext, SmartPlan};

/// The three files that read text, which do nothing without each other.
pub const READ_MODELS: [&str; 3] = [
    "ppocr6-small-lines",
    "ppocr6-small-words",
    "ppocr6-small-letters",
];

/// A line that was read less surely stays a picture, unless the user wants it.
pub const SURE: f32 = 0.85;
/// The fonts that come with the app, so that the design looks the same everywhere, and their weights.
const FONTS: [(&str, &[u16]); 13] = [
    ("Noto Sans", &[400, 700]),
    ("Inter", &[400, 600, 800]),
    ("Oswald", &[400, 700]),
    ("Anton", &[400]),
    ("Bebas Neue", &[400]),
    ("Playfair Display", &[400, 700]),
    ("DM Serif Display", &[400]),
    ("Space Grotesk", &[400, 700]),
    ("JetBrains Mono", &[400, 700]),
    ("Fredoka", &[400, 600]),
    ("Bangers", &[400]),
    ("Caveat", &[400, 700]),
    ("Pacifico", &[400]),
];
/// Height of the letters while fonts are compared.
const TRIED: f64 = 64.0;
/// Rows of the picture of a line that is compared.
const ROWS: usize = 40;
const MOST_COLUMNS: usize = 900;
/// The longer side of the copy in which shapes are looked for.
const SHAPE_SIDE: f64 = 1024.0;
/// How different colours of one shape may be.
const PLAIN: i32 = 10;
/// A smaller part of the picture is no shape.
const LEAST: f64 = 0.002;
/// How well a shape has to fit.
const FITS: f64 = 0.985;
const MOST_SHAPES: usize = 60;

/// A line as the user sees and corrects it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlatLine {
    pub text: String,
    #[serde(default = "one")]
    pub sure: f32,
    /// In pixels of the file: its beginning and its end above, and the same below.
    pub corners: [[f64; 2]; 4],
}

fn one() -> f32 {
    1.0
}

/// A picture of a graphic that is taken apart.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatRequest {
    pub clip: Id,
    pub node: Id,
    /// Only what is in it is told, and nothing changes.
    pub look: bool,
    /// What the user confirmed. Without it, all that was read surely.
    pub lines: Option<Vec<FlatLine>>,
    pub shapes: bool,
    pub by_agent: bool,
}

/// Reads the text in a picture.
pub trait Reader: Send + Sync {
    fn read(&self, picture: &Frame, cancelled: &dyn Fn() -> bool) -> Result<Vec<Line>>;
}

/// The networks, loaded with the first picture.
pub struct ReadNetwork {
    paths: [PathBuf; 3],
    loaded: Mutex<Option<Arc<TextReader>>>,
}

fn failed(error: impl std::fmt::Display) -> AppError {
    AppError::state(error.to_string())
}

impl ReadNetwork {
    pub fn open(store: &ModelStore) -> Result<ReadNetwork> {
        let [a, b, c] = READ_MODELS.map(|id| store.path(id).map_err(failed));
        Ok(ReadNetwork {
            paths: [a?, b?, c?],
            loaded: Mutex::default(),
        })
    }
}

impl Reader for ReadNetwork {
    fn read(&self, picture: &Frame, cancelled: &dyn Fn() -> bool) -> Result<Vec<Line>> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let reader = match &*loaded {
            Some(reader) => Arc::clone(reader),
            None => {
                let [finder, words, letters] = &self.paths;
                let new = TextReader::load(finder, words, letters).map_err(failed)?;
                Arc::clone(loaded.insert(Arc::new(new)))
            }
        };
        drop(loaded);
        reader.read(picture, cancelled).map_err(failed)
    }
}

type Color = [f32; 3];

fn far(a: Color, b: Color) -> f32 {
    (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f32>().sqrt()
}

fn rgba(color: Color) -> Rgba {
    let [r, g, b] = color.map(|v| v.round().clamp(0.0, 255.0) as u8);
    Rgba::new(r, g, b, 255)
}

/// The box of a line in the picture, and what is in it.
struct Inside {
    /// Where it begins, and the ways along and down it, a pixel long.
    from: [f64; 2],
    along: [f64; 2],
    down: [f64; 2],
    size: [usize; 2],
    letters: Color,
    /// How much of each pixel is letter.
    ink: Vec<f32>,
}

impl Inside {
    fn of(picture: &Frame, corners: &[[f64; 2]; 4]) -> Option<Inside> {
        let [from, end, below, _] = *corners;
        let way = |to: [f64; 2]| [to[0] - from[0], to[1] - from[1]];
        let (along, down) = (way(end), way(below));
        let (long, high) = (along[0].hypot(along[1]), down[0].hypot(down[1]));
        if !(4.0..=20_000.0).contains(&long) || !(4.0..=20_000.0).contains(&high) {
            return None;
        }
        let (along, down) = (along.map(|v| v / long), down.map(|v| v / high));
        let (w, h) = (long.ceil() as usize, high.ceil() as usize);
        let (pw, ph) = (picture.width() as i64, picture.height() as i64);
        let pixels = picture.data().as_chunks::<4>().0;
        let mut colors = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (l, t) = (x as f64 + 0.5, y as f64 + 0.5);
                let at = [0, 1].map(|i| (from[i] + along[i] * l + down[i] * t).floor() as i64);
                let (x, y) = (at[0].clamp(0, pw - 1), at[1].clamp(0, ph - 1));
                let [r, g, b, _] = pixels[(y * pw + x) as usize].map(f32::from);
                colors.push([r, g, b]);
            }
        }
        // The box is larger than the letters, so its edge is what they stand on.
        let rim = (h / 12).max(1);
        let edge = colors.iter().enumerate().filter(|(at, _)| {
            let (x, y) = (at % w, at / w);
            y < rim || y + rim >= h || x < rim || x + rim >= w
        });
        let edge: Vec<Color> = edge.map(|(_, color)| *color).collect();
        let ground = [0, 1, 2].map(|c| {
            let mut values: Vec<f32> = edge.iter().map(|color| color[c]).collect();
            values.sort_by(f32::total_cmp);
            values[values.len() / 2]
        });
        let mut aways: Vec<f32> = colors.iter().map(|color| far(*color, ground)).collect();
        aways.sort_by(f32::total_cmp);
        let most = aways[(aways.len() - 1) * 98 / 100];
        if most < 24.0 {
            return None;
        }
        let full = colors
            .iter()
            .filter(|color| far(**color, ground) > most * 0.85);
        let (mut sum, mut count) = ([0f32; 3], 0f32);
        for color in full {
            (0..3).for_each(|c| sum[c] += color[c]);
            count += 1.0;
        }
        let letters = sum.map(|v| v / count.max(1.0));
        let way = [0, 1, 2].map(|c| letters[c] - ground[c]);
        let long: f32 = way.iter().map(|v| v * v).sum();
        let ink = colors.iter().map(|color| {
            let on: f32 = (0..3).map(|c| (color[c] - ground[c]) * way[c]).sum();
            (on / long.max(1.0)).clamp(0.0, 1.0)
        });
        Some(Inside {
            from,
            along,
            down,
            size: [w, h],
            letters,
            ink: ink.collect(),
        })
    }

    /// The box around the letters: left, top, width and height.
    fn bounds(&self) -> Option<[f64; 4]> {
        let [w, h] = self.size;
        bounds(&self.ink, w, h)
    }

    fn place(&self, l: f64, t: f64) -> [f64; 2] {
        [0, 1].map(|i| self.from[i] + self.along[i] * l + self.down[i] * t)
    }
}

fn bounds(ink: &[f32], w: usize, h: usize) -> Option<[f64; 4]> {
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (at, value) in ink.iter().enumerate() {
        if *value > 0.5 {
            let (x, y) = (at % w, at / w);
            (left, right) = (left.min(x), right.max(x + 1));
            (top, bottom) = (top.min(y), bottom.max(y + 1));
        }
    }
    let size = [right.checked_sub(left)?, bottom.checked_sub(top)?];
    (size[0] > 1 && size[1] > 1).then(|| [left as f64, top as f64, size[0] as f64, size[1] as f64])
}

/// A part of a mask in a raster of its own.
fn fitted(ink: &[f32], w: usize, part: [f64; 4], columns: usize) -> Vec<f32> {
    let h = ink.len() / w;
    let (fx, fy) = (part[2] / columns as f64, part[3] / ROWS as f64);
    let steps = |by: f64| (by.ceil() as usize).clamp(1, 6);
    let (nx, ny) = (steps(fx), steps(fy));
    let mut out = Vec::with_capacity(columns * ROWS);
    for y in 0..ROWS {
        for x in 0..columns {
            let mut sum = 0.0;
            for j in 0..ny {
                for i in 0..nx {
                    let px = part[0] + (x as f64 + (i as f64 + 0.5) / nx as f64) * fx;
                    let py = part[1] + (y as f64 + (j as f64 + 0.5) / ny as f64) * fy;
                    sum += ink[(py as usize).min(h - 1) * w + (px as usize).min(w - 1)];
                }
            }
            out.push(sum / (nx * ny) as f32);
        }
    }
    out
}

/// How alike two masks are, 0 to 1.
fn alike(a: &[f32], b: &[f32]) -> f64 {
    let pairs = || a.iter().zip(b);
    let both: f32 = pairs().map(|(a, b)| a.min(*b)).sum();
    let any: f32 = pairs().map(|(a, b)| a.max(*b)).sum();
    f64::from(both / any.max(1e-3))
}

/// A line as text: what it says in the font that looks most like it, in its place in the picture.
struct Text {
    content: TextContent,
    /// The middle of its box, its size, and how it is turned.
    middle: [f64; 2],
    size: [f64; 2],
    turned: f64,
}

fn text(inside: &Inside, words: &str) -> Option<Text> {
    let [w, h] = inside.size;
    let part = inside.bounds()?;
    let count = words.chars().count();
    let columns = ((part[2] / part[3] * ROWS as f64) as usize).clamp(8, MOST_COLUMNS);
    let wanted = fitted(&inside.ink, w, part, columns);
    debug_assert_eq!(inside.ink.len(), w * h);
    let mut best: Option<(f64, TextContent, [f64; 4], [f64; 4])> = None;
    for (family, weights) in FONTS {
        for weight in weights {
            let content = TextContent {
                font_family: family.to_owned(),
                size: TRIED,
                weight: *weight,
                align: Align::Left,
                ..TextContent::new(words)
            };
            let style = reframe_render::text::style(&content, 1.0, 16_000);
            let Ok(drawn) = reframe_fx::text::render_text_detailed(&style, words) else {
                continue;
            };
            let dw = drawn.frame.width() as usize;
            let alpha = drawn.frame.data().as_chunks::<4>().0.iter();
            let ink: Vec<f32> = alpha.map(|px| f32::from(px[3]) / 255.0).collect();
            let Some(own) = bounds(&ink, dw, ink.len() / dw.max(1)) else {
                continue;
            };
            let stretched = (own[2] / own[3]) / (part[2] / part[3]);
            let score = alike(&wanted, &fitted(&ink, dw, own, columns)) - stretched.ln().abs();
            if best.as_ref().is_none_or(|(known, ..)| score > *known) {
                let text_box = drawn.text_box;
                let corner = [text_box.x, text_box.y].map(f64::from);
                let sides = [text_box.width, text_box.height].map(f64::from);
                let sides = [corner[0], corner[1], sides[0], sides[1]];
                best = Some((score, content, own, sides));
            }
        }
    }
    let (_, mut content, own, text_box) = best?;
    let by = part[3] / own[3];
    content.size = (TRIED * by * 10.0).round() / 10.0;
    content.color = rgba(inside.letters);
    let mut size = [text_box[2] * by, text_box[3] * by];
    // The rest of the difference goes between the letters.
    let spare = part[2] - own[2] * by;
    if count > 1 && spare.abs() > part[2] * 0.01 {
        content.letter_spacing = (spare / (count - 1) as f64 * 100.0).round() / 100.0;
        size[0] += spare;
    }
    // From the letters back to the box they stand in.
    let left = part[0] - (own[0] - text_box[0]) * by;
    let top = part[1] - (own[1] - text_box[1]) * by;
    let turned = inside.along[1].atan2(inside.along[0]).to_degrees();
    Some(Text {
        content,
        middle: inside.place(left + size[0] / 2.0, top + size[1] / 2.0),
        size,
        turned,
    })
}

/// Lines that run nearly the same way run the same way: that of most of them, or level.
fn straightened(texts: &mut [Text]) {
    let mut ways: Vec<f64> = texts.iter().map(|text| text.turned).collect();
    ways.sort_by(f64::total_cmp);
    let most = if ways.len() < 3 {
        0.0
    } else {
        ways[ways.len() / 2]
    };
    let most = if most.abs() < 1.0 { 0.0 } else { most };
    for text in texts {
        if (text.turned - most).abs() < 3.0 {
            text.turned = most;
        }
    }
}

/// A plain shape in the picture.
#[derive(Debug, Clone, PartialEq)]
struct Plain {
    round: bool,
    corner: f64,
    /// Left, top, width and height in pixels of the file.
    part: [f64; 4],
    color: Color,
}

/// Plain shapes, the largest first, and the colour of what is behind all of them if that is plain, too.
fn shapes(picture: &Frame) -> (Vec<Plain>, Option<Color>) {
    let (fw, fh) = (f64::from(picture.width()), f64::from(picture.height()));
    let by = (SHAPE_SIDE / fw.max(fh)).min(1.0);
    let side = |v: f64| ((v * by).round() as u32).max(1);
    let Ok(small) = resize(picture, side(fw), side(fh), ResizeFilter::Area) else {
        return (Vec::new(), None);
    };
    let (w, h) = (small.width() as usize, small.height() as usize);
    let pixels = small.data().as_chunks::<4>().0;
    let near = |a: &[u8; 4], b: &[u8; 4]| {
        (0..4).all(|c| (i32::from(a[c]) - i32::from(b[c])).abs() <= PLAIN)
    };
    let mut owner = vec![0u32; w * h];
    let (mut found, mut ground, mut number) = (Vec::new(), None, 0u32);
    for start in 0..w * h {
        if owner[start] != 0 {
            continue;
        }
        number += 1;
        owner[start] = number;
        let (mut open, seed) = (vec![start], pixels[start]);
        let mut cells = Vec::new();
        while let Some(at) = open.pop() {
            cells.push(at);
            let (x, y) = (at % w, at / w);
            let next = [
                (x > 0).then(|| at - 1),
                (x + 1 < w).then_some(at + 1),
                (y > 0).then(|| at - w),
                (y + 1 < h).then_some(at + w),
            ];
            for next in next.into_iter().flatten() {
                if owner[next] == 0 && near(&pixels[next], &seed) {
                    owner[next] = number;
                    open.push(next);
                }
            }
        }
        if (cells.len() as f64) < LEAST * (w * h) as f64 || seed[3] < 250 {
            continue;
        }
        let mut sum = [0f64; 3];
        for at in &cells {
            (0..3).for_each(|c| sum[c] += f64::from(pixels[*at][c]));
        }
        let color = sum.map(|v| (v / cells.len() as f64) as f32);
        let across = cells.iter().map(|at| at % w);
        let down = cells.iter().map(|at| at / w);
        let (left, right) = (
            across.clone().min().unwrap_or(0),
            across.max().unwrap_or(0) + 1,
        );
        let (top, bottom) = (down.clone().min().unwrap_or(0), down.max().unwrap_or(0) + 1);
        if left == 0 && top == 0 && right == w && bottom == h {
            if cells.len() * 3 > w * h {
                ground = Some(color);
            }
            continue;
        }
        if let Some(own) = plain(&cells, w, [left, top, right, bottom]) {
            let (sx, sy) = (fw / w as f64, fh / h as f64);
            let [x, y, wide, high] = own.part;
            found.push(Plain {
                part: [x * sx, y * sy, wide * sx, high * sy],
                corner: own.corner * sx,
                color,
                ..own
            });
        }
    }
    found.sort_by(|a, b| (b.part[2] * b.part[3]).total_cmp(&(a.part[2] * a.part[3])));
    found.truncate(MOST_SHAPES);
    (found, ground)
}

/// Whether these cells are a rectangle, one with round corners, or an ellipse.
fn plain(cells: &[usize], w: usize, [left, top, right, bottom]: [usize; 4]) -> Option<Plain> {
    let (bw, bh) = (right - left, bottom - top);
    if bw < 6 || bh < 6 {
        return None;
    }
    // Holes are what lies on it.
    let mut inside = vec![false; bw * bh];
    for at in cells {
        inside[(at / w - top) * bw + at % w - left] = true;
    }
    let mut outside = vec![false; bw * bh];
    let edge = (0..bw * bh).filter(|at| {
        let (x, y) = (at % bw, at / bw);
        x == 0 || y == 0 || x + 1 == bw || y + 1 == bh
    });
    let mut open: Vec<usize> = edge.filter(|at| !inside[*at]).collect();
    open.iter().for_each(|at| outside[*at] = true);
    while let Some(at) = open.pop() {
        let (x, y) = (at % bw, at / bw);
        let next = [
            (x > 0).then(|| at - 1),
            (x + 1 < bw).then_some(at + 1),
            (y > 0).then(|| at - bw),
            (y + 1 < bh).then_some(at + bw),
        ];
        for next in next.into_iter().flatten() {
            if !inside[next] && !outside[next] {
                outside[next] = true;
                open.push(next);
            }
        }
    }
    let (wide, high) = (bw as f64, bh as f64);
    let all = wide * high;
    let missing = outside.iter().filter(|out| **out).count() as f64;
    let corner = (missing / (4.0 - std::f64::consts::PI)).sqrt();
    let short = wide.min(high);
    let ellipse = (missing / all - (1.0 - std::f64::consts::FRAC_PI_4)).abs() < 0.02;
    // A circle is also a square with the roundest corners.
    let round = ellipse;
    let corner = if round || corner < 1.5 {
        0.0
    } else {
        corner.min(short / 2.0)
    };
    let on = |x: usize, y: usize| {
        let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
        if round {
            return ((x / wide - 0.5) * 2.0).powi(2) + ((y / high - 0.5) * 2.0).powi(2) <= 1.0;
        }
        let dx = (corner - x).max(x - (wide - corner)).max(0.0);
        let dy = (corner - y).max(y - (high - corner)).max(0.0);
        dx.hypot(dy) <= corner.max(0.01)
    };
    let same = (0..bw * bh)
        .filter(|at| on(at % bw, at / bw) != outside[*at])
        .count();
    // Along its edge a pixel may go either way.
    let spare = (wide + high) / all;
    (same as f64 / all >= FITS - spare).then_some(Plain {
        round,
        corner,
        part: [left as f64, top as f64, wide, high],
        color: [0.0; 3],
    })
}

/// Marks a turned or upright box of the picture as gone where `ink` says so.
fn mark(gone: &mut [u8], [w, h]: [usize; 2], inside: &Inside) {
    let [bw, bh] = inside.size;
    let corners = [
        (0.0, 0.0),
        (bw as f64, 0.0),
        (0.0, bh as f64),
        (bw as f64, bh as f64),
    ];
    let corners = corners.map(|(l, t)| inside.place(l, t));
    let span = |i: usize, most: usize| {
        let low = corners.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min);
        let high = corners.iter().map(|p| p[i]).fold(0.0, f64::max);
        (low.max(0.0) as usize)..(high.ceil().max(0.0) as usize).min(most)
    };
    for y in span(1, h) {
        for x in span(0, w) {
            let at = [
                x as f64 + 0.5 - inside.from[0],
                y as f64 + 0.5 - inside.from[1],
            ];
            let on = |way: [f64; 2]| at[0] * way[0] + at[1] * way[1];
            let (l, t) = (on(inside.along), on(inside.down));
            if l < 0.0 || t < 0.0 || l >= bw as f64 || t >= bh as f64 {
                continue;
            }
            if inside.ink[t as usize * bw + l as usize] > 0.1 {
                gone[y * w + x] = 255;
            }
        }
    }
}

fn mark_shape(gone: &mut [u8], [w, h]: [usize; 2], shape: &Plain) {
    let [x, y, wide, high] = shape.part;
    let to = |v: f64, most: usize| (v.max(0.0) as usize).min(most);
    for row in to(y - 1.0, h)..to((y + high + 1.0).ceil(), h) {
        gone[row * w + to(x - 1.0, w)..row * w + to((x + wide + 1.0).ceil(), w)].fill(255);
    }
}

/// How much of a picture is not of this colour.
fn other(picture: &Frame, color: Color) -> f64 {
    let pixels = picture.data().as_chunks::<4>().0;
    let odd = pixels.iter().filter(|px| {
        let own = [px[0], px[1], px[2]].map(f32::from);
        far(own, color) > 3.0 * PLAIN as f32
    });
    odd.count() as f64 / pixels.len().max(1) as f64
}

impl SmartContext {
    pub(crate) fn flat(&self, wanted: &FlatRequest) -> Result<SmartPlan> {
        let clip = self.project.clip(wanted.clip).cloned();
        let clip = clip.ok_or_else(|| AppError::missing("the clip does not exist"))?;
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return Err(AppError::invalid("that clip is no graphic"));
        };
        let node = graphic.node(wanted.node);
        let node = node.ok_or_else(|| AppError::missing("the layer does not exist"))?;
        let (NodeKind::Image { asset, fit, .. }, Some(w), Some(h)) =
            (&node.kind, node.width, node.height)
        else {
            return Err(AppError::invalid("that layer is no picture"));
        };
        let photo = node.photo.as_deref().cloned().unwrap_or_default();
        let upright = node.rotation == 0.0 && node.scale_x == 1.0 && node.scale_y == 1.0;
        let upright = upright
            && photo.turns == 0
            && photo.straighten == 0.0
            && !photo.flip_h
            && !photo.flip_v;
        if node.locked || !upright {
            let reason =
                "a picture that is locked or turned is not taken apart; put it upright first";
            return Err(AppError::state(reason));
        }
        let picture = self.first_frame(*asset)?;
        (self.progress)(1, 5);
        let read = || -> Result<Vec<FlatLine>> {
            let reader = self.reader.as_deref();
            let reader = reader
                .ok_or_else(|| AppError::state("the model that reads text is not installed"))?;
            let lines = reader.read(&picture, &|| self.cancel.is_cancelled())?;
            self.check_cancelled()?;
            let lines = lines.into_iter().map(|line| FlatLine {
                text: line.text,
                sure: line.sure,
                corners: line.corners,
            });
            Ok(lines.collect())
        };
        let lines = match &wanted.lines {
            Some(lines) => lines.clone(),
            None => read()?,
        };
        (self.progress)(2, 5);
        if wanted.look {
            return Ok(SmartPlan {
                ops: Vec::new(),
                analysed: None,
                measured: None,
                data: json!({
                    "lines": lines,
                    "file": self.media_path(*asset)?,
                    "size": [picture.width(), picture.height()],
                }),
            });
        }

        let size = [picture.width() as usize, picture.height() as usize];
        let mut gone = vec![0u8; size[0] * size[1]];
        let (mut texts, mut left_out) = (Vec::new(), Vec::new());
        for line in lines {
            self.check_cancelled()?;
            let sure = wanted.lines.is_some() || line.sure >= SURE;
            let words = line.text.trim();
            let inside = Inside::of(&picture, &line.corners).filter(|_| sure && !words.is_empty());
            let made = inside.and_then(|inside| Some((text(&inside, words)?, inside)));
            match made {
                Some((text, inside)) => {
                    mark(&mut gone, size, &inside);
                    texts.push(text);
                }
                None => left_out.push(line.text),
            }
        }
        straightened(&mut texts);
        (self.progress)(3, 5);
        let filled = |picture: &Frame, gone: Vec<u8>| -> Result<Frame> {
            let alpha = Alpha::new(picture.width(), picture.height(), gone).map_err(failed)?;
            photo::behind_closely(picture, &alpha)
        };
        let mut ground = match texts.is_empty() {
            true => picture,
            false => filled(&picture, gone)?,
        };
        let (mut plain, mut color) = match wanted.shapes {
            true => shapes(&ground),
            false => (Vec::new(), None),
        };
        if !plain.is_empty() {
            let mut gone = vec![0u8; size[0] * size[1]];
            plain
                .iter()
                .for_each(|shape| mark_shape(&mut gone, size, shape));
            ground = filled(&ground, gone)?;
        }
        // Only when nothing else is left in it.
        color = color.filter(|color| other(&ground, *color) < 0.001);
        if texts.is_empty() && plain.is_empty() && color.is_none() {
            return Err(AppError::state(
                "no text and no plain shapes were found in it",
            ));
        }
        self.check_cancelled()?;
        (self.progress)(4, 5);

        let file = [size[0] as f64, size[1] as f64];
        let place = photo.lie(file, [w, h], *fit).place;
        let by = place.a;
        let on = |x: f64, y: f64| {
            let [x, y] = place.apply([x, y]);
            [node.x + x, node.y + y]
        };
        let new = |name: String, own: Node| Node {
            name,
            pin: node.pin,
            by_agent: wanted.by_agent,
            ..own
        };
        let mut nodes = Vec::new();
        plain.drain(..).enumerate().for_each(|(index, shape)| {
            let [x, y, wide, high] = shape.part;
            let [left, top] = on(x, y);
            let (kind, name) = match shape.round {
                true => (NodeKind::Ellipse {}, "Ellipse"),
                false => (
                    NodeKind::Rectangle {
                        corner_radius: (shape.corner * by * 10.0).round() / 10.0,
                    },
                    "Rectangle",
                ),
            };
            let own = Node {
                fill: Some(Paint::solid(rgba(shape.color))),
                ..Node::new(kind)
            };
            let own = own.at(left, top, wide * by, high * by);
            nodes.push(new(format!("{name} {}", index + 1), own));
        });
        for own in &mut texts {
            let [x, y] = on(own.middle[0], own.middle[1]);
            let [wide, high] = own.size.map(|v| v * by);
            own.content.size *= by;
            own.content.letter_spacing *= by;
            let short: String = own.content.text.chars().take(40).collect();
            let node = Node {
                x: x - wide / 2.0,
                y: y - high / 2.0,
                rotation: own.turned,
                ..Node::new(NodeKind::Text {
                    content: Box::new(own.content.clone()),
                    fit: Default::default(),
                    vertical: Default::default(),
                })
            };
            nodes.push(new(short, node));
        }

        let mut ops = Vec::new();
        match color {
            Some(color) => {
                let own = Node {
                    fill: Some(Paint::solid(rgba(color))),
                    ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 })
                };
                let [left, top] = on(0.0, 0.0);
                let own = own.at(left, top, file[0] * by, file[1] * place.d);
                nodes.insert(0, new("Background".to_owned(), own));
                ops.push(Operation::UpdateNode {
                    clip: clip.id,
                    node: node.id,
                    changes: [("hidden".to_owned(), true.into())].into_iter().collect(),
                });
            }
            None => {
                let import = Operation::ImportAsset {
                    kind: AssetKind::Image,
                    path: self.picture_file(*asset, "without", &ground)?,
                    made: None,
                };
                let mut trial = Project::clone(&self.project);
                let made = reframe_core::apply(&mut trial, import.clone())?;
                let made = made.created.first().copied();
                let made = made.ok_or_else(|| AppError::state("the picture could not be added"))?;
                ops.push(import);
                ops.push(Operation::UpdateNode {
                    clip: clip.id,
                    node: node.id,
                    changes: json!({ "kind": { "asset": made } })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                });
            }
        }
        let (parent, index) = super::lift::home_of(graphic, node.id)?;
        let count = nodes.len();
        for (offset, own) in nodes.into_iter().enumerate() {
            ops.push(Operation::AddNode {
                clip: clip.id,
                parent,
                index: Some(index + 1 + offset),
                node: Box::new(own),
            });
        }
        (self.progress)(5, 5);
        Ok(SmartPlan {
            ops,
            analysed: Some(clip.clone()),
            measured: None,
            data: json!({ "layers": count, "texts": texts.len(), "still_in_the_picture": left_out }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_run_as_most_of_them_do() {
        let ways = |ways: &[f64]| {
            let one = |turned: &f64| Text {
                content: TextContent::new("x"),
                middle: [0.0; 2],
                size: [1.0; 2],
                turned: *turned,
            };
            let mut texts: Vec<Text> = ways.iter().map(one).collect();
            straightened(&mut texts);
            texts.iter().map(|text| text.turned).collect::<Vec<_>>()
        };
        assert_eq!(ways(&[0.0, 1.8, -0.7, 0.0]), [0.0; 4]);
        assert_eq!(ways(&[12.0, 11.5, 13.0, 0.4]), [12.0, 12.0, 12.0, 0.4]);
        assert_eq!(ways(&[-2.0]), [0.0]);
        assert_eq!(ways(&[-45.0]), [-45.0]);
    }

    #[test]
    fn shapes_are_told_from_what_is_none() {
        let mut picture = Frame::filled(400, 300, [240, 240, 240, 255]).unwrap();
        let on = |x: f64, y: f64| -> Option<[u8; 4]> {
            if ((x - 80.0) / 50.0).powi(2) + ((y - 80.0) / 40.0).powi(2) <= 1.0 {
                return Some([200, 30, 30, 255]);
            }
            if (200.0..360.0).contains(&x) && (40.0..100.0).contains(&y) {
                return Some([30, 90, 200, 255]);
            }
            // A triangle.
            let inside = (150.0..280.0).contains(&y) && (x - 200.0).abs() < (y - 150.0) * 0.6;
            inside.then_some([20, 140, 60, 255])
        };
        for (x, y) in (0..300).flat_map(|y| (0..400).map(move |x| (x, y))) {
            if let Some(color) = on(f64::from(x) + 0.5, f64::from(y) + 0.5) {
                picture.set_pixel(x, y, color);
            }
        }
        let (found, ground) = shapes(&picture);
        assert_eq!(ground.map(rgba), Some(Rgba::new(240, 240, 240, 255)));
        assert_eq!(
            found.iter().map(|own| own.round).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(found[0].part, [200.0, 40.0, 160.0, 60.0]);
        assert_eq!(
            (found[0].corner, rgba(found[1].color)),
            (0.0, Rgba::new(200, 30, 30, 255))
        );
    }
}
