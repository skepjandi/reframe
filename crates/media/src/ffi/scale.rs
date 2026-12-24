use std::ffi::c_int;

use super::frame::RawFrame;
use super::sys;
use super::{check, cstring, ffmpeg_error};
use crate::error::{MediaError, Result};

/// Threads that convert one picture. More gain little: the memory is the limit.
const MAX_THREADS: usize = 4;

/// Pixel-format conversion and scaling (`libswscale`), with colour handled from the frame tags.
pub(crate) struct Scaler {
    ctx: *mut sys::SwsContext,
}

// SAFETY: the context is owned exclusively and has no thread affinity.
unsafe impl Send for Scaler {}

impl Scaler {
    pub(crate) fn new() -> Result<Scaler> {
        // SAFETY: sws_alloc_context has no preconditions; null means out of memory.
        let ctx = unsafe { sys::sws_alloc_context() };
        if ctx.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "sws_alloc_context"));
        }
        let name = cstring("sws_flags")?;
        let value = cstring("bicubic+accurate_rnd+full_chroma_int")?;
        // SAFETY: ctx is a valid SwsContext (an AVClass-first struct) and both strings are
        // NUL-terminated; av_opt_set copies the value.
        let code = unsafe { sys::av_opt_set(ctx.cast(), name.as_ptr(), value.as_ptr(), 0) };
        let scaler = Scaler { ctx };
        check(code, "sws flags")?;
        // The rows of a picture are shared out; each comes out as it would alone.
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let name = cstring("threads")?;
        // SAFETY: as above.
        let code = unsafe {
            let threads = threads.min(MAX_THREADS) as i64;
            sys::av_opt_set_int(scaler.ctx.cast(), name.as_ptr(), threads, 0)
        };
        check(code, "sws threads")?;
        Ok(scaler)
    }

    /// Converts and scales `src` into `dst`, which must be allocated with its target format and
    /// size. Source and destination colour tags drive the matrix and range.
    pub(crate) fn convert(&mut self, src: &RawFrame, dst: &mut RawFrame) -> Result<()> {
        // SAFETY: ctx, src and dst are valid; dst has buffers for its declared format and size.
        let code = unsafe { sys::sws_scale_frame(self.ctx, dst.as_mut_ptr(), src.as_ptr()) };
        check(code, "sws_scale_frame").map(|_| ())
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: ctx came from sws_alloc_context and is freed exactly once.
        unsafe { sys::sws_free_context(&mut self.ctx) };
    }
}

/// Converts decoded audio of any layout/format/rate to interleaved `f32` at a target rate and
/// channel count (`libswresample`).
pub(crate) struct Resampler {
    ctx: *mut sys::SwrContext,
    channels_out: u16,
}

// SAFETY: the context is owned exclusively and has no thread affinity.
unsafe impl Send for Resampler {}

impl Resampler {
    /// `input` supplies the source format, rate and channel layout.
    pub(crate) fn new(input: &RawFrame, sample_rate: u32, channels: u16) -> Result<Resampler> {
        // SAFETY: an all-zero AVChannelLayout is FFmpeg's documented uninitialised state.
        let mut out_layout: sys::AVChannelLayout = unsafe { std::mem::zeroed() };
        // SAFETY: out_layout is a zeroed AVChannelLayout; av_channel_layout_default initialises
        // it to the default layout for `channels` (1..=8 validated by the caller).
        unsafe { sys::av_channel_layout_default(&mut out_layout, c_int::from(channels)) };
        // SAFETY: as above.
        let mut in_layout: sys::AVChannelLayout = unsafe { std::mem::zeroed() };
        // SAFETY: input.as_ptr() is a valid frame; av_channel_layout_copy deep-copies its
        // layout into in_layout, which we uninit below.
        let copied =
            unsafe { sys::av_channel_layout_copy(&mut in_layout, &(*input.as_ptr()).ch_layout) };
        if copied < 0 || in_layout.order == sys::AV_CHANNEL_ORDER_UNSPEC {
            let n = input.channels().max(1);
            // SAFETY: in_layout is valid (zeroed or copied); uninit then default-init it.
            unsafe {
                sys::av_channel_layout_uninit(&mut in_layout);
                sys::av_channel_layout_default(&mut in_layout, c_int::from(n));
            }
        }
        let in_channels = in_layout.nb_channels;
        let rate_out = c_int::try_from(sample_rate)
            .map_err(|_| MediaError::InvalidArgument("sample rate too large".to_owned()))?;
        let rate_in = c_int::try_from(input.sample_rate())
            .map_err(|_| MediaError::InvalidArgument("sample rate too large".to_owned()))?;
        let mut ctx: *mut sys::SwrContext = std::ptr::null_mut();
        // SAFETY: both layouts are initialised; swr_alloc_set_opts2 allocates ctx on success and
        // copies the layouts.
        let code = unsafe {
            sys::swr_alloc_set_opts2(
                &mut ctx,
                &out_layout,
                sys::AV_SAMPLE_FMT_FLT,
                rate_out,
                &in_layout,
                input.format(),
                rate_in,
                0,
                std::ptr::null_mut(),
            )
        };
        // SAFETY: the layouts were initialised above and are no longer needed.
        unsafe {
            sys::av_channel_layout_uninit(&mut in_layout);
            sys::av_channel_layout_uninit(&mut out_layout);
        }
        check(code, "swr_alloc_set_opts2")?;
        let resampler = Resampler {
            ctx,
            channels_out: channels,
        };
        resampler.configure_mixing(in_channels, channels)?;
        // SAFETY: ctx was allocated and configured above.
        check(unsafe { sys::swr_init(resampler.ctx) }, "swr_init")?;
        Ok(resampler)
    }

    /// Downmixes keep the level instead of clipping (stereo to mono averages) and mono is
    /// duplicated at full level to both stereo channels.
    fn configure_mixing(&self, channels_in: c_int, channels_out: u16) -> Result<()> {
        let name = cstring("rematrix_maxval")?;
        // SAFETY: ctx is a valid, not yet initialised SwrContext (an AVClass-first struct) and
        // the option name is NUL-terminated.
        check(
            unsafe { sys::av_opt_set_double(self.ctx.cast(), name.as_ptr(), 1.0, 0) },
            "rematrix_maxval",
        )?;
        let matrix: &[f64] = match (channels_in, channels_out) {
            (2, 1) => &[0.5, 0.5],
            (1, 2) => &[1.0, 1.0],
            _ => return Ok(()),
        };
        // SAFETY: the matrix has channels_out rows of channels_in coefficients (stride =
        // channels_in) for exactly these layouts; swr copies it.
        check(
            unsafe { sys::swr_set_matrix(self.ctx, matrix.as_ptr(), channels_in) },
            "swr_set_matrix",
        )
        .map(|_| ())
    }

    /// Feeds `input` (or flushes with `None`) and appends interleaved output samples to `out`.
    pub(crate) fn convert(&mut self, input: Option<&RawFrame>, out: &mut Vec<f32>) -> Result<()> {
        let channels = usize::from(self.channels_out);
        let (in_data, in_count) = match input {
            // SAFETY: the frame is valid; its `extended_data` points at its channel planes.
            Some(frame) => (
                unsafe { (*frame.as_ptr()).extended_data }.cast_const(),
                frame.nb_samples(),
            ),
            None => (std::ptr::null(), 0),
        };
        let in_count_c = c_int::try_from(in_count)
            .map_err(|_| MediaError::InvalidArgument("audio frame too long".to_owned()))?;
        // SAFETY: ctx is initialised.
        let capacity = check(
            unsafe { sys::swr_get_out_samples(self.ctx, in_count_c) },
            "swr_get_out_samples",
        )?;
        let capacity = usize::try_from(capacity).unwrap_or(0).max(1) + 64;
        let start = out.len();
        out.resize(start + capacity * channels, 0.0);
        let mut plane = out[start..].as_mut_ptr().cast::<u8>();
        // SAFETY: `plane` addresses capacity*channels f32 (interleaved output needs one plane);
        // `in_data` is null with zero count (flush) or a frame's valid channel planes holding
        // `in_count` samples each; swr_convert writes at most `capacity` samples per channel.
        let produced = unsafe {
            sys::swr_convert(
                self.ctx,
                &raw mut plane,
                capacity as c_int,
                in_data.cast(),
                in_count_c,
            )
        };
        let produced = check(produced, "swr_convert")?;
        out.truncate(start + usize::try_from(produced).unwrap_or(0) * channels);
        Ok(())
    }

    /// Drains buffered samples at the end of the stream.
    pub(crate) fn flush(&mut self, out: &mut Vec<f32>) -> Result<()> {
        loop {
            let before = out.len();
            self.convert(None, out)?;
            if out.len() == before {
                return Ok(());
            }
        }
    }
}

impl Drop for Resampler {
    fn drop(&mut self) {
        // SAFETY: ctx came from swr_alloc_set_opts2 and is freed exactly once.
        unsafe { sys::swr_free(&mut self.ctx) };
    }
}

#[cfg(test)]
mod tests {
    use super::super::SampleKind;
    use super::*;

    fn tone_samples(channels: u16, n: usize) -> Vec<f32> {
        (0..n * usize::from(channels))
            .map(|i| (i / usize::from(channels)) as f32 / n as f32)
            .collect()
    }

    fn tone_frame(rate: u32, channels: u16, n: usize) -> RawFrame {
        let mut frame = RawFrame::audio(sys::AV_SAMPLE_FMT_FLT, channels, rate, n).unwrap();
        frame
            .write_samples(SampleKind::Float, &tone_samples(channels, n))
            .unwrap();
        frame
    }

    #[test]
    fn same_format_resampling_is_exact() {
        let frame = tone_frame(48_000, 2, 480);
        let mut r = Resampler::new(&frame, 48_000, 2).unwrap();
        let mut out = Vec::new();
        r.convert(Some(&frame), &mut out).unwrap();
        r.flush(&mut out).unwrap();
        assert_eq!(out.len(), 960);
        assert_eq!(out, tone_samples(2, 480));
    }

    #[test]
    fn upmix_and_rate_change() {
        let frame = tone_frame(24_000, 1, 2400);
        let mut r = Resampler::new(&frame, 48_000, 2).unwrap();
        let mut out = Vec::new();
        r.convert(Some(&frame), &mut out).unwrap();
        r.flush(&mut out).unwrap();
        let frames = out.len() / 2;
        assert!((frames as i64 - 4800).abs() <= 2, "{frames}");
        assert!(out.chunks(2).all(|c| c[0] == c[1]));
    }

    #[test]
    fn scaler_converts_rgba_to_yuv_and_back() {
        let src = reframe_frame::Frame::filled(8, 8, [200, 100, 50, 255]).unwrap();
        let raw = RawFrame::from_rgba(&src).unwrap();
        let mut yuv = RawFrame::video(sys::AV_PIX_FMT_YUV444P, 8, 8).unwrap();
        let mut s = Scaler::new().unwrap();
        s.convert(&raw, &mut yuv).unwrap();
        let mut back = RawFrame::video(sys::AV_PIX_FMT_RGBA, 8, 8).unwrap();
        s.convert(&yuv, &mut back).unwrap();
        let out = back.to_rgba_frame().unwrap();
        let p = out.pixel(3, 3).unwrap();
        for (a, b) in p.iter().zip([200u8, 100, 50, 255]) {
            assert!(a.abs_diff(b) <= 2, "{p:?}");
        }
    }
}
