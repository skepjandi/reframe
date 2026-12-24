//! What a phone reports about itself: heat, power saving, too little memory.
//!
//! * Android: `android/package/src/surf/reframe/Device.java`, through `cpp/background_android.cpp`.
//! * iOS: `ios/device.mm`.
//!
//! Desktops report nothing and count as calm. The network is not looked at: that needs a permission on
//! Android, and nothing large is sent (pictures for the agent are made small on every device).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use reframe_session::strain::Strain;

static STRAIN: AtomicI32 = AtomicI32::new(0);
static MEMORY_LOW: AtomicBool = AtomicBool::new(false);
static WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

#[cfg(any(target_os = "ios", target_os = "android"))]
unsafe extern "C" {
    /// Begins to report, at once and on every change, through the two functions below.
    fn reframe_device_watch();
}

/// Begins to follow the device. `wake` is called, on any thread, when something changed.
pub fn watch(wake: impl Fn() + Send + Sync + 'static) {
    // One window for the life of the process.
    let _first = WAKE.set(Box::new(wake)).is_ok();
    #[cfg(any(target_os = "ios", target_os = "android"))]
    if _first {
        // SAFETY: the platform glue linked into this binary takes nothing and has no preconditions.
        unsafe { reframe_device_watch() }
    }
}

fn wake() {
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

pub fn strain() -> Strain {
    match STRAIN.load(Ordering::Relaxed) {
        ..=0 => Strain::Calm,
        1 => Strain::Warm,
        _ => Strain::Hot,
    }
}

/// Whether memory ran short since the last call.
pub fn take_memory_low() -> bool {
    MEMORY_LOW.swap(false, Ordering::Relaxed)
}

/// 0 is calm, 1 warm or saving power, 2 hot. Called by the platform glue on any thread.
#[unsafe(no_mangle)]
pub extern "C" fn reframe_device_strain(level: i32) {
    if STRAIN.swap(level, Ordering::Relaxed) != level {
        wake();
    }
}

/// Called by the platform glue on any thread.
#[unsafe(no_mangle)]
pub extern "C" fn reframe_device_memory_low() {
    MEMORY_LOW.store(true, Ordering::Relaxed);
    wake();
}
