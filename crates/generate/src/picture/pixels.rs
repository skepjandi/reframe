//! Pictures as they go in and come out, and the part of one that is to be made new.

use super::CELL;
use crate::error::{GenerateError, Result};

/// Three bytes for each pixel: red, green, blue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// From red, green, blue and alpha. What is see-through becomes white: the model knows no alpha.
    ///
    /// # Errors
    /// [`GenerateError::Request`] when there are more or fewer bytes than the size says.
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Result<Picture> {
        let (pixels, rest) = rgba.as_chunks::<4>();
        if !rest.is_empty() || Some(pixels.len()) != width.checked_mul(height) {
            return Err(wrong("the picture is not as large as it says"));
        }
        let over_white = |color: u8, alpha: u8| {
            let mixed = u32::from(color) * u32::from(alpha) + 255 * (255 - u32::from(alpha));
            u8::try_from((mixed + 127) / 255).unwrap_or(u8::MAX)
        };
        let rgb = pixels
            .iter()
            .flat_map(|&[r, g, b, a]| [r, g, b].map(|color| over_white(color, a)));
        Ok(Picture {
            width,
            height,
            rgb: rgb.collect(),
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        let pixels = self.width.checked_mul(self.height);
        if pixels.and_then(|pixels| pixels.checked_mul(3)) != Some(self.rgb.len()) {
            return Err(wrong("the picture is not as large as it says"));
        }
        let (short, long) = (self.width.min(self.height), self.width.max(self.height));
        if short < 64 {
            return Err(wrong(
                "a picture to work from needs at least 64 pixels on each side",
            ));
        }
        if long > 8 * short {
            return Err(wrong(
                "a picture to work from may be at most 8 times as long as wide",
            ));
        }
        Ok(())
    }

    /// The size it is read in: at most so many pixels, and sides the model can work with.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub(super) fn size_within(&self, most: usize) -> (usize, usize) {
        let shrink = (most as f64 / (self.width * self.height) as f64)
            .sqrt()
            .min(1.0);
        let side = |side: usize| ((side as f64 * shrink / CELL as f64) as usize).max(1) * CELL;
        (side(self.width), side(self.height))
    }

    /// In another size. Every pixel counts when it gets smaller.
    pub fn scaled(&self, width: usize, height: usize) -> Picture {
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        let mut wide = Vec::with_capacity(width * self.height * 3);
        let across = mixes(self.width, width);
        for row in self.rgb.chunks_exact(3 * self.width) {
            for (first, shares) in &across {
                for color in 0..3 {
                    let from = row[3 * first + color..].iter().step_by(3);
                    wide.push(
                        from.zip(shares)
                            .map(|(&at, by)| f32::from(at) * by)
                            .sum::<f32>(),
                    );
                }
            }
        }
        let mut rgb = Vec::with_capacity(width * height * 3);
        for (first, shares) in mixes(self.height, height) {
            for at in 0..3 * width {
                let from = wide[3 * width * first + at..].iter().step_by(3 * width);
                let mixed = from.zip(&shares).map(|(at, by)| at * by).sum::<f32>();
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                rgb.push(mixed.round().clamp(0.0, 255.0) as u8);
            }
        }
        Picture { width, height, rgb }
    }
}

/// For each new pixel: the first old one it is mixed from, and the share of that and the next ones.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn mixes(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = from as f32 / to as f32;
    let reach = scale.max(1.0);
    let mix = |at: usize| {
        let center = (at as f32 + 0.5) * scale;
        let first = (center - reach).max(0.0) as usize;
        let last = ((center + reach).ceil() as usize).min(from);
        let share = |at: usize| (1.0 - (at as f32 + 0.5 - center).abs() / reach).max(0.0);
        let shares: Vec<f32> = (first..last).map(share).collect();
        let all: f32 = shares.iter().sum();
        (first, shares.iter().map(|share| share / all).collect())
    };
    (0..to).map(mix).collect()
}

/// A picture of which a part is made new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// As large as the order.
    pub picture: Picture,
    /// One byte for each pixel; everything above 0 is made new.
    pub mask: Vec<u8>,
}

impl Gap {
    const MARK: [u8; 3] = [128; 3];
    pub(super) const MARK_NAME: &str = "grey";

    /// What the model looks at besides being held to the known parts; without it, it makes things
    /// up. A hole is painted over. Beyond an edge there is nothing to see: a painted frame would
    /// often be kept as if it belonged to the picture.
    pub(super) fn shown(&self) -> Picture {
        match self.reaches_out().then(|| self.known()).flatten() {
            Some(known) => known,
            None => self.marked(),
        }
    }

    /// The smallest part with everything that is known, unless it is too small to be read.
    fn known(&self) -> Option<Picture> {
        let width = self.picture.width;
        let rows = || self.mask.chunks_exact(width);
        let is_known = |row: &[u8]| row.contains(&0);
        let top = rows().position(is_known)?;
        let bottom = rows().rposition(is_known)? + 1;
        let left = rows()
            .filter_map(|row| row.iter().position(|&at| at == 0))
            .min()?;
        let right = rows()
            .filter_map(|row| row.iter().rposition(|&at| at == 0))
            .max()?
            + 1;
        let lines = self
            .picture
            .rgb
            .chunks_exact(3 * width)
            .take(bottom)
            .skip(top);
        let known = Picture {
            width: right - left,
            height: bottom - top,
            rgb: lines
                .flat_map(|row| &row[3 * left..3 * right])
                .copied()
                .collect(),
        };
        known.check().is_ok().then_some(known)
    }

    fn marked(&self) -> Picture {
        let mut picture = self.picture.clone();
        let (pixels, _) = picture.rgb.as_chunks_mut::<3>();
        for (pixel, _) in pixels
            .iter_mut()
            .zip(&self.mask)
            .filter(|(_, new)| **new > 0)
        {
            *pixel = Gap::MARK;
        }
        picture
    }

    /// The picture goes on beyond its edges. It lies `left` and `top` pixels inside of the new
    /// frame.
    ///
    /// # Errors
    /// [`GenerateError::Request`] when it does not lie inside of the frame.
    pub fn around(
        picture: &Picture,
        (width, height): (usize, usize),
        (left, top): (usize, usize),
    ) -> Result<Gap> {
        picture.check()?;
        let inside =
            |at: usize, side: usize, all: usize| at.checked_add(side).is_some_and(|end| end <= all);
        if !inside(left, picture.width, width) || !inside(top, picture.height, height) {
            return Err(wrong("the picture has to lie inside of the new frame"));
        }
        let mut mask = vec![u8::MAX; width * height];
        let mut rgb = Vec::with_capacity(3 * width * height);
        for row in 0..height {
            // The edge goes on, so that nothing in the frame looks like a border.
            let from = row.clamp(top, top + picture.height - 1) - top;
            let from = &picture.rgb[3 * picture.width * from..][..3 * picture.width];
            for column in 0..width {
                let at = column.clamp(left, left + picture.width - 1) - left;
                rgb.extend_from_slice(&from[3 * at..3 * at + 3]);
            }
            if (top..top + picture.height).contains(&row) {
                mask[width * row + left..][..picture.width].fill(0);
            }
        }
        let picture = Picture { width, height, rgb };
        Ok(Gap { picture, mask })
    }

    /// Whether a whole edge of the frame is new, so that there is more picture and no hole.
    pub(super) fn reaches_out(&self) -> bool {
        let width = self.picture.width;
        let rows = || self.mask.chunks_exact(width);
        let is_new = |row: Option<&[u8]>| row.is_some_and(|row| row.iter().all(|&at| at > 0));
        is_new(rows().next())
            || is_new(rows().next_back())
            || rows().all(|row| row[0] > 0)
            || rows().all(|row| row[width - 1] > 0)
    }

    pub(super) fn check(&self, width: usize, height: usize) -> Result<()> {
        self.picture.check()?;
        if (self.picture.width, self.picture.height) != (width, height) {
            return Err(wrong(
                "the picture with the gap needs the size of the result",
            ));
        }
        if self.mask.len() != width * height {
            return Err(wrong("the mask needs one byte for each pixel"));
        }
        if self.mask.iter().all(|&at| at == 0) {
            return Err(wrong("choose the part that is to be made new"));
        }
        Ok(())
    }

    /// For each cell whether a part of it is new.
    pub(super) fn cells(&self) -> Vec<bool> {
        let (columns, rows) = (self.picture.width / CELL, self.picture.height / CELL);
        let mut cells = vec![false; rows * columns];
        for (at, _) in self.mask.iter().enumerate().filter(|&(_, &new)| new > 0) {
            let (row, column) = (at / self.picture.width, at % self.picture.width);
            cells[row / CELL * columns + column / CELL] = true;
        }
        cells
    }
}

fn wrong(what: &str) -> GenerateError {
    GenerateError::Request(what.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: usize, height: usize, color: [u8; 3]) -> Picture {
        let rgb = color.repeat(width * height);
        Picture { width, height, rgb }
    }

    #[test]
    fn see_through_becomes_white() {
        let rgba = [10, 20, 30, 255, 0, 0, 0, 0, 0, 100, 200, 51];
        let picture = Picture::from_rgba(3, 1, &rgba).unwrap();
        assert_eq!(picture.rgb, [10, 20, 30, 255, 255, 255, 204, 224, 244]);
        assert!(Picture::from_rgba(2, 1, &rgba).is_err());
        assert!(Picture::from_rgba(3, 1, &rgba[1..]).is_err());
    }

    #[test]
    fn scaling_keeps_colors_and_mixes_every_pixel() {
        for (width, height) in [(64, 48), (1000, 700), (333, 512)] {
            let scaled = flat(500, 300, [9, 99, 199]).scaled(width, height);
            assert_eq!(scaled, flat(width, height, [9, 99, 199]));
        }
        // One white column of four must not vanish, as it does when pixels are only picked.
        let rgb = [0, 0, 0, 255]
            .map(|at: u8| [at; 3])
            .as_flattened()
            .repeat(256);
        let stripes = Picture {
            width: 1024,
            height: 1,
            rgb,
        };
        let small = stripes.scaled(128, 1);
        let mean = small.rgb.iter().map(|&at| u32::from(at)).sum::<u32>() / 384;
        assert!((62..=66).contains(&mean), "{mean}");
        assert!(small.rgb[30..350].iter().all(|at| (40..=90).contains(at)));
    }

    #[test]
    fn a_picture_is_read_in_a_size_the_model_can_use() {
        let read = |width, height| flat(width, height, [0; 3]).size_within(1024 * 1024);
        assert_eq!(read(1024, 1024), (1024, 1024));
        assert_eq!(read(100, 70), (96, 64));
        let (width, height) = read(6000, 4000);
        assert!(width * height <= 1024 * 1024 && width % CELL == 0 && height % CELL == 0);
        assert!((width * 4000).abs_diff(height * 6000) < 6000 * 2 * CELL);
    }

    #[test]
    fn a_picture_goes_on_beyond_its_edges() {
        let mut small = flat(64, 64, [50; 3]);
        small.rgb[..3].copy_from_slice(&[1, 2, 3]);
        let gap = Gap::around(&small, (128, 96), (32, 16)).unwrap();
        gap.check(128, 96).unwrap();
        assert_eq!(gap.mask.iter().filter(|&&at| at == 0).count(), 64 * 64);
        assert!(gap.reaches_out());
        assert_eq!(gap.mask[128 * 16 + 32], 0);
        assert_eq!(gap.mask[128 * 16 + 31], 255);
        assert_eq!(gap.picture.rgb[..3], [1, 2, 3]);
        assert_eq!(gap.shown(), small, "the frame is not shown");
        let cells = gap.cells();
        assert_eq!(cells.iter().filter(|&&new| !new).count(), 16);
        assert!(cells[0] && !cells[8 + 2]);
        for (left, top) in [(0, 0), (64, 0), (0, 32), (32, 32)] {
            let gap = Gap::around(&small, (128, 96), (left, top)).unwrap();
            assert!(gap.reaches_out(), "{left} {top}");
        }
        for (left, top) in [(65, 0), (0, 33), (usize::MAX, 0)] {
            assert!(Gap::around(&small, (128, 96), (left, top)).is_err());
        }
    }

    #[test]
    fn a_cell_with_one_new_pixel_is_new() {
        let mut gap = Gap {
            picture: flat(64, 64, [0; 3]),
            mask: vec![0; 64 * 64],
        };
        assert!(gap.check(64, 64).is_err(), "nothing is chosen");
        gap.mask[64 * 17 + 33] = 1;
        gap.check(64, 64).unwrap();
        assert!(!gap.reaches_out());
        let marked = gap.shown().rgb;
        assert_eq!(marked[3 * (64 * 17 + 33)..][..3], Gap::MARK);
        assert_eq!(marked.iter().filter(|&&at| at > 0).count(), 3);
        assert!(gap.check(64, 80).is_err());
        let new: Vec<_> = gap
            .cells()
            .iter()
            .enumerate()
            .filter(|c| *c.1)
            .map(|c| c.0)
            .collect();
        assert_eq!(new, [6]);
    }
}
