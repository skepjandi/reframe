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
        let to_row = sheet.row_bytes();
        let from_row = picture.row_bytes();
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
    fn no_pictures_make_no_sheet() {
        assert!(sheet(&[], 4).is_err());
    }
}
