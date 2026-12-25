use std::ffi::{CStr, c_int};
use std::path::Path;
use std::ptr::NonNull;

use super::codec::EncoderContext;
use super::sys;
use super::{Dict, check, cstring, ffmpeg_error, file_url};
use crate::error::{MediaError, Result};
use crate::types::StreamKind;

/// Demuxers the editor accepts. Everything else (playlists, `concat`, `sdp`, ...) is refused so a
/// project file's media path can never make FFmpeg open other files or sockets.
const ALLOWED_DEMUXERS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,flv,mpegts,mpeg,mpegvideo,\
ogg,wav,aiff,mp3,flac,aac,ac3,eac3,amr,gif,apng,image2,gif_pipe,png_pipe,jpeg_pipe,webp_pipe";

/// An owned `AVPacket`.
pub(crate) struct Packet {
    ptr: *mut sys::AVPacket,
}

// SAFETY: the packet and its buffer are owned exclusively; no thread affinity.
unsafe impl Send for Packet {}

impl Packet {
    pub(crate) fn new() -> Result<Packet> {
        // SAFETY: av_packet_alloc has no preconditions; null means out of memory.
        let ptr = unsafe { sys::av_packet_alloc() };
        if ptr.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "av_packet_alloc"));
        }
        Ok(Packet { ptr })
    }

    /// A key packet holding a copy of `data`.
    pub(crate) fn from_bytes(data: &[u8], stream_index: usize) -> Result<Packet> {
        let packet = Packet::new()?;
        let size = c_int::try_from(data.len())
            .map_err(|_| MediaError::InvalidArgument("packet too large".to_owned()))?;
        // SAFETY: packet.ptr is valid; av_new_packet allocates `size` writable bytes.
        check(
            unsafe { sys::av_new_packet(packet.ptr, size) },
            "av_new_packet",
        )?;
        // SAFETY: av_new_packet just gave (*ptr).data `size` writable bytes; data has `size`.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), (*packet.ptr).data, data.len());
            (*packet.ptr).stream_index = stream_index as c_int;
            (*packet.ptr).flags |= sys::AV_PKT_FLAG_KEY as c_int;
            (*packet.ptr).pts = 0;
            (*packet.ptr).dts = 0;
        }
        Ok(packet)
    }

    pub(crate) fn as_ptr(&self) -> *const sys::AVPacket {
        self.ptr
    }

    pub(crate) fn as_mut_ptr(&mut self) -> *mut sys::AVPacket {
        self.ptr
    }

    pub(crate) fn stream_index(&self) -> usize {
        // SAFETY: self.ptr is valid for the lifetime of self.
        usize::try_from(unsafe { (*self.ptr).stream_index }).unwrap_or(usize::MAX)
    }

    pub(crate) fn set_stream_index(&mut self, index: usize) {
        // SAFETY: self.ptr is valid and exclusively owned.
        unsafe { (*self.ptr).stream_index = index as c_int };
    }

    pub(crate) fn unref(&mut self) {
        // SAFETY: self.ptr is valid; av_packet_unref resets it for reuse.
        unsafe { sys::av_packet_unref(self.ptr) };
    }

    pub(crate) fn pts(&self) -> Option<i64> {
        // SAFETY: self.ptr is valid.
        let pts = unsafe { (*self.ptr).pts };
        (pts != sys::AV_NOPTS_VALUE).then_some(pts)
    }

    pub(crate) fn duration(&self) -> i64 {
        // SAFETY: self.ptr is valid.
        unsafe { (*self.ptr).duration }
    }

    pub(crate) fn set_duration(&mut self, duration: i64) {
        // SAFETY: self.ptr is valid and exclusively owned.
        unsafe { (*self.ptr).duration = duration };
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        // SAFETY: self.ptr came from av_packet_alloc and is freed exactly once.
        unsafe { sys::av_packet_free(&mut self.ptr) };
    }
}

/// Colour tags and HDR side data as the stream stores them, before `probe` resolves them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StreamColour {
    /// Raw `AVColorPrimaries`, `AVColorTransferCharacteristic`, `AVColorSpace` and `AVColorRange`.
    pub primaries: i32,
    pub transfer: i32,
    pub matrix: i32,
    pub range: i32,
    /// `(profile, compatibility id)` from the `dvcC` record: profile is bits 7..1 of byte 2,
    /// compatibility id is bits 7..4 of byte 4.
    pub dolby_vision: Option<(u8, u8)>,
    pub max_cll_nits: Option<u32>,
    pub mastering_max_nits: Option<u32>,
}

/// One entry of an array of `count` packet side data.
///
/// # Safety
/// `side` points to `count` valid entries that outlive the returned bytes.
unsafe fn side_bytes<'a>(
    side: *const sys::AVPacketSideData,
    count: c_int,
    kind: sys::AVPacketSideDataType,
) -> Option<&'a [u8]> {
    // SAFETY: promised by the caller; the entry's data holds `size` bytes.
    unsafe {
        let found = sys::av_packet_side_data_get(side, count, kind);
        (!found.is_null() && !(*found).data.is_null())
            .then(|| std::slice::from_raw_parts((*found).data, (*found).size))
    }
}

/// # Safety
/// As for [`side_bytes`].
unsafe fn icc(side: *const sys::AVPacketSideData, count: c_int) -> Option<Vec<u8>> {
    // SAFETY: promised by the caller.
    unsafe { side_bytes(side, count, sys::AV_PKT_DATA_ICC_PROFILE) }.map(<[u8]>::to_vec)
}

/// # Safety
/// As for [`side_bytes`].
unsafe fn display_matrix(side: *const sys::AVPacketSideData, count: c_int) -> Option<[i32; 9]> {
    // SAFETY: promised by the caller.
    let bytes = unsafe { side_bytes(side, count, sys::AV_PKT_DATA_DISPLAYMATRIX) }?;
    let mut matrix = [0; 9];
    for (index, value) in matrix.iter_mut().enumerate() {
        *value = ne_i32(bytes, index * 4)?;
    }
    Some(matrix)
}

fn ne_bytes<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at + N)?.try_into().ok()
}

fn ne_i32(bytes: &[u8], at: usize) -> Option<i32> {
    ne_bytes::<4>(bytes, at).map(i32::from_ne_bytes)
}

fn ne_u32(bytes: &[u8], at: usize) -> Option<u32> {
    ne_bytes::<4>(bytes, at).map(u32::from_ne_bytes)
}

/// Peak luminance from an `AVMasteringDisplayMetadata` payload, in whole nits.
fn mastering_max_nits(bytes: &[u8]) -> Option<u32> {
    const MAX_LUMINANCE: usize = 72;
    const HAS_LUMINANCE: usize = 84;
    if ne_i32(bytes, HAS_LUMINANCE)? == 0 {
        return None;
    }
    let num = ne_i32(bytes, MAX_LUMINANCE)?;
    let den = ne_i32(bytes, MAX_LUMINANCE + 4)?;
    u32::try_from(num.checked_div(den)?).ok()
}

/// Everything the safe layer needs to know about one stream, copied out by value.
#[derive(Debug, Clone)]
pub(crate) struct StreamDesc {
    pub index: usize,
    pub kind: StreamKind,
    pub codec_name: String,
    pub time_base: (i32, i32),
    pub start_time: Option<i64>,
    pub duration: Option<i64>,
    pub avg_frame_rate: (i32, i32),
    pub r_frame_rate: (i32, i32),
    pub width: i32,
    pub height: i32,
    pub pixel_format_name: String,
    pub has_alpha: bool,
    pub bit_depth: u8,
    pub sample_rate: i32,
    pub channels: i32,
    pub attached_picture: bool,
    pub rotation_degrees: f64,
    pub colour: StreamColour,
}

/// The main picture of a HEIF file: tiles that lie side by side on a canvas.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Still {
    pub canvas: (u32, u32),
    /// The part of the canvas that is the picture: left, top, width, height.
    pub shown: (u32, u32, u32, u32),
    /// The stream of each tile and where it lies.
    pub tiles: Vec<(usize, (i32, i32))>,
    /// A display matrix, as nine numbers in row order.
    pub matrix: Option<[i32; 9]>,
    pub icc: Option<Vec<u8>>,
    /// Raw `AVColorPrimaries`.
    pub primaries: i32,
}

/// More tiles than the largest photo has.
const MAX_TILES: u32 = 4096;

/// The context a successful call left in `ctx`.
fn opened(
    ctx: *mut sys::AVFormatContext,
    call: &'static str,
) -> Result<NonNull<sys::AVFormatContext>> {
    NonNull::new(ctx).ok_or_else(|| ffmpeg_error(sys::AVERROR(12), call))
}

/// An opened demuxer.
pub(crate) struct Input {
    ctx: NonNull<sys::AVFormatContext>,
}

// SAFETY: the format context is owned exclusively and has no thread affinity; it is never used
// from two threads at once because every method takes `&mut self` or `&self` of one owner.
unsafe impl Send for Input {}

impl Input {
    pub(crate) fn open(path: &Path) -> Result<Input> {
        super::init();
        let url = file_url(path)?;
        let mut options = Dict::new();
        options.set("protocol_whitelist", "file")?;
        options.set("format_whitelist", ALLOWED_DEMUXERS)?;
        let mut ctx: *mut sys::AVFormatContext = std::ptr::null_mut();
        // SAFETY: ctx is null so FFmpeg allocates it; url is NUL-terminated; options is a valid
        // dictionary that FFmpeg may consume entries from. On failure ctx is freed by FFmpeg.
        let code = unsafe {
            sys::avformat_open_input(
                &mut ctx,
                url.as_ptr(),
                std::ptr::null(),
                options.as_mut_ptr(),
            )
        };
        if code < 0 {
            return Err(MediaError::Open {
                path: path.to_path_buf(),
                message: super::ffmpeg_error(code, "avformat_open_input").to_string(),
            });
        }
        let ctx = opened(ctx, "avformat_open_input")?;
        let input = Input { ctx };
        // SAFETY: ctx was opened successfully above.
        let code =
            unsafe { sys::avformat_find_stream_info(input.ctx.as_ptr(), std::ptr::null_mut()) };
        if code < 0 {
            return Err(MediaError::Open {
                path: path.to_path_buf(),
                message: super::ffmpeg_error(code, "avformat_find_stream_info").to_string(),
            });
        }
        Ok(input)
    }

    pub(crate) fn format_name(&self) -> String {
        // SAFETY: after a successful open, iformat points at a static AVInputFormat whose name is
        // a NUL-terminated string.
        unsafe { CStr::from_ptr((*self.ctx.as_ref().iformat).name) }
            .to_string_lossy()
            .into_owned()
    }

    /// Container duration in microseconds (`AV_TIME_BASE`), if the container knows it.
    pub(crate) fn duration_micros(&self) -> Option<i64> {
        // SAFETY: self.ctx is valid.
        let d = unsafe { self.ctx.as_ref().duration };
        (d != sys::AV_NOPTS_VALUE && d >= 0).then_some(d)
    }

    pub(crate) fn stream_count(&self) -> usize {
        // SAFETY: self.ctx is valid.
        unsafe { self.ctx.as_ref().nb_streams as usize }
    }

    fn stream_ptr(&self, index: usize) -> Option<*mut sys::AVStream> {
        if index >= self.stream_count() {
            return None;
        }
        // SAFETY: index < nb_streams, and `streams` holds nb_streams valid pointers.
        Some(unsafe { *self.ctx.as_ref().streams.add(index) })
    }

    pub(crate) fn codec_parameters(&self, index: usize) -> Option<*mut sys::AVCodecParameters> {
        // SAFETY: stream_ptr yields a valid stream whose codecpar is always allocated.
        self.stream_ptr(index).map(|s| unsafe { (*s).codecpar })
    }

    /// Whether the stream keeps its transparency beside the pictures, as WebM does.
    pub(crate) fn alpha_beside(&self, index: usize) -> bool {
        // SAFETY: stream_ptr yields a valid stream; the key is NUL-terminated, and a found entry
        // has a NUL-terminated value that lives as long as the stream.
        self.stream_ptr(index).is_some_and(|stream| unsafe {
            let key = c"alpha_mode".as_ptr();
            let entry = sys::av_dict_get((*stream).metadata, key, std::ptr::null(), 0);
            !entry.is_null() && CStr::from_ptr((*entry).value) == c"1"
        })
    }

    pub(crate) fn describe(&self, index: usize) -> Option<StreamDesc> {
        let stream = self.stream_ptr(index)?;
        // SAFETY: stream is a valid stream owned by self.ctx; codecpar is always allocated, and
        // every field read below is a plain value or a NUL-terminated static string.
        unsafe {
            let par = (*stream).codecpar;
            let kind = match (*par).codec_type {
                sys::AVMEDIA_TYPE_VIDEO => StreamKind::Video,
                sys::AVMEDIA_TYPE_AUDIO => StreamKind::Audio,
                sys::AVMEDIA_TYPE_SUBTITLE => StreamKind::Subtitle,
                sys::AVMEDIA_TYPE_ATTACHMENT => StreamKind::Attachment,
                _ => StreamKind::Data,
            };
            let name = sys::avcodec_get_name((*par).codec_id);
            let codec_name = if name.is_null() {
                String::new()
            } else {
                CStr::from_ptr(name).to_string_lossy().into_owned()
            };
            let optional = |v: i64| (v != sys::AV_NOPTS_VALUE).then_some(v);
            let (mut pixel_format_name, mut has_alpha, mut bit_depth) = (String::new(), false, 0u8);
            let format = (*par).format;
            if kind == StreamKind::Video {
                let desc = sys::av_pix_fmt_desc_get(format);
                if !desc.is_null() {
                    pixel_format_name = CStr::from_ptr((*desc).name).to_string_lossy().into_owned();
                    has_alpha = (*desc).flags & u64::from(sys::AV_PIX_FMT_FLAG_ALPHA) != 0;
                    bit_depth = u8::try_from((*desc).comp[0].depth).unwrap_or(8);
                }
            }
            let side = sys::av_packet_side_data_get(
                (*par).coded_side_data,
                (*par).nb_coded_side_data,
                sys::AV_PKT_DATA_DISPLAYMATRIX,
            );
            let rotation_degrees =
                if !side.is_null() && (*side).size >= 36 && !(*side).data.is_null() {
                    sys::av_display_rotation_get((*side).data.cast::<i32>().cast_const())
                } else {
                    0.0
                };
            let side_data = |kind| {
                let side = sys::av_packet_side_data_get(
                    (*par).coded_side_data,
                    (*par).nb_coded_side_data,
                    kind,
                );
                (!side.is_null() && !(*side).data.is_null())
                    .then(|| std::slice::from_raw_parts((*side).data, (*side).size))
            };
            let dolby_vision = side_data(sys::AV_PKT_DATA_DOVI_CONF)
                .filter(|record| record.len() >= 5)
                .map(|record| ((record[2] >> 1) & 0x7F, (record[4] >> 4) & 0x0F));
            let colour = StreamColour {
                primaries: (*par).color_primaries as i32,
                transfer: (*par).color_trc as i32,
                matrix: (*par).color_space as i32,
                range: (*par).color_range as i32,
                dolby_vision,
                max_cll_nits: side_data(sys::AV_PKT_DATA_CONTENT_LIGHT_LEVEL)
                    .and_then(|bytes| ne_u32(bytes, 0)),
                mastering_max_nits: side_data(sys::AV_PKT_DATA_MASTERING_DISPLAY_METADATA)
                    .and_then(mastering_max_nits),
            };
            let tb = (*stream).time_base;
            let avg = (*stream).avg_frame_rate;
            let real = (*stream).r_frame_rate;
            Some(StreamDesc {
                index,
                kind,
                codec_name,
                time_base: (tb.num, tb.den),
                start_time: optional((*stream).start_time),
                duration: optional((*stream).duration),
                avg_frame_rate: (avg.num, avg.den),
                r_frame_rate: (real.num, real.den),
                width: (*par).width,
                height: (*par).height,
                pixel_format_name,
                has_alpha: has_alpha || self.alpha_beside(index),
                bit_depth,
                sample_rate: (*par).sample_rate,
                channels: (*par).ch_layout.nb_channels,
                attached_picture: (*stream).disposition & sys::AV_DISPOSITION_ATTACHED_PIC as c_int
                    != 0,
                rotation_degrees,
                colour,
            })
        }
    }

    /// The picture that a HEIF file names as its main one. Its other pictures (a thumbnail, the
    /// gain map that makes a photo HDR) are left out.
    pub(crate) fn still(&self) -> Option<Still> {
        // SAFETY: self.ctx is valid; `stream_groups` holds nb_stream_groups valid pointers, each to
        // a group with nb_streams streams of self.ctx.
        let groups = unsafe {
            let (groups, count) = (
                self.ctx.as_ref().stream_groups,
                self.ctx.as_ref().nb_stream_groups,
            );
            (0..count as usize).map(move |index| *groups.add(index))
        };
        let main = groups.into_iter().find(|group| {
            // SAFETY: as above; the union is a tile grid when the type says so.
            unsafe {
                (**group).type_ == sys::AV_STREAM_GROUP_PARAMS_TILE_GRID
                    && (**group).disposition & sys::AV_DISPOSITION_DEFAULT as c_int != 0
                    && !(**group).params.tile_grid.is_null()
            }
        });
        match main {
            Some(group) => self.tile_grid(group),
            None => {
                let main = (0..self.stream_count()).find(|index| {
                    self.stream_ptr(*index).is_some_and(|stream| {
                        // SAFETY: a valid stream; the field is a plain value.
                        let disposition = unsafe { (*stream).disposition };
                        disposition & sys::AV_DISPOSITION_DEFAULT as c_int != 0
                    })
                })?;
                self.single(main)
            }
        }
    }

    fn single(&self, index: usize) -> Option<Still> {
        let par = self.codec_parameters(index)?;
        // SAFETY: par belongs to a stream of self.ctx; its side data array holds
        // nb_coded_side_data entries.
        let (size, primaries, side) = unsafe {
            (
                ((*par).width, (*par).height),
                (*par).color_primaries as i32,
                ((*par).coded_side_data, (*par).nb_coded_side_data),
            )
        };
        let canvas = (u32::try_from(size.0).ok()?, u32::try_from(size.1).ok()?);
        // SAFETY: the array described above, alive as long as self.
        let (matrix, icc) = unsafe { (display_matrix(side.0, side.1), icc(side.0, side.1)) };
        Some(Still {
            canvas,
            shown: (0, 0, canvas.0, canvas.1),
            tiles: vec![(index, (0, 0))],
            matrix,
            icc,
            primaries,
        })
    }

    fn tile_grid(&self, group: *mut sys::AVStreamGroup) -> Option<Still> {
        // SAFETY: group is a tile grid of self.ctx (checked by the caller). `offsets` holds nb_tiles
        // entries, whose `idx` is an index into the group's streams, checked below.
        unsafe {
            let grid = (*group).params.tile_grid;
            let count = (*grid).nb_tiles;
            if count == 0 || count > MAX_TILES || (*grid).offsets.is_null() {
                return None;
            }
            let mut tiles = Vec::with_capacity(count as usize);
            for at in 0..count as usize {
                let tile = (*grid).offsets.add(at);
                if (*tile).idx >= (*group).nb_streams {
                    return None;
                }
                let stream = *(*group).streams.add((*tile).idx as usize);
                let index = usize::try_from((*stream).index).ok()?;
                tiles.push((index, ((*tile).horizontal, (*tile).vertical)));
            }
            let side = ((*grid).coded_side_data, (*grid).nb_coded_side_data);
            let first = self.single(tiles.first()?.0)?;
            let size = |value| u32::try_from(value).ok();
            Some(Still {
                canvas: (size((*grid).coded_width)?, size((*grid).coded_height)?),
                shown: (
                    size((*grid).horizontal_offset)?,
                    size((*grid).vertical_offset)?,
                    size((*grid).width)?,
                    size((*grid).height)?,
                ),
                tiles,
                matrix: display_matrix(side.0, side.1).or(first.matrix),
                icc: icc(side.0, side.1).or(first.icc),
                primaries: first.primaries,
            })
        }
    }

    pub(crate) fn seek(&mut self, stream: usize, pts: i64) -> Result<()> {
        // SAFETY: self.ctx is open and `stream` indexes one of its streams (callers pass an
        // index obtained from `describe`).
        let code = unsafe {
            sys::av_seek_frame(
                self.ctx.as_ptr(),
                stream as c_int,
                pts,
                sys::AVSEEK_FLAG_BACKWARD as c_int,
            )
        };
        check(code, "av_seek_frame").map(|_| ())
    }

    /// Reads the next packet; `false` at the end of the file.
    pub(crate) fn read(&mut self, packet: &mut Packet) -> Result<bool> {
        // SAFETY: both pointers are valid; av_read_frame fills the packet it is given.
        let code = unsafe { sys::av_read_frame(self.ctx.as_ptr(), packet.as_mut_ptr()) };
        if code == sys::AVERROR_EOF {
            return Ok(false);
        }
        check(code, "av_read_frame").map(|_| true)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: ctx came from avformat_open_input; avformat_close_input frees it and nulls it.
        let mut ctx = self.ctx.as_ptr();
        unsafe { sys::avformat_close_input(&mut ctx) };
    }
}

/// A muxer writing one file.
pub(crate) struct Output {
    ctx: NonNull<sys::AVFormatContext>,
    file_open: bool,
    header_written: bool,
}

// SAFETY: owned exclusively, no thread affinity (see `Input`).
unsafe impl Send for Output {}

/// Copies `size` bytes at `from` into side data of the stream.
///
/// # Safety
/// `par` must be valid codec parameters and `from` must have `size` readable bytes.
unsafe fn set_side_data(
    par: *mut sys::AVCodecParameters,
    kind: sys::AVPacketSideDataType,
    from: *const u8,
    size: usize,
) -> Result<()> {
    // SAFETY: the caller's; the new buffer has `size` bytes and is owned by the parameters.
    unsafe {
        let side = sys::av_packet_side_data_new(
            &mut (*par).coded_side_data,
            &mut (*par).nb_coded_side_data,
            kind,
            size,
            0,
        );
        if side.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "av_packet_side_data_new"));
        }
        std::ptr::copy_nonoverlapping(from, (*side).data, size);
    }
    Ok(())
}

impl Output {
    pub(crate) fn create(format_name: &str, path: &Path) -> Result<Output> {
        super::init();
        let (name, url) = (cstring(format_name)?, file_url(path)?);
        let mut ctx: *mut sys::AVFormatContext = std::ptr::null_mut();
        // SAFETY: ctx is null so it is allocated; strings are NUL-terminated and copied.
        let code = unsafe {
            sys::avformat_alloc_output_context2(
                &mut ctx,
                std::ptr::null(),
                name.as_ptr(),
                url.as_ptr(),
            )
        };
        check(code, "avformat_alloc_output_context2")?;
        let ctx = opened(ctx, "avformat_alloc_output_context2")?;
        let mut output = Output {
            ctx,
            file_open: false,
            header_written: false,
        };
        // SAFETY: ctx is a valid output context; oformat is set by the call above.
        let needs_file = unsafe { (*ctx.as_ref().oformat).flags & sys::AVFMT_NOFILE as c_int == 0 };
        if needs_file {
            // SAFETY: &mut (*ctx.as_ptr()).pb is the context's I/O slot; url is NUL-terminated.
            let code = unsafe {
                sys::avio_open2(
                    &mut (*ctx.as_ptr()).pb,
                    url.as_ptr(),
                    sys::AVIO_FLAG_WRITE as c_int,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                )
            };
            if code < 0 {
                return Err(MediaError::Open {
                    path: path.to_path_buf(),
                    message: ffmpeg_error(code, "avio_open2").to_string(),
                });
            }
            output.file_open = true;
        }
        Ok(output)
    }

    pub(crate) fn wants_global_header(&self) -> bool {
        // SAFETY: ctx and its oformat are valid for the lifetime of self.
        unsafe { (*self.ctx.as_ref().oformat).flags & sys::AVFMT_GLOBALHEADER as c_int != 0 }
    }

    /// Adds a stream configured from an opened encoder; returns its index.
    pub(crate) fn add_stream(&mut self, encoder: &EncoderContext) -> Result<usize> {
        // SAFETY: ctx is valid; a null codec is allowed by avformat_new_stream.
        let stream = unsafe { sys::avformat_new_stream(self.ctx.as_ptr(), std::ptr::null()) };
        if stream.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "avformat_new_stream"));
        }
        // SAFETY: stream was just created (codecpar allocated); the encoder context is opened.
        let code =
            unsafe { sys::avcodec_parameters_from_context((*stream).codecpar, encoder.as_ptr()) };
        check(code, "avcodec_parameters_from_context")?;
        let (num, den) = encoder.time_base();
        // SAFETY: stream is valid and exclusively reachable through self.
        unsafe { (*stream).time_base = sys::AVRational { num, den } };
        // SAFETY: stream is valid.
        Ok(unsafe { (*stream).index } as usize)
    }

    /// Adds a cover-picture stream carrying a PNG, flagged as an attached picture.
    pub(crate) fn add_cover_stream(&mut self, width: u32, height: u32) -> Result<usize> {
        // SAFETY: ctx is valid.
        let stream = unsafe { sys::avformat_new_stream(self.ctx.as_ptr(), std::ptr::null()) };
        if stream.is_null() {
            return Err(ffmpeg_error(sys::AVERROR(12), "avformat_new_stream"));
        }
        // SAFETY: stream is valid with allocated codecpar; only plain fields are written.
        unsafe {
            let par = (*stream).codecpar;
            (*par).codec_type = sys::AVMEDIA_TYPE_VIDEO;
            (*par).codec_id = sys::AV_CODEC_ID_PNG;
            (*par).width = width as c_int;
            (*par).height = height as c_int;
            (*par).format = sys::AV_PIX_FMT_RGBA;
            (*stream).disposition |= sys::AV_DISPOSITION_ATTACHED_PIC as c_int;
            (*stream).time_base = sys::AVRational {
                num: 1,
                den: 90_000,
            };
            Ok((*stream).index as usize)
        }
    }

    /// Records a display rotation (counter-clockwise degrees) on a video stream so players
    /// rotate it on playback.
    pub(crate) fn set_display_rotation(&mut self, stream: usize, ccw_degrees: f64) -> Result<()> {
        // SAFETY: ctx is valid; nb_streams bounds the streams array.
        if stream >= unsafe { self.ctx.as_ref().nb_streams } as usize {
            return Err(MediaError::InvalidArgument(format!("no stream {stream}")));
        }
        // SAFETY: stream < nb_streams, so the entry is a valid stream pointer.
        let st = unsafe { *self.ctx.as_ref().streams.add(stream) };
        // SAFETY: st is a valid stream with allocated codecpar; av_packet_side_data_new returns
        // null or a 36-byte (3x3 i32 matrix) buffer owned by the parameters, which
        // av_display_rotation_set fills completely.
        unsafe {
            let par = (*st).codecpar;
            let side = sys::av_packet_side_data_new(
                &mut (*par).coded_side_data,
                &mut (*par).nb_coded_side_data,
                sys::AV_PKT_DATA_DISPLAYMATRIX,
                36,
                0,
            );
            if side.is_null() {
                return Err(ffmpeg_error(sys::AVERROR(12), "av_packet_side_data_new"));
            }
            sys::av_display_rotation_set((*side).data.cast::<i32>(), -ccw_degrees);
        }
        Ok(())
    }

    /// Sets the brightness data of HDR10 for muxers that write it at the end: the brightest pixel
    /// and the highest average of a picture (CTA-861.3), and the screen the picture is meant for
    /// (SMPTE ST 2086): BT.2020 with at least 1,000 nits.
    pub(crate) fn set_brightness(&mut self, stream: usize, peak: u32, average: u32) -> Result<()> {
        // SAFETY: ctx is valid; nb_streams bounds the streams array.
        if stream >= unsafe { self.ctx.as_ref().nb_streams } as usize {
            return Err(MediaError::InvalidArgument(format!("no stream {stream}")));
        }
        let rational = |num: i32, den: i32| sys::AVRational { num, den };
        // SAFETY: stream < nb_streams, so the entry is a valid stream with allocated codecpar. The
        // alloc functions return null or a zeroed struct of the size they report. It is copied into
        // a buffer of that size, owned by the parameters, and freed.
        unsafe {
            let par = (**self.ctx.as_ref().streams.add(stream)).codecpar;
            let mut size = 0usize;
            let level = sys::av_content_light_metadata_alloc(&mut size);
            if level.is_null() {
                return Err(ffmpeg_error(
                    sys::AVERROR(12),
                    "av_content_light_metadata_alloc",
                ));
            }
            (*level).MaxCLL = peak as _;
            (*level).MaxFALL = average as _;
            let kind = sys::AV_PKT_DATA_CONTENT_LIGHT_LEVEL;
            let set = set_side_data(par, kind, level.cast(), size);
            sys::av_free(level.cast());
            set?;

            let screen = sys::av_mastering_display_metadata_alloc_size(&mut size);
            if screen.is_null() {
                return Err(ffmpeg_error(
                    sys::AVERROR(12),
                    "av_mastering_display_metadata",
                ));
            }
            let (red, green, blue) = ((708, 292), (170, 797), (131, 46));
            (*screen).display_primaries =
                [red, green, blue].map(|(x, y)| [rational(x, 1000), rational(y, 1000)]);
            (*screen).white_point = [rational(3127, 10_000), rational(3290, 10_000)];
            (*screen).min_luminance = rational(1, 10_000);
            (*screen).max_luminance = rational(peak.clamp(1_000, 10_000) as i32, 1);
            (*screen).has_primaries = 1;
            (*screen).has_luminance = 1;
            let kind = sys::AV_PKT_DATA_MASTERING_DISPLAY_METADATA;
            let set = set_side_data(par, kind, screen.cast(), size);
            sys::av_free(screen.cast());
            set
        }
    }

    /// Overrides the stream's codec tag (e.g. `hvc1` so Apple players accept HEVC in MP4).
    pub(crate) fn set_codec_tag(&mut self, stream: usize, tag: [u8; 4]) -> Result<()> {
        // SAFETY: ctx is valid; nb_streams bounds the streams array.
        if stream >= unsafe { self.ctx.as_ref().nb_streams } as usize {
            return Err(MediaError::InvalidArgument(format!("no stream {stream}")));
        }
        // SAFETY: stream < nb_streams, so the entry is a valid stream with allocated codecpar.
        unsafe {
            let st = *self.ctx.as_ref().streams.add(stream);
            (*(*st).codecpar).codec_tag = u32::from_le_bytes(tag);
        }
        Ok(())
    }

    pub(crate) fn set_metadata(&mut self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (cstring(key)?, cstring(value)?);
        // SAFETY: ctx is valid; av_dict_set copies the strings into the context's dictionary.
        let code = unsafe {
            sys::av_dict_set(
                &mut (*self.ctx.as_ptr()).metadata,
                key.as_ptr(),
                value.as_ptr(),
                0,
            )
        };
        check(code, "av_dict_set").map(|_| ())
    }

    pub(crate) fn write_header(&mut self, mut options: Dict) -> Result<()> {
        // SAFETY: ctx is valid with all streams added; options is a valid dictionary.
        let code = unsafe { sys::avformat_write_header(self.ctx.as_ptr(), options.as_mut_ptr()) };
        check(code, "avformat_write_header")?;
        self.header_written = true;
        Ok(())
    }

    /// Rescales `packet` from the encoder's time base to the stream's and writes it.
    pub(crate) fn write(
        &mut self,
        packet: &mut Packet,
        stream: usize,
        encoder_tb: (i32, i32),
    ) -> Result<()> {
        // SAFETY: ctx is valid and `stream` was returned by add_stream, so it indexes a stream;
        // the packet is valid and owns its data; av_interleaved_write_frame takes over the
        // packet's reference and resets it.
        let code = unsafe {
            let st = *self.ctx.as_ref().streams.add(stream);
            sys::av_packet_rescale_ts(
                packet.as_mut_ptr(),
                sys::AVRational {
                    num: encoder_tb.0,
                    den: encoder_tb.1,
                },
                (*st).time_base,
            );
            packet.set_stream_index(stream);
            sys::av_interleaved_write_frame(self.ctx.as_ptr(), packet.as_mut_ptr())
        };
        check(code, "av_interleaved_write_frame").map(|_| ())
    }

    /// Writes a packet whose timestamps are already in the stream's time base (cover pictures).
    pub(crate) fn write_raw(&mut self, packet: &mut Packet) -> Result<()> {
        // SAFETY: ctx and packet are valid; see `write`.
        let code =
            unsafe { sys::av_interleaved_write_frame(self.ctx.as_ptr(), packet.as_mut_ptr()) };
        check(code, "av_interleaved_write_frame").map(|_| ())
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        if self.header_written {
            // SAFETY: the header was written, so the trailer may be.
            check(
                unsafe { sys::av_write_trailer(self.ctx.as_ptr()) },
                "av_write_trailer",
            )?;
            self.header_written = false;
        }
        self.close_file()
    }

    fn close_file(&mut self) -> Result<()> {
        if self.file_open {
            self.file_open = false;
            // SAFETY: pb was opened by avio_open2; avio_closep closes and nulls it.
            check(
                unsafe { sys::avio_closep(&mut (*self.ctx.as_ptr()).pb) },
                "avio_closep",
            )?;
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = self.close_file();
        // SAFETY: ctx came from avformat_alloc_output_context2 and is freed exactly once; the
        // file (if any) was closed above.
        unsafe { sys::avformat_free_context(self.ctx.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_empty_files_fail_to_open() {
        let dir = std::env::temp_dir();
        let missing = dir.join("reframe-media-definitely-missing.mp4");
        assert!(matches!(
            Input::open(&missing),
            Err(MediaError::Open { .. })
        ));
        assert!(matches!(
            Input::open(Path::new("")),
            Err(MediaError::Open { .. })
        ));
    }

    #[test]
    fn packets_copy_bytes() {
        let p = Packet::from_bytes(&[1, 2, 3], 4).unwrap();
        assert_eq!(p.stream_index(), 4);
        let mut q = Packet::new().unwrap();
        q.set_stream_index(2);
        assert_eq!(q.stream_index(), 2);
        q.unref();
        assert!(!p.as_ptr().is_null());
    }
}
