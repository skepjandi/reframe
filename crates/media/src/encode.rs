//! Video and audio export: [`ExportSettings`], [`Encoder`] and audio-only files.
//!
//! The encoder writes `<file>.part` and renames it over the final name only when everything was
//! written, so a crash or a cancel never leaves a truncated file at the destination.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use reframe_core::time::FrameRate;
use reframe_frame::{Audio, Frame, MAX_DIMENSION, Picture};

use crate::cancel::{CancelToken, Progress};
use crate::edges::fill_hidden;
use crate::error::{MediaError, Result};
use crate::ffi::{
    self, AudioSpec, ColorTags, Dict, EncoderContext, EncoderSpec, Output, Packet, RawFrame,
    SampleKind, Scaler, VideoSpec, sys,
};
use crate::signal::{Brightness, VideoColors, raw_signal};
use crate::types::{HwPolicy, Rotation};
use crate::video::MIN_ENCODED_SIDE;

/// Video codecs the editor exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    /// Hardware where the OS has it, OpenH264 (BSD) in software.
    H264,
    /// Hardware only. x265 is GPL; Kvazaar (BSD) is not in our build yet.
    Hevc,
    Av1,
    Vp9,
    /// Lossless (FFV1, RGBA kept bit-exact).
    Ffv1,
    /// ProRes 4444, for other editors: large files, and transparency as fine as the picture.
    ProRes,
}

impl VideoCodec {
    /// Whether a file of this codec can hold these colours. A device may still lack an encoder:
    /// see [`check_encoder`].
    pub fn stores(self, colors: VideoColors) -> bool {
        // H.264 with 10 bits exists, but phones, browsers and hardware decoders do not play it.
        !matches!(self, VideoCodec::H264 | VideoCodec::ProRes) || colors == VideoColors::Normal
    }

    /// Whether a file can say for every pixel how visible it is.
    pub fn stores_alpha(self, container: Container) -> bool {
        match self {
            VideoCodec::Ffv1 | VideoCodec::ProRes => true,
            VideoCodec::Vp9 => matches!(container, Container::Webm | Container::Mkv),
            VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Av1 => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mov,
    Webm,
    Mkv,
}

impl Container {
    fn muxer(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mov => "mov",
            Container::Webm => "webm",
            Container::Mkv => "matroska",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    Aac,
    Opus,
    Flac,
    Mp3,
    /// 16-bit little-endian PCM.
    Pcm,
}

/// How the video encoder spends bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateControl {
    /// Target bits per second.
    Bitrate(u64),
    /// Constant quality, 0 (best) to 51 (worst) like x264's CRF; encoders without a native
    /// constant-quality mode get a bitrate derived from it.
    Crf(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioExport {
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u16,
    /// Bits per second for lossy codecs; ignored by FLAC and PCM.
    pub bitrate: u32,
}

impl AudioExport {
    pub fn new(codec: AudioCodec, sample_rate: u32, channels: u16) -> AudioExport {
        AudioExport {
            codec,
            sample_rate,
            channels,
            // As much for each channel. FFmpeg 9.1's AAC encoder also never returns from some
            // mono sounds at twice that.
            bitrate: 96_000 * u32::from(channels.clamp(1, 2)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportSettings {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub codec: VideoCodec,
    pub colors: VideoColors,
    /// Keep what is transparent transparent.
    pub alpha: bool,
    pub container: Container,
    pub rate_control: RateControl,
    pub audio: Option<AudioExport>,
    pub hardware: HwPolicy,
    /// A cover picture stored as an attached image (MP4).
    pub cover: Option<Frame>,
    pub title: Option<String>,
    /// Display rotation to tag the video stream with (the pixels are not rotated).
    pub rotation: Rotation,
    /// Make every frame a key frame (editing proxies), at a larger file size.
    pub all_intra: bool,
}

impl ExportSettings {
    pub fn new(
        width: u32,
        height: u32,
        frame_rate: FrameRate,
        codec: VideoCodec,
        container: Container,
    ) -> ExportSettings {
        ExportSettings {
            width,
            height,
            frame_rate,
            codec,
            colors: VideoColors::Normal,
            alpha: false,
            container,
            rate_control: RateControl::Crf(23),
            audio: None,
            hardware: HwPolicy::Auto,
            cover: None,
            title: None,
            rotation: Rotation::None,
            all_intra: false,
        }
    }

    pub fn validate(&self) -> Result<()> {
        let bad = |message: String| Err(MediaError::InvalidSettings(message));
        if self.width == 0 || self.height == 0 {
            return bad("width and height must be at least 1".to_owned());
        }
        if self.width > MAX_DIMENSION || self.height > MAX_DIMENSION {
            return Err(MediaError::TooLarge(
                u64::from(self.width),
                u64::from(self.height),
            ));
        }
        if matches!(self.codec, VideoCodec::H264 | VideoCodec::Hevc)
            && (!self.width.is_multiple_of(2) || !self.height.is_multiple_of(2))
        {
            return bad(format!(
                "{:?} needs even dimensions, got {}x{}",
                self.codec, self.width, self.height
            ));
        }
        if !self.codec.stores(self.colors) {
            return bad(format!(
                "{:?} files hold 8 bits per colour; HEVC, VP9 and AV1 can hold more",
                self.codec
            ));
        }
        if self.alpha && !self.codec.stores_alpha(self.container) {
            return bad(format!(
                "{:?} in {:?} has no transparency; VP9 in WebM and ProRes in MOV do",
                self.codec, self.container
            ));
        }
        if self.alpha && self.colors != VideoColors::Normal {
            return bad("transparent files are written with normal colours only".to_owned());
        }
        let video_ok = match self.container {
            Container::Mp4 => !matches!(self.codec, VideoCodec::Ffv1 | VideoCodec::ProRes),
            Container::Mov => matches!(
                self.codec,
                VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Ffv1 | VideoCodec::ProRes
            ),
            Container::Webm => matches!(self.codec, VideoCodec::Vp9 | VideoCodec::Av1),
            Container::Mkv => true,
        };
        if !video_ok {
            return bad(format!(
                "{:?} video cannot be stored in {:?}",
                self.codec, self.container
            ));
        }
        match self.rate_control {
            RateControl::Bitrate(0) => return bad("bitrate must be positive".to_owned()),
            RateControl::Crf(crf) if crf > 51 => {
                return bad(format!("crf {crf} is outside 0..=51"));
            }
            _ => {}
        }
        if let Some(audio) = &self.audio {
            let audio_ok = match self.container {
                Container::Mp4 => audio.codec != AudioCodec::Pcm,
                Container::Mov => matches!(
                    audio.codec,
                    AudioCodec::Aac | AudioCodec::Pcm | AudioCodec::Mp3
                ),
                Container::Webm => audio.codec == AudioCodec::Opus,
                Container::Mkv => true,
            };
            if !audio_ok {
                return bad(format!(
                    "{:?} audio cannot be stored in {:?}",
                    audio.codec, self.container
                ));
            }
            audio.validate()?;
        }
        if self.cover.is_some() && self.container != Container::Mp4 {
            return bad("cover pictures are only supported in MP4".to_owned());
        }
        Ok(())
    }
}

impl AudioExport {
    pub fn validate(&self) -> Result<()> {
        let bad = |message: String| Err(MediaError::InvalidSettings(message));
        if self.channels == 0 || self.channels > 8 {
            return bad(format!("{} audio channels is outside 1..=8", self.channels));
        }
        if self.codec == AudioCodec::Mp3 && self.channels > 2 {
            return bad("MP3 holds at most 2 channels".to_owned());
        }
        let rate_ok = match self.codec {
            AudioCodec::Opus => {
                matches!(self.sample_rate, 8000 | 12_000 | 16_000 | 24_000 | 48_000)
            }
            AudioCodec::Mp3 => matches!(
                self.sample_rate,
                8000 | 11_025 | 12_000 | 16_000 | 22_050 | 24_000 | 32_000 | 44_100 | 48_000
            ),
            _ => (8000..=192_000).contains(&self.sample_rate),
        };
        if !rate_ok {
            return bad(format!(
                "{:?} cannot encode at {} Hz",
                self.codec, self.sample_rate
            ));
        }
        if self.bitrate == 0
            && matches!(
                self.codec,
                AudioCodec::Aac | AudioCodec::Opus | AudioCodec::Mp3
            )
        {
            return bad("audio bitrate must be positive".to_owned());
        }
        Ok(())
    }

    fn encoder_name(&self) -> &'static str {
        match self.codec {
            AudioCodec::Aac => "aac",
            AudioCodec::Opus => "libopus",
            AudioCodec::Flac => "flac",
            AudioCodec::Mp3 => "libmp3lame",
            AudioCodec::Pcm => "pcm_s16le",
        }
    }
}

/// Audio-only file formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    Mp3,
    Wav,
    Flac,
    /// AAC in an M4A (MP4 audio) file.
    M4a,
    /// Opus in an Ogg file.
    Ogg,
}

impl AudioFormat {
    fn muxer(self) -> &'static str {
        match self {
            AudioFormat::Mp3 => "mp3",
            AudioFormat::Wav => "wav",
            AudioFormat::Flac => "flac",
            AudioFormat::M4a => "ipod",
            AudioFormat::Ogg => "ogg",
        }
    }

    fn codec(self) -> AudioCodec {
        match self {
            AudioFormat::Mp3 => AudioCodec::Mp3,
            AudioFormat::Wav => AudioCodec::Pcm,
            AudioFormat::Flac => AudioCodec::Flac,
            AudioFormat::M4a => AudioCodec::Aac,
            AudioFormat::Ogg => AudioCodec::Opus,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioFileSettings {
    pub format: AudioFormat,
    pub sample_rate: u32,
    pub channels: u16,
    pub bitrate: u32,
    pub title: Option<String>,
}

impl AudioFileSettings {
    pub fn new(format: AudioFormat, sample_rate: u32, channels: u16) -> AudioFileSettings {
        AudioFileSettings {
            format,
            sample_rate,
            channels,
            bitrate: 192_000,
            title: None,
        }
    }

    fn export(&self) -> AudioExport {
        AudioExport {
            codec: self.format.codec(),
            sample_rate: self.sample_rate,
            channels: self.channels,
            bitrate: self.bitrate,
        }
    }
}

/// What a finished export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub path: PathBuf,
    pub video_frames: u64,
    /// Samples per channel.
    pub audio_samples: u64,
    pub size_bytes: u64,
}

/// One candidate encoder for a codec.
struct Candidate {
    name: &'static str,
    hardware: bool,
}

fn candidates(codec: VideoCodec) -> Vec<Candidate> {
    let mut list = Vec::new();
    let apple = cfg!(any(target_os = "macos", target_os = "ios"));
    match codec {
        VideoCodec::H264 => {
            if apple {
                list.push(Candidate {
                    name: "h264_videotoolbox",
                    hardware: true,
                });
            }
            list.push(Candidate {
                name: "libopenh264",
                hardware: false,
            });
        }
        VideoCodec::Hevc => {
            if apple {
                list.push(Candidate {
                    name: "hevc_videotoolbox",
                    hardware: true,
                });
            }
        }
        VideoCodec::Av1 => list.push(Candidate {
            name: "libaom-av1",
            hardware: false,
        }),
        VideoCodec::Vp9 => list.push(Candidate {
            name: "libvpx-vp9",
            hardware: false,
        }),
        VideoCodec::Ffv1 => list.push(Candidate {
            name: "ffv1",
            hardware: false,
        }),
        VideoCodec::ProRes => list.push(Candidate {
            name: "prores_ks",
            hardware: false,
        }),
    }
    list
}

/// Bits per second for a constant-quality request on encoders that only take a bitrate.
pub(crate) fn bitrate_for_crf(width: u32, height: u32, frame_rate: FrameRate, crf: u8) -> i64 {
    let bits_per_pixel = 0.07 * 2f64.powf((23.0 - f64::from(crf)) / 6.0);
    let rate = f64::from(width) * f64::from(height) * frame_rate.as_f64() * bits_per_pixel;
    (rate.clamp(100_000.0, 400_000_000.0)) as i64
}

fn video_options(
    name: &str,
    settings: &ExportSettings,
) -> (i64, Option<i32>, Vec<(String, String)>) {
    let mut options: Vec<(String, String)> = Vec::new();
    let mut bit_rate = 0i64;
    let mut quality = None;
    let crf_or_rate = |this: &ExportSettings| match this.rate_control {
        RateControl::Bitrate(b) => b.min(i64::MAX as u64) as i64,
        RateControl::Crf(crf) => bitrate_for_crf(this.width, this.height, this.frame_rate, crf),
    };
    match name {
        "h264_videotoolbox" | "hevc_videotoolbox" => {
            match settings.rate_control {
                RateControl::Bitrate(b) => bit_rate = b.min(i64::MAX as u64) as i64,
                RateControl::Crf(crf) => {
                    let q = (100.0 * (1.0 - f64::from(crf) / 51.0)).round() as i32;
                    quality = Some(q.clamp(1, 100) * 118);
                }
            }
            if settings.colors != VideoColors::Normal {
                options.push(("profile".to_owned(), "main10".to_owned()));
            }
            options.push(("allow_sw".to_owned(), "0".to_owned()));
            options.push(("realtime".to_owned(), "0".to_owned()));
        }
        "libopenh264" => bit_rate = crf_or_rate(settings),
        "libaom-av1" | "libvpx-vp9" => {
            match settings.rate_control {
                RateControl::Bitrate(b) => bit_rate = b.min(i64::MAX as u64) as i64,
                RateControl::Crf(crf) => {
                    options.push(("b".to_owned(), "0".to_owned()));
                    // AV1 and VP9 CRF scales run 0..=63; x264's 0..=51 maps proportionally.
                    options.push(("crf".to_owned(), (u32::from(crf) * 63 / 51).to_string()));
                }
            }
            options.push(("row-mt".to_owned(), "1".to_owned()));
            options.push((
                "cpu-used".to_owned(),
                if name == "libaom-av1" { "6" } else { "5" }.to_owned(),
            ));
            if settings.alpha {
                // Picture and transparency are two streams that have to keep the same frames.
                options.push(("auto-alt-ref".to_owned(), "0".to_owned()));
            }
        }
        "prores_ks" => {
            options.push(("profile".to_owned(), "4444".to_owned()));
            // Some editors open only what names Apple's encoder.
            options.push(("vendor".to_owned(), "apl0".to_owned()));
        }
        _ => {}
    }
    (bit_rate, quality, options)
}

fn pixel_formats(name: &str, colors: VideoColors, alpha: bool) -> Vec<i32> {
    if colors != VideoColors::Normal {
        return match name {
            "hevc_videotoolbox" => vec![sys::AV_PIX_FMT_P010LE],
            "ffv1" => vec![sys::AV_PIX_FMT_GBRP12LE],
            _ => vec![sys::AV_PIX_FMT_YUV420P10LE],
        };
    }
    match name {
        "h264_videotoolbox" | "hevc_videotoolbox" => {
            vec![sys::AV_PIX_FMT_NV12, sys::AV_PIX_FMT_YUV420P]
        }
        "ffv1" => vec![
            sys::AV_PIX_FMT_GBRAP,
            sys::AV_PIX_FMT_BGRA,
            sys::AV_PIX_FMT_GBRP,
        ],
        "prores_ks" if alpha => vec![sys::AV_PIX_FMT_YUVA444P10LE],
        "prores_ks" => vec![sys::AV_PIX_FMT_YUV444P10LE],
        _ if alpha => vec![sys::AV_PIX_FMT_YUVA420P],
        _ => vec![sys::AV_PIX_FMT_YUV420P],
    }
}

fn color_tags(settings: &ExportSettings) -> Option<ColorTags> {
    let rgb = settings.codec == VideoCodec::Ffv1;
    let (primaries, transfer, matrix) = match settings.colors {
        VideoColors::Hlg => (
            sys::AVCOL_PRI_BT2020,
            sys::AVCOL_TRC_ARIB_STD_B67,
            sys::AVCOL_SPC_BT2020_NCL,
        ),
        VideoColors::Pq => (
            sys::AVCOL_PRI_BT2020,
            sys::AVCOL_TRC_SMPTE2084,
            sys::AVCOL_SPC_BT2020_NCL,
        ),
        VideoColors::Normal | VideoColors::Deep if rgb => return None,
        VideoColors::Normal | VideoColors::Deep => (
            sys::AVCOL_PRI_BT709,
            sys::AVCOL_TRC_BT709,
            sys::AVCOL_SPC_BT709,
        ),
    };
    Some(ColorTags {
        primaries,
        transfer,
        matrix: if rgb { sys::AVCOL_SPC_RGB } else { matrix },
        full_range: rgb,
    })
}

fn gop_for(frame_rate: FrameRate) -> i32 {
    (frame_rate.as_f64() * 2.0).round().clamp(1.0, 600.0) as i32
}

fn time_base_for(frame_rate: FrameRate) -> Result<(i32, i32)> {
    let (num, den) = (
        i32::try_from(frame_rate.den()),
        i32::try_from(frame_rate.num()),
    );
    match (num, den) {
        (Ok(n), Ok(d)) => Ok((n, d)),
        _ => Err(MediaError::InvalidSettings(
            "frame rate is too large".to_owned(),
        )),
    }
}

struct VideoStream {
    encoder: EncoderContext,
    stream: usize,
    scaler: Scaler,
    width: u32,
    height: u32,
    yuv: bool,
    colors: VideoColors,
    /// Colours are stored with losses, and so is where they end.
    fill_hidden: bool,
    brightness: Brightness,
    last_index: Option<i64>,
}

struct AudioStream {
    encoder: EncoderContext,
    stream: usize,
    channels: u16,
    sample_rate: u32,
    kind: SampleKind,
    format: i32,
    chunk: usize,
    fifo: Vec<f32>,
    position: i64,
}

/// Deletes the `.part` file unless disarmed.
struct PartFile {
    path: PathBuf,
    armed: bool,
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

type ProgressCallback = Box<dyn FnMut(Progress) + Send>;

/// Writes one video and/or audio file. Frames and samples are pushed in order; `finish` writes
/// the file.
pub struct Encoder {
    output: Output,
    video: Option<VideoStream>,
    audio: Option<AudioStream>,
    part: PartFile,
    path: PathBuf,
    cancel: CancelToken,
    progress: Option<(Option<u64>, ProgressCallback)>,
    frames: u64,
    audio_samples: u64,
    aborted: bool,
}

fn part_path(path: &Path) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn open_video_encoder(settings: &ExportSettings, global_header: bool) -> Result<EncoderContext> {
    let list = candidates(settings.codec);
    let usable: Vec<&Candidate> = list
        .iter()
        .filter(|c| match settings.hardware {
            HwPolicy::Auto => true,
            HwPolicy::Off => !c.hardware,
            HwPolicy::Required => c.hardware,
        })
        .collect();
    let mut failures: Vec<(&str, MediaError)> = Vec::new();
    for candidate in &usable {
        // OpenH264 opens at any size and then fails on the first picture without a reason.
        if candidate.name == "libopenh264" && settings.width.min(settings.height) < MIN_ENCODED_SIDE
        {
            let reason = format!("a side is shorter than {MIN_ENCODED_SIDE} pixels");
            failures.push((candidate.name, MediaError::InvalidArgument(reason)));
            continue;
        }
        let (bit_rate, global_quality, options) = video_options(candidate.name, settings);
        let spec = EncoderSpec {
            name: candidate.name.to_owned(),
            video: Some(VideoSpec {
                width: settings.width,
                height: settings.height,
                time_base: time_base_for(settings.frame_rate)?,
                frame_rate: (
                    i32::try_from(settings.frame_rate.num()).unwrap_or(i32::MAX),
                    i32::try_from(settings.frame_rate.den()).unwrap_or(i32::MAX),
                ),
                gop: if settings.all_intra {
                    1
                } else {
                    gop_for(settings.frame_rate)
                },
                pixel_formats: pixel_formats(candidate.name, settings.colors, settings.alpha),
                // Otherwise 10 bits would quietly become 8, and transparency black.
                exact_format: settings.alpha || settings.colors != VideoColors::Normal,
                tags: color_tags(settings),
                max_b_frames: Some(0),
            }),
            audio: None,
            bit_rate,
            global_quality,
            global_header,
            options,
        };
        match EncoderContext::open(&spec) {
            Ok(encoder) => return Ok(encoder),
            Err(error) => failures.push((candidate.name, error)),
        }
    }
    if !failures.is_empty() {
        // every encoder was tried and refused; name each one and the frame size so the user can
        // tell a size or setting the encoder cannot take from a missing codec
        let tried = failures
            .iter()
            .map(|(name, error)| format!("{name}: {error}"))
            .collect::<Vec<_>>()
            .join("; ");
        let message = format!(
            "no encoder accepted {:?} at {}x{} ({tried})",
            settings.codec, settings.width, settings.height
        );
        if settings.hardware == HwPolicy::Required {
            return Err(MediaError::HardwareUnavailable {
                what: "encoding",
                reason: message,
            });
        }
        return Err(MediaError::EncoderRefused(message));
    }
    if settings.hardware == HwPolicy::Required {
        let reason = "this platform has no hardware encoder".to_owned();
        return Err(MediaError::HardwareUnavailable {
            what: "encoding",
            reason,
        });
    }
    Err(MediaError::CodecUnavailable {
        kind: "encoder",
        name: format!(
            "{:?} (no permissively licensed software encoder; use hardware)",
            settings.codec
        ),
    })
}

fn open_audio_encoder(audio: &AudioExport, global_header: bool) -> Result<EncoderContext> {
    let spec = EncoderSpec {
        name: audio.encoder_name().to_owned(),
        video: None,
        audio: Some(AudioSpec {
            sample_rate: audio.sample_rate,
            channels: audio.channels,
        }),
        bit_rate: if matches!(audio.codec, AudioCodec::Flac | AudioCodec::Pcm) {
            0
        } else {
            i64::from(audio.bitrate)
        },
        global_quality: None,
        global_header,
        options: Vec::new(),
    };
    EncoderContext::open(&spec)
}

impl Encoder {
    /// Starts a video file (with optional audio) at `path`.
    pub fn create(path: impl AsRef<Path>, settings: &ExportSettings) -> Result<Encoder> {
        settings.validate()?;
        let path = path.as_ref().to_path_buf();
        let mut encoder = Encoder::open_output(&path, settings.container.muxer())?;
        let global_header = encoder.output.wants_global_header();
        let video_encoder = open_video_encoder(settings, global_header)?;
        let stream = encoder.output.add_stream(&video_encoder)?;
        if settings.rotation != Rotation::None {
            encoder
                .output
                .set_display_rotation(stream, f64::from(settings.rotation.degrees()))?;
        }
        if settings.codec == VideoCodec::Hevc
            && matches!(settings.container, Container::Mp4 | Container::Mov)
        {
            encoder.output.set_codec_tag(stream, *b"hvc1")?;
        }
        let yuv = settings.codec != VideoCodec::Ffv1;
        encoder.video = Some(VideoStream {
            encoder: video_encoder,
            stream,
            scaler: Scaler::new()?,
            width: settings.width,
            height: settings.height,
            yuv,
            colors: settings.colors,
            fill_hidden: settings.alpha && settings.codec != VideoCodec::Ffv1,
            brightness: Brightness::default(),
            last_index: None,
        });
        if let Some(audio) = &settings.audio {
            encoder.add_audio(audio, global_header)?;
        }
        let cover_stream = match &settings.cover {
            Some(cover) => Some((
                encoder
                    .output
                    .add_cover_stream(cover.width(), cover.height())?,
                cover,
            )),
            None => None,
        };
        if let Some(title) = &settings.title {
            encoder.output.set_metadata("title", title)?;
        }
        let mut options = Dict::new();
        if matches!(settings.container, Container::Mp4 | Container::Mov) {
            options.set("movflags", "+faststart")?;
        }
        encoder.output.write_header(options)?;
        if let Some((stream, cover)) = cover_stream {
            let png = crate::picture::encode_png(cover)?;
            let mut packet = Packet::from_bytes(&png, stream)?;
            encoder.output.write_raw(&mut packet)?;
        }
        Ok(encoder)
    }

    /// Starts an audio-only file at `path`.
    pub fn create_audio(path: impl AsRef<Path>, settings: &AudioFileSettings) -> Result<Encoder> {
        let audio = settings.export();
        audio.validate()?;
        let path = path.as_ref().to_path_buf();
        let mut encoder = Encoder::open_output(&path, settings.format.muxer())?;
        let global_header = encoder.output.wants_global_header();
        encoder.add_audio(&audio, global_header)?;
        if let Some(title) = &settings.title {
            encoder.output.set_metadata("title", title)?;
        }
        encoder.output.write_header(Dict::new())?;
        Ok(encoder)
    }

    fn open_output(path: &Path, muxer: &str) -> Result<Encoder> {
        let part = part_path(path);
        let output = Output::create(muxer, &part)?;
        Ok(Encoder {
            output,
            video: None,
            audio: None,
            part: PartFile {
                path: part,
                armed: true,
            },
            path: path.to_path_buf(),
            cancel: CancelToken::new(),
            progress: None,
            frames: 0,
            audio_samples: 0,
            aborted: false,
        })
    }

    fn add_audio(&mut self, audio: &AudioExport, global_header: bool) -> Result<()> {
        let encoder = open_audio_encoder(audio, global_header)?;
        let stream = self.output.add_stream(&encoder)?;
        let kind = encoder.sample_kind().ok_or_else(|| {
            MediaError::InvalidSettings(
                "the audio encoder uses an unsupported sample format".to_owned(),
            )
        })?;
        let chunk = match encoder.frame_size() {
            0 => 1024,
            n => n,
        };
        self.audio = Some(AudioStream {
            format: encoder.sample_format(),
            encoder,
            stream,
            channels: audio.channels,
            sample_rate: audio.sample_rate,
            kind,
            chunk,
            fifo: Vec::new(),
            position: 0,
        });
        Ok(())
    }

    /// Stops the export when `token` is cancelled; the next push or `finish` returns
    /// [`MediaError::Cancelled`] and removes the `.part` file.
    pub fn with_cancel(mut self, token: CancelToken) -> Encoder {
        self.cancel = token;
        self
    }

    /// Calls `callback` after every video frame (or audio chunk for audio-only files) with the
    /// work done out of `total_frames`.
    pub fn with_progress(
        mut self,
        total_frames: Option<u64>,
        callback: impl FnMut(Progress) + Send + 'static,
    ) -> Encoder {
        self.progress = Some((total_frames, Box::new(callback)));
        self
    }

    /// The encoder name that was opened for video (for example `libopenh264`).
    pub fn video_encoder_name(&self) -> Option<&str> {
        self.video.as_ref().map(|v| v.encoder.name())
    }

    fn check_live(&mut self) -> Result<()> {
        if self.aborted {
            return Err(MediaError::Finished);
        }
        if self.cancel.is_cancelled() {
            self.abort();
            return Err(MediaError::Cancelled);
        }
        Ok(())
    }

    fn abort(&mut self) {
        self.aborted = true;
    }

    fn report(&mut self, done: u64) {
        if let Some((total, callback)) = &mut self.progress {
            callback(Progress {
                done,
                total: *total,
            });
        }
    }

    /// Encodes the picture shown at frame `index` of the output frame rate. Indices must
    /// strictly increase; gaps hold the previous picture.
    pub fn push_video(&mut self, frame: &Frame, index: i64) -> Result<()> {
        let fill = self.video.as_ref().is_some_and(|v| v.fill_hidden);
        self.push(frame.width(), frame.height(), index, |_| {
            let filled = fill.then(|| fill_hidden(frame)).flatten();
            let raw = RawFrame::from_rgba(filled.as_ref().unwrap_or(frame))?;
            Ok((raw, Brightness::default()))
        })
    }

    /// [`Encoder::push_video`] for a picture of any kind. It becomes what the file stores.
    pub fn push_picture(&mut self, picture: &Picture, index: i64) -> Result<()> {
        let normal = |v: &VideoStream| v.colors == VideoColors::Normal;
        if self.video.as_ref().is_some_and(normal) {
            return self.push_video(&*picture.to_normal()?, index);
        }
        let (width, height) = picture.size();
        self.push(width, height, index, |colors| raw_signal(picture, colors))
    }

    fn push(
        &mut self,
        width: u32,
        height: u32,
        index: i64,
        source: impl FnOnce(VideoColors) -> Result<(RawFrame, Brightness)>,
    ) -> Result<()> {
        self.check_live()?;
        let video = self.video.as_mut().ok_or_else(|| {
            MediaError::InvalidArgument("this file has no video stream".to_owned())
        })?;
        if (width, height) != (video.width, video.height) {
            return Err(MediaError::InvalidArgument(format!(
                "frame is {width}x{height} but the export is {}x{}",
                video.width, video.height
            )));
        }
        if index < 0 {
            return Err(MediaError::InvalidArgument(format!(
                "frame index {index} is negative"
            )));
        }
        if let Some(last) = video.last_index
            && index <= last
        {
            return Err(MediaError::NonMonotonic { last, got: index });
        }
        let (source, brightness) = source(video.colors)?;
        video.brightness.include(brightness);
        let mut converted =
            RawFrame::video(video.encoder.pixel_format(), video.width, video.height)?;
        if video.yuv {
            let matrix = if video.colors.is_hdr() {
                sys::AVCOL_SPC_BT2020_NCL
            } else {
                sys::AVCOL_SPC_BT709
            };
            converted.set_color(matrix as i32, false);
        }
        video.scaler.convert(&source, &mut converted)?;
        converted.set_pts(index);
        video.encoder.send(Some(&converted))?;
        video.last_index = Some(index);
        self.drain_video()?;
        self.frames += 1;
        let done = self.frames;
        self.report(done);
        Ok(())
    }

    fn drain_video(&mut self) -> Result<()> {
        let Some(video) = self.video.as_mut() else {
            return Ok(());
        };
        let mut packet = Packet::new()?;
        let tb = video.encoder.time_base();
        while video.encoder.receive(&mut packet)? {
            if packet.duration() == 0 {
                // One tick of the frame-length time base is one frame; without it muxers guess
                // the last picture's length.
                packet.set_duration(1);
            }
            self.output.write(&mut packet, video.stream, tb)?;
            packet.unref();
        }
        Ok(())
    }

    /// Queues interleaved samples; they must match the export's sample rate and channel count.
    pub fn push_audio(&mut self, audio: &Audio) -> Result<()> {
        self.check_live()?;
        let stream = self.audio.as_mut().ok_or_else(|| {
            MediaError::InvalidArgument("this file has no audio stream".to_owned())
        })?;
        if audio.sample_rate() != stream.sample_rate || audio.channels() != stream.channels {
            return Err(MediaError::InvalidArgument(format!(
                "audio is {} Hz x {} but the export is {} Hz x {}",
                audio.sample_rate(),
                audio.channels(),
                stream.sample_rate,
                stream.channels
            )));
        }
        stream.fifo.extend_from_slice(audio.samples());
        self.audio_samples += audio.frames() as u64;
        self.encode_audio(false)?;
        if self.video.is_none() {
            let done = self.audio_samples;
            self.report(done);
        }
        Ok(())
    }

    fn encode_audio(&mut self, flush: bool) -> Result<()> {
        let Some(stream) = self.audio.as_mut() else {
            return Ok(());
        };
        let channels = usize::from(stream.channels);
        let chunk_values = stream.chunk * channels;
        loop {
            let available = stream.fifo.len();
            let take = if available >= chunk_values {
                chunk_values
            } else if flush && available > 0 {
                available
            } else {
                break;
            };
            let samples = take / channels;
            let mut frame =
                RawFrame::audio(stream.format, stream.channels, stream.sample_rate, samples)?;
            frame.write_samples(stream.kind, &stream.fifo[..take])?;
            frame.set_pts(stream.position);
            stream.position += samples as i64;
            stream.fifo.drain(..take);
            stream.encoder.send(Some(&frame))?;
            Self::drain_audio(&mut self.output, stream)?;
        }
        Ok(())
    }

    fn drain_audio(output: &mut Output, stream: &mut AudioStream) -> Result<()> {
        let mut packet = Packet::new()?;
        let tb = stream.encoder.time_base();
        while stream.encoder.receive(&mut packet)? {
            output.write(&mut packet, stream.stream, tb)?;
            packet.unref();
        }
        Ok(())
    }

    /// Flushes the encoders, writes the trailer and renames the `.part` file into place.
    pub fn finish(mut self) -> Result<ExportSummary> {
        self.check_live()?;
        if self.video.is_some() && self.frames == 0 {
            return Err(MediaError::InvalidArgument(
                "no video frames were pushed".to_owned(),
            ));
        }
        if self.video.is_none() && self.audio_samples == 0 {
            return Err(MediaError::InvalidArgument(
                "no audio was pushed".to_owned(),
            ));
        }
        self.encode_audio(true)?;
        if let Some(video) = self.video.as_mut() {
            video.encoder.send(None)?;
        }
        self.drain_video()?;
        if let Some(stream) = self.audio.as_mut() {
            stream.encoder.send(None)?;
            Self::drain_audio(&mut self.output, stream)?;
        }
        self.check_live()?;
        if let Some(video) = self.video.as_ref().filter(|v| v.colors == VideoColors::Pq) {
            // MP4 and MOV write it with the index at the end. WebM and Matroska have written their
            // header long ago; there the data is optional.
            let nits = |value: f32| value.ceil().clamp(0.0, 10_000.0) as u32;
            let (peak, average) = (nits(video.brightness.peak), nits(video.brightness.average));
            self.output.set_brightness(video.stream, peak, average)?;
        }
        self.output.finish()?;
        std::fs::rename(&self.part.path, &self.path).map_err(|e| MediaError::io(&self.path, e))?;
        self.part.armed = false;
        let size_bytes = std::fs::metadata(&self.path)
            .map_err(|e| MediaError::io(&self.path, e))?
            .len();
        Ok(ExportSummary {
            path: self.path.clone(),
            video_frames: self.frames,
            audio_samples: self.audio_samples,
            size_bytes,
        })
    }

    /// Abandons the export and removes the `.part` file.
    pub fn cancel(self) {
        drop(self);
    }
}

/// The encoder that this device would use for `settings`, or why there is none. Writes nothing.
pub fn check_encoder(settings: &ExportSettings) -> Result<String> {
    settings.validate()?;
    Ok(open_video_encoder(settings, false)?.name().to_owned())
}

/// Writes `audio` as a complete audio-only file.
pub fn export_audio(
    path: impl AsRef<Path>,
    audio: &Audio,
    settings: &AudioFileSettings,
) -> Result<ExportSummary> {
    let mut encoder = Encoder::create_audio(path, settings)?;
    encoder.push_audio(audio)?;
    encoder.finish()
}

/// Facts about the linked FFmpeg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    pub version: String,
    pub license: String,
    pub configuration: String,
}

pub fn build_info() -> BuildInfo {
    ffi::init();
    BuildInfo {
        version: ffi::version(),
        license: ffi::license(),
        configuration: ffi::configuration(),
    }
}

/// Whether this FFmpeg build contains an encoder (`encoder`) or decoder with that name.
pub fn codec_available(name: &str, encoder: bool) -> bool {
    ffi::init();
    ffi::codec_exists(name, encoder)
}

/// Fails unless `info` describes an LGPL-only FFmpeg: no `--enable-gpl`, `--enable-nonfree`,
/// `--enable-version3` (which would make the LGPL parts v3-only), x264, x265 or fdk-aac, and an
/// `LGPL` license string.
pub fn check_lgpl(info: &BuildInfo) -> Result<()> {
    let banned = [
        "--enable-gpl",
        "--enable-nonfree",
        "--enable-version3",
        "libx264",
        "libx265",
        "libfdk",
    ];
    if let Some(flag) = banned
        .iter()
        .find(|flag| info.configuration.contains(*flag))
    {
        return Err(MediaError::NotLgpl(format!(
            "the configuration contains {flag}"
        )));
    }
    if !info.license.starts_with("LGPL") {
        return Err(MediaError::NotLgpl(format!(
            "the license is {:?}",
            info.license
        )));
    }
    Ok(())
}

/// [`check_lgpl`] on the FFmpeg this crate is linked against.
pub fn assert_lgpl_build() -> Result<()> {
    check_lgpl(&build_info())
}
