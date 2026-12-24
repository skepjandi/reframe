#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::Frame;
use reframe_media::*;

const MS: i64 = 705_600;

fn part_of(path: &std::path::Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

fn photo(width: u32, height: u32, shift: u32) -> Frame {
    let mut frame = Frame::new(width, height).unwrap();
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
            let r = (127.0 + 127.0 * (fx * 6.0 + shift as f32 * 0.5).sin()) as u8;
            let g = (127.0 + 127.0 * (fy * 5.0 + fx * 2.0).cos()) as u8;
            let b = (255.0 * (fx * fy)) as u8;
            frame.set_pixel(x, y, [r, g, b, 255]);
        }
    }
    frame
}

#[test]
fn gif_round_trips_frames_delays_and_quality() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.gif");
    let mut settings = GifSettings::new(64, 48, FrameRate::FPS_24);
    settings.dither = true;
    let mut encoder = GifEncoder::create(&path, settings).unwrap();
    assert!(part_of(&path).exists());
    let sources: Vec<Frame> = (0..4).map(|i| photo(64, 48, i)).collect();
    for (i, f) in sources.iter().enumerate() {
        encoder.push_frame(f, i as i64).unwrap();
    }
    let summary = encoder.finish().unwrap();
    assert_eq!((summary.video_frames, summary.audio_samples), (4, 0));
    assert!(!part_of(&path).exists());
    let image = ImageSource::open(&path).unwrap();
    assert_eq!(
        (image.width(), image.height(), image.frame_count()),
        (64, 48, 4)
    );
    // 24 fps = 4.17 cs: 4, 4, 4, then the last frame holds one frame (4).
    let delays: Vec<i64> = image.frames().iter().map(|f| f.delay.0 / MS).collect();
    assert_eq!(delays, vec![40, 40, 50, 40]);
    for (decoded, source) in image.frames().iter().zip(&sources) {
        assert!(
            psnr(&decoded.frame, source) > 24.0,
            "{:.1} dB",
            psnr(&decoded.frame, source)
        );
    }
    // GIF has loop info; the container probe agrees it is a 4-frame, 64x48 picture.
    let p = probe(&path).unwrap();
    assert_eq!((p.video.unwrap().width, p.container.as_str()), (64, "gif"));
}

#[test]
fn few_colour_frames_are_lossless_and_transparency_survives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.gif");
    let mut frame = Frame::filled(16, 16, [200, 30, 30, 255]).unwrap();
    for y in 4..8 {
        for x in 4..8 {
            frame.set_pixel(x, y, [0, 0, 0, 0]);
            frame.set_pixel(x + 6, y + 6, [30, 200, 30, 255]);
        }
    }
    let mut encoder =
        GifEncoder::create(&path, GifSettings::new(16, 16, FrameRate::FPS_30)).unwrap();
    encoder.push_frame(&frame, 0).unwrap();
    let background = Frame::filled(16, 16, [10, 10, 200, 255]).unwrap();
    encoder.push_frame(&background, 1).unwrap();
    encoder.finish().unwrap();
    let image = ImageSource::open(&path).unwrap();
    let first = &image.frames()[0].frame;
    for y in 0..16 {
        for x in 0..16 {
            let (got, want) = (first.pixel(x, y).unwrap(), frame.pixel(x, y).unwrap());
            if want[3] == 0 {
                assert_eq!(got[3], 0, "({x},{y}) stays transparent");
            } else {
                assert_eq!(got, want, "({x},{y})");
            }
        }
    }
    assert_eq!(
        *image.frames()[1].frame,
        background,
        "the next frame replaces the transparent one"
    );
}

#[test]
fn repeat_modes_are_written() {
    let dir = tempfile::tempdir().unwrap();
    for (repeat, name) in [
        (GifRepeat::Forever, "inf.gif"),
        (GifRepeat::Times(3), "three.gif"),
        (GifRepeat::Never, "once.gif"),
    ] {
        let path = dir.path().join(name);
        let mut settings = GifSettings::new(8, 8, FrameRate::FPS_30);
        settings.repeat = repeat;
        settings.dither = false;
        let mut encoder = GifEncoder::create(&path, settings).unwrap();
        encoder
            .push_frame(&Frame::filled(8, 8, [1, 2, 3, 255]).unwrap(), 0)
            .unwrap();
        encoder.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let has_netscape = bytes.windows(11).any(|w| w == b"NETSCAPE2.0");
        assert_eq!(has_netscape, repeat != GifRepeat::Never, "{name}");
    }
}

#[test]
fn index_gaps_hold_the_previous_picture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gap.gif");
    let mut encoder = GifEncoder::create(&path, GifSettings::new(8, 8, FrameRate::FPS_30)).unwrap();
    encoder
        .push_frame(&Frame::filled(8, 8, [255, 0, 0, 255]).unwrap(), 0)
        .unwrap();
    encoder
        .push_frame(&Frame::filled(8, 8, [0, 255, 0, 255]).unwrap(), 30)
        .unwrap();
    encoder.finish().unwrap();
    let image = ImageSource::open(&path).unwrap();
    assert_eq!(image.frames()[0].delay, Ticks(1000 * MS));
}

#[test]
fn push_errors_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("e.gif");
    let settings = GifSettings::new(8, 8, FrameRate::FPS_30);
    for (w, h) in [(0, 8), (8, 0), (65_536, 8), (8, 65_536)] {
        assert!(
            matches!(
                GifEncoder::create(&path, GifSettings::new(w, h, FrameRate::FPS_30)),
                Err(MediaError::InvalidSettings(_))
            ),
            "{w}x{h}"
        );
    }
    assert!(!path.exists() && !part_of(&path).exists());
    let frame = Frame::filled(8, 8, [1, 1, 1, 255]).unwrap();
    let mut encoder = GifEncoder::create(&path, settings).unwrap();
    assert!(matches!(
        encoder.push_frame(&Frame::filled(9, 8, [0; 4]).unwrap(), 0),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(matches!(
        encoder.push_frame(&frame, -1),
        Err(MediaError::InvalidArgument(_))
    ));
    encoder.push_frame(&frame, 4).unwrap();
    assert!(matches!(
        encoder.push_frame(&frame, 4),
        Err(MediaError::NonMonotonic { last: 4, got: 4 })
    ));
    assert!(matches!(
        encoder.push_frame(&frame, 2),
        Err(MediaError::NonMonotonic { .. })
    ));
    drop(encoder);
    assert!(!part_of(&path).exists(), "dropping removes the part file");
    let empty = GifEncoder::create(&path, settings).unwrap();
    assert!(matches!(
        empty.finish(),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(!part_of(&path).exists() && !path.exists());
    let token = CancelToken::new();
    let mut encoder = GifEncoder::create(&path, settings)
        .unwrap()
        .with_cancel(token.clone());
    encoder.push_frame(&frame, 0).unwrap();
    token.cancel();
    assert!(matches!(
        encoder.push_frame(&frame, 1),
        Err(MediaError::Cancelled)
    ));
    assert!(matches!(encoder.finish(), Err(MediaError::Cancelled)));
    assert!(!part_of(&path).exists() && !path.exists());
    let missing_dir = dir.path().join("nope").join("x.gif");
    assert!(matches!(
        GifEncoder::create(&missing_dir, settings),
        Err(MediaError::Io { .. })
    ));
}

#[test]
fn dithered_and_plain_gifs_both_decode() {
    let dir = tempfile::tempdir().unwrap();
    for dither in [false, true] {
        let path = dir.path().join(format!("d{dither}.gif"));
        let mut settings = GifSettings::new(80, 60, FrameRate::FPS_30);
        settings.dither = dither;
        let mut encoder = GifEncoder::create(&path, settings).unwrap();
        encoder.push_frame(&photo(80, 60, 1), 0).unwrap();
        encoder.finish().unwrap();
        let image = ImageSource::open(&path).unwrap();
        assert!(
            psnr(&image.frames()[0].frame, &photo(80, 60, 1)) > 22.0,
            "dither {dither}"
        );
    }
}
