//! Animated WebP: lossless pictures with soft transparency, for graphics on websites and in chats.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use reframe_core::time::FrameRate;
use reframe_frame::Frame;

use crate::cancel::CancelToken;
use crate::encode::ExportSummary;
use crate::error::{MediaError, Result};

/// The longest side the format has room for.
const MAX_SIDE: u32 = 16_383;
const TICKS_PER_MS: i128 = 705_600;
/// The duration of a picture has 24 bits.
const MAX_MS: i128 = (1 << 24) - 1;

struct Pending {
    frame: Frame,
    index: i64,
}

/// Writes an animated WebP that repeats forever to `<file>.part` and renames it on `finish`.
pub struct WebpEncoder {
    file: Option<BufWriter<File>>,
    path: PathBuf,
    part: PathBuf,
    size: (u32, u32),
    rate: FrameRate,
    pending: Option<Pending>,
    last_index: Option<i64>,
    frames: u64,
    bytes: u64,
    cancel: CancelToken,
}

fn u24(value: u32) -> [u8; 3] {
    let [a, b, c, _] = value.to_le_bytes();
    [a, b, c]
}

/// The compressed picture out of a WebP file with one picture.
fn picture(webp: &[u8]) -> Option<&[u8]> {
    let mut rest = webp.get(12..)?;
    loop {
        let size = u32::from_le_bytes(*rest.get(4..)?.first_chunk()?) as usize;
        let end = 8 + size + size % 2;
        let chunk = rest.get(..end)?;
        if chunk.starts_with(b"VP8L") {
            return Some(chunk);
        }
        rest = &rest[end..];
    }
}

impl WebpEncoder {
    pub fn create(
        path: impl AsRef<Path>,
        (width, height): (u32, u32),
        rate: FrameRate,
    ) -> Result<WebpEncoder> {
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return Err(MediaError::InvalidSettings(format!(
                "WebP size {width}x{height} is outside 1..={MAX_SIDE}"
            )));
        }
        let path = path.as_ref().to_path_buf();
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let file = File::create(&part).map_err(|e| MediaError::io(&part, e))?;
        let mut encoder = WebpEncoder {
            file: Some(BufWriter::new(file)),
            path,
            part,
            size: (width, height),
            rate,
            pending: None,
            last_index: None,
            frames: 0,
            bytes: 0,
            cancel: CancelToken::new(),
        };
        // Transparency and animation; the size of the file is filled in at the end.
        let mut head = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        head.extend(10u32.to_le_bytes());
        head.extend([0x10 | 0x02, 0, 0, 0]);
        head.extend(u24(width - 1));
        head.extend(u24(height - 1));
        // No colour behind it, and no end to the repetition.
        head.extend(b"ANIM");
        head.extend(6u32.to_le_bytes());
        head.extend([0; 6]);
        encoder.append(&head)?;
        Ok(encoder)
    }

    pub fn with_cancel(mut self, token: CancelToken) -> WebpEncoder {
        self.cancel = token;
        self
    }

    fn append(&mut self, bytes: &[u8]) -> Result<()> {
        let file = self.file.as_mut().ok_or(MediaError::Finished)?;
        file.write_all(bytes)
            .map_err(|e| MediaError::io(&self.part, e))?;
        self.bytes += bytes.len() as u64;
        Ok(())
    }

    /// Adds the picture shown at frame `index`; indices must increase. It stays until the next one
    /// that looks different.
    pub fn push_frame(&mut self, frame: &Frame, index: i64) -> Result<()> {
        self.cancel.check()?;
        if (frame.width(), frame.height()) != self.size {
            return Err(MediaError::InvalidArgument(format!(
                "frame is {}x{} but the WebP is {}x{}",
                frame.width(),
                frame.height(),
                self.size.0,
                self.size.1
            )));
        }
        if index < 0 {
            return Err(MediaError::InvalidArgument(format!(
                "frame index {index} is negative"
            )));
        }
        if let Some(last) = self.last_index.filter(|last| index <= *last) {
            return Err(MediaError::NonMonotonic { last, got: index });
        }
        self.last_index = Some(index);
        self.frames += 1;
        if self.pending.as_ref().is_some_and(|p| p.frame == *frame) {
            return Ok(());
        }
        let frame = frame.clone();
        if let Some(before) = self.pending.replace(Pending { frame, index }) {
            self.write(&before, index)?;
        }
        Ok(())
    }

    fn write(&mut self, pending: &Pending, until: i64) -> Result<()> {
        let failed = |message: String| MediaError::Image(self.path.clone(), message);
        let mut webp = Vec::new();
        let (width, height) = self.size;
        image::ImageEncoder::write_image(
            image::codecs::webp::WebPEncoder::new_lossless(&mut webp),
            pending.frame.data(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| failed(e.to_string()))?;
        let picture = picture(&webp).ok_or_else(|| failed("the picture is empty".to_owned()))?;
        let ms = |index: i64| {
            let ticks = i128::from(index) * i128::from(self.rate.ticks_per_frame().0);
            (ticks + TICKS_PER_MS / 2) / TICKS_PER_MS
        };
        let shown = (ms(until) - ms(pending.index)).clamp(1, MAX_MS) as u32;
        let size = u32::try_from(16 + picture.len()).map_err(|e| failed(e.to_string()))?;
        let mut head = b"ANMF".to_vec();
        head.extend(size.to_le_bytes());
        head.extend([0; 6]);
        head.extend(u24(width - 1));
        head.extend(u24(height - 1));
        head.extend(u24(shown));
        // It replaces what was there instead of being laid over it.
        head.push(0x02);
        self.append(&head)?;
        self.append(picture)
    }

    pub fn finish(mut self) -> Result<ExportSummary> {
        self.cancel.check()?;
        let (Some(last), Some(index)) = (self.pending.take(), self.last_index) else {
            return Err(MediaError::InvalidArgument(
                "no frames were pushed".to_owned(),
            ));
        };
        self.write(&last, index + 1)?;
        let size = u32::try_from(self.bytes - 8).map_err(|_| {
            MediaError::Image(self.path.clone(), "it would be larger than 4 GB".to_owned())
        })?;
        let failed = |e| MediaError::io(&self.part, e);
        let file = self.file.as_mut().ok_or(MediaError::Finished)?;
        file.seek(SeekFrom::Start(4)).map_err(failed)?;
        file.write_all(&size.to_le_bytes()).map_err(failed)?;
        file.flush().map_err(failed)?;
        std::fs::rename(&self.part, &self.path).map_err(|e| MediaError::io(&self.path, e))?;
        self.file = None;
        Ok(ExportSummary {
            path: self.path.clone(),
            video_frames: self.frames,
            audio_samples: 0,
            size_bytes: self.bytes,
        })
    }
}

impl Drop for WebpEncoder {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = std::fs::remove_file(&self.part);
        }
    }
}
