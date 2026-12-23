//! Editor benchmarks for the app layer: time to first sound, edit latency during playback,
//! timeline JSON, operation apply, import and memory.
//!
//! Run through `cargo xtask bench`, or directly (Qt must be installed):
//! `QMAKE=/opt/homebrew/bin/qmake cargo run -p reframe-app --example bench -- [--quick] [--case NAME]`
//!
//! Prints one JSON object on stdout: `{"cases":[{"name","unit","samples","extra"}]}`. Media is
//! generated under `.cache/bench/app/` and deleted after each case.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use reframe_audio::playback::backend::{DeviceConfig, OutputBackend, OutputCallback};
use reframe_core::Operation;
use reframe_core::clip::ClipKind;
use reframe_core::project::Id;
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::{Container, Encoder, ExportSettings, HwPolicy, VideoCodec};
use reframe_session::audio_engine::{BackendFactory, default_factory, silent_factory};
use reframe_session::state::EditorState;

type BenchResult<T> = Result<T, Box<dyn Error>>;

/// Every case, in run order. `--case` takes one of these names.
const CASES: &[&str] = &[
    "play-first-sound-1min",
    "play-first-sound-10min",
    "play-first-sound-60min",
    "edit-during-playback",
    "timeline-json-50",
    "timeline-json-500",
    "apply-2000-clips",
    "import-4k-file",
    "memory-20-files",
];

const FPS: u32 = 30;
const MEDIA: &str = "media";
const FHD: (u32, u32) = (1920, 1080);
const UHD: (u32, u32) = (3840, 2160);

/// One case's raw result. `samples` are in `unit`; `extra` holds side figures.
struct Case {
    name: &'static str,
    unit: &'static str,
    samples: Vec<f64>,
    extra: Vec<(&'static str, f64)>,
}

fn main() -> BenchResult<()> {
    let mut quick = false;
    let mut only: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => quick = true,
            "--case" => only = Some(args.next().ok_or("--case needs a case name")?),
            other => return Err(format!("unknown argument `{other}`").into()),
        }
    }
    if let Some(name) = &only
        && !CASES.contains(&name.as_str())
    {
        return Err(format!("unknown case `{name}`; cases: {}", CASES.join(", ")).into());
    }

    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.cache/bench/app");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base)?;
    let mut cases = Vec::new();
    for &name in CASES {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        eprintln!("bench: {name}");
        let dir = base.join(name);
        fs::create_dir_all(dir.join(MEDIA))?;
        cases.push(run(name, &dir, quick)?);
        fs::remove_dir_all(&dir)?;
    }
    fs::remove_dir_all(&base)?;
    print!("{}", to_json(&cases));
    Ok(())
}

fn run(name: &'static str, dir: &Path, quick: bool) -> BenchResult<Case> {
    match name {
        "play-first-sound-1min" => play_first_sound(name, dir, 1, quick),
        "play-first-sound-10min" => play_first_sound(name, dir, 10, quick),
        "play-first-sound-60min" => play_first_sound(name, dir, 60, quick),
        "edit-during-playback" => edit_during_playback(name, dir, quick),
        "timeline-json-50" => timeline_json(name, dir, 50, quick),
        "timeline-json-500" => timeline_json(name, dir, 500, quick),
        "apply-2000-clips" => apply_many(name, dir, 2000),
        "import-4k-file" => import_4k(name, dir, quick),
        "memory-20-files" => memory_many(name, dir, 20),
        _ => Err(format!("unknown case `{name}`").into()),
    }
}

fn pick<T>(quick: bool, full: T, few: T) -> T {
    if quick { few } else { full }
}

fn fps() -> BenchResult<FrameRate> {
    Ok(FrameRate::new(FPS, 1)?)
}

fn span(secs: u32) -> Ticks {
    Ticks(i64::from(secs) * TICKS_PER_SECOND)
}

/// A picture that changes slowly with `n`, so the H.264 file stays small and decodes like real
/// footage rather than noise.
fn picture(w: u32, h: u32, n: u32) -> BenchResult<Frame> {
    let mut frame = Frame::new(w, h)?;
    for (i, px) in frame
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let i = i as u32;
        let (x, y) = (i % w, i / w);
        px[0] = ((x * 255 / w + n) % 256) as u8;
        px[1] = (y * 255 / h) as u8;
        px[2] = ((x + y + 4 * n) % 256) as u8;
        px[3] = 255;
    }
    Ok(frame)
}

/// Writes an H.264 MP4 of `secs` seconds at the bench frame rate.
fn write_clip(path: &Path, w: u32, h: u32, secs: u32) -> BenchResult<()> {
    let mut settings = ExportSettings::new(w, h, fps()?, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Auto;
    let mut encoder = Encoder::create(path, &settings)?;
    for n in 0..secs * FPS {
        encoder.push_video(&picture(w, h, n)?, i64::from(n))?;
    }
    encoder.finish()?;
    Ok(())
}

/// Writes a clip under the case's media folder and returns its path.
fn make_clip(dir: &Path, file: &str, (w, h): (u32, u32), secs: u32) -> BenchResult<PathBuf> {
    let path = dir.join(MEDIA).join(file);
    write_clip(&path, w, h, secs)?;
    Ok(path)
}

/// A saved 1080p project in `dir/project`, so media can be imported.
fn new_state(dir: &Path, factory: BackendFactory) -> BenchResult<EditorState> {
    let mut state = EditorState::with_audio(factory);
    state.new_project(
        "bench",
        FHD.0,
        FHD.1,
        fps()?,
        Some(&dir.join("project")),
        true,
    )?;
    Ok(state)
}

/// Imports one file and returns the new asset's id.
fn import(state: &mut EditorState, path: PathBuf) -> BenchResult<Id> {
    let report = state.import_media(&[path])?;
    let id = report
        .imported
        .first()
        .copied()
        .ok_or_else(|| format!("import refused: {:?}", report.failed))?;
    Ok(id)
}

fn add_clip(state: &mut EditorState, asset: Id, start: Ticks, duration: Ticks) -> BenchResult<()> {
    let track = state.project().timeline.main.id;
    state.apply(Operation::AddClip {
        track,
        kind: ClipKind::Media { asset },
        start,
        duration,
        trim_in: Ticks(0),
    })?;
    Ok(())
}

/// Puts `count` back-to-back 10 s clips of `asset` on the main track.
fn tile(state: &mut EditorState, asset: Id, count: u32) -> BenchResult<()> {
    for i in 0..count {
        add_clip(state, asset, Ticks(span(10).0 * i64::from(i)), span(10))?;
    }
    Ok(())
}

/// Flips the magnet setting. Every `apply` advances the revision, so this forces the next play
/// to rebuild the audio mix.
fn bump(state: &mut EditorState) -> BenchResult<()> {
    let on = !state.project().timeline.magnet;
    state.apply(Operation::SetMagnet { on })?;
    Ok(())
}

static CLOCK: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Nanoseconds since the first call, from a monotonic clock. Safe to call from the audio thread.
fn now_ns() -> u64 {
    let base = &*CLOCK;
    u64::try_from(base.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Set by `play`, cleared by the first audio callback, which stores its time.
#[derive(Default)]
struct Probe {
    armed: AtomicBool,
    fired_ns: AtomicU64,
}

/// Wraps a real output backend and records when its first callback runs.
struct Timed {
    inner: Box<dyn OutputBackend>,
    probe: Arc<Probe>,
}

impl OutputBackend for Timed {
    fn config(&self) -> DeviceConfig {
        self.inner.config()
    }

    fn start(&mut self, mut callback: OutputCallback) -> reframe_audio::error::Result<()> {
        let probe = Arc::clone(&self.probe);
        self.inner.start(Box::new(move |out: &mut [f32]| {
            if probe.armed.swap(false, Ordering::AcqRel) {
                probe.fired_ns.store(now_ns(), Ordering::Release);
            }
            callback(out);
        }))
    }

    fn stop(&mut self) {
        self.inner.stop();
    }
}

/// The default output path (the sound device when it opens) with first-callback timing.
fn timed_factory(probe: Arc<Probe>) -> BackendFactory {
    let inner = default_factory();
    Arc::new(move |rate, channels| {
        let backend = inner(rate, channels)?;
        Ok(Box::new(Timed {
            inner: backend,
            probe: Arc::clone(&probe),
        }) as Box<dyn OutputBackend>)
    })
}

/// Milliseconds from `play()` to the first audio callback, on a timeline of `minutes` minutes.
fn play_first_sound(
    name: &'static str,
    dir: &Path,
    minutes: u32,
    quick: bool,
) -> BenchResult<Case> {
    let probe = Arc::new(Probe::default());
    let mut state = new_state(dir, timed_factory(Arc::clone(&probe)))?;
    let asset = import(&mut state, make_clip(dir, "clip.mp4", FHD, 10)?)?;
    tile(&mut state, asset, minutes * 6)?;
    let mut samples = Vec::new();
    for _ in 0..pick(quick, 10, 3) {
        samples.push(first_sound_ms(&mut state, &probe)?);
    }
    let extra = vec![
        ("clips", f64::from(minutes * 6)),
        ("duration_min", f64::from(minutes)),
        ("rss_mib", rss_mib()?),
    ];
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra,
    })
}

fn first_sound_ms(state: &mut EditorState, probe: &Probe) -> BenchResult<f64> {
    state.pause();
    state.seek(Ticks(0))?;
    bump(state)?;
    probe.fired_ns.store(0, Ordering::Release);
    probe.armed.store(true, Ordering::Release);
    let started = now_ns();
    state.play()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while probe.armed.load(Ordering::Acquire) {
        if Instant::now() > deadline {
            state.pause();
            return Err("no audio callback within 30 s".into());
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    let fired = probe.fired_ns.load(Ordering::Acquire);
    state.pause();
    Ok(fired.saturating_sub(started) as f64 / 1_000_000.0)
}

/// Milliseconds per `apply` while a 10-minute timeline plays.
fn edit_during_playback(name: &'static str, dir: &Path, quick: bool) -> BenchResult<Case> {
    let mut state = new_state(dir, default_factory())?;
    let asset = import(&mut state, make_clip(dir, "clip.mp4", FHD, 1)?)?;
    tile(&mut state, asset, 60)?;
    state.play()?;
    let mut samples = Vec::new();
    for _ in 0..pick(quick, 40, 10) {
        let started = Instant::now();
        bump(&mut state)?;
        samples.push(started.elapsed().as_secs_f64() * 1_000.0);
    }
    state.pause();
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: vec![("clips", 60.0)],
    })
}

/// Milliseconds per `timeline_json()` call on a timeline of `count` clips.
fn timeline_json(name: &'static str, dir: &Path, count: u32, quick: bool) -> BenchResult<Case> {
    let mut state = new_state(dir, silent_factory())?;
    let asset = import(&mut state, make_clip(dir, "clip.mp4", FHD, 1)?)?;
    tile(&mut state, asset, count)?;
    let mut samples = Vec::new();
    let mut bytes = 0;
    for _ in 0..pick(quick, 20, 5) {
        let started = Instant::now();
        let json = state.timeline_json();
        samples.push(started.elapsed().as_secs_f64() * 1_000.0);
        bytes = json.len();
    }
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: vec![("clips", f64::from(count)), ("json_bytes", bytes as f64)],
    })
}

/// Milliseconds per `apply(AddClip)` for the last 100 of `count` appended clips.
fn apply_many(name: &'static str, dir: &Path, count: u32) -> BenchResult<Case> {
    let mut state = new_state(dir, silent_factory())?;
    let asset = import(&mut state, make_clip(dir, "clip.mp4", FHD, 1)?)?;
    let mut samples = Vec::new();
    for i in 0..count {
        let start = Ticks(span(10).0 * i64::from(i));
        let started = Instant::now();
        add_clip(&mut state, asset, start, span(10))?;
        if i >= count - 100 {
            samples.push(started.elapsed().as_secs_f64() * 1_000.0);
        }
    }
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: vec![("clips", f64::from(count))],
    })
}

/// Milliseconds per import of one 4K 4 s file into a saved project (copy, probe and index).
/// Poster and waveform jobs run on the background worker and are not in the figure.
fn import_4k(name: &'static str, dir: &Path, quick: bool) -> BenchResult<Case> {
    let path = make_clip(dir, "uhd.mp4", UHD, 4)?;
    let file_mib = fs::metadata(&path)?.len() as f64 / 1_048_576.0;
    let mut state = new_state(dir, silent_factory())?;
    let mut samples = Vec::new();
    for _ in 0..pick(quick, 5, 2) {
        let started = Instant::now();
        state.import_media(std::slice::from_ref(&path))?;
        samples.push(started.elapsed().as_secs_f64() * 1_000.0);
    }
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: vec![("file_mib", file_mib)],
    })
}

/// Resident memory after importing `count` one-second 1080p files and placing each on the main
/// track. Layers are not stacked, so this measures the project index, not decoding.
fn memory_many(name: &'static str, dir: &Path, count: u32) -> BenchResult<Case> {
    let mut state = new_state(dir, silent_factory())?;
    let mut paths = Vec::new();
    for i in 0..count {
        paths.push(make_clip(dir, &format!("clip{i}.mp4"), FHD, 1)?);
    }
    let before = rss_mib()?;
    let started = Instant::now();
    let mut assets = Vec::new();
    for path in paths {
        assets.push(import(&mut state, path)?);
    }
    let import_ms = started.elapsed().as_secs_f64() * 1_000.0;
    for (i, asset) in assets.into_iter().enumerate() {
        let i = u32::try_from(i)?;
        add_clip(&mut state, asset, Ticks(span(10).0 * i64::from(i)), span(1))?;
    }
    Ok(Case {
        name,
        unit: "MiB",
        samples: vec![rss_mib()?],
        extra: vec![
            ("files", f64::from(count)),
            ("rss_before_mib", before),
            ("import_ms", import_ms),
        ],
    })
}

/// Resident memory of this process, in MiB, from `ps`.
fn rss_mib() -> BenchResult<f64> {
    let out = Command::new("ps")
        .args(["-o", "rss="])
        .arg("-p")
        .arg(std::process::id().to_string())
        .output()?;
    let kib: f64 = String::from_utf8(out.stdout)?.trim().parse()?;
    Ok(kib / 1024.0)
}

fn to_json(cases: &[Case]) -> String {
    let mut out = String::from("{\"cases\":[");
    for (i, case) in cases.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"name\":\"{}\",\"unit\":\"{}\",\"samples\":[",
            case.name, case.unit
        );
        for (j, sample) in case.samples.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            let _ = write!(out, "{sample:.4}");
        }
        out.push_str("],\"extra\":{");
        for (j, (key, value)) in case.extra.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{key}\":{value:.4}");
        }
        out.push_str("}}");
    }
    out.push_str("]}");
    out
}
