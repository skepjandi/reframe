//! Fixtures for the integration tests. Every media file is generated here, at test time, with
//! the media crate's own encoder: nothing is checked in and nothing touches the network.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]

use std::path::{Path, PathBuf};

use reframe_core::Canvas;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::project::{Asset, AssetKind, Id, Project, Track};
use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioFileSettings, AudioFormat, Container, Encoder, ExportSettings, HwPolicy, RateControl,
    VideoCodec, export_audio,
};
use reframe_render::{RenderOptions, Renderer};

pub const W: u32 = 64;
pub const H: u32 = 48;

pub fn fps() -> FrameRate {
    FrameRate::new(10, 1).unwrap()
}

/// One frame of the fixture clock: 0.1 s.
pub fn tpf() -> i64 {
    fps().ticks_per_frame().0
}

/// Start time of frame `n` at 10 fps.
pub fn at(n: i64) -> Ticks {
    Ticks(n * tpf())
}

/// A colour for frame `n`: channels are far apart for neighbouring indices, so a lossless (or
/// nearly lossless) decode identifies the frame unambiguously.
pub fn palette(n: u32) -> [u8; 4] {
    [
        ((n * 37) % 200 + 30) as u8,
        ((n * 91) % 200 + 30) as u8,
        ((n * 53) % 200 + 30) as u8,
        255,
    ]
}

/// Which palette entry (below `count`) is closest to `px`.
pub fn index_of(px: [u8; 4], count: u32) -> u32 {
    (0..count)
        .min_by_key(|&n| {
            let p = palette(n);
            (0..3)
                .map(|c| (i32::from(p[c]) - i32::from(px[c])).pow(2))
                .sum::<i32>()
        })
        .unwrap()
}

/// A solid frame of `palette(n)`.
pub fn index_frame(w: u32, h: u32, n: u32) -> Frame {
    Frame::filled(w, h, palette(n)).unwrap()
}

/// `palette(n)` everywhere except a 4x4 marker of `palette(n + 1)` in the top-left corner,
/// which reveals flips and rotations.
pub fn marked_frame(w: u32, h: u32, n: u32) -> Frame {
    let mut f = index_frame(w, h, n);
    for y in 0..4 {
        for x in 0..4 {
            f.set_pixel(x, y, palette(n + 1));
        }
    }
    f
}

/// Writes a lossless FFV1/Matroska video of `frames` pictures made by `make`.
pub fn write_video(
    path: &Path,
    w: u32,
    h: u32,
    rate: FrameRate,
    frames: u32,
    make: impl Fn(u32) -> Frame,
) {
    let mut settings = ExportSettings::new(w, h, rate, VideoCodec::Ffv1, Container::Mkv);
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(0);
    let mut encoder = Encoder::create(path, &settings).unwrap();
    for n in 0..frames {
        encoder.push_video(&make(n), i64::from(n)).unwrap();
    }
    encoder.finish().unwrap();
}

/// A video of solid palette frames with a stereo sine soundtrack as long as the picture.
pub fn write_video_with_audio(
    path: &Path,
    w: u32,
    h: u32,
    rate: FrameRate,
    frames: u32,
    hz: f32,
    amplitude: f32,
) {
    let mut settings = ExportSettings::new(w, h, rate, VideoCodec::Ffv1, Container::Mkv);
    settings.hardware = HwPolicy::Off;
    settings.audio = Some(reframe_media::AudioExport::new(
        reframe_media::AudioCodec::Flac,
        48_000,
        2,
    ));
    let mut encoder = Encoder::create(path, &settings).unwrap();
    let secs = f64::from(frames) / rate.as_f64();
    let n = (secs * 48_000.0).round() as usize;
    encoder
        .push_audio(&sine(48_000, 2, n, hz, amplitude))
        .unwrap();
    for i in 0..frames {
        encoder
            .push_video(&index_frame(w, h, i), i64::from(i))
            .unwrap();
    }
    encoder.finish().unwrap();
}

pub fn sine(rate: u32, channels: u16, frames: usize, hz: f32, amplitude: f32) -> Audio {
    let mut s = Vec::with_capacity(frames * usize::from(channels));
    for i in 0..frames {
        let v = amplitude * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
        for _ in 0..channels {
            s.push(v);
        }
    }
    Audio::from_interleaved(rate, channels, s).unwrap()
}

/// A constant-level stereo signal.
pub fn dc(rate: u32, frames: usize, level: f32) -> Audio {
    Audio::from_interleaved(rate, 2, vec![level; frames * 2]).unwrap()
}

pub fn write_wav(path: &Path, audio: &Audio) {
    let settings = AudioFileSettings::new(AudioFormat::Wav, audio.sample_rate(), audio.channels());
    export_audio(path, audio, &settings).unwrap();
}

pub fn write_png(path: &Path, frame: &Frame) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), frame.width(), frame.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().unwrap();
    w.write_image_data(frame.data()).unwrap();
    w.finish().unwrap();
}

/// A project folder in a temp dir with `media/` ready.
pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub project: Project,
}

impl Fixture {
    pub fn new() -> Fixture {
        Fixture::sized(W, H)
    }

    pub fn sized(w: u32, h: u32) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("media")).unwrap();
        let project = Project::new("Test", Canvas::new(w, h, fps())).unwrap();
        Fixture { dir, project }
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn media(&self, name: &str) -> PathBuf {
        self.dir.path().join("media").join(name)
    }

    /// Registers `media/<name>` as an asset.
    pub fn asset(&mut self, kind: AssetKind, name: &str) -> Id {
        let id = self.project.alloc_id();
        self.project.assets.push(Asset {
            id,
            kind,
            path: format!("media/{name}"),
        });
        id
    }

    /// A lossless video of `frames` palette frames at the canvas size, registered as an asset.
    pub fn video(&mut self, name: &str, frames: u32) -> Id {
        write_video(&self.media(name), W, H, fps(), frames, |n| {
            index_frame(W, H, n)
        });
        self.asset(AssetKind::Video, name)
    }

    /// A video with a custom picture per frame.
    pub fn video_with(
        &mut self,
        name: &str,
        w: u32,
        h: u32,
        frames: u32,
        make: impl Fn(u32) -> Frame,
    ) -> Id {
        write_video(&self.media(name), w, h, fps(), frames, make);
        self.asset(AssetKind::Video, name)
    }

    pub fn image(&mut self, name: &str, frame: &Frame) -> Id {
        write_png(&self.media(name), frame);
        self.asset(AssetKind::Image, name)
    }

    pub fn audio_file(&mut self, name: &str, audio: &Audio) -> Id {
        write_wav(&self.media(name), audio);
        self.asset(AssetKind::Audio, name)
    }

    /// A media clip on the main track, `frames` long starting at frame `start`.
    pub fn main_clip(&mut self, asset: Id, start: i64, frames: i64, trim: i64) -> Id {
        let id = self.project.alloc_id();
        self.project.timeline.main.clips.push(Clip::media(
            id,
            asset,
            at(start),
            at(frames),
            at(trim),
        ));
        id
    }

    /// Adds an overlay track (placed *below* the existing overlays, i.e. at the end of the
    /// vector: `overlay[0]` is the topmost) and returns its id.
    pub fn overlay_track(&mut self) -> Id {
        let id = self.project.alloc_id();
        self.project.timeline.overlay.push(Track {
            id,
            clips: Vec::new(),
        });
        id
    }

    pub fn audio_track(&mut self) -> Id {
        let id = self.project.alloc_id();
        self.project.timeline.audio.push(Track {
            id,
            clips: Vec::new(),
        });
        id
    }

    /// Adds a clip of any kind to a track.
    pub fn clip(&mut self, track: Id, kind: ClipKind, start: i64, frames: i64, trim: i64) -> Id {
        let id = self.project.alloc_id();
        let clip = Clip::new(id, kind, at(start), at(frames), at(trim));
        let (t, _) = self.project.timeline.track_mut(track).unwrap();
        t.clips.push(clip);
        id
    }

    pub fn clip_mut(&mut self, id: Id) -> &mut Clip {
        let loc = self.project.timeline.find_clip(id).unwrap();
        let (t, _) = self.project.timeline.track_mut(loc.track).unwrap();
        &mut t.clips[loc.index]
    }

    /// Panics unless the project is valid (the tests build projects by hand).
    pub fn check(&self) {
        self.project.validate().unwrap();
    }

    /// A software-decode, full-scale renderer, so results are reproducible.
    pub fn renderer(&self) -> Renderer {
        Renderer::new(self.root(), RenderOptions::exact()).unwrap()
    }
}

pub fn px(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    frame.pixel(x, y).unwrap()
}

pub fn assert_px(frame: &Frame, x: u32, y: u32, want: [u8; 4], tol: u8, what: &str) {
    let got = px(frame, x, y);
    let ok = (0..4).all(|c| got[c].abs_diff(want[c]) <= tol);
    assert!(
        ok,
        "{what}: pixel ({x},{y}) is {got:?}, expected {want:?} within {tol}"
    );
}

pub fn psnr(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let mut se = 0.0_f64;
    for (x, y) in a.data().iter().zip(b.data()) {
        let d = f64::from(*x) - f64::from(*y);
        se += d * d;
    }
    let mse = se / a.data().len() as f64;
    if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0_f64 * 255.0 / mse).log10()
    }
}

pub fn max_diff(a: &Frame, b: &Frame) -> u8 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.data()
        .iter()
        .zip(b.data())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

/// RMS of a mono-mixed audio buffer.
pub fn rms(audio: &Audio) -> f64 {
    let s = audio.samples();
    (s.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / s.len().max(1) as f64).sqrt()
}

pub fn peak(audio: &Audio) -> f32 {
    audio.samples().iter().fold(0.0_f32, |m, v| m.max(v.abs()))
}
