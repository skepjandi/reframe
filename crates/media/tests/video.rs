#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::Frame;
use reframe_media::*;

const CLIPS: &[(VideoCodec, Container, &str)] = &[
    (VideoCodec::H264, Container::Mp4, "h264.mp4"),
    (VideoCodec::H264, Container::Mov, "h264.mov"),
    (VideoCodec::Vp9, Container::Webm, "vp9.webm"),
    (VideoCodec::Av1, Container::Mp4, "av1.mp4"),
    (VideoCodec::Ffv1, Container::Mkv, "ffv1.mkv"),
];

fn clip(
    dir: &std::path::Path,
    codec: VideoCodec,
    container: Container,
    name: &str,
    frames: u32,
    rate: FrameRate,
) -> std::path::PathBuf {
    let path = dir.join(name);
    let mut f = VideoFixture::new(&path, codec, container);
    f.frames = frames;
    f.rate = rate;
    f.write();
    path
}

#[test]
fn every_frame_boundary_decodes_the_right_picture() {
    let dir = tempfile::tempdir().unwrap();
    for &(codec, container, name) in CLIPS {
        let path = clip(dir.path(), codec, container, name, 40, FrameRate::FPS_30);
        let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        for i in 0..40i64 {
            let start = frame_start(FrameRate::FPS_30, i);
            let frame = decoder.frame_at(start).unwrap();
            assert_eq!(
                i64::from(read_index(&frame)),
                i,
                "{name}: boundary of frame {i}"
            );
            // Just before the next boundary is still this frame.
            let late = decoder
                .frame_at(Ticks(start.0 + 23_520_000 - 1_000_000))
                .unwrap();
            assert_eq!(i64::from(read_index(&late)), i, "{name}: late in frame {i}");
        }
    }
}

#[test]
fn seeking_backwards_and_randomly_is_accurate_across_key_frames() {
    let dir = tempfile::tempdir().unwrap();
    // 150 frames at 30 fps: the encoder's 2 s group of pictures puts key frames at 0, 60, 120.
    let path = clip(
        dir.path(),
        VideoCodec::H264,
        Container::Mp4,
        "gop.mp4",
        150,
        FrameRate::FPS_30,
    );
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    for i in [
        149i64, 0, 61, 59, 60, 120, 119, 121, 5, 148, 2, 100, 99, 101, 30, 31,
    ] {
        let frame = decoder.frame_at(frame_start(FrameRate::FPS_30, i)).unwrap();
        assert_eq!(i64::from(read_index(&frame)), i, "random access to {i}");
    }
}

#[test]
fn ntsc_frame_boundaries_are_exact() {
    let dir = tempfile::tempdir().unwrap();
    let rate = FrameRate::new(30_000, 1001).unwrap();
    for &(codec, container, name) in CLIPS {
        let path = clip(
            dir.path(),
            codec,
            container,
            &format!("ntsc-{name}"),
            45,
            rate,
        );
        let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        assert_eq!(decoder.info().frame_rate, Some(rate), "{name}");
        for i in [0i64, 1, 2, 29, 30, 31, 44, 17, 3] {
            let frame = decoder.frame_at(frame_start(rate, i)).unwrap();
            assert_eq!(i64::from(read_index(&frame)), i, "{name}: NTSC frame {i}");
        }
    }
}

#[test]
fn sequential_reads_need_one_seek_and_repeats_decode_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = clip(
        dir.path(),
        VideoCodec::Ffv1,
        Container::Mkv,
        "seq.mkv",
        30,
        FrameRate::FPS_30,
    );
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    for i in 0..30 {
        assert_eq!(
            read_index(&decoder.frame_at(frame_start(FrameRate::FPS_30, i)).unwrap()),
            i as u32
        );
    }
    assert_eq!(decoder.counters().seeks, 1);

    let a = decoder.frame_at(Ticks(23_520_000 * 7)).unwrap();
    let before = decoder.counters();
    // A time inside the picture just returned is answered from it: no decoding, no seek.
    let b = decoder.frame_at(Ticks(23_520_000 * 7 + 5)).unwrap();
    assert_eq!(a, b);
    assert_eq!(decoder.counters(), before);

    // The decoder has already read frame 8 to find where frame 7 ends.
    assert!(decoder.continues_to(frame_start(FrameRate::FPS_30, 8)));
    assert!(!decoder.continues_to(frame_start(FrameRate::FPS_30, 0)));
}

#[test]
fn times_outside_the_media_are_errors_or_clamp_to_the_last_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = clip(
        dir.path(),
        VideoCodec::H264,
        Container::Mp4,
        "range.mp4",
        30,
        FrameRate::FPS_30,
    );
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    assert!(matches!(
        decoder.frame_at(Ticks(-1)),
        Err(MediaError::OutOfRange(_))
    ));
    assert!(matches!(
        decoder.frame_at(Ticks(i64::MIN)),
        Err(MediaError::OutOfRange(_))
    ));
    assert!(matches!(
        decoder.frame_at(Ticks(i64::MAX)),
        Err(MediaError::OutOfRange(_))
    ));
    let end = decoder.duration();
    assert!(matches!(
        decoder.frame_at(Ticks(end.0 + 10 * 23_520_000)),
        Err(MediaError::OutOfRange(_))
    ));
    let last = decoder.frame_at(end).unwrap();
    assert_eq!(read_index(&last), 29);
    let near_end = decoder.frame_at(Ticks(end.0 - 1)).unwrap();
    assert_eq!(read_index(&near_end), 29);
}

#[test]
fn frames_iterates_a_range_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = clip(
        dir.path(),
        VideoCodec::Vp9,
        Container::Webm,
        "iter.webm",
        40,
        FrameRate::FPS_30,
    );
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    let per = 23_520_000i64;
    let got: Vec<TimedFrame> = decoder
        .frames(Ticks(10 * per)..Ticks(20 * per))
        .unwrap()
        .map(|f| f.unwrap())
        .collect();
    let indices: Vec<u32> = got.iter().map(|f| read_index(&f.frame)).collect();
    assert_eq!(indices, (10..20).collect::<Vec<u32>>());
    for (n, f) in got.iter().enumerate() {
        assert_close(
            f.time.0 as f64,
            ((10 + n as i64) * per) as f64,
            1_500_000.0,
            "frame time",
        );
    }
    // A range starting mid-frame begins with the frame on screen at that moment.
    let mid: Vec<u32> = decoder
        .frames(Ticks(5 * per + per / 2)..Ticks(8 * per))
        .unwrap()
        .map(|f| read_index(&f.unwrap().frame))
        .collect();
    assert_eq!(mid, vec![5, 6, 7]);
    // The decoder is still usable after an iteration, and continues sequentially.
    assert_eq!(read_index(&decoder.frame_at(Ticks(8 * per)).unwrap()), 8);
    // Ranges reaching past the end stop at the last frame.
    let tail: Vec<u32> = decoder
        .frames(Ticks(38 * per)..Ticks(1_000 * per))
        .unwrap()
        .map(|f| read_index(&f.unwrap().frame))
        .collect();
    assert_eq!(tail, vec![38, 39]);
    assert!(decoder.frames(Ticks(per)..Ticks(per)).is_err());
    assert!(decoder.frames(Ticks(2 * per)..Ticks(per)).is_err());
    assert!(matches!(
        decoder.frames(Ticks(-5)..Ticks(per)),
        Err(MediaError::OutOfRange(_))
    ));
}

#[test]
fn max_dimension_scales_down_and_never_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.mp4");
    let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
    (f.width, f.height, f.frames) = (192, 128, 6);
    f.write();
    let open = |max: Option<u32>| {
        VideoDecoder::open(
            &path,
            DecodeOptions {
                max_dimension: max,
                hardware: HwPolicy::Off,
                ..DecodeOptions::default()
            },
        )
        .unwrap()
    };
    let mut half = open(Some(96));
    assert_eq!(half.output_size(), (96, 64));
    let frame = half.frame_at(Ticks(0)).unwrap();
    assert_eq!((frame.width(), frame.height()), (96, 64));
    let mut tiny = open(Some(1));
    let frame = tiny.frame_at(Ticks(0)).unwrap();
    assert_eq!((frame.width(), frame.height()), (1, 1));
    assert_eq!(open(Some(4096)).output_size(), (192, 128), "never upscaled");
    assert_eq!(open(None).output_size(), (192, 128));
    assert_eq!(open(Some(0)).output_size(), (1, 1));
}

#[test]
fn rotation_is_applied_to_the_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let upright = dir.path().join("upright.mkv");
    let mut f = VideoFixture::new(&upright, VideoCodec::Ffv1, Container::Mkv);
    f.frames = 3;
    f.write();
    let base = VideoDecoder::open(&upright, DecodeOptions::default())
        .unwrap()
        .frame_at(Ticks(0))
        .unwrap();
    // Lossless pixels inside an MP4-less container cannot carry the tag, so rotated H.264 files
    // are compared by similarity instead.
    for rotation in [Rotation::Quarter, Rotation::Half, Rotation::ThreeQuarter] {
        let path = dir.path().join(format!("rot{}.mp4", rotation.degrees()));
        let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
        f.frames = 3;
        f.rotation = rotation;
        f.write();
        let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        let frame = decoder.frame_at(Ticks(0)).unwrap();
        let expected = rotate_frame(&base, rotation).unwrap();
        assert_eq!(
            (frame.width(), frame.height()),
            (expected.width(), expected.height())
        );
        assert_eq!(decoder.output_size(), (expected.width(), expected.height()));
        assert!(
            psnr(&frame, &expected) > 28.0,
            "rotation {rotation:?}: {}",
            psnr(&frame, &expected)
        );
    }
}

#[test]
fn rotate_frame_moves_pixels_counter_clockwise() {
    // 3 wide, 2 tall:  a b c / d e f
    let mut frame = Frame::new(3, 2).unwrap();
    for (i, v) in [10u8, 20, 30, 40, 50, 60].into_iter().enumerate() {
        frame.set_pixel((i % 3) as u32, (i / 3) as u32, [v, 0, 0, 255]);
    }
    let reds = |f: &Frame| f.data().chunks(4).map(|p| p[0]).collect::<Vec<u8>>();
    let none = rotate_frame(&frame, Rotation::None).unwrap();
    assert_eq!(reds(&none), vec![10, 20, 30, 40, 50, 60]);
    let quarter = rotate_frame(&frame, Rotation::Quarter).unwrap();
    assert_eq!((quarter.width(), quarter.height()), (2, 3));
    // Counter-clockwise: the top-right pixel moves to the top-left.
    assert_eq!(reds(&quarter), vec![30, 60, 20, 50, 10, 40]);
    let half = rotate_frame(&frame, Rotation::Half).unwrap();
    assert_eq!(reds(&half), vec![60, 50, 40, 30, 20, 10]);
    let three = rotate_frame(&frame, Rotation::ThreeQuarter).unwrap();
    assert_eq!((three.width(), three.height()), (2, 3));
    assert_eq!(reds(&three), vec![40, 10, 50, 20, 60, 30]);
    // Four quarter turns are the identity.
    let mut turned = frame.clone();
    for _ in 0..4 {
        turned = rotate_frame(&turned, Rotation::Quarter).unwrap();
    }
    assert_eq!(turned, frame);
}

#[test]
fn thumbnail_strip_samples_evenly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strip.mp4");
    let mut f = VideoFixture::new(&path, VideoCodec::H264, Container::Mp4);
    (f.width, f.height, f.frames) = (192, 128, 60);
    f.write();
    let strip = thumbnail_strip(&path, 6, 64).unwrap();
    assert_eq!(strip.len(), 6);
    for (i, thumb) in strip.iter().enumerate() {
        assert_eq!((thumb.width(), thumb.height()), (96, 64));
        // Sample i sits in the middle of the i-th sixth: frame 5 + 10 i.
        let expected = 5 + 10 * i as i64;
        assert_close(
            f64::from(read_index(thumb)),
            expected as f64,
            1.0,
            "thumbnail frame",
        );
    }
    assert_eq!(
        thumbnail_strip(&path, 1, 4000).unwrap()[0].height(),
        128,
        "never upscaled"
    );
    assert!(thumbnail_strip(&path, 0, 64).is_err());
    assert!(thumbnail_strip(&path, 100_000, 64).is_err());
    assert!(thumbnail_strip(&path, 3, 0).is_err());
    assert!(thumbnail_strip(&path, 3, 1_000_000).is_err());
}

#[test]
fn variable_frame_rate_follows_presentation_times() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vfr.mkv");
    let rate = FrameRate::FPS_30;
    let settings = ExportSettings::new(96, 64, rate, VideoCodec::Ffv1, Container::Mkv);
    let mut encoder = Encoder::create(&path, &settings).unwrap();
    let schedule = [0i64, 1, 3, 8, 19, 20, 22, 27, 38, 39];
    for (n, index) in schedule.into_iter().enumerate() {
        encoder
            .push_video(&pattern_frame(96, 64, n as u32), index)
            .unwrap();
    }
    encoder.finish().unwrap();
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    assert_eq!(decoder.info().frame_rate, None);
    for t_index in 0..40i64 {
        // The picture on screen at frame slot t is the last one whose slot is <= t.
        let expected = schedule.iter().rposition(|&s| s <= t_index).unwrap();
        let frame = decoder.frame_at(frame_start(rate, t_index)).unwrap();
        assert_eq!(read_index(&frame) as usize, expected, "slot {t_index}");
    }
    let all: Vec<u32> = decoder
        .frames(Ticks(0)..Ticks(40 * 23_520_000))
        .unwrap()
        .map(|f| read_index(&f.unwrap().frame))
        .collect();
    assert_eq!(all, (0..10).collect::<Vec<u32>>());
}

#[test]
fn lossless_video_round_trips_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lossless.mkv");
    let (w, h) = (97u32, 65u32);
    let settings = ExportSettings::new(w, h, FrameRate::FPS_24, VideoCodec::Ffv1, Container::Mkv);
    let mut sources = Vec::new();
    let mut encoder = Encoder::create(&path, &settings).unwrap();
    for i in 0..5u32 {
        let mut frame = pattern_frame(w, h, i);
        // Non-trivial alpha and noise-like content.
        for y in 0..h {
            for x in 0..w {
                let p = frame.pixel(x, y).unwrap();
                let alpha = ((x * 31 + y * 17 + i) % 256) as u8;
                frame.set_pixel(
                    x,
                    y,
                    [p[0] ^ (x as u8), p[1].wrapping_add(y as u8), p[2], alpha],
                );
            }
        }
        encoder.push_video(&frame, i64::from(i)).unwrap();
        sources.push(frame);
    }
    encoder.finish().unwrap();
    let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
    for (i, source) in sources.iter().enumerate() {
        let frame = decoder
            .frame_at(frame_start(FrameRate::FPS_24, i as i64))
            .unwrap();
        assert_eq!(&frame, source, "frame {i} must survive FFV1 bit-exactly");
    }
}

#[test]
fn lossy_video_stays_close_to_the_source() {
    let dir = tempfile::tempdir().unwrap();
    for &(codec, container, name) in CLIPS.iter().filter(|c| c.0 != VideoCodec::Ffv1) {
        let path = clip(dir.path(), codec, container, name, 12, FrameRate::FPS_30);
        let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        for i in [0i64, 5, 11] {
            let frame = decoder.frame_at(frame_start(FrameRate::FPS_30, i)).unwrap();
            let quality = psnr(&frame, &pattern_frame(96, 64, i as u32));
            assert!(quality > 30.0, "{name} frame {i}: PSNR {quality:.1} dB");
        }
    }
}

#[test]
fn odd_dimensions_decode_at_their_size() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, container, name) in [
        (VideoCodec::Vp9, Container::Webm, "odd.webm"),
        (VideoCodec::Ffv1, Container::Mkv, "odd.mkv"),
        (VideoCodec::Av1, Container::Mp4, "odd.mp4"),
    ] {
        let path = dir.path().join(name);
        let mut f = VideoFixture::new(&path, codec, container);
        (f.width, f.height, f.frames) = (97, 65, 4);
        f.write();
        let mut decoder = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        let frame = decoder.frame_at(frame_start(FrameRate::FPS_30, 2)).unwrap();
        assert_eq!((frame.width(), frame.height()), (97, 65), "{name}");
        assert_eq!(read_index(&frame), 2, "{name}");
    }
}

#[test]
fn hardware_and_software_decoding_agree() {
    let dir = tempfile::tempdir().unwrap();
    let path = clip(
        dir.path(),
        VideoCodec::H264,
        Container::Mp4,
        "hw.mp4",
        30,
        FrameRate::FPS_30,
    );
    let mut software = VideoDecoder::open(
        &path,
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Off,
            ..DecodeOptions::default()
        },
    )
    .unwrap();
    let mut auto = VideoDecoder::open(
        &path,
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Auto,
            ..DecodeOptions::default()
        },
    )
    .unwrap();
    for i in [0i64, 10, 29, 3] {
        let t = frame_start(FrameRate::FPS_30, i);
        let (s, a) = (software.frame_at(t).unwrap(), auto.frame_at(t).unwrap());
        assert_eq!(read_index(&a), i as u32);
        assert!(
            psnr(&s, &a) > 35.0,
            "software vs auto decode of frame {i}: {:.1} dB",
            psnr(&s, &a)
        );
    }
}

#[test]
#[ignore = "needs VideoToolbox (macOS hardware decode); GitHub runners have none. Owner runs: cargo test -p reframe-media --test video -- --ignored"]
fn videotoolbox_decodes_h264_when_required() {
    let dir = tempfile::tempdir().unwrap();
    let path = clip(
        dir.path(),
        VideoCodec::H264,
        Container::Mp4,
        "hw.mp4",
        30,
        FrameRate::FPS_30,
    );
    let mut software = VideoDecoder::open(
        &path,
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Off,
            ..DecodeOptions::default()
        },
    )
    .unwrap();
    let mut hw = VideoDecoder::open(
        &path,
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Required,
            ..DecodeOptions::default()
        },
    )
    .unwrap();
    let t = frame_start(FrameRate::FPS_30, 12);
    let (s, h) = (software.frame_at(t).unwrap(), hw.frame_at(t).unwrap());
    assert!(
        psnr(&s, &h) > 35.0,
        "hardware decode differs: {:.1} dB",
        psnr(&s, &h)
    );
}

#[test]
fn hardware_required_fails_for_codecs_without_a_hardware_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = clip(
        dir.path(),
        VideoCodec::Ffv1,
        Container::Mkv,
        "nohw.mkv",
        3,
        FrameRate::FPS_30,
    );
    let result = VideoDecoder::open(
        &path,
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Required,
            ..DecodeOptions::default()
        },
    )
    .and_then(|mut d| d.frame_at(Ticks(0)));
    assert!(
        matches!(result, Err(MediaError::HardwareUnavailable { .. })),
        "{result:?}"
    );
}

#[test]
fn files_without_video_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tone.wav");
    export_audio(
        &path,
        &sine(48_000, 1, 4800, 440.0, 0.5),
        &AudioFileSettings::new(AudioFormat::Wav, 48_000, 1),
    )
    .unwrap();
    assert!(matches!(
        VideoDecoder::open(&path, DecodeOptions::default()),
        Err(MediaError::NoVideo(_))
    ));
    assert!(matches!(
        thumbnail_strip(&path, 2, 32),
        Err(MediaError::NoVideo(_))
    ));
}
