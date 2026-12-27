//! Where it is computed.

use candle_core::Device;

/// The graphics chip on Apple's systems, the processor everywhere else.
pub(crate) fn best() -> Device {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Ok(device) = Device::new_metal(0) {
        return device;
    }
    Device::Cpu
}

/// Whether [`best`] is a graphics chip.
pub fn has_graphics() -> bool {
    !best().is_cpu()
}
