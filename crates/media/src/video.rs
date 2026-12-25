//! Seek-accurate video decoding to RGBA [`Frame`]s.
//!
//! [`VideoDecoder::frame_at`] returns the picture on screen at a time: it seeks to the key frame
//! at or before the time (or keeps decoding forward when the time is just ahead of the last
//! decoded picture), decodes to the target and keeps that picture, so asking again for the same
//! picture decodes nothing.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::{
    Bright, DeepFrame, Fine, Frame, HdrFrame, MAX_DIMENSION, Picture, PictureKind, PictureSample,
    Raster, Sample,
};

use crate::colour::{Conversion, HdrConversion, fine_signal, white_code};
use crate::error::{MediaError, Result};
use crate::ffi::{Decoder, Input, Packet, RawFrame, Scaler, StreamDesc, sys};
use crate::probe::describe_file;
use crate::timing::TimeBase;
use crate::types::{HdrToSdr, HwPolicy, Rotation, StreamKind, VideoInfo};

/// Source pictures larger than this many pixels are refused before any buffer is allocated.
const MAX_SOURCE_PIXELS: u64 = 64 * 1024 * 1024;
/// A target further ahead than this keeps seeking instead of decoding forward.
const FORWARD_DECODE_SECONDS: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Scale pictures down so neither side exceeds this (aspect kept, never upscaled).
    pub max_dimension: Option<u32>,
    pub hardware: HwPolicy,
    /// How HDR and wide-gamut pictures are converted to 8-bit sRGB.
    pub hdr_to_sdr: HdrToSdr,
}

impl Default for DecodeOptions {
    fn default() -> DecodeOptions {
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Auto,
            hdr_to_sdr: HdrToSdr::Automatic,
        }
    }
}

/// How the output picture is sized relative to the displayed source size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Fit {
    Max(Option<u32>),
    Height(u32),
    /// Multiply both sides by the factor, rounding each to an even number (for 4:2:0 encoders). A
    /// factor that would leave a side under 16 pixels is raised: OpenH264 encodes nothing smaller.
    EvenFactor(f64),
}

/// A decoded picture and when it is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedFrame {
    pub time: Ticks,
    pub frame: Frame,
}

struct Decoded {
    raw: RawFrame,
    pts: i64,
}

/// The picture the decoder returned last, with the presentation interval it covers.
struct Held {
    start: i64,
    end: i64,
    picture: Picture,
}

impl Held {
    fn covers(&self, pts: i64) -> bool {
        pts >= self.start && pts < self.end
    }
}

/// Work a [`VideoDecoder`] has done since it was opened. Counts only; they never change a result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecodeCounters {
    /// Demuxer seeks, each one a jump away from the sequential read position.
    pub seeks: u64,
    /// Decoded pictures converted to RGBA (one per picture that a frame was built from).
    pub frames_converted: u64,
}

pub struct VideoDecoder {
    input: Input,
    decoder: Decoder,
    stream: usize,
    time_base: TimeBase,
    start_pts: i64,
    info: VideoInfo,
    hardware: HwPolicy,
    /// Size of the scaled picture before rotation, as the decoder was opened.
    full: (u32, u32),
    /// The same after [`VideoDecoder::set_shrink`].
    scaled: (u32, u32),
    scaler: Scaler,
    /// Set when the stream needs HDR or wide-gamut conversion; `None` keeps the legacy path.
    conversion: Option<Arc<Conversion>>,
    /// Made when a picture for an HDR project is asked for first.
    hdr_conversion: Option<HdrConversion>,
    packet: Packet,
    lookahead: Option<Decoded>,
    /// Presentation timestamp of the newest decoded frame, in stream units.
    previous_pts: Option<i64>,
    /// Length of one frame in stream units.
    frame_pts: i64,
    sent_flush: bool,
    at_eof: bool,
    forward_limit: i64,
    held: Option<Held>,
    duration: Ticks,
    counters: DecodeCounters,
}

fn pick_video_stream(input: &Input) -> Option<StreamDesc> {
    (0..input.stream_count())
        .filter_map(|i| input.describe(i))
        .find(|d| d.kind == StreamKind::Video && !d.attached_picture)
}

/// The shortest side OpenH264 accepts.
pub(crate) const MIN_ENCODED_SIDE: u32 = 16;

fn scaled_dimensions(info: &VideoInfo, fit: Fit) -> (u32, u32) {
    let (display_w, display_h) = (f64::from(info.width), f64::from(info.height));
    if let Fit::EvenFactor(factor) = fit {
        let shorter = info.coded_width.min(info.coded_height).max(1);
        let factor = factor.max(f64::from(MIN_ENCODED_SIDE) / f64::from(shorter));
        let even = |v: u32| (f64::from(v) * factor / 2.0).round() as u32 * 2;
        return (even(info.coded_width), even(info.coded_height));
    }
    let factor = match fit {
        Fit::Max(None) => 1.0,
        Fit::Max(Some(limit)) => (f64::from(limit.max(1)) / display_w.max(display_h)).min(1.0),
        Fit::Height(height) => (f64::from(height.max(1)) / display_h).min(1.0),
        Fit::EvenFactor(_) => 1.0,
    };
    let scale = |v: u32| ((f64::from(v) * factor).round() as u32).max(1);
    (scale(info.coded_width), scale(info.coded_height))
}

impl VideoDecoder {
    pub fn open(path: impl AsRef<Path>, options: DecodeOptions) -> Result<VideoDecoder> {
        VideoDecoder::open_fit(
            path.as_ref(),
            options.hardware,
            Fit::Max(options.max_dimension),
            options.hdr_to_sdr,
        )
    }

    pub(crate) fn open_fit(
        path: &Path,
        hardware: HwPolicy,
        fit: Fit,
        hdr_to_sdr: HdrToSdr,
    ) -> Result<VideoDecoder> {
        let input = Input::open(path)?;
        let probe = describe_file(path, &input)?;
        let desc =
            pick_video_stream(&input).ok_or_else(|| MediaError::NoVideo(path.to_path_buf()))?;
        let info = probe
            .video
            .ok_or_else(|| MediaError::NoVideo(path.to_path_buf()))?;
        let (coded_w, coded_h) = (u64::from(info.coded_width), u64::from(info.coded_height));
        if coded_w == 0 || coded_h == 0 {
            return Err(MediaError::Open {
                path: path.to_path_buf(),
                message: "the video has no picture size".to_owned(),
            });
        }
        if coded_w > u64::from(MAX_DIMENSION)
            || coded_h > u64::from(MAX_DIMENSION)
            || coded_w * coded_h > MAX_SOURCE_PIXELS
        {
            return Err(MediaError::TooLarge(coded_w, coded_h));
        }
        let time_base = TimeBase::new(desc.time_base.0, desc.time_base.1)?;
        let decoder = Decoder::open(&input, desc.index, desc.time_base, hardware)?;
        let scaled = scaled_dimensions(&info, fit);
        let conversion = match hdr_to_sdr {
            HdrToSdr::Automatic => Conversion::new(&info.colour).map(Arc::new),
            HdrToSdr::Off => None,
        };
        let start_pts = desc.start_time.unwrap_or(0);
        let frame_pts = nominal_frame_pts(&info, time_base);
        Ok(VideoDecoder {
            input,
            decoder,
            stream: desc.index,
            time_base,
            start_pts,
            hardware,
            full: scaled,
            scaled,
            scaler: Scaler::new()?,
            conversion,
            hdr_conversion: None,
            packet: Packet::new()?,
            lookahead: None,
            previous_pts: None,
            frame_pts,
            sent_flush: false,
            at_eof: false,
            forward_limit: time_base.floor_pts(Ticks(FORWARD_DECODE_SECONDS * TICKS_PER_SECOND))?,
            held: None,
            duration: info.duration.filter(|d| d.0 > 0).unwrap_or(probe.duration),
            info,
            counters: DecodeCounters::default(),
        })
    }

    pub fn info(&self) -> &VideoInfo {
        &self.info
    }

    /// Work done since the decoder was opened.
    pub fn counters(&self) -> DecodeCounters {
        self.counters
    }

    /// Length of the video.
    pub fn duration(&self) -> Ticks {
        self.duration
    }

    /// Size of the pictures this decoder returns (rotation applied).
    pub fn output_size(&self) -> (u32, u32) {
        if self.info.rotation.swaps_axes() {
            (self.scaled.1, self.scaled.0)
        } else {
            self.scaled
        }
    }

    /// Makes the next pictures `by` times smaller than the decoder was opened for. Only the
    /// conversion after decoding changes, so this costs no seek.
    pub fn set_shrink(&mut self, by: u32) {
        let side = |full: u32| (f64::from(full) / f64::from(by.max(1))).round().max(1.0) as u32;
        let scaled = (side(self.full.0), side(self.full.1));
        if scaled != self.scaled {
            self.scaled = scaled;
            self.held = None;
        }
    }

    /// Stream position of the decoder: the time of the picture it reads next, or of the held one.
    pub fn position(&self) -> Option<Ticks> {
        let pts = self
            .lookahead
            .as_ref()
            .map(|ahead| ahead.pts)
            .or(self.held.as_ref().map(|held| held.start))?;
        self.ticks_of(pts).ok()
    }

    /// Whether `t` can be read without a seek: it is inside the held picture, or the decoder is
    /// just ahead of it and decodes forward to `t`.
    pub fn continues_to(&self, t: Ticks) -> bool {
        let Ok(target) = self.target_pts(t) else {
            return false;
        };
        self.held.as_ref().is_some_and(|held| held.covers(target)) || self.reads_forward_to(target)
    }

    /// The picture on screen at `t` (time since the start of the video). Times just past the
    /// last picture give the last picture; times more than a frame past the end are an error.
    pub fn frame_at(&mut self, t: Ticks) -> Result<Frame> {
        self.picture_at(t)
    }

    /// [`VideoDecoder::frame_at`] as the kind of picture a project is calculated in. A picture for an
    /// HDR project keeps its highlights, whatever [`DecodeOptions::hdr_to_sdr`] says.
    pub fn picture_at<S: DecodeSample>(&mut self, t: Ticks) -> Result<Raster<S>> {
        let target = self.target_pts(t)?;
        if let Some(held) = self.held.as_ref().filter(|held| held.covers(target))
            && let Some(picture) = S::of(&held.picture)
        {
            return Ok(Raster::clone(picture));
        }
        let read = match self.read::<S>(target) {
            Err(error) => {
                self.go_on_in_software(error)?;
                self.read(target)
            }
            read => read,
        };
        let (picture, start, end) = read?;
        let picture = Arc::new(picture);
        self.held = Some(Held {
            start,
            end,
            picture: S::picture(Arc::clone(&picture)),
        });
        Ok(Arc::unwrap_or_clone(picture))
    }

    /// The picture that covers `target`, and from when to when it is shown.
    fn read<S: DecodeSample>(&mut self, target: i64) -> Result<(Raster<S>, i64, i64)> {
        let (current, end) = self.position_at(target)?;
        let start = current.pts;
        Ok((self.convert(current.raw)?, start, end))
    }

    /// A system takes its decoder away when the computer sleeps, when too many videos are open or
    /// when its driver starts again. Then the same file is read on in software, which starts with a
    /// seek. The error is given back when this is not about hardware, or hardware was asked for.
    fn go_on_in_software(&mut self, error: MediaError) -> Result<()> {
        let lost = matches!(error, MediaError::Ffmpeg { .. }) && self.decoder.is_hardware();
        let stream = self.input.describe(self.stream);
        let (true, HwPolicy::Auto, Some(stream)) = (lost, self.hardware, stream) else {
            return Err(error);
        };
        self.decoder = Decoder::open(&self.input, self.stream, stream.time_base, HwPolicy::Off)?;
        self.hardware = HwPolicy::Off;
        self.lookahead = None;
        Ok(())
    }

    /// The pictures shown from `range.start` (the one on screen at that moment included) up to
    /// but excluding `range.end`, decoded once, in order.
    pub fn frames(&mut self, range: Range<Ticks>) -> Result<FrameIter<'_>> {
        if range.end.0 <= range.start.0 {
            return Err(MediaError::InvalidArgument(
                "the frame range is empty".to_owned(),
            ));
        }
        let first = self.target_pts(range.start)?;
        let end = self
            .time_base
            .round_pts(range.end)?
            .saturating_add(self.start_pts);
        let mut frames = FrameIter {
            decoder: self,
            first: None,
            start_pts: first,
            last: None,
            end_pts: end,
            done: false,
        };
        if let Err(error) = frames.go_to_next() {
            frames.decoder.go_on_in_software(error)?;
            frames.go_to_next()?;
        }
        Ok(frames)
    }

    fn target_pts(&self, t: Ticks) -> Result<i64> {
        let tolerance = self.time_base.to_ticks(self.frame_pts)?;
        if t.0 < 0 || t.0 > self.duration.0.saturating_add(tolerance.0) {
            return Err(MediaError::OutOfRange(format!("{} ticks", t.0)));
        }
        Ok(self.time_base.round_pts(t)?.saturating_add(self.start_pts))
    }

    fn ticks_of(&self, pts: i64) -> Result<Ticks> {
        self.time_base.to_ticks(pts.saturating_sub(self.start_pts))
    }

    /// Decodes until the frame covering `target` is found. Returns it with the end of its
    /// presentation interval.
    fn position_at(&mut self, target: i64) -> Result<(Decoded, i64)> {
        if !self.reads_forward_to(target) {
            self.seek_to(target)?;
        }
        self.scan(target)?
            .ok_or_else(|| MediaError::OutOfRange(format!("no picture at pts {target}")))
    }

    /// Whether `target` is just ahead of the lookahead picture, close enough to decode forward
    /// instead of seeking.
    fn reads_forward_to(&self, target: i64) -> bool {
        self.lookahead
            .as_ref()
            .is_some_and(|ahead| target >= ahead.pts && target - ahead.pts <= self.forward_limit)
    }

    fn seek_to(&mut self, target: i64) -> Result<()> {
        self.input.seek(self.stream, target)?;
        self.counters.seeks += 1;
        self.decoder.flush();
        self.lookahead = None;
        self.previous_pts = None;
        self.sent_flush = false;
        self.at_eof = false;
        Ok(())
    }

    /// Reads frames until one starts after `target`; the one before it is the answer. When the
    /// very first frame after a seek is already past the target, the target precedes the first
    /// picture and that picture is the answer.
    fn scan(&mut self, target: i64) -> Result<Option<(Decoded, i64)>> {
        let mut current: Option<Decoded> = None;
        loop {
            let next = match self.lookahead.take() {
                Some(frame) => Some(frame),
                None => self.next_decoded()?,
            };
            let Some(frame) = next else {
                let end_gap = self.frame_pts;
                return Ok(current.map(|c| {
                    let end = c.pts + end_gap;
                    (c, end)
                }));
            };
            if frame.pts <= target {
                current = Some(frame);
                continue;
            }
            return Ok(match current {
                Some(c) => {
                    let end = frame.pts;
                    self.lookahead = Some(frame);
                    Some((c, end))
                }
                None => {
                    let end = frame.pts + self.frame_pts;
                    Some((frame, end))
                }
            });
        }
    }

    /// The next decoded picture in presentation order, or `None` at the end of the stream.
    /// Read errors end the stream like a truncated file does.
    fn next_decoded(&mut self) -> Result<Option<Decoded>> {
        let mut raw = RawFrame::new()?;
        loop {
            if self.decoder.receive(&mut raw)? {
                let pts = raw
                    .best_effort_pts()
                    .or_else(|| raw.pts())
                    .unwrap_or_else(|| {
                        self.previous_pts
                            .map_or(self.start_pts, |p| p + self.frame_pts)
                    });
                if self.info.frame_rate.is_none()
                    && let Some(previous) = self.previous_pts
                    && pts > previous
                {
                    self.frame_pts = pts - previous;
                }
                self.previous_pts = Some(pts);
                return Ok(Some(Decoded { raw, pts }));
            }
            if self.sent_flush {
                return Ok(None);
            }
            if self.at_eof {
                self.decoder.send(None)?;
                self.sent_flush = true;
                continue;
            }
            match self.input.read(&mut self.packet) {
                Ok(true) => {}
                Ok(false) | Err(_) => {
                    self.at_eof = true;
                    continue;
                }
            }
            if self.packet.stream_index() == self.stream {
                self.decoder.send(Some(&self.packet))?;
            }
            self.packet.unref();
        }
    }

    fn convert<S: DecodeSample>(&mut self, mut raw: RawFrame) -> Result<Raster<S>> {
        if raw.is_hardware() {
            raw = raw.download()?;
        } else if self.hardware == HwPolicy::Required {
            return Err(MediaError::HardwareUnavailable {
                what: "decoding",
                reason: format!(
                    "the {} decoder has no hardware path on this platform",
                    self.info.codec
                ),
            });
        }
        let alpha = match self.conversion.is_some() || S::KIND != PictureKind::Normal {
            true if self.info.has_alpha => Some(self.alpha(&mut raw)?),
            _ => None,
        };
        let mut picture = S::convert(self, RawPicture(raw))?;
        if let Some(alpha) = alpha {
            let (from, _) = alpha.data().as_chunks::<4>();
            let (to, _) = picture.data_mut().as_chunks_mut::<4>();
            for (to, from) in to.iter_mut().zip(from) {
                to[3] = S::alpha_from_level(f32::from(from[3]));
            }
        }
        self.counters.frames_converted += 1;
        rotate_frame(&picture, self.info.rotation)
    }

    /// How visible each pixel is, in the fourth channel. The conversions of deep pictures know
    /// three.
    fn alpha(&mut self, raw: &mut RawFrame) -> Result<Frame> {
        raw.ensure_colorspace(is_hd(raw));
        let mut rgba = RawFrame::video(sys::AV_PIX_FMT_RGBA, self.scaled.0, self.scaled.1)?;
        self.scaler.convert(raw, &mut rgba)?;
        rgba.to_rgba_frame()
    }

    fn white(&self) -> f32 {
        white_code(self.info.colour.range, self.info.bit_depth)
    }

    /// The picture scaled, in 16 bits per channel and otherwise as the stream stores it.
    fn wide(&mut self, mut raw: RawFrame) -> Result<RawFrame> {
        match &self.conversion {
            Some(conversion) => raw.set_color(conversion.colorspace(), conversion.full_range()),
            None => raw.ensure_colorspace(is_hd(&raw)),
        }
        let mut wide = RawFrame::video(sys::AV_PIX_FMT_RGB48LE, self.scaled.0, self.scaled.1)?;
        wide.copy_light_tags(&raw);
        self.scaler.convert(&raw, &mut wide)?;
        Ok(wide)
    }
}

fn is_hd(raw: &RawFrame) -> bool {
    raw.height() >= 720 || raw.width() >= 1280
}

/// A kind of picture that video can be decoded to.
pub trait DecodeSample: PictureSample {
    #[doc(hidden)]
    fn convert(decoder: &mut VideoDecoder, raw: RawPicture) -> Result<Raster<Self>>;
}

/// A decoded picture before its conversion.
#[doc(hidden)]
pub struct RawPicture(RawFrame);

impl DecodeSample for u8 {
    fn convert(decoder: &mut VideoDecoder, RawPicture(mut raw): RawPicture) -> Result<Frame> {
        let (width, height) = decoder.scaled;
        if let Some(conversion) = decoder.conversion.clone() {
            let wide = decoder.wide(raw)?;
            let stride = wide.linesize(0);
            return conversion.convert(wide.plane0(), stride, width, height, Conversion::byte);
        }
        raw.ensure_colorspace(is_hd(&raw));
        let mut rgba = RawFrame::video(sys::AV_PIX_FMT_RGBA, width, height)?;
        decoder.scaler.convert(&raw, &mut rgba)?;
        rgba.to_rgba_frame()
    }
}

impl DecodeSample for Fine {
    fn convert(decoder: &mut VideoDecoder, RawPicture(raw): RawPicture) -> Result<DeepFrame> {
        let (width, height) = decoder.scaled;
        let wide = decoder.wide(raw)?;
        let (pixels, stride) = (wide.plane0(), wide.linesize(0));
        match &decoder.conversion {
            Some(conversion) => conversion.convert(pixels, stride, width, height, |_, light| {
                Fine::from_linear(light)
            }),
            None => fine_signal(pixels, stride, width, height, decoder.white()),
        }
    }
}

impl DecodeSample for Bright {
    fn convert(decoder: &mut VideoDecoder, RawPicture(raw): RawPicture) -> Result<HdrFrame> {
        let (width, height) = decoder.scaled;
        let wide = decoder.wide(raw)?;
        let (colour, white) = (decoder.info.colour, decoder.white());
        let conversion = decoder
            .hdr_conversion
            .get_or_insert_with(|| HdrConversion::new(&colour, white));
        conversion.convert(wide.plane0(), wide.linesize(0), width, height)
    }
}

/// Pictures from [`VideoDecoder::frames`].
pub struct FrameIter<'a> {
    decoder: &'a mut VideoDecoder,
    first: Option<Decoded>,
    /// The first one covers this.
    start_pts: i64,
    /// The one that was given out last.
    last: Option<i64>,
    end_pts: i64,
    done: bool,
}

impl FrameIter<'_> {
    /// Puts the decoder where the next picture of the range is read.
    fn go_to_next(&mut self) -> Result<()> {
        let (covers, _) = self
            .decoder
            .position_at(self.last.unwrap_or(self.start_pts))?;
        // What follows the last one waits in the decoder.
        self.first = self.last.is_none().then_some(covers);
        Ok(())
    }

    fn read(&mut self) -> Result<Option<TimedFrame>> {
        let known = self.first.take().or_else(|| self.decoder.lookahead.take());
        let next = match known {
            Some(next) => Some(next),
            None => self.decoder.next_decoded()?,
        };
        let Some(Decoded { raw, pts }) = next else {
            return Ok(None);
        };
        if self.last.is_some() && pts >= self.end_pts {
            self.decoder.lookahead = Some(Decoded { raw, pts });
            return Ok(None);
        }
        let time = Ticks(self.decoder.ticks_of(pts)?.0.max(0));
        let frame = self.decoder.convert(raw)?;
        self.last = Some(pts);
        Ok(Some(TimedFrame { time, frame }))
    }

    fn read_in_software(&mut self, error: MediaError) -> Result<Option<TimedFrame>> {
        self.decoder.go_on_in_software(error)?;
        self.go_to_next()?;
        self.read()
    }
}

impl Iterator for FrameIter<'_> {
    type Item = Result<TimedFrame>;

    fn next(&mut self) -> Option<Result<TimedFrame>> {
        if self.done {
            return None;
        }
        let read = self.read().or_else(|error| self.read_in_software(error));
        self.done = !matches!(read, Ok(Some(_)));
        read.transpose()
    }
}

/// `count` pictures spread evenly over the video, each `height` pixels tall (never upscaled).
pub fn thumbnail_strip(path: impl AsRef<Path>, count: usize, height: u32) -> Result<Vec<Frame>> {
    if count == 0 || count > MAX_THUMBNAILS {
        return Err(MediaError::InvalidArgument(format!(
            "thumbnail count {count} is outside 1..={MAX_THUMBNAILS}"
        )));
    }
    if height == 0 || height > MAX_DIMENSION {
        return Err(MediaError::InvalidArgument(format!(
            "thumbnail height {height} is outside 1..={MAX_DIMENSION}"
        )));
    }
    let mut decoder = VideoDecoder::open_fit(
        path.as_ref(),
        HwPolicy::Auto,
        Fit::Height(height),
        HdrToSdr::Automatic,
    )?;
    let duration = i128::from(decoder.duration().0);
    let mut strip = Vec::with_capacity(count);
    for i in 0..count {
        let t = duration * (2 * i as i128 + 1) / (2 * count as i128);
        strip.push(decoder.frame_at(Ticks(t as i64))?);
    }
    Ok(strip)
}

const MAX_THUMBNAILS: usize = 1024;

/// Rotates `frame` counter-clockwise by `rotation`.
pub fn rotate_frame<S: Sample>(frame: &Raster<S>, rotation: Rotation) -> Result<Raster<S>> {
    if rotation == Rotation::None {
        return Ok(frame.clone());
    }
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let (out_w, out_h) = if rotation.swaps_axes() {
        (h, w)
    } else {
        (w, h)
    };
    let src = frame.data();
    let mut out = vec![S::default(); src.len()];
    for y in 0..out_h {
        for x in 0..out_w {
            let (sx, sy) = match rotation {
                Rotation::None => (x, y),
                Rotation::Quarter => (w - 1 - y, x),
                Rotation::Half => (w - 1 - x, h - 1 - y),
                Rotation::ThreeQuarter => (y, h - 1 - x),
            };
            let from = (sy * w + sx) * 4;
            let to = (y * out_w + x) * 4;
            out[to..to + 4].copy_from_slice(&src[from..from + 4]);
        }
    }
    Ok(Raster::from_rgba(out_w as u32, out_h as u32, out)?)
}

/// One frame's length in stream units, from the nominal frame rate (30 fps when unknown).
fn nominal_frame_pts(info: &VideoInfo, time_base: TimeBase) -> i64 {
    let (num, den) = info
        .frame_rate
        .map_or((30, 1), |r| (i128::from(r.num()), i128::from(r.den())));
    let pts = i128::from(time_base.den) * den / (i128::from(time_base.num) * num);
    i64::try_from(pts).unwrap_or(1).max(1)
}

#[cfg(test)]
mod tests {
    use reframe_core::time::FrameRate;

    use super::*;
    use crate::{Container, Encoder, ExportSettings, VideoCodec};

    const FRAMES: i64 = 9;

    fn at(frame: i64) -> Ticks {
        FrameRate::FPS_30.frame_start(frame).unwrap()
    }

    /// A lossless video, each picture in a grey of its own.
    fn video(folder: &Path) -> std::path::PathBuf {
        let path = folder.join("video.mkv");
        let rate = FrameRate::FPS_30;
        let mut settings = ExportSettings::new(32, 32, rate, VideoCodec::Ffv1, Container::Mkv);
        settings.hardware = HwPolicy::Off;
        let mut encoder = Encoder::create(&path, &settings).unwrap();
        for n in 0..FRAMES {
            let grey = 20 * n as u8;
            let picture = Frame::filled(32, 32, [grey, grey, grey, 255]).unwrap();
            encoder.push_video(&picture, n).unwrap();
        }
        encoder.finish().unwrap();
        path
    }

    fn lost_after(path: &Path, packets: u32) -> VideoDecoder {
        let mut decoder = VideoDecoder::open(path, DecodeOptions::default()).unwrap();
        decoder.decoder.lost_after = Some(packets);
        decoder
    }

    #[test]
    fn lost_hardware_is_replaced_at_the_same_picture() {
        let folder = tempfile::tempdir().unwrap();
        let path = video(folder.path());
        let mut software = VideoDecoder::open(&path, DecodeOptions::default()).unwrap();
        let single: Vec<Frame> = (0..FRAMES)
            .map(|n| software.frame_at(at(n)).unwrap())
            .collect();
        let range = at(2)..at(7);
        let several: Vec<TimedFrame> = software
            .frames(range.clone())
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(several.len(), 5);
        // At every packet, and at the end of the file.
        for packets in 0..=FRAMES as u32 + 1 {
            let mut decoder = lost_after(&path, packets);
            for (n, picture) in single.iter().enumerate() {
                assert_eq!(
                    &decoder.frame_at(at(n as i64)).unwrap(),
                    picture,
                    "{packets}"
                );
            }
            let mut decoder = lost_after(&path, packets);
            let frames = decoder.frames(range.clone()).unwrap();
            let frames: Vec<TimedFrame> = frames.map(Result::unwrap).collect();
            assert!(frames == several, "lost after {packets}");
        }
    }

    #[test]
    fn hardware_that_was_asked_for_is_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let mut decoder = lost_after(&video(folder.path()), 0);
        decoder.hardware = HwPolicy::Required;
        let error = decoder.frame_at(at(0)).unwrap_err();
        assert!(matches!(error, MediaError::Ffmpeg { .. }), "{error}");
    }
}
