//! What a camera wrote into a photo (Exif): read from the original, and carried over to a picture made of it,
//! as far as the user wants it.
//!
//! A new block with chosen values is written, never the old one changed: a camera's own notes, a small
//! picture of the uncropped photo and anything unknown stay behind.

use std::fs::File;
use std::io::{BufReader, Seek};
use std::path::Path;

use image::codecs::{jpeg::JpegDecoder, png::PngDecoder, tiff::TiffDecoder, webp::WebPDecoder};
use image::{ImageDecoder, ImageFormat, ImageReader};

/// What of it is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraData {
    #[default]
    None,
    /// Camera, lens, exposure and time.
    WithoutPlace,
    /// The place where it was taken, too.
    All,
}

/// More than any camera writes; it has to fit into one segment of a JPEG.
const MAX_BYTES: usize = 60_000;
const MAX_ENTRIES: usize = 256;

const EXIF: u16 = 0x8769;
const GPS: u16 = 0x8825;
/// Maker, model, time, artist and copyright.
const GENERAL: [u16; 5] = [0x010F, 0x0110, 0x0132, 0x013B, 0x8298];
/// Exposure, aperture, sensitivity, times, focal lengths and the lens.
const TAKEN: [u16; 11] = [
    0x829A, 0x829D, 0x8827, 0x9003, 0x9004, 0x9010, 0x9011, 0x920A, 0xA405, 0xA433, 0xA434,
];

/// The Exif block of a picture file. `None` without one, or when it cannot be read.
pub fn camera_data(path: &Path) -> Option<Vec<u8>> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let format = ImageReader::new(&mut file)
        .with_guessed_format()
        .ok()?
        .format()?;
    file.rewind().ok()?;
    let found = match format {
        ImageFormat::Jpeg => JpegDecoder::new(file).ok()?.exif_metadata(),
        ImageFormat::Png => PngDecoder::new(file).ok()?.exif_metadata(),
        ImageFormat::WebP => WebPDecoder::new(file).ok()?.exif_metadata(),
        ImageFormat::Tiff => TiffDecoder::new(file).ok()?.exif_metadata(),
        _ => return None,
    };
    found
        .ok()
        .flatten()
        .filter(|data| data.len() <= 1024 * 1024)
}

/// One value: what kind, how many and its bytes, already in the order that is written.
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    data: Vec<u8>,
}

struct Reader<'a> {
    data: &'a [u8],
    little: bool,
}

impl Reader<'_> {
    fn short(&self, at: usize) -> Option<u16> {
        let bytes: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self.little {
            true => u16::from_le_bytes(bytes),
            false => u16::from_be_bytes(bytes),
        })
    }

    fn long(&self, at: usize) -> Option<u32> {
        let bytes: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(match self.little {
            true => u32::from_le_bytes(bytes),
            false => u32::from_be_bytes(bytes),
        })
    }

    /// The entries of a list that `wanted` takes, and what the list says at `EXIF` and `GPS`.
    fn list(&self, at: usize, wanted: &dyn Fn(u16) -> bool) -> (Vec<Entry>, [Option<u32>; 2]) {
        let (mut entries, mut lists) = (Vec::new(), [None; 2]);
        let count = self.short(at).map_or(0, usize::from).min(MAX_ENTRIES);
        for index in 0..count {
            let at = at + 2 + index * 12;
            let Some(tag) = self.short(at) else {
                break;
            };
            match tag {
                EXIF => lists[0] = self.long(at + 8),
                GPS => lists[1] = self.long(at + 8),
                _ if wanted(tag) => entries.extend(self.entry(tag, at)),
                _ => {}
            }
        }
        (entries, lists)
    }

    fn entry(&self, tag: u16, at: usize) -> Option<Entry> {
        let (kind, count) = (self.short(at + 2)?, self.long(at + 4)?);
        // Bytes of one item, and of the numbers it is made of.
        let (item, number) = match kind {
            1 | 2 | 6 | 7 => (1, 1),
            3 | 8 => (2, 2),
            4 | 9 => (4, 4),
            5 | 10 => (8, 4),
            _ => return None,
        };
        let long = usize::try_from(count).ok()?.checked_mul(item)?;
        if long > MAX_BYTES {
            return None;
        }
        let from = match long <= 4 {
            true => at + 8,
            false => usize::try_from(self.long(at + 8)?).ok()?,
        };
        let mut data = self.data.get(from..from.checked_add(long)?)?.to_vec();
        if !self.little && number > 1 {
            data.chunks_exact_mut(number).for_each(<[u8]>::reverse);
        }
        Some(Entry {
            tag,
            kind,
            count,
            data,
        })
    }
}

/// Writes a list at `at`; its long values follow it.
fn write_list(out: &mut Vec<u8>, mut entries: Vec<Entry>) {
    entries.sort_by_key(|entry| entry.tag);
    entries.dedup_by_key(|entry| entry.tag);
    let mut after = out.len() + 2 + entries.len() * 12 + 4;
    let mut long = Vec::new();
    out.extend((entries.len() as u16).to_le_bytes());
    for entry in entries {
        out.extend(entry.tag.to_le_bytes());
        out.extend(entry.kind.to_le_bytes());
        out.extend(entry.count.to_le_bytes());
        let mut data = entry.data;
        if data.len() <= 4 {
            data.resize(4, 0);
            out.extend(data);
            continue;
        }
        out.extend((after as u32).to_le_bytes());
        data.resize(data.len().next_multiple_of(2), 0);
        after += data.len();
        long.extend(data);
    }
    out.extend([0; 4]);
    out.extend(long);
}

/// A new Exif block with what is wanted of `original`. `None` when that is nothing.
pub fn kept(original: &[u8], what: CameraData) -> Option<Vec<u8>> {
    if what == CameraData::None {
        return None;
    }
    let original = original.strip_prefix(b"Exif\0\0").unwrap_or(original);
    let little = match original.get(..4)? {
        [b'I', b'I', 42, 0] => true,
        [b'M', b'M', 0, 42] => false,
        _ => return None,
    };
    let reader = Reader {
        data: original,
        little,
    };
    let list = |at: Option<u32>, wanted: &dyn Fn(u16) -> bool| {
        let at = at.and_then(|at| usize::try_from(at).ok());
        at.map_or_else(Vec::new, |at| reader.list(at, wanted).0)
    };
    let first = usize::try_from(reader.long(4)?).ok()?;
    let (mut general, [exif, gps]) = reader.list(first, &|tag| GENERAL.contains(&tag));
    let taken = list(exif, &|tag| TAKEN.contains(&tag));
    let place = match what {
        CameraData::All => list(gps, &|tag| tag <= 0x1F),
        _ => Vec::new(),
    };
    if general.is_empty() && taken.is_empty() && place.is_empty() {
        return None;
    }
    // The lists that others are in come first, with room for where the others begin.
    let pointer = |tag| Entry {
        tag,
        kind: 4,
        count: 1,
        data: vec![0; 4],
    };
    let lists: Vec<(u16, Vec<Entry>)> = [(EXIF, taken), (GPS, place)]
        .into_iter()
        .filter(|(_, entries)| !entries.is_empty())
        .collect();
    general.extend(lists.iter().map(|(tag, _)| pointer(*tag)));
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    write_list(&mut out, general);
    for (tag, entries) in lists {
        let begin = (out.len() as u32).to_le_bytes();
        let count = usize::from(u16::from_le_bytes([out[8], out[9]]));
        let slots = out.get_mut(10..10 + count * 12)?;
        let mut slots = slots.as_chunks_mut::<12>().0.iter_mut();
        let slot = slots.find(|slot| slot[..2] == tag.to_le_bytes())?;
        slot[8..12].copy_from_slice(&begin);
        write_list(&mut out, entries);
    }
    (out.len() <= MAX_BYTES).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(tag: u16, words: &str) -> Entry {
        let mut data = words.as_bytes().to_vec();
        data.push(0);
        Entry {
            tag,
            kind: 2,
            count: data.len() as u32,
            data,
        }
    }

    /// As a camera would write it, with notes and an orientation of its own.
    fn original() -> Vec<u8> {
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        let number = |tag, kind, value: u32| Entry {
            tag,
            kind,
            count: 1,
            data: value.to_le_bytes()[..if kind == 3 { 2 } else { 4 }].to_vec(),
        };
        let first = vec![
            text(0x010F, "Maker"),
            number(0x0112, 3, 6),
            number(EXIF, 4, 200),
            number(GPS, 4, 400),
        ];
        write_list(&mut out, first);
        out.resize(200, 0);
        let exposure = Entry {
            tag: 0x829A,
            kind: 5,
            count: 1,
            data: [1u32.to_le_bytes(), 250u32.to_le_bytes()].concat(),
        };
        let notes = text(0x927C, "what only the maker knows");
        write_list(
            &mut out,
            vec![exposure, text(0x9003, "2026:12:26 10:00:00"), notes],
        );
        out.resize(400, 0);
        write_list(
            &mut out,
            vec![text(0x0001, "N"), text(0x001D, "2026:12:26")],
        );
        out
    }

    fn has(data: &[u8], words: &str) -> bool {
        data.windows(words.len())
            .any(|part| part == words.as_bytes())
    }

    #[test]
    fn the_place_is_kept_only_when_it_is_wanted() {
        let original = original();
        assert_eq!(kept(&original, CameraData::None), None);
        let without = kept(&original, CameraData::WithoutPlace).unwrap();
        assert!(has(&without, "Maker") && has(&without, "2026:12:26 10:00:00"));
        assert!(!has(&without, "only the maker"));
        let reader = Reader {
            data: &without,
            little: true,
        };
        let (_, [exif, gps]) = reader.list(8, &|_| true);
        assert!(exif.is_some() && gps.is_none());
        // Its picture is upright already.
        let (all, _) = reader.list(8, &|_| true);
        assert!(all.iter().all(|entry| entry.tag != 0x0112));
        let all = kept(&original, CameraData::All).unwrap();
        let reader = Reader {
            data: &all,
            little: true,
        };
        let (_, [_, gps]) = reader.list(8, &|_| true);
        let (place, _) = reader.list(gps.unwrap() as usize, &|_| true);
        assert_eq!(place.len(), 2);
        // Once more it is the same.
        assert_eq!(kept(&all, CameraData::All).unwrap(), all);
    }

    #[test]
    fn numbers_are_read_in_either_order() {
        // One list with the sensitivity 400 in it, as big-endian.
        let mut big = b"MM\0*\0\0\0\x08".to_vec();
        big.extend([0, 1]);
        big.extend([0x87, 0x69, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26]);
        big.extend([0; 4]);
        big.extend([0, 1]);
        big.extend([0x88, 0x27, 0, 3, 0, 0, 0, 1, 1, 0x90, 0, 0]);
        big.extend([0; 4]);
        let made = kept(&big, CameraData::WithoutPlace).unwrap();
        let reader = Reader {
            data: &made,
            little: true,
        };
        let (_, [exif, _]) = reader.list(8, &|_| true);
        let (taken, _) = reader.list(exif.unwrap() as usize, &|_| true);
        assert_eq!(taken[0].data, 400u16.to_le_bytes());
    }

    #[test]
    fn damaged_data_does_no_harm() {
        let original = original();
        for end in 0..original.len() {
            let _ = kept(&original[..end], CameraData::All);
        }
        for at in 0..original.len() {
            let mut broken = original.clone();
            broken[at] = 0xFF;
            let _ = kept(&broken, CameraData::All);
        }
    }
}
