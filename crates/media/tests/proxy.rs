#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use reframe_core::time::{FrameRate, Ticks};
use reframe_media::*;
use std::sync::{Arc, Mutex};

fn part_of(path: &std::path::Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

fn source(dir: &std::path::Path, frames: u32, rotation: Rotation) -> std::path::PathBuf {
    let path = dir.join("source.mp4");
    let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
    (f.width, f.height, f.frames, f.rotation) = (192, 128, frames, rotation);
    f.write();
    path
}

#[test]
fn proxy_is_smaller_all_intra_and_keeps_every_frame() {
    let dir = tempfile::tempdir().unwrap();
    let src = source(dir.path(), 70, Rotation::None);
    let out = dir.path().join("proxy.mp4");
    let seen = Arc::new(Mutex::new(Vec::<Progress>::new()));
    let sink = Arc::clone(&seen);
    let summary = generate_proxy(&src, &out, 0.5, &CancelToken::new(), move |p| {
        sink.lock().unwrap().push(p)
    })
    .unwrap();
    assert_eq!(summary.video_frames, 70);
    assert!(!part_of(&out).exists());
    let v = probe(&out).unwrap().video.unwrap();
    assert_eq!(
        (v.width, v.height, v.frame_rate),
        (96, 64, Some(FrameRate::FPS_30))
    );
    let mut decoder = VideoDecoder::open(&out, DecodeOptions::default()).unwrap();
    // Random access with no dependence on neighbours: every frame comes back right.
    for i in [69i64, 0, 35, 34, 36, 1, 60, 61] {
        let frame = decoder.frame_at(frame_start(FrameRate::FPS_30, i)).unwrap();
        assert_eq!((frame.width(), frame.height()), (96, 64));
        assert_eq!(i64::from(read_index(&frame)), i, "proxy frame {i}");
    }
    let progress = seen.lock().unwrap();
    assert!(!progress.is_empty());
    assert!(
        progress.windows(2).all(|w| w[0].done <= w[1].done),
        "progress never goes backwards"
    );
    assert_eq!(progress.last().unwrap().fraction(), Some(1.0));
    assert!(progress.iter().all(|p| p.total.is_some()));
}

#[test]
fn every_proxy_packet_is_a_key_frame() {
    let dir = tempfile::tempdir().unwrap();
    let src = source(dir.path(), 40, Rotation::None);
    let out = dir.path().join("proxy.mp4");
    generate_proxy(&src, &out, 0.5, &CancelToken::new(), |_| {}).unwrap();
    let Some(tool) = ffprobe() else {
        eprintln!("SKIP: ffprobe not installed; packet flags not inspected");
        return;
    };
    let output = std::process::Command::new(tool)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=flags",
            "-of",
            "csv=p=0",
        ])
        .arg(&out)
        .output()
        .unwrap();
    let flags: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(flags.len(), 40);
    assert!(
        flags.iter().all(|f| f.starts_with('K')),
        "all-intra means every packet is a key packet: {flags:?}"
    );
}

#[test]
fn rotated_sources_give_upright_proxies() {
    let dir = tempfile::tempdir().unwrap();
    let src = source(dir.path(), 5, Rotation::Quarter);
    let out = dir.path().join("proxy.mp4");
    generate_proxy(&src, &out, 0.5, &CancelToken::new(), |_| {}).unwrap();
    let v = probe(&out).unwrap().video.unwrap();
    assert_eq!((v.width, v.height, v.rotation), (64, 96, Rotation::None));
}

#[test]
fn proxy_scales_round_to_even_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let src = source(dir.path(), 3, Rotation::None);
    for (scale, expected) in [
        (1.0, (192, 128)),
        (0.25, (48, 32)),
        (0.3, (58, 38)),
        // Never smaller than the software encoder takes.
        (0.01, (24, 16)),
    ] {
        let out = dir.path().join(format!("p{scale}.mp4"));
        generate_proxy(&src, &out, scale, &CancelToken::new(), |_| {}).unwrap();
        let v = probe(&out).unwrap().video.unwrap();
        assert_eq!((v.width, v.height), expected, "scale {scale}");
    }
}

#[test]
fn proxy_arguments_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let src = source(dir.path(), 3, Rotation::None);
    let out = dir.path().join("p.mp4");
    for scale in [0.0, -1.0, 1.5, f64::NAN, f64::INFINITY] {
        assert!(
            matches!(
                generate_proxy(&src, &out, scale, &CancelToken::new(), |_| {}),
                Err(MediaError::InvalidArgument(_))
            ),
            "{scale}"
        );
    }
    assert!(matches!(
        generate_proxy(&src, &src, 0.5, &CancelToken::new(), |_| {}),
        Err(MediaError::InvalidArgument(_))
    ));
    let alias = dir.path().join(".").join("source.mp4");
    assert!(matches!(
        generate_proxy(&src, &alias, 0.5, &CancelToken::new(), |_| {}),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(probe(&src).is_ok(), "the source is untouched");
    let wav = dir.path().join("a.wav");
    export_audio(
        &wav,
        &sine(8000, 1, 800, 100.0, 0.5),
        &AudioFileSettings::new(AudioFormat::Wav, 8000, 1),
    )
    .unwrap();
    assert!(matches!(
        generate_proxy(&wav, &out, 0.5, &CancelToken::new(), |_| {}),
        Err(MediaError::NoVideo(_))
    ));
    assert!(matches!(
        generate_proxy(
            dir.path().join("missing.mp4"),
            &out,
            0.5,
            &CancelToken::new(),
            |_| {}
        ),
        Err(MediaError::Open { .. })
    ));
    assert!(!out.exists() && !part_of(&out).exists());
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let src = source(dir.path(), 60, Rotation::None);
    let out = dir.path().join("proxy.mp4");
    // Already cancelled: fails before any work.
    let token = CancelToken::new();
    token.cancel();
    assert!(matches!(
        generate_proxy(&src, &out, 0.5, &token, |_| {}),
        Err(MediaError::Cancelled)
    ));
    assert!(!out.exists() && !part_of(&out).exists());
    // Cancelled from the progress callback half way through.
    let token = CancelToken::new();
    let trigger = token.clone();
    let mut calls = 0;
    let result = generate_proxy(&src, &out, 0.5, &token, move |_| {
        calls += 1;
        if calls == 20 {
            trigger.cancel();
        }
    });
    assert!(matches!(result, Err(MediaError::Cancelled)), "{result:?}");
    assert!(
        !out.exists() && !part_of(&out).exists(),
        "no proxy or .part after a cancel"
    );
}

#[test]
fn variable_rate_sources_keep_their_timing_on_a_30_fps_grid() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("vfr.mkv");
    let settings = ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::Ffv1, Container::Mkv);
    let mut encoder = Encoder::create(&src, &settings).unwrap();
    for (n, index) in [0i64, 1, 3, 8, 19, 20, 22, 27, 38, 39]
        .into_iter()
        .enumerate()
    {
        encoder
            .push_video(&pattern_frame(96, 64, n as u32), index)
            .unwrap();
    }
    encoder.finish().unwrap();
    let out = dir.path().join("proxy.mp4");
    generate_proxy(&src, &out, 1.0, &CancelToken::new(), |_| {}).unwrap();
    let v = probe(&out).unwrap().video.unwrap();
    assert_eq!(v.frame_rate, None, "the gaps between pictures are kept");
    let mut decoder = VideoDecoder::open(&out, DecodeOptions::default()).unwrap();
    assert_eq!(read_index(&decoder.frame_at(Ticks(0)).unwrap()), 0);
    assert_eq!(
        read_index(
            &decoder
                .frame_at(frame_start(FrameRate::FPS_30, 20))
                .unwrap()
        ),
        5
    );
}
