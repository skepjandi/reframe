#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;

use reframe_media::ImageSource;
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
fn sticker_pngs_load_through_the_media_decoder() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs");
    let manifest: Manifest =
        serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap();
    let mut image_count = 0;

    for pack in manifest.packs.into_iter().filter(|p| p.kind == "image") {
        for asset in pack.assets {
            let path = root.join(asset.file);
            let image = ImageSource::open(&path).unwrap_or_else(|e| panic!("{}: {e}", asset.key));
            assert_eq!(image.width(), 512, "{}", asset.key);
            assert_eq!(image.height(), 512, "{}", asset.key);
            assert_eq!(image.frames().len(), 1, "{}", asset.key);
            image_count += 1;
        }
    }
    assert_eq!(image_count, 6);
}
