//! Uses what the trial uses besides Blitz, so that the difference in size is Blitz.

use std::error::Error;

use sha2::{Digest, Sha256};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

fn main() -> Result<(), Box<dyn Error>> {
    let url = std::env::args().nth(1).unwrap_or_default();
    let bytes = data_url::DataUrl::process(&url)
        .ok()
        .and_then(|url| url.decode_to_vec().ok());
    let mut picture = Pixmap::new(64, 64).ok_or("no picture")?;
    picture.fill(Color::WHITE);
    let mut path = PathBuilder::new();
    path.push_circle(32.0, 32.0, 20.0);
    if let Some(path) = path.finish() {
        picture.fill_path(
            &path,
            &Paint::default(),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let mut encoder = png::Encoder::new(std::io::sink(), 64, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(picture.data())?;
    let hash = Sha256::digest(picture.data()).to_vec();
    println!(
        "{}",
        serde_json::json!({ "hash": hash, "bytes": bytes.map(|(bytes, _)| bytes) })
    );
    Ok(())
}
