//! How a finished export leaves the app on a phone, where the place it is written to is hidden from everything
//! else.
//!
//! * Android (`android/package/src/surf/reframe/Exports.java`, through `cpp/share_android.cpp`): the export is
//!   moved to the shared Movies, Music or Pictures folder, where the gallery finds it, and can be shared.
//! * iOS (`ios/share.mm`): the user saves it to Photos or shares it. The app's folder is also shown in Files.
//!
//! On a desktop the user chose the place of the file, and none of this is there.

use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// More files are not handed over at once.
const MAX_FILES: usize = 200;

pub const fn is_native() -> bool {
    cfg!(any(target_os = "ios", target_os = "android"))
}

/// The files of the export at `output`: that one and what was written beside it, or the pictures in a folder.
pub fn files_of(output: &Path) -> Vec<PathBuf> {
    fn listed(folder: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut found: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
        found.sort();
        found
    }
    fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
        for path in listed(folder) {
            match path.is_dir() {
                true => walk(&path, found),
                false => found.push(path),
            }
        }
    }
    let mut found = Vec::new();
    if output.is_dir() {
        walk(output, &mut found);
    } else if output.is_file() {
        found.push(output.to_owned());
        let stem = output.file_stem().unwrap_or_default().to_string_lossy();
        let beside = [format!("{stem}-normal"), format!("{stem}-credits")];
        let folder = output.parent().map(listed).unwrap_or_default();
        found.extend(folder.into_iter().filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            beside.iter().any(|start| name.starts_with(start.as_str()))
        }));
    }
    found.truncate(MAX_FILES);
    found
}

/// What became of the files that were to be kept.
#[derive(Debug, PartialEq, Eq)]
pub struct Kept {
    /// The folder of the device they are in now, when it has a name the user knows.
    pub place: String,
    /// How many could not be kept.
    pub failed: i32,
}

type Sink = Box<dyn FnOnce(Kept) + Send>;

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

#[cfg(any(target_os = "ios", target_os = "android"))]
unsafe extern "C" {
    /// Shows the system's share sheet for the files. Whether it could.
    fn reframe_share_files(paths: *const *const c_char, count: usize) -> bool;
    /// Puts the files where the user finds them: Photos on iOS, the shared folders on Android. Answers through
    /// `reframe_files_kept` when it returns true.
    fn reframe_keep_files(paths: *const *const c_char, count: usize) -> bool;
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn hand_over(
    files: &[PathBuf],
    to: unsafe extern "C" fn(*const *const c_char, usize) -> bool,
) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let names = files
        .iter()
        .map(|path| CString::new(path.as_os_str().as_bytes()));
    let Ok(names) = names.collect::<Result<Vec<CString>, _>>() else {
        return false;
    };
    let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
    // SAFETY: both functions read `count` NUL-terminated strings during the call and keep none of them.
    !pointers.is_empty() && unsafe { to(pointers.as_ptr(), pointers.len()) }
}

/// Lets the user send the files to another app.
pub fn share(files: &[PathBuf]) -> bool {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    return hand_over(files, reframe_share_files);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = files;
        false
    }
}

/// Puts the files where the user finds them and tells `sink`, from any thread. It is not called when this
/// returns false.
pub fn keep(files: &[PathBuf], sink: impl FnOnce(Kept) + Send + 'static) -> bool {
    if let Ok(mut slot) = SINK.lock() {
        *slot = Some(Box::new(sink));
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let started = hand_over(files, reframe_keep_files);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let started = files.len() > MAX_FILES;
    if !started && let Ok(mut slot) = SINK.lock() {
        *slot = None;
    }
    started
}

/// The platform's answer to `reframe_keep_files`, on any thread.
///
/// # Safety
/// `place` must be null or a NUL-terminated string, which is only read during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reframe_files_kept(place: *const c_char, failed: i32) {
    let place = match place.is_null() {
        true => String::new(),
        // SAFETY: not null, and so a NUL-terminated string by the contract above.
        false => unsafe { CStr::from_ptr(place) }
            .to_string_lossy()
            .into_owned(),
    };
    let sink = SINK.lock().ok().and_then(|mut slot| slot.take());
    if let Some(sink) = sink {
        sink(Kept { place, failed });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn an_export_is_its_file_and_what_was_written_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
            path
        };
        let film = file("Film-1.mp4");
        file("Film-2.mp4");
        let more = [file("Film-1-credits.txt"), file("Film-1-normal.mp4")];
        assert_eq!(files_of(&film), [&[film.clone()][..], &more].concat());
        let pictures = [file("Stills/de/story.jpg"), file("Stills/story.jpg")];
        assert_eq!(files_of(&dir.path().join("Stills")), pictures);
        assert_eq!(files_of(&dir.path().join("gone.mp4")), [] as [PathBuf; 0]);
    }

    #[test]
    fn a_desktop_shares_nothing_and_an_answer_arrives_once() {
        if is_native() {
            return;
        }
        assert!(!share(&[PathBuf::from("a.mp4")]));
        assert!(!keep(&[PathBuf::from("a.mp4")], |_| panic!("no answer")));
        let (sender, receiver) = mpsc::channel();
        *SINK.lock().unwrap() = Some(Box::new(move |kept| sender.send(kept).unwrap()));
        // SAFETY: a NUL-terminated string, and null, as the contract allows.
        unsafe {
            reframe_files_kept(c"Movies/Reframe".as_ptr(), 0);
            reframe_files_kept(std::ptr::null(), 1);
        }
        let kept = receiver.try_recv().unwrap();
        assert_eq!((kept.place.as_str(), kept.failed), ("Movies/Reframe", 0));
        assert!(receiver.try_recv().is_err());
    }
}
