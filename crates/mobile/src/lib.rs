//! Android and iOS entry points of the Reframe editor.
//!
//! * Android: Qt's loader `dlopen`s `libreframe_mobile_<abi>.so` and calls its exported `main`.
//! * iOS: the Xcode-built executable (`ios/main.mm`) links this static library and calls
//!   `reframe_ios_main` from its own `main`, so the two do not collide.
//!
//! Both run the shared shell in `reframe-app` with the `argv` they are given (Rust's std does not
//! capture the arguments of a `dlopen`ed library). On desktop targets this crate exports nothing.

#[cfg(any(target_os = "android", target_os = "ios"))]
use std::ffi::{CStr, c_char, c_int};

/// Copies a C `argv` into owned byte strings.
///
/// # Safety
/// `argv` must hold `argc` valid NUL-terminated strings, as the C `main` contract guarantees.
#[cfg(any(target_os = "android", target_os = "ios"))]
unsafe fn c_args(argc: c_int, argv: *const *const c_char) -> Vec<Vec<u8>> {
    (0..usize::try_from(argc).unwrap_or(0))
        // SAFETY: `i < argc`, so `argv.add(i)` is in bounds and points at a NUL-terminated string.
        .map(|i| unsafe { CStr::from_ptr(*argv.add(i)) }.to_bytes().to_vec())
        .collect()
}

/// The process entry point Qt's Android loader looks up; `argv` comes from the launching intent.
///
/// # Safety
/// Called by Qt's loader with a valid `argc`/`argv` pair.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(argc: c_int, argv: *const *const c_char) -> c_int {
    // SAFETY: forwarded from this function's contract.
    reframe_app::run_with_args(unsafe { c_args(argc, argv) })
}

/// The entry point `ios/main.mm` calls from the executable's `main`.
///
/// # Safety
/// Called with the `argc`/`argv` of the C `main`.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reframe_ios_main(argc: c_int, argv: *const *const c_char) -> c_int {
    // SAFETY: forwarded from this function's contract.
    reframe_app::run_with_args(unsafe { c_args(argc, argv) })
}
