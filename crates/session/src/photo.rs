//! Living photos: a photo taken apart into its subject and what is behind it, so that a camera moves
//! them by different amounts. Everything happens on this device.

#[cfg(test)]
use reframe_core::Rgba;
use reframe_frame::Frame;
use reframe_neural::matte::Alpha;

use crate::error::{AppError, Result};

/// Longer side of the picture in which the gap behind the subject is filled. The fill is soft, so
/// more would not be seen.
const FILL_SIDE: u32 = 512;
/// The same behind something that was chosen: finer and closer, as the edge is known better and the rest of
/// the picture has to stay what it is.
const CLOSE_SIDE: u32 = 1024;
const CLOSE_REACH: usize = 6;
/// How far around the subject the fill reaches, in pixels of that picture: hair and soft edges are
/// not to stay behind.
const REACH: usize = 8;
/// Above this a pixel belongs to the subject.
const SUBJECT: u8 = 8;

/// The part of the photo that the subject covers, from 0 to 1.
pub fn share(alpha: &Alpha) -> f64 {
    let sum: u64 = alpha.data().iter().map(|v| u64::from(*v)).sum();
    sum as f64 / (alpha.data().len().max(1) as f64 * 255.0)
}

/// The subject alone.
pub fn subject(photo: &Frame, alpha: &Alpha) -> Result<Frame> {
    reframe_neural::matte::apply_alpha(photo, alpha).map_err(|e| AppError::state(e.to_string()))
}

/// The photo without its subject: where that was, the colours around it run into one another.
pub fn behind(photo: &Frame, alpha: &Alpha) -> Result<Frame> {
    filled(photo, alpha, FILL_SIDE, REACH)
}

/// The same with only a narrow edge around the subject.
pub fn behind_closely(photo: &Frame, alpha: &Alpha) -> Result<Frame> {
    filled(photo, alpha, CLOSE_SIDE, CLOSE_REACH)
}

fn filled(photo: &Frame, alpha: &Alpha, side: u32, reach: usize) -> Result<Frame> {
    let (w, h) = (photo.width() as usize, photo.height() as usize);
    let longer = w.max(h) as f64;
    let by = (f64::from(side) / longer).min(1.0);
    let small = |side: usize| ((side as f64 * by).round() as usize).max(1);
    let (sw, sh) = (small(w), small(h));

    let mut covered = vec![false; sw * sh];
    for (y, row) in alpha.data().chunks_exact(w).enumerate() {
        let line = &mut covered[(y * sh / h) * sw..][..sw];
        for (x, value) in row.iter().enumerate() {
            line[x * sw / w] |= *value > SUBJECT;
        }
    }
    let covered = grown(&covered, sw, reach);

    // Colours of what is behind, the mean of the pixels that fall together.
    let mut sums = vec![[0f32; 4]; sw * sh];
    for (y, row) in photo.data().chunks_exact(w * 4).enumerate() {
        let line = (y * sh / h) * sw;
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let at = line + x * sw / w;
            if !covered[at] {
                add(&mut sums[at], px.map(f32::from));
            }
        }
    }
    for cell in &mut sums {
        if cell[3] > 0.0 {
            *cell = [cell[0] / cell[3], cell[1] / cell[3], cell[2] / cell[3], 1.0];
        }
    }
    let filled = spread(sums, sw, sh);
    let gone = softened(&covered, sw, sh, reach / 2);

    let mut out = photo.data().to_vec();
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let fy = (y as f64 + 0.5) * sh as f64 / h as f64 - 0.5;
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let fx = (x as f64 + 0.5) * sw as f64 / w as f64 - 0.5;
            let near = around(fx, fy, sw, sh);
            let amount: f32 = near.iter().map(|(at, part)| gone[*at] * part).sum();
            if amount <= 0.0 {
                continue;
            }
            for (i, value) in px[..3].iter_mut().enumerate() {
                let fill: f32 = near.iter().map(|(at, part)| filled[*at][i] * part).sum();
                let own = f32::from(*value);
                *value = (own + (fill - own) * amount.min(1.0))
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }
    Frame::from_rgba(photo.width(), photo.height(), out).map_err(|e| AppError::state(e.to_string()))
}

fn add(sum: &mut [f32; 4], [r, g, b, _]: [f32; 4]) {
    *sum = [sum[0] + r, sum[1] + g, sum[2] + b, sum[3] + 1.0];
}

/// The four cells around a point, with how much of each it takes.
fn around(x: f64, y: f64, w: usize, h: usize) -> [(usize, f32); 4] {
    let (x, y) = (x.clamp(0.0, (w - 1) as f64), y.clamp(0.0, (h - 1) as f64));
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
    [
        (y0 * w + x0, (1.0 - fx) * (1.0 - fy)),
        (y0 * w + x1, fx * (1.0 - fy)),
        (y1 * w + x0, (1.0 - fx) * fy),
        (y1 * w + x1, fx * fy),
    ]
}

/// Everything within `reach` of what is set, in a square.
fn grown(set: &[bool], w: usize, reach: usize) -> Vec<bool> {
    let h = set.len() / w;
    let run = |from: &dyn Fn(usize) -> bool, length: usize, to: &mut dyn FnMut(usize)| {
        let mut last = None;
        for i in 0..length + reach {
            if i < length && from(i) {
                last = Some(i);
            }
            let within = |hit: usize| i <= hit + 2 * reach;
            if i >= reach && last.is_some_and(within) {
                to(i - reach);
            }
        }
    };
    let mut wide = vec![false; set.len()];
    for y in 0..h {
        run(&|x| set[y * w + x], w, &mut |x| wide[y * w + x] = true);
    }
    let mut both = vec![false; set.len()];
    for x in 0..w {
        run(&|y| wide[y * w + x], h, &mut |y| both[y * w + x] = true);
    }
    both
}

/// 1 inside of what is set and 0 outside, with an edge of `reach` cells on either side.
fn softened(set: &[bool], w: usize, h: usize, reach: usize) -> Vec<f32> {
    let mean = |from: &dyn Fn(usize) -> f32, length: usize, to: &mut dyn FnMut(usize, f32)| {
        for i in 0..length {
            let window = i.saturating_sub(reach)..(i + reach + 1).min(length);
            let count = window.len() as f32;
            to(i, window.map(from).sum::<f32>() / count);
        }
    };
    let mut wide = vec![0.0; set.len()];
    for y in 0..h {
        let value = |x: usize| if set[y * w + x] { 1.0 } else { 0.0 };
        mean(&value, w, &mut |x, v| wide[y * w + x] = v);
    }
    let mut both = vec![0.0; set.len()];
    for x in 0..w {
        mean(&|y| wide[y * w + x], h, &mut |y, v| both[y * w + x] = v);
    }
    both
}

/// Gives every cell without a colour one from its surroundings: from ever smaller pictures of what
/// is known, so that a large gap takes the colours of a large area.
fn spread(mut cells: Vec<[f32; 4]>, w: usize, h: usize) -> Vec<[f32; 4]> {
    if w == 1 && h == 1 {
        return cells;
    }
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let mut half = vec![[0f32; 4]; hw * hh];
    for (at, cell) in cells.iter().enumerate() {
        if cell[3] > 0.0 {
            add(&mut half[(at / w / 2) * hw + at % w / 2], *cell);
        }
    }
    for cell in &mut half {
        if cell[3] > 0.0 {
            *cell = [cell[0] / cell[3], cell[1] / cell[3], cell[2] / cell[3], 1.0];
        }
    }
    if cells.iter().all(|cell| cell[3] > 0.0) {
        return cells;
    }
    let half = spread(half, hw, hh);
    for (at, cell) in cells
        .iter_mut()
        .enumerate()
        .filter(|(_, cell)| cell[3] == 0.0)
    {
        let (x, y) = ((at % w) as f64, (at / w) as f64);
        let near = around((x + 0.5) / 2.0 - 0.5, (y + 0.5) / 2.0 - 0.5, hw, hh);
        let mean = |i: usize| near.iter().map(|(at, part)| half[*at][i] * part).sum();
        *cell = [mean(0), mean(1), mean(2), 1.0];
    }
    cells
}

/// A photo of one colour with a subject of another, for tests.
#[cfg(test)]
pub(crate) fn test_photo(w: u32, h: u32, back: Rgba, front: Rgba) -> (Frame, Alpha) {
    let inside = |x: u32, y: u32| x > w / 3 && x < w * 2 / 3 && y > h / 3;
    let mut photo = Vec::new();
    let mut alpha = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let color = if inside(x, y) { front } else { back };
            photo.extend([color.r, color.g, color.b, 255]);
            alpha.push(if inside(x, y) { 255 } else { 0 });
        }
    }
    let photo = Frame::from_rgba(w, h, photo).unwrap();
    (photo, Alpha::new(w, h, alpha).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKY: Rgba = Rgba::new(90, 140, 220, 255);
    const COAT: Rgba = Rgba::new(200, 30, 30, 255);

    #[test]
    fn nothing_of_the_subject_stays_behind() {
        for (w, h) in [(900, 600), (300, 1200), (40, 30), (1500, 1000)] {
            let (photo, alpha) = test_photo(w, h, SKY, COAT);
            let back = behind(&photo, &alpha).unwrap();
            assert_eq!((back.width(), back.height()), (w, h));
            for px in back.data().as_chunks::<4>().0 {
                let near = [SKY.r, SKY.g, SKY.b].iter().zip(px);
                assert!(near.map(|(a, b)| a.abs_diff(*b)).max() <= Some(1), "{px:?}");
            }
            let front = subject(&photo, &alpha).unwrap();
            assert_eq!(front.data()[3], 0);
            let middle = ((h * 2 / 3 * w + w / 2) * 4) as usize;
            assert_eq!(front.data()[middle..middle + 4], [200, 30, 30, 255]);
        }
    }

    #[test]
    fn what_is_away_from_the_subject_is_not_touched() {
        let (mut photo, alpha) = test_photo(600, 400, SKY, COAT);
        for (i, value) in photo.data_mut().iter_mut().enumerate() {
            if i % 4 != 3 {
                *value ^= (i * 31 % 7) as u8;
            }
        }
        let back = behind(&photo, &alpha).unwrap();
        // The upper tenth and the left fifth.
        let row = 600 * 4;
        assert_eq!(back.data()[..row * 40], photo.data()[..row * 40]);
        for y in 0..400 {
            let left = y * row..y * row + 120 * 4;
            assert_eq!(back.data()[left.clone()], photo.data()[left]);
        }
    }

    #[test]
    fn a_photo_that_is_all_subject_does_not_fail() {
        let photo = Frame::from_rgba(20, 10, vec![120; 800]).unwrap();
        let alpha = Alpha::new(20, 10, vec![255; 200]).unwrap();
        assert!(share(&alpha) > 0.99);
        assert!(behind(&photo, &alpha).is_ok());
    }
}
