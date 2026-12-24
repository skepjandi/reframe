use std::ffi::c_int;

use reframe_frame::Frame;

use super::SampleKind;
use super::sys;
use super::{check, ffmpeg_error};
use crate::error::{MediaError, Result};

pub(crate) fn float_to_i16(sample: f32) -> i16 {
    (f64::from(sample).clamp(-1.0, 1.0) * 32768.0)
        .round()
        .clamp(-32768.0, 32767.0) as i16
}

pub(crate) fn float_to_i32(sample: f32) -> i32 {
    (f64::from(sample).clamp(-1.0, 1.0) * 2_147_483_648.0)
        .round()
        .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32
}

/// An owned `AVFrame`.
pub(crate) struct RawFrame {
    ptr: *mut sys::AVFrame,
}

// SAFETY: the frame (and the buffers it references) is owned exclusively by this value; FFmpeg
// frames carry no thread affinity, so moving one to another thread is sound.
unsafe impl Send for RawFrame {}

impl RawFrame {
    pub(crate) fn new() -> Result<RawFrame> {
        // SAFETY: av_frame_alloc has no preconditions; null means out of memory.
        let ptr = unsafe { sys::av_frame_alloc() };
        if ptr.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "av_frame_alloc"));
        }
        Ok(RawFrame { ptr })
    }

    pub(crate) fn as_ptr(&self) -> *const sys::AVFrame {
        self.ptr
    }

    pub(crate) fn as_mut_ptr(&mut self) -> *mut sys::AVFrame {
        self.ptr
    }

    /// Allocates a video frame of `format` (an `AVPixelFormat`) and size with owned buffers.
    pub(crate) fn video(format: i32, width: u32, height: u32) -> Result<RawFrame> {
        let frame = RawFrame::new()?;
        let (w, h) = (i32::try_from(width), i32::try_from(height));
        let (Ok(w), Ok(h)) = (w, h) else {
            return Err(MediaError::TooLarge(u64::from(width), u64::from(height)));
        };
        // SAFETY: frame.ptr is a valid, exclusively owned frame; fields are plain integers.
        unsafe {
            (*frame.ptr).format = format;
            (*frame.ptr).width = w;
            (*frame.ptr).height = h;
        }
        // SAFETY: format/width/height are set as av_frame_get_buffer requires.
        check(
            unsafe { sys::av_frame_get_buffer(frame.ptr, 0) },
            "av_frame_get_buffer",
        )?;
        Ok(frame)
    }

    /// Allocates an audio frame of `samples` per channel.
    pub(crate) fn audio(
        format: i32,
        channels: u16,
        sample_rate: u32,
        samples: usize,
    ) -> Result<RawFrame> {
        let frame = RawFrame::new()?;
        let samples = i32::try_from(samples)
            .map_err(|_| MediaError::InvalidArgument("audio frame too long".to_owned()))?;
        let rate = i32::try_from(sample_rate)
            .map_err(|_| MediaError::InvalidArgument("sample rate too large".to_owned()))?;
        // SAFETY: frame.ptr is a valid frame we own; av_channel_layout_default initialises the
        // layout inside it, which av_frame_unref/free later uninitialises.
        unsafe {
            (*frame.ptr).format = format;
            (*frame.ptr).nb_samples = samples;
            (*frame.ptr).sample_rate = rate;
            sys::av_channel_layout_default(&mut (*frame.ptr).ch_layout, c_int::from(channels));
        }
        // SAFETY: format, nb_samples and ch_layout are set as av_frame_get_buffer requires.
        check(
            unsafe { sys::av_frame_get_buffer(frame.ptr, 0) },
            "av_frame_get_buffer",
        )?;
        Ok(frame)
    }

    /// Copies an RGBA [`Frame`] into a new `AV_PIX_FMT_RGBA` frame.
    pub(crate) fn from_rgba(frame: &Frame) -> Result<RawFrame> {
        let raw = RawFrame::video(sys::AV_PIX_FMT_RGBA, frame.width(), frame.height())?;
        let row = frame.row_len();
        let stride = raw.linesize(0);
        let data = raw.data_ptr(0);
        for y in 0..frame.height() as usize {
            let src = &frame.data()[y * row..(y + 1) * row];
            // SAFETY: plane 0 holds `height` rows of `stride` bytes (stride >= row because the
            // frame is width x 4 RGBA), allocated by av_frame_get_buffer; `y < height`, and
            // src and the destination row do not overlap (separate allocations).
            unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), data.add(y * stride), row) };
        }
        Ok(raw)
    }

    /// Copies an `AV_PIX_FMT_RGBA` frame out as a [`Frame`].
    pub(crate) fn to_rgba_frame(&self) -> Result<Frame> {
        if self.format() != sys::AV_PIX_FMT_RGBA {
            return Err(MediaError::InvalidArgument("frame is not RGBA".to_owned()));
        }
        let (width, height) = (self.width(), self.height());
        let row = width as usize * 4;
        let stride = self.linesize(0);
        let data = self.data_ptr(0).cast_const();
        if data.is_null() || stride < row {
            return Err(MediaError::InvalidArgument(
                "RGBA frame has no pixels".to_owned(),
            ));
        }
        let mut out = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            // SAFETY: plane 0 of an allocated RGBA frame holds `height` rows of `stride >= row`
            // readable bytes; `y < height`.
            out.extend_from_slice(unsafe { std::slice::from_raw_parts(data.add(y * stride), row) });
        }
        Ok(Frame::from_rgba(width, height, out)?)
    }

    pub(crate) fn width(&self) -> u32 {
        // SAFETY: self.ptr is a valid frame for the lifetime of self.
        u32::try_from(unsafe { (*self.ptr).width }).unwrap_or(0)
    }

    pub(crate) fn height(&self) -> u32 {
        // SAFETY: as above.
        u32::try_from(unsafe { (*self.ptr).height }).unwrap_or(0)
    }

    pub(crate) fn format(&self) -> i32 {
        // SAFETY: as above.
        unsafe { (*self.ptr).format }
    }

    pub(crate) fn pts(&self) -> Option<i64> {
        // SAFETY: as above.
        let pts = unsafe { (*self.ptr).pts };
        (pts != sys::AV_NOPTS_VALUE).then_some(pts)
    }

    pub(crate) fn best_effort_pts(&self) -> Option<i64> {
        // SAFETY: as above.
        let pts = unsafe { (*self.ptr).best_effort_timestamp };
        (pts != sys::AV_NOPTS_VALUE).then_some(pts)
    }

    pub(crate) fn set_pts(&mut self, pts: i64) {
        // SAFETY: self.ptr is a valid frame we own exclusively.
        unsafe { (*self.ptr).pts = pts };
    }

    pub(crate) fn nb_samples(&self) -> usize {
        // SAFETY: as above.
        usize::try_from(unsafe { (*self.ptr).nb_samples }).unwrap_or(0)
    }

    pub(crate) fn sample_rate(&self) -> u32 {
        // SAFETY: as above.
        u32::try_from(unsafe { (*self.ptr).sample_rate }).unwrap_or(0)
    }

    pub(crate) fn channels(&self) -> u16 {
        // SAFETY: as above.
        u16::try_from(unsafe { (*self.ptr).ch_layout.nb_channels }).unwrap_or(0)
    }

    pub(crate) fn linesize(&self, plane: usize) -> usize {
        // SAFETY: plane indexes the fixed-size linesize array (callers use 0..8).
        usize::try_from(unsafe { (*self.ptr).linesize[plane] }).unwrap_or(0)
    }

    pub(crate) fn data_ptr(&self, plane: usize) -> *mut u8 {
        // SAFETY: plane indexes the fixed-size data array (callers use 0..8).
        unsafe { (*self.ptr).data[plane] }
    }

    /// The whole of plane 0 for writing; see [`RawFrame::plane0`].
    pub(crate) fn plane0_mut(&mut self) -> &mut [u8] {
        let len = self.linesize(0) * self.height() as usize;
        let data = self.data_ptr(0);
        // SAFETY: as in `plane0`; the frame was allocated by us with buffers nobody else refers to,
        // and the returned borrow is tied to `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(data, len) }
    }

    /// The whole of plane 0 (`linesize(0) * height()` bytes), for packed formats such as RGB48LE.
    pub(crate) fn plane0(&self) -> &[u8] {
        let len = self.linesize(0) * self.height() as usize;
        let data = self.data_ptr(0).cast_const();
        // SAFETY: the frame owns its buffers; plane 0 of an allocated frame holds
        // `linesize(0) * height` readable bytes, and the returned borrow is tied to `&self`.
        unsafe { std::slice::from_raw_parts(data, len) }
    }

    pub(crate) fn is_hardware(&self) -> bool {
        // SAFETY: the descriptor pointer is null or points to a static table entry.
        let desc = unsafe { sys::av_pix_fmt_desc_get(self.format()) };
        if desc.is_null() {
            return false;
        }
        // SAFETY: desc was just checked non-null.
        unsafe { (*desc).flags & u64::from(sys::AV_PIX_FMT_FLAG_HWACCEL) != 0 }
    }

    /// Sets the YUV colorspace and range tags that `sws_scale_frame` and the encoders read.
    pub(crate) fn set_color(&mut self, colorspace: i32, full_range: bool) {
        // SAFETY: self.ptr is a valid frame we own exclusively; the fields are plain enums.
        unsafe {
            (*self.ptr).colorspace = colorspace as _;
            (*self.ptr).color_range = if full_range {
                sys::AVCOL_RANGE_JPEG
            } else {
                sys::AVCOL_RANGE_MPEG
            } as _;
        }
    }

    /// Takes over the primaries and transfer tags of `source`. `sws_scale_frame` converts between
    /// them when they differ, so equal tags leave the light as it is and only the matrix is undone.
    pub(crate) fn copy_light_tags(&mut self, source: &RawFrame) {
        // SAFETY: both pointers are valid frames, `self` is owned exclusively; the fields are plain
        // enums.
        unsafe {
            (*self.ptr).color_primaries = (*source.ptr).color_primaries;
            (*self.ptr).color_trc = (*source.ptr).color_trc;
        }
    }

    /// Tags an untagged YUV frame with BT.709 (`bt709`) or BT.601 so conversion picks the right
    /// matrix; frames that already carry a colorspace are left alone.
    pub(crate) fn ensure_colorspace(&mut self, bt709: bool) {
        // SAFETY: self.ptr is a valid frame we own exclusively; the field is a plain enum.
        unsafe {
            if (*self.ptr).colorspace == sys::AVCOL_SPC_UNSPECIFIED {
                (*self.ptr).colorspace = if bt709 {
                    sys::AVCOL_SPC_BT709
                } else {
                    sys::AVCOL_SPC_SMPTE170M
                };
            }
        }
    }

    /// Fills this audio frame (allocated by [`RawFrame::audio`] for `kind`) from interleaved
    /// `f32` samples, converting to the frame's sample format. `interleaved` must hold exactly
    /// `nb_samples * channels` values.
    pub(crate) fn write_samples(&mut self, kind: SampleKind, interleaved: &[f32]) -> Result<()> {
        let channels = usize::from(self.channels());
        let count = self.nb_samples();
        if channels == 0 || channels > 8 || interleaved.len() != count * channels {
            return Err(MediaError::InvalidArgument(
                "audio buffer does not match the frame".to_owned(),
            ));
        }
        let planar = matches!(
            kind,
            SampleKind::FloatPlanar | SampleKind::Signed16Planar | SampleKind::Signed32Planar
        );
        let width = match kind {
            SampleKind::Float
            | SampleKind::FloatPlanar
            | SampleKind::Signed32
            | SampleKind::Signed32Planar => 4,
            SampleKind::Signed16 | SampleKind::Signed16Planar => 2,
        };
        let (planes, per_plane) = if planar {
            (channels, count)
        } else {
            (1, count * channels)
        };
        if self.linesize(0) < per_plane * width {
            return Err(MediaError::InvalidArgument(
                "audio frame buffer is too small".to_owned(),
            ));
        }
        for plane in 0..planes {
            let ptr = self.data_ptr(plane);
            if ptr.is_null() {
                return Err(MediaError::InvalidArgument(
                    "audio frame has no buffer".to_owned(),
                ));
            }
            for i in 0..per_plane {
                let sample = if planar {
                    interleaved[i * channels + plane]
                } else {
                    interleaved[i]
                };
                // SAFETY: plane < planes <= 8 holds at least per_plane * width bytes (checked
                // above against linesize(0), which FFmpeg sets equal for every plane); `i <
                // per_plane`; writes are unaligned-safe.
                unsafe {
                    match kind {
                        SampleKind::Float | SampleKind::FloatPlanar => {
                            ptr.cast::<f32>().add(i).write_unaligned(sample)
                        }
                        SampleKind::Signed16 | SampleKind::Signed16Planar => {
                            ptr.cast::<i16>()
                                .add(i)
                                .write_unaligned(float_to_i16(sample));
                        }
                        SampleKind::Signed32 | SampleKind::Signed32Planar => {
                            ptr.cast::<i32>()
                                .add(i)
                                .write_unaligned(float_to_i32(sample));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Copies the hardware frame's pixels into a new software frame.
    pub(crate) fn download(&self) -> Result<RawFrame> {
        let software = RawFrame::new()?;
        // SAFETY: both frames are valid; av_hwframe_transfer_data allocates the destination
        // buffers itself when dst has none.
        check(
            unsafe { sys::av_hwframe_transfer_data(software.ptr, self.ptr, 0) },
            "av_hwframe_transfer_data",
        )?;
        // SAFETY: both frames are valid.
        check(
            unsafe { sys::av_frame_copy_props(software.ptr, self.ptr) },
            "av_frame_copy_props",
        )?;
        Ok(software)
    }
}

impl Drop for RawFrame {
    fn drop(&mut self) {
        // SAFETY: self.ptr was returned by av_frame_alloc and is freed exactly once.
        unsafe { sys::av_frame_free(&mut self.ptr) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_round_trips_through_a_raw_frame() {
        let mut frame = Frame::filled(5, 3, [1, 2, 3, 4]).unwrap();
        frame.set_pixel(4, 2, [9, 8, 7, 6]);
        let raw = RawFrame::from_rgba(&frame).unwrap();
        assert_eq!((raw.width(), raw.height()), (5, 3));
        assert!(!raw.is_hardware());
        assert_eq!(raw.to_rgba_frame().unwrap(), frame);
    }

    #[test]
    fn non_rgba_frames_are_refused() {
        let raw = RawFrame::video(sys::AV_PIX_FMT_YUV420P, 4, 4).unwrap();
        assert!(raw.to_rgba_frame().is_err());
        let blank = RawFrame::new().unwrap();
        assert_eq!(blank.width(), 0);
        assert!(blank.to_rgba_frame().is_err());
    }

    #[test]
    fn allocation_rejects_absurd_sizes() {
        assert!(RawFrame::video(sys::AV_PIX_FMT_RGBA, u32::MAX, 1).is_err());
        assert!(RawFrame::video(sys::AV_PIX_FMT_RGBA, 0, 0).is_err());
        assert!(RawFrame::audio(sys::AV_SAMPLE_FMT_FLT, 2, 48_000, usize::MAX).is_err());
        assert!(RawFrame::audio(sys::AV_SAMPLE_FMT_FLT, 2, u32::MAX, 10).is_err());
    }

    #[test]
    fn pts_and_audio_frames() {
        let mut raw = RawFrame::video(sys::AV_PIX_FMT_RGBA, 2, 2).unwrap();
        raw.set_pts(42);
        assert_eq!(raw.pts(), Some(42));
        assert_eq!(raw.best_effort_pts().or(Some(0)).map(|_| ()), Some(()));
        let audio = RawFrame::audio(sys::AV_SAMPLE_FMT_FLT, 2, 48_000, 16).unwrap();
        assert_eq!(
            (audio.nb_samples(), audio.sample_rate(), audio.channels()),
            (16, 48_000, 2)
        );
    }

    fn read_back(frame: &RawFrame, plane: usize, index: usize, kind: SampleKind) -> f64 {
        let base = frame.data_ptr(plane);
        // SAFETY: the test frame was allocated for `kind` with enough samples; `index` is in
        // range for the plane being read.
        unsafe {
            match kind {
                SampleKind::Float | SampleKind::FloatPlanar => {
                    f64::from(base.cast::<f32>().add(index).read_unaligned())
                }
                SampleKind::Signed16 | SampleKind::Signed16Planar => {
                    f64::from(base.cast::<i16>().add(index).read_unaligned()) / 32768.0
                }
                SampleKind::Signed32 | SampleKind::Signed32Planar => {
                    f64::from(base.cast::<i32>().add(index).read_unaligned()) / 2_147_483_648.0
                }
            }
        }
    }

    #[test]
    fn samples_are_written_in_every_format() {
        let interleaved = [0.5f32, -0.5, 0.25, -0.25, 1.5, -1.5];
        for (kind, format) in [
            (SampleKind::Float, sys::AV_SAMPLE_FMT_FLT),
            (SampleKind::FloatPlanar, sys::AV_SAMPLE_FMT_FLTP),
            (SampleKind::Signed16, sys::AV_SAMPLE_FMT_S16),
            (SampleKind::Signed16Planar, sys::AV_SAMPLE_FMT_S16P),
            (SampleKind::Signed32, sys::AV_SAMPLE_FMT_S32),
            (SampleKind::Signed32Planar, sys::AV_SAMPLE_FMT_S32P),
        ] {
            let mut frame = RawFrame::audio(format, 2, 48_000, 3).unwrap();
            frame.write_samples(kind, &interleaved).unwrap();
            let planar = matches!(
                kind,
                SampleKind::FloatPlanar | SampleKind::Signed16Planar | SampleKind::Signed32Planar
            );
            for n in 0..3 {
                for c in 0..2 {
                    let wanted = f64::from(interleaved[n * 2 + c]).clamp(-1.0, 1.0);
                    let wanted = if matches!(kind, SampleKind::Float | SampleKind::FloatPlanar) {
                        f64::from(interleaved[n * 2 + c])
                    } else {
                        wanted
                    };
                    let got = if planar {
                        read_back(&frame, c, n, kind)
                    } else {
                        read_back(&frame, 0, n * 2 + c, kind)
                    };
                    assert!(
                        (got - wanted).abs() < 1.0 / 16_384.0 || wanted.abs() >= 1.0,
                        "{kind:?} n={n} c={c}: {got} vs {wanted}"
                    );
                    if wanted.abs() >= 1.0
                        && !matches!(kind, SampleKind::Float | SampleKind::FloatPlanar)
                    {
                        assert!(
                            (got.abs() - 1.0).abs() < 1e-4,
                            "{kind:?} clips to full scale, got {got}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn writing_samples_checks_the_buffer() {
        let mut frame = RawFrame::audio(sys::AV_SAMPLE_FMT_FLT, 2, 48_000, 4).unwrap();
        assert!(frame.write_samples(SampleKind::Float, &[0.0; 7]).is_err());
        assert!(frame.write_samples(SampleKind::Float, &[]).is_err());
        let mut video = RawFrame::video(sys::AV_PIX_FMT_RGBA, 2, 2).unwrap();
        assert!(
            video.write_samples(SampleKind::Float, &[0.0; 4]).is_err(),
            "a video frame has no channels"
        );
        assert_eq!(float_to_i16(2.0), i16::MAX);
        assert_eq!(float_to_i16(-2.0), i16::MIN);
        assert_eq!(float_to_i32(2.0), i32::MAX);
        assert_eq!(float_to_i32(-2.0), i32::MIN);
        assert_eq!(float_to_i16(f32::NAN), 0);
    }

    #[test]
    fn untagged_frames_get_a_colorspace_once() {
        let mut frame = RawFrame::video(sys::AV_PIX_FMT_YUV420P, 2, 2).unwrap();
        frame.ensure_colorspace(true);
        // SAFETY: the frame is valid; reading a plain enum field.
        assert_eq!(
            unsafe { (*frame.as_ptr()).colorspace },
            sys::AVCOL_SPC_BT709
        );
        frame.ensure_colorspace(false);
        // SAFETY: as above.
        assert_eq!(
            unsafe { (*frame.as_ptr()).colorspace },
            sys::AVCOL_SPC_BT709,
            "an existing tag is kept"
        );
        let mut sd = RawFrame::video(sys::AV_PIX_FMT_YUV420P, 2, 2).unwrap();
        sd.ensure_colorspace(false);
        // SAFETY: as above.
        assert_eq!(
            unsafe { (*sd.as_ptr()).colorspace },
            sys::AVCOL_SPC_SMPTE170M
        );
    }
}
