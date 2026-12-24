//! A byte-bounded least-recently-used cache of decoded pictures.

use std::collections::HashMap;
use std::path::PathBuf;

use reframe_frame::{Picture, PictureKind};
use reframe_media::HdrToSdr;

/// Which picture: the file, the source time, the HDR conversion, and how many times smaller than
/// the file it is.
/// Last, the kind of picture.
pub type PictureKey = (PathBuf, i64, HdrToSdr, u32, PictureKind);

/// Decoded pictures kept between frames.
#[derive(Debug)]
pub struct FrameCache {
    map: HashMap<PictureKey, Entry>,
    clock: u64,
    bytes: usize,
    capacity: usize,
    hits: u64,
    misses: u64,
}

#[derive(Debug)]
struct Entry {
    picture: Picture,
    used: u64,
}

impl FrameCache {
    /// A cache that evicts least-recently-used pictures once it holds more than `capacity`
    /// bytes of pixels. It always keeps at least the newest picture.
    pub fn new(capacity: usize) -> FrameCache {
        FrameCache {
            map: HashMap::new(),
            clock: 0,
            bytes: 0,
            capacity,
            hits: 0,
            misses: 0,
        }
    }

    pub fn get(&mut self, key: &PictureKey) -> Option<Picture> {
        self.clock += 1;
        let clock = self.clock;
        match self.map.get_mut(key) {
            Some(entry) => {
                entry.used = clock;
                self.hits += 1;
                Some(entry.picture.clone())
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    /// Whether the picture is here, without counting as a use.
    pub fn contains(&self, key: &PictureKey) -> bool {
        self.map.contains_key(key)
    }

    pub fn insert(&mut self, key: PictureKey, picture: Picture) {
        self.clock += 1;
        let added = picture.bytes();
        let entry = Entry {
            picture,
            used: self.clock,
        };
        if let Some(old) = self.map.insert(key, entry) {
            self.bytes -= old.picture.bytes();
        }
        self.bytes += added;
        while self.bytes > self.capacity && self.map.len() > 1 {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone());
            let Some(key) = oldest else { break };
            if let Some(gone) = self.map.remove(&key) {
                self.bytes -= gone.picture.bytes();
            }
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use reframe_frame::{Frame, PictureSample};

    fn frame(v: u8) -> Picture {
        u8::picture(Arc::new(Frame::filled(4, 4, [v, v, v, 255]).unwrap()))
    }

    fn key(n: &str, ticks: i64) -> PictureKey {
        (
            PathBuf::from(n),
            ticks,
            HdrToSdr::Automatic,
            1,
            PictureKind::Normal,
        )
    }

    fn raw(n: &str) -> PictureKey {
        (PathBuf::from(n), 0, HdrToSdr::Off, 1, PictureKind::Normal)
    }

    #[test]
    fn stores_and_returns_the_same_picture() {
        let mut c = FrameCache::new(1 << 20);
        assert!(c.is_empty());
        assert!(c.get(&key("a", 0)).is_none());
        c.insert(key("a", 0), frame(7));
        let got = c.get(&key("a", 0)).unwrap();
        assert_eq!(u8::of(&got).unwrap().pixel(0, 0), Some([7, 7, 7, 255]));
        assert_eq!((c.len(), c.bytes(), c.hits(), c.misses()), (1, 64, 1, 1));
        assert!(c.get(&key("a", 1)).is_none());
        assert!(c.get(&key("b", 0)).is_none());
    }

    #[test]
    fn another_hdr_mode_or_size_is_a_separate_picture() {
        let mut c = FrameCache::new(1 << 20);
        c.insert(key("a", 0), frame(1));
        assert!(c.get(&raw("a")).is_none());
        c.insert(raw("a"), frame(2));
        assert_eq!(c.len(), 2);
        let half = (
            PathBuf::from("a"),
            0,
            HdrToSdr::Automatic,
            2,
            PictureKind::Normal,
        );
        assert!(c.get(&half).is_none());
        assert_eq!(
            u8::of(&c.get(&key("a", 0)).unwrap()).unwrap().pixel(0, 0),
            Some([1, 1, 1, 255])
        );
        assert_eq!(
            u8::of(&c.get(&raw("a")).unwrap()).unwrap().pixel(0, 0),
            Some([2, 2, 2, 255])
        );
    }

    #[test]
    fn evicts_the_least_recently_used_first() {
        let mut c = FrameCache::new(64 * 2);
        c.insert(key("a", 0), frame(1));
        c.insert(key("a", 1), frame(2));
        assert!(c.get(&key("a", 0)).is_some());
        c.insert(key("a", 2), frame(3));
        assert_eq!(c.len(), 2);
        assert!(c.get(&key("a", 1)).is_none(), "the untouched one went");
        assert!(c.get(&key("a", 0)).is_some());
        assert!(c.get(&key("a", 2)).is_some());
        assert!(c.bytes() <= 128);
    }

    #[test]
    fn keeps_the_newest_picture_even_over_capacity() {
        let mut c = FrameCache::new(1);
        c.insert(key("a", 0), frame(1));
        assert_eq!(c.len(), 1);
        c.insert(key("a", 1), frame(2));
        assert_eq!(c.len(), 1);
        assert!(c.get(&key("a", 1)).is_some());
    }

    #[test]
    fn replacing_a_key_does_not_leak_bytes() {
        let mut c = FrameCache::new(1 << 20);
        c.insert(key("a", 0), frame(1));
        c.insert(key("a", 0), frame(2));
        assert_eq!((c.len(), c.bytes()), (1, 64));
        assert_eq!(
            u8::of(&c.get(&key("a", 0)).unwrap()).unwrap().pixel(0, 0),
            Some([2, 2, 2, 255])
        );
        c.clear();
        assert_eq!((c.len(), c.bytes()), (0, 0));
    }
}
