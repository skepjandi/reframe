//! Letters, words and lines that move on their own, each about its own middle.

use super::Unit;
use super::draw::Extent;
use super::layout::Layout;
use super::raster::{Bitmap, Mask};

/// How one piece of a text is drawn. Offsets and blur are in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub alpha: f32,
    pub offset: [f32; 2],
    pub scale: f32,
    /// Clockwise degrees.
    pub rotation: f32,
    /// Standard deviation of a blur.
    pub blur: f32,
    /// Only the part next to one side is shown, given as a fraction of the piece.
    pub wipe: Option<(Edge, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Piece {
    pub const REST: Piece = Piece {
        alpha: 1.0,
        offset: [0.0, 0.0],
        scale: 1.0,
        rotation: 0.0,
        blur: 0.0,
        wipe: None,
    };
}

/// Moves the pieces of one kind: called with the index of a piece and how many there are.
#[derive(Clone, Copy)]
pub struct Pieces<'a> {
    pub unit: Unit,
    pub at: &'a dyn Fn(usize, usize) -> Piece,
}

/// `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Matrix([f32; 6]);

impl Matrix {
    pub const NONE: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// Turned about a point, which is then put somewhere else.
    pub fn turn(degrees: f32, about: (f32, f32), to: (f32, f32)) -> Matrix {
        let piece = Piece {
            rotation: degrees,
            offset: [to.0 - about.0, to.1 - about.1],
            ..Piece::REST
        };
        Matrix::of(&piece, about)
    }

    pub fn apply(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    pub fn after(self, first: Matrix) -> Matrix {
        let [a, b, c, d, e, f] = first.0;
        let [ta, tb, tc, td, ..] = self.0;
        let (e, f) = self.apply(e, f);
        Matrix([
            ta * a + tc * b,
            tb * a + td * b,
            ta * c + tc * d,
            tb * c + td * d,
            e,
            f,
        ])
    }

    fn inverse(self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let area = a * d - b * c;
        if !area.is_finite() || area.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (d / area, -b / area, -c / area, a / area);
        Some(Matrix([a, b, c, d, -(a * e + c * f), -(b * e + d * f)]))
    }

    /// Leans letters over from the line they stand on.
    pub fn slant(by: f32, baseline: f32) -> Matrix {
        Matrix([1.0, 0.0, -by, 1.0, by * baseline, 0.0])
    }

    fn of(piece: &Piece, (x, y): (f32, f32)) -> Matrix {
        let (sin, cos) = piece.rotation.to_radians().sin_cos();
        let (a, b) = (piece.scale * cos, piece.scale * sin);
        let [dx, dy] = piece.offset;
        Matrix([a, b, -b, a, x - a * x + b * y + dx, y - b * x - a * y + dy])
    }

    /// The offset, when it is nothing but one of whole pixels.
    fn whole(self) -> Option<(i64, i64)> {
        let [a, b, c, d, e, f] = self.0;
        let near = |v: f32, to: f32| (v - to).abs() < 1e-3;
        let plain = near(a, 1.0) && near(b, 0.0) && near(c, 0.0) && near(d, 1.0);
        (plain && near(e, e.round()) && near(f, f.round()))
            .then(|| (e.round() as i64, f.round() as i64))
    }
}

/// A letter with where it goes now.
pub(super) struct Moved {
    pub bm: Bitmap,
    pub letter: usize,
    pub color: Option<[u8; 4]>,
    pub alpha: f32,
    matrix: Matrix,
}

/// Where a letter ends up.
pub(super) fn extent(bm: &Bitmap, matrix: Matrix) -> Extent {
    let mut extent = Extent::empty();
    let (l, t) = (bm.left as f32, bm.top as f32);
    let (r, b) = (l + bm.w as f32, t + bm.h as f32);
    for (x, y) in [(l, t), (r, t), (l, b), (r, b)] {
        let (x, y) = matrix.apply(x, y);
        extent.add(x, y, x, y);
    }
    extent
}

/// Every letter that can be seen, moved by all of `layers`, the first of them first.
pub(super) fn place(lay: &Layout, layers: &[Pieces<'_>]) -> Vec<Moved> {
    let states: Vec<(Unit, Vec<Piece>)> = layers
        .iter()
        .map(|layer| {
            let count = lay.boxes(layer.unit).len();
            let states = (0..count).map(|i| (layer.at)(i, count));
            (layer.unit, states.collect())
        })
        .collect();
    let mut moved = Vec::with_capacity(lay.items.len());
    for item in &lay.items {
        let mut bm = item.bm.clone();
        let mut matrix = item.matrix;
        let (mut alpha, mut blur) = (1.0, 0.0f32);
        for (unit, pieces) in &states {
            let index = match unit {
                Unit::Character => item.letter,
                Unit::Word => item.word,
                Unit::Line => item.line,
            };
            let (Some(piece), Some(place)) = (pieces.get(index), lay.boxes(*unit).get(index))
            else {
                continue;
            };
            if let Some((edge, shown)) = piece.wipe {
                bm.keep(edge, shown, *place);
            }
            let middle = ((place[0] + place[2]) / 2.0, (place[1] + place[3]) / 2.0);
            matrix = Matrix::of(piece, middle).after(matrix);
            alpha *= piece.alpha.clamp(0.0, 1.0);
            blur = blur.hypot(piece.blur);
        }
        if alpha <= 0.0 || bm.w == 0 || bm.h == 0 || !matrix.0.iter().all(|v| v.is_finite()) {
            continue;
        }
        if blur > 0.0 {
            bm = bm.blurred(blur);
        }
        moved.push(Moved {
            bm,
            letter: item.letter,
            color: item.color,
            alpha,
            matrix,
        });
    }
    moved
}

impl Bitmap {
    /// Fades out what lies past the shown part of `place` (left, top, right, bottom).
    fn keep(&mut self, edge: Edge, shown: f32, place: [f32; 4]) {
        let [left, top, right, bottom] = place;
        let shown = shown.clamp(0.0, 1.0);
        let (line, sign) = match edge {
            Edge::Left => (left + (right - left) * shown, 1.0),
            Edge::Right => (right - (right - left) * shown, -1.0),
            Edge::Top => (top + (bottom - top) * shown, 1.0),
            Edge::Bottom => (bottom - (bottom - top) * shown, -1.0),
        };
        if shown >= 1.0 {
            return;
        }
        let across = matches!(edge, Edge::Left | Edge::Right);
        for (i, value) in self.data.iter_mut().enumerate() {
            let at = match across {
                true => self.left as f32 + (i % self.w) as f32,
                false => self.top as f32 + (i / self.w) as f32,
            };
            let part = ((line - at - 0.5) * sign + 0.5).clamp(0.0, 1.0);
            *value = (f32::from(*value) * part).round() as u8;
        }
    }

    fn blurred(&self, sigma: f32) -> Bitmap {
        let more = (sigma * 3.0).ceil() as usize;
        let (w, h) = (self.w + 2 * more, self.h + 2 * more);
        let plane = |value: &dyn Fn(usize) -> f32| {
            let mut mask = Mask::new(w, h);
            for i in 0..self.data.len() {
                let (x, y) = (i % self.w + more, i / self.w + more);
                mask.a[y * w + x] = value(i);
            }
            mask.blurred(sigma).a
        };
        let alpha = |i: usize| f32::from(self.data[i]) / 255.0;
        let shown = plane(&alpha);
        let picture = self.picture.as_ref().map(|colors| {
            let [r, g, b] = [0, 1, 2].map(|c| plane(&|i| f32::from(colors[i][c]) * alpha(i)));
            let mean = |plane: &[f32], i: usize| (plane[i] / shown[i].max(1e-6)).round() as u8;
            let pixels = 0..shown.len();
            pixels
                .map(|i| [mean(&r, i), mean(&g, i), mean(&b, i)])
                .collect()
        });
        Bitmap {
            left: self.left - more as i32,
            top: self.top - more as i32,
            w,
            h,
            data: shown.iter().map(|v| (v * 255.0).round() as u8).collect(),
            picture,
        }
    }

    /// The colour next to a point, for letters with a picture.
    fn color(&self, x: f32, y: f32) -> Option<[u8; 3]> {
        let picture = self.picture.as_ref()?;
        let clamp = |v: f32, side: usize| (v.max(0.0) as usize).min(side - 1);
        picture
            .get(clamp(y, self.h) * self.w + clamp(x, self.w))
            .copied()
    }
}

impl Moved {
    pub fn extent(&self) -> Extent {
        extent(&self.bm, self.matrix)
    }

    /// Calls `put` with the index of each pixel it covers in a picture of this size, how much of
    /// the pixel, and the colour if it has a picture. `origin` is where (0, 0) of the layout lies.
    pub fn each_pixel(
        &self,
        origin: (i32, i32),
        (w, h): (usize, usize),
        mut put: impl FnMut(usize, f32, Option<[u8; 3]>),
    ) {
        let bm = &self.bm;
        let (ox, oy) = (i64::from(origin.0), i64::from(origin.1));
        if let Some((dx, dy)) = self.matrix.whole() {
            let (left, top) = (i64::from(bm.left) + dx + ox, i64::from(bm.top) + dy + oy);
            for (i, value) in bm.data.iter().enumerate().filter(|(_, v)| **v > 0) {
                let (x, y) = (left + (i % bm.w) as i64, top + (i / bm.w) as i64);
                if x >= 0 && y >= 0 && x < w as i64 && y < h as i64 {
                    let color = bm.picture.as_ref().and_then(|p| p.get(i).copied());
                    let index = y as usize * w + x as usize;
                    put(index, f32::from(*value) / 255.0 * self.alpha, color);
                }
            }
            return;
        }
        let Some(back) = self.matrix.inverse() else {
            return;
        };
        let extent = self.extent();
        let range = |from: f32, to: f32, origin: i64, side: usize| {
            let from = (from.floor() as i64 + origin).max(0);
            from..(to.ceil() as i64 + origin).min(side as i64)
        };
        for y in range(extent.y0, extent.y1, oy, h) {
            for x in range(extent.x0, extent.x1, ox, w) {
                let (px, py) = back.apply((x - ox) as f32 + 0.5, (y - oy) as f32 + 0.5);
                let (px, py) = (px - bm.left as f32, py - bm.top as f32);
                let coverage = bm.sample(px, py) * self.alpha;
                if coverage > 0.0 {
                    put(y as usize * w + x as usize, coverage, bm.color(px, py));
                }
            }
        }
    }
}

impl Mask {
    /// Adds a letter; `origin` is where (0, 0) of the layout lies in this mask.
    pub(super) fn draw(&mut self, letter: &Moved, origin: (i32, i32)) {
        let size = (self.w, self.h);
        letter.each_pixel(origin, size, |index, coverage, _| {
            let held = &mut self.a[index];
            *held = *held + coverage - *held * coverage;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
        (a.0 - b.0).hypot(a.1 - b.1)
    }

    #[test]
    fn a_piece_turns_and_grows_about_its_middle() {
        let piece = Piece {
            scale: 2.0,
            rotation: 90.0,
            offset: [5.0, 0.0],
            ..Piece::REST
        };
        let matrix = Matrix::of(&piece, (10.0, 20.0));
        assert!(apart(matrix.apply(10.0, 20.0), (15.0, 20.0)) < 1e-4);
        // Clockwise on screen: what was on the right is below.
        assert!(apart(matrix.apply(11.0, 20.0), (15.0, 22.0)) < 1e-4);
        let back = matrix.inverse().unwrap();
        assert!(apart(back.apply(15.0, 22.0), (11.0, 20.0)) < 1e-4);
        let both = Matrix::slant(0.5, 4.0).after(matrix);
        let (x, y) = matrix.apply(3.0, 7.0);
        assert!(apart(both.apply(3.0, 7.0), (x + (4.0 - y) * 0.5, y)) < 1e-3);
    }

    #[test]
    fn only_whole_offsets_count_as_whole() {
        let at = |x, scale| {
            let piece = Piece {
                offset: [x, -2.0],
                scale,
                ..Piece::REST
            };
            Matrix::of(&piece, (3.0, 3.0)).whole()
        };
        assert_eq!(at(4.0, 1.0), Some((4, -2)));
        assert_eq!(at(4.5, 1.0), None);
        assert_eq!(at(4.0, 1.1), None);
    }

    #[test]
    fn a_wipe_keeps_the_side_it_starts_from() {
        for (edge, kept) in [
            (Edge::Left, [255, 128, 0, 0]),
            (Edge::Right, [0, 0, 128, 255]),
        ] {
            let mut bm = Bitmap::solid(0, 0, 4, 1);
            bm.keep(edge, 0.375, [0.0, 0.0, 4.0, 1.0]);
            assert_eq!(bm.data, kept, "{edge:?}");
        }
    }
}
