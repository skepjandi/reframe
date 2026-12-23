//! Fits the engine's stream to a sound card that cannot play it as it is: another sample rate, one
//! channel, or more than two. Runs in the device callback, so it neither allocates nor locks.

use super::backend::OutputCallback;

/// Source frames fetched at a time; about 3 ms at 48 kHz, so the playback clock stays exact enough.
const BLOCK: usize = 128;

/// Pulls stereo at `from` Hz and hands out `channels` channels at `to` Hz.
pub(super) struct StereoAdapter {
    source: OutputCallback,
    block: [f32; BLOCK * 2],
    /// Next unread frame of `block`.
    next: usize,
    /// The four source frames around the output position, for cubic interpolation.
    window: [[f32; 2]; 4],
    /// Where between `window[1]` and `window[2]` the next output frame lies.
    phase: f64,
    step: f64,
    channels: usize,
}

impl StereoAdapter {
    pub(super) fn new(source: OutputCallback, from: u32, to: u32, channels: u16) -> StereoAdapter {
        StereoAdapter {
            source,
            block: [0.0; BLOCK * 2],
            next: BLOCK,
            window: [[0.0; 2]; 4],
            // Three frames fill the window before the first one is heard.
            phase: 3.0,
            step: f64::from(from) / f64::from(to),
            channels: usize::from(channels.max(1)),
        }
    }

    fn pull(&mut self) -> [f32; 2] {
        if self.next == BLOCK {
            (self.source)(&mut self.block);
            self.next = 0;
        }
        let i = self.next * 2;
        self.next += 1;
        [self.block[i], self.block[i + 1]]
    }

    pub(super) fn fill(&mut self, out: &mut [f32]) {
        for frame in out.chunks_mut(self.channels) {
            while self.phase >= 1.0 {
                self.phase -= 1.0;
                self.window.rotate_left(1);
                self.window[3] = self.pull();
            }
            let t = self.phase as f32;
            self.phase += self.step;
            let [left, right] = [0, 1].map(|c| {
                let [a, b, d, e] = self.window.map(|f| f[c]);
                let slope = (d - a) * 0.5;
                let next_slope = (e - b) * 0.5;
                let curve = 2.0 * (b - d) + slope + next_slope;
                ((curve * t + (3.0 * (d - b) - 2.0 * slope - next_slope)) * t + slope) * t + b
            });
            match frame {
                [mono] => *mono = (left + right) * 0.5,
                [l, r, rest @ ..] => {
                    *l = left;
                    *r = right;
                    rest.fill(0.0);
                }
                [] => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: f64, hz: f64) -> OutputCallback {
        let mut n = 0u64;
        Box::new(move |buf| {
            for frame in buf.as_chunks_mut::<2>().0 {
                let v = (n as f64 / rate * hz * std::f64::consts::TAU).sin() as f32;
                frame.copy_from_slice(&[v, -0.5 * v]);
                n += 1;
            }
        })
    }

    #[test]
    fn keeps_the_pitch_and_level_at_another_rate() {
        for to in [44_100u32, 96_000, 32_000] {
            let mut adapter = StereoAdapter::new(tone(48_000.0, 440.0), 48_000, to, 2);
            let mut out = vec![0.0; to as usize * 2];
            // Devices ask for uneven blocks.
            for part in out.chunks_mut(2 * 333) {
                adapter.fill(part);
            }
            let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
            let rises = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
            let count = rises.count() as i32;
            assert!((count - 440).abs() <= 1, "{to} Hz: {count} periods");
            let peak = left.iter().fold(0.0f32, |p, v| p.max(v.abs()));
            assert!((peak - 1.0).abs() < 0.01, "{to} Hz: peak {peak}");
            for f in out.as_chunks::<2>().0 {
                assert!((f[1] + 0.5 * f[0]).abs() < 1e-4, "right follows left");
            }
        }
    }

    #[test]
    fn maps_stereo_to_the_channels_there_are() {
        let source = || -> OutputCallback {
            Box::new(|buf| {
                buf.as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .for_each(|f| f.copy_from_slice(&[0.8, 0.2]))
            })
        };
        let mut mono = [0.0; 64];
        StereoAdapter::new(source(), 48_000, 48_000, 1).fill(&mut mono);
        assert!(mono[8..].iter().all(|v| (v - 0.5).abs() < 1e-6));
        let mut six = [1.0; 6 * 32];
        StereoAdapter::new(source(), 48_000, 48_000, 6).fill(&mut six);
        for frame in six.as_chunks::<6>().0.iter().skip(4) {
            assert!((frame[0] - 0.8).abs() < 1e-6 && (frame[1] - 0.2).abs() < 1e-6);
            assert_eq!(&frame[2..], [0.0; 4]);
        }
    }
}
