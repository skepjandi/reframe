//! The phone platforms' native media pickers.
//!
//! * iOS: `PHPickerViewController` for the photo library (`ios/media_picker.mm`). It runs out of
//!   process, so the app needs no photo-library permission.
//! * Android: the system photo picker, and `ACTION_OPEN_DOCUMENT` for files
//!   (`android/package/src/surf/reframe/ReframeActivity.java`, started through
//!   `cpp/media_picker_android.cpp`). Neither needs a permission.
//!
//! The native side copies what the user chose into the app's temporary directory (a gallery item is
//! a handle, not a file) and reports the paths through [`reframe_media_picked`]. Those paths then go
//! through the normal `start_import` action, which validates them and moves them into the project. On
//! other platforms there is no native picker and the shell falls back to the file dialog.

use std::ffi::{CStr, c_char};
use std::sync::Mutex;

/// What the user is picking from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    /// The photo library or gallery (photos and videos).
    Photos,
    /// Documents on the device or in a cloud drive.
    Files,
}

impl PickerKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "photos" => Some(Self::Photos),
            "files" => Some(Self::Files),
            _ => None,
        }
    }

    /// Whether this platform has a native picker for the kind. iOS uses Qt's document picker for
    /// files, which already hands back app-readable copies.
    pub fn is_native(self) -> bool {
        match self {
            Self::Photos => cfg!(any(target_os = "ios", target_os = "android")),
            Self::Files => cfg!(target_os = "android"),
        }
    }

    #[cfg(any(target_os = "ios", target_os = "android"))]
    fn code(self) -> i32 {
        match self {
            Self::Photos => 0,
            Self::Files => 1,
        }
    }
}

/// What a picker session produced.
#[derive(Debug, PartialEq, Eq)]
pub struct Picked {
    /// Readable local files, in the order the user chose them. Empty when the user cancelled.
    pub paths: Vec<String>,
    /// How many chosen items could not be turned into a file (an offline cloud item, say).
    pub failed: i32,
}

type Sink = Box<dyn FnOnce(Picked) + Send>;

/// Who receives the result of the open picker. One picker is open at a time; starting another
/// replaces the receiver.
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

#[cfg(any(target_os = "ios", target_os = "android"))]
unsafe extern "C" {
    /// Presents the native picker; `kind` is [`PickerKind::code`]. The native side must always
    /// answer through `reframe_media_picked`, including on cancel and on failure. Returns whether
    /// a picker was presented.
    fn reframe_pick_media(kind: i32) -> bool;
}

fn present(kind: PickerKind) -> bool {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        // SAFETY: `reframe_pick_media` is defined by the platform glue linked into the same
        // binary, takes a plain integer and has no preconditions.
        unsafe { reframe_pick_media(kind.code()) }
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = kind;
        false
    }
}

/// Opens the native picker for `kind` and passes its result to `sink`, from any thread. Returns
/// `false` (and never calls `sink`) when the platform has no native picker for the kind.
pub fn start(kind: PickerKind, sink: impl FnOnce(Picked) + Send + 'static) -> bool {
    if !kind.is_native() {
        return false;
    }
    let Ok(mut slot) = SINK.lock() else {
        return false;
    };
    *slot = Some(Box::new(sink));
    drop(slot);
    if present(kind) {
        return true;
    }
    if let Ok(mut slot) = SINK.lock() {
        *slot = None;
    }
    false
}

fn deliver(picked: Picked) {
    let sink = SINK.lock().ok().and_then(|mut slot| slot.take());
    if let Some(sink) = sink {
        sink(picked);
    }
}

/// The platform glue's answer to `reframe_pick_media`. `count` may be zero (cancelled).
///
/// # Safety
/// `paths` must point to `count` valid NUL-terminated strings, or be null when `count` is zero. The
/// strings are only read for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reframe_media_picked(
    paths: *const *const c_char,
    count: usize,
    failed: i32,
) {
    let paths = if paths.is_null() {
        Vec::new()
    } else {
        (0..count)
            // SAFETY: `i < count`, so the entry is in bounds and, by the contract above, a valid
            // NUL-terminated string.
            .map(|i| {
                unsafe { CStr::from_ptr(*paths.add(i)) }
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    };
    deliver(Picked { paths, failed });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::sync::mpsc;

    #[test]
    fn kinds_parse_by_name() {
        assert_eq!(PickerKind::from_name("photos"), Some(PickerKind::Photos));
        assert_eq!(PickerKind::from_name("files"), Some(PickerKind::Files));
        assert_eq!(PickerKind::from_name("camera"), None);
    }

    #[test]
    fn desktop_has_no_native_picker() {
        if cfg!(any(target_os = "ios", target_os = "android")) {
            return;
        }
        assert!(!PickerKind::Photos.is_native());
        assert!(!start(PickerKind::Photos, |_| {}));
    }

    #[test]
    fn native_answer_reaches_the_sink_once_in_order() {
        let (sender, receiver) = mpsc::channel();
        *SINK.lock().expect("sink lock") = Some(Box::new(move |picked| {
            sender.send(picked).expect("send");
        }));
        let names = [
            CString::new("/tmp/b.mp4").expect("cstring"),
            CString::new("/tmp/a b.heic").expect("cstring"),
        ];
        let pointers: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
        // SAFETY: `pointers` holds two valid NUL-terminated strings that outlive the call.
        unsafe { reframe_media_picked(pointers.as_ptr(), pointers.len(), 1) };
        assert_eq!(
            receiver.try_recv().expect("delivered"),
            Picked {
                paths: vec!["/tmp/b.mp4".into(), "/tmp/a b.heic".into()],
                failed: 1
            }
        );
        // SAFETY: a null list with a zero count is the documented cancel answer.
        unsafe { reframe_media_picked(std::ptr::null(), 0, 0) };
        assert!(receiver.try_recv().is_err(), "the sink is single-use");
    }
}
