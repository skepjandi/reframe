#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use reframe_core::time::{FrameRate, Ticks};
use reframe_media::*;

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn probe_describes_an_mp4_with_both_streams() {
    let dir = dir();
    let path = dir.path().join("a.mp4");
    let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
    f.audio = Some((AudioCodec::Aac, 48_000, 2));
    f.write();
    let p = probe(&path).unwrap();
    assert!(p.container.contains("mp4"));
    assert_close(p.duration.as_secs_f64(), 1.0, 0.05, "duration");
    let v = p.video.as_ref().unwrap();
    assert_eq!(
        (v.width, v.height, v.coded_width, v.coded_height),
        (96, 64, 96, 64)
    );
    assert_eq!(v.frame_rate, Some(FrameRate::FPS_30));
    assert_eq!(v.codec, "h264");
    assert_eq!(v.pixel_format, "yuv420p");
    assert_eq!(
        (v.bit_depth, v.has_alpha, v.rotation),
        (8, false, Rotation::None)
    );
    let a = p.audio.as_ref().unwrap();
    assert_eq!(
        (a.sample_rate, a.channels, a.codec.as_str()),
        (48_000, 2, "aac")
    );
    assert_eq!(p.streams.len(), 2);
    assert_eq!(p.streams[0].kind, StreamKind::Video);
    assert_eq!(p.streams[1].kind, StreamKind::Audio);
    assert!(!p.streams[0].attached_picture);
}

#[test]
fn video_and_audio_durations_agree() {
    let dir = dir();
    for (codec, container, audio, name) in [
        (VideoCodec::H264, Container::Mp4, AudioCodec::Aac, "a.mp4"),
        (VideoCodec::Vp9, Container::Webm, AudioCodec::Opus, "b.webm"),
        (VideoCodec::Ffv1, Container::Mkv, AudioCodec::Flac, "c.mkv"),
        (VideoCodec::H264, Container::Mov, AudioCodec::Pcm, "d.mov"),
    ] {
        let path = dir.path().join(name);
        let mut f = VideoFixture::new(&path, codec, container);
        f.frames = 60;
        f.audio = Some((audio, 48_000, 2));
        f.write();
        let p = probe(&path).unwrap();
        assert_close(p.duration.as_secs_f64(), 2.0, 0.08, name);
        let video = p.streams[0].duration.unwrap_or(p.duration);
        let sound = p.streams[1].duration.unwrap_or(p.duration);
        assert_close(video.as_secs_f64(), sound.as_secs_f64(), 0.08, name);
    }
}

#[test]
fn ntsc_frame_rates_are_exact() {
    let dir = dir();
    for (num, den) in [(30_000, 1001), (24_000, 1001), (60_000, 1001)] {
        let path = dir.path().join(format!("{num}.mp4"));
        let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
        f.rate = FrameRate::new(num, den).unwrap();
        f.frames = 20;
        f.write();
        let v = probe(&path).unwrap().video.unwrap();
        assert_eq!(
            v.frame_rate,
            Some(FrameRate::new(num, den).unwrap()),
            "{num}/{den}"
        );
    }
}

#[test]
fn rotation_swaps_the_displayed_size() {
    let dir = dir();
    for (rotation, swapped) in [
        (Rotation::None, false),
        (Rotation::Quarter, true),
        (Rotation::Half, false),
        (Rotation::ThreeQuarter, true),
    ] {
        let path = dir.path().join(format!("r{}.mp4", rotation.degrees()));
        let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
        f.rotation = rotation;
        f.frames = 4;
        f.write();
        let v = probe(&path).unwrap().video.unwrap();
        assert_eq!(v.rotation, rotation);
        assert_eq!((v.coded_width, v.coded_height), (96, 64));
        assert_eq!(
            (v.width, v.height),
            if swapped { (64, 96) } else { (96, 64) }
        );
    }
}

#[test]
fn odd_sizes_and_alpha_are_reported() {
    let dir = dir();
    let path = dir.path().join("odd.mkv");
    let mut f = VideoFixture::new(&path, VideoCodec::Ffv1, Container::Mkv);
    (f.width, f.height, f.frames) = (97, 65, 3);
    f.write();
    let v = probe(&path).unwrap().video.unwrap();
    assert_eq!((v.width, v.height), (97, 65));
    assert!(
        v.has_alpha,
        "FFV1 keeps RGBA, pixel format {}",
        v.pixel_format
    );
}

#[test]
fn audio_only_files_have_no_video() {
    let dir = dir();
    for (format, name) in [
        (AudioFormat::Wav, "a.wav"),
        (AudioFormat::Flac, "a.flac"),
        (AudioFormat::Mp3, "a.mp3"),
        (AudioFormat::M4a, "a.m4a"),
        (AudioFormat::Ogg, "a.ogg"),
    ] {
        let path = dir.path().join(name);
        let settings = AudioFileSettings::new(format, 48_000, 2);
        export_audio(&path, &sine(48_000, 2, 48_000, 440.0, 0.5), &settings).unwrap();
        let p = probe(&path).unwrap();
        assert!(p.video.is_none(), "{name}");
        let a = p.audio.unwrap();
        assert_eq!((a.sample_rate, a.channels), (48_000, 2), "{name}");
        assert_close(p.duration.as_secs_f64(), 1.0, 0.1, name);
    }
}

#[test]
fn variable_frame_rate_has_no_constant_rate() {
    let dir = dir();
    let path = dir.path().join("vfr.mkv");
    let settings = ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::Ffv1, Container::Mkv);
    let mut encoder = Encoder::create(&path, &settings).unwrap();
    // Gaps of 1, 2, 5 and 11 frames: no constant rate fits.
    for (n, index) in [0i64, 1, 3, 8, 19, 20, 22, 27, 38, 39]
        .into_iter()
        .enumerate()
    {
        encoder
            .push_video(&pattern_frame(96, 64, n as u32), index)
            .unwrap();
    }
    encoder.finish().unwrap();
    let v = probe(&path).unwrap().video.unwrap();
    assert_eq!(
        v.frame_rate, None,
        "a VFR stream must not claim a constant rate"
    );
}

#[test]
fn matches_ffprobe() {
    let dir = dir();
    let path = dir.path().join("o.mp4");
    let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
    f.audio = Some((AudioCodec::Aac, 44_100, 2));
    f.write();
    let Some(oracle) = ffprobe_entries(&path) else {
        return;
    };
    let mine = probe(&path).unwrap();
    let v = mine.video.unwrap();
    assert_eq!(entries(&oracle, "codec_name"), vec!["h264", "aac"]);
    assert_eq!(entry(&oracle, "width").unwrap(), v.width.to_string());
    assert_eq!(entry(&oracle, "height").unwrap(), v.height.to_string());
    assert_eq!(entry(&oracle, "sample_rate").unwrap(), "44100");
    assert_eq!(entry(&oracle, "channels").unwrap(), "2");
    assert_close(
        entry(&oracle, "duration").unwrap().parse().unwrap(),
        mine.duration.as_secs_f64(),
        0.001,
        "duration",
    );
}

#[test]
fn the_cover_picture_is_not_the_video() {
    let dir = dir();
    let path = dir.path().join("cover.mp4");
    let mut settings =
        ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    settings.cover = Some(pattern_frame(40, 30, 5));
    settings.title = Some("Title".to_owned());
    let mut encoder = Encoder::create(&path, &settings).unwrap();
    for i in 0..5 {
        encoder
            .push_video(&pattern_frame(96, 64, i), i64::from(i))
            .unwrap();
    }
    encoder.finish().unwrap();
    let p = probe(&path).unwrap();
    assert_eq!(p.streams.iter().filter(|s| s.attached_picture).count(), 1);
    let v = p.video.unwrap();
    assert_eq!((v.width, v.height, v.codec.as_str()), (96, 64, "h264"));
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    assert_eq!(read_index(&decoder.frame_at(Ticks(0)).unwrap()), 0);
}
