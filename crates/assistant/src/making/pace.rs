//! How long pictures take on this device, from what the last one took.

use std::fs;
use std::path::Path;
use std::time::Duration;

const FILE: &str = "pace.json";

/// Seconds for so much [`reframe_generate::picture::Order::work`]. `None` before the first picture.
#[expect(clippy::cast_precision_loss)]
pub(super) fn seconds(folder: &Path, work: usize) -> Option<f64> {
    let text = fs::read_to_string(folder.join(FILE)).ok()?;
    let each: f64 = serde_json::from_str(&text).ok()?;
    let seconds = each * work as f64;
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

/// Remembers it. Losing it costs an estimate and nothing else.
#[expect(clippy::cast_precision_loss)]
pub(super) fn keep(folder: &Path, work: usize, took: Duration) {
    let each = took.as_secs_f64() / work.max(1) as f64;
    let _ = fs::write(folder.join(FILE), each.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_work_takes_longer_than_the_last_time() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(seconds(folder.path(), 100), None);
        keep(folder.path(), 1_000, Duration::from_secs(20));
        assert_eq!(seconds(folder.path(), 3_000).map(f64::round), Some(60.0));
        for damaged in ["", "null", "-1", "{}"] {
            fs::write(folder.path().join(FILE), damaged).unwrap();
            assert_eq!(seconds(folder.path(), 100), None, "{damaged}");
        }
    }
}
