//! Audio-master-clock helpers: which video frame to show, and how far two clocks have drifted.

use reframe_core::{FrameRate, Ticks};

/// The video frame index to display while the audio clock reads `audio_position`. Frame `n` is
/// shown from `n / rate` until the next frame starts; positions before zero show frame 0.
pub fn video_frame_for_audio_clock(rate: FrameRate, audio_position: Ticks) -> i64 {
    rate.frame_index(audio_position).max(0)
}

/// One drift observation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftReport {
    /// `reference - audio` for this observation, in ticks (positive: audio is behind).
    pub current: Ticks,
    /// Exponentially smoothed drift in ticks.
    pub smoothed: f64,
    /// Largest `|current|` seen so far.
    pub max_abs: Ticks,
    /// Whether `|smoothed|` is beyond the resync threshold.
    pub exceeded: bool,
}

/// Tracks the difference between the audio clock and a reference clock (the video clock or wall
/// time) so the caller can decide when to resync.
#[derive(Debug, Clone)]
pub struct DriftMonitor {
    threshold: Ticks,
    alpha: f64,
    smoothed: Option<f64>,
    max_abs: i64,
}

impl DriftMonitor {
    /// `threshold`: drift beyond which [`DriftReport::exceeded`] is set. `alpha` in `(0, 1]`: the
    /// weight of each new sample in the smoothed value (1 = no smoothing).
    pub fn new(threshold: Ticks, alpha: f64) -> Option<DriftMonitor> {
        (threshold.0 >= 0 && alpha.is_finite() && alpha > 0.0 && alpha <= 1.0).then_some(
            DriftMonitor {
                threshold,
                alpha,
                smoothed: None,
                max_abs: 0,
            },
        )
    }

    pub fn observe(&mut self, audio: Ticks, reference: Ticks) -> DriftReport {
        let current = reference.0.saturating_sub(audio.0);
        let c = current as f64;
        let smoothed = match self.smoothed {
            None => c,
            Some(s) => s + self.alpha * (c - s),
        };
        self.smoothed = Some(smoothed);
        self.max_abs = self.max_abs.max(current.saturating_abs());
        DriftReport {
            current: Ticks(current),
            smoothed,
            max_abs: Ticks(self.max_abs),
            exceeded: smoothed.abs() > self.threshold.0 as f64,
        }
    }

    pub fn reset(&mut self) {
        self.smoothed = None;
        self.max_abs = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::TICKS_PER_SECOND;

    #[test]
    fn video_frame_follows_the_audio_clock() {
        let r = FrameRate::new(30, 1).unwrap();
        let tpf = r.ticks_per_frame().0;
        assert_eq!(video_frame_for_audio_clock(r, Ticks::ZERO), 0);
        assert_eq!(video_frame_for_audio_clock(r, Ticks(tpf - 1)), 0);
        assert_eq!(video_frame_for_audio_clock(r, Ticks(tpf)), 1);
        assert_eq!(video_frame_for_audio_clock(r, Ticks(TICKS_PER_SECOND)), 30);
        assert_eq!(video_frame_for_audio_clock(r, Ticks(-5 * tpf)), 0);
        let ntsc = FrameRate::new(30_000, 1001).unwrap();
        assert_eq!(
            video_frame_for_audio_clock(ntsc, Ticks(10 * ntsc.ticks_per_frame().0 + 3)),
            10
        );
    }

    #[test]
    fn drift_monitor_reports_and_smooths() {
        assert!(DriftMonitor::new(Ticks(-1), 0.5).is_none());
        assert!(DriftMonitor::new(Ticks(10), 0.0).is_none());
        assert!(DriftMonitor::new(Ticks(10), 1.5).is_none());
        assert!(DriftMonitor::new(Ticks(10), f64::NAN).is_none());
        let mut m = DriftMonitor::new(Ticks(100), 0.5).unwrap();
        let r = m.observe(Ticks(1000), Ticks(1040));
        assert_eq!(
            (r.current, r.smoothed, r.max_abs, r.exceeded),
            (Ticks(40), 40.0, Ticks(40), false)
        );
        let r = m.observe(Ticks(2000), Ticks(2200));
        assert_eq!((r.current, r.smoothed), (Ticks(200), 120.0));
        assert!(r.exceeded);
        let r = m.observe(Ticks(3000), Ticks(2900));
        assert_eq!((r.current, r.max_abs), (Ticks(-100), Ticks(200)));
        m.reset();
        let r = m.observe(Ticks(0), Ticks(1));
        assert_eq!((r.smoothed, r.max_abs), (1.0, Ticks(1)));
        // Extreme values saturate instead of overflowing.
        let r = m.observe(Ticks(i64::MIN), Ticks(i64::MAX));
        assert_eq!(r.current, Ticks(i64::MAX));
    }
}
