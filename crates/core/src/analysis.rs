//! What the app measured in a video, kept beside the project in `analysis/`.
//!
//! The project stores only settings and the name of a measurement. The values, one per picture,
//! are in a file of that name. Everything here can be measured again, so the folder may be deleted
//! and is not part of what the project promises to keep.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::journal::crc32;
use crate::project::{Id, Project, Timeline};
use crate::time::Ticks;

pub const ANALYSIS_DIR: &str = "analysis";
/// What is known about the media files: shots, sound and speech. It can be made again at any time.
pub const INDEX_DIR: &str = "cache/index";

const MAGIC: &[u8; 4] = b"RFAN";
const MAX_VALUES: usize = 1_000_000;
const MAX_FILE_BYTES: u64 = 64 << 20;

/// A way of measuring. Its version goes up when it would give other values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Method {
    Stabilize,
    Deflicker,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Stabilize => "stabilize",
            Method::Deflicker => "deflicker",
        }
    }

    pub fn version(self) -> u32 {
        match self {
            Method::Stabilize | Method::Deflicker => 1,
        }
    }
}

/// Names one measurement: how, of which content, and which part of it. Written as
/// `method-version-content-from-to-step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AnalysisKey {
    pub method: Method,
    pub version: u32,
    /// [`content_id`] of the video.
    pub content: u64,
    /// The source time measured first, and the one measuring stopped before.
    pub from: Ticks,
    pub to: Ticks,
    /// Source time between two measured pictures.
    pub step: Ticks,
}

impl AnalysisKey {
    /// Whether every picture of `range` was measured.
    pub fn covers(&self, (from, to): (Ticks, Ticks)) -> bool {
        self.from <= from && to <= self.to
    }

    fn file(&self, project: &Path) -> PathBuf {
        project.join(ANALYSIS_DIR).join(format!("{self}.bin"))
    }

    /// Whether the measurement is there. A damaged file is noticed when it is read.
    pub fn is_stored(&self, project: &Path) -> bool {
        self.file(project).is_file()
    }
}

impl fmt::Display for AnalysisKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}-{}-{:016x}-{}-{}-{}",
            self.method.name(),
            self.version,
            self.content,
            self.from.0,
            self.to.0,
            self.step.0
        )
    }
}

impl FromStr for AnalysisKey {
    type Err = String;

    fn from_str(text: &str) -> Result<AnalysisKey, String> {
        let parse = || {
            let mut parts = text.split('-');
            let method = match parts.next()? {
                "stabilize" => Method::Stabilize,
                "deflicker" => Method::Deflicker,
                _ => return None,
            };
            let version = parts.next()?.parse().ok()?;
            let content = u64::from_str_radix(parts.next()?, 16).ok()?;
            let mut ticks = || Some(Ticks(parts.next()?.parse::<i64>().ok()?));
            let (from, to, step) = (ticks()?, ticks()?, ticks()?);
            let key = AnalysisKey {
                method,
                version,
                content,
                from,
                to,
                step,
            };
            // One spelling per key: it is a file name.
            (from < to && step > Ticks::ZERO && key.to_string() == text).then_some(key)
        };
        parse().ok_or_else(|| "it is not the name of a measurement".to_owned())
    }
}

impl TryFrom<String> for AnalysisKey {
    type Error = String;

    fn try_from(text: String) -> Result<AnalysisKey, String> {
        text.parse()
    }
}

impl From<AnalysisKey> for String {
    fn from(key: AnalysisKey) -> String {
        key.to_string()
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for AnalysisKey {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "AnalysisKey".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "method-version-content-from-to-step: the name of a file in analysis/",
            "pattern": "^(stabilize|deflicker)-[0-9]+-[0-9a-f]{16}-[0-9]+-[0-9]+-[0-9]+$",
        })
    }
}

/// How one picture is moved to keep the camera still.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StabilizeSample {
    /// Source pixels the picture's centre moves right.
    pub translate_x: f64,
    /// Source pixels the picture's centre moves down.
    pub translate_y: f64,
    /// Clockwise radians about the picture's centre.
    pub rotation: f64,
    pub scale: f64,
}

/// The corrections for a shaking camera, one per measured picture.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraPath {
    pub samples: Vec<StabilizeSample>,
    /// How much the picture is enlarged so that no edge shows.
    pub zoom: f64,
}

/// The gains that remove flicker, one per measured picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Brightness {
    pub gains: Vec<f64>,
}

/// The value for the picture shown at `at`: the last measured one at or before it, else the first.
fn value_at<'a, T>(values: &'a [T], key: &AnalysisKey, at: Ticks) -> Option<&'a T> {
    let index = at.0.saturating_sub(key.from.0).max(0) / key.step.0.max(1);
    let index = usize::try_from(index).unwrap_or(usize::MAX);
    values.get(index).or(values.last())
}

impl CameraPath {
    /// The correction and the enlargement at a source time, for a strength from 0 to 1.
    pub fn at(
        &self,
        key: &AnalysisKey,
        at: Ticks,
        strength: f64,
    ) -> Option<(StabilizeSample, f64)> {
        let sample = value_at(&self.samples, key, at)?;
        let toward = |value: f64| 1.0 + (value - 1.0) * strength;
        let sample = StabilizeSample {
            translate_x: sample.translate_x * strength,
            translate_y: sample.translate_y * strength,
            rotation: sample.rotation * strength,
            scale: toward(sample.scale),
        };
        Some((sample, toward(self.zoom)))
    }
}

impl Brightness {
    pub fn at(&self, key: &AnalysisKey, at: Ticks) -> Option<f64> {
        value_at(&self.gains, key, at).copied()
    }
}

/// Values that can be written to a measurement file.
pub trait Measured: Sized {
    const METHOD: Method;
    /// Every value as plain numbers, `None` for ones that make no sense.
    fn to_numbers(&self) -> Vec<f64>;
    fn from_numbers(numbers: &[f64]) -> Option<Self>;
}

impl Measured for CameraPath {
    const METHOD: Method = Method::Stabilize;

    fn to_numbers(&self) -> Vec<f64> {
        let values = |s: &StabilizeSample| [s.translate_x, s.translate_y, s.rotation, s.scale];
        std::iter::once(self.zoom)
            .chain(self.samples.iter().flat_map(values))
            .collect()
    }

    fn from_numbers(numbers: &[f64]) -> Option<CameraPath> {
        let (zoom, rest) = numbers.split_first()?;
        let (samples, []) = rest.as_chunks::<4>() else {
            return None;
        };
        let samples: Vec<StabilizeSample> = samples
            .iter()
            .map(
                |&[translate_x, translate_y, rotation, scale]| StabilizeSample {
                    translate_x,
                    translate_y,
                    rotation,
                    scale,
                },
            )
            .collect();
        let sane =
            (1.0..=10.0).contains(zoom) && samples.iter().all(|s| (0.1..=10.0).contains(&s.scale));
        sane.then_some(CameraPath {
            samples,
            zoom: *zoom,
        })
    }
}

impl Measured for Brightness {
    const METHOD: Method = Method::Deflicker;

    fn to_numbers(&self) -> Vec<f64> {
        self.gains.clone()
    }

    fn from_numbers(numbers: &[f64]) -> Option<Brightness> {
        let sane = numbers.iter().all(|gain| (0.0..=16.0).contains(gain));
        sane.then(|| Brightness {
            gains: numbers.to_vec(),
        })
    }
}

/// The folder of `project` that measurements go to. A link that leads elsewhere is refused.
fn folder(project: &Path) -> io::Result<PathBuf> {
    let folder = project.join(ANALYSIS_DIR);
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() => Ok(folder),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "analysis is not a folder",
        )),
        Err(error) => Err(error),
    }
}

/// Writes a measurement: `RFAN`, the numbers as little-endian doubles, and their CRC-32.
pub fn store<T: Measured>(project: &Path, key: &AnalysisKey, values: &T) -> io::Result<()> {
    fs::create_dir_all(project.join(ANALYSIS_DIR))?;
    folder(project)?;
    let numbers = values.to_numbers();
    let mut bytes = Vec::with_capacity(numbers.len() * 8 + 8);
    bytes.extend_from_slice(MAGIC);
    for number in &numbers {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
    bytes.extend_from_slice(&crc32(&bytes).to_le_bytes());
    let file = key.file(project);
    let part = file.with_extension(format!("part-{}", std::process::id()));
    let written = File::create(&part)
        .and_then(|mut out| out.write_all(&bytes))
        .and_then(|()| fs::rename(&part, &file));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// Reads a measurement; `None` when it is missing, damaged or of another kind.
pub fn load<T: Measured>(project: &Path, key: &AnalysisKey) -> Option<T> {
    if key.method != T::METHOD {
        return None;
    }
    folder(project).ok()?;
    let mut bytes = Vec::new();
    let file = File::open(key.file(project)).ok()?;
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
    let (body, sum) = bytes.split_last_chunk::<4>()?;
    let (numbers, []) = body.strip_prefix(MAGIC)?.as_chunks::<8>() else {
        return None;
    };
    if crc32(body) != u32::from_le_bytes(*sum) || numbers.is_empty() {
        return None;
    }
    let numbers: Vec<f64> = numbers.iter().map(|n| f64::from_le_bytes(*n)).collect();
    numbers.iter().all(|n| n.is_finite()).then_some(())?;
    T::from_numbers(&numbers)
}

/// A stored measurement of `content` that covers `range`, made with today's method.
pub fn find(
    project: &Path,
    method: Method,
    content: u64,
    range: (Ticks, Ticks),
) -> Option<AnalysisKey> {
    let entries = fs::read_dir(folder(project).ok()?).ok()?;
    entries.flatten().find_map(|entry| {
        let name = entry.file_name();
        let key: AnalysisKey = name.to_str()?.strip_suffix(".bin")?.parse().ok()?;
        let fits = key.method == method
            && key.version == method.version()
            && key.content == content
            && key.covers(range);
        fits.then_some(key)
    })
}

/// Tells video files apart by their size and sixteen samples of 64 KB, so that a file of many
/// gigabytes is recognised at once, wherever it was copied.
pub fn content_id(file: &Path) -> io::Result<u64> {
    const BLOCK: u64 = 64 * 1024;
    const BLOCKS: u64 = 16;
    let mut file = File::open(file)?;
    let size = file.metadata()?.len();
    // FNV-1a.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |bytes: &[u8]| {
        for byte in bytes {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    add(&size.to_le_bytes());
    let mut block = Vec::with_capacity(BLOCK as usize);
    let mut sample = |at: u64, bytes: u64| -> io::Result<()> {
        block.clear();
        file.seek(SeekFrom::Start(at))?;
        Read::by_ref(&mut file)
            .take(bytes)
            .read_to_end(&mut block)?;
        add(&block);
        Ok(())
    };
    if size <= BLOCK * BLOCKS {
        sample(0, size)?;
    } else {
        for index in 0..BLOCKS {
            sample((size - BLOCK) * index / (BLOCKS - 1), BLOCK)?;
        }
    }
    Ok(hash)
}

/// A measurement that a clip asks for and does not have.
#[derive(Debug, Clone, PartialEq)]
pub struct Unmeasured {
    pub clip: Clip,
    pub method: Method,
}

impl Unmeasured {
    pub fn name(&self) -> (Id, Method) {
        (self.clip.id, self.method)
    }
}

/// The measurements that the clip shows and its key, when it has one.
pub fn wanted(clip: &Clip) -> impl Iterator<Item = (Method, Option<AnalysisKey>)> {
    let stabilization = clip.stabilization.as_ref();
    let stabilization = stabilization.filter(|s| s.strength > 0.0);
    let camera = stabilization.map(|s| (Method::Stabilize, s.analysis));
    let light = clip
        .deflicker
        .as_ref()
        .map(|d| (Method::Deflicker, d.analysis));
    camera.into_iter().chain(light)
}

/// Every measurement that is missing, in the project's clips and inside its compound clips: none
/// was made yet, its file is gone, or the clip now shows more than was measured.
pub fn unmeasured(project: &Project, folder: &Path) -> Vec<Unmeasured> {
    fn visit(timeline: &Timeline, folder: &Path, out: &mut Vec<Unmeasured>) {
        for clip in timeline.tracks().flat_map(|(track, _)| &track.clips) {
            if let crate::clip::ClipKind::Compound { timeline } = &clip.kind {
                visit(timeline, folder, out);
            }
            for (method, key) in wanted(clip) {
                let range = clip.source_range();
                let ready = key.is_some_and(|key| {
                    range.is_ok_and(|range| key.covers(range)) && key.is_stored(folder)
                });
                if !ready {
                    out.push(Unmeasured {
                        clip: clip.clone(),
                        method,
                    });
                }
            }
        }
    }
    let mut out = Vec::new();
    visit(&project.timeline, folder, &mut out);
    out
}

/// The source times to measure for a clip that shows `range` in steps of `step`, and how many.
/// `None` when there are more than a measurement may have.
pub fn times((from, to): (Ticks, Ticks), step: Ticks) -> Option<(usize, impl Fn(usize) -> Ticks)> {
    let step = step.0.max(1);
    let count = to.0.checked_sub(from.0)?.checked_add(step - 1)? / step;
    let count = usize::try_from(count).ok().filter(|n| *n <= MAX_VALUES)?;
    Some((count, move |index| {
        Ticks(from.0 + step * i64::try_from(index).unwrap_or(0))
    }))
}
