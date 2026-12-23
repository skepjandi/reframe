#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::{Audio, Frame, MAX_DIMENSION};
use reframe_media::*;
use std::sync::{Arc, Mutex};

fn settings(codec: VideoCodec, container: Container) -> ExportSettings {
    let mut s = ExportSettings::new(96, 64, FrameRate::FPS_30, codec, container);
    s.hardware = HwPolicy::Off;
    s
}

fn part_of(path: &std::path::Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

fn write_clip(path: &std::path::Path, s: &ExportSettings, frames: u32) -> ExportSummary {
    let mut encoder = Encoder::create(path, s).unwrap();
    for i in 0..frames {
        encoder
            .push_video(&pattern_frame(s.width, s.height, i), i64::from(i))
            .unwrap();
    }
    encoder.finish().unwrap()
}

#[test]
fn lossy_exports_round_trip_with_high_quality() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, container, name) in [
        (VideoCodec::H264, Container::Mp4, "a.mp4"),
        (VideoCodec::H264, Container::Mov, "a.mov"),
        (VideoCodec::Vp9, Container::Webm, "a.webm"),
        (VideoCodec::Av1, Container::Mp4, "av1.mp4"),
        (VideoCodec::Av1, Container::Mkv, "av1.mkv"),
        (VideoCodec::Vp9, Container::Mkv, "vp9.mkv"),
    ] {
        let path = dir.path().join(name);
        let mut s = settings(codec, container);
        s.rate_control = RateControl::Crf(12);
        let summary = write_clip(&path, &s, 20);
        assert_eq!((summary.video_frames, summary.audio_samples), (20, 0));
        assert!(summary.size_bytes > 100, "{name}");
        assert_eq!(summary.path, path);
        let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        for i in [0i64, 9, 19] {
            let frame = decoder.frame_at(frame_start(FrameRate::FPS_30, i)).unwrap();
            let quality = psnr(&frame, &pattern_frame(96, 64, i as u32));
            assert!(quality > 32.0, "{name} frame {i}: {quality:.1} dB");
        }
    }
}

#[test]
fn bitrate_mode_hits_a_plausible_size() {
    let noise = |seed: u32| {
        let mut state = seed;
        let data: Vec<u8> = (0..192 * 128 * 4)
            .map(|i| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if i % 4 == 3 { 255 } else { (state >> 24) as u8 }
            })
            .collect();
        Frame::from_rgba(192, 128, data).unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let (low, high) = (dir.path().join("low.mp4"), dir.path().join("high.mp4"));
    let mut s = settings(VideoCodec::H264, Container::Mp4);
    s.width = 192;
    s.height = 128;
    s.rate_control = RateControl::Bitrate(100_000);
    let mut encoder = Encoder::create(&low, &s).unwrap();
    for i in 0..30 {
        encoder.push_video(&noise(i), i64::from(i)).unwrap();
    }
    let small = encoder.finish().unwrap().size_bytes;
    s.rate_control = RateControl::Bitrate(4_000_000);
    let mut encoder = Encoder::create(&high, &s).unwrap();
    for i in 0..30 {
        encoder.push_video(&noise(i), i64::from(i)).unwrap();
    }
    let big = encoder.finish().unwrap().size_bytes;
    assert!(big > small, "{big} should exceed {small}");
}

#[test]
fn crf_orders_file_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let mut sizes = Vec::new();
    for crf in [8u8, 30, 50] {
        let path = dir.path().join(format!("crf{crf}.webm"));
        let mut s = settings(VideoCodec::Vp9, Container::Webm);
        s.rate_control = RateControl::Crf(crf);
        sizes.push(write_clip(&path, &s, 20).size_bytes);
    }
    assert!(sizes[0] > sizes[1] && sizes[1] > sizes[2], "{sizes:?}");
}

#[test]
fn audio_codecs_export_and_decode() {
    let dir = tempfile::tempdir().unwrap();
    let source = sine(48_000, 2, 48_000, 440.0, 0.5);
    for (codec, container, rate, name) in [
        (AudioCodec::Aac, Container::Mp4, 48_000, "aac.mp4"),
        (AudioCodec::Mp3, Container::Mp4, 44_100, "mp3.mp4"),
        (AudioCodec::Opus, Container::Webm, 48_000, "opus.webm"),
        (AudioCodec::Flac, Container::Mkv, 48_000, "flac.mkv"),
        (AudioCodec::Pcm, Container::Mov, 48_000, "pcm.mov"),
        (AudioCodec::Aac, Container::Mov, 48_000, "aac.mov"),
        (AudioCodec::Opus, Container::Mp4, 48_000, "opus.mp4"),
    ] {
        let path = dir.path().join(name);
        let mut s = settings(
            if container == Container::Webm {
                VideoCodec::Vp9
            } else {
                VideoCodec::H264
            },
            container,
        );
        s.audio = Some(AudioExport::new(codec, rate, 2));
        let mut encoder = Encoder::create(&path, &s).unwrap();
        let audio = if rate == 48_000 {
            source.clone()
        } else {
            sine(rate, 2, rate as usize, 440.0, 0.5)
        };
        encoder.push_audio(&audio).unwrap();
        for i in 0..30 {
            encoder
                .push_video(&pattern_frame(96, 64, i), i64::from(i))
                .unwrap();
        }
        let summary = encoder.finish().unwrap();
        assert_eq!(summary.audio_samples, u64::from(rate), "{name}");
        let p = probe(&path).unwrap();
        let a = p.audio.unwrap();
        assert_eq!((a.sample_rate, a.channels), (rate, 2), "{name}");
        assert_close(p.duration.as_secs_f64(), 1.0, 0.1, name);
        let decoded = decode_audio(&path, Ticks(0)..Ticks(705_600_000 / 2), rate, 2).unwrap();
        let energy: f32 =
            decoded.samples().iter().map(|s| s * s).sum::<f32>() / decoded.samples().len() as f32;
        assert!(energy > 0.05, "{name}: energy {energy}");
    }
}

#[test]
fn lossless_audio_round_trips_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let source = sine(48_000, 2, 48_000, 440.0, 0.5);
    for (format, name) in [(AudioFormat::Wav, "x.wav"), (AudioFormat::Flac, "x.flac")] {
        let path = dir.path().join(name);
        let summary =
            export_audio(&path, &source, &AudioFileSettings::new(format, 48_000, 2)).unwrap();
        assert_eq!(summary.audio_samples, 48_000);
        assert_eq!(summary.video_frames, 0);
        let back = decode_audio(&path, Ticks(0)..Ticks(705_600_000), 48_000, 2).unwrap();
        assert_eq!(back.frames(), 48_000, "{name}");
        let worst = back
            .samples()
            .iter()
            .zip(source.samples())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            worst <= 1.0 / 32768.0,
            "{name}: 16-bit quantisation only, worst {worst}"
        );
    }
}

#[test]
fn audio_pushed_in_odd_pieces_is_one_stream() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pieces.wav");
    let whole = sine(44_100, 2, 44_100, 330.0, 0.4);
    let mut encoder =
        Encoder::create_audio(&path, &AudioFileSettings::new(AudioFormat::Wav, 44_100, 2)).unwrap();
    let mut at = 0usize;
    for len in [1usize, 17, 1023, 1024, 1025, 5000, 40_000] {
        let end = (at + len).min(whole.frames());
        let piece =
            Audio::from_interleaved(44_100, 2, whole.samples()[at * 2..end * 2].to_vec()).unwrap();
        encoder.push_audio(&piece).unwrap();
        at = end;
    }
    let rest = Audio::from_interleaved(44_100, 2, whole.samples()[at * 2..].to_vec()).unwrap();
    encoder.push_audio(&rest).unwrap();
    encoder.finish().unwrap();
    let back = decode_audio(&path, Ticks(0)..Ticks(705_600_000), 44_100, 2).unwrap();
    assert_eq!(back.frames(), 44_100);
    let worst = back
        .samples()
        .iter()
        .zip(whole.samples())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(worst <= 1.0 / 32768.0, "{worst}");
}

#[test]
fn mono_and_multichannel_audio_export() {
    let dir = tempfile::tempdir().unwrap();
    for (format, channels, rate, name) in [
        (AudioFormat::Mp3, 1u16, 44_100u32, "mono.mp3"),
        (AudioFormat::Wav, 6, 48_000, "six.wav"),
        (AudioFormat::Flac, 1, 22_050, "mono.flac"),
        (AudioFormat::Ogg, 2, 24_000, "ogg.ogg"),
        (AudioFormat::M4a, 1, 32_000, "mono.m4a"),
    ] {
        let path = dir.path().join(name);
        export_audio(
            &path,
            &sine(rate, channels, rate as usize / 2, 440.0, 0.3),
            &AudioFileSettings::new(format, rate, channels),
        )
        .unwrap();
        let a = probe(&path).unwrap().audio.unwrap();
        // Opus decodes at 48 kHz whatever rate it was encoded at.
        let expected_rate = if format == AudioFormat::Ogg {
            48_000
        } else {
            rate
        };
        assert_eq!(
            (a.sample_rate, a.channels),
            (expected_rate, channels),
            "{name}"
        );
    }
}

#[test]
fn settings_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bad.mp4");
    let base = settings(VideoCodec::H264, Container::Mp4);
    let invalid = |s: &ExportSettings| {
        matches!(
            Encoder::create(&path, s),
            Err(MediaError::InvalidSettings(_))
        )
    };
    let mut s = base.clone();
    s.width = 0;
    assert!(invalid(&s));
    let mut s = base.clone();
    s.height = 0;
    assert!(invalid(&s));
    let mut s = base.clone();
    s.width = 97;
    assert!(invalid(&s), "H.264 needs even sizes");
    let mut s = base.clone();
    (s.codec, s.height) = (VideoCodec::Hevc, 65);
    assert!(invalid(&s), "HEVC needs even sizes");
    let mut s = base.clone();
    s.container = Container::Webm;
    assert!(invalid(&s), "H.264 in WebM");
    let mut s = settings(VideoCodec::Ffv1, Container::Mp4);
    assert!(invalid(&s), "FFV1 in MP4");
    s = settings(VideoCodec::Vp9, Container::Mov);
    assert!(invalid(&s), "VP9 in MOV");
    s = settings(VideoCodec::Av1, Container::Mov);
    assert!(invalid(&s), "AV1 in MOV");
    let mut s = base.clone();
    s.rate_control = RateControl::Bitrate(0);
    assert!(invalid(&s));
    s.rate_control = RateControl::Crf(52);
    assert!(invalid(&s));
    for (container, codec) in [
        (Container::Mp4, AudioCodec::Pcm),
        (Container::Webm, AudioCodec::Aac),
        (Container::Mov, AudioCodec::Flac),
        (Container::Mov, AudioCodec::Opus),
    ] {
        let mut s = settings(
            if container == Container::Webm {
                VideoCodec::Vp9
            } else {
                VideoCodec::H264
            },
            container,
        );
        s.audio = Some(AudioExport::new(codec, 48_000, 2));
        assert!(invalid(&s), "{codec:?} in {container:?}");
    }
    for (codec, rate, channels) in [
        (AudioCodec::Aac, 48_000, 0u16),
        (AudioCodec::Aac, 48_000, 9),
        (AudioCodec::Mp3, 48_000, 3),
        (AudioCodec::Opus, 44_100, 2),
        (AudioCodec::Mp3, 96_000, 2),
        (AudioCodec::Aac, 100, 2),
        (AudioCodec::Flac, 200_000, 2),
    ] {
        let mut s = base.clone();
        s.audio = Some(AudioExport::new(codec, rate, channels));
        assert!(invalid(&s), "{codec:?} {rate} Hz {channels} ch");
    }
    let mut s = base.clone();
    s.audio = Some(AudioExport {
        bitrate: 0,
        ..AudioExport::new(AudioCodec::Aac, 48_000, 2)
    });
    assert!(invalid(&s));
    for container in [Container::Webm, Container::Mov] {
        let mut s = settings(VideoCodec::H264, container);
        s.cover = Some(pattern_frame(8, 8, 0));
        assert!(invalid(&s), "cover pictures need MP4");
    }
    let mut s = base.clone();
    s.width = MAX_DIMENSION + 2;
    assert!(matches!(
        Encoder::create(&path, &s),
        Err(MediaError::TooLarge(..))
    ));
    assert!(
        !path.exists() && !part_of(&path).exists(),
        "invalid settings must leave no file"
    );
    // Audio-only validation.
    let bad_audio = AudioFileSettings::new(AudioFormat::Mp3, 48_000, 3);
    assert!(matches!(
        Encoder::create_audio(&path, &bad_audio),
        Err(MediaError::InvalidSettings(_))
    ));
}

#[test]
fn push_errors_are_typed_and_leave_the_encoder_usable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.mp4");
    let mut s = settings(VideoCodec::H264, Container::Mp4);
    s.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 2));
    let mut encoder = Encoder::create(&path, &s).unwrap();
    assert!(matches!(
        encoder.push_video(&pattern_frame(100, 64, 0), 0),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(matches!(
        encoder.push_video(&pattern_frame(96, 64, 0), -1),
        Err(MediaError::InvalidArgument(_))
    ));
    encoder.push_video(&pattern_frame(96, 64, 0), 5).unwrap();
    assert!(matches!(
        encoder.push_video(&pattern_frame(96, 64, 1), 5),
        Err(MediaError::NonMonotonic { last: 5, got: 5 })
    ));
    assert!(matches!(
        encoder.push_video(&pattern_frame(96, 64, 1), 3),
        Err(MediaError::NonMonotonic { last: 5, got: 3 })
    ));
    encoder.push_video(&pattern_frame(96, 64, 1), 6).unwrap();
    assert!(matches!(
        encoder.push_audio(&sine(44_100, 2, 100, 440.0, 0.5)),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(matches!(
        encoder.push_audio(&sine(48_000, 1, 100, 440.0, 0.5)),
        Err(MediaError::InvalidArgument(_))
    ));
    encoder
        .push_audio(&sine(48_000, 2, 4800, 440.0, 0.5))
        .unwrap();
    assert_eq!(encoder.video_encoder_name(), Some("libopenh264"));
    let summary = encoder.finish().unwrap();
    assert_eq!(summary.video_frames, 2);
    // Audio-only and video-only encoders refuse the other kind.
    let wav = dir.path().join("p.wav");
    let mut audio_only =
        Encoder::create_audio(&wav, &AudioFileSettings::new(AudioFormat::Wav, 48_000, 2)).unwrap();
    assert!(matches!(
        audio_only.push_video(&pattern_frame(96, 64, 0), 0),
        Err(MediaError::InvalidArgument(_))
    ));
    assert_eq!(audio_only.video_encoder_name(), None);
    let silent = dir.path().join("silent.mkv");
    let mut video_only =
        Encoder::create(&silent, &settings(VideoCodec::Ffv1, Container::Mkv)).unwrap();
    assert!(matches!(
        video_only.push_audio(&sine(48_000, 2, 10, 440.0, 0.5)),
        Err(MediaError::InvalidArgument(_))
    ));
}

#[test]
fn finishing_empty_exports_fails_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("empty.mp4");
    let encoder = Encoder::create(&video, &settings(VideoCodec::H264, Container::Mp4)).unwrap();
    assert!(matches!(
        encoder.finish(),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(!video.exists() && !part_of(&video).exists());
    let audio = dir.path().join("empty.wav");
    let encoder =
        Encoder::create_audio(&audio, &AudioFileSettings::new(AudioFormat::Wav, 48_000, 2))
            .unwrap();
    assert!(matches!(
        encoder.finish(),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(!audio.exists() && !part_of(&audio).exists());
}

#[test]
fn the_part_file_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("atomic.mp4");
    std::fs::write(&path, b"previous export").unwrap();
    let s = settings(VideoCodec::H264, Container::Mp4);
    let mut encoder = Encoder::create(&path, &s).unwrap();
    assert!(
        part_of(&path).exists(),
        "the work happens in the .part file"
    );
    encoder.push_video(&pattern_frame(96, 64, 0), 0).unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"previous export",
        "the destination is untouched until finish"
    );
    encoder.finish().unwrap();
    assert!(!part_of(&path).exists());
    assert!(
        probe(&path).is_ok(),
        "the previous file was replaced by the finished export"
    );
}

#[test]
fn dropping_an_unfinished_encoder_removes_the_part_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dropped.mp4");
    {
        let mut encoder =
            Encoder::create(&path, &settings(VideoCodec::H264, Container::Mp4)).unwrap();
        encoder.push_video(&pattern_frame(96, 64, 0), 0).unwrap();
        assert!(part_of(&path).exists());
    }
    assert!(!part_of(&path).exists() && !path.exists());
    let encoder = Encoder::create(&path, &settings(VideoCodec::H264, Container::Mp4)).unwrap();
    encoder.cancel();
    assert!(!part_of(&path).exists() && !path.exists());
}

#[test]
fn cancel_stops_the_export_and_keeps_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cancel.mp4");
    std::fs::write(&path, b"keep me").unwrap();
    let token = CancelToken::new();
    let mut encoder = Encoder::create(&path, &settings(VideoCodec::H264, Container::Mp4))
        .unwrap()
        .with_cancel(token.clone());
    for i in 0..5 {
        encoder
            .push_video(&pattern_frame(96, 64, i), i64::from(i))
            .unwrap();
    }
    token.cancel();
    assert!(matches!(
        encoder.push_video(&pattern_frame(96, 64, 5), 5),
        Err(MediaError::Cancelled)
    ));
    assert!(matches!(
        encoder.push_video(&pattern_frame(96, 64, 6), 6),
        Err(MediaError::Finished)
    ));
    assert!(matches!(
        encoder.push_audio(&sine(48_000, 2, 10, 1.0, 0.1)),
        Err(MediaError::Finished)
    ));
    drop(encoder);
    assert!(!part_of(&path).exists(), ".part removed");
    assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
    // Cancelling right before finish also aborts.
    let token = CancelToken::new();
    let mut encoder = Encoder::create(&path, &settings(VideoCodec::H264, Container::Mp4))
        .unwrap()
        .with_cancel(token.clone());
    encoder.push_video(&pattern_frame(96, 64, 0), 0).unwrap();
    token.cancel();
    assert!(matches!(encoder.finish(), Err(MediaError::Cancelled)));
    assert!(!part_of(&path).exists());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
}

#[test]
fn progress_is_reported_per_frame_and_per_audio_chunk() {
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let mut encoder = Encoder::create(
        dir.path().join("prog.mkv"),
        &settings(VideoCodec::Ffv1, Container::Mkv),
    )
    .unwrap()
    .with_progress(Some(8), move |p| sink.lock().unwrap().push(p));
    for i in 0..8 {
        encoder
            .push_video(&pattern_frame(96, 64, i), i64::from(i))
            .unwrap();
    }
    encoder.finish().unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 8);
    assert_eq!(seen.last().unwrap().fraction(), Some(1.0));
    assert!(seen.windows(2).all(|w| w[0].done < w[1].done));
    let audio_seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&audio_seen);
    let mut encoder = Encoder::create_audio(
        dir.path().join("prog.wav"),
        &AudioFileSettings::new(AudioFormat::Wav, 8000, 1),
    )
    .unwrap()
    .with_progress(None, move |p| sink.lock().unwrap().push(p));
    encoder.push_audio(&sine(8000, 1, 100, 100.0, 0.5)).unwrap();
    encoder.push_audio(&sine(8000, 1, 50, 100.0, 0.5)).unwrap();
    assert_eq!(
        audio_seen
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.done)
            .collect::<Vec<_>>(),
        vec![100, 150]
    );
    assert!(
        audio_seen
            .lock()
            .unwrap()
            .iter()
            .all(|p| p.fraction().is_none())
    );
}

#[test]
fn hardware_policies() {
    let dir = tempfile::tempdir().unwrap();
    let encode = |policy: HwPolicy, codec: VideoCodec| {
        let mut s = settings(codec, Container::Mp4);
        s.hardware = policy;
        Encoder::create(dir.path().join(format!("{policy:?}-{codec:?}.mp4")), &s)
    };
    // Software always works for H.264 and is the OpenH264 build.
    let mut sw = encode(HwPolicy::Off, VideoCodec::H264).unwrap();
    assert_eq!(sw.video_encoder_name(), Some("libopenh264"));
    sw.push_video(&pattern_frame(96, 64, 0), 0).unwrap();
    sw.finish().unwrap();
    // Auto falls back to software where no hardware encoder exists; the file must still decode.
    let mut auto = encode(HwPolicy::Auto, VideoCodec::H264).unwrap();
    for i in 0..10 {
        auto.push_video(&pattern_frame(96, 64, i), i64::from(i))
            .unwrap();
    }
    let summary = auto.finish().unwrap();
    let mut decoder = VideoDecoder::open(&summary.path, DecodeOptions::default()).unwrap();
    assert!(
        psnr(
            &decoder.frame_at(frame_start(FrameRate::FPS_30, 4)).unwrap(),
            &pattern_frame(96, 64, 4)
        ) > 28.0
    );
    // Encoders without a hardware build refuse Required; HEVC has no software encoder.
    assert!(matches!(
        encode(HwPolicy::Required, VideoCodec::Av1),
        Err(MediaError::HardwareUnavailable { .. })
    ));
    assert!(matches!(
        encode(HwPolicy::Required, VideoCodec::Vp9),
        Err(MediaError::HardwareUnavailable { .. })
    ));
    assert!(matches!(
        encode(HwPolicy::Off, VideoCodec::Hevc),
        Err(MediaError::CodecUnavailable { .. })
    ));
}

#[test]
#[ignore = "needs VideoToolbox (macOS hardware encoders); GitHub runners have none. Owner runs: cargo test -p reframe-media --test export -- --ignored"]
fn videotoolbox_policies() {
    let dir = tempfile::tempdir().unwrap();
    let encode = |policy: HwPolicy, codec: VideoCodec| {
        let mut s = settings(codec, Container::Mp4);
        s.hardware = policy;
        Encoder::create(dir.path().join(format!("{policy:?}-{codec:?}.mp4")), &s)
    };
    let mut auto = encode(HwPolicy::Auto, VideoCodec::H264).unwrap();
    assert_eq!(
        auto.video_encoder_name(),
        Some("h264_videotoolbox"),
        "VideoToolbox is the hardware H.264 encoder on macOS"
    );
    for i in 0..10 {
        auto.push_video(&pattern_frame(96, 64, i), i64::from(i))
            .unwrap();
    }
    auto.finish().unwrap();
    let mut hw = encode(HwPolicy::Required, VideoCodec::H264).unwrap();
    assert_eq!(hw.video_encoder_name(), Some("h264_videotoolbox"));
    hw.push_video(&pattern_frame(96, 64, 0), 0).unwrap();
    hw.finish().unwrap();
    let mut hevc = encode(HwPolicy::Auto, VideoCodec::Hevc).unwrap();
    for i in 0..10 {
        hevc.push_video(&pattern_frame(96, 64, i), i64::from(i))
            .unwrap();
    }
    let summary = hevc.finish().unwrap();
    assert_eq!(probe(&summary.path).unwrap().video.unwrap().codec, "hevc");
    let mut decoder = VideoDecoder::open(&summary.path, DecodeOptions::default()).unwrap();
    assert_eq!(
        read_index(&decoder.frame_at(frame_start(FrameRate::FPS_30, 7)).unwrap()),
        7
    );
}

#[test]
fn rotation_and_metadata_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.mp4");
    let mut s = settings(VideoCodec::H264, Container::Mp4);
    s.rotation = Rotation::ThreeQuarter;
    s.title = Some("My cut".to_owned());
    s.cover = Some(pattern_frame(32, 24, 3));
    write_clip(&path, &s, 4);
    let video = probe(&path).unwrap().video.unwrap();
    assert_eq!(
        (video.rotation, video.width, video.height),
        (Rotation::ThreeQuarter, 64, 96)
    );
    if let Some(tool) = ffprobe() {
        let out = std::process::Command::new(tool)
            .args([
                "-v",
                "error",
                "-show_entries",
                "format_tags=title",
                "-of",
                "default=nw=1:nk=1",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "My cut");
    } else {
        eprintln!("SKIP: ffprobe not installed; title tag not checked");
    }
}

#[test]
fn exported_files_are_valid_for_an_independent_decoder() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, container, name, expected) in [
        (VideoCodec::H264, Container::Mp4, "a.mp4", "h264"),
        (VideoCodec::Vp9, Container::Webm, "a.webm", "vp9"),
        (VideoCodec::Av1, Container::Mp4, "a.av1.mp4", "av1"),
        (VideoCodec::Ffv1, Container::Mkv, "a.mkv", "ffv1"),
    ] {
        let path = dir.path().join(name);
        let mut s = settings(codec, container);
        s.audio = Some(AudioExport::new(
            if container == Container::Webm {
                AudioCodec::Opus
            } else {
                AudioCodec::Aac
            },
            48_000,
            2,
        ));
        let mut encoder = Encoder::create(&path, &s).unwrap();
        encoder
            .push_audio(&sine(48_000, 2, 24_000, 440.0, 0.5))
            .unwrap();
        for i in 0..15 {
            encoder
                .push_video(&pattern_frame(96, 64, i), i64::from(i))
                .unwrap();
        }
        encoder.finish().unwrap();
        let Some(oracle) = ffprobe_entries(&path) else {
            return;
        };
        assert_eq!(entries(&oracle, "codec_name")[0], expected, "{name}");
        assert_eq!(entry(&oracle, "width"), Some("96"));
        assert_eq!(entry(&oracle, "height"), Some("64"));
        assert_close(
            entry(&oracle, "duration").unwrap().parse().unwrap(),
            probe(&path).unwrap().duration.as_secs_f64(),
            0.01,
            name,
        );
    }
}

#[test]
fn encoder_handles_a_large_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hd.mp4");
    let mut s = settings(VideoCodec::H264, Container::Mp4);
    (s.width, s.height) = (1280, 720);
    let frame = Frame::filled(1280, 720, [10, 120, 200, 255]).unwrap();
    let mut encoder = Encoder::create(&path, &s).unwrap();
    for i in 0..3 {
        encoder.push_video(&frame, i).unwrap();
    }
    encoder.finish().unwrap();
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    let back = decoder.frame_at(Ticks(0)).unwrap();
    assert!(psnr(&back, &frame) > 35.0);
}

#[test]
fn a_frame_no_encoder_takes_names_the_encoders_and_the_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("huge.mp4");
    let mut s = settings(VideoCodec::H264, Container::Mp4);
    (s.width, s.height) = (16384, 16384);
    match Encoder::create(&path, &s) {
        Err(MediaError::EncoderRefused(message)) => {
            assert!(message.contains("16384x16384"), "{message}");
        }
        other => panic!("expected EncoderRefused, got {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_picture_too_small_for_the_software_encoder_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    for (width, height, fits) in [(14, 64, false), (64, 14, false), (16, 16, true)] {
        let mut settings = ExportSettings::new(
            width,
            height,
            FrameRate::new(30, 1).unwrap(),
            VideoCodec::H264,
            Container::Mp4,
        );
        settings.hardware = HwPolicy::Off;
        match Encoder::create(dir.path().join("small.mp4"), &settings) {
            Ok(_) => assert!(fits, "{width}x{height}"),
            Err(error) => {
                assert!(!fits, "{width}x{height}: {error}");
                assert!(error.to_string().contains("16 pixels"), "{error}");
            }
        }
    }
}
