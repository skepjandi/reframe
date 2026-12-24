//! One PNG for every frame, in a folder of its own.

use std::path::{Path, PathBuf};

use reframe_frame::Frame;

use crate::cancel::CancelToken;
use crate::edges::fill_hidden;
use crate::encode::ExportSummary;
use crate::error::{MediaError, Result};
use crate::picture::encode_png;

/// Writes `<name>/<name>-00001.png` and on. The folder gets its name when all pictures are there.
pub struct PictureSequence {
    folder: PathBuf,
    part: PathBuf,
    name: String,
    size: (u32, u32),
    frames: u64,
    bytes: u64,
    cancel: CancelToken,
    done: bool,
}

impl PictureSequence {
    /// `path` names the folder; the ending `.png` is left out. A folder that is there
    /// already is not touched, the new one gets a number.
    pub fn create(path: impl AsRef<Path>, width: u32, height: u32) -> Result<PictureSequence> {
        let path = path.as_ref();
        let png = |ending: &std::ffi::OsStr| ending.eq_ignore_ascii_case("png");
        let path = match path.extension().is_some_and(png) {
            true => path.with_extension(""),
            false => path.to_path_buf(),
        };
        let name = path.file_name().map(|name| name.to_string_lossy());
        let name = name
            .filter(|name| !name.is_empty())
            .ok_or_else(|| MediaError::InvalidSettings("the pictures need a name".to_owned()))?
            .into_owned();
        let named = |number: usize| match number {
            1 => name.clone(),
            number => format!("{name}-{number}"),
        };
        let free = (1..).find_map(|number| {
            let folder = path.with_file_name(named(number));
            let part = path.with_file_name(format!("{}.part", named(number)));
            (!folder.exists() && !part.exists()).then_some((folder, part))
        });
        let (folder, part) = free.ok_or_else(|| {
            MediaError::InvalidSettings("there is no free folder name".to_owned())
        })?;
        std::fs::create_dir(&part).map_err(|e| MediaError::io(&part, e))?;
        Ok(PictureSequence {
            folder,
            part,
            name,
            size: (width, height),
            frames: 0,
            bytes: 0,
            cancel: CancelToken::new(),
            done: false,
        })
    }

    pub fn with_cancel(mut self, token: CancelToken) -> PictureSequence {
        self.cancel = token;
        self
    }

    /// Writes the next picture.
    pub fn push_frame(&mut self, frame: &Frame) -> Result<()> {
        self.cancel.check()?;
        if (frame.width(), frame.height()) != self.size {
            return Err(MediaError::InvalidArgument(format!(
                "frame is {}x{} but the pictures are {}x{}",
                frame.width(),
                frame.height(),
                self.size.0,
                self.size.1
            )));
        }
        let png = encode_png(fill_hidden(frame).as_ref().unwrap_or(frame))?;
        let number = self.frames + 1;
        let file = self.part.join(format!("{}-{number:05}.png", self.name));
        std::fs::write(&file, &png).map_err(|e| MediaError::io(&file, e))?;
        self.frames = number;
        self.bytes += png.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> Result<ExportSummary> {
        self.cancel.check()?;
        if self.frames == 0 {
            return Err(MediaError::InvalidArgument(
                "no frames were pushed".to_owned(),
            ));
        }
        std::fs::rename(&self.part, &self.folder).map_err(|e| MediaError::io(&self.folder, e))?;
        self.done = true;
        Ok(ExportSummary {
            path: self.folder.clone(),
            video_frames: self.frames,
            audio_samples: 0,
            size_bytes: self.bytes,
        })
    }
}

impl Drop for PictureSequence {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_dir_all(&self.part);
        }
    }
}
