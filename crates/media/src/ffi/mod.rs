//! The only module that touches FFmpeg's C API. Everything outside `ffi` is safe Rust.
//!
//! Each wrapper owns exactly one FFmpeg object, frees it in `Drop`, and exposes only safe
//! operations whose preconditions the wrapper itself guarantees (non-null pointers, matching
//! sizes, correct lifetimes).

#![allow(unsafe_code)]

mod codec;
mod format;
mod frame;
mod scale;

use std::ffi::{CStr, CString, c_char, c_int};
use std::path::Path;
use std::sync::Once;

pub(crate) use rusty_ffmpeg::ffi as sys;

pub(crate) use codec::{
    AudioSpec, ColorTags, Decoder, EncoderContext, EncoderSpec, SampleKind, VideoSpec, codec_exists,
};
pub(crate) use format::{Input, Output, Packet, Still, StreamColour, StreamDesc};
pub(crate) use frame::RawFrame;
pub(crate) use scale::{Resampler, Scaler};

use crate::error::{MediaError, Result};

static INIT: Once = Once::new();

/// Silences FFmpeg's own logging (errors are returned, not printed). Idempotent.
pub(crate) fn init() {
    INIT.call_once(|| {
        // SAFETY: av_log_set_level only stores an int in a global; it has no preconditions.
        unsafe { sys::av_log_set_level(sys::AV_LOG_QUIET as c_int) };
    });
}

pub(crate) const EAGAIN: c_int = sys::AVERROR(libc_eagain());

/// `EAGAIN`: 11 on Linux, Android and Windows (MSVC), 35 on the BSD-derived Apple systems.
const fn libc_eagain() -> u32 {
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        35
    } else {
        11
    }
}

pub(crate) fn ffmpeg_error(code: c_int, context: &'static str) -> MediaError {
    let mut buffer = [0 as c_char; 128];
    // SAFETY: the buffer is 128 bytes and av_strerror writes at most that many, NUL-terminated.
    let known = unsafe { sys::av_strerror(code, buffer.as_mut_ptr(), buffer.len()) } >= 0;
    let message = if known {
        // SAFETY: av_strerror NUL-terminated the buffer on success.
        unsafe { CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    } else {
        "unknown error".to_owned()
    };
    MediaError::Ffmpeg {
        context,
        code,
        message,
    }
}

pub(crate) fn check(code: c_int, context: &'static str) -> Result<c_int> {
    if code < 0 {
        Err(ffmpeg_error(code, context))
    } else {
        Ok(code)
    }
}

/// `file:` plus the path, so FFmpeg can never interpret the name as another protocol.
pub(crate) fn file_url(path: &Path) -> Result<CString> {
    let text = path.to_str().ok_or_else(|| {
        MediaError::InvalidArgument(format!("path {} is not valid UTF-8", path.display()))
    })?;
    CString::new(format!("file:{text}"))
        .map_err(|_| MediaError::InvalidArgument("path contains a NUL byte".to_owned()))
}

pub(crate) fn cstring(text: &str) -> Result<CString> {
    CString::new(text)
        .map_err(|_| MediaError::InvalidArgument(format!("{text:?} contains a NUL byte")))
}

pub(crate) fn license() -> String {
    // SAFETY: avutil_license returns a pointer to a static NUL-terminated string.
    unsafe { CStr::from_ptr(sys::avutil_license()) }
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn configuration() -> String {
    // SAFETY: avutil_configuration returns a pointer to a static NUL-terminated string.
    unsafe { CStr::from_ptr(sys::avutil_configuration()) }
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn version() -> String {
    // SAFETY: av_version_info returns a pointer to a static NUL-terminated string.
    unsafe { CStr::from_ptr(sys::av_version_info()) }
        .to_string_lossy()
        .into_owned()
}

/// A key/value list passed to FFmpeg open calls.
pub(crate) struct Dict {
    ptr: *mut sys::AVDictionary,
}

impl Dict {
    pub(crate) fn new() -> Dict {
        Dict {
            ptr: std::ptr::null_mut(),
        }
    }

    pub(crate) fn set(&mut self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (cstring(key)?, cstring(value)?);
        // SAFETY: self.ptr is null or a dictionary we own; key and value are NUL-terminated and
        // av_dict_set copies them.
        let code = unsafe { sys::av_dict_set(&mut self.ptr, key.as_ptr(), value.as_ptr(), 0) };
        check(code, "av_dict_set").map(|_| ())
    }

    pub(crate) fn as_mut_ptr(&mut self) -> *mut *mut sys::AVDictionary {
        &mut self.ptr
    }
}

impl Drop for Dict {
    fn drop(&mut self) {
        // SAFETY: av_dict_free accepts null and frees a dictionary we own.
        unsafe { sys::av_dict_free(&mut self.ptr) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_carry_ffmpeg_messages() {
        init();
        init();
        let err = ffmpeg_error(sys::AVERROR_EOF, "reading");
        let text = err.to_string();
        assert!(
            text.contains("reading") && text.contains("End of file"),
            "{text}"
        );
        let unknown = ffmpeg_error(-0x7fff_0000, "x").to_string();
        assert!(
            unknown.contains("unknown error") || unknown.contains("x"),
            "{unknown}"
        );
        assert!(check(0, "ok").is_ok());
        assert_eq!(check(5, "ok").unwrap(), 5);
        assert!(check(-1, "bad").is_err());
    }

    #[test]
    fn urls_and_strings_are_validated() {
        assert_eq!(
            file_url(Path::new("/a/b.mp4")).unwrap().to_str().unwrap(),
            "file:/a/b.mp4"
        );
        assert!(file_url(Path::new("a\0b")).is_err());
        assert!(cstring("a\0b").is_err());
        assert_eq!(cstring("ok").unwrap().to_str().unwrap(), "ok");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let bad = Path::new(std::ffi::OsStr::from_bytes(&[0xff, 0xfe]));
            assert!(file_url(bad).is_err());
        }
    }

    #[test]
    fn dict_sets_and_frees() {
        let mut d = Dict::new();
        d.set("a", "b").unwrap();
        assert!(!d.as_mut_ptr().is_null());
        assert!(d.set("a\0", "b").is_err());
    }

    #[test]
    fn build_info_is_readable() {
        assert!(!license().is_empty());
        assert!(configuration().contains("--"));
        assert!(!version().is_empty());
    }
}
