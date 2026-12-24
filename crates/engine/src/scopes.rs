//! Scopes: the levels and colours of a picture as diagrams, for judging what a screen or an eye
//! that got used to the picture does not show. The brightness of HDR pictures is on the scale of PQ,
//! which has room for every level from black to 10,000 nits.

use rayon::prelude::*;
use reframe_frame::hdr::{LUMA_BT709, LUMA_BT2020, PQ_PEAK_NITS, dot, pq_from_light, pq_oetf};
use reframe_frame::{Frame, FrameError, Picture, Raster, Sample};

/// Width and height of every diagram.
pub const SCOPE_SIZE: u32 = 256;
const SIZE: usize = SCOPE_SIZE as usize;

/// About this many pixels are measured. More would not change a diagram of this size.
const MEASURED: usize = 150_000;

/// Skin of every tone lies near this direction of the vectorscope: degrees from the right,
/// counter-clockwise.
pub const SKIN_TONE_DEGREES: f32 = 123.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The levels in every column of the picture. Red, green and blue lie on top of each other,
    /// so grey is white.
    Waveform,
    /// Hue as direction and saturation as distance from the centre.
    Vectorscope,
    /// How much of the picture has each level, dark to bright.
    Histogram,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scopes {
    /// Levels are nits, not percent.
    pub hdr: bool,
    waveform: Frame,
    vectorscope: Frame,
    histogram: Frame,
}

impl Scopes {
    pub fn of(picture: &Picture) -> Result<Scopes, FrameError> {
        fn stored<S: Sample>([r, g, b, _]: [S; 4]) -> [f32; 3] {
            [r.unit(), g.unit(), b.unit()]
        }
        match picture {
            Picture::Normal(picture) => measure(picture, stored, false),
            Picture::Deep(picture) => measure(picture, stored, false),
            Picture::Hdr(picture) => measure(
                picture,
                |[r, g, b, _]| pq_from_light([r.to_linear(), g.to_linear(), b.to_linear()]),
                true,
            ),
        }
    }

    pub fn diagram(&self, scope: Scope) -> &Frame {
        match scope {
            Scope::Waveform => &self.waveform,
            Scope::Vectorscope => &self.vectorscope,
            Scope::Histogram => &self.histogram,
        }
    }
}

/// The lines to draw over waveform and histogram: a level in percent, or in nits for HDR, and how
/// far it is from black, 0 to 1.
pub fn levels(hdr: bool) -> Vec<(u32, f32)> {
    if hdr {
        // Far enough apart for their labels.
        let nits = [0, 1, 10, 203, 1_000, 10_000];
        let position = |nits: u32| match nits {
            0 => 0.0,
            nits => pq_oetf(nits as f32 / PQ_PEAK_NITS),
        };
        nits.map(|nits| (nits, position(nits))).to_vec()
    } else {
        [0, 25, 50, 75, 100]
            .map(|percent| (percent, percent as f32 / 100.0))
            .to_vec()
    }
}

/// Where the colours of a test picture lie in the vectorscope, from the top left corner, 0 to 1:
/// red, yellow, green, cyan, blue and magenta. Their level is 75%, in HDR the white of graphics.
pub fn targets(hdr: bool) -> [[f32; 2]; 6] {
    let on = if hdr {
        pq_from_light([1.0; 3])[0]
    } else {
        0.75
    };
    [
        [on, 0.0, 0.0],
        [on, on, 0.0],
        [0.0, on, 0.0],
        [0.0, on, on],
        [0.0, 0.0, on],
        [on, 0.0, on],
    ]
    .map(|rgb| colour_position(rgb, luma_weights(hdr)))
}

fn luma_weights(hdr: bool) -> &'static [f32; 3] {
    if hdr { &LUMA_BT2020 } else { &LUMA_BT709 }
}

fn colour_position(rgb: [f32; 3], weights: &[f32; 3]) -> [f32; 2] {
    let luma = dot(weights, &rgb);
    let cb = (rgb[2] - luma) / (2.0 * (1.0 - weights[2]));
    let cr = (rgb[0] - luma) / (2.0 * (1.0 - weights[0]));
    [0.5 + cb, 0.5 - cr]
}

fn bin(position: f32) -> usize {
    (position.clamp(0.0, 1.0) * (SIZE - 1) as f32).round() as usize
}

fn measure<S: Sample>(
    picture: &Raster<S>,
    signal: impl Fn([S; 4]) -> [f32; 3] + Sync,
    hdr: bool,
) -> Result<Scopes, FrameError> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let step = ((width * height) as f64 / MEASURED as f64).sqrt().ceil() as usize;
    let step = step.max(1);
    let rows: Vec<&[S]> = picture
        .data()
        .chunks_exact(picture.row_len())
        .step_by(step)
        .collect();
    let signals: Vec<Vec<[f32; 3]>> = rows
        .par_iter()
        .map(|row| {
            let pixels = row.as_chunks::<4>().0.iter().step_by(step);
            pixels.map(|px| signal(*px)).collect()
        })
        .collect();

    let weights = luma_weights(hdr);
    let mut waveform = vec![[0u32; 3]; SIZE * SIZE];
    let mut vectorscope = vec![0u32; SIZE * SIZE];
    let mut histogram = vec![[0u32; 3]; SIZE];
    let columns = signals.first().map_or(0, Vec::len);
    for row in &signals {
        for (x, rgb) in row.iter().enumerate() {
            let column = x * SIZE / columns;
            for (channel, level) in rgb.iter().enumerate() {
                let level = bin(*level);
                waveform[(SIZE - 1 - level) * SIZE + column][channel] += 1;
                histogram[level][channel] += 1;
            }
            let [x, y] = colour_position(*rgb, weights).map(bin);
            vectorscope[y * SIZE + x] += 1;
        }
    }

    // A level that a whole column has is bright, and one that few pixels have can still be seen.
    let measured = (signals.len() * columns).max(1) as f32;
    let per_column = measured / columns.clamp(1, SIZE) as f32;
    let glow = |count: u32, all: f32, gain: f32| (count as f32 / all * gain).sqrt().min(1.0);
    let waveform = waveform
        .iter()
        .flat_map(|counts| light(counts.map(|count| glow(count, per_column, 24.0))));
    let vectorscope = vectorscope
        .iter()
        .flat_map(|count| light([glow(*count, measured, 2_000.0); 3]));
    // The two ends collect everything that is cut off. They must not flatten the rest.
    let tallest = histogram[1..SIZE - 1].iter().flatten().max();
    let tallest = tallest.copied().unwrap_or(0).max(1) as f32;
    let bars = (0..SIZE * SIZE).flat_map(|at| {
        let from_below = (SIZE - at / SIZE) as f32 / SIZE as f32;
        light(histogram[at % SIZE].map(|count| {
            if count as f32 / tallest >= from_below {
                0.8
            } else {
                0.0
            }
        }))
    });
    let frame = |data: Vec<u8>| Frame::from_rgba(SCOPE_SIZE, SCOPE_SIZE, data);
    Ok(Scopes {
        hdr,
        waveform: frame(waveform.collect())?,
        vectorscope: frame(vectorscope.collect())?,
        histogram: frame(bars.collect())?,
    })
}

/// Added light as a pixel with straight alpha.
fn light(rgb: [f32; 3]) -> [u8; 4] {
    let alpha = rgb[0].max(rgb[1]).max(rgb[2]);
    if alpha <= 0.0 {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|v| u8::from_unit(v / alpha));
    [r, g, b, u8::from_unit(alpha)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_frame::{Bright, HdrFrame};
    use std::sync::Arc;

    fn normal(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Scopes {
        let mut frame = Frame::new(width, height).unwrap();
        let pixels = frame.data_mut().as_chunks_mut::<4>().0.iter_mut();
        for (i, px) in pixels.enumerate() {
            let [r, g, b] = pixel(i as u32 % width, i as u32 / width);
            *px = [r, g, b, 255];
        }
        Scopes::of(&Picture::Normal(Arc::new(frame))).unwrap()
    }

    /// The rows of a column that have any light, from below.
    fn lit(diagram: &Frame, x: u32) -> Vec<u32> {
        let rows = 0..SCOPE_SIZE;
        rows.filter(|&row| diagram.pixel(x, SCOPE_SIZE - 1 - row).unwrap()[3] > 0)
            .collect()
    }

    #[test]
    fn the_waveform_shows_the_levels_of_each_column() {
        // Black on the left, 50% grey on the right, and a picture larger than what is measured.
        let scopes = normal(1200, 700, |x, _| if x < 600 { [0; 3] } else { [128; 3] });
        let waveform = scopes.diagram(Scope::Waveform);
        assert_eq!(lit(waveform, 40), [0]);
        assert_eq!(lit(waveform, 200), [128]);
        assert_eq!(waveform.pixel(200, 255 - 128), Some([255; 4]));
        // Only red is above the rest here.
        let scopes = normal(64, 64, |_, _| [200, 20, 20]);
        let waveform = scopes.diagram(Scope::Waveform);
        assert_eq!(lit(waveform, 0), [20, 200]);
        assert_eq!(waveform.pixel(0, 255 - 200), Some([255, 0, 0, 255]));
        assert_eq!(waveform.pixel(0, 255 - 20), Some([0, 255, 255, 255]));
    }

    #[test]
    fn a_small_picture_fills_the_waveform_without_gaps_it_does_not_have() {
        let scopes = normal(1920, 1080, |x, _| [(x * 255 / 1919) as u8; 3]);
        let waveform = scopes.diagram(Scope::Waveform);
        for x in 0..SCOPE_SIZE {
            let rows = lit(waveform, x);
            assert!(rows.iter().all(|row| row.abs_diff(x) <= 2), "{x}: {rows:?}");
            assert!(!rows.is_empty(), "{x}");
        }
    }

    #[test]
    fn hdr_levels_are_nits() {
        let nits = 1_000.0;
        let value = Bright::from_linear(nits / reframe_frame::hdr::HDR_WHITE_NITS);
        let pixel = [value, value, value, Bright::FULL];
        let frame = HdrFrame::from_rgba(16, 16, pixel.repeat(256)).unwrap();
        let scopes = Scopes::of(&Picture::Hdr(Arc::new(frame))).unwrap();
        assert!(scopes.hdr);
        let line = levels(true).into_iter().find(|(level, _)| *level == 1_000);
        let line = (line.unwrap().1 * 255.0).round() as u32;
        // Sixteen columns are spread over the diagram.
        let rows = lit(scopes.diagram(Scope::Waveform), 0);
        assert!(
            rows.len() == 1 && rows[0].abs_diff(line) <= 1,
            "{rows:?} {line}"
        );
        let ascending = |hdr| levels(hdr).is_sorted_by(|a, b| a.0 < b.0 && a.1 < b.1);
        assert!(ascending(true) && ascending(false));
    }

    #[test]
    fn test_colours_hit_their_targets() {
        let colours = [
            [191, 0, 0],
            [191, 191, 0],
            [0, 191, 0],
            [0, 191, 191],
            [0, 0, 191],
            [191, 0, 191],
        ];
        for (colour, [x, y]) in colours.into_iter().zip(targets(false)) {
            let scopes = normal(32, 32, |_, _| colour);
            let vectorscope = scopes.diagram(Scope::Vectorscope);
            let (x, y) = ((x * 255.0) as i64, (y * 255.0) as i64);
            let near = (-1..=2).any(|dx| {
                (-1..=2).any(|dy| {
                    let pixel = vectorscope.pixel((x + dx) as u32, (y + dy) as u32);
                    pixel.is_some_and(|px| px[3] > 0)
                })
            });
            assert!(near, "{colour:?}");
        }
        let grey = normal(32, 32, |x, _| [x as u8 * 8; 3]);
        let centre = grey.diagram(Scope::Vectorscope);
        let lit = centre
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0);
        assert_eq!(lit.count(), 1);
    }

    #[test]
    fn cut_off_levels_do_not_flatten_the_histogram() {
        // Nine tenths are black, the rest is evenly between 100 and 199.
        let scopes = normal(1000, 100, |x, _| {
            [if x < 900 { 0 } else { 100 + (x - 900) as u8 }; 3]
        });
        let histogram = scopes.diagram(Scope::Histogram);
        assert_eq!(lit(histogram, 0).len(), 256);
        assert!(lit(histogram, 150).len() > 200);
        assert!(lit(histogram, 50).is_empty() && lit(histogram, 230).is_empty());
    }
}
