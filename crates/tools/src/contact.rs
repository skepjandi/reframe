//! Several pictures on one sheet, each with its time. A model reads one sheet for the price of one
//! picture.

use reframe_frame::Frame;

use crate::error::{Code, Result, ToolError};

const GAP: u32 = 4;
/// Each figure is three dots wide and five high, drawn at this size.
const DOT: u32 = 3;
const LABEL: u32 = 5 * DOT + 8;

/// Rows of three bits, from the top.
fn figure(letter: char) -> Option<[u8; 5]> {
    Some(match letter {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        '.' => [0, 0, 0, 0, 2],
        ':' => [0, 2, 0, 2, 0],
        _ => return None,
    })
}

fn write(sheet: &mut Frame, text: &str, x: u32, y: u32) {
    for (index, letter) in text.chars().enumerate() {
        let Some(rows) = figure(letter) else { continue };
        let left = x + index as u32 * 4 * DOT;
        for (row, bits) in rows.into_iter().enumerate() {
            for column in (0..3).filter(|column| bits & (4 >> column) != 0) {
                for (dx, dy) in (0..DOT).flat_map(|dx| (0..DOT).map(move |dy| (dx, dy))) {
                    let at = (left + column * DOT + dx, y + row as u32 * DOT + dy);
                    sheet.set_pixel(at.0, at.1, [255, 255, 255, 255]);
                }
            }
        }
    }
}

/// A number on a dark ground, where it fits into the picture.
fn label(picture: &mut Frame, text: &str, x: u32, y: u32) {
    let size = (text.len() as u32 * 4 * DOT + 2, 5 * DOT + 4);
    if x + size.0 > picture.width() || y + size.1 > picture.height() {
        return;
    }
    for (dx, dy) in (0..size.0).flat_map(|dx| (0..size.1).map(move |dy| (dx, dy))) {
        picture.set_pixel(x + dx, y + dy, [16, 16, 16, 255]);
    }
    write(picture, text, x + 2, y + 2);
}

/// Boxes with a number each over a picture that shows this part of the canvas: left, top, width and
/// height in its pixels. A box is its left, top, right and bottom.
pub fn outlines(picture: &mut Frame, [left, top, width, _]: [f64; 4], boxes: &[(u64, [f64; 4])]) {
    let scale = f64::from(picture.width()) / width;
    let (right, bottom) = (picture.width() - 1, picture.height() - 1);
    let place = |value: f64, from: f64, last: u32| {
        ((value - from) * scale).round().clamp(0.0, f64::from(last)) as u32
    };
    for (_, [x, y, x1, y1]) in boxes {
        let (x0, x1) = (place(*x, left, right), place(*x1, left, right));
        let (y0, y1) = (place(*y, top, bottom), place(*y1, top, bottom));
        // Light and dark in turn, to be seen on anything.
        let mut dot = |x: u32, y: u32| {
            let shade = if ((x + y) / 4).is_multiple_of(2) {
                255
            } else {
                0
            };
            picture.set_pixel(x, y, [shade, shade, shade, 255]);
        };
        (x0..=x1).for_each(|x| [y0, y1].into_iter().for_each(|y| dot(x, y)));
        (y0..=y1).for_each(|y| [x0, x1].into_iter().for_each(|x| dot(x, y)));
    }
    for (number, [x, y, _, _]) in boxes {
        let (x, y) = (place(*x, left, right), place(*y, top, bottom));
        label(picture, &number.to_string(), x + 1, y + 1);
    }
}

/// The narrowest distance between two lines that leaves room for a number of four figures.
const APART: f64 = 5.0 * 4.0 * DOT as f64;

/// Lines at round numbers over a picture that shows this part of the video: left, top, width and
/// height in its pixels.
pub fn grid(picture: &mut Frame, [left, top, width, height]: [f64; 4]) {
    let scale = f64::from(picture.width()) / width;
    let steps = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
    let wide = |step: &f64| step * scale >= APART;
    let step = steps.into_iter().find(wide).unwrap_or(1000.0);
    let lines = |from: f64, size: f64| {
        let first = (from / step).ceil() as i64;
        let last = ((from + size) / step).floor() as i64;
        (first..=last).map(move |n| n as f64 * step)
    };
    let mut dot = |x: u32, y: u32| {
        if let Some([r, g, b, a]) = picture.pixel(x, y) {
            // Seen on light and on dark.
            let shade = |c: u8| if c > 127 { c - 100 } else { c + 100 };
            picture.set_pixel(x, y, [shade(r), shade(g), shade(b), a]);
        }
    };
    let (columns, rows) = (picture_size(width, scale), picture_size(height, scale));
    let place = |value: f64, from: f64| ((value - from) * scale).round() as u32;
    for x in lines(left, width).map(|x| place(x, left)) {
        (0..rows).for_each(|y| dot(x, y));
    }
    for y in lines(top, height).map(|y| place(y, top)) {
        (0..columns).for_each(|x| dot(x, y));
    }
    let mut label = |value: f64, x: u32, y: u32| label(picture, &format!("{value:.0}"), x, y);
    for x in lines(left, width) {
        label(x, place(x, left) + 1, 0);
    }
    // The corner has its number already.
    for y in lines(top, height).filter(|y| place(*y, top) > LABEL) {
        label(y, 0, place(y, top) + 1);
    }
}

fn picture_size(size: f64, scale: f64) -> u32 {
    (size * scale).round() as u32
}

/// `pictures` (all of one size) in rows of `columns`, each under its label.
pub fn sheet(pictures: &[(String, Frame)], columns: u32) -> Result<Frame> {
    let failed = || ToolError::new(Code::Failed, "the pictures could not be put on one sheet");
    let (_, first) = pictures.first().ok_or_else(failed)?;
    let (width, height) = (first.width(), first.height());
    let rows = (pictures.len() as u32).div_ceil(columns);
    let (cell_width, cell_height) = (width + GAP, height + LABEL + GAP);
    let size = (columns * cell_width - GAP, rows * cell_height - GAP);
    let mut sheet = Frame::filled(size.0, size.1, [16, 16, 16, 255]).map_err(|_| failed())?;
    for (index, (label, picture)) in pictures.iter().enumerate() {
        if (picture.width(), picture.height()) != (width, height) {
            return Err(failed());
        }
        let index = index as u32;
        let (x, y) = (index % columns * cell_width, index / columns * cell_height);
        write(&mut sheet, label, x + 4, y + 4);
        let to_row = sheet.row_len();
        let from_row = picture.row_len();
        for (row, line) in picture.data().chunks_exact(from_row).enumerate() {
            let start = (y as usize + LABEL as usize + row) * to_row + x as usize * 4;
            sheet.data_mut()[start..start + from_row].copy_from_slice(line);
        }
    }
    Ok(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_lands_in_its_own_cell() {
        let picture = |shade| Frame::filled(80, 45, [shade, 0, 0, 255]).unwrap();
        let pictures: Vec<(String, Frame)> = (0..5)
            .map(|n| (format!("{n}.5"), picture(50 * (n + 1))))
            .collect();
        let sheet = sheet(&pictures, 3).unwrap();
        for index in 0..5_u32 {
            let x = index % 3 * (80 + GAP) + 40;
            let y = index / 3 * (45 + LABEL + GAP) + LABEL + 20;
            let red = sheet.pixel(x, y).unwrap()[0];
            assert_eq!(u32::from(red), 50 * (index + 1));
        }
        let white = sheet
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3] == [255; 3]);
        assert!(white.count() > 100, "the labels are written");
    }

    #[test]
    fn lines_stand_at_round_numbers_of_the_video() {
        // A quarter of a video of 1920 x 1080, at half its size.
        let mut picture = Frame::filled(480, 270, [40, 40, 40, 255]).unwrap();
        grid(&mut picture, [960.0, 540.0, 960.0, 540.0]);
        let line = |x, y| picture.pixel(x, y).unwrap()[0] == 140;
        // 1200 and 1400 are 100 pixels apart; the first line stands (1000 - 960) / 2 from the left.
        let columns: Vec<u32> = (0..480).filter(|x| line(*x, 269)).collect();
        assert_eq!(columns, [20, 120, 220, 320, 420]);
        let rows: Vec<u32> = (0..270).filter(|y| line(479, *y)).collect();
        assert_eq!(rows, [30, 130, 230]);
        let white = picture.data().as_chunks::<4>().0;
        assert!(white.iter().filter(|p| p[..3] == [255; 3]).count() > 100);
    }

    #[test]
    fn no_pictures_make_no_sheet() {
        assert!(sheet(&[], 4).is_err());
    }
}
