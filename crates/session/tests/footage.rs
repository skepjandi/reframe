#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What is known about media files: found once, stored with the project, made again when a file is
//! another one, and never trusted when it was changed by somebody else.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reframe_core::{FrameRate, Id, TICKS_PER_SECOND, Ticks};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioCodec, AudioExport, CancelToken, Container, Encoder, ExportSettings, HwPolicy,
    RateControl, VideoCodec,
};
use reframe_session::audio_engine::silent_factory;
use reframe_session::footage::{Flaw, Known, Part, Picture, Sound};
use reframe_session::state::EditorState;
use reframe_session::strain::Strain;

const SECOND: i64 = TICKS_PER_SECOND;

/// A picture full of detail; another `seed` gives another one.
fn detailed(seed: u32, shift: u32) -> Frame {
    let mut frame = Frame::new(128, 72).unwrap();
    for y in 0..72 {
        for x in 0..128 {
            let (across, down): (u32, u32) = ((x + shift) / 8, y / 8);
            let cell = across.wrapping_mul(seed * 31 + 7) ^ down.wrapping_mul(seed * 17 + 3);
            let shade = (cell.wrapping_mul(2_654_435_761) >> 24) as u8;
            frame.set_pixel(
                x,
                y,
                [
                    shade,
                    (shade / 2).wrapping_add((seed % 4) as u8 * 40),
                    255 - shade,
                    255,
                ],
            );
        }
    }
    frame
}

/// Eight seconds at 30 pictures a second: a moving shot (0 to 2), another (2 to 4), black (4 to 5),
/// and one that stands still (5 to 8). A tone from 1 to 3.
fn write_video(path: &Path, seed: u32) {
    let mut settings =
        ExportSettings::new(128, 72, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
    settings.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 1));
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(12);
    let mut encoder = Encoder::create(path, &settings).unwrap();
    let sound = (0..8 * 48_000_u32).map(|n| {
        let on = (1..3).contains(&(n / 48_000));
        let phase = f64::from(n) * 440.0 * std::f64::consts::TAU / 48_000.0;
        if on { (phase.sin() * 0.4) as f32 } else { 0.0 }
    });
    let sound = Audio::from_interleaved(48_000, 1, sound.collect()).unwrap();
    encoder.push_audio(&sound).unwrap();
    for index in 0..240_u32 {
        let frame = match index {
            0..60 => detailed(seed, index),
            60..120 => detailed(seed + 1, index),
            120..150 => Frame::filled(128, 72, [0, 0, 0, 255]).unwrap(),
            _ => detailed(seed + 2, 0),
        };
        encoder.push_video(&frame, i64::from(index)).unwrap();
    }
    encoder.finish().unwrap();
}

struct Bench {
    dir: tempfile::TempDir,
    state: EditorState,
}

impl Bench {
    fn new() -> Bench {
        let dir = tempfile::tempdir().unwrap();
        let mut state = EditorState::with_audio(silent_factory());
        let project = dir.path().join("project");
        state
            .new_project("P", 128, 72, FrameRate::FPS_30, Some(&project), false)
            .unwrap();
        Bench { dir, state }
    }

    fn import(&mut self, name: &str, seed: u32) -> Id {
        let file = self.dir.path().join(name);
        write_video(&file, seed);
        self.state.import_media(&[file]).unwrap().imported[0]
    }

    fn get(&self, media: Id, part: Part) -> Known {
        let ask = self.state.footage().ask(media, part, None).unwrap();
        ask.wait(&CancelToken::new(), |_, _| ()).unwrap()
    }

    fn picture(&self, media: Id) -> Picture {
        Picture::clone(&self.get(media, Part::Picture).picture.unwrap())
    }

    fn sound(&self, media: Id) -> Sound {
        Sound::clone(&self.get(media, Part::Sound).sound.unwrap())
    }

    fn index(&self) -> PathBuf {
        self.dir.path().join("project/cache/index")
    }

    /// The stored file whose name holds `part`.
    fn stored(&self, part: &str) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.index()).unwrap().flatten();
        let paths = entries.map(|entry| entry.path());
        let mut found: Vec<PathBuf> = paths
            .filter(|path| path.file_name().unwrap().to_str().unwrap().contains(part))
            .collect();
        found.sort();
        found
    }

    /// Closes the project and opens it again.
    fn reopen(&mut self) {
        self.state.save_project().unwrap();
        self.state = EditorState::with_audio(silent_factory());
        self.state
            .open_project(&self.dir.path().join("project"), false)
            .unwrap();
        self.state.footage().read_all(&CancelToken::new()).unwrap();
    }
}

fn change(path: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains(from), "{from} is not in {text}");
    fs::write(path, text.replacen(from, to, 1)).unwrap();
}

#[test]
fn shots_and_sound_are_found_with_their_flaws() {
    let mut bench = Bench::new();
    let video = bench.import("a.mp4", 1);
    let picture = bench.picture(video);
    let spans: Vec<(i64, i64)> = picture.shots.iter().map(|s| (s.from.0, s.to.0)).collect();
    let expected = [(0, 2), (2, 4), (4, 5), (5, 8)].map(|(a, b)| (a * SECOND, b * SECOND));
    assert_eq!(spans, expected);
    let flaws: Vec<&[Flaw]> = picture
        .shots
        .iter()
        .map(|shot| shot.flaws.as_slice())
        .collect();
    assert_eq!(flaws, [&[][..], &[], &[Flaw::Black], &[Flaw::Frozen]]);
    let faults = picture.faults.iter();
    let faults: Vec<_> = faults
        .map(|fault| (fault.flaw, fault.from.0, fault.to.0))
        .collect();
    let expected = [(Flaw::Black, 4, 5), (Flaw::Frozen, 5, 8)];
    assert_eq!(
        faults,
        expected.map(|(flaw, from, to)| (flaw, from * SECOND, to * SECOND))
    );
    for (number, shot) in picture.shots.iter().enumerate() {
        let middle = (shot.from.0 + shot.to.0) / 2;
        assert!((shot.at.0 - middle).abs() < SECOND / 2, "{shot:?}");
        assert!(bench.state.footage().shot_picture(video, number).is_some());
    }
    let sound = bench.sound(video);
    assert_eq!(sound.speech.len(), 1, "{:?}", sound.speech);
    assert!((sound.speech[0].0.as_secs_f64() - 1.0).abs() < 0.15);
    assert!(sound.loudness_lufs.unwrap() < 0.0);
}

#[test]
fn what_was_found_is_read_and_not_made_again() {
    let mut bench = Bench::new();
    let video = bench.import("a.mp4", 1);
    let (sound, picture) = (bench.sound(video), bench.picture(video));
    // A mark that measuring would never give.
    let peak = sound.true_peak_dbtp.unwrap();
    change(&bench.stored("sound")[0], &peak.to_string(), "-77.5");
    bench.reopen();
    let known = bench.state.footage().known(video);
    assert_eq!(known.sound.unwrap().true_peak_dbtp, Some(-77.5));
    assert_eq!(*known.picture.unwrap(), picture);

    // The copy of a project brings along what is known.
    let copy = bench.dir.path().join("copy");
    bench.state.save_project_as(Some(&copy)).unwrap();
    bench.state.footage().read_all(&CancelToken::new()).unwrap();
    let known = bench.state.footage().known(video);
    assert_eq!(known.sound.unwrap().true_peak_dbtp, Some(-77.5));

    // All of it can be deleted.
    fs::remove_dir_all(copy.join("cache")).unwrap();
    bench.state = EditorState::with_audio(silent_factory());
    bench.state.open_project(&copy, false).unwrap();
    assert!(bench.state.footage().known(video).sound.is_none());
    assert_eq!(bench.sound(video), sound);
}

#[test]
fn a_replaced_file_loses_its_own_entry_only() {
    let mut bench = Bench::new();
    let (one, two) = (bench.import("a.mp4", 1), bench.import("b.mp4", 5));
    bench.sound(one);
    bench.sound(two);
    let file = bench.state.asset_info(one).unwrap().path.clone();
    let file = bench.dir.path().join("project").join(file);
    fs::remove_file(&file).unwrap();
    write_video(&file, 9);
    let index = bench.state.footage();
    assert!(index.known(one).sound.is_none());
    assert!(index.known(two).sound.is_some());
    bench.sound(one);
    assert_eq!(
        bench.stored("sound").len(),
        3,
        "the old entry can come back"
    );
}

#[test]
fn a_changed_or_linked_index_is_not_believed() {
    let mut bench = Bench::new();
    let video = bench.import("a.mp4", 1);
    let (sound, picture) = (bench.sound(video), bench.picture(video));
    let (at_sound, at_picture) = (&bench.stored("sound")[0], &bench.stored("picture")[0]);
    let good = fs::read(at_picture).unwrap();
    let first = format!("\"to\":{}", 2 * SECOND);
    for (from, to) in [
        (first.as_str(), "\"to\":-5"),
        (first.as_str(), "\"to\":9223372036854775807"),
        ("{", "[{"),
        ("\"complete\"", "\"run\":\"x\",\"complete\""),
    ] {
        fs::write(at_picture, &good).unwrap();
        change(at_picture, from, to);
        bench.reopen();
        assert!(bench.state.footage().known(video).picture.is_none(), "{to}");
        assert_eq!(*bench.state.footage().known(video).sound.unwrap(), sound);
    }
    assert_eq!(bench.picture(video), picture);
    assert!(fs::metadata(at_sound).unwrap().len() < 10_000);

    // Nothing is written through a link out of the project.
    #[cfg(unix)]
    {
        let outside = bench.dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let cache = bench.dir.path().join("project/cache");
        fs::remove_dir_all(&cache).unwrap();
        std::os::unix::fs::symlink(&outside, &cache).unwrap();
        bench.reopen();
        assert_eq!(bench.sound(video), sound);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
}

#[test]
fn a_search_goes_on_where_it_stopped() {
    let mut bench = Bench::new();
    let video = bench.import("a.mp4", 1);
    let whole = bench.picture(video);
    // As if the app was closed after two shots. A mark shows that they are kept.
    let kept = Picture {
        shots: whole.shots[..2].to_vec(),
        faults: Vec::new(),
        complete: false,
    };
    let mut marked = kept.clone();
    marked.shots[0].flaws = vec![Flaw::Dark];
    let file = &bench.stored("picture")[0];
    fs::write(file, serde_json::to_vec(&marked).unwrap()).unwrap();
    bench.reopen();
    assert!(bench.state.footage().known(video).picture.is_none());
    let picture = bench.picture(video);
    assert_eq!(picture.shots[0].flaws, [Flaw::Dark]);
    assert_eq!(picture.shots[2..], whole.shots[2..]);
    assert!(picture.complete);
}

#[test]
fn the_background_waits_for_the_editor_and_gives_way() {
    let mut bench = Bench::new();
    let video = bench.import("a.mp4", 1);
    bench.state.poll();
    let index = bench.state.footage();
    assert!(
        index.progress().is_none(),
        "nothing runs unless it is wanted"
    );
    // A warm phone rests.
    bench.state.set_strain(Strain::Warm);
    bench.state.set_index_ahead(true);
    std::thread::sleep(Duration::from_millis(200));
    assert!(index.progress().is_none());
    assert!(index.known(video).sound.is_none());
    bench.state.set_strain(Strain::Calm);
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        bench.state.poll();
        let known = index.known(video);
        if known.sound.is_some() && known.picture.is_some() {
            // The speech model is not installed, so that part is left out.
            assert!(known.speech.is_none());
            break;
        }
        assert!(Instant::now() < limit, "the background never finishes");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Removing a file ends what was asked about it.
    let ask = index.ask(video, Part::Sound, None).unwrap();
    bench
        .state
        .invoke_json("remove_asset", &format!("{{\"asset\":{}}}", video.0));
    assert!(ask.wait(&CancelToken::new(), |_, _| ()).is_err());
    assert!(index.ask(video, Part::Sound, None).is_err());
}

#[test]
fn waiting_can_be_given_up() {
    let mut bench = Bench::new();
    let video = bench.import("a.mp4", 1);
    let cancel = CancelToken::new();
    cancel.cancel();
    let ask = bench
        .state
        .footage()
        .ask(video, Part::Picture, None)
        .unwrap();
    assert!(ask.wait(&cancel, |_, _| ()).unwrap_err().is_cancelled());
    drop(ask);
    // Asked again, it is found all the same.
    assert_eq!(bench.picture(video).shots.len(), 4);
    let nothing = Ticks::ZERO;
    assert!(bench.sound(video).pauses(nothing).len() >= 2);
}
