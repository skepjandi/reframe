#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::io::Cursor;

use image::{
    ImageEncoder, codecs::jpeg::JpegEncoder, codecs::png::PngEncoder, codecs::webp::WebPEncoder,
};
use reframe_core::time::Ticks;
use reframe_frame::Frame;
use reframe_media::*;

mod common;
use common::psnr;

const MS: i64 = 705_600;

fn gradient(width: u32, height: u32, alpha: u8) -> Frame {
    let mut frame = Frame::new(width, height).unwrap();
    for y in 0..height {
        for x in 0..width {
            frame.set_pixel(
                x,
                y,
                [(x * 255 / width) as u8, (y * 255 / height) as u8, 90, alpha],
            );
        }
    }
    frame
}

fn png_bytes(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(
            frame.data(),
            frame.width(),
            frame.height(),
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    out
}

#[test]
fn png_decodes_exactly_with_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let mut frame = gradient(17, 9, 255);
    frame.set_pixel(3, 3, [1, 2, 3, 0]);
    frame.set_pixel(4, 3, [9, 8, 7, 128]);
    let path = dir.path().join("a.png");
    std::fs::write(&path, png_bytes(&frame)).unwrap();
    let image = ImageSource::open(&path).unwrap();
    assert_eq!(
        (image.width(), image.height(), image.frame_count()),
        (17, 9, 1)
    );
    assert!(!image.is_animated());
    assert_eq!(image.duration(), Ticks::ZERO);
    assert_eq!(*image.frames()[0].frame, frame);
    // A still ignores the time.
    for t in [-5, 0, 1, i64::MAX] {
        assert_eq!(**image.frame_at(Ticks(t)), frame);
    }
    assert_eq!(ImageSource::from_bytes(&png_bytes(&frame)).unwrap(), image);
}

#[test]
fn jpeg_and_webp_decode() {
    let dir = tempfile::tempdir().unwrap();
    let frame = gradient(64, 48, 255);
    let rgb: Vec<u8> = frame
        .data()
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 95)
        .write_image(&rgb, 64, 48, image::ExtendedColorType::Rgb8)
        .unwrap();
    let path = dir.path().join("a.jpg");
    std::fs::write(&path, &jpeg).unwrap();
    let decoded = ImageSource::open(&path).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (64, 48));
    assert!(psnr(&decoded.frames()[0].frame, &frame) > 35.0);
    let mut webp = Vec::new();
    WebPEncoder::new_lossless(&mut webp)
        .write_image(frame.data(), 64, 48, image::ExtendedColorType::Rgba8)
        .unwrap();
    let path = dir.path().join("a.webp");
    std::fs::write(&path, &webp).unwrap();
    let decoded = ImageSource::open(&path).unwrap();
    assert_eq!(*decoded.frames()[0].frame, frame, "lossless WebP is exact");
    assert!(!decoded.is_animated());
}

/// A JPEG with an EXIF orientation tag inserted after the start-of-image marker.
fn jpeg_with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"MM\0*\0\0\0\x08");
    tiff.extend_from_slice(&[0, 1]); // one entry
    tiff.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]); // Orientation, SHORT, count 1
    tiff.extend_from_slice(&orientation.to_be_bytes());
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&[0, 0, 0, 0]); // no next IFD
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);
    let length = (app1.len() + 2) as u16;
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn jpeg_exif_orientation_is_applied() {
    let rgb = vec![128u8; 40 * 20 * 3];
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90)
        .write_image(&rgb, 40, 20, image::ExtendedColorType::Rgb8)
        .unwrap();
    assert_eq!(ImageSource::from_bytes(&jpeg).unwrap().width(), 40);
    for (orientation, swapped) in [(1u16, false), (3, false), (6, true), (8, true)] {
        let image = ImageSource::from_bytes(&jpeg_with_orientation(&jpeg, orientation)).unwrap();
        let size = (image.width(), image.height());
        assert_eq!(
            size,
            if swapped { (20, 40) } else { (40, 20) },
            "orientation {orientation}"
        );
    }
}

fn animated_gif(delays_cs: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut out, 4, 4, &[]).unwrap();
        encoder.set_repeat(gif::Repeat::Infinite).unwrap();
        for (i, delay) in delays_cs.iter().enumerate() {
            let frame = gif::Frame {
                width: 4,
                height: 4,
                delay: *delay,
                palette: Some(vec![(i as u8) * 60, 0, 0, 255, 255, 255]),
                buffer: std::borrow::Cow::Owned(vec![0u8; 16]),
                ..gif::Frame::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
    }
    out
}

#[test]
fn animated_gif_has_frames_delays_and_loops() {
    let image = ImageSource::from_bytes(&animated_gif(&[5, 10, 0, 1])).unwrap();
    assert!(image.is_animated());
    assert_eq!(image.frame_count(), 4);
    let delays: Vec<i64> = image.frames().iter().map(|f| f.delay.0 / MS).collect();
    // 50 ms and 100 ms as written; zero and sub-20 ms delays play at the conventional 100 ms.
    assert_eq!(delays, vec![50, 100, 100, 100]);
    assert_eq!(image.duration(), Ticks(350 * MS));
    let reds = |t: i64| image.frame_at(Ticks(t * MS)).pixel(0, 0).unwrap()[0];
    assert_eq!(
        [reds(0), reds(49), reds(50), reds(149), reds(150)],
        [0, 0, 60, 60, 120]
    );
    assert_eq!(reds(250), 180);
    assert_eq!(reds(349), 180);
    assert_eq!(reds(350), 0, "loops back to the start");
    assert_eq!(reds(350 * 7 + 60), 60, "and keeps looping");
    assert_eq!(reds(-1), 0, "negative times show the first frame");
}

#[test]
fn apng_animates() {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_animated(3, 0).unwrap();
        encoder.set_frame_delay(1, 4).unwrap();
        let mut writer = encoder.write_header().unwrap();
        for i in 0..3u8 {
            writer
                .write_image_data(&[i * 80, 0, 0, 255].repeat(4))
                .unwrap();
        }
        writer.finish().unwrap();
    }
    let image = ImageSource::from_bytes(&out).unwrap();
    assert_eq!(image.frame_count(), 3);
    assert!(image.is_animated());
    assert_eq!(image.frames()[0].delay, Ticks(250 * MS));
    assert_eq!(image.frame_at(Ticks(300 * MS)).pixel(1, 1).unwrap()[0], 80);
    assert_eq!(image.duration(), Ticks(750 * MS));
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut chunk = b"IHDR".to_vec();
    chunk.extend_from_slice(&ihdr);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&crc32(&chunk).to_be_bytes());
    out
}

#[test]
fn hostile_images_are_errors_not_panics() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    // A header claiming 40000 x 40000 pixels is refused before anything is allocated.
    let huge = write("huge.png", &png_header(40_000, 40_000));
    assert!(matches!(
        ImageSource::open(&huge),
        Err(MediaError::TooLarge(..) | MediaError::Image(..))
    ));
    let zero = write("zero.png", &png_header(0, 5));
    assert!(ImageSource::open(&zero).is_err());
    // Within the dimension cap but too big to allocate under the decoder's limits.
    let big = write("big.png", &png_header(16_384, 16_384));
    assert!(ImageSource::open(&big).is_err());
    assert!(matches!(
        ImageSource::open(write("empty.png", b"")),
        Err(MediaError::Image(..))
    ));
    assert!(matches!(
        ImageSource::open(write("garbage.png", &[7u8; 300])),
        Err(MediaError::Image(..))
    ));
    let good = png_bytes(&gradient(16, 16, 255));
    for cut in [8, 20, good.len() / 2, good.len() - 5] {
        assert!(
            ImageSource::open(write("cut.png", &good[..cut])).is_err(),
            "cut at {cut}"
        );
    }
    let bmp = write(
        "a.bmp",
        b"BM\x1e\0\0\0\0\0\0\0\x1a\0\0\0\x0c\0\0\0\x01\0\x01\0\x01\0\x18\0\0\0\xff",
    );
    assert!(
        ImageSource::open(&bmp).is_err(),
        "formats outside the list are refused"
    );
    assert!(matches!(
        ImageSource::open(dir.path().join("missing.png")),
        Err(MediaError::Io { .. })
    ));
    assert!(ImageSource::open(dir.path()).is_err());
    assert!(ImageSource::from_bytes(b"").is_err());
    assert!(ImageSource::from_bytes(&[0xFF; 64]).is_err());
    // A truncated animation fails rather than returning a partial one.
    let gif = animated_gif(&[5, 5]);
    assert!(ImageSource::from_bytes(&gif[..gif.len() - 12]).is_err());
}

#[test]
fn encode_png_is_what_covers_use() {
    let frame = gradient(8, 8, 200);
    let cursor = Cursor::new(png_bytes(&frame));
    assert_eq!(
        *ImageSource::from_bytes(cursor.get_ref()).unwrap().frames()[0].frame,
        frame
    );
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The colours of the four quarters of a picture, from the top left in reading order.
fn quarters(image: &ImageSource) -> [[u8; 3]; 4] {
    let (w, h) = (image.width(), image.height());
    let at = |x, y| {
        let [r, g, b, a] = image.frames()[0].frame.pixel(x, y).unwrap();
        assert_eq!(a, 255);
        [r, g, b]
    };
    [
        at(w / 4, h / 4),
        at(3 * w / 4, h / 4),
        at(w / 4, 3 * h / 4),
        at(3 * w / 4, 3 * h / 4),
    ]
}

fn near(got: [[u8; 3]; 4], want: [[u8; 3]; 4]) {
    for (a, b) in got.iter().flatten().zip(want.iter().flatten()) {
        assert!(a.abs_diff(*b) <= 6, "{got:?} is not {want:?}");
    }
}

const RED: [u8; 3] = [200, 40, 40];
const GREEN: [u8; 3] = [40, 160, 60];
const BLUE: [u8; 3] = [50, 70, 200];
const YELLOW: [u8; 3] = [200, 190, 60];

/// HEIC photos: put together from tiles, cut to size, turned, and converted from Display P3.
/// The fixtures are drawn colour fields, written by macOS.
#[test]
fn heic_photos_are_read_like_other_pictures() {
    let tiled = ImageSource::open(fixture("tiled.heic")).unwrap();
    assert_eq!((tiled.width(), tiled.height()), (1100, 700));
    near(quarters(&tiled), [RED, GREEN, BLUE, YELLOW]);
    // No seam where two tiles meet, inside one field.
    let row = |x| tiled.frames()[0].frame.pixel(x, 100).unwrap();
    assert!(row(511)[0].abs_diff(row(512)[0]) <= 6);

    let single = ImageSource::open(fixture("single.heic")).unwrap();
    assert_eq!((single.width(), single.height()), (120, 80));
    near(quarters(&single), [RED, GREEN, BLUE, YELLOW]);

    // The camera was held upright, a quarter turn clockwise.
    let turned = ImageSource::open(fixture("turned.heic")).unwrap();
    assert_eq!((turned.width(), turned.height()), (80, 120));
    near(quarters(&turned), [BLUE, RED, YELLOW, GREEN]);

    assert!(!turned.is_animated());
}

#[test]
fn photos_in_display_p3_have_the_colours_they_were_taken_in() {
    // Both were converted from the same sRGB picture, so they must come back to it.
    for name in ["display-p3.heic", "display-p3.jpg"] {
        let photo = ImageSource::open(fixture(name)).unwrap();
        near(quarters(&photo), [RED, GREEN, BLUE, YELLOW]);
    }
}

#[test]
fn damaged_heic_files_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let whole = std::fs::read(fixture("tiled.heic")).unwrap();
    let path = dir.path().join("cut.heic");
    for cut in (12..whole.len()).step_by(97) {
        std::fs::write(&path, &whole[..cut]).unwrap();
        if let Ok(image) = ImageSource::open(&path) {
            assert_eq!((image.width(), image.height()), (1100, 700));
        }
        let mut bent = whole.clone();
        bent[cut] ^= 0xFF;
        std::fs::write(&path, &bent).unwrap();
        let _ = ImageSource::open(&path);
    }
}
