//! How a [`crate::Renderer`] trades quality for speed. Export always renders with the defaults
//! (full scale, original media), so the options only ever apply to preview.

use reframe_media::{HdrToSdr, HwPolicy};

use crate::error::{RenderError, Result};

/// Smallest accepted preview scale: below this a canvas collapses to a few pixels.
pub const MIN_PREVIEW_SCALE: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    /// Canvas scale, `MIN_PREVIEW_SCALE..=1`. At 0.5 a 1080x1920 project renders 540x960 frames;
    /// pixel-valued properties (position, text size, mask feather) scale with it so the picture
    /// is the same composition at a smaller size.
    pub preview_scale: f64,
    /// Decode `cache/proxies/<asset id>.mp4` instead of the original when it exists.
    pub use_proxies: bool,
    /// Hardware decode policy for video assets.
    pub hardware: HwPolicy,
    /// HDR and wide-colour conversion for video assets. `Automatic` gives SDR BT.709 pictures
    /// from HLG, PQ and wide-gamut sources; `Off` hands the decoder's raw 8-bit values through.
    pub hdr_to_sdr: HdrToSdr,
    /// Place and mix layers on the graphics card where that is faster. Its pictures differ from the
    /// processor's by at most a rounding step, and from card to card.
    pub graphics_card: bool,
    /// Leave out the canvas background: what nothing covers is transparent.
    pub no_background: bool,
}

impl Default for RenderOptions {
    fn default() -> RenderOptions {
        RenderOptions {
            preview_scale: 1.0,
            use_proxies: false,
            hardware: HwPolicy::Auto,
            hdr_to_sdr: HdrToSdr::Automatic,
            graphics_card: false,
            no_background: false,
        }
    }
}

impl RenderOptions {
    /// Full-scale, original media, software decode: what export uses and what makes
    /// `render_frame` bit-reproducible across machines.
    pub fn exact() -> RenderOptions {
        RenderOptions {
            preview_scale: 1.0,
            use_proxies: false,
            hardware: HwPolicy::Off,
            hdr_to_sdr: HdrToSdr::Automatic,
            graphics_card: false,
            no_background: false,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if !(self.preview_scale.is_finite()
            && self.preview_scale >= MIN_PREVIEW_SCALE
            && self.preview_scale <= 1.0)
        {
            return Err(RenderError::InvalidOptions(format!(
                "preview_scale must be within {MIN_PREVIEW_SCALE} to 1, got {}",
                self.preview_scale
            )));
        }
        Ok(())
    }

    /// The canvas size in pixels at this scale (at least 2 on each side).
    pub fn scaled_size(&self, width: u32, height: u32) -> (u32, u32) {
        let scale = |side: u32| ((f64::from(side) * self.preview_scale).round() as u32).max(2);
        (scale(width), scale(height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_full_scale_and_valid() {
        let o = RenderOptions::default();
        assert_eq!(o.preview_scale, 1.0);
        assert!(!o.use_proxies);
        assert_eq!(o.validate().ok(), Some(()));
        assert_eq!(RenderOptions::exact().hardware, HwPolicy::Off);
        assert_eq!(RenderOptions::exact().hdr_to_sdr, HdrToSdr::Automatic);
    }

    #[test]
    fn rejects_bad_scales() {
        for scale in [
            0.0,
            -1.0,
            0.049,
            1.01,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let o = RenderOptions {
                preview_scale: scale,
                ..RenderOptions::default()
            };
            assert!(
                matches!(o.validate(), Err(RenderError::InvalidOptions(_))),
                "{scale}"
            );
        }
        for scale in [MIN_PREVIEW_SCALE, 0.5, 1.0] {
            let o = RenderOptions {
                preview_scale: scale,
                ..RenderOptions::default()
            };
            assert!(o.validate().is_ok(), "{scale}");
        }
    }

    #[test]
    fn scaled_size_rounds_and_keeps_two_pixels() {
        let half = RenderOptions {
            preview_scale: 0.5,
            ..RenderOptions::default()
        };
        assert_eq!(half.scaled_size(1080, 1920), (540, 960));
        assert_eq!(half.scaled_size(17, 33), (9, 17));
        let tiny = RenderOptions {
            preview_scale: MIN_PREVIEW_SCALE,
            ..RenderOptions::default()
        };
        assert_eq!(tiny.scaled_size(16, 16), (2, 2));
        assert_eq!(
            RenderOptions::default().scaled_size(1920, 1080),
            (1920, 1080)
        );
    }
}
