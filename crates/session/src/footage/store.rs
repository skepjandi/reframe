//! The files of the index, in `cache/index` of the project. They are named after the content of the
//! media file, so a file that was replaced has no entry, and one that comes back has its old one.
//! Everything here can be deleted. A damaged file counts as missing.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use reframe_core::analysis::INDEX_DIR;
use reframe_frame::Frame;
use reframe_media::{ImageSource, encode_jpeg};
use serde::Serialize;
use serde::de::DeserializeOwned;

const MAX_BYTES: u64 = 64 << 20;
const JPEG_QUALITY: u8 = 75;

/// One kind of knowledge about a file.
pub(super) trait Kept: Serialize + DeserializeOwned {
    /// Part of the file name. The number in it goes up when the values would come out different.
    const NAME: &'static str;

    /// Whether it can be true. The file may come with a project from somebody else.
    fn is_sane(&self) -> bool;
}

/// What is stored about one media file.
#[derive(Debug, Clone)]
pub(super) struct Store {
    project: PathBuf,
    content: u64,
}

/// The folder of the index. A link that leads out of the project is refused.
fn folder(project: &Path, create: bool) -> io::Result<PathBuf> {
    let mut path = project.to_path_buf();
    for step in Path::new(INDEX_DIR).components() {
        path.push(step);
        // Not `create_dir_all`: a project that was deleted meanwhile must not come back.
        if create
            && let Err(error) = fs::create_dir(&path)
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error);
        }
        if !fs::symlink_metadata(&path)?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
    }
    Ok(path)
}

/// Whether anything was ever stored for `project`.
pub(super) fn exists(project: &Path) -> bool {
    folder(project, false).is_ok()
}

fn write(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let part = folder.join(format!("{name}.part"));
    let written = File::create(&part)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| fs::rename(&part, folder.join(name)));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

impl Store {
    pub fn new(project: &Path, content: u64) -> Store {
        Store {
            project: project.to_path_buf(),
            content,
        }
    }

    fn name<T: Kept>(&self, variant: &str) -> String {
        format!("{:016x}-{}{variant}.json", self.content, T::NAME)
    }

    pub fn load<T: Kept>(&self, variant: &str) -> Option<T> {
        let path = folder(&self.project, false).ok()?;
        let file = File::open(path.join(self.name::<T>(variant))).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
        let kept: T = serde_json::from_slice(&bytes).ok()?;
        kept.is_sane().then_some(kept)
    }

    /// A failure is no error: it is worked out again next time.
    pub fn save<T: Kept>(&self, variant: &str, value: &T) {
        let bytes = serde_json::to_vec(value).unwrap_or_default();
        if let Ok(folder) = folder(&self.project, true) {
            let _ = write(&folder, &self.name::<T>(variant), &bytes);
        }
    }

    fn shot_name(&self, shot: usize) -> String {
        format!("{:016x}-shot-1-{shot:04}.jpg", self.content)
    }

    pub fn save_shot(&self, shot: usize, picture: &Frame) {
        if let Ok(folder) = folder(&self.project, true)
            && let Ok(jpeg) = encode_jpeg(picture, JPEG_QUALITY)
        {
            let _ = write(&folder, &self.shot_name(shot), &jpeg);
        }
    }

    pub fn load_shot(&self, shot: usize) -> Option<Frame> {
        let path = folder(&self.project, false)
            .ok()?
            .join(self.shot_name(shot));
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let image = ImageSource::open(path).ok()?;
        Some(Frame::clone(image.frames().first()?.frame.as_ref()))
    }
}
