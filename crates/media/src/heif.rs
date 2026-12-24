//! HEIC photos, as phones take them. Such a file holds the photo as many small HEVC pictures side
//! by side, and beside it a thumbnail and often a gain map, which only an HDR screen needs. The
//! photo itself is the normal picture.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use reframe_frame::Frame;

use crate::error::{MediaError, Result};
use crate::ffi::{Decoder, Input, Packet, RawFrame, Scaler, Still, sys};
use crate::icc::Profile;
use crate::picture::check_size;
use crate::types::{HwPolicy, Rotation};
use crate::video::rotate_frame;

/// The kinds of HEIF file that hold HEVC pictures.
const BRANDS: [&[u8; 4]; 8] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1",
];

pub(crate) fn is_heif(path: &Path) -> bool {
    let mut head = [0; 12];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && &head[4..8] == b"ftyp" && BRANDS.iter().any(|brand| head[8..] == **brand)
}

pub(crate) fn decode(path: &Path) -> Result<Frame> {
    let fail = |message: &str| MediaError::Image(path.to_path_buf(), message.to_owned());
    let mut input = Input::open(path)?;
    let still = input
        .still()
        .ok_or_else(|| fail("it has no main picture"))?;
    let canvas = tiles(&mut input, &still)?.ok_or_else(|| fail("a part of it is missing"))?;
    let shown = crop(&canvas, still.shown).ok_or_else(|| fail("its size is not valid"))?;
    let turned = match still.matrix {
        Some(matrix) => orient(shown, &matrix)?,
        None => shown,
    };
    let profile = match &still.icc {
        Some(icc) => Profile::parse(icc),
        None if still.primaries == sys::AVCOL_PRI_SMPTE432 as i32 => Profile::display_p3(),
        None => None,
    };
    match profile {
        Some(profile) => profile.apply(turned),
        None => Ok(turned),
    }
}

/// The canvas with every tile on it; `None` when one could not be decoded.
fn tiles(input: &mut Input, still: &Still) -> Result<Option<Frame>> {
    let (width, height) = still.canvas;
    check_size(width, height)?;
    let mut canvas = Frame::new(width, height)?;
    let mut places: BTreeMap<usize, Vec<(i32, i32)>> = BTreeMap::new();
    for (stream, place) in &still.tiles {
        places.entry(*stream).or_default().push(*place);
    }
    let mut scaler = Scaler::new()?;
    let mut packet = Packet::new()?;
    while !places.is_empty() && input.read(&mut packet)? {
        let stream = packet.stream_index();
        if let Some(places) = places.remove(&stream) {
            let base = input.describe(stream).map_or((1, 1), |desc| desc.time_base);
            let mut decoder = Decoder::open(input, stream, base, HwPolicy::Off)?;
            decoder.send(Some(&packet))?;
            decoder.send(None)?;
            let mut raw = RawFrame::new()?;
            if !decoder.receive(&mut raw)? {
                return Ok(None);
            }
            check_size(raw.width(), raw.height())?;
            raw.ensure_colorspace(false);
            let mut rgba = RawFrame::video(sys::AV_PIX_FMT_RGBA, raw.width(), raw.height())?;
            rgba.copy_light_tags(&raw);
            scaler.convert(&raw, &mut rgba)?;
            let tile = rgba.to_rgba_frame()?;
            for place in places {
                paste(&mut canvas, &tile, place);
            }
        }
        packet.unref();
    }
    Ok(places.is_empty().then_some(canvas))
}

/// Copies what of `tile` lies on `canvas` when its corner is at `place`.
fn paste(canvas: &mut Frame, tile: &Frame, (left, top): (i32, i32)) {
    let (Ok(left), Ok(top)) = (usize::try_from(left), usize::try_from(top)) else {
        return;
    };
    let (width, stride) = (canvas.width() as usize, canvas.row_bytes());
    let bytes = tile.row_bytes().min(width.saturating_sub(left) * 4);
    let rows = tile.data().chunks_exact(tile.row_bytes());
    let below = canvas.data_mut().chunks_exact_mut(stride).skip(top);
    for (to, from) in below.zip(rows) {
        if bytes > 0 {
            to[left * 4..left * 4 + bytes].copy_from_slice(&from[..bytes]);
        }
    }
}

fn crop(canvas: &Frame, (left, top, width, height): (u32, u32, u32, u32)) -> Option<Frame> {
    let fits = left.checked_add(width)? <= canvas.width()
        && top.checked_add(height)? <= canvas.height()
        && width > 0
        && height > 0;
    if !fits {
        return None;
    }
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    let rows = canvas.data().chunks_exact(canvas.row_bytes());
    for row in rows.skip(top as usize).take(height as usize) {
        data.extend_from_slice(&row[left as usize * 4..(left + width) as usize * 4]);
    }
    Frame::from_rgba(width, height, data).ok()
}

/// Turns and mirrors the picture as its display matrix says.
fn orient(frame: Frame, matrix: &[i32; 9]) -> Result<Frame> {
    let (a, b) = (matrix[0].signum(), matrix[1].signum());
    let (c, d) = (matrix[3].signum(), matrix[4].signum());
    let mirrored = a * d - b * c < 0;
    let frame = if mirrored { mirror(frame) } else { frame };
    // The first row says where the picture's x axis points; mirrored, the other way.
    let x_axis = if mirrored { (-a, -b) } else { (a, b) };
    let rotation = match x_axis {
        (0, -1) => Rotation::Quarter,
        (-1, 0) => Rotation::Half,
        (0, 1) => Rotation::ThreeQuarter,
        _ => Rotation::None,
    };
    rotate_frame(&frame, rotation)
}

fn mirror(mut frame: Frame) -> Frame {
    let stride = frame.row_bytes();
    for row in frame.data_mut().chunks_exact_mut(stride) {
        row.as_chunks_mut::<4>().0.reverse();
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3x2 picture whose pixels are numbered 1 to 6 in red.
    fn numbered() -> Frame {
        let data = (1..=6).flat_map(|n| [n, 0, 0, 255]).collect();
        Frame::from_rgba(3, 2, data).unwrap()
    }

    fn reds(frame: &Frame) -> Vec<u8> {
        frame
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[0])
            .collect()
    }

    #[test]
    fn tiles_are_pasted_and_cut_at_the_edges() {
        let mut canvas = Frame::new(4, 3).unwrap();
        paste(&mut canvas, &numbered(), (2, 1));
        assert_eq!(reds(&canvas), [0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 4, 5]);
        paste(&mut canvas, &numbered(), (9, 9));
        paste(&mut canvas, &numbered(), (-1, 0));
        assert_eq!(reds(&canvas), [0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 4, 5]);
        let part = crop(&canvas, (2, 1, 2, 2)).unwrap();
        assert_eq!(reds(&part), [1, 2, 4, 5]);
        for outside in [(3, 0, 2, 1), (0, 0, 0, 1), (u32::MAX, 0, 2, 1)] {
            assert!(crop(&canvas, outside).is_none());
        }
    }

    #[test]
    fn every_orientation_is_undone() {
        let one = 1 << 16;
        let turned = |a, b, c, d| {
            let matrix = [a, b, 0, c, d, 0, 0, 0, 1 << 30];
            let frame = orient(numbered(), &matrix).unwrap();
            (frame.width(), reds(&frame))
        };
        assert_eq!(turned(one, 0, 0, one), (3, vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(turned(-one, 0, 0, -one), (3, vec![6, 5, 4, 3, 2, 1]));
        // Counter-clockwise by a quarter, and clockwise.
        assert_eq!(turned(0, -one, one, 0), (2, vec![3, 6, 2, 5, 1, 4]));
        assert_eq!(turned(0, one, -one, 0), (2, vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(turned(-one, 0, 0, one), (3, vec![3, 2, 1, 6, 5, 4]));
        assert_eq!(turned(one, 0, 0, -one), (3, vec![4, 5, 6, 1, 2, 3]));
    }
}
