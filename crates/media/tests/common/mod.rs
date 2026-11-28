//! Fixture generators shared by the integration tests: every media file is made here, at test
//! time, with the crate's own encoder.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::f32::consts::TAU;
use std::path::Path;

use reframe_core::time::FrameRate;
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioCodec, AudioExport, Container, Encoder, ExportSettings, HwPolicy, VideoCodec,
};

/// Number of bits of the frame counter burned into the top row.
pub const INDEX_BITS: u32 = 12;

/// A picture with a diagonal gradient background and `index` burned into the top row as
/// [`INDEX_BITS`] black/white cells, readable again with [`read_index`] after lossy coding.
pub fn pattern_frame(width: u32, height: u32, index: u32) -> Frame {
    let mut frame = Frame::new(width, height).expect("frame");
    let cell_w = (width / INDEX_BITS).max(1);
    let cell_h = (height / 4).max(1);
    for y in 0..height {
        for x in 0..width {
            let bit = (x / cell_w).min(INDEX_BITS - 1);
            let pixel = if y < cell_h && x < cell_w * INDEX_BITS {
                let on = (index >> bit) & 1 == 1;
                if on {
                    [235, 235, 235, 255]
                } else {
                    [20, 20, 20, 255]
                }
            } else {
                let r = (x * 255 / width.max(1)) as u8;
                let g = (y * 255 / height.max(1)) as u8;
                [r / 2 + 60, g / 2 + 60, 128, 255]
            };
            frame.set_pixel(x, y, pixel);
        }
    }
    frame
}

/// Reads back the counter burned in by [`pattern_frame`].
pub fn read_index(frame: &Frame) -> u32 {
    let cell_w = (frame.width() / INDEX_BITS).max(1);
    let cell_h = (frame.height() / 4).max(1);
    let mut index = 0;
    for bit in 0..INDEX_BITS {
        let x = (bit * cell_w + cell_w / 2).min(frame.width() - 1);
        let y = cell_h / 2;
        let p = frame.pixel(x, y).expect("pixel");
        if u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 3 * 128 {
            index |= 1 << bit;
        }
    }
    index
}

/// A sine tone of `hz` at `amplitude`, identical on every channel.
pub fn sine(sample_rate: u32, channels: u16, frames: usize, hz: f32, amplitude: f32) -> Audio {
    let mut samples = Vec::with_capacity(frames * usize::from(channels));
    for n in 0..frames {
        let v = amplitude * (TAU * hz * n as f32 / sample_rate as f32).sin();
        for _ in 0..channels {
            samples.push(v);
        }
    }
    Audio::from_interleaved(sample_rate, channels, samples).expect("audio")
}

pub struct VideoFixture<'a> {
    pub path: &'a Path,
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub codec: VideoCodec,
    pub container: Container,
    pub frames: u32,
    pub audio: Option<(AudioCodec, u32, u16)>,
    pub rotation: reframe_media::Rotation,
    pub hardware: HwPolicy,
}

impl<'a> VideoFixture<'a> {
    pub fn new(path: &'a Path, codec: VideoCodec, container: Container) -> VideoFixture<'a> {
        VideoFixture {
            path,
            width: 96,
            height: 64,
            rate: FrameRate::FPS_30,
            codec,
            container,
            frames: 30,
            audio: None,
            rotation: reframe_media::Rotation::None,
            hardware: HwPolicy::Off,
        }
    }

    /// Writes the file: `frames` pattern pictures, and a 440 Hz tone as long as the video.
    pub fn write(&self) {
        let mut settings = ExportSettings::new(
            self.width,
            self.height,
            self.rate,
            self.codec,
            self.container,
        );
        settings.hardware = self.hardware;
        settings.rotation = self.rotation;
        settings.rate_control = reframe_media::RateControl::Crf(10);
        settings.audio = self
            .audio
            .map(|(codec, rate, channels)| AudioExport::new(codec, rate, channels));
        let mut encoder = Encoder::create(self.path, &settings).expect("create");
        if let Some((_, rate, channels)) = self.audio {
            let seconds = f64::from(self.frames) / self.rate.as_f64();
            let samples = (seconds * f64::from(rate)).round() as usize;
            encoder
                .push_audio(&sine(rate, channels, samples, 440.0, 0.5))
                .expect("audio");
        }
        for index in 0..self.frames {
            encoder
                .push_video(
                    &pattern_frame(self.width, self.height, index),
                    i64::from(index),
                )
                .expect("frame");
        }
        encoder.finish().expect("finish");
    }
}

pub fn psnr(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let mut squared = 0.0f64;
    let mut count = 0.0f64;
    for (p, q) in a.data().chunks(4).zip(b.data().chunks(4)) {
        for c in 0..3 {
            let d = f64::from(p[c]) - f64::from(q[c]);
            squared += d * d;
            count += 1.0;
        }
    }
    if squared == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0f64 * 255.0 / (squared / count)).log10()
}

/// Path of Homebrew's `ffprobe` when present: a test-only oracle, never linked.
pub fn ffprobe() -> Option<std::path::PathBuf> {
    [
        "/opt/homebrew/bin/ffprobe",
        "/usr/local/bin/ffprobe",
        "/usr/bin/ffprobe",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .find(|p| p.exists())
}

/// `key=value` lines from `ffprobe` for `path`, or `None` (printing why) when the oracle is
/// missing so the calling test can skip.
pub fn ffprobe_entries(path: &Path) -> Option<Vec<(String, String)>> {
    let Some(tool) = ffprobe() else {
        eprintln!("SKIP: ffprobe not installed; the oracle comparison is not run");
        return None;
    };
    let output = std::process::Command::new(tool)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,width,height,sample_rate,channels:format=duration,format_name",
            "-of",
            "default=nw=1",
        ])
        .arg(path)
        .output()
        .expect("run ffprobe");
    assert!(
        output.status.success(),
        "ffprobe rejected {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
            .collect(),
    )
}

pub fn entry<'a>(entries: &'a [(String, String)], key: &str) -> Option<&'a str> {
    entries
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

pub fn entries<'a>(list: &'a [(String, String)], key: &str) -> Vec<&'a str> {
    list.iter()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .collect()
}

/// Ticks of frame `index` at `rate`.
pub fn frame_start(rate: FrameRate, index: i64) -> reframe_core::time::Ticks {
    rate.frame_start(index).expect("frame start")
}

pub fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual} is not within {tolerance} of {expected}"
    );
}
