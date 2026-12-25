use std::ffi::{CStr, c_int, c_void};

use super::format::{Input, Packet};
use super::frame::RawFrame;
use super::sys;
use super::{Dict, check, cstring, ffmpeg_error};
use crate::error::{MediaError, Result};
use crate::types::HwPolicy;

pub(crate) fn codec_exists(name: &str, encoder: bool) -> bool {
    let Ok(name) = cstring(name) else {
        return false;
    };
    // SAFETY: name is NUL-terminated; both finders return null or a pointer to a static codec.
    unsafe {
        if encoder {
            !sys::avcodec_find_encoder_by_name(name.as_ptr()).is_null()
        } else {
            !sys::avcodec_find_decoder_by_name(name.as_ptr()).is_null()
        }
    }
}

/// The host's hardware device type for decoding, if this build has one.
fn hardware_device_type() -> Option<sys::AVHWDeviceType> {
    if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
        Some(sys::AV_HWDEVICE_TYPE_VIDEOTOOLBOX)
    } else if cfg!(windows) {
        Some(sys::AV_HWDEVICE_TYPE_D3D11VA)
    } else if cfg!(target_os = "linux") {
        Some(sys::AV_HWDEVICE_TYPE_VAAPI)
    } else {
        None
    }
}

/// `get_format` callback: take the first hardware pixel format offered, else FFmpeg's default
/// (a software format).
unsafe extern "C" fn pick_hardware_format(
    ctx: *mut sys::AVCodecContext,
    formats: *const sys::AVPixelFormat,
) -> sys::AVPixelFormat {
    let mut at = formats;
    // SAFETY: FFmpeg passes a list terminated by AV_PIX_FMT_NONE, so every read up to and
    // including the terminator is in bounds.
    unsafe {
        while *at != sys::AV_PIX_FMT_NONE {
            let desc = sys::av_pix_fmt_desc_get(*at);
            if !desc.is_null() && (*desc).flags & u64::from(sys::AV_PIX_FMT_FLAG_HWACCEL) != 0 {
                return *at;
            }
            at = at.add(1);
        }
        sys::avcodec_default_get_format(ctx, formats)
    }
}

/// An opened decoder for one stream.
pub(crate) struct Decoder {
    ctx: *mut sys::AVCodecContext,
    /// Acts like hardware that is lost after so many packets.
    #[cfg(test)]
    pub(crate) lost_after: Option<u32>,
}

// SAFETY: owned exclusively; FFmpeg codec contexts have no thread affinity.
unsafe impl Send for Decoder {}

impl Decoder {
    pub(crate) fn open(
        input: &Input,
        stream: usize,
        time_base: (i32, i32),
        hw: HwPolicy,
    ) -> Result<Decoder> {
        let par = input
            .codec_parameters(stream)
            .ok_or_else(|| MediaError::InvalidArgument(format!("no stream {stream}")))?;
        // SAFETY: par is a valid codec-parameters pointer owned by the input.
        let (codec_id, is_video) = unsafe {
            (
                (*par).codec_id,
                (*par).codec_type == sys::AVMEDIA_TYPE_VIDEO,
            )
        };
        // FFmpeg's own decoders for VP8 and VP9 leave transparency out.
        let sees_alpha = match codec_id {
            sys::AV_CODEC_ID_VP9 if input.alpha_beside(stream) => Some(c"libvpx-vp9"),
            sys::AV_CODEC_ID_VP8 if input.alpha_beside(stream) => Some(c"libvpx"),
            _ => None,
        };
        // SAFETY: the names are NUL-terminated and avcodec_find_decoder takes any id; both return
        // null or a static codec.
        let codec = unsafe {
            let named = sees_alpha.map(|name| sys::avcodec_find_decoder_by_name(name.as_ptr()));
            match named.filter(|codec| !codec.is_null()) {
                Some(codec) => codec,
                None => sys::avcodec_find_decoder(codec_id),
            }
        };
        if codec.is_null() {
            // SAFETY: avcodec_get_name returns a static string for any id.
            let name = unsafe { CStr::from_ptr(sys::avcodec_get_name(codec_id)) }
                .to_string_lossy()
                .into_owned();
            return Err(MediaError::CodecUnavailable {
                kind: "decoder",
                name,
            });
        }
        // SAFETY: codec is non-null.
        let ctx = unsafe { sys::avcodec_alloc_context3(codec) };
        if ctx.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "avcodec_alloc_context3"));
        }
        let mut decoder = Decoder {
            ctx,
            #[cfg(test)]
            lost_after: None,
        };
        // SAFETY: ctx is a fresh context and par is valid; pkt_timebase/thread_count are plain
        // fields.
        unsafe {
            check(
                sys::avcodec_parameters_to_context(ctx, par),
                "avcodec_parameters_to_context",
            )?;
            (*ctx).pkt_timebase = sys::AVRational {
                num: time_base.0,
                den: time_base.1,
            };
            (*ctx).thread_count = 0;
        }
        if is_video && hw != HwPolicy::Off && sees_alpha.is_none() {
            decoder.attach_hardware(hw)?;
        }
        // SAFETY: ctx is configured; no options dictionary.
        check(
            unsafe { sys::avcodec_open2(decoder.ctx, codec, std::ptr::null_mut()) },
            "avcodec_open2",
        )?;
        Ok(decoder)
    }

    fn attach_hardware(&mut self, hw: HwPolicy) -> Result<()> {
        let Some(kind) = hardware_device_type() else {
            return unavailable(hw, "this platform has no hardware decode backend");
        };
        let mut device: *mut sys::AVBufferRef = std::ptr::null_mut();
        // SAFETY: device is an out-pointer; null name/options select the default device.
        let code = unsafe {
            sys::av_hwdevice_ctx_create(
                &mut device,
                kind,
                std::ptr::null(),
                std::ptr::null_mut(),
                0,
            )
        };
        if code < 0 {
            return unavailable(
                hw,
                &ffmpeg_error(code, "av_hwdevice_ctx_create").to_string(),
            );
        }
        // SAFETY: ctx is valid and not yet opened; ownership of `device` moves to the context,
        // which unrefs it when freed.
        unsafe {
            (*self.ctx).hw_device_ctx = device;
            (*self.ctx).get_format = Some(pick_hardware_format);
            (*self.ctx).thread_count = 1;
        }
        Ok(())
    }

    /// Whether it was given a device of the system to decode with.
    pub(crate) fn is_hardware(&self) -> bool {
        #[cfg(test)]
        if self.lost_after.is_some() {
            return true;
        }
        // SAFETY: ctx is an open decoder.
        unsafe { !(*self.ctx).hw_device_ctx.is_null() }
    }

    /// Sends a packet, or `None` to start draining at the end of the stream. Packets the codec
    /// rejects as corrupt are skipped.
    pub(crate) fn send(&mut self, packet: Option<&Packet>) -> Result<()> {
        #[cfg(test)]
        if let Some(left) = &mut self.lost_after {
            check(
                if *left == 0 { sys::AVERROR_UNKNOWN } else { 0 },
                "avcodec_send_packet",
            )?;
            *left -= 1;
        }
        let ptr = packet.map_or(std::ptr::null(), Packet::as_ptr);
        // SAFETY: ctx is open; ptr is null (flush) or a valid packet.
        let code = unsafe { sys::avcodec_send_packet(self.ctx, ptr) };
        if code == sys::AVERROR_INVALIDDATA || code == super::EAGAIN || code == sys::AVERROR_EOF {
            return Ok(());
        }
        check(code, "avcodec_send_packet").map(|_| ())
    }

    /// Receives one frame; `false` when the decoder needs more input or has drained.
    pub(crate) fn receive(&mut self, frame: &mut RawFrame) -> Result<bool> {
        // SAFETY: ctx is open and frame is a valid frame.
        let code = unsafe { sys::avcodec_receive_frame(self.ctx, frame.as_mut_ptr()) };
        if code == super::EAGAIN || code == sys::AVERROR_EOF {
            return Ok(false);
        }
        check(code, "avcodec_receive_frame").map(|_| true)
    }

    pub(crate) fn flush(&mut self) {
        // SAFETY: ctx is an open decoder.
        unsafe { sys::avcodec_flush_buffers(self.ctx) };
    }
}

fn unavailable(hw: HwPolicy, reason: &str) -> Result<()> {
    if hw == HwPolicy::Required {
        Err(MediaError::HardwareUnavailable {
            what: "decoding",
            reason: reason.to_owned(),
        })
    } else {
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: ctx came from avcodec_alloc_context3 and is freed exactly once (this also
        // releases the hardware device reference).
        unsafe { sys::avcodec_free_context(&mut self.ctx) };
    }
}

/// The colour labels an encoder writes into its stream.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ColorTags {
    pub primaries: sys::AVColorPrimaries,
    pub transfer: sys::AVColorTransferCharacteristic,
    pub matrix: sys::AVColorSpace,
    pub full_range: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct VideoSpec {
    pub width: u32,
    pub height: u32,
    pub time_base: (i32, i32),
    pub frame_rate: (i32, i32),
    pub gop: i32,
    /// Acceptable pixel formats, best first; the first the encoder supports wins.
    pub pixel_formats: Vec<i32>,
    /// Refuse an encoder that takes none of `pixel_formats`, instead of using one of its own.
    pub exact_format: bool,
    pub tags: Option<ColorTags>,
    pub max_b_frames: Option<i32>,
}

#[derive(Debug, Clone)]
pub(crate) struct AudioSpec {
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone)]
pub(crate) struct EncoderSpec {
    pub name: String,
    pub video: Option<VideoSpec>,
    pub audio: Option<AudioSpec>,
    pub bit_rate: i64,
    /// Constant-quality value for encoders using `global_quality` (with `qscale`).
    pub global_quality: Option<i32>,
    pub global_header: bool,
    pub options: Vec<(String, String)>,
}

/// How an audio encoder wants its samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleKind {
    Float,
    FloatPlanar,
    Signed16,
    Signed16Planar,
    Signed32,
    Signed32Planar,
}

impl SampleKind {
    pub(crate) fn from_format(format: i32) -> Option<SampleKind> {
        Some(match format {
            sys::AV_SAMPLE_FMT_FLT => SampleKind::Float,
            sys::AV_SAMPLE_FMT_FLTP => SampleKind::FloatPlanar,
            sys::AV_SAMPLE_FMT_S16 => SampleKind::Signed16,
            sys::AV_SAMPLE_FMT_S16P => SampleKind::Signed16Planar,
            sys::AV_SAMPLE_FMT_S32 => SampleKind::Signed32,
            sys::AV_SAMPLE_FMT_S32P => SampleKind::Signed32Planar,
            _ => return None,
        })
    }
}

/// An opened encoder.
pub(crate) struct EncoderContext {
    ctx: *mut sys::AVCodecContext,
    name: String,
}

// SAFETY: owned exclusively; no thread affinity.
unsafe impl Send for EncoderContext {}

impl EncoderContext {
    pub(crate) fn open(spec: &EncoderSpec) -> Result<EncoderContext> {
        super::init();
        let name = cstring(&spec.name)?;
        // SAFETY: name is NUL-terminated; returns null or a static codec.
        let codec = unsafe { sys::avcodec_find_encoder_by_name(name.as_ptr()) };
        if codec.is_null() {
            return Err(MediaError::CodecUnavailable {
                kind: "encoder",
                name: spec.name.clone(),
            });
        }
        // SAFETY: codec is non-null.
        let ctx = unsafe { sys::avcodec_alloc_context3(codec) };
        if ctx.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "avcodec_alloc_context3"));
        }
        let encoder = EncoderContext {
            ctx,
            name: spec.name.clone(),
        };
        encoder.configure(codec, spec)?;
        let mut options = Dict::new();
        for (key, value) in &spec.options {
            options.set(key, value)?;
        }
        // SAFETY: ctx is configured; options is a valid dictionary FFmpeg may consume from.
        check(
            unsafe { sys::avcodec_open2(ctx, codec, options.as_mut_ptr()) },
            "avcodec_open2",
        )?;
        Ok(encoder)
    }

    fn supported<T: Copy>(
        &self,
        codec: *const sys::AVCodec,
        config: sys::AVCodecConfig,
        terminator: impl Fn(&T) -> bool,
    ) -> Vec<T> {
        let mut out: *const c_void = std::ptr::null();
        let mut count: c_int = 0;
        // SAFETY: ctx and codec are valid; out/count are out-parameters.
        let code = unsafe {
            sys::avcodec_get_supported_config(self.ctx, codec, config, 0, &mut out, &mut count)
        };
        let mut values = Vec::new();
        if code < 0 || out.is_null() {
            return values;
        }
        let list = out.cast::<T>();
        let mut i = 0usize;
        // SAFETY: FFmpeg returns a list of `T` terminated by a sentinel for these config kinds
        // (pixel formats, sample formats); `count` is the number of entries and reads stop at the
        // sentinel or at `count` when it is non-negative.
        unsafe {
            loop {
                if count >= 0 && i >= count as usize {
                    break;
                }
                let v = *list.add(i);
                if terminator(&v) {
                    break;
                }
                values.push(v);
                i += 1;
            }
        }
        values
    }

    fn configure(&self, codec: *const sys::AVCodec, spec: &EncoderSpec) -> Result<()> {
        let ctx = self.ctx;
        if let Some(v) = &spec.video {
            let supported: Vec<i32> =
                self.supported(codec, sys::AV_CODEC_CONFIG_PIX_FORMAT, |f: &i32| {
                    *f == sys::AV_PIX_FMT_NONE
                });
            let format = v
                .pixel_formats
                .iter()
                .copied()
                .find(|f| supported.contains(f));
            if format.is_none() && v.exact_format {
                return Err(MediaError::InvalidSettings(
                    "it does not take what this file stores".to_owned(),
                ));
            }
            let format = format
                .or_else(|| supported.first().copied())
                .or_else(|| v.pixel_formats.first().copied())
                .ok_or_else(|| MediaError::InvalidSettings("no pixel format".to_owned()))?;
            let (w, h) = (c_int::try_from(v.width), c_int::try_from(v.height));
            let (Ok(w), Ok(h)) = (w, h) else {
                return Err(MediaError::TooLarge(
                    u64::from(v.width),
                    u64::from(v.height),
                ));
            };
            // SAFETY: ctx is a fresh, unopened context we own; all fields are plain values.
            unsafe {
                (*ctx).width = w;
                (*ctx).height = h;
                (*ctx).pix_fmt = format;
                (*ctx).time_base = sys::AVRational {
                    num: v.time_base.0,
                    den: v.time_base.1,
                };
                (*ctx).framerate = sys::AVRational {
                    num: v.frame_rate.0,
                    den: v.frame_rate.1,
                };
                (*ctx).gop_size = v.gop;
                if let Some(b) = v.max_b_frames {
                    (*ctx).max_b_frames = b;
                }
                if let Some(tags) = v.tags {
                    (*ctx).colorspace = tags.matrix as _;
                    (*ctx).color_primaries = tags.primaries as _;
                    (*ctx).color_trc = tags.transfer as _;
                    (*ctx).color_range = if tags.full_range {
                        sys::AVCOL_RANGE_JPEG
                    } else {
                        sys::AVCOL_RANGE_MPEG
                    } as _;
                }
            }
        }
        if let Some(a) = &spec.audio {
            let supported: Vec<i32> =
                self.supported(codec, sys::AV_CODEC_CONFIG_SAMPLE_FORMAT, |f: &i32| {
                    *f == sys::AV_SAMPLE_FMT_NONE
                });
            let preferred = [
                sys::AV_SAMPLE_FMT_FLTP,
                sys::AV_SAMPLE_FMT_FLT,
                sys::AV_SAMPLE_FMT_S16,
                sys::AV_SAMPLE_FMT_S16P,
                sys::AV_SAMPLE_FMT_S32,
                sys::AV_SAMPLE_FMT_S32P,
            ];
            let format = preferred
                .iter()
                .copied()
                .find(|f| supported.contains(f))
                .or_else(|| supported.first().copied())
                .unwrap_or(sys::AV_SAMPLE_FMT_FLTP);
            let rate = c_int::try_from(a.sample_rate)
                .map_err(|_| MediaError::InvalidSettings("sample rate too large".to_owned()))?;
            // SAFETY: ctx is a fresh context; av_channel_layout_default initialises its layout.
            unsafe {
                (*ctx).sample_fmt = format;
                (*ctx).sample_rate = rate;
                (*ctx).time_base = sys::AVRational { num: 1, den: rate };
                sys::av_channel_layout_default(&mut (*ctx).ch_layout, c_int::from(a.channels));
            }
        }
        // SAFETY: plain fields of a fresh context.
        unsafe {
            if spec.bit_rate > 0 {
                (*ctx).bit_rate = spec.bit_rate;
            }
            if let Some(q) = spec.global_quality {
                (*ctx).global_quality = q;
                (*ctx).flags |= sys::AV_CODEC_FLAG_QSCALE as c_int;
            }
            if spec.global_header {
                (*ctx).flags |= sys::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            }
        }
        Ok(())
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn as_ptr(&self) -> *const sys::AVCodecContext {
        self.ctx
    }

    pub(crate) fn time_base(&self) -> (i32, i32) {
        // SAFETY: ctx is valid for the lifetime of self.
        let tb = unsafe { (*self.ctx).time_base };
        (tb.num, tb.den)
    }

    pub(crate) fn pixel_format(&self) -> i32 {
        // SAFETY: as above.
        unsafe { (*self.ctx).pix_fmt }
    }

    pub(crate) fn sample_kind(&self) -> Option<SampleKind> {
        // SAFETY: as above.
        SampleKind::from_format(unsafe { (*self.ctx).sample_fmt })
    }

    pub(crate) fn sample_format(&self) -> i32 {
        // SAFETY: as above.
        unsafe { (*self.ctx).sample_fmt }
    }

    /// Samples per audio frame the encoder requires; 0 when any size is accepted.
    pub(crate) fn frame_size(&self) -> usize {
        // SAFETY: as above.
        usize::try_from(unsafe { (*self.ctx).frame_size }).unwrap_or(0)
    }

    pub(crate) fn send(&mut self, frame: Option<&RawFrame>) -> Result<()> {
        let ptr = frame.map_or(std::ptr::null(), RawFrame::as_ptr);
        // SAFETY: ctx is open; ptr is null (flush) or a valid frame in the encoder's format.
        check(
            unsafe { sys::avcodec_send_frame(self.ctx, ptr) },
            "avcodec_send_frame",
        )
        .map(|_| ())
    }

    /// Receives one packet; `false` when the encoder needs more input or has drained.
    pub(crate) fn receive(&mut self, packet: &mut Packet) -> Result<bool> {
        // SAFETY: ctx is open and packet is valid.
        let code = unsafe { sys::avcodec_receive_packet(self.ctx, packet.as_mut_ptr()) };
        if code == super::EAGAIN || code == sys::AVERROR_EOF {
            return Ok(false);
        }
        check(code, "avcodec_receive_packet").map(|_| true)
    }
}

impl Drop for EncoderContext {
    fn drop(&mut self) {
        // SAFETY: ctx came from avcodec_alloc_context3 and is freed exactly once.
        unsafe { sys::avcodec_free_context(&mut self.ctx) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_lookup() {
        super::super::init();
        assert!(codec_exists("aac", true));
        assert!(codec_exists("h264", false));
        assert!(!codec_exists("libx264", true));
        assert!(!codec_exists("libx265", true));
        assert!(!codec_exists("definitely_not_a_codec", true));
        assert!(!codec_exists("a\0b", true));
    }

    #[test]
    fn sample_kinds() {
        assert_eq!(
            SampleKind::from_format(sys::AV_SAMPLE_FMT_FLTP),
            Some(SampleKind::FloatPlanar)
        );
        assert_eq!(
            SampleKind::from_format(sys::AV_SAMPLE_FMT_FLT),
            Some(SampleKind::Float)
        );
        assert_eq!(
            SampleKind::from_format(sys::AV_SAMPLE_FMT_S16),
            Some(SampleKind::Signed16)
        );
        assert_eq!(
            SampleKind::from_format(sys::AV_SAMPLE_FMT_S16P),
            Some(SampleKind::Signed16Planar)
        );
        assert_eq!(
            SampleKind::from_format(sys::AV_SAMPLE_FMT_S32),
            Some(SampleKind::Signed32)
        );
        assert_eq!(
            SampleKind::from_format(sys::AV_SAMPLE_FMT_S32P),
            Some(SampleKind::Signed32Planar)
        );
        assert_eq!(SampleKind::from_format(sys::AV_SAMPLE_FMT_U8), None);
    }

    #[test]
    fn unknown_encoder_is_an_error() {
        let spec = EncoderSpec {
            name: "nope".to_owned(),
            video: None,
            audio: Some(AudioSpec {
                sample_rate: 48_000,
                channels: 2,
            }),
            bit_rate: 0,
            global_quality: None,
            global_header: false,
            options: vec![],
        };
        assert!(matches!(
            EncoderContext::open(&spec),
            Err(MediaError::CodecUnavailable { .. })
        ));
    }
}
