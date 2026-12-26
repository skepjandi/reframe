//! What was drawn before and has not changed.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use reframe_core::graphic::brush::Repair;
use reframe_core::graphic::{Graphic, Node};
use reframe_frame::Frame;
use tiny_skia::Pixmap;

use super::brush::Painted;
use super::photo::Colored;
use crate::pool::BUDGET;

/// Nodes that do not move, and everything else their picture depends on.
#[derive(Debug, Clone, PartialEq)]
pub struct Still {
    pub nodes: Vec<Node>,
    /// The size the graphic is designed for, and the one it is drawn for, in its units.
    pub sizes: [[f64; 2]; 2],
    /// In pixels.
    pub size: (u32, u32),
    /// The files of the pictures in it.
    pub files: Vec<PathBuf>,
}

/// Recently used things up to a number of bytes, the newest first.
pub struct Recent<K, V> {
    items: VecDeque<(K, Arc<V>, usize)>,
    capacity: usize,
}

impl<K, V> Recent<K, V> {
    fn new(capacity: usize) -> Recent<K, V> {
        Recent {
            items: VecDeque::new(),
            capacity,
        }
    }

    pub fn get(&mut self, is: impl Fn(&K) -> bool) -> Option<Arc<V>> {
        let at = self.items.iter().position(|(key, _, _)| is(key))?;
        let item = self.items.remove(at)?;
        let value = Arc::clone(&item.1);
        self.items.push_front(item);
        Some(value)
    }

    /// The same, with what it is known by.
    pub fn get_with(&mut self, is: impl Fn(&K) -> bool) -> Option<(K, Arc<V>)>
    where
        K: Clone,
    {
        let value = self.get(is)?;
        self.items.front().map(|(key, _, _)| (key.clone(), value))
    }

    pub fn put(&mut self, key: K, value: Arc<V>, bytes: usize) {
        self.items.push_front((key, value, bytes));
        let mut held = 0usize;
        let capacity = self.capacity;
        let mut first = true;
        self.items.retain(|(_, _, bytes)| {
            held = held.saturating_add(*bytes);
            std::mem::take(&mut first) || held <= capacity
        });
    }
}

/// A picture file's frame, told apart by where it is in memory, and how many times it was halved.
type Shrunk = (Arc<Frame>, u32);

pub struct Kept {
    /// Whole graphics in which nothing moves.
    pub frames: Recent<(Graphic, Still), Frame>,
    /// Neighbouring nodes that do not move while others do.
    pub layers: Recent<Still, Pixmap>,
    pub images: Recent<Shrunk, Pixmap>,
    /// Pictures with their light and colour changed, and what that is done on.
    pub colored: Recent<Colored, Pixmap>,
    pub grounds: Recent<(Arc<Frame>, u32, bool), Frame>,
    pub repaired: Recent<(Arc<Frame>, Vec<Repair>), Frame>,
    /// Strokes that are done, so that only the newest is drawn while a hand moves.
    pub strokes: Recent<Painted, Vec<u8>>,
}

impl Kept {
    pub fn new() -> Kept {
        let each = BUDGET.picture_bytes / 8;
        Kept {
            frames: Recent::new(each),
            layers: Recent::new(each),
            images: Recent::new(each),
            colored: Recent::new(each),
            grounds: Recent::new(each),
            repaired: Recent::new(each),
            strokes: Recent::new(each),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_used_goes_first_and_the_newest_always_stays() {
        let mut recent = Recent::new(10);
        for i in 0..3 {
            recent.put(i, Arc::new(i), 5);
        }
        assert!(recent.get(|k| *k == 0).is_none());
        assert_eq!(recent.get(|k| *k == 1).as_deref(), Some(&1));
        recent.put(3, Arc::new(3), 5);
        assert!(recent.get(|k| *k == 2).is_none());
        assert!(recent.get(|k| *k == 1).is_some());
        recent.put(4, Arc::new(4), 50);
        assert!(recent.get(|k| *k == 4).is_some());
        assert!(recent.get(|k| *k == 1).is_none());
    }
}
