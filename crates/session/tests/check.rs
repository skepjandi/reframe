#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! One project for each mistake the check knows, and one without any.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use reframe_core::audio::AudioProps;
use reframe_core::brief::{BriefChange, Who};
use reframe_core::canvas::AspectPreset;
use reframe_core::caption::{CaptionStyle, Cue, Word};
use reframe_core::graphic::{Graphic, Node, NodeKind, NodeProperty};
use reframe_core::keyframe::{Interpolation, KeyValue};
use reframe_core::motion::{Animation, AnimationSlot, Parts, Spread};
use reframe_core::project::TrackKind;
use reframe_core::text::{TextBox, TextContent};
use reframe_core::visual::Transform;
use reframe_core::{ClipKind, FrameRate, Id, Operation, Rgba, TICKS_PER_SECOND, Ticks};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioCodec, AudioExport, AudioFileSettings, AudioFormat, CancelToken, Container, Encoder,
    ExportSettings, HwPolicy, RateControl, VideoCodec, export_audio,
};
use reframe_neural::transcribe::{Segment, TranscribeOptions, Transcriber};
use reframe_neural::vad::VoiceActivity;
use reframe_session::audio_engine::silent_factory;
use reframe_session::check::{Code, Report, Target};
use reframe_session::error::{AppError, Result};
use reframe_session::footage::{Listener, SpeechEngine};
use reframe_session::state::EditorState;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn at(seconds: f64) -> Ticks {
    Ticks((seconds * TICKS_PER_SECOND as f64).round() as i64)
}

/// A picture full of detail that is neither dark nor light; another `seed` gives another one.
fn detailed(seed: u32, shift: u32, light: u8) -> Frame {
    let mut frame = Frame::new(WIDTH, HEIGHT).unwrap();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (across, down) = ((x + shift) / 10, y / 10);
            let cell = across.wrapping_mul(seed * 31 + 7) ^ down.wrapping_mul(seed * 17 + 3);
            let shade = light + (cell.wrapping_mul(2_654_435_761) >> 26) as u8;
            frame.set_pixel(x, y, [shade, shade, shade / 2 + (seed % 3) as u8 * 40, 255]);
        }
    }
    frame
}

/// What a part of the test video shows.
#[derive(Clone, Copy)]
enum Look {
    Moving(u32),
    Still(u32),
    /// A moving one that stopped at a step.
    Stopped(u32, u32),
    Bright(u32),
    Black,
}

/// A video of `parts` (seconds and look), with a tone in every part of `loud`.
fn video(path: &Path, parts: &[(f64, Look)], loud: &[(f64, f64)], level: f64) {
    let mut settings = ExportSettings::new(
        WIDTH,
        HEIGHT,
        FrameRate::FPS_30,
        VideoCodec::H264,
        Container::Mp4,
    );
    settings.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 1));
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(12);
    let mut encoder = Encoder::create(path, &settings).unwrap();
    let length: f64 = parts.iter().map(|(seconds, _)| seconds).sum();
    encoder.push_audio(&tone(length, loud, level)).unwrap();
    let mut index = 0;
    for (seconds, look) in parts {
        for step in 0..(seconds * 30.0).round() as u32 {
            let frame = match look {
                Look::Moving(seed) => detailed(*seed, step, 70),
                Look::Still(seed) => detailed(*seed, 0, 70),
                Look::Stopped(seed, step) => detailed(*seed, *step, 70),
                Look::Bright(seed) => detailed(*seed, step, 190),
                Look::Black => Frame::filled(WIDTH, HEIGHT, [0, 0, 0, 255]).unwrap(),
            };
            encoder.push_video(&frame, index).unwrap();
            index += 1;
        }
    }
    encoder.finish().unwrap();
}

fn tone(length: f64, loud: &[(f64, f64)], level: f64) -> Audio {
    let samples = (0..(length * 48_000.0) as u32).map(|n| {
        let time = f64::from(n) / 48_000.0;
        let on = loud.iter().any(|(from, to)| (*from..*to).contains(&time));
        let wave = (time * 440.0 * std::f64::consts::TAU).sin() * level;
        if on { wave as f32 } else { 0.0 }
    });
    Audio::from_interleaved(48_000, 1, samples.collect()).unwrap()
}

/// Hears a word in every second that is loud.
struct FakeSpeech;

impl VoiceActivity for FakeSpeech {
    fn speech_probabilities(&self, mono: &[f32]) -> reframe_neural::Result<Vec<f32>> {
        let loud = |chunk: &[f32]| f32::from(u8::from(chunk.iter().any(|v| v.abs() > 0.05)));
        Ok(mono.chunks(512).map(loud).collect())
    }
}

impl Transcriber for FakeSpeech {
    fn transcribe(
        &self,
        mono: &[f32],
        _: &TranscribeOptions,
    ) -> reframe_neural::Result<Vec<Segment>> {
        let words = (0..mono.len() as i64 / 16_000).map(|n| Word {
            start: Ticks(n * TICKS_PER_SECOND),
            end: Ticks((n + 1) * TICKS_PER_SECOND),
            text: "word".to_owned(),
        });
        let words: Vec<Word> = words.collect();
        Ok(vec![Segment {
            start: Ticks::ZERO,
            end: words.last().map_or(Ticks(1), |word| word.end),
            text: "word".to_owned(),
            words,
        }])
    }

    fn detect_language(&self, _: &[f32]) -> reframe_neural::Result<String> {
        Ok("en".to_owned())
    }
}

impl SpeechEngine for FakeSpeech {
    fn model(&self) -> String {
        "fake".to_owned()
    }

    fn missing(&self) -> Option<AppError> {
        None
    }

    fn open(&self) -> Result<Listener> {
        Ok(Listener {
            transcriber: Box::new(FakeSpeech),
            voice: Box::new(FakeSpeech),
        })
    }
}

struct Bench {
    dir: tempfile::TempDir,
    state: EditorState,
}

fn wav(file: &Path, sound: &Audio) {
    let settings = AudioFileSettings::new(AudioFormat::Wav, 48_000, 1);
    export_audio(file, sound, &settings).unwrap();
}

impl Bench {
    fn new() -> Bench {
        let dir = tempfile::tempdir().unwrap();
        let mut state = EditorState::with_audio(silent_factory());
        state.set_speech_engine(Arc::new(FakeSpeech));
        let project = dir.path().join("project");
        state
            .new_project("P", WIDTH, HEIGHT, FrameRate::FPS_30, Some(&project), false)
            .unwrap();
        Bench { dir, state }
    }

    fn import(&mut self, name: &str, write: impl FnOnce(&Path)) -> Id {
        let file = self.dir.path().join(name);
        write(&file);
        self.state.import_media(&[file]).unwrap().imported[0]
    }

    /// Four moving shots of two seconds, with quiet speech from 0.5 to 7.5.
    fn footage(&mut self) -> Id {
        let shots = [1, 2, 3, 4].map(|seed| (2.0, Look::Moving(seed)));
        self.import("a.mp4", |file| video(file, &shots, &[(0.5, 7.5)], 0.1))
    }

    fn apply(&mut self, op: Operation) -> Id {
        let applied = self.state.apply(op).unwrap();
        applied.created.first().copied().unwrap_or(Id(0))
    }

    fn track(&mut self, kind: TrackKind) -> Id {
        self.apply(Operation::AddTrack { kind, index: None })
    }

    fn main(&self) -> Id {
        self.state.project().timeline.main.id
    }

    /// `from` to `to` of a file, at `start`.
    fn place(&mut self, track: Id, asset: Id, start: f64, from: f64, to: f64) -> Id {
        self.apply(Operation::AddClip {
            track,
            kind: ClipKind::Media { asset },
            start: at(start),
            duration: at(to - from),
            trim_in: at(from),
        })
    }

    fn title(&mut self, content: TextContent, start: f64, length: f64) -> Id {
        let track = self.track(TrackKind::Overlay);
        self.apply(Operation::AddClip {
            track,
            kind: ClipKind::Text(Box::new(content)),
            start: at(start),
            duration: at(length),
            trim_in: Ticks::ZERO,
        })
    }

    fn move_to(&mut self, clip: Id, x: f64, y: f64) {
        let transform = Transform {
            position_x: x,
            position_y: y,
            ..Transform::default()
        };
        self.apply(Operation::SetTransform { clip, transform });
    }

    fn volume(&mut self, clip: Id, gain_db: f64) {
        let audio = AudioProps {
            gain_db,
            ..AudioProps::default()
        };
        self.apply(Operation::SetAudioProps { clip, audio });
    }

    fn check(&self, target: Target) -> Report {
        let check = self.state.check(target, None).unwrap();
        check.run(&CancelToken::new()).unwrap()
    }

    fn codes(&self) -> BTreeSet<Code> {
        codes(&self.check(Target::default()))
    }
}

fn codes(report: &Report) -> BTreeSet<Code> {
    report.findings.iter().map(|finding| finding.code).collect()
}

/// The only finding with `code`, as start, end and clips.
fn one(report: &Report, code: Code) -> (f64, f64, Vec<Id>) {
    let mut found = report
        .findings
        .iter()
        .filter(|finding| finding.code == code);
    let first = found
        .next()
        .unwrap_or_else(|| panic!("no {code:?}: {:?}", report.findings));
    assert!(found.next().is_none(), "{:?}", report.findings);
    let span = (first.from.as_secs_f64(), first.to.as_secs_f64());
    (span.0, span.1, first.clips.clone())
}

fn close(is: f64, should: f64) -> bool {
    (is - should).abs() < 0.05
}

/// White letters on their own box, large enough and in the middle.
fn good_title(text: &str) -> TextContent {
    let mut content = TextContent::new(text);
    content.size = 24.0;
    content.background = Some(TextBox {
        color: Rgba::BLACK,
        padding: 4.0,
        corner_radius: 0.0,
    });
    content
}

#[test]
fn a_good_edit_has_no_findings() {
    let mut bench = Bench::new();
    let media = bench.footage();
    let main = bench.main();
    bench.place(main, media, 0.0, 0.0, 8.0);
    bench.title(good_title("Hello there"), 1.0, 2.0);
    let report = bench.check(Target {
        duration: Some(at(8.2)),
        shape: Some((16, 9)),
        frame_rate: Some(30.0),
        loudness_lufs: None,
    });
    assert_eq!(report.findings, []);
    assert_eq!(report.unchecked, Vec::<String>::new());
    let numbers = report.measures;
    assert_eq!(
        (numbers.cuts, numbers.files, numbers.shots),
        (3, Some(1), Some(4))
    );
    assert_eq!(numbers.cuts_per_minute, 22.5);
    assert_eq!(numbers.first_cut, Some(at(2.0)));
    assert_eq!(numbers.longest_hold, Some((at(0.0), at(2.0))));
    assert!(
        close(numbers.first_words.unwrap().as_secs_f64(), 0.3),
        "{numbers:?}"
    );
    assert!(close(numbers.silence.unwrap(), 0.12), "{numbers:?}");
}

#[test]
fn holes_and_missing_files_are_found() {
    let mut bench = Bench::new();
    let media = bench.footage();
    let main = bench.main();
    bench.apply(Operation::SetMagnet { on: false });
    let first = bench.place(main, media, 0.0, 0.0, 2.0);
    bench.place(main, media, 3.0, 2.0, 4.0);
    let hum = (0..2 * 48_000_u32).map(|n| (f64::from(n) * 0.03).sin() as f32 * 0.1);
    let hum = Audio::from_interleaved(48_000, 1, hum.collect()).unwrap();
    let hum = bench.import("h.wav", |file| wav(file, &hum));
    let sounds = bench.track(TrackKind::Audio);
    bench.place(sounds, hum, 5.0, 0.0, 2.0);
    let report = bench.check(Target::default());
    let gaps = report
        .findings
        .iter()
        .filter(|finding| finding.code == Code::Gap);
    let gaps: Vec<(Ticks, Ticks)> = gaps.map(|finding| (finding.from, finding.to)).collect();
    assert_eq!(gaps, [(at(2.0), at(3.0)), (at(5.0), at(7.0))]);
    // A picture above fills the hole.
    let above = bench.track(TrackKind::Overlay);
    bench.place(above, media, 1.5, 6.0, 8.0);
    assert_eq!(one(&bench.check(Target::default()), Code::Gap).0, 5.0);

    let file = bench.state.asset_info(media).unwrap().path.clone();
    bench.state.save_project().unwrap();
    let folder = bench.dir.path().join("project");
    // Closes the video, too: Windows does not delete a file that is open.
    bench.state = EditorState::with_audio(silent_factory());
    std::fs::remove_file(folder.join(file)).unwrap();
    bench.state.open_project(&folder, false).unwrap();
    let report = bench.check(Target::default());
    let missing = report
        .findings
        .iter()
        .filter(|finding| finding.code == Code::MissingMedia);
    let missing: Vec<&Id> = missing.flat_map(|finding| &finding.clips).collect();
    assert_eq!(missing.len(), 3);
    assert!(missing.contains(&&first));
}

#[test]
fn flaws_of_the_footage_are_found_where_they_are_shown() {
    let mut bench = Bench::new();
    let parts = [
        (2.0, Look::Moving(1)),
        (1.0, Look::Black),
        (3.0, Look::Still(2)),
        (2.0, Look::Moving(3)),
    ];
    let media = bench.import("b.mp4", |file| video(file, &parts, &[], 0.0));
    let main = bench.main();
    // From 1 s on, at double speed: black from 0.5 to 1, still from 1 to 2.5.
    let clip = bench.place(main, media, 0.0, 1.0, 8.0);
    let rate = reframe_core::rational::Rational::new(2, 1).unwrap();
    bench.apply(Operation::SetSpeed { clip, rate });
    let report = bench.check(Target::default());
    let expected = BTreeSet::from([Code::BlackPicture, Code::FrozenPicture]);
    assert_eq!(codes(&report), expected);
    let (from, to, clips) = one(&report, Code::BlackPicture);
    assert!(close(from, 0.5) && close(to, 1.0), "{from} {to}");
    assert_eq!(clips, [clip]);
    let (from, to, _) = one(&report, Code::FrozenPicture);
    assert!(close(from, 1.0) && close(to, 2.5), "{from} {to}");
}

/// Every finding of the kind, from and to.
fn spans(report: &Report, code: Code) -> Vec<(f64, f64)> {
    let found = report.findings.iter().filter(|f| f.code == code);
    let tenth = |time: Ticks| (time.as_secs_f64() * 10.0).round() / 10.0;
    found.map(|f| (tenth(f.from), tenth(f.to))).collect()
}

#[test]
fn only_the_part_that_stands_still_is_blamed() {
    let frozen = |parts: &[(f64, Look)], from: f64, to: f64| {
        let mut bench = Bench::new();
        let media = bench.import("b.mp4", |file| video(file, parts, &[], 0.0));
        let main = bench.main();
        bench.place(main, media, 0.0, from, to);
        let report = bench.check(Target::default());
        assert_eq!(spans(&report, Code::BlackPicture), []);
        spans(&report, Code::FrozenPicture)
    };
    // The still picture goes on from the last moving one, so all of it is one shot.
    let late = [(6.0, Look::Moving(1)), (5.0, Look::Stopped(1, 179))];
    assert_eq!(frozen(&late, 0.0, 11.0), [(6.0, 11.0)]);
    let early = [(2.0, Look::Moving(1)), (4.0, Look::Stopped(1, 59))];
    assert_eq!(frozen(&early, 0.0, 6.0), [(2.0, 6.0)]);
    assert_eq!(frozen(&early, 0.0, 2.0), []);
    // Its file is over after two seconds, and the last picture stays.
    let whole = [(2.0, Look::Moving(1))];
    assert_eq!(frozen(&whole, 0.0, 8.0), [(2.0, 8.0)]);
    assert_eq!(frozen(&whole, 0.0, 2.5), []);
}

#[test]
fn flashes_and_repeats_are_found() {
    let mut bench = Bench::new();
    let media = bench.footage();
    let main = bench.main();
    // The first clip ends with two pictures of the next shot.
    let first = bench.place(main, media, 0.0, 0.0, 2.0 + 2.0 / 30.0);
    let flash = bench.place(main, media, 2.0 + 2.0 / 30.0, 5.0, 5.0 + 2.0 / 30.0);
    let start = 2.0 + 4.0 / 30.0;
    let again = bench.place(main, media, start, 0.5, 1.5);
    let report = bench.check(Target::default());
    let flashes = report
        .findings
        .iter()
        .filter(|f| f.code == Code::FlashFrame);
    let flashes: Vec<&[Id]> = flashes.map(|finding| finding.clips.as_slice()).collect();
    assert_eq!(flashes, [&[first][..], &[flash]]);
    let (from, _, clips) = one(&report, Code::RepeatedFootage);
    assert!(close(from, start));
    assert_eq!(clips, [first, again]);
}

#[test]
fn sound_that_goes_wrong_is_found() {
    let mut bench = Bench::new();
    let media = bench.footage();
    let main = bench.main();
    // The recording says a word from second to second, from 0.5 on or a little earlier.
    let clip = bench.place(main, media, 0.0, 0.0, 3.0);
    let report = bench.check(Target {
        loudness_lufs: Some(-14.0),
        ..Target::default()
    });
    let expected = BTreeSet::from([Code::CutWord, Code::LoudnessOffTarget]);
    assert_eq!(codes(&report), expected, "{:?}", report.findings);
    assert_eq!(one(&report, Code::CutWord).2, [clip]);
    bench.volume(clip, 24.0);
    assert!(bench.codes().contains(&Code::ClippedAudio));
}

#[test]
fn music_that_drowns_a_voice_is_found_unless_it_ducks() {
    let mut bench = Bench::new();
    let media = bench.footage();
    let main = bench.main();
    bench.place(main, media, 0.0, 0.0, 8.0);
    // Clicks, 120 a minute.
    let clicks = (0..16 * 48_000_u32).map(|n| {
        let since = f64::from(n % 24_000) / 48_000.0;
        ((since * 1_800.0 * std::f64::consts::TAU).sin() * (-since * 60.0).exp() * 0.8) as f32
    });
    let clicks = Audio::from_interleaved(48_000, 1, clicks.collect()).unwrap();
    let music = bench.import("m.wav", |file| wav(file, &clicks));
    let track = bench.track(TrackKind::Audio);
    let tune = bench.place(track, music, 0.0, 0.0, 8.0);
    let report = bench.check(Target::default());
    assert_eq!(codes(&report), BTreeSet::from([Code::MusicOverSpeech]));
    assert_eq!(one(&report, Code::MusicOverSpeech).2[0], tune);
    // The voice covers nearly all of it, and the beats are found all the same.
    let tempo = report.measures.beats_per_minute.unwrap();
    assert!((tempo - 120.0).abs() < 3.0, "{tempo}");
    bench.volume(tune, -30.0);
    assert_eq!(bench.codes(), BTreeSet::new());
}

#[test]
fn text_that_cannot_be_read_is_found() {
    let find = |change: &dyn Fn(&mut Bench)| {
        let mut bench = Bench::new();
        let shots = [(4.0, Look::Bright(1))];
        let media = bench.import("c.mp4", |file| video(file, &shots, &[], 0.0));
        let main = bench.main();
        bench.place(main, media, 0.0, 0.0, 4.0);
        change(&mut bench);
        bench.codes()
    };
    let only = |code: Code| BTreeSet::from([code]);
    assert_eq!(find(&|_| ()), BTreeSet::new());
    let small = |bench: &mut Bench| {
        let mut content = good_title("small");
        content.size = 3.0;
        bench.title(content, 0.5, 2.0);
    };
    assert_eq!(find(&small), only(Code::TextTooSmall));
    let brief = |bench: &mut Bench| {
        bench.title(good_title("Too many words to read in time"), 0.5, 0.8);
    };
    assert_eq!(find(&brief), only(Code::TextTooBrief));
    let over = |bench: &mut Bench| {
        let title = bench.title(good_title("over"), 0.5, 2.0);
        bench.move_to(title, 150.0, 0.0);
    };
    assert_eq!(find(&over), only(Code::TextCutOff));
    // Fits while it rests, and not at the end of a camera move.
    let wide = |bench: &mut Bench| {
        let mut content = good_title("nearly as wide as");
        content.size = 34.0;
        bench.title(content, 0.5, 2.0)
    };
    let still = |bench: &mut Bench| {
        wide(bench);
    };
    assert_eq!(find(&still), BTreeSet::new());
    let pushed = |bench: &mut Bench| {
        let title = wide(bench);
        let clip = bench.state.project().clip(title).unwrap();
        let op = reframe_core::camera::set(clip, "push_in");
        bench.apply(op);
    };
    assert_eq!(find(&pushed), only(Code::TextCutOff));
    // The same inside of a graphic, unless the text is kept still.
    let graphic = |depth: f64| {
        move |bench: &mut Bench| {
            let title = wide(bench);
            let op = Operation::ConvertToGraphic { clip: title };
            bench.apply(op);
            let clip = bench.state.project().clip(title).unwrap();
            let ClipKind::Graphic(graphic) = &clip.kind else {
                panic!("a graphic");
            };
            let changes = serde_json::json!({ "depth": depth });
            let still = Operation::UpdateNode {
                clip: title,
                node: graphic.nodes[0].id,
                changes: changes.as_object().unwrap().clone(),
            };
            let film = reframe_core::camera::set(clip, "push_in");
            bench.apply(still);
            bench.apply(film);
        }
    };
    assert_eq!(find(&graphic(0.0)), BTreeSet::new());
    assert_eq!(find(&graphic(1.0)), only(Code::TextCutOff));
    let edge = |bench: &mut Bench| {
        let title = bench.title(good_title("edge"), 0.5, 2.0);
        bench.move_to(title, 0.0, -72.0);
    };
    assert_eq!(find(&edge), only(Code::TextOutsideSafeArea));
    let twice = |bench: &mut Bench| {
        bench.title(good_title("one"), 0.5, 2.0);
        bench.title(good_title("two"), 1.0, 2.0);
    };
    assert_eq!(find(&twice), only(Code::TextOverlap));
    let pale = |bench: &mut Bench| {
        let mut content = good_title("white on white");
        content.background = None;
        bench.title(content, 0.5, 2.0);
    };
    assert_eq!(find(&pale), only(Code::TextLowContrast));
    let cues = |bench: &mut Bench| {
        let style = CaptionStyle {
            size: 16.0,
            outline_color: Some(Rgba::BLACK),
            ..CaptionStyle::default()
        };
        let mut cues = [(0.5, 2.0, "first"), (1.5, 3.0, "second")]
            .map(|(from, to, text)| Cue::new(at(from), at(to), text));
        cues.iter_mut()
            .for_each(|cue| cue.style = Some(style.clone()));
        let replace = true;
        bench.apply(Operation::ImportCaptions {
            cues: cues.to_vec(),
            replace,
        });
    };
    assert_eq!(find(&cues), only(Code::CaptionsOverlap));
}

#[test]
fn what_was_asked_for_is_compared() {
    let mut bench = Bench::new();
    let media = bench.footage();
    let main = bench.main();
    bench.place(main, media, 0.0, 0.0, 8.0);
    let report = bench.check(Target {
        duration: Some(at(15.0)),
        shape: Some((9, 16)),
        frame_rate: Some(25.0),
        loudness_lufs: None,
    });
    let expected = [Code::WrongLength, Code::WrongShape, Code::WrongFrameRate];
    assert_eq!(codes(&report), BTreeSet::from(expected));
    // Without being told, it goes by the brief of the project.
    let brief = BriefChange {
        length: Some(at(30.0)),
        aspect: Some(Some(AspectPreset::Square1x1)),
        ..BriefChange::default()
    };
    bench.state.set_brief(brief, Who::User).unwrap();
    let expected = [Code::WrongLength, Code::WrongShape];
    assert_eq!(bench.codes(), BTreeSet::from(expected));
    // The pace of the file itself, to compare with.
    let check = bench.state.check(Target::default(), Some(media)).unwrap();
    let reference = check.run(&CancelToken::new()).unwrap().reference.unwrap();
    assert_eq!((reference.cuts, reference.duration), (3, at(8.0)));
    assert!(bench.state.check(Target::default(), Some(Id(999))).is_err());
    assert!(bench.check(Target::default()).reference.is_none());
    // The brief can name one for every check.
    let like = |media| BriefChange {
        reference: Some(Some(media)),
        ..BriefChange::default()
    };
    assert!(bench.state.set_brief(like(Id(999)), Who::User).is_err());
    bench.state.set_brief(like(media), Who::User).unwrap();
    let report = bench.check(Target::default());
    assert_eq!(report.reference, Some(reference));
}

#[test]
fn checking_changes_nothing_and_can_be_stopped() {
    let mut bench = Bench::new();
    assert!(
        bench.state.check(Target::default(), None).is_err(),
        "there is nothing to check"
    );
    let media = bench.footage();
    let main = bench.main();
    bench.place(main, media, 0.0, 0.0, 8.0);
    let before = (bench.state.revision(), bench.state.project().clone());
    let check = bench.state.check(Target::default(), None).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(check.run(&cancel).unwrap_err().is_cancelled());
    check.run(&CancelToken::new()).unwrap();
    assert_eq!(
        (bench.state.revision(), bench.state.project().clone()),
        before
    );
}

/// Every code can be told: it has a place in the list, a weight and a hint.
#[test]
fn a_person_starts_a_check_and_it_ends_with_the_project() {
    let shown = |state: &EditorState| -> serde_json::Value {
        serde_json::from_str(&state.check_json()).unwrap()
    };
    let mut bench = Bench::new();
    assert!(
        bench.state.start_check().is_err(),
        "there is nothing to check"
    );
    assert_eq!(shown(&bench.state)["state"], "idle");
    let media = bench.footage();
    let main = bench.main();
    bench.apply(Operation::SetMagnet { on: false });
    bench.place(main, media, 1.0, 0.0, 2.0);
    let wait = |state: &mut EditorState| {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while shown(state)["state"] == "running" {
            assert!(std::time::Instant::now() < limit, "the check never ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
            state.poll();
        }
    };
    // The second one takes the place of the first.
    bench.state.start_check().unwrap();
    bench.state.start_check().unwrap();
    assert_eq!(shown(&bench.state)["state"], "running");
    wait(&mut bench.state);
    let report = shown(&bench.state)["report"].clone();
    assert_eq!(report["findings"][0]["code"], "gap");
    assert_eq!(report["findings"][0]["from"], 0);
    assert_eq!(report["revision"], bench.state.revision());

    bench.state.start_check().unwrap();
    bench
        .state
        .new_project("Q", WIDTH, HEIGHT, FrameRate::FPS_30, None, true)
        .unwrap();
    assert_eq!(shown(&bench.state)["state"], "idle");
    // What the stopped one still sends is not shown.
    std::thread::sleep(std::time::Duration::from_millis(100));
    bench.state.poll();
    assert_eq!(shown(&bench.state)["state"], "idle");
}

#[test]
fn every_code_is_listed_once() {
    let listed = BTreeSet::from(Code::ALL);
    assert_eq!(listed.len(), Code::ALL.len());
    assert!(Code::ALL.iter().all(|code| !code.fix().is_empty()));
}

fn only(code: Code) -> BTreeSet<Code> {
    BTreeSet::from([code])
}

fn drawing(nodes: Vec<Node>) -> Graphic {
    Graphic {
        nodes,
        ..Graphic::new(f64::from(WIDTH), f64::from(HEIGHT))
    }
}

fn words(name: &str, text: &str, x: f64, y: f64) -> Node {
    let content = TextContent {
        size: 16.0,
        ..TextContent::new(text)
    };
    Node {
        name: name.to_owned(),
        x,
        y,
        ..Node::text(content)
    }
}

fn dot(name: &str, x: f64, y: f64) -> Node {
    Node {
        name: name.to_owned(),
        ..Node::new(NodeKind::Ellipse {}).at(x, y, 20.0, 20.0)
    }
}

impl Bench {
    /// A graphic of five seconds on a dark picture, moved by what `moves` makes for its nodes.
    fn graphic(&mut self, nodes: Vec<Node>, moves: impl Fn(&[Id]) -> Vec<Animation>) -> Id {
        let media = self.footage();
        let main = self.main();
        self.place(main, media, 0.0, 0.0, 5.0);
        let track = self.track(TrackKind::Overlay);
        let clip = self.apply(Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(drawing(nodes))),
            start: at(0.0),
            duration: at(5.0),
            trim_in: Ticks::ZERO,
        });
        let ClipKind::Graphic(graphic) = &self.state.project().clip(clip).unwrap().kind else {
            panic!("no graphic");
        };
        let ids: Vec<Id> = graphic.nodes.iter().map(|node| node.id).collect();
        let animations = moves(&ids);
        if !animations.is_empty() {
            self.state
                .apply(Operation::AddAnimations { clip, animations })
                .unwrap();
        }
        clip
    }
}

fn moving(node: Id, preset: &str, slot: AnimationSlot, delay: f64) -> Animation {
    Animation {
        node: Some(node),
        delay: at(delay),
        ..Animation::new(preset, slot, at(0.5))
    }
}

/// The findings about graphics; the footage below them has its own.
fn about_graphics(bench: &Bench) -> BTreeSet<Code> {
    let of = [
        Code::TextCutOff,
        Code::TextTooSmall,
        Code::TextTooBrief,
        Code::TextOverlap,
        Code::LeavesPicture,
        Code::PartsCollide,
        Code::EndsElsewhere,
        Code::TooMuchAtOnce,
        Code::AlmostTogether,
        Code::StopsDead,
    ];
    let found = bench.codes();
    of.into_iter().filter(|code| found.contains(code)).collect()
}

#[test]
fn texts_inside_of_graphics_are_checked_where_they_rest() {
    let mut fine = Bench::new();
    fine.graphic(vec![words("title", "Hello", 160.0, 60.0)], |ids| {
        // It flies in from outside, which is no mistake.
        vec![moving(ids[0], "slide_left", AnimationSlot::In, 0.0)]
    });
    assert_eq!(about_graphics(&fine), BTreeSet::new());

    let mut wrong = Bench::new();
    let tiny = Node {
        scale_x: 0.1,
        scale_y: 0.1,
        ..words("tiny", "Small print", 160.0, 100.0)
    };
    wrong.graphic(
        vec![
            words("over", "Hello", 160.0, 60.0),
            words("under", "Hello", 162.0, 62.0),
            words("edge", "A long line", 310.0, 140.0),
            tiny,
        ],
        |_| Vec::new(),
    );
    let expected = [Code::TextOverlap, Code::TextCutOff, Code::TextTooSmall];
    assert_eq!(about_graphics(&wrong), BTreeSet::from(expected));

    // Four of five seconds are its entrance.
    let mut brief = Bench::new();
    brief.graphic(
        vec![words("title", "Hello out there", 160.0, 60.0)],
        |ids| {
            vec![Animation {
                duration: at(4.8),
                ..moving(ids[0], "fade", AnimationSlot::In, 0.0)
            }]
        },
    );
    assert_eq!(about_graphics(&brief), only(Code::TextTooBrief));
}

#[test]
fn movement_that_goes_wrong_is_found_and_good_movement_is_not() {
    use AnimationSlot::{In, Loop, Out};
    let check = |nodes: Vec<Node>, moves: &dyn Fn(&[Id]) -> Vec<Animation>| {
        let mut bench = Bench::new();
        bench.graphic(nodes, moves);
        about_graphics(&bench)
    };
    let none = BTreeSet::new();
    let dots = |count: usize| -> Vec<Node> {
        let place = |n: usize| dot("dot", 20.0 + 40.0 * n as f64, 80.0);
        (0..count).map(place).collect()
    };

    // A loop that carries it out of the picture, and one that does not.
    let drift = |strength: f64| {
        check(vec![dot("ball", 20.0, 80.0)], &|ids| {
            let path = Some("M0 0 L-60 0".to_owned());
            vec![Animation {
                path,
                strength,
                ..moving(ids[0], "path", Loop, 0.0)
            }]
        })
    };
    assert_eq!(drift(1.0), only(Code::LeavesPicture));
    assert_eq!(drift(0.1), none);

    // Two lines whose ways cross.
    let cross = |delay: f64| {
        let nodes = vec![
            words("first", "Hello", 160.0, 40.0),
            words("second", "World", 160.0, 80.0),
        ];
        check(nodes, &|ids| {
            let path = Some("M0 40 L0 0".to_owned());
            vec![
                Animation {
                    path,
                    ..moving(ids[0], "path", In, delay)
                },
                moving(ids[1], "fade", In, 1.0),
            ]
        })
    };
    assert_eq!(cross(1.5), only(Code::PartsCollide));
    assert_eq!(cross(0.0), none);

    // Six at once; the same six one after the other.
    let row = |step: f64| {
        check(dots(6), &|ids| {
            let each = ids.iter().enumerate();
            let each = each.map(|(n, id)| moving(*id, "rise", In, n as f64 * step));
            each.collect()
        })
    };
    assert_eq!(row(0.0), only(Code::TooMuchAtOnce));
    assert_eq!(row(0.2), none);
    let spread = |time: f64| {
        check(dots(6), &|_| {
            vec![Animation {
                spread: Some(Spread {
                    over: Parts::Children,
                    time: at(time),
                    from: Default::default(),
                }),
                ..Animation::new("rise", In, at(0.5))
            }]
        })
    };
    assert_eq!(spread(0.0), only(Code::TooMuchAtOnce));
    assert_eq!(spread(1.0), none);

    // One frame apart; together; three in steps of one frame.
    let apart = |delays: &'static [f64]| {
        check(dots(delays.len()), &|ids| {
            let each = ids.iter().zip(delays);
            each.map(|(id, delay)| moving(*id, "rise", In, *delay))
                .collect()
        })
    };
    assert_eq!(apart(&[0.0, 1.0 / 30.0]), only(Code::AlmostTogether));
    assert_eq!(apart(&[0.0, 0.0]), none);
    assert_eq!(apart(&[0.0, 1.0 / 30.0, 2.0 / 30.0]), none);

    // An even speed until the end.
    let slide = |slot: AnimationSlot, ease: Option<Interpolation>| {
        check(dots(1), &|ids| {
            vec![Animation {
                ease,
                ..moving(ids[0], "slide_up", slot, 0.0)
            }]
        })
    };
    let even = Some(Interpolation::Linear);
    assert_eq!(slide(In, even), only(Code::StopsDead));
    assert_eq!(slide(In, None), none);
    assert_eq!(slide(Out, even), none, "it does not halt, it is gone");
}

#[test]
fn keyframes_have_to_pass_the_place_of_the_part() {
    let found = |end: [f64; 2]| {
        let mut bench = Bench::new();
        let clip = bench.graphic(vec![dot("ball", 100.0, 80.0)], |_| Vec::new());
        let ClipKind::Graphic(graphic) = &bench.state.project().clip(clip).unwrap().kind else {
            panic!("no graphic");
        };
        let property = reframe_core::property::PropertyPath::Node {
            node: graphic.nodes[0].id,
            property: NodeProperty::Position,
        };
        for (time, point) in [(0.0, [20.0, 80.0]), (1.0, end)] {
            bench
                .state
                .apply(Operation::SetKeyframe {
                    clip,
                    path: property.clone(),
                    time: at(time),
                    value: KeyValue::Point { point },
                    interpolation: Interpolation::EaseOut,
                })
                .unwrap();
        }
        about_graphics(&bench)
    };
    assert_eq!(found([100.0, 80.0]), BTreeSet::new());
    assert_eq!(found([60.0, 80.0]), only(Code::EndsElsewhere));
}

/// A poster drawn as SVG, as a still of its own.
fn poster(film: &mut Bench, svg: &str) -> Id {
    let graphic = reframe_vector::svg::read(svg.as_bytes()).unwrap().graphic;
    let still = reframe_core::still::Still::new("Poster", 1000, 1400, graphic);
    let still = Box::new(still);
    film.state.apply(Operation::AddStill { still }).unwrap();
    film.state.project().stills.last().unwrap().id
}

fn found(film: &Bench, still: Id) -> Vec<Code> {
    let check = film.state.check_still(still).unwrap();
    let report = check.run(&CancelToken::new()).unwrap();
    assert!(report.still.is_some());
    report.findings.iter().map(|finding| finding.code).collect()
}

const GROUND: &str = r##"<rect id="ground" width="1000" height="1400" fill="#102030"/>"##;
const TITLE: &str =
    r##"<text id="title" x="100" y="300" font-size="140" fill="#ffffff">Jazz</text>"##;

#[test]
fn a_design_is_looked_over_layer_by_layer() {
    let mut film = Bench::new();
    let words = r##"<text id="date" x="100" y="700" font-size="60" fill="#ffcc00">Friday</text>"##;
    let stripes: String = (0..50)
        .map(|i| {
            format!(
                r##"<rect x="{}" y="100" width="10" height="400" fill="#ffffff"/>"##,
                i * 20
            )
        })
        .collect();
    let fonts = ["Lora", "Oswald", "Inter"].map(|font| {
        format!(r##"<text x="100" y="{}" font-size="60" font-family="{font}" fill="#ffffff">Word</text>"##, 700 + font.len() * 90)
    });
    let cases: [(&str, String, Option<Code>); 7] = [
        ("clean", words.to_owned(), None),
        ("busy", format!("<g id=\"lines\">{stripes}</g>"), Some(Code::TextOnBusyPart)),
        (
            "covered",
            r##"<circle id="lost" cx="500" cy="900" r="50" fill="#ff0000"/><rect id="lid" x="400" y="800" width="200" height="200" fill="#336699"/>"##.to_owned(),
            Some(Code::LayerUnseen),
        ),
        (
            "nearly",
            r##"<rect id="a" x="300" y="600" width="200" height="100" fill="#ff0000"/><rect id="b" x="306" y="800" width="333" height="100" fill="#ff0000"/>"##.to_owned(),
            Some(Code::NearlyAligned),
        ),
        (
            "margins",
            r##"<rect id="a" x="20" y="600" width="300" height="100" fill="#ff0000"/><rect id="b" x="500" y="800" width="400" height="100" fill="#ff0000"/>"##.to_owned(),
            Some(Code::UnevenMargins),
        ),
        ("fonts", fonts.concat(), Some(Code::TooManyFonts)),
        (
            "faint",
            r##"<text id="date" x="100" y="700" font-size="60" fill="#182838">Friday</text>"##.to_owned(),
            Some(Code::TextLowContrast),
        ),
    ];
    for (name, more, wanted) in cases {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1400">{GROUND}{more}{TITLE}</svg>"#
        );
        let still = poster(&mut film, &svg);
        let codes = found(&film, still);
        match wanted {
            Some(code) => assert!(codes.contains(&code), "{name}: {codes:?}"),
            None => assert!(codes.is_empty(), "{name}: {codes:?}"),
        }
    }
    let error = film.state.check_still(Id(9999)).err().unwrap();
    assert!(error.to_string().contains("9999"));
}

#[test]
fn a_picture_that_is_too_small_and_one_with_a_fringe_are_told() {
    let mut film = Bench::new();
    let small = film.import("small.png", |file| {
        let picture = Frame::filled(100, 100, [200, 40, 40, 255]).unwrap();
        std::fs::write(file, reframe_media::encode_png(&picture).unwrap()).unwrap();
    });
    let cut = film.import("cut.png", |file| {
        let mut picture = Frame::new(400, 400).unwrap();
        for (x, y) in (0..400).flat_map(|y| (0..400).map(move |x| (x, y))) {
            let far = f64::from(x - 200).hypot(f64::from(y - 200));
            let alpha = ((165.0 - far) / 8.0).clamp(0.0, 1.0) * 255.0;
            let value = if far > 156.0 { 250 } else { 30 };
            if alpha > 0.0 {
                picture.set_pixel(x as u32, y as u32, [value, value, value, alpha as u8]);
            }
        }
        std::fs::write(file, reframe_media::encode_png(&picture).unwrap()).unwrap();
    });
    for (asset, code) in [(small, Code::PictureEnlarged), (cut, Code::CutoutFringe)] {
        let picture = Node::new(NodeKind::Image {
            asset,
            fit: Default::default(),
            corner_radius: 0.0,
        });
        let graphic = Graphic {
            nodes: vec![picture.at(300.0, 500.0, 400.0, 400.0)],
            ..Graphic::new(1000.0, 1400.0)
        };
        let still = Box::new(reframe_core::still::Still::new("One", 1000, 1400, graphic));
        film.state.apply(Operation::AddStill { still }).unwrap();
        let still = film.state.project().stills.last().unwrap().id;
        assert_eq!(found(&film, still), [code]);
    }
}
