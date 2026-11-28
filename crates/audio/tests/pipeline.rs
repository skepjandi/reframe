#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end checks across modules, all hardware-free.

use reframe_audio::loudness::{measure, normalize_to};
use reframe_audio::mixer::{AudioSource, MixConfig, Mixer, mix};
use reframe_audio::peaks::PeakPyramid;
use reframe_audio::playback::{
    NullBackend, NullInput, Player, PlayerConfig, Recorder, RecorderConfig,
    video_frame_for_audio_clock,
};
use reframe_core::{FrameRate, Ticks};
use reframe_frame::Audio;

const R: u32 = 48_000;

fn tone(freq: f32, frames: usize) -> Audio {
    let s: Vec<f32> = (0..frames)
        .flat_map(|i| {
            let v = 0.4 * (std::f32::consts::TAU * freq * i as f32 / R as f32).sin();
            [v, -v]
        })
        .collect();
    Audio::from_interleaved(R, 2, s).unwrap()
}

fn t(n: i64) -> Ticks {
    Ticks::from_samples(R, n).unwrap()
}

fn sources() -> Vec<AudioSource> {
    let mut b = AudioSource::from_audio(tone(660.0, 20_000)).at(t(5_000));
    b.gain_db = -6.0;
    b.pan = -0.5;
    vec![AudioSource::from_audio(tone(220.0, 30_000)), b]
}

#[test]
fn playback_output_equals_the_offline_export() {
    let config = MixConfig::new(R, 2);
    let offline = mix(sources(), config, Ticks::ZERO..t(30_000)).unwrap();

    let dev = NullBackend::new(R, 2).unwrap();
    let player = Player::new(
        Mixer::new(config, sources()).unwrap(),
        Box::new(dev.clone()),
        PlayerConfig {
            ring_frames: 8192,
            block_frames: 700,
        },
    )
    .unwrap();
    player.play().unwrap();
    let mut played = Vec::new();
    while !player.finished() {
        player.pump().unwrap();
        played.extend(dev.run(1000));
    }
    assert_eq!(&played[..offline.samples().len()], offline.samples());
    assert_eq!(player.position(), t(30_000));
}

#[test]
fn audio_clock_drives_the_video_frame() {
    let dev = NullBackend::new(R, 2).unwrap();
    let player = Player::new(
        Mixer::new(MixConfig::new(R, 2), sources()).unwrap(),
        Box::new(dev.clone()),
        PlayerConfig::default(),
    )
    .unwrap();
    player.play().unwrap();
    player.pump().unwrap();
    let rate = FrameRate::new(24, 1).unwrap();
    for _ in 0..6 {
        dev.run(2000);
    }
    // 12000 frames at 48 kHz = 0.25 s = frame 6 at 24 fps.
    assert_eq!(video_frame_for_audio_clock(rate, player.position()), 6);
}

#[test]
fn record_normalize_and_draw_a_voice_over() {
    let dev = NullInput::new(R, 2).unwrap();
    let mut rec = Recorder::start(Box::new(dev.clone()), RecorderConfig::default()).unwrap();
    let source = tone(440.0, R as usize * 3);
    for chunk in source.samples().chunks(960) {
        dev.feed(chunk);
        rec.poll();
    }
    let take = rec.finish().unwrap();
    assert_eq!(take, source);

    let loud = measure(&take).unwrap().integrated_lufs.unwrap();
    let n = normalize_to(&take, -16.0, Some(-1.0)).unwrap();
    assert!(n.measured_lufs > loud - 0.01 && n.measured_lufs < loud + 0.01);
    let after = measure(&n.audio).unwrap().integrated_lufs.unwrap();
    assert!((after + 16.0).abs() < 0.1, "{after}");

    let peaks = PeakPyramid::build(&n.audio, 256).unwrap();
    let back = PeakPyramid::from_bytes(&peaks.to_bytes()).unwrap();
    assert_eq!(peaks, back);
    let draw = back.range(0, n.audio.frames() as u64, 100).unwrap();
    assert_eq!(draw.len(), 100);
    assert!(
        draw.iter()
            .all(|(lo, hi)| lo <= hi && *hi <= 1.0 && *lo >= -1.0)
    );
}
