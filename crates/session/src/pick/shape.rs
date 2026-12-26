//! From the answer of the network, which is coarse, to the outline of a thing in the picture.

use std::collections::HashMap;

use reframe_core::graphic::brush::{Stroke, Track};
use reframe_frame::Frame;
use reframe_neural::choose::ANSWER_SIDE;

/// How far from the edge the network found the real one is looked for, in pixels of the small picture.
const AROUND: usize = 16;
/// Cells less sure than this take part in that.
const UNSURE: f32 = 4.0;
/// Colours nearer to one another than this do not say what is the thing.
const ALIKE: f32 = 20.0;
/// Specks smaller than this share of the picture are left out.
const SPECK: f64 = 0.0002;
/// How far an outline may be from the real edge, in pixels of the small picture.
const STRAY: f64 = 0.35;
const MOST_CORNERS: usize = 1_500;
const MOST_PIECES: usize = 200;

/// A chosen thing: its outlines in fractions of the picture, the largest first. Those of holes erase.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub outlines: Vec<Stroke>,
    /// Left, top, right and bottom.
    pub bounds: [f64; 4],
}

/// The mean of `values` in a square of `reach` around each pixel.
fn mean(values: &[f32], w: usize, reach: usize) -> Vec<f32> {
    let h = values.len() / w;
    let line = |from: &dyn Fn(usize) -> f32, length: usize, to: &mut dyn FnMut(usize, f32)| {
        let mut sum: f32 = (0..reach.min(length)).map(from).sum();
        for i in 0..length {
            if i + reach < length {
                sum += from(i + reach);
            }
            if i > reach {
                sum -= from(i - reach - 1);
            }
            let count = (i + reach + 1).min(length) - i.saturating_sub(reach);
            to(i, sum / count as f32);
        }
    };
    let mut wide = vec![0.0; values.len()];
    for y in 0..h {
        line(&|x| values[y * w + x], w, &mut |x, v| wide[y * w + x] = v);
    }
    let mut both = vec![0.0; values.len()];
    for x in 0..w {
        line(&|y| wide[y * w + x], h, &mut |y, v| both[y * w + x] = v);
    }
    both
}

/// How much of each pixel of `picture` is the thing. Near the edge its colour decides, between that of the
/// thing and that of what is around it.
pub fn coverage(cells: &[f32], picture: &Frame) -> Vec<f32> {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let side = ANSWER_SIDE;
    let place = |at: usize, most: usize| {
        let at = (at as f32 + 0.5) * side as f32 / most as f32 - 0.5;
        let at = at.clamp(0.0, (side - 1) as f32);
        (at as usize, (at as usize + 1).min(side - 1), at.fract())
    };
    let across: Vec<_> = (0..w).map(|x| place(x, w)).collect();
    let mut sure = Vec::with_capacity(w * h);
    for y in 0..h {
        let (y0, y1, fy) = place(y, h);
        for (x0, x1, fx) in &across {
            let row = |y: usize| cells[y * side + x0] * (1.0 - fx) + cells[y * side + x1] * fx;
            sure.push(row(y0) * (1.0 - fy) + row(y1) * fy);
        }
    }
    let pixels = picture.data().as_chunks::<4>().0;
    let near = |on: bool| {
        let is =
            |value: f32| f32::from(u8::from(if on { value > UNSURE } else { value < -UNSURE }));
        let weight: Vec<f32> = sure.iter().map(|value| is(*value)).collect();
        let colors = [0, 1, 2].map(|c| {
            let values = pixels.iter().zip(&weight);
            let values: Vec<f32> = values.map(|(px, own)| f32::from(px[c]) * own).collect();
            mean(&values, w, AROUND)
        });
        (mean(&weight, w, AROUND), colors)
    };
    let ((of_thing, thing), (of_ground, ground)) = (near(true), near(false));
    let soft = |value: f32| 1.0 / (1.0 + (-value).exp());
    let mut out: Vec<f32> = sure.iter().map(|value| soft(*value)).collect();
    for (at, value) in out.iter_mut().enumerate() {
        if sure[at].abs() > UNSURE || of_thing[at] < 0.01 || of_ground[at] < 0.01 {
            continue;
        }
        let color = |c: usize| {
            let (on, off) = (thing[c][at] / of_thing[at], ground[c][at] / of_ground[at]);
            (f32::from(pixels[at][c]) - off, on - off)
        };
        let parts = [0, 1, 2].map(color);
        let long: f32 = parts.iter().map(|(_, along)| along * along).sum();
        let on: f32 = parts.iter().map(|(own, along)| own * along).sum();
        let by_color = (on / long.max(1.0)).clamp(0.0, 1.0);
        // The network still has a say, more where the colours say little and further from its edge.
        let trust = long / (long + ALIKE * ALIKE) * (1.0 - (sure[at] / UNSURE).powi(2));
        *value += (by_color - *value) * trust;
    }
    out
}

/// The lines along which `cover` is a half, each closed: with the thing on their left.
fn lines(cover: &[f32], w: usize) -> Vec<Vec<[f64; 2]>> {
    let h = cover.len() / w;
    // One more cell of nothing on each side closes everything.
    let at = |x: usize, y: usize| match (1..=w).contains(&x) && (1..=h).contains(&y) {
        true => cover[(y - 1) * w + x - 1],
        false => 0.0,
    };
    let wide = w + 2;
    let key = |x: usize, y: usize, down: bool| (y * wide + x) * 2 + usize::from(down);
    let mut next = HashMap::new();
    for y in 0..=h {
        for x in 0..=w {
            let corners = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            let case = corners.iter().enumerate();
            let case: usize = case.map(|(i, v)| usize::from(*v >= 0.5) << i).sum();
            let (top, right) = (key(x, y, false), key(x + 1, y, true));
            let (bottom, left) = (key(x, y + 1, false), key(x, y, true));
            let middle = corners.iter().sum::<f32>() >= 2.0;
            let mut go = |from: usize, to: usize| {
                next.insert(from, to);
            };
            match (case, middle) {
                (1, _) => go(left, top),
                (2, _) => go(top, right),
                (3, _) => go(left, right),
                (4, _) => go(right, bottom),
                (5, true) => {
                    go(left, bottom);
                    go(right, top);
                }
                (5, false) => {
                    go(left, top);
                    go(right, bottom);
                }
                (6, _) => go(top, bottom),
                (7, _) => go(left, bottom),
                (8, _) => go(bottom, left),
                (9, _) => go(bottom, top),
                (10, true) => {
                    go(top, left);
                    go(bottom, right);
                }
                (10, false) => {
                    go(top, right);
                    go(bottom, left);
                }
                (11, _) => go(bottom, right),
                (12, _) => go(right, left),
                (13, _) => go(right, top),
                (14, _) => go(top, left),
                _ => {}
            }
        }
    }
    let crossing = |key: usize| {
        let (x, y, down) = (key / 2 % wide, key / 2 / wide, key % 2 == 1);
        let (a, b) = match down {
            true => (at(x, y), at(x, y + 1)),
            false => (at(x, y), at(x + 1, y)),
        };
        let along = f64::from((0.5 - a) / (b - a)).clamp(0.0, 1.0);
        // The first cell of the picture is the second here, and its middle is half a pixel in.
        let (x, y) = (x as f64 - 0.5, y as f64 - 0.5);
        match down {
            true => [x, y + along],
            false => [x + along, y],
        }
    };
    let mut found = Vec::new();
    // In the order of the picture, so that the same answer gives the same outlines.
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    for start in starts {
        let mut line = Vec::new();
        let mut now = start;
        while let Some(to) = next.remove(&now) {
            line.push(crossing(now));
            now = to;
        }
        if line.len() > 2 {
            found.push(line);
        }
    }
    found
}

/// Below zero with what it goes around on its left.
fn area(line: &[[f64; 2]]) -> f64 {
    let ends = line.iter().cycle().skip(1);
    let sum: f64 = line
        .iter()
        .zip(ends)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    sum / 2.0
}

/// The outlines of what is covered more than half, or `None` when that is nothing.
pub fn outlined(cover: &[f32], w: usize) -> Option<Shape> {
    let h = cover.len() / w.max(1);
    let (wide, high) = (w as f64, h as f64);
    let mut lines: Vec<(f64, Vec<[f64; 2]>)> = lines(cover, w)
        .into_iter()
        .map(|line| (area(&line), line))
        .filter(|(area, _)| area.abs() >= (wide * high * SPECK).max(4.0))
        .collect();
    lines.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    lines.truncate(MOST_PIECES);
    let mut bounds = [1.0f64, 1.0, 0.0, 0.0];
    let outlines = lines.into_iter().map(|(area, line)| {
        let mut points: Vec<[f64; 3]> = line.iter().map(|[x, y]| [*x, *y, 1.0]).collect();
        points.extend(points.first().copied());
        let whole = Track(points);
        let mut stray = STRAY;
        let mut track = whole.straightened(stray, 0.0);
        while track.0.len() > MOST_CORNERS {
            stray *= 1.5;
            track = whole.straightened(stray, 0.0);
        }
        for [x, y, press] in &mut track.0 {
            (*x, *y, *press) = (
                (*x / wide).clamp(0.0, 1.0),
                (*y / high).clamp(0.0, 1.0),
                1.0,
            );
            bounds = [
                bounds[0].min(*x),
                bounds[1].min(*y),
                bounds[2].max(*x),
                bounds[3].max(*y),
            ];
        }
        Stroke {
            points: track.rounded(),
            // An edge of about a pixel.
            size: 1.5 / wide.min(high),
            softness: 1.0,
            strength: 1.0,
            erase: area > 0.0,
            area: true,
            color: None,
        }
    });
    let outlines: Vec<Stroke> = outlines.collect();
    (!outlines.is_empty()).then_some(Shape { outlines, bounds })
}

#[cfg(test)]
mod tests {
    use reframe_core::graphic::affine::Affine;
    use reframe_core::graphic::brush::paint;

    use super::*;

    const W: usize = 400;
    const H: usize = 300;

    fn ring(x: f64, y: f64) -> f64 {
        let far = (x - 200.0).hypot(y - 150.0);
        (100.0 - far).min(far - 40.0)
    }

    #[test]
    fn a_ring_with_a_hole_comes_back_as_it_was() {
        let cover: Vec<f32> = (0..W * H)
            .map(|at| {
                (ring((at % W) as f64 + 0.5, (at / W) as f64 + 0.5) + 0.5).clamp(0.0, 1.0) as f32
            })
            .collect();
        let shape = outlined(&cover, W).unwrap();
        assert_eq!(
            shape
                .outlines
                .iter()
                .map(|own| own.erase)
                .collect::<Vec<_>>(),
            [false, true]
        );
        let wanted = [0.25, 1.0 / 6.0, 0.75, 5.0 / 6.0];
        assert!(
            shape
                .bounds
                .iter()
                .zip(wanted)
                .all(|(a, b)| (a - b).abs() < 0.003),
            "{:?}",
            shape.bounds
        );
        assert!(shape.outlines.iter().all(|own| own.points.0.len() < 120));
        let mut mask = vec![0; W * H];
        let place = Affine::scale(W as f64, H as f64);
        paint(
            &mut mask,
            &shape.outlines,
            [1.0, 1.0],
            place,
            [W as u32, H as u32],
        );
        let off = mask
            .iter()
            .zip(&cover)
            .map(|(a, b)| (f64::from(*a) / 255.0 - f64::from(*b)).abs());
        let off: f64 = off.sum::<f64>() / (W * H) as f64;
        assert!(off < 0.003, "{off}");
    }

    #[test]
    fn what_fills_the_picture_is_closed_at_its_edges() {
        let shape = outlined(&[1.0; 40 * 30], 40).unwrap();
        assert_eq!(
            (shape.outlines.len(), shape.bounds),
            (1, [0.0, 0.0, 1.0, 1.0])
        );
        assert_eq!(outlined(&[0.0; 40 * 30], 40), None);
    }

    /// The network answers in steps of several pixels; the colours put the edge where it is.
    #[test]
    fn colours_put_a_coarse_edge_right() {
        let mut picture = Frame::filled(1024, 1024, [60, 90, 160, 255]).unwrap();
        for y in 0..1024 {
            for x in 503..1024 {
                picture.set_pixel(x, y, [220, 180, 60, 255]);
            }
        }
        // Its edge is two of its cells to the left.
        let side = ANSWER_SIDE;
        let cells: Vec<f32> = (0..side * side)
            .map(|at| ((at % side) as f32 - 123.5) * 1.5)
            .collect();
        let cover = coverage(&cells, &picture);
        let shape = outlined(&cover, 1024).unwrap();
        assert!(
            (shape.bounds[0] * 1024.0 - 503.0).abs() < 2.5,
            "{}",
            shape.bounds[0] * 1024.0
        );
    }
}
