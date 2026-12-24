//! Colours under invisible pixels.
//!
//! What cannot be seen still has a colour, and it is black here. A file that stores colours more
//! coarsely than transparency, and an editor that scales the picture, mix it into the edge, which
//! gets a dark fringe. So the invisible pixels take the colour of what is visible near them.

use reframe_frame::Frame;

/// A quarter of the pixels of the level before: the visible colours, by how visible they are.
struct Level {
    width: usize,
    cells: Vec<[f32; 4]>,
}

fn half(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [f32; 4]) -> Level {
    let (w, h) = (width.div_ceil(2), height.div_ceil(2));
    let mut cells = vec![[0.0; 4]; w * h];
    for y in 0..height {
        for x in 0..width {
            let from = pixel(x, y);
            let cell = &mut cells[(y / 2) * w + x / 2];
            for (sum, value) in cell.iter_mut().zip(from) {
                *sum += value;
            }
        }
    }
    // Colours with a weight of 1, so that a deep pyramid does not run out of digits.
    for cell in cells.iter_mut().filter(|cell| cell[3] > 0.0) {
        let weight = cell[3];
        cell.iter_mut().for_each(|value| *value /= weight);
    }
    Level { width: w, cells }
}

/// `frame` with colours under what is invisible. `None` when there is nothing to change.
pub(crate) fn fill_hidden(frame: &Frame) -> Option<Frame> {
    let (pixels, _) = frame.data().as_chunks::<4>();
    let hidden = pixels.iter().filter(|p| p[3] == 0).count();
    if hidden == 0 || hidden == pixels.len() {
        return None;
    }
    let (mut width, mut height) = (frame.width() as usize, frame.height() as usize);
    let first = half(width, height, |x, y| {
        let [r, g, b, a] = pixels[y * width + x].map(f32::from);
        [r * a, g * a, b * a, a]
    });
    let mut levels = vec![first];
    loop {
        (width, height) = (width.div_ceil(2), height.div_ceil(2));
        let Some(last) = levels.last().filter(|_| width * height > 1) else {
            break;
        };
        let next = half(width, height, |x, y| last.cells[y * last.width + x]);
        levels.push(next);
    }
    // From the coarsest to the finest, what has no colour takes the one above it.
    for level in (0..levels.len() - 1).rev() {
        let (fine, coarse) = levels.split_at_mut(level + 1);
        let (fine, coarse) = (&mut fine[level], &coarse[0]);
        for (index, cell) in fine.cells.iter_mut().enumerate() {
            if cell[3] == 0.0 {
                let (x, y) = (index % fine.width, index / fine.width);
                *cell = coarse.cells[(y / 2) * coarse.width + x / 2];
            }
        }
    }
    let nearest = &levels[0];
    let width = frame.width() as usize;
    let mut filled = frame.clone();
    let (out, _) = filled.data_mut().as_chunks_mut::<4>();
    for (index, pixel) in out.iter_mut().enumerate().filter(|(_, p)| p[3] == 0) {
        let (x, y) = (index % width, index / width);
        let near = nearest.cells[(y / 2) * nearest.width + x / 2];
        for (value, near) in pixel.iter_mut().zip(near).take(3) {
            *value = near.round() as u8;
        }
    }
    Some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invisible_pixels_take_the_colour_beside_them_and_stay_invisible() {
        let mut frame = Frame::new(33, 17).unwrap();
        frame.set_pixel(2, 3, [250, 10, 20, 255]);
        frame.set_pixel(30, 12, [10, 20, 250, 60]);
        let filled = fill_hidden(&frame).unwrap();
        for (before, after) in frame.data().iter().zip(filled.data()).skip(3).step_by(4) {
            assert_eq!(before, after);
        }
        assert_eq!(filled.pixel(2, 3), frame.pixel(2, 3));
        assert_eq!(filled.pixel(3, 3).unwrap(), [250, 10, 20, 0]);
        assert_eq!(filled.pixel(31, 13).unwrap(), [10, 20, 250, 0]);
        // Far from everything there is no black either.
        let far = filled.pixel(16, 8).unwrap();
        assert!(far[0] > 9 && far[2] > 19, "{far:?}");
    }

    #[test]
    fn nothing_to_do_changes_nothing() {
        assert!(fill_hidden(&Frame::new(5, 5).unwrap()).is_none());
        assert!(fill_hidden(&Frame::filled(5, 5, [1, 2, 3, 1]).unwrap()).is_none());
    }
}
