use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{MediaError, Result};

/// Shared flag a long operation polls; cloning shares the flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(MediaError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Work done out of an optionally known total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
}

impl Progress {
    /// 0.0 to 1.0, or `None` when the total is unknown.
    pub fn fraction(self) -> Option<f64> {
        let total = self.total?;
        if total == 0 {
            return Some(1.0);
        }
        Some((self.done as f64 / total as f64).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_the_flag() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        assert!(a.check().is_ok());
        a.cancel();
        assert!(b.is_cancelled());
        assert!(matches!(b.check(), Err(MediaError::Cancelled)));
    }

    #[test]
    fn progress_fraction() {
        assert_eq!(
            Progress {
                done: 1,
                total: Some(4)
            }
            .fraction(),
            Some(0.25)
        );
        assert_eq!(
            Progress {
                done: 9,
                total: Some(4)
            }
            .fraction(),
            Some(1.0)
        );
        assert_eq!(
            Progress {
                done: 0,
                total: Some(0)
            }
            .fraction(),
            Some(1.0)
        );
        assert_eq!(
            Progress {
                done: 3,
                total: None
            }
            .fraction(),
            None
        );
    }
}
