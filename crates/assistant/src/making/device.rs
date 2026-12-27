//! The models that make something on this device.

use std::path::Path;

use reframe_frame::{Audio, Frame};
use reframe_generate::picture::{self, Files, Painter};
use reframe_generate::speech::{RATE, Speaker};
use reframe_generate::{GenerateError, Progress};

type Result<T> = std::result::Result<T, GenerateError>;

/// Does the work. Tests have one that needs no models.
pub(crate) trait Engine: Send + Sync {
    /// `voice` is a file, like `model`.
    fn speak(
        &self,
        model: &Path,
        voice: &Path,
        words: &str,
        progress: &mut Progress<'_>,
    ) -> Result<Audio>;

    fn paint(
        &self,
        files: &Files,
        order: &picture::Order,
        progress: &mut Progress<'_>,
    ) -> Result<Frame>;

    /// Gives back the memory of a model that only waits for the next picture.
    fn release(&self) {}
}

/// The real one.
#[derive(Default)]
pub(crate) struct OnDevice(Painter);

impl Engine for OnDevice {
    fn speak(
        &self,
        model: &Path,
        voice: &Path,
        words: &str,
        progress: &mut Progress<'_>,
    ) -> Result<Audio> {
        self.0.release();
        let samples = Speaker::load(model)?.say(words, voice, 1.0, progress)?;
        Audio::from_interleaved(RATE, 1, samples).map_err(|_| GenerateError::Unusable)
    }

    fn paint(
        &self,
        files: &Files,
        order: &picture::Order,
        progress: &mut Progress<'_>,
    ) -> Result<Frame> {
        let picture = self.0.paint(files, order, progress)?;
        let (pixels, _) = picture.rgb.as_chunks();
        let rgba = pixels.iter().flat_map(|&[r, g, b]| [r, g, b, u8::MAX]);
        let side = |side: usize| u32::try_from(side).unwrap_or_default();
        Frame::from_rgba(side(picture.width), side(picture.height), rgba.collect())
            .map_err(|_| GenerateError::Unusable)
    }

    fn release(&self) {
        self.0.release();
    }
}
