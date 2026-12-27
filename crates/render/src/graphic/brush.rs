//! What is painted by hand: masks, paintings, and repairs of a picture.

use std::sync::Arc;

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::brush::{self, Brush, Repair, Stroke};
use reframe_frame::Frame;
use tiny_skia::{IntSize, Mask, Pixmap, PixmapPaint, Transform};

use super::{Artist, At};
use crate::error::Result;
use crate::source::lock;

/// How strokes were drawn, and which.
#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
    /// Bytes for each pixel.
    each: usize,
    full: bool,
    room: [f64; 2],
    place: Affine,
    size: [u32; 2],
    strokes: Vec<Stroke>,
}

fn affine(t: Transform) -> Affine {
    Affine {
        a: f64::from(t.sx),
        b: f64::from(t.ky),
        c: f64::from(t.kx),
        d: f64::from(t.sy),
        e: f64::from(t.tx),
        f: f64::from(t.ty),
    }
}

impl Artist<'_> {
    /// Strokes on a picture of `size` pixels. Everything but the last one is kept for the next time.
    fn strokes(
        &self,
        strokes: &[Stroke],
        how: (usize, bool),
        room: [f64; 2],
        place: Affine,
        size: [u32; 2],
    ) -> Vec<u8> {
        let (each, full) = how;
        let bytes = size[0] as usize * size[1] as usize * each;
        let fresh = || vec![if full { 255 } else { 0 }; bytes];
        let Some((last, before)) = strokes.split_last() else {
            return fresh();
        };
        let mut picture = match before.is_empty() {
            true => fresh(),
            false => {
                let begins = |known: &Painted| {
                    (known.each, known.full) == how
                        && (known.room, known.place, known.size) == (room, place, size)
                        && before.starts_with(&known.strokes)
                };
                let state = &self.renderer.state;
                let hit = lock(state).graphics.strokes.get_with(begins);
                let (mut picture, done) = match hit {
                    Some((known, picture)) => (picture.as_ref().clone(), known.strokes.len()),
                    None => (fresh(), 0),
                };
                if done < before.len() {
                    brush::paint(&mut picture, &before[done..], room, place, size);
                    let key = Painted {
                        each,
                        full,
                        room,
                        place,
                        size,
                        strokes: before.to_vec(),
                    };
                    let kept = Arc::new(picture.clone());
                    lock(state).graphics.strokes.put(key, kept, bytes);
                }
                picture
            }
        };
        brush::paint(&mut picture, std::slice::from_ref(last), room, place, size);
        picture
    }

    /// A painted mask over a whole picture.
    pub(super) fn brush_mask(&self, brush: &Brush, [w, h]: [u32; 2]) -> Vec<u8> {
        let room = [f64::from(w), f64::from(h)];
        self.strokes(
            &brush.strokes,
            (1, brush.full),
            room,
            Affine::IDENTITY,
            [w, h],
        )
    }

    /// Leaves only what a painted mask shows of `picture`.
    pub(super) fn brushed(
        &self,
        picture: &mut Pixmap,
        brush: &Brush,
        room: [f64; 2],
        place: Transform,
    ) -> Result<()> {
        let size = [picture.width(), picture.height()];
        let mask = self.strokes(&brush.strokes, (1, brush.full), room, affine(place), size);
        for (pixel, part) in picture.data_mut().chunks_exact_mut(4).zip(mask) {
            if part < 255 {
                for value in pixel {
                    *value = ((u32::from(*value) * u32::from(part) + 127) / 255) as u8;
                }
            }
        }
        Ok(())
    }

    pub(super) fn painting(
        &self,
        canvas: &mut Pixmap,
        strokes: &[Stroke],
        room: [f64; 2],
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let size = [canvas.width(), canvas.height()];
        let picture = self.strokes(strokes, (4, false), room, affine(at.place), size);
        let whole = IntSize::from_wh(size[0], size[1]);
        if let Some(picture) = whole.and_then(|whole| Pixmap::from_vec(picture, whole)) {
            let paint = PixmapPaint {
                opacity: at.alpha,
                ..PixmapPaint::default()
            };
            canvas.draw_pixmap(0, 0, picture.as_ref(), &paint, Transform::identity(), mask);
        }
        Ok(())
    }

    /// The picture with its repairs. Everything but the last is kept for the next time.
    pub(super) fn repaired(&self, frame: Arc<Frame>, repairs: &[Repair]) -> Arc<Frame> {
        let Some((last, before)) = repairs.split_last() else {
            return frame;
        };
        let state = &self.renderer.state;
        let hit = lock(state).graphics.repaired.get_with(|(known, done)| {
            Arc::ptr_eq(known, &frame) && !before.is_empty() && before.starts_with(done)
        });
        let (mut picture, done) = match hit {
            Some(((_, done), picture)) => (picture.as_ref().clone(), done.len()),
            None => (frame.as_ref().clone(), 0),
        };
        if done < before.len() {
            before[done..]
                .iter()
                .for_each(|own| repair(&mut picture, own));
            let kept = Arc::new(picture.clone());
            let bytes = picture.data().len() * 2;
            let key = (Arc::clone(&frame), before.to_vec());
            lock(state).graphics.repaired.put(key, kept, bytes);
        }
        repair(&mut picture, last);
        Arc::new(picture)
    }
}

/// Room around a repair in which its surroundings are looked at, in pixels.
const AROUND: u32 = 4;

/// Covers what the stroke is over with another part of the picture.
fn repair(picture: &mut Frame, repair: &Repair) {
    let (w, h) = (picture.width(), picture.height());
    let room = [f64::from(w), f64::from(h)];
    let Some(cover) = repair.stroke.cover(room, Affine::IDENTITY, [w, h]) else {
        return;
    };
    let away = [0, 1].map(|i| (repair.from[i] * room[i]).round() as i64);
    let left = cover.at[0].saturating_sub(AROUND);
    let top = cover.at[1].saturating_sub(AROUND);
    let right = (cover.at[0] + cover.size[0] + AROUND).min(w);
    let bottom = (cover.at[1] + cover.size[1] + AROUND).min(h);
    let (wide, high) = ((right - left) as usize, (bottom - top) as usize);
    let pixel = |x: i64, y: i64| {
        let x = x.clamp(0, i64::from(w) - 1) as usize;
        let y = y.clamp(0, i64::from(h) - 1) as usize;
        (y * w as usize + x) * 4
    };
    let part = |x: u32, y: u32| {
        let x = x.checked_sub(cover.at[0]).filter(|x| *x < cover.size[0]);
        let y = y.checked_sub(cover.at[1]).filter(|y| *y < cover.size[1]);
        let at = x.zip(y).map(|(x, y)| (y * cover.size[0] + x) as usize);
        at.map_or(0, |at| cover.data[at])
    };
    let data = picture.data();
    // The part that is seen instead, and how it differs from the surroundings of the place it goes to.
    let mut source = Vec::with_capacity(wide * high);
    let mut change = Vec::with_capacity(wide * high);
    for y in top..bottom {
        for x in left..right {
            let from = pixel(i64::from(x) + away[0], i64::from(y) + away[1]);
            let to = pixel(i64::from(x), i64::from(y));
            let own = [0, 1, 2, 3].map(|i| f32::from(data[from + i]));
            source.push(own);
            change.push(match repair.heal && part(x, y) == 0 {
                true => {
                    let by = [0, 1, 2].map(|i| f32::from(data[to + i]) - own[i]);
                    [by[0], by[1], by[2], 1.0]
                }
                false => [0.0; 4],
            });
        }
    }
    if repair.heal {
        spread(&mut change, wide, high);
    }
    let strength = repair.stroke.strength as f32 / 255.0;
    let data = picture.data_mut();
    for (at, (own, by)) in source.iter().zip(&change).enumerate() {
        let (x, y) = (left + (at % wide) as u32, top + (at / wide) as u32);
        let part = f32::from(part(x, y)) * strength;
        if part <= 0.0 {
            continue;
        }
        let to = (y as usize * w as usize + x as usize) * 4;
        for i in 0..4 {
            let shift = if i < 3 { by[i] } else { 0.0 };
            let under = f32::from(data[to + i]);
            let over = (own[i] + shift).clamp(0.0, 255.0);
            data[to + i] = (under + (over - under) * part).round() as u8;
        }
    }
}

/// Fills the values without weight smoothly from those around them: averages are taken in ever coarser
/// steps, and brought back where something is missing.
fn spread(values: &mut [[f32; 4]], wide: usize, high: usize) {
    if wide <= 1 && high <= 1 {
        return;
    }
    let (w, h) = (wide.div_ceil(2), high.div_ceil(2));
    let mut coarse = vec![[0.0f32; 4]; w * h];
    for (at, value) in values.iter().enumerate() {
        let into = &mut coarse[at / wide / 2 * w + at % wide / 2];
        for (sum, own) in into.iter_mut().zip([
            value[0] * value[3],
            value[1] * value[3],
            value[2] * value[3],
            value[3],
        ]) {
            *sum += own;
        }
    }
    for value in &mut coarse {
        let weight = value[3];
        if weight > 0.0 {
            value.iter_mut().for_each(|sum| *sum /= weight);
            value[3] = weight.min(1.0);
        }
    }
    spread(&mut coarse, w, h);
    for (at, value) in values.iter_mut().enumerate() {
        let missing = 1.0 - value[3];
        if missing <= 0.0 {
            continue;
        }
        let place = |at: usize, most: usize| {
            let at = ((at as f32 + 0.5) / 2.0 - 0.5).max(0.0);
            let low = (at as usize).min(most - 1);
            (low, (low + 1).min(most - 1), at - low as f32)
        };
        let (x0, x1, fx) = place(at % wide, w);
        let (y0, y1, fy) = place(at / wide, h);
        for i in 0..3 {
            let row = |y: usize| {
                let (a, b) = (coarse[y * w + x0][i], coarse[y * w + x1][i]);
                a + (b - a) * fx
            };
            let far = row(y0) + (row(y1) - row(y0)) * fy;
            value[i] = value[i] * value[3] + far * missing;
        }
        value[3] = 1.0;
    }
}

#[cfg(test)]
mod tests {
    use reframe_core::graphic::brush::Track;

    use super::*;

    /// Lighter to the right, with stripes, and a black spot in the middle.
    fn marked() -> Frame {
        let mut data = Vec::new();
        for y in 0..100i32 {
            for x in 0..200i32 {
                let spot = (x - 100).pow(2) + (y - 50).pow(2) < 64;
                let value = if spot { 0 } else { 60 + x / 2 + (x % 4) * 3 };
                data.extend([value as u8, value as u8, 100, 255]);
            }
        }
        Frame::from_rgba(200, 100, data).unwrap()
    }

    fn covered(heal: bool) -> Frame {
        let stroke = Stroke {
            points: Track(vec![[0.5, 0.5, 1.0]]),
            size: 0.24,
            softness: 0.2,
            strength: 1.0,
            erase: false,
            area: false,
            color: None,
        };
        let mut picture = marked();
        let own = Repair {
            stroke,
            from: [-0.2, 0.0],
            heal,
        };
        repair(&mut picture, &own);
        picture
    }

    #[test]
    fn a_copy_takes_the_colours_with_it_and_healing_matches_them() {
        let at = |picture: &Frame, x: u32| picture.data()[((50 * 200 + x) * 4) as usize];
        let copied = covered(false);
        assert_eq!(at(&copied, 100), 60 + 30);
        let healed = covered(true);
        for x in 90..110 {
            let wanted = 60 + x / 2 + (x % 4) * 3;
            assert!(
                u32::from(at(&healed, x)).abs_diff(wanted) <= 4,
                "{x}: {}",
                at(&healed, x)
            );
        }
        // Nothing changes away from it.
        assert_eq!(at(&healed, 80), at(&marked(), 80));
    }
}
