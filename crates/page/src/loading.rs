//! Everything a page can load: the pictures it was given.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use image::ImageEncoder as _;
use reframe_frame::Frame;

/// Knows no network and no files.
pub struct Given(HashMap<String, Bytes>);

impl Given {
    pub fn new(pictures: &[(u64, Arc<Frame>)]) -> Given {
        let files = pictures
            .iter()
            .filter_map(|(media, frame)| Some((format!("media:{media}"), file(frame)?)));
        Given(files.collect())
    }
}

impl NetProvider for Given {
    fn fetch(&self, _: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        match self.0.get(&url) {
            Some(file) => handler.bytes(url, file.clone()),
            None => handler.error(url, "not given to this page".to_owned()),
        }
    }
}

/// The engine wants a file. This kind is not packed, so it costs nearly nothing.
fn file(frame: &Frame) -> Option<Bytes> {
    let mut file = Cursor::new(Vec::with_capacity(frame.data().len() + 200));
    let (width, height) = (frame.width(), frame.height());
    image::codecs::bmp::BmpEncoder::new(file.get_mut())
        .write_image(frame.data(), width, height, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(file.into_inner().into())
}
