//! Finds faces and says how open their eyes are, with MediaPipe's Face Landmarker on tract. It is for
//! choosing between pictures of one video, and tells nobody who somebody is.
//!
//! How well it works was measured on pictures nobody had tuned it on: `docs/wiki/model-research.md`.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use reframe_frame::Frame;
use tract_tflite::prelude::*;

use crate::error::{NeuralError, Result};

/// From this on eyes count as open.
pub const OPEN: f32 = 0.16;
/// A larger picture is made smaller first: everything was measured on pictures of about this size.
const LONGEST: u32 = 854;
/// The largest faces of a picture that are looked at.
const MOST: usize = 5;
/// The largest of the two networks has 2.6 MB.
const MAX_NETWORK: u64 = 16 << 20;

const FINDER_SIDE: usize = 128;
const READER_SIDE: usize = 256;
/// What the finder says about one place: the box, then six points of the face.
const VALUES: usize = 16;
const SURE: f32 = 0.5;
/// Boxes that share more than this are one face.
const SAME: f32 = 0.3;
/// How much more than the face the reader wants to see.
const AROUND: f32 = 1.5;
const POINTS: usize = 478;
/// The corners of each eye, and two pairs of points on its upper and lower lid.
const EYES: [[usize; 6]; 2] = [
    [33, 133, 160, 144, 158, 153],
    [362, 263, 385, 380, 387, 373],
];

/// A place in pixels of the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// How sure the finder is, from 0.5 to 1.
    pub sure: f32,
    /// How far the lids are apart against the width of the eye, the mean of both: about 0.3 for open
    /// eyes and under 0.1 for closed ones ([`OPEN`]). `None` when the eyes could not be read.
    pub open: Option<f32>,
}

/// A box with the two eyes, in parts of the square around the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Found {
    /// Left, top, right, bottom.
    edges: [f32; 4],
    /// The right eye of the person, then the left one.
    eyes: [[f32; 2]; 2],
    sure: f32,
}

impl Found {
    fn area(&self) -> f32 {
        let [left, top, right, bottom] = self.edges;
        (right - left).max(0.0) * (bottom - top).max(0.0)
    }

    fn shares(&self, other: &Found) -> f32 {
        let (a, b) = (self.edges, other.edges);
        let across = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
        let common = across * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
        let all = self.area() + other.area() - common;
        if all > 0.0 { common / all } else { 0.0 }
    }
}

/// A turned square of a picture.
#[derive(Debug, Clone, Copy)]
struct Square {
    centre: [f32; 2],
    side: f32,
    /// Radians, clockwise on the screen.
    turn: f32,
}

/// Colours of a square as `side` x `side` values of red, green and blue from 0 to 1. Outside of the
/// picture it is black, or goes on as at the edge.
fn cut(frame: &Frame, square: Square, side: usize, goes_on: bool) -> Vec<f32> {
    let (sin, cos) = square.turn.sin_cos();
    let step = square.side / side as f32;
    let (width, height) = (frame.width() as i64, frame.height() as i64);
    let pixel = |x: i64, y: i64| {
        let inside = (0..width).contains(&x) && (0..height).contains(&y);
        let (x, y) = if goes_on {
            (x.clamp(0, width - 1), y.clamp(0, height - 1))
        } else {
            (x, y)
        };
        let there = (inside || goes_on).then(|| frame.pixel(x as u32, y as u32));
        there.flatten().unwrap_or_default()
    };
    let mut out = Vec::with_capacity(side * side * 3);
    for row in 0..side {
        for column in 0..side {
            let right = column as f32 * step - square.side / 2.0;
            let down = row as f32 * step - square.side / 2.0;
            let x = square.centre[0] + right * cos - down * sin;
            let y = square.centre[1] + right * sin + down * cos;
            let (left, top) = (x.floor(), y.floor());
            let (part_x, part_y) = (x - left, y - top);
            let (left, top) = (left as i64, top as i64);
            let corners = [
                (pixel(left, top), (1.0 - part_x) * (1.0 - part_y)),
                (pixel(left + 1, top), part_x * (1.0 - part_y)),
                (pixel(left, top + 1), (1.0 - part_x) * part_y),
                (pixel(left + 1, top + 1), part_x * part_y),
            ];
            for channel in 0..3 {
                let sum: f32 = corners
                    .iter()
                    .map(|(colour, part)| f32::from(colour[channel]) * part)
                    .sum();
                out.push(sum / 255.0);
            }
        }
    }
    out
}

/// The middle of each place the finder looks at: two for each of 16 x 16, six for each of 8 x 8.
fn places() -> impl Iterator<Item = [f32; 2]> {
    [(16_usize, 2_usize), (8, 6)]
        .into_iter()
        .flat_map(|(cells, times)| {
            (0..cells * cells * times).map(move |index| {
                let cell = index / times;
                let at = |n: usize| (n as f32 + 0.5) / cells as f32;
                [at(cell % cells), at(cell / cells)]
            })
        })
}

fn likely(raw: f32) -> f32 {
    1.0 / (1.0 + (-raw.clamp(-100.0, 100.0)).exp())
}

/// The boxes in what the finder says, before those of the same face are put together.
fn read_places(values: &[f32], scores: &[f32]) -> Vec<Found> {
    let (rows, _) = values.as_chunks::<VALUES>();
    let mut found = Vec::new();
    for ((place, row), score) in places().zip(rows).zip(scores) {
        let sure = likely(*score);
        if sure.is_nan() || sure < SURE || !row.iter().all(|value| value.is_finite()) {
            continue;
        }
        let at = |n: usize| {
            let part = |axis: usize| row[n + axis] / FINDER_SIDE as f32 + place[axis];
            [part(0), part(1)]
        };
        let ([x, y], half) = (at(0), 0.5 / FINDER_SIDE as f32);
        let (across, down) = (row[2] * half, row[3] * half);
        found.push(Found {
            edges: [x - across, y - down, x + across, y + down],
            eyes: [at(4), at(6)],
            sure,
        });
    }
    found
}

/// One box for each face: the mean of all that lie on the surest one, the largest face first.
fn put_together(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by(|a, b| b.sure.total_cmp(&a.sure));
    let mut faces = Vec::new();
    while let Some(best) = found.first().copied() {
        let (same, rest): (Vec<Found>, Vec<Found>) = found
            .into_iter()
            .partition(|other| *other == best || best.shares(other) > SAME);
        let whole: f32 = same.iter().map(|one| one.sure).sum();
        let mean = |value: &dyn Fn(&Found) -> f32| {
            same.iter().map(|one| value(one) * one.sure).sum::<f32>() / whole
        };
        faces.push(Found {
            edges: std::array::from_fn(|n| mean(&|one| one.edges[n])),
            eyes: std::array::from_fn(|eye| std::array::from_fn(|n| mean(&|one| one.eyes[eye][n]))),
            sure: best.sure,
        });
        found = rest;
    }
    faces.sort_by(|a, b| b.area().total_cmp(&a.area()));
    faces.truncate(MOST);
    faces
}

/// How far the lids of both eyes are apart against the width of the eyes, in the points of a face.
fn lids(points: &[f32]) -> Option<f32> {
    let at = |n: usize| Some([*points.get(n * 3)?, *points.get(n * 3 + 1)?]);
    let far = |a: usize, b: usize| {
        let (a, b) = (at(a)?, at(b)?);
        Some((a[0] - b[0]).hypot(a[1] - b[1]))
    };
    let mut sum = 0.0;
    for [outer, inner, up, down, up_too, down_too] in EYES {
        let width = far(outer, inner)?;
        sum += (far(up, down)? + far(up_too, down_too)?) / (2.0 * width);
    }
    Some(sum / EYES.len() as f32).filter(|open| open.is_finite())
}

/// The picture at a size like the ones everything was measured on, and how much smaller it is.
fn smaller(frame: &Frame) -> Option<(Frame, f32)> {
    let by = frame.width().max(frame.height()) / LONGEST;
    if by < 2 {
        return None;
    }
    let (width, height) = ((frame.width() / by).max(1), (frame.height() / by).max(1));
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    let (by, row) = (by as usize, frame.row_len());
    for y in 0..height as usize {
        for x in 0..width as usize {
            let mut sum = [0_u32; 4];
            for line in y * by..(y + 1) * by {
                let start = line * row + x * by * 4;
                let pixels = frame.data().get(start..start + by * 4).unwrap_or_default();
                for pixel in pixels.as_chunks::<4>().0 {
                    (0..4).for_each(|n| sum[n] += u32::from(pixel[n]));
                }
            }
            data.extend(sum.map(|value| (value / (by * by) as u32) as u8));
        }
    }
    let frame = Frame::from_rgba(width, height, data).ok()?;
    Some((frame, by as f32))
}

fn plan(bundle: &mut zip::ZipArchive<File>, name: &str) -> Result<Arc<TypedSimplePlan>> {
    let entry = bundle.by_name(name).map_err(NeuralError::runtime)?;
    let mut network = Vec::new();
    let read = entry.take(MAX_NETWORK).read_to_end(&mut network);
    read.map_err(|error| NeuralError::io(name, error))?;
    tract_tflite::tflite()
        .model_for_read(&mut network.as_slice())
        .and_then(|model| model.into_optimized())
        .and_then(|model| model.into_runnable())
        .map_err(NeuralError::runtime)
}

/// Runs a network on a square picture, and gives its outputs as plain lists.
fn run(plan: &Arc<TypedSimplePlan>, side: usize, input: &[f32]) -> Result<Vec<Vec<f32>>> {
    let input = Tensor::from_shape(&[1, side, side, 3], input).map_err(NeuralError::runtime)?;
    let out = plan.run(tvec!(input.into()));
    let out = out.map_err(NeuralError::runtime)?;
    let list = |value: &TValue| {
        let view = value.to_plain_array_view::<f32>();
        view.map(|view| view.iter().copied().collect())
            .map_err(NeuralError::runtime)
    };
    out.iter().map(list).collect()
}

/// MediaPipe's Face Landmarker (`face_landmarker.task`).
pub struct Faces {
    finder: Arc<TypedSimplePlan>,
    reader: Arc<TypedSimplePlan>,
}

impl std::fmt::Debug for Faces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Faces").finish_non_exhaustive()
    }
}

impl Faces {
    pub fn load(path: impl AsRef<Path>) -> Result<Faces> {
        let path = path.as_ref();
        let file = File::open(path);
        let file = file.map_err(|error| NeuralError::io(path.display().to_string(), error))?;
        let mut bundle = zip::ZipArchive::new(file).map_err(NeuralError::runtime)?;
        Ok(Faces {
            finder: plan(&mut bundle, "face_detector.tflite")?,
            reader: plan(&mut bundle, "face_landmarks_detector.tflite")?,
        })
    }

    /// The faces in a picture, the largest first and five at most. Faces that are narrower than about
    /// a tenth of the picture are often not found.
    pub fn find(&self, frame: &Frame) -> Result<Vec<Face>> {
        let small = smaller(frame);
        let (frame, by) = small
            .as_ref()
            .map_or((frame, 1.0), |(small, by)| (small, *by));
        let (width, height) = (frame.width() as f32, frame.height() as f32);
        let whole = Square {
            centre: [width / 2.0, height / 2.0],
            side: width.max(height),
            turn: 0.0,
        };
        let mut input = cut(frame, whole, FINDER_SIDE, false);
        input.iter_mut().for_each(|v| *v = *v * 2.0 - 1.0);
        let out = run(&self.finder, FINDER_SIDE, &input)?;
        let [values, scores] = &out[..] else {
            return Err(NeuralError::ModelOutput("not a face finder".into()));
        };
        let place = |[x, y]: [f32; 2]| {
            let from = |centre: f32| centre - whole.side / 2.0;
            [
                x * whole.side + from(whole.centre[0]),
                y * whole.side + from(whole.centre[1]),
            ]
        };
        let faces = put_together(read_places(values, scores));
        faces
            .into_iter()
            .map(|found| {
                let [left, top, right, bottom] = found.edges;
                let ([x, y], [right, bottom]) = (place([left, top]), place([right, bottom]));
                let [one, other] = found.eyes.map(place);
                let square = Square {
                    centre: [f32::midpoint(x, right), f32::midpoint(y, bottom)],
                    side: (right - x).max(bottom - y) * AROUND,
                    turn: (other[1] - one[1]).atan2(other[0] - one[0]),
                };
                Ok(Face {
                    x: x * by,
                    y: y * by,
                    width: (right - x) * by,
                    height: (bottom - y) * by,
                    sure: found.sure,
                    open: self.open(frame, square)?,
                })
            })
            .collect()
    }

    fn open(&self, frame: &Frame, square: Square) -> Result<Option<f32>> {
        let input = cut(frame, square, READER_SIDE, true);
        let out = run(&self.reader, READER_SIDE, &input)?;
        // Then there is a third one, which no part of the original reads.
        let [points, is_face, ..] = &out[..] else {
            return Err(NeuralError::ModelOutput("not a face reader".into()));
        };
        if points.len() != POINTS * 3 {
            return Err(NeuralError::ModelOutput("not the points of a face".into()));
        }
        let is_face = is_face.first().is_some_and(|raw| likely(*raw) >= SURE);
        Ok(if is_face { lids(points) } else { None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(left: f32, side: f32, sure: f32) -> Found {
        Found {
            edges: [left, 0.0, left + side, side],
            eyes: [[left, 0.1], [left + side, 0.1]],
            sure,
        }
    }

    #[test]
    fn a_place_is_read_back_to_parts_of_the_square() {
        assert_eq!(places().count(), 896);
        let (mut values, mut scores) = (vec![0.0; 896 * VALUES], vec![-9.0; 896]);
        // The first of the six at column 3 of row 2 of the coarse grid.
        let index = 512 + (2 * 8 + 3) * 6;
        scores[index] = 2.0;
        let row = [12.8, -12.8, 25.6, 12.8, -6.4, 0.0, 6.4, 0.0];
        values[index * VALUES..index * VALUES + 8].copy_from_slice(&row);
        // Sure, and not a number.
        (scores[7], values[7 * VALUES]) = (5.0, f32::NAN);
        scores[8] = f32::NAN;
        let read = read_places(&values, &scores);
        let [face] = read[..] else { panic!("{read:?}") };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} {b}");
        let (x, y) = (3.5 / 8.0, 2.5 / 8.0);
        near(face.edges[0], x + 0.1 - 0.1);
        near(face.edges[2], x + 0.1 + 0.1);
        near(face.edges[1], y - 0.1 - 0.05);
        near(face.eyes[0][0], x - 0.05);
        near(face.eyes[1][0], x + 0.05);
        near(face.sure, 0.880_797);
    }

    #[test]
    fn one_face_is_told_once_and_the_largest_comes_first() {
        let faces = put_together(vec![
            found(0.0, 0.2, 0.9),
            found(0.01, 0.2, 0.6),
            found(0.5, 0.4, 0.7),
        ]);
        let [large, small] = faces[..] else {
            panic!("{faces:?}")
        };
        assert!((large.edges[0] - 0.5).abs() < 1e-6, "{large:?}");
        assert_eq!(large.sure, 0.7);
        // The mean, by how sure each is.
        assert!((small.edges[0] - 0.004).abs() < 1e-6, "{small:?}");
        assert_eq!(small.sure, 0.9);
        let many = (0..9).map(|n| found(n as f32, 0.5, 0.8)).collect();
        assert_eq!(put_together(many).len(), MOST);
    }

    #[test]
    fn a_turned_square_is_cut_out_upright() {
        // Red on the left half and blue on the right one.
        let mut frame = Frame::filled(100, 60, [255, 0, 0, 255]).unwrap();
        for (x, y) in (0..60).flat_map(|y| (50..100).map(move |x| (x, y))) {
            frame.set_pixel(x, y, [0, 0, 255, 255]);
        }
        let square = |turn: f32| Square {
            centre: [50.0, 30.0],
            side: 40.0,
            turn,
        };
        let at = |out: &[f32], x: usize, y: usize| [out[(y * 8 + x) * 3], out[(y * 8 + x) * 3 + 2]];
        let straight = cut(&frame, square(0.0), 8, true);
        assert_eq!(
            [at(&straight, 1, 6), at(&straight, 6, 1)],
            [[1.0, 0.0], [0.0, 1.0]]
        );
        // A quarter to the right: what was on the left is below.
        let turned = cut(&frame, square(std::f32::consts::FRAC_PI_2), 8, true);
        assert_eq!(
            [at(&turned, 1, 1), at(&turned, 1, 6)],
            [[0.0, 1.0], [1.0, 0.0]]
        );

        let beside = Square {
            centre: [0.0, 30.0],
            ..square(0.0)
        };
        assert_eq!(at(&cut(&frame, beside, 8, false), 1, 4), [0.0, 0.0]);
        assert_eq!(at(&cut(&frame, beside, 8, true), 1, 4), [1.0, 0.0]);
    }

    #[test]
    fn lids_are_measured_against_the_width_of_the_eye() {
        let mut points = vec![0.0; POINTS * 3];
        for ([outer, inner, up, down, up_too, down_too], gap) in EYES.into_iter().zip([4.0, 2.0]) {
            points[inner * 3] = 10.0;
            assert_eq!(points[outer * 3], 0.0);
            for (point, y) in [(up, 0.0), (down, gap), (up_too, 0.0), (down_too, gap)] {
                points[point * 3 + 1] = y;
            }
        }
        assert!((lids(&points).unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(lids(&vec![0.0; POINTS * 3]), None, "all in one place");
        assert_eq!(lids(&points[..300]), None);
    }

    #[test]
    fn large_pictures_are_made_smaller_by_the_mean() {
        assert!(smaller(&Frame::new(1280, 720).unwrap()).is_none());
        let mut frame = Frame::filled(1920, 1081, [10, 20, 30, 255]).unwrap();
        frame.set_pixel(2, 2, [50, 20, 30, 255]);
        let (small, by) = smaller(&frame).unwrap();
        assert_eq!((small.width(), small.height(), by), (960, 540, 2.0));
        assert_eq!(small.pixel(1, 1), Some([20, 20, 30, 255]));
        assert_eq!(small.pixel(959, 539), Some([10, 20, 30, 255]));
    }

    #[test]
    fn a_file_that_is_no_bundle_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("face_landmarker.task");
        assert!(matches!(Faces::load(&path), Err(NeuralError::Io { .. })));
        std::fs::write(&path, b"PK\x03\x04 and nothing").unwrap();
        assert!(matches!(Faces::load(&path), Err(NeuralError::Runtime(_))));
    }
}
