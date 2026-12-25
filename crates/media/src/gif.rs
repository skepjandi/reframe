//! Animated GIF export: per-frame median-cut palettes with optional Floyd–Steinberg dithering.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use gif::{DisposalMethod, Encoder as RawGifEncoder, Frame as GifFrame, Repeat};
use reframe_core::time::FrameRate;
use reframe_frame::Frame;

use crate::cancel::CancelToken;
use crate::encode::ExportSummary;
use crate::error::{MediaError, Result};

/// Ticks in one GIF delay unit (10 ms).
const TICKS_PER_CENTISECOND: i128 = 7_056_000;
/// Pixels with less alpha than this become the transparent index.
const ALPHA_CUTOFF: u8 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GifRepeat {
    Forever,
    /// Play once, then repeat this many more times.
    Times(u16),
    /// Play once and stop.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GifSettings {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    /// Floyd–Steinberg error diffusion: smoother gradients at the cost of noise on flat areas.
    pub dither: bool,
    pub repeat: GifRepeat,
}

impl GifSettings {
    pub fn new(width: u32, height: u32, frame_rate: FrameRate) -> GifSettings {
        GifSettings {
            width,
            height,
            frame_rate,
            dither: true,
            repeat: GifRepeat::Forever,
        }
    }
}

/// An image reduced to at most 256 colours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Quantized {
    pub palette: Vec<[u8; 3]>,
    pub indices: Vec<u8>,
    pub transparent: Option<u8>,
}

fn pack(rgb: [u8; 3]) -> u32 {
    (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2])
}

fn unpack(color: u32) -> [u8; 3] {
    [(color >> 16) as u8, (color >> 8) as u8, color as u8]
}

fn distance(a: [i32; 3], b: [u8; 3]) -> i32 {
    let (dr, dg, db) = (
        a[0] - i32::from(b[0]),
        a[1] - i32::from(b[1]),
        a[2] - i32::from(b[2]),
    );
    // Weighted like the eye: green matters most.
    2 * dr * dr + 4 * dg * dg + 3 * db * db
}

fn nearest(palette: &[[u8; 3]], color: [i32; 3]) -> u8 {
    let mut best = 0usize;
    let mut best_distance = i32::MAX;
    for (i, entry) in palette.iter().enumerate() {
        let d = distance(color, *entry);
        if d < best_distance {
            best = i;
            best_distance = d;
        }
    }
    best as u8
}

/// Reduces `frame` to a palette. Images with few enough colours are kept exactly.
pub(crate) fn quantize(frame: &Frame, dither: bool) -> Quantized {
    let pixels = frame.data();
    let has_transparency = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[3] < ALPHA_CUTOFF);
    let max_colors = if has_transparency { 255 } else { 256 };
    let mut histogram: HashMap<u32, u32> = HashMap::new();
    for p in pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] >= ALPHA_CUTOFF)
    {
        *histogram.entry(pack([p[0], p[1], p[2]])).or_insert(0) += 1;
    }
    let mut colors: Vec<(u32, u32)> = histogram.into_iter().collect();
    colors.sort_unstable();
    let exact = colors.len() <= max_colors;
    let mut palette: Vec<[u8; 3]> = if exact {
        colors.iter().map(|&(c, _)| unpack(c)).collect()
    } else {
        median_cut(colors, max_colors)
    };
    let transparent = has_transparency.then(|| {
        palette.push([0, 0, 0]);
        (palette.len() - 1) as u8
    });
    let opaque_entries = palette.len() - usize::from(has_transparency);
    let indices = if exact {
        let lookup: HashMap<u32, u8> = palette[..opaque_entries]
            .iter()
            .enumerate()
            .map(|(i, c)| (pack(*c), i as u8))
            .collect();
        map_pixels(frame, transparent, |rgb, _| {
            lookup.get(&pack(rgb)).copied().unwrap_or(0)
        })
    } else if dither {
        dithered(frame, &palette[..opaque_entries], transparent)
    } else {
        let mut memo: HashMap<u32, u8> = HashMap::new();
        map_pixels(frame, transparent, |rgb, _| {
            *memo
                .entry(pack(rgb))
                .or_insert_with(|| nearest(&palette[..opaque_entries], rgb.map(i32::from)))
        })
    };
    Quantized {
        palette,
        indices,
        transparent,
    }
}

fn map_pixels(
    frame: &Frame,
    transparent: Option<u8>,
    mut pick: impl FnMut([u8; 3], usize) -> u8,
) -> Vec<u8> {
    frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .map(|(i, p)| match transparent {
            Some(index) if p[3] < ALPHA_CUTOFF => index,
            _ => pick([p[0], p[1], p[2]], i),
        })
        .collect()
}

/// Median cut: repeatedly splits the box with the widest colour range at its weighted median.
fn median_cut(colors: Vec<(u32, u32)>, target: usize) -> Vec<[u8; 3]> {
    let mut boxes: Vec<Vec<(u32, u32)>> = vec![colors];
    while boxes.len() < target {
        let Some((index, axis)) = widest_box(&boxes) else {
            break;
        };
        let mut chosen = boxes.swap_remove(index);
        chosen.sort_unstable_by_key(|&(c, _)| (unpack(c)[axis], c));
        let total: u64 = chosen.iter().map(|&(_, n)| u64::from(n)).sum();
        let mut seen = 0u64;
        let mut cut = chosen.len() - 1;
        for (i, &(_, n)) in chosen.iter().enumerate() {
            seen += u64::from(n);
            if seen * 2 >= total {
                cut = i.min(chosen.len() - 2) + 1;
                break;
            }
        }
        let upper = chosen.split_off(cut);
        boxes.push(chosen);
        boxes.push(upper);
    }
    boxes.iter().map(|b| average(b)).collect()
}

/// The splittable box with the largest channel range and the channel it spans.
fn widest_box(boxes: &[Vec<(u32, u32)>]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, i32)> = None;
    for (i, colors) in boxes.iter().enumerate().filter(|(_, b)| b.len() > 1) {
        for axis in 0..3 {
            let (mut lo, mut hi) = (255i32, 0i32);
            for &(c, _) in colors {
                let v = i32::from(unpack(c)[axis]);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let weight = [2, 4, 3][axis];
            let range = (hi - lo) * weight;
            if best.is_none_or(|(_, _, r)| range > r) {
                best = Some((i, axis, range));
            }
        }
    }
    best.map(|(i, axis, _)| (i, axis))
}

fn average(colors: &[(u32, u32)]) -> [u8; 3] {
    let total: u64 = colors.iter().map(|&(_, n)| u64::from(n)).sum();
    let mut sum = [0u64; 3];
    for &(c, n) in colors {
        let rgb = unpack(c);
        for k in 0..3 {
            sum[k] += u64::from(rgb[k]) * u64::from(n);
        }
    }
    let total = total.max(1);
    [0, 1, 2].map(|k| ((sum[k] + total / 2) / total) as u8)
}

/// Floyd–Steinberg dithering (serpentine scan) against `palette`.
fn dithered(frame: &Frame, palette: &[[u8; 3]], transparent: Option<u8>) -> Vec<u8> {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let pixels = frame.data();
    // 5 bits per channel: nearest palette entry of each cell centre.
    let mut grid = vec![u8::MAX; 32 * 32 * 32];
    let mut out = vec![0u8; width * height];
    let mut current = vec![[0f32; 3]; width + 2];
    let mut next = vec![[0f32; 3]; width + 2];
    for y in 0..height {
        let forward = y % 2 == 0;
        for step in 0..width {
            let x = if forward { step } else { width - 1 - step };
            let p = &pixels[(y * width + x) * 4..(y * width + x) * 4 + 4];
            if let (Some(index), true) = (transparent, p[3] < ALPHA_CUTOFF) {
                out[y * width + x] = index;
                continue;
            }
            let carried = current[x + 1];
            let wanted = [0, 1, 2].map(|k| (f32::from(p[k]) + carried[k]).clamp(0.0, 255.0));
            let cell = ((wanted[0] as usize) >> 3) << 10
                | ((wanted[1] as usize) >> 3) << 5
                | ((wanted[2] as usize) >> 3);
            if grid[cell] == u8::MAX {
                let centre = [
                    (cell >> 10) as i32 * 8 + 4,
                    ((cell >> 5) & 31) as i32 * 8 + 4,
                    (cell & 31) as i32 * 8 + 4,
                ];
                grid[cell] = nearest(palette, centre);
            }
            let index = grid[cell];
            let chosen = palette[usize::from(index)];
            out[y * width + x] = index;
            let error = [0, 1, 2].map(|k| wanted[k] - f32::from(chosen[k]));
            let (ahead, behind) = if forward { (x + 2, x) } else { (x, x + 2) };
            for k in 0..3 {
                current[ahead][k] += error[k] * 7.0 / 16.0;
                next[behind][k] += error[k] * 3.0 / 16.0;
                next[x + 1][k] += error[k] * 5.0 / 16.0;
                next[ahead][k] += error[k] / 16.0;
            }
        }
        std::mem::swap(&mut current, &mut next);
        next.iter_mut().for_each(|e| *e = [0.0; 3]);
    }
    out
}

struct Pending {
    quantized: Quantized,
    index: i64,
}

/// Writes an animated GIF to `<file>.part` and renames it on `finish`.
pub struct GifEncoder {
    writer: Option<RawGifEncoder<BufWriter<File>>>,
    settings: GifSettings,
    path: PathBuf,
    part: PathBuf,
    pending: Option<Pending>,
    last_index: Option<i64>,
    frames: u64,
    cancel: CancelToken,
}

impl GifEncoder {
    pub fn create(path: impl AsRef<Path>, settings: GifSettings) -> Result<GifEncoder> {
        if settings.width == 0
            || settings.height == 0
            || settings.width > u32::from(u16::MAX)
            || settings.height > u32::from(u16::MAX)
        {
            return Err(MediaError::InvalidSettings(format!(
                "GIF size {}x{} is outside 1..=65535",
                settings.width, settings.height
            )));
        }
        let path = path.as_ref().to_path_buf();
        let mut name = path.as_os_str().to_owned();
        name.push(".part");
        let part = PathBuf::from(name);
        let file = File::create(&part).map_err(|e| MediaError::io(&part, e))?;
        let mut writer = RawGifEncoder::new(
            BufWriter::new(file),
            settings.width as u16,
            settings.height as u16,
            &[],
        )
        .map_err(|e| gif_error(&part, e))?;
        let repeat = match settings.repeat {
            GifRepeat::Forever => Some(Repeat::Infinite),
            GifRepeat::Times(n) => Some(Repeat::Finite(n)),
            GifRepeat::Never => None,
        };
        if let Some(repeat) = repeat {
            writer.set_repeat(repeat).map_err(|e| gif_error(&part, e))?;
        }
        Ok(GifEncoder {
            writer: Some(writer),
            settings,
            path,
            part,
            pending: None,
            last_index: None,
            frames: 0,
            cancel: CancelToken::new(),
        })
    }

    pub fn with_cancel(mut self, token: CancelToken) -> GifEncoder {
        self.cancel = token;
        self
    }

    /// Adds the picture shown at frame `index` of the GIF's frame rate; indices must increase.
    /// A picture stays up until the next one that looks different (gaps hold it longer).
    pub fn push_frame(&mut self, frame: &Frame, index: i64) -> Result<()> {
        self.cancel.check()?;
        if frame.width() != self.settings.width || frame.height() != self.settings.height {
            return Err(MediaError::InvalidArgument(format!(
                "frame is {}x{} but the GIF is {}x{}",
                frame.width(),
                frame.height(),
                self.settings.width,
                self.settings.height
            )));
        }
        if index < 0 {
            return Err(MediaError::InvalidArgument(format!(
                "frame index {index} is negative"
            )));
        }
        if let Some(last) = self.last_index
            && index <= last
        {
            return Err(MediaError::NonMonotonic { last, got: index });
        }
        let quantized = quantize(frame, self.settings.dither);
        self.last_index = Some(index);
        self.frames += 1;
        // A picture that does not change is written once and stays longer.
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.quantized == quantized)
        {
            return Ok(());
        }
        if let Some(pending) = self.pending.take() {
            let delay = self.delay_between(pending.index, index);
            self.write(pending.quantized, delay)?;
        }
        self.pending = Some(Pending { quantized, index });
        Ok(())
    }

    /// Hundredths of a second from frame `from` to frame `to`, rounded on the running clock so
    /// 30 fps (3.33 cs) averages out instead of drifting.
    fn delay_between(&self, from: i64, to: i64) -> u16 {
        let per = i128::from(self.settings.frame_rate.ticks_per_frame().0);
        let centiseconds = |index: i64| {
            (i128::from(index) * per + TICKS_PER_CENTISECOND / 2) / TICKS_PER_CENTISECOND
        };
        let delay = centiseconds(to) - centiseconds(from);
        u16::try_from(delay.max(1)).unwrap_or(u16::MAX)
    }

    fn write(&mut self, quantized: Quantized, delay: u16) -> Result<()> {
        let Some(writer) = self.writer.as_mut() else {
            return Err(MediaError::Finished);
        };
        let frame = GifFrame {
            width: self.settings.width as u16,
            height: self.settings.height as u16,
            delay,
            transparent: quantized.transparent,
            dispose: if quantized.transparent.is_some() {
                DisposalMethod::Background
            } else {
                DisposalMethod::Keep
            },
            palette: Some(quantized.palette.iter().flatten().copied().collect()),
            buffer: Cow::Owned(quantized.indices),
            ..GifFrame::default()
        };
        writer
            .write_frame(&frame)
            .map_err(|e| gif_error(&self.part, e))
    }

    /// Writes the last picture (held for one frame), closes the file and renames it into place.
    pub fn finish(mut self) -> Result<ExportSummary> {
        self.cancel.check()?;
        let (Some(last), Some(end)) = (self.pending.take(), self.last_index) else {
            return Err(MediaError::InvalidArgument(
                "no frames were pushed".to_owned(),
            ));
        };
        let delay = self.delay_between(last.index, end + 1);
        self.write(last.quantized, delay)?;
        // Dropping the encoder writes the trailer and flushes the buffer.
        drop(self.writer.take());
        std::fs::rename(&self.part, &self.path).map_err(|e| MediaError::io(&self.path, e))?;
        let size_bytes = std::fs::metadata(&self.path)
            .map_err(|e| MediaError::io(&self.path, e))?
            .len();
        Ok(ExportSummary {
            path: self.path.clone(),
            video_frames: self.frames,
            audio_samples: 0,
            size_bytes,
        })
    }
}

impl Drop for GifEncoder {
    fn drop(&mut self) {
        if self.writer.take().is_some() {
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

fn gif_error(path: &Path, error: gif::EncodingError) -> MediaError {
    match error {
        gif::EncodingError::Io(io) => MediaError::io(path, io),
        other => MediaError::Image(path.to_path_buf(), other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Frame {
        Frame::filled(width, height, rgba).unwrap()
    }

    #[test]
    fn few_colours_are_kept_exactly() {
        let mut frame = solid(4, 2, [10, 20, 30, 255]);
        frame.set_pixel(1, 0, [200, 100, 50, 255]);
        frame.set_pixel(3, 1, [0, 0, 0, 255]);
        let q = quantize(&frame, true);
        assert_eq!(q.palette.len(), 3);
        assert_eq!(q.transparent, None);
        for (i, p) in frame.data().as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(q.palette[usize::from(q.indices[i])], [p[0], p[1], p[2]]);
        }
    }

    #[test]
    fn transparency_gets_its_own_index() {
        let mut frame = solid(3, 1, [9, 9, 9, 255]);
        frame.set_pixel(1, 0, [200, 0, 0, 10]);
        frame.set_pixel(2, 0, [1, 2, 3, 127]);
        let q = quantize(&frame, false);
        let t = q.transparent.unwrap();
        assert_eq!(q.indices[1], t);
        assert_eq!(q.indices[2], t);
        assert_ne!(q.indices[0], t);
        assert_eq!(q.palette[usize::from(q.indices[0])], [9, 9, 9]);
    }

    fn gradient(width: u32, height: u32) -> Frame {
        let mut frame = Frame::new(width, height).unwrap();
        for y in 0..height {
            for x in 0..width {
                let v = (x * 255 / (width - 1)) as u8;
                frame.set_pixel(x, y, [v, v / 2, 255 - v, 255]);
            }
        }
        frame
    }

    fn mean_error(frame: &Frame, q: &Quantized) -> f64 {
        let mut total = 0.0;
        for (i, p) in frame.data().as_chunks::<4>().0.iter().enumerate() {
            let c = q.palette[usize::from(q.indices[i])];
            total += (0..3)
                .map(|k| (f64::from(p[k]) - f64::from(c[k])).abs())
                .sum::<f64>();
        }
        total / (frame.data().len() / 4) as f64 / 3.0
    }

    #[test]
    fn many_colours_reduce_to_256_and_stay_close() {
        let frame = gradient(512, 4);
        let q = quantize(&frame, false);
        assert!(q.palette.len() <= 256);
        assert!(mean_error(&frame, &q) < 2.5, "{}", mean_error(&frame, &q));
    }

    #[test]
    fn dithering_preserves_the_local_average_colour() {
        // A flat colour that is not in a tiny palette: dithering alternates neighbours so the
        // block average matches, while plain mapping is off by the palette's gap.
        let mut frame = Frame::new(64, 64).unwrap();
        for y in 0..64 {
            for x in 0..64 {
                // 300 distinct colours force the quantizer path; the left half is the target.
                let v = if x < 32 {
                    128
                } else {
                    ((x * 7 + y * 13) % 256) as u8
                };
                frame.set_pixel(x, y, [v, (y * 4) as u8, (x * 4) as u8, 255]);
            }
        }
        let plain = quantize(&frame, false);
        let dithered = quantize(&frame, true);
        assert_eq!(plain.indices.len(), dithered.indices.len());
        assert!(plain.palette.len() <= 256 && dithered.palette.len() <= 256);
        let block_error = |q: &Quantized| {
            let mut diff = 0.0f64;
            for by in 0..8 {
                for bx in 0..8 {
                    let (mut want, mut got) = ([0.0f64; 3], [0.0f64; 3]);
                    for y in 0..8 {
                        for x in 0..8 {
                            let (px, py) = (bx * 8 + x, by * 8 + y);
                            let p = frame.pixel(px, py).unwrap();
                            let c = q.palette[usize::from(q.indices[(py * 64 + px) as usize])];
                            for k in 0..3 {
                                want[k] += f64::from(p[k]);
                                got[k] += f64::from(c[k]);
                            }
                        }
                    }
                    diff += (0..3).map(|k| (want[k] - got[k]).abs() / 64.0).sum::<f64>();
                }
            }
            diff / 64.0
        };
        assert!(
            block_error(&dithered) <= block_error(&plain) + 0.5,
            "{} vs {}",
            block_error(&dithered),
            block_error(&plain)
        );
    }

    #[test]
    fn dithering_runs_on_transparent_frames_and_both_directions() {
        let mut frame = gradient(300, 5);
        frame.set_pixel(10, 1, [0, 0, 0, 0]);
        frame.set_pixel(11, 2, [0, 0, 0, 0]);
        let q = quantize(&frame, true);
        let t = q.transparent.unwrap();
        assert_eq!(q.indices[300 + 10], t);
        assert_eq!(q.indices[2 * 300 + 11], t);
        assert!(q.palette.len() <= 256);
    }

    #[test]
    fn delays_follow_the_running_clock() {
        let dir = tempfile::tempdir().unwrap();
        let settings = GifSettings::new(2, 2, FrameRate::FPS_30);
        let encoder = GifEncoder::create(dir.path().join("a.gif"), settings).unwrap();
        // 30 fps: frames land on 0, 3.33, 6.67, 10 cs, rounded to 0, 3, 7, 10.
        let delays: Vec<u16> = (0..6).map(|i| encoder.delay_between(i, i + 1)).collect();
        assert_eq!(delays, vec![3, 4, 3, 3, 4, 3]);
        assert_eq!(encoder.delay_between(0, 30), 100);
        assert_eq!(encoder.delay_between(5, 5), 1);
    }

    #[test]
    fn median_cut_with_one_colour_and_degenerate_boxes() {
        let colors = vec![(pack([1, 2, 3]), 5)];
        assert_eq!(median_cut(colors, 4), vec![[1, 2, 3]]);
        assert_eq!(widest_box(&[vec![(0, 1)]]), None);
    }
}
