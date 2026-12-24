//! Drawing the frames of an export: one thread decodes ahead, several draw, and the caller gets the
//! finished frames in order. Which thread draws a frame never changes it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

use reframe_core::project::Project;
use reframe_core::time::Ticks;

use crate::error::{RenderError, Result};
use crate::renderer::Renderer;

/// Memory for frames that are drawn and not yet encoded.
const WAITING_BYTES: usize = if cfg!(any(target_os = "ios", target_os = "android")) {
    64 << 20
} else {
    256 << 20
};

/// How many threads draw. Drawing itself uses several cores, so more threads only fill the gaps.
/// A phone gets fewer: it would become hot and slow down.
pub(crate) fn default_workers() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let most = if cfg!(any(target_os = "ios", target_os = "android")) {
        2
    } else {
        4
    };
    (cores / 2).clamp(1, most)
}

/// What to draw: `count` frames of `project`, frame `i` as `draw` makes it for `time(i)`.
pub(crate) struct Frames<'a, T> {
    pub renderer: &'a Renderer,
    pub project: &'a Project,
    pub count: u64,
    pub time: &'a (dyn Fn(u64) -> Result<Ticks> + Sync),
    pub draw: &'a (dyn Fn(Ticks) -> Result<T> + Sync),
    /// The size of one drawn frame.
    pub bytes: usize,
    pub workers: usize,
}

enum Drawn<T> {
    New(Result<Arc<T>>),
    /// Nothing moved since the frame before.
    Same,
}

/// Ends the threads when the caller is done, also after an error.
struct Stop<'a>(&'a AtomicBool);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl<T: Send + Sync> Frames<'_, T> {
    /// Calls `each` with every frame in order, on this thread. Stops at the first error, which is
    /// the one of the earliest frame.
    pub fn for_each(&self, mut each: impl FnMut(u64, &T) -> Result<()>) -> Result<()> {
        let room = (WAITING_BYTES / self.bytes.max(1)).clamp(1, self.workers * 2 + 1);
        let stop = AtomicBool::new(false);
        // A frame takes a place before it is decoded and gives it back when it is encoded.
        let (free, places) = sync_channel::<()>(room);
        let (todo, work) = channel::<(u64, Ticks)>();
        let work = Mutex::new(work);
        let (done, results) = channel::<(u64, Drawn<T>)>();
        for _ in 0..room {
            let _ = free.send(());
        }
        std::thread::scope(|scope| {
            let _stop = Stop(&stop);
            let free = free;
            let results = results;
            let stopped = || stop.load(Ordering::Acquire);
            let named = |name: &str| std::thread::Builder::new().name(name.into());
            let drawn = done.clone();
            let ahead = move || {
                let mut before = None;
                for index in 0..self.count {
                    if places.recv().is_err() || stopped() {
                        return;
                    }
                    let time = match (self.time)(index) {
                        Ok(time) => time,
                        Err(error) => {
                            let _ = drawn.send((index, Drawn::New(Err(error))));
                            return;
                        }
                    };
                    let still = before
                        .is_some_and(|before| self.renderer.is_still(self.project, before, time));
                    before = Some(time);
                    if still {
                        let _ = drawn.send((index, Drawn::Same));
                        continue;
                    }
                    self.renderer.decode_for(self.project, time);
                    if todo.send((index, time)).is_err() {
                        return;
                    }
                }
            };
            named("reframe-decode")
                .spawn_scoped(scope, ahead)
                .map_err(RenderError::Thread)?;
            for _ in 0..self.workers {
                let done = done.clone();
                let work = &work;
                let draw = move || {
                    loop {
                        let next = work.lock().unwrap_or_else(PoisonError::into_inner).recv();
                        let Ok((index, time)) = next else { return };
                        if stopped() {
                            return;
                        }
                        let frame = (self.draw)(time).map(Arc::new);
                        if done.send((index, Drawn::New(frame))).is_err() {
                            return;
                        }
                    }
                };
                named("reframe-draw")
                    .spawn_scoped(scope, draw)
                    .map_err(RenderError::Thread)?;
            }
            drop(done);
            let mut waiting = BTreeMap::new();
            let mut last: Option<Arc<T>> = None;
            for index in 0..self.count {
                let drawn = loop {
                    if let Some(drawn) = waiting.remove(&index) {
                        break drawn;
                    }
                    let (other, drawn) = results.recv().map_err(|_| {
                        RenderError::bad_clip(0, "a drawing thread ended before its frame was done")
                    })?;
                    waiting.insert(other, drawn);
                };
                if let Drawn::New(frame) = drawn {
                    last = Some(frame?);
                }
                if let Some(frame) = &last {
                    each(index, frame)?;
                }
                let _ = free.try_send(());
            }
            Ok(())
        })
    }
}
