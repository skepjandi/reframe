//! The bridge between Qt's image providers (C++) and the session. C++ calls
//! [`reframe_provider_image`] with an id like `frames/12` and gets RGBA8 pixels; the active
//! session's [`ProviderHub`] answers. One editor exists per process, so the hub is global.

use std::ffi::{c_char, c_int};
use std::sync::{Arc, Mutex, OnceLock};

use reframe_frame::Frame;

use reframe_session::error::{AppError, Result};
use reframe_session::preview::ProviderHub;

fn slot() -> &'static Mutex<Option<ProviderHub>> {
    static HUB: OnceLock<Mutex<Option<ProviderHub>>> = OnceLock::new();
    HUB.get_or_init(|| Mutex::new(None))
}

/// Makes `hub` the one the `image://` providers read from.
pub fn set_active_hub(hub: Option<ProviderHub>) {
    *slot().lock().unwrap_or_else(|e| e.into_inner()) = hub;
}

/// Gives back the memory of pictures and decoders that can be made again.
pub fn release_memory() {
    let hub = slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(hub) = hub {
        hub.release_memory();
    }
}

/// The pixels for an image id from the active hub.
pub fn fetch(id: &str) -> Result<Arc<Frame>> {
    let hub = slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| AppError::state("no editor is active"))?;
    hub.image(id)
}

/// Called by the C++ image provider.
///
/// # Safety
/// `id` must point to `id_len` readable bytes; `width`, `height`, `data` and `len` must be
/// valid for writes. On success `*data` is a buffer of `*len` bytes owned by Rust that the caller
/// must release with [`reframe_provider_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reframe_provider_image(
    id: *const c_char,
    id_len: usize,
    width: *mut u32,
    height: *mut u32,
    data: *mut *mut u8,
    len: *mut usize,
) -> c_int {
    if id.is_null() || width.is_null() || height.is_null() || data.is_null() || len.is_null() {
        return 1;
    }
    // SAFETY: the caller guarantees `id` points to `id_len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(id.cast::<u8>(), id_len) };
    let Ok(id) = std::str::from_utf8(bytes) else {
        return 1;
    };
    // A panic must never unwind into C++.
    let Ok(Ok(frame)) = std::panic::catch_unwind(|| fetch(id)) else {
        return 1;
    };
    let pixels: Box<[u8]> = frame.data().to_vec().into_boxed_slice();
    let size = pixels.len();
    let raw = Box::into_raw(pixels).cast::<u8>();
    // SAFETY: the pointers were checked for null above and the caller guarantees they are
    // valid for writes.
    unsafe {
        *width = frame.width();
        *height = frame.height();
        *data = raw;
        *len = size;
    }
    0
}

/// Releases a buffer from [`reframe_provider_image`].
///
/// # Safety
/// `data` and `len` must be exactly what `reframe_provider_image` returned, released once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reframe_provider_free(data: *mut u8, len: usize) {
    if data.is_null() {
        return;
    }
    // SAFETY: the buffer was made by `Box::<[u8]>::into_raw` with this length.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(data, len)) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::{Project, Ticks};
    use reframe_session::events::Events;
    use reframe_session::preview::{FrameProvider, MediaContext};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::Duration;

    /// The hub is process-global, so tests that set it must not run at the same time.
    pub(crate) static HUB_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn fetch_without_a_hub_is_an_error_and_with_one_serves_frames() {
        let _guard = HUB_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_active_hub(None);
        assert!(fetch("frames/1").is_err());

        let events = Events::new();
        let provider = FrameProvider::start(events.sink());
        let context = Arc::new(Mutex::new(MediaContext::default()));
        set_active_hub(Some(ProviderHub::new(provider.reader(), context)));
        assert!(fetch("frames/1").is_err(), "nothing rendered yet");
        let generation = provider
            .request(reframe_session::preview::Request {
                project: Arc::new(Project::untitled()),
                root: PathBuf::from("."),
                time: Ticks::ZERO,
                scale: 0.05,
                use_proxies: false,
                playing: true,
                scopes: true,
                hdr: false,
                marks: false,
                cutout: None,
                window: None,
            })
            .unwrap();
        provider
            .wait_for(generation, Duration::from_secs(20))
            .unwrap();
        assert!(fetch(&format!("scopes/waveform/{generation}")).is_ok());
        let frame = fetch(&format!("frames/{generation}")).unwrap();
        assert!(frame.width() > 0);
        assert!(fetch("nonsense").is_err());

        // The C ABI round trip.
        let id = format!("frames/{generation}");
        let (mut w, mut h, mut data, mut len) = (0u32, 0u32, std::ptr::null_mut(), 0usize);
        // SAFETY: valid pointers to locals and a valid id buffer.
        let status = unsafe {
            reframe_provider_image(
                id.as_ptr().cast(),
                id.len(),
                &mut w,
                &mut h,
                &mut data,
                &mut len,
            )
        };
        assert_eq!(status, 0);
        assert_eq!((w, h), (frame.width(), frame.height()));
        assert_eq!(len, frame.data().len());
        // SAFETY: the buffer is released once with the length it was returned with.
        unsafe { reframe_provider_free(data, len) };
        // SAFETY: null is explicitly allowed.
        unsafe { reframe_provider_free(std::ptr::null_mut(), 0) };
        set_active_hub(None);
    }

    #[test]
    fn the_c_abi_rejects_bad_arguments() {
        let _guard = HUB_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_active_hub(None);
        let (mut w, mut h, mut data, mut len) = (0u32, 0u32, std::ptr::null_mut(), 0usize);
        let id = "frames/1";
        // SAFETY: valid pointers; the null cases are what is being tested.
        unsafe {
            assert_eq!(
                reframe_provider_image(std::ptr::null(), 0, &mut w, &mut h, &mut data, &mut len),
                1
            );
            assert_eq!(
                reframe_provider_image(
                    id.as_ptr().cast(),
                    id.len(),
                    std::ptr::null_mut(),
                    &mut h,
                    &mut data,
                    &mut len
                ),
                1
            );
            assert_eq!(
                reframe_provider_image(
                    id.as_ptr().cast(),
                    id.len(),
                    &mut w,
                    &mut h,
                    &mut data,
                    &mut len
                ),
                1
            );
            let bad = [0xffu8, 0xfe];
            assert_eq!(
                reframe_provider_image(bad.as_ptr().cast(), 2, &mut w, &mut h, &mut data, &mut len),
                1
            );
        }
    }
}
