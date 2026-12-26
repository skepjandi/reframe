//! Generated footage whose content is known. Every sentence of a suite is a tone of its own pitch, so
//! what is said can be read back without a speech model, word for word, on every computer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reframe_core::caption::Word;
use reframe_core::{FrameRate, Rgba, TICKS_PER_SECOND, Ticks};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioCodec, AudioExport, Container, Encoder, ExportSettings, HwPolicy, RateControl, VideoCodec,
};
use reframe_neural::transcribe::{Segment, TranscribeOptions, Transcriber};
use reframe_neural::vad::VoiceActivity;
use reframe_session::error::AppError;
use reframe_session::footage::{Listener, SpeechEngine};
use serde::Deserialize;

/// Everybody speaks at this pace, without a pause inside a sentence.
const WORD: f64 = 0.4;
const RATE: u32 = 48_000;
const HEARD_RATE: usize = 16_000;
const LOWEST: f64 = 300.0;
const STEP: f64 = 20.0;
const SIZE: (u32, u32) = (160, 90);
const LOUD: f32 = 0.004;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// A picture and no film: its size, and what it is of. A product stands free, a logo is a shape.
    picture: Option<Picture>,
    /// Without any it is a sound file.
    #[serde(default)]
    scenes: Vec<Scene>,
    #[serde(default)]
    pub voice: Vec<Line>,
    /// Beats per minute of the music in it.
    pub beats: Option<f64>,
    /// Of a sound file; a video is as long as its scenes.
    #[serde(default)]
    seconds: f64,
    #[serde(default = "usual_rate")]
    frames_per_second: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Picture {
    size: [u32; 2],
    label: String,
    /// See-through around it.
    #[serde(default)]
    free: bool,
}

fn usual_rate() -> u32 {
    30
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    seconds: f64,
    color: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    at: f64,
    pub says: String,
    /// Loudness of the voice in decibels below the loudest possible.
    #[serde(default = "usual_level")]
    pub level: f64,
}

impl Line {
    /// When it is said, in the time of the file.
    pub fn span(&self) -> Option<(Ticks, Ticks)> {
        let words = words(&self.says, self.at);
        Some((words.first()?.start, words.last()?.end))
    }
}

fn usual_level() -> f64 {
    -12.0
}

fn ticks(seconds: f64) -> Ticks {
    Ticks((seconds * TICKS_PER_SECOND as f64).round() as i64)
}

fn words(says: &str, at: f64) -> Vec<Word> {
    let words = says.split_whitespace().enumerate();
    let words = words.map(|(n, text)| Word {
        start: ticks(at + n as f64 * WORD),
        end: ticks(at + (n + 1) as f64 * WORD),
        text: text.to_owned(),
    });
    words.collect()
}

impl Clip {
    pub fn words(&self) -> Vec<Word> {
        let lines = self.voice.iter();
        lines.flat_map(|line| words(&line.says, line.at)).collect()
    }

    pub fn file_name(&self, name: &str) -> String {
        let ending = match (&self.picture, self.scenes.is_empty()) {
            (Some(_), _) => "png",
            (None, true) => "wav",
            (None, false) => "mp4",
        };
        format!("{name}.{ending}")
    }

    fn length(&self) -> f64 {
        let scenes: f64 = self.scenes.iter().map(|scene| scene.seconds).sum();
        scenes.max(self.seconds)
    }
}

/// The footage of a suite, by name.
#[derive(Debug, Clone, Default)]
pub struct Footage {
    pub clips: BTreeMap<String, Clip>,
    sentences: Vec<String>,
}

impl Footage {
    pub fn read(text: &str) -> Result<Footage, String> {
        let clips: BTreeMap<String, Clip> =
            toml::from_str(text).map_err(|error| error.to_string())?;
        let mut sentences: Vec<String> = Vec::new();
        for line in clips.values().flat_map(|clip| &clip.voice) {
            if !sentences.contains(&line.says) {
                sentences.push(line.says.clone());
            }
        }
        Ok(Footage { clips, sentences })
    }

    fn pitch(&self, says: &str) -> f64 {
        let known = self.sentences.iter().position(|sentence| sentence == says);
        LOWEST + STEP * known.unwrap_or(0) as f64
    }

    /// Makes the file of `name` in `folder`, unless it is there.
    pub fn make(&self, name: &str, folder: &Path) -> Result<PathBuf, String> {
        let clip = self.clips.get(name);
        let clip = clip.ok_or_else(|| format!("there is no footage called {name}"))?;
        let file = folder.join(clip.file_name(name));
        if let Some(picture) = clip.picture.as_ref().filter(|_| !file.exists()) {
            let drawn = super::painter::draw(picture.size, &picture.label, picture.free)?;
            std::fs::write(&file, drawn).map_err(|error| error.to_string())?;
        }
        if !file.exists() {
            let sound = self.sound(clip);
            if clip.scenes.is_empty() {
                std::fs::write(&file, wav(&sound)).map_err(|error| error.to_string())?;
            } else {
                film(clip, sound, &file)?;
            }
        }
        Ok(file)
    }

    fn sound(&self, clip: &Clip) -> Vec<f32> {
        let rate = f64::from(RATE);
        let mut sound = vec![0.0_f32; (clip.length() * rate) as usize];
        for line in &clip.voice {
            let (pitch, level) = (self.pitch(&line.says), 10_f64.powf(line.level / 20.0));
            let length = line.says.split_whitespace().count() as f64 * WORD;
            let start = (line.at * rate) as usize;
            for (n, sample) in sound.iter_mut().skip(start).enumerate() {
                let time = n as f64 / rate;
                if time >= length {
                    break;
                }
                *sample += ((time * pitch * std::f64::consts::TAU).sin() * level) as f32;
            }
        }
        if let Some(beats) = clip.beats {
            for (n, sample) in sound.iter_mut().enumerate() {
                let since = (n as f64 / rate) % (60.0 / beats);
                let hit = (-since * 60.0).exp() * (since * 120.0 * std::f64::consts::TAU).sin();
                *sample += (hit * 0.6) as f32;
            }
        }
        sound
    }
}

fn wav(sound: &[f32]) -> Vec<u8> {
    let bytes = (sound.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + sound.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    // Plain samples, one channel, 16 bits.
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for sample in sound {
        let sample = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// One colour for each scene, with a square that moves, so that no picture stands still.
fn film(clip: &Clip, sound: Vec<f32>, file: &Path) -> Result<(), String> {
    let text = |error: &dyn std::fmt::Display| error.to_string();
    let rate = FrameRate::new(clip.frames_per_second, 1).map_err(|e| text(&e))?;
    let mut settings = ExportSettings::new(SIZE.0, SIZE.1, rate, VideoCodec::H264, Container::Mp4);
    settings.audio = Some(AudioExport::new(AudioCodec::Aac, RATE, 1));
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(18);
    let mut encoder = Encoder::create(file, &settings).map_err(|e| text(&e))?;
    let sound = Audio::from_interleaved(RATE, 1, sound).map_err(|e| text(&e))?;
    encoder.push_audio(&sound).map_err(|e| text(&e))?;
    let mut index = 0_u32;
    for scene in &clip.scenes {
        let color: Rgba = scene
            .color
            .parse()
            .map_err(|_| "a colour is like #336699")?;
        let count = (scene.seconds * f64::from(clip.frames_per_second)).round() as u32;
        for _ in 0..count {
            let left = index * 4 % (SIZE.0 - 20);
            let pixels = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y)));
            let data = pixels.flat_map(|(x, y)| {
                if (left..left + 20).contains(&x) && (35..55).contains(&y) {
                    [240, 240, 240, 255]
                } else {
                    [color.r, color.g, color.b, 255]
                }
            });
            let frame = Frame::from_rgba(SIZE.0, SIZE.1, data.collect()).map_err(|e| text(&e))?;
            encoder
                .push_video(&frame, i64::from(index))
                .map_err(|e| text(&e))?;
            index += 1;
        }
    }
    encoder.finish().map_err(|e| text(&e))?;
    Ok(())
}

/// Reads the sentences back from their pitch.
#[derive(Clone)]
pub struct Reader(pub Footage);

impl VoiceActivity for Reader {
    fn speech_probabilities(&self, mono: &[f32]) -> reframe_neural::Result<Vec<f32>> {
        // A beat is over before a tenth of a second is; a voice is not.
        let loud = |chunk: &[f32]| chunk.iter().any(|sample| sample.abs() > LOUD);
        Ok(mono
            .chunks(512)
            .map(|chunk| f32::from(u8::from(loud(chunk))))
            .collect())
    }
}

/// The parts that are loud for longer than a beat, in samples.
fn stretches(mono: &[f32]) -> Vec<(usize, usize)> {
    const PIECE: usize = HEARD_RATE / 100;
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (n, piece) in mono.chunks(PIECE).enumerate() {
        if piece.iter().all(|sample| sample.abs() <= LOUD) {
            continue;
        }
        let (from, to) = (n * PIECE, n * PIECE + piece.len());
        match found.last_mut() {
            Some(last) if from - last.1 <= 5 * PIECE => last.1 = to,
            _ => found.push((from, to)),
        }
    }
    found.retain(|(from, to)| to - from > HEARD_RATE * 3 / 10);
    found
}

fn pitch_of(tone: &[f32]) -> Option<f64> {
    let mut crossings = tone.windows(2).enumerate().filter_map(|(n, pair)| {
        let rises = pair[0] < 0.0 && pair[1] >= 0.0;
        rises.then(|| n as f64 + f64::from(-pair[0] / (pair[1] - pair[0])))
    });
    let first = crossings.next()?;
    let (count, last) = crossings.fold((0, first), |(count, _), at| (count + 1, at));
    (count > 0).then(|| f64::from(count) * HEARD_RATE as f64 / (last - first))
}

impl Transcriber for Reader {
    fn transcribe(
        &self,
        mono: &[f32],
        _: &TranscribeOptions,
    ) -> reframe_neural::Result<Vec<Segment>> {
        let mut segments = Vec::new();
        for (from, to) in stretches(mono) {
            // The ends of the tone are blurred by the codec.
            let edge = HEARD_RATE / 20;
            let Some(pitch) = pitch_of(&mono[from + edge..to - edge]) else {
                continue;
            };
            let index = ((pitch - LOWEST) / STEP).round();
            let known = (index >= 0.0).then(|| self.0.sentences.get(index as usize));
            let Some(says) = known.flatten() else {
                continue;
            };
            let words = words(says, from as f64 / HEARD_RATE as f64);
            let (Some(first), Some(last)) = (words.first(), words.last()) else {
                continue;
            };
            segments.push(Segment {
                start: first.start,
                end: last.end,
                text: says.clone(),
                words,
            });
        }
        Ok(segments)
    }

    fn detect_language(&self, _: &[f32]) -> reframe_neural::Result<String> {
        Ok("en".to_owned())
    }
}

impl SpeechEngine for Reader {
    fn model(&self) -> String {
        "evaluation".to_owned()
    }

    fn missing(&self) -> Option<AppError> {
        None
    }

    fn open(&self) -> Result<Listener, AppError> {
        Ok(Listener {
            transcriber: Box::new(self.clone()),
            voice: Box::new(self.clone()),
        })
    }
}
