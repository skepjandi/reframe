//! Whether there is memory left. A device that runs out of it does not only end this program: a
//! computer that swaps everything it has stands still until somebody turns it off.

use std::cell::Cell;
use std::time::{Duration, Instant};

use sysinfo::{MemoryRefreshKind, System};

use crate::error::{GenerateError, Result};

/// What has to stay free for everything else.
const SPARE: u64 = 1 << 30;
/// Asking takes less than a millisecond, and pieces of work take much longer.
const PAUSE: Duration = Duration::from_millis(100);

/// Bytes of the whole device, and those that can be had without swapping. A system that cannot be
/// asked tells nothing: (0, 0).
fn now() -> (u64, u64) {
    let Ok(mut system) = System::new() else {
        return (0, 0);
    };
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
    (system.total_memory(), system.available_memory())
}

/// Bytes that one picture or voice may take on this device. The rest belongs to the system and to
/// what else is open. A system that does not tell how much there is sets no limit.
pub(crate) fn most() -> u64 {
    share(now().0)
}

fn share(all: u64) -> u64 {
    match all {
        0 => u64::MAX,
        all => all / 5 * 3,
    }
}

/// Looks from time to time while something is computed.
#[derive(Default)]
pub(crate) struct Guard(Cell<Option<Instant>>);

impl Guard {
    /// # Errors
    /// [`GenerateError::Memory`] when hardly anything is left.
    pub fn look(&self) -> Result<()> {
        if self.0.get().is_some_and(|last| last.elapsed() < PAUSE) {
            return Ok(());
        }
        self.0.set(Some(Instant::now()));
        let (all, free) = now();
        match all > 0 && free < SPARE {
            true => Err(GenerateError::Memory),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_the_memory_is_left_alone() {
        assert_eq!(share(10_000), 6_000);
        assert_eq!(share(0), u64::MAX);
    }
}
