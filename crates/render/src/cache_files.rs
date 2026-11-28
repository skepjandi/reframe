//! On-disk caches under the project's `cache/` folder. Everything here is disposable: a missing,
//! truncated or inconsistent file is a miss (and is rewritten), and a failure to write is
//! ignored because the data is simply recomputed next time.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use reframe_frame::Frame;
use reframe_media::Peak;

const THUMB_MAGIC: &[u8; 5] = b"RFTH1";
const WAVE_MAGIC: &[u8; 5] = b"RFWF1";
/// Upper bound on what a cache file may claim, so a hostile file cannot force a big allocation.
const MAX_ITEMS: u32 = 1 << 20;
const MAX_SIDE: u32 = 16_384;

/// FNV-1a, 64 bit: a stable, dependency-free key hash (not a security boundary).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// `(size, modified time)` of a file, folded into cache keys so a replaced file misses.
pub fn file_stamp(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(meta) => {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{}:{modified}", meta.len())
        }
        Err(_) => "missing".to_owned(),
    }
}

pub fn cache_path(root: &Path, folder: &str, key: &str, extension: &str) -> PathBuf {
    root.join("cache")
        .join(folder)
        .join(format!("{:016x}.{extension}", fnv1a(key.as_bytes())))
}

fn store(path: &Path, bytes: &[u8]) {
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let part = path.with_extension("part");
    if fs::write(&part, bytes).is_err() || fs::rename(&part, path).is_err() {
        let _ = fs::remove_file(&part);
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub fn write_thumbnails(path: &Path, frames: &[Frame]) {
    let Some(first) = frames.first() else { return };
    let mut out = Vec::with_capacity(17 + frames.len() * first.data().len());
    out.extend_from_slice(THUMB_MAGIC);
    out.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    out.extend_from_slice(&first.width().to_le_bytes());
    out.extend_from_slice(&first.height().to_le_bytes());
    for f in frames {
        if (f.width(), f.height()) != (first.width(), first.height()) {
            return;
        }
        out.extend_from_slice(f.data());
    }
    store(path, &out);
}

/// The cached thumbnails, or `None` for a missing or inconsistent file.
pub fn read_thumbnails(path: &Path, expect_count: usize) -> Option<Vec<Frame>> {
    let bytes = fs::read(path).ok()?;
    if bytes.get(..5)? != THUMB_MAGIC {
        return None;
    }
    let count = u32_at(&bytes, 5)?;
    let (w, h) = (u32_at(&bytes, 9)?, u32_at(&bytes, 13)?);
    if count != expect_count as u32 || count == 0 || count > MAX_ITEMS {
        return None;
    }
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let each = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let expected = 17usize.checked_add(each.checked_mul(count as usize)?)?;
    if bytes.len() != expected {
        return None;
    }
    bytes[17..]
        .chunks_exact(each)
        .map(|c| Frame::from_rgba(w, h, c.to_vec()).ok())
        .collect()
}

pub fn write_peaks(path: &Path, peaks: &[Peak]) {
    let mut out = Vec::with_capacity(9 + peaks.len() * 8);
    out.extend_from_slice(WAVE_MAGIC);
    out.extend_from_slice(&(peaks.len() as u32).to_le_bytes());
    for p in peaks {
        out.extend_from_slice(&p.min.to_le_bytes());
        out.extend_from_slice(&p.max.to_le_bytes());
    }
    store(path, &out);
}

pub fn read_peaks(path: &Path, expect_count: usize) -> Option<Vec<Peak>> {
    let bytes = fs::read(path).ok()?;
    if bytes.get(..5)? != WAVE_MAGIC {
        return None;
    }
    let count = u32_at(&bytes, 5)? as usize;
    if count != expect_count || count > MAX_ITEMS as usize || bytes.len() != 9 + count * 8 {
        return None;
    }
    let f =
        |at: usize| f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let peaks: Vec<Peak> = (0..count)
        .map(|i| Peak {
            min: f(9 + i * 8),
            max: f(13 + i * 8),
        })
        .collect();
    peaks
        .iter()
        .all(|p| p.min.is_finite() && p.max.is_finite())
        .then_some(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn fnv_known_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn thumbnails_round_trip() {
        let dir = tmp();
        let path = dir.path().join("cache/thumbs/a.rfth");
        let frames = vec![
            Frame::filled(3, 2, [1, 2, 3, 4]).unwrap(),
            Frame::filled(3, 2, [9, 8, 7, 6]).unwrap(),
        ];
        write_thumbnails(&path, &frames);
        assert_eq!(read_thumbnails(&path, 2), Some(frames));
        assert!(read_thumbnails(&path, 3).is_none(), "wrong count is a miss");
        assert!(!path.with_extension("part").exists());
    }

    #[test]
    fn corrupt_thumbnail_files_are_misses() {
        let dir = tmp();
        let path = dir.path().join("t.rfth");
        let frames = vec![Frame::filled(2, 2, [1, 1, 1, 1]).unwrap()];
        write_thumbnails(&path, &frames);
        let good = fs::read(&path).unwrap();
        assert!(read_thumbnails(&dir.path().join("none"), 1).is_none());
        for cut in [0, 3, 5, 12, 16, good.len() - 1] {
            fs::write(&path, &good[..cut]).unwrap();
            assert!(read_thumbnails(&path, 1).is_none(), "cut {cut}");
        }
        let mut longer = good.clone();
        longer.push(0);
        fs::write(&path, &longer).unwrap();
        assert!(read_thumbnails(&path, 1).is_none());
        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        fs::write(&path, &bad_magic).unwrap();
        assert!(read_thumbnails(&path, 1).is_none());
        let mut huge = good.clone();
        huge[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&path, &huge).unwrap();
        assert!(read_thumbnails(&path, 1).is_none());
        let mut zero = good.clone();
        zero[13..17].copy_from_slice(&0u32.to_le_bytes());
        fs::write(&path, &zero).unwrap();
        assert!(read_thumbnails(&path, 1).is_none());
        let mut many = good;
        many[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&path, &many).unwrap();
        assert!(read_thumbnails(&path, u32::MAX as usize).is_none());
    }

    #[test]
    fn writing_nothing_or_mixed_sizes_stores_nothing() {
        let dir = tmp();
        let path = dir.path().join("t.rfth");
        write_thumbnails(&path, &[]);
        assert!(!path.exists());
        write_thumbnails(
            &path,
            &[
                Frame::filled(2, 2, [0; 4]).unwrap(),
                Frame::filled(3, 2, [0; 4]).unwrap(),
            ],
        );
        assert!(!path.exists());
    }

    #[test]
    fn peaks_round_trip_and_reject_garbage() {
        let dir = tmp();
        let path = dir.path().join("w/a.rfwf");
        let peaks = vec![
            Peak {
                min: -0.5,
                max: 0.25,
            },
            Peak { min: 0.0, max: 1.0 },
        ];
        write_peaks(&path, &peaks);
        assert_eq!(read_peaks(&path, 2), Some(peaks));
        assert!(read_peaks(&path, 3).is_none());
        let good = fs::read(&path).unwrap();
        for cut in [0, 4, 8, good.len() - 1] {
            fs::write(&path, &good[..cut]).unwrap();
            assert!(read_peaks(&path, 2).is_none(), "cut {cut}");
        }
        let mut nan = good.clone();
        nan[9..13].copy_from_slice(&f32::NAN.to_le_bytes());
        fs::write(&path, &nan).unwrap();
        assert!(read_peaks(&path, 2).is_none());
        let mut bad = good;
        bad[0] = 0;
        fs::write(&path, &bad).unwrap();
        assert!(read_peaks(&path, 2).is_none());
        assert!(read_peaks(&dir.path().join("none"), 1).is_none());
    }

    #[test]
    fn stamps_and_paths_are_stable_and_distinct() {
        let dir = tmp();
        let file = dir.path().join("f");
        assert_eq!(file_stamp(&file), "missing");
        fs::write(&file, b"abc").unwrap();
        let a = file_stamp(&file);
        assert_eq!(a, file_stamp(&file));
        assert!(a.starts_with("3:"));
        fs::write(&file, b"abcd").unwrap();
        assert_ne!(a, file_stamp(&file));
        let p1 = cache_path(dir.path(), "thumbs", "k1", "rfth");
        let p2 = cache_path(dir.path(), "thumbs", "k2", "rfth");
        assert_ne!(p1, p2);
        assert!(p1.starts_with(dir.path().join("cache/thumbs")));
        assert_eq!(p1.extension().and_then(|e| e.to_str()), Some("rfth"));
    }

    #[test]
    fn store_failure_is_silent() {
        let dir = tmp();
        let blocker = dir.path().join("cache");
        fs::write(&blocker, b"a file where the folder should be").unwrap();
        write_peaks(
            &dir.path().join("cache/w/x.rfwf"),
            &[Peak { min: 0.0, max: 0.0 }],
        );
        assert!(blocker.is_file());
    }
}
