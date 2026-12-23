#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use proptest::prelude::*;
use reframe_core::time::Ticks;
use reframe_media::*;

fn all_apis(path: &std::path::Path) {
    let _ = probe(path);
    if let Ok(mut d) = VideoDecoder::open(path, DecodeOptions::default()) {
        let _ = d.frame_at(Ticks(0));
        let _ = d.frame_at(Ticks(705_600_000));
        let _ = d.frames(Ticks(0)..Ticks(705_600_000)).map(|it| it.count());
    }
    if let Ok(mut a) = AudioDecoder::open(path) {
        let _ = a.decode(Ticks(0)..Ticks(705_600_000), 48_000, 2);
    }
    let _ = thumbnail_strip(path, 3, 16);
    let _ = waveform_peaks(path, 8);
    let _ = ImageSource::open(path);
}

#[test]
fn zero_byte_and_garbage_files_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.mp4");
    std::fs::write(&empty, b"").unwrap();
    assert!(matches!(probe(&empty), Err(MediaError::Open { .. })));
    assert!(matches!(
        VideoDecoder::open(&empty, DecodeOptions::default()),
        Err(MediaError::Open { .. })
    ));
    assert!(matches!(
        AudioDecoder::open(&empty),
        Err(MediaError::Open { .. })
    ));
    let garbage = dir.path().join("garbage.mp4");
    std::fs::write(
        &garbage,
        (0..5000u32).map(|i| (i * 7 + 13) as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    assert!(probe(&garbage).is_err());
    assert!(VideoDecoder::open(&garbage, DecodeOptions::default()).is_err());
    all_apis(&empty);
    all_apis(&garbage);
}

#[test]
fn missing_paths_and_odd_names_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        probe(dir.path().join("nope.mp4")),
        Err(MediaError::Open { .. })
    ));
    assert!(probe(dir.path()).is_err(), "a directory is not media");
    assert!(matches!(probe(""), Err(MediaError::Open { .. })));
    assert!(matches!(
        probe("a\0b.mp4"),
        Err(MediaError::InvalidArgument(_))
    ));
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bad = std::path::Path::new(std::ffi::OsStr::from_bytes(&[b'/', 0xff, 0xfe]));
        assert!(matches!(probe(bad), Err(MediaError::InvalidArgument(_))));
    }
    // Names that look like FFmpeg protocols are plain file names here.
    for name in [
        "concat:a.mp4|b.mp4",
        "http://127.0.0.1:1/x.mp4",
        "pipe:0",
        "file:/etc/hosts",
        "subfile,,start,0,end,10,,:/etc/hosts",
        "tcp://127.0.0.1:9",
    ] {
        assert!(
            matches!(probe(name), Err(MediaError::Open { .. })),
            "{name}"
        );
    }
}

#[test]
fn playlists_and_script_demuxers_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("secret.txt");
    std::fs::write(&target, b"top secret").unwrap();
    let write = |name: &str, body: String| {
        let path = dir.path().join(name);
        std::fs::write(&path, body).unwrap();
        path
    };
    let concat = write(
        "list.ffconcat",
        format!("ffconcat version 1.0\nfile '{}'\n", target.display()),
    );
    let hls = write(
        "list.m3u8",
        format!(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:1,\n{}\n#EXT-X-ENDLIST\n",
            target.display()
        ),
    );
    let sdp = write(
        "a.sdp",
        "v=0\no=- 0 0 IN IP4 127.0.0.1\ns=x\nc=IN IP4 127.0.0.1\nt=0 0\nm=audio 5004 RTP/AVP 0\n"
            .to_owned(),
    );
    let ass = write("a.txt", format!("file '{}'", target.display()));
    for path in [&concat, &hls, &sdp, &ass] {
        assert!(
            probe(path).is_err(),
            "{} must not be opened",
            path.display()
        );
    }
}

#[test]
fn huge_dimensions_are_refused_before_allocating() {
    // A GIF whose header claims 20000 x 20000 pixels (1.6 GB of RGBA) with a 1x1 image inside.
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&20_000u16.to_le_bytes());
    gif.extend_from_slice(&20_000u16.to_le_bytes());
    gif.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
    gif.extend_from_slice(&[
        0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3B,
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("huge.gif");
    std::fs::write(&path, &gif).unwrap();
    let result = VideoDecoder::open(&path, DecodeOptions::default());
    assert!(
        matches!(
            result,
            Err(MediaError::TooLarge(20_000, 20_000)) | Err(MediaError::Open { .. })
        ),
        "{:?}",
        result.err()
    );
    assert!(thumbnail_strip(&path, 2, 8).is_err());
}

fn fixtures(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for (codec, container, name) in [
        (VideoCodec::H264, Container::Mp4, "t.mp4"),
        (VideoCodec::Vp9, Container::Webm, "t.webm"),
        (VideoCodec::Ffv1, Container::Mkv, "t.mkv"),
        (VideoCodec::H264, Container::Mov, "t.mov"),
    ] {
        let path = dir.join(name);
        let mut f = VideoFixture::new(&path, codec, container);
        f.frames = 20;
        f.audio = Some((
            if container == Container::Webm {
                AudioCodec::Opus
            } else {
                AudioCodec::Aac
            },
            48_000,
            2,
        ));
        f.write();
        paths.push(path);
    }
    for (format, name) in [
        (AudioFormat::Wav, "t.wav"),
        (AudioFormat::Flac, "t.flac"),
        (AudioFormat::Mp3, "t.mp3"),
        (AudioFormat::Ogg, "t.ogg"),
    ] {
        let path = dir.join(name);
        export_audio(
            &path,
            &sine(48_000, 2, 24_000, 440.0, 0.5),
            &AudioFileSettings::new(format, 48_000, 2),
        )
        .unwrap();
        paths.push(path);
    }
    paths
}

#[test]
fn truncated_files_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    for path in fixtures(dir.path()) {
        let bytes = std::fs::read(&path).unwrap();
        let cut_path = dir.path().join(format!(
            "cut-{}",
            path.file_name().unwrap().to_string_lossy()
        ));
        for fraction in [0usize, 1, 5, 20, 50, 80, 95, 99] {
            let len = bytes.len() * fraction / 100;
            std::fs::write(&cut_path, &bytes[..len]).unwrap();
            all_apis(&cut_path);
        }
        // Cutting inside the first kilobyte, where headers live.
        for len in [1usize, 4, 8, 12, 16, 32, 64, 200, 512, 1000] {
            std::fs::write(&cut_path, &bytes[..len.min(bytes.len())]).unwrap();
            all_apis(&cut_path);
        }
    }
}

#[test]
fn corrupted_files_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    for path in fixtures(dir.path()) {
        let bytes = std::fs::read(&path).unwrap();
        let bad_path = dir.path().join(format!(
            "bad-{}",
            path.file_name().unwrap().to_string_lossy()
        ));
        for stride in [97usize, 211, 1013] {
            let mut damaged = bytes.clone();
            for (i, b) in damaged.iter_mut().enumerate() {
                if i % stride == 0 {
                    *b ^= 0xA5;
                }
            }
            std::fs::write(&bad_path, &damaged).unwrap();
            all_apis(&bad_path);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("random.bin");
        std::fs::write(&path, &bytes).unwrap();
        all_apis(&path);
    }

    #[test]
    fn random_bytes_behind_real_headers_never_panic(tail in proptest::collection::vec(any::<u8>(), 0..2048), which in 0usize..5) {
        let headers: [&[u8]; 5] = [
            b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom",
            b"\x1a\x45\xdf\xa3\x01\x00\x00\x00\x00\x00\x00\x1fB\x86\x81\x01",
            b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x02\x00\x80\xbb\x00\x00",
            b"fLaC\x00\x00\x00\x22",
            b"ID3\x04\x00\x00\x00\x00\x00\x00",
        ];
        let mut bytes = headers[which].to_vec();
        bytes.extend_from_slice(&tail);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("headed.bin");
        std::fs::write(&path, &bytes).unwrap();
        all_apis(&path);
    }
}
