//! ICC profiles of pictures. Phones write photos in Display P3 and cameras in Adobe RGB; shown as
//! if they were sRGB they look dull. Profiles that describe their colours by a matrix and a curve
//! per channel cover these; any other kind is left alone.

use rayon::prelude::*;
use reframe_frame::Frame;

use crate::error::Result;
use reframe_frame::hdr::DISPLAY_P3_TO_BT709;
use reframe_frame::{linear_to_srgb, srgb_to_linear};

/// Linear sRGB from XYZ under the D50 white that profiles use.
const FROM_XYZ: [[f32; 3]; 3] = [
    [3.133_856, -1.616_866_7, -0.490_614_6],
    [-0.978_768_4, 1.916_141_5, 0.033_454],
    [0.071_945_3, -0.228_991_4, 1.405_242_7],
];
/// More tags than any real profile has.
const MAX_TAGS: u32 = 100;
const ENCODE_STEPS: usize = 1 << 14;

/// How to turn the colours of a picture into sRGB.
pub(crate) struct Profile {
    /// Linear light of each 8-bit value, per channel.
    light: [[f32; 256]; 3],
    to_srgb: [[f32; 3]; 3],
    encode: Vec<u8>,
}

impl Profile {
    /// `None` for an sRGB profile, which needs no conversion, and for one of another kind.
    pub(crate) fn parse(icc: &[u8]) -> Option<Profile> {
        if icc.get(16..20)? != b"RGB " || icc.get(20..24)? != b"XYZ " {
            return None;
        }
        let xyz = |tag: &[u8; 4]| {
            let data = tag_data(icc, tag)?;
            let part = |at| fixed(data, at);
            Some([part(8)?, part(12)?, part(16)?])
        };
        let columns = [xyz(b"rXYZ")?, xyz(b"gXYZ")?, xyz(b"bXYZ")?];
        let mut to_srgb = [[0.0; 3]; 3];
        for (row, from) in to_srgb.iter_mut().zip(&FROM_XYZ) {
            for (cell, column) in row.iter_mut().zip(&columns) {
                *cell = from.iter().zip(column).map(|(a, b)| a * b).sum();
            }
        }
        let curve = |tag| curve(tag_data(icc, tag)?);
        let light = [curve(b"rTRC")?, curve(b"gTRC")?, curve(b"bTRC")?];
        Profile::new(light, to_srgb)
    }

    /// Display P3, for files that name it without a profile.
    pub(crate) fn display_p3() -> Option<Profile> {
        let light = std::array::from_fn(|value| srgb_to_linear(value as f32 / 255.0));
        Profile::new([light; 3], DISPLAY_P3_TO_BT709)
    }

    fn new(light: [[f32; 256]; 3], to_srgb: [[f32; 3]; 3]) -> Option<Profile> {
        let numbers = light.iter().flatten().chain(to_srgb.iter().flatten());
        if !numbers.clone().all(|value| value.is_finite()) {
            return None;
        }
        let last = (ENCODE_STEPS - 1) as f32;
        // The square root spreads the dark values, where a small step is a visible one.
        let encoded = |step| linear_to_srgb((step as f32 / last).powi(2));
        let encode = (0..ENCODE_STEPS)
            .map(|step| (encoded(step) * 255.0).round() as u8)
            .collect();
        let profile = Profile {
            light,
            to_srgb,
            encode,
        };
        let steps = [0u8, 1, 16, 64, 128, 200, 255];
        let changes = |pixel: [u8; 3]| {
            let after = profile.convert(pixel);
            pixel.iter().zip(after).any(|(a, b)| a.abs_diff(b) > 1)
        };
        let all = steps.iter().flat_map(|r| steps.iter().map(move |g| (r, g)));
        all.flat_map(|(r, g)| steps.iter().map(move |b| [*r, *g, *b]))
            .any(changes)
            .then_some(profile)
    }

    fn convert(&self, pixel: [u8; 3]) -> [u8; 3] {
        let light: [f32; 3] =
            std::array::from_fn(|channel| self.light[channel][usize::from(pixel[channel])]);
        std::array::from_fn(|channel| {
            let row = &self.to_srgb[channel];
            let value: f32 = row.iter().zip(&light).map(|(a, b)| a * b).sum();
            let step = value.clamp(0.0, 1.0).sqrt() * (ENCODE_STEPS - 1) as f32;
            self.encode[step.round() as usize]
        })
    }

    pub(crate) fn apply(&self, frame: Frame) -> Result<Frame> {
        let (width, height) = (frame.width(), frame.height());
        let mut data = frame.into_data();
        data.par_chunks_mut(width as usize * 4).for_each(|row| {
            for pixel in row.as_chunks_mut::<4>().0 {
                let [r, g, b, _] = *pixel;
                let [r, g, b] = self.convert([r, g, b]);
                (pixel[0], pixel[1], pixel[2]) = (r, g, b);
            }
        });
        Ok(Frame::from_rgba(width, height, data)?)
    }
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// An `s15Fixed16Number`.
fn fixed(bytes: &[u8], at: usize) -> Option<f32> {
    Some(word(bytes, at)?.cast_signed() as f32 / 65_536.0)
}

fn tag_data<'a>(icc: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let count = word(icc, 128)?.min(MAX_TAGS) as usize;
    let entry = (0..count)
        .map(|index| 132 + index * 12)
        .find(|at| icc.get(*at..*at + 4) == Some(tag))?;
    let (from, size) = (word(icc, entry + 4)?, word(icc, entry + 8)?);
    icc.get(from as usize..(from as usize).checked_add(size as usize)?)
}

/// The linear light of every 8-bit value, from a `curv` or `para` tag.
fn curve(tag: &[u8]) -> Option<[f32; 256]> {
    let table = |light: &dyn Fn(f32) -> f32| {
        std::array::from_fn(|value| light(value as f32 / 255.0).clamp(0.0, 1.0))
    };
    match tag.get(..4)? {
        b"curv" => {
            let count = word(tag, 8)? as usize;
            let entry = |at: usize| {
                let bytes = tag.get(12 + at * 2..14 + at * 2)?;
                Some(f32::from(u16::from_be_bytes(bytes.try_into().ok()?)))
            };
            match count {
                0 => Some(table(&|x| x)),
                // One value is a gamma, as a fixed-point number with eight bits after the point.
                1 => {
                    let gamma = entry(0)? / 256.0;
                    Some(table(&|x| x.powf(gamma)))
                }
                _ => {
                    entry(count.checked_sub(1).filter(|last| *last < 1 << 16)?)?;
                    Some(table(&|x| {
                        let at = x * (count - 1) as f32;
                        let low = at.floor() as usize;
                        let value = |at: usize| entry(at.min(count - 1)).unwrap_or(0.0);
                        let (a, b) = (value(low), value(low + 1));
                        (a + (b - a) * (at - low as f32)) / 65_535.0
                    }))
                }
            }
        }
        b"para" => {
            let kind = u16::from_be_bytes(tag.get(8..10)?.try_into().ok()?);
            let names = match kind {
                0 => 1,
                1 => 3,
                2 => 4,
                3 => 5,
                4 => 7,
                _ => return None,
            };
            let mut p = [0.0; 7];
            for (index, value) in p.iter_mut().enumerate().take(names) {
                *value = fixed(tag, 12 + index * 4)?;
            }
            // The names and the five forms are those of the ICC specification.
            let [g, a, b, c, d, e, f] = p;
            let power = |x: f32| (a * x + b).max(0.0).powf(g);
            Some(match kind {
                0 => table(&|x| x.powf(g)),
                1 => table(&|x| if a * x + b >= 0.0 { power(x) } else { 0.0 }),
                2 => table(&|x| if a * x + b >= 0.0 { power(x) + c } else { c }),
                3 => table(&|x| if x >= d { power(x) } else { c * x }),
                _ => table(&|x| if x >= d { power(x) + e } else { c * x + f }),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(kind: &[u8; 4], words: &[u32]) -> Vec<u8> {
        let mut data = kind.to_vec();
        data.extend([0; 4]);
        data.extend(words.iter().flat_map(|word| word.to_be_bytes()));
        data
    }

    fn s15(value: f64) -> u32 {
        ((value * 65_536.0).round() as i32).cast_unsigned()
    }

    /// A matrix profile with one curve for all channels.
    fn profile(colorants: [[f64; 3]; 3], curve: Vec<u8>) -> Vec<u8> {
        let mut icc = vec![0; 128];
        icc[16..20].copy_from_slice(b"RGB ");
        icc[20..24].copy_from_slice(b"XYZ ");
        let xyz = |c: [f64; 3]| tag(b"XYZ ", &c.map(s15));
        let tags = [
            (b"rXYZ", xyz(colorants[0])),
            (b"gXYZ", xyz(colorants[1])),
            (b"bXYZ", xyz(colorants[2])),
            (b"rTRC", curve.clone()),
            (b"gTRC", curve.clone()),
            (b"bTRC", curve),
        ];
        icc.extend((tags.len() as u32).to_be_bytes());
        let mut at = 132 + tags.len() * 12;
        for (name, data) in &tags {
            icc.extend(*name);
            icc.extend((at as u32).to_be_bytes());
            icc.extend((data.len() as u32).to_be_bytes());
            at += data.len();
        }
        icc.extend(tags.iter().flat_map(|(_, data)| data.clone()));
        icc
    }

    const SRGB: [[f64; 3]; 3] = [
        [0.436_07, 0.222_49, 0.013_92],
        [0.385_15, 0.716_87, 0.097_08],
        [0.143_07, 0.060_61, 0.714_1],
    ];
    const P3: [[f64; 3]; 3] = [
        [0.515_1, 0.241_2, -0.001_05],
        [0.291_96, 0.692_24, 0.041_89],
        [0.157_15, 0.066_57, 0.784_07],
    ];

    /// The sRGB curve in its parametric form.
    fn srgb_curve() -> Vec<u8> {
        let numbers = [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.040_45];
        let mut words = vec![3 << 16];
        words.extend(numbers.map(s15));
        tag(b"para", &words)
    }

    #[test]
    fn an_srgb_profile_changes_nothing() {
        assert!(Profile::parse(&profile(SRGB, srgb_curve())).is_none());
    }

    #[test]
    fn display_p3_becomes_srgb() {
        let read = Profile::parse(&profile(P3, srgb_curve())).unwrap();
        let named = Profile::display_p3().unwrap();
        // Reference values: CSS Color 4, `color(display-p3 ...)` in sRGB.
        for (p3, srgb) in [
            ([128, 128, 128], [128, 128, 128]),
            ([200, 100, 50], [215, 93, 31]),
            ([255, 255, 255], [255, 255, 255]),
            ([255, 0, 0], [255, 0, 0]),
        ] {
            for profile in [&read, &named] {
                let got = profile.convert(p3);
                let near = got
                    .iter()
                    .zip(srgb)
                    .all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 2);
                assert!(near, "{p3:?} became {got:?}, not {srgb:?}");
            }
        }
    }

    #[test]
    fn curves_come_as_tables_and_powers() {
        let table: Vec<u16> = (0..=1024u32)
            .map(|i| ((f64::from(i) / 1024.0).powf(2.2) * 65_535.0).round() as u16)
            .collect();
        let mut data = tag(b"curv", &[table.len() as u32]);
        data.extend(table.iter().flat_map(|value| value.to_be_bytes()));
        let table = curve(&data).unwrap();
        let mut single = tag(b"curv", &[1]);
        single.extend(563u16.to_be_bytes()); // 2.2
        let power = curve(&single).unwrap();
        for (a, b) in table.iter().zip(power) {
            assert!((a - b).abs() < 0.001);
        }
        assert_eq!(curve(&tag(b"curv", &[0])).unwrap()[51], 0.2);
    }

    #[test]
    fn damaged_profiles_are_left_alone() {
        let whole = profile(P3, srgb_curve());
        for cut in 0..whole.len() {
            let _ = Profile::parse(&whole[..cut]);
        }
        for at in 128..whole.len() {
            let mut bent = whole.clone();
            bent[at] = 0xFF;
            let _ = Profile::parse(&bent);
        }
        assert!(Profile::parse(b"").is_none());
    }
}
