#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;

use reframe_core::Ticks;
use reframe_media::{AudioDecoder, ImageSource};
use serde::Deserialize;

#[derive(Deserialize)]
struct Manifest {
    packs: Vec<Pack>,
}

#[derive(Deserialize)]
struct Pack {
    kind: String,
    assets: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    key: String,
    file: String,
}

#[test]
fn bundled_wavs_and_sticker_pngs_load_through_media_decoders() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs");
    let manifest: Manifest =
        serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap();
    let mut audio_count = 0;
    let mut image_count = 0;

    for pack in manifest.packs {
        for asset in pack.assets {
            let path = root.join(asset.file);
            match pack.kind.as_str() {
                "audio" => {
                    let mut decoder =
                        AudioDecoder::open(&path).unwrap_or_else(|e| panic!("{}: {e}", asset.key));
                    let duration = decoder
                        .info()
                        .duration
                        .unwrap_or_else(|| panic!("{} has no duration", asset.key));
                    assert!(duration.0 > 0, "{} has zero duration", asset.key);
                    let decoded = decoder
                        .decode(Ticks::ZERO..duration, 44_100, 1)
                        .unwrap_or_else(|e| panic!("{}: {e}", asset.key));
                    assert!(decoded.frames() > 0, "{} decoded no frames", asset.key);
                    assert!(
                        decoded.samples().iter().any(|s| s.abs() > 0.001),
                        "{} decoded as silence",
                        asset.key
                    );
                    audio_count += 1;
                }
                "image" => {
                    let image =
                        ImageSource::open(&path).unwrap_or_else(|e| panic!("{}: {e}", asset.key));
                    assert_eq!(image.width(), 512, "{}", asset.key);
                    assert_eq!(image.height(), 512, "{}", asset.key);
                    assert_eq!(image.frames().len(), 1, "{}", asset.key);
                    image_count += 1;
                }
                _ => {}
            }
        }
    }
    assert_eq!(audio_count, 9);
    assert_eq!(image_count, 6);
}
