//! A byte-bounded least-recently-used cache of decoded pictures.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reframe_frame::Frame;
use reframe_media::HdrToSdr;

/// Decoded pictures kept between frames, keyed by file, source time and HDR conversion.
#[derive(Debug)]
pub struct FrameCache {
    map: HashMap<(PathBuf, i64, HdrToSdr), Entry>,
    clock: u64,
    bytes: usize,
    capacity: usize,
    hits: u64,
    misses: u64,
}

#[derive(Debug)]
struct Entry {
    frame: Arc<Frame>,
    used: u64,
}

fn weight(frame: &Frame) -> usize {
    frame.data().len()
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

    pub fn get(&mut self, path: &Path, ticks: i64, mode: HdrToSdr) -> Option<Arc<Frame>> {
        self.clock += 1;
        let clock = self.clock;
        match self.map.get_mut(&(path.to_path_buf(), ticks, mode)) {
            Some(entry) => {
                entry.used = clock;
                self.hits += 1;
                Some(Arc::clone(&entry.frame))
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    /// Whether the picture is here, without counting as a use.
    pub fn contains(&self, path: &Path, ticks: i64, mode: HdrToSdr) -> bool {
        self.map.contains_key(&(path.to_path_buf(), ticks, mode))
    }

    pub fn insert(&mut self, path: PathBuf, ticks: i64, mode: HdrToSdr, frame: Arc<Frame>) {
        self.clock += 1;
        let added = weight(&frame);
        let entry = Entry {
            frame,
            used: self.clock,
        };
        if let Some(old) = self.map.insert((path, ticks, mode), entry) {
            self.bytes -= weight(&old.frame);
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
                self.bytes -= weight(&gone.frame);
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

    const MODE: HdrToSdr = HdrToSdr::Automatic;

    fn frame(v: u8) -> Arc<Frame> {
        Arc::new(Frame::filled(4, 4, [v, v, v, 255]).unwrap())
    }

    fn key(n: &str) -> PathBuf {
        PathBuf::from(n)
    }

    #[test]
    fn stores_and_returns_the_same_picture() {
        let mut c = FrameCache::new(1 << 20);
        assert!(c.is_empty());
        assert!(c.get(&key("a"), 0, MODE).is_none());
        c.insert(key("a"), 0, MODE, frame(7));
        let got = c.get(&key("a"), 0, MODE).unwrap();
        assert_eq!(got.pixel(0, 0), Some([7, 7, 7, 255]));
        assert_eq!((c.len(), c.bytes(), c.hits(), c.misses()), (1, 64, 1, 1));
        assert!(c.get(&key("a"), 1, MODE).is_none());
        assert!(c.get(&key("b"), 0, MODE).is_none());
    }

    #[test]
    fn the_same_file_and_time_under_another_hdr_mode_is_a_separate_picture() {
        let mut c = FrameCache::new(1 << 20);
        c.insert(key("a"), 0, HdrToSdr::Automatic, frame(1));
        assert!(c.get(&key("a"), 0, HdrToSdr::Off).is_none());
        c.insert(key("a"), 0, HdrToSdr::Off, frame(2));
        assert_eq!(c.len(), 2);
        assert_eq!(
            c.get(&key("a"), 0, HdrToSdr::Automatic)
                .unwrap()
                .pixel(0, 0),
            Some([1, 1, 1, 255])
        );
        assert_eq!(
            c.get(&key("a"), 0, HdrToSdr::Off).unwrap().pixel(0, 0),
            Some([2, 2, 2, 255])
        );
    }

    #[test]
    fn evicts_the_least_recently_used_first() {
        let mut c = FrameCache::new(64 * 2);
        c.insert(key("a"), 0, MODE, frame(1));
        c.insert(key("a"), 1, MODE, frame(2));
        assert!(c.get(&key("a"), 0, MODE).is_some());
        c.insert(key("a"), 2, MODE, frame(3));
        assert_eq!(c.len(), 2);
        assert!(
            c.get(&key("a"), 1, MODE).is_none(),
            "the untouched one went"
        );
        assert!(c.get(&key("a"), 0, MODE).is_some());
        assert!(c.get(&key("a"), 2, MODE).is_some());
        assert!(c.bytes() <= 128);
    }

    #[test]
    fn keeps_the_newest_picture_even_over_capacity() {
        let mut c = FrameCache::new(1);
        c.insert(key("a"), 0, MODE, frame(1));
        assert_eq!(c.len(), 1);
        c.insert(key("a"), 1, MODE, frame(2));
        assert_eq!(c.len(), 1);
        assert!(c.get(&key("a"), 1, MODE).is_some());
    }

    #[test]
    fn replacing_a_key_does_not_leak_bytes() {
        let mut c = FrameCache::new(1 << 20);
        c.insert(key("a"), 0, MODE, frame(1));
        c.insert(key("a"), 0, MODE, frame(2));
        assert_eq!((c.len(), c.bytes()), (1, 64));
        assert_eq!(
            c.get(&key("a"), 0, MODE).unwrap().pixel(0, 0),
            Some([2, 2, 2, 255])
        );
        c.clear();
        assert_eq!((c.len(), c.bytes()), (0, 0));
    }
}
