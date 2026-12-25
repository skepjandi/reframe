//! The cut for other editors: the timeline file, and beside it finished clips of what such a file has
//! no place for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reframe_core::otio::{self, Draw, Written};
use reframe_core::{Asset, Project};
use reframe_render::{ExportKind, ExportRequest, Preset};
use serde_json::Value;

use crate::error::{AppError, Result};

/// A timeline file that is written when its clips are.
pub struct TimelineFile {
    pub path: PathBuf,
    pub written: Written,
    /// The clips to draw, transparent, each into a file of its own.
    pub requests: Vec<ExportRequest>,
    /// Where they go. The folder is new, so all in it is ours.
    clips: PathBuf,
}

impl TimelineFile {
    /// `folder` is the one of the project; `path` is the file to write.
    pub fn new(project: &Project, folder: &Path, path: &Path, draw: Draw) -> Result<TimelineFile> {
        // Other programs start in another folder.
        let absolute = |path: &Path| {
            std::path::absolute(path).map_err(|e| AppError::io(path.display().to_string(), e))
        };
        let (folder, path) = (absolute(folder)?, absolute(path)?);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let named = |number: usize| match number {
            1 => format!("{stem} clips"),
            number => format!("{stem} clips {number}"),
        };
        let mut folders = (1..).map(|number| path.with_file_name(named(number)));
        let clips = folders
            .find(|folder| !folder.exists())
            .ok_or_else(|| AppError::invalid("there is no free folder name for the clips"))?;
        let file = |id: &reframe_core::Id| clips.join(format!("clip-{}.mov", id.0));
        let ids = otio::to_draw(project, draw);
        let request = |id| {
            let mut request = ExportRequest::from_preset(Preset::MovProRes, file(id));
            (request.transparent, request.only) = (true, Some(*id));
            if let ExportKind::Video(video) = &mut request.kind {
                // The sound of a clip is on a track of its own.
                video.audio = None;
            }
            request
        };
        let requests = ids.iter().map(request).collect();
        let drawn: BTreeMap<_, _> = ids
            .iter()
            .map(|id| (*id, otio::file_url(&file(id))))
            .collect();
        let url = |asset: &Asset| otio::file_url(&folder.join(&asset.path));
        Ok(TimelineFile {
            written: otio::write(project, &url, &drawn),
            path,
            requests,
            clips,
        })
    }

    pub fn make_folder(&self) -> Result<()> {
        std::fs::create_dir_all(&self.clips)
            .map_err(|e| AppError::io(self.clips.display().to_string(), e))
    }

    /// Writes the timeline, once its clips are there.
    pub fn write(&self) -> Result<()> {
        // Beside it first, so that a full disk leaves the old file as it was.
        let part = self.path.with_extension("otio.part");
        std::fs::write(&part, format!("{:#}\n", self.written.timeline))
            .and_then(|()| std::fs::rename(&part, &self.path))
            .inspect_err(|_| drop(std::fs::remove_file(&part)))
            .map_err(|e| AppError::io(self.path.display().to_string(), e))
    }

    /// Removes the clips of an export that did not get to its end.
    pub fn give_up(&self) {
        let _ = std::fs::remove_dir_all(&self.clips);
    }

    pub fn lost(&self) -> Value {
        let lost = self.written.lost.iter();
        let lost = lost.map(|lost| {
            serde_json::json!({
                "text": lost.what.text(),
                "count": lost.count,
                "first": lost.first.0.to_string(),
            })
        });
        lost.collect()
    }
}
