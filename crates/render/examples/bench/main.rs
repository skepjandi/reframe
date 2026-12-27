//! Render and export timings for `cargo xtask bench`.
//!
//! Run it through xtask (`cargo xtask bench --case frame-next-1080p --quick`), or directly:
//! `cargo run --release -p reframe-render --example bench -- --quick`.
//!
//! Prints one JSON document on stdout with each case's raw samples and counters; progress goes to
//! stderr. Media is generated under `.cache/bench/render/` at the repository root and removed
//! after each case. This example computes no statistics: xtask turns the samples into the table.
//! Playback-style cases decode with `HwPolicy::Auto`, the policy the app uses.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::device::{Device, Screen};
use reframe_core::graphic::{Graphic, Node, NodeKind, NodeProperty, Paint};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::page::Page;
use reframe_core::project::{Asset, AssetKind, Id, Project, Track};
use reframe_core::property::PropertyPath;
use reframe_core::text::{Shadow, TextContent};
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_core::{
    Canvas, ColorBlending, ColorPrecision, ColorRange, ColorSettings, Operation, Rgba, apply,
};
use reframe_frame::Frame;
use reframe_media::{CancelToken, Container, Encoder, ExportSettings, HwPolicy, VideoCodec};
use reframe_render::{ExportRequest, Preset, RenderCounters, RenderOptions, Renderer, export};

type BenchResult<T> = Result<T, Box<dyn Error>>;

/// Every case, in run order. `--case` takes one of these names.
const CASES: &[&str] = &[
    "frame-next-1080p",
    "frame-next-4k",
    "frame-next-4k-hdr",
    "seek-random-1080p",
    "seek-random-4k",
    "layers-1",
    "layers-2",
    "layers-3",
    "layers-2-same-file",
    "layers-3-text",
    "layers-3-text-high",
    "layers-3-text-light",
    "layers-3-text-hdr",
    "graphic-title",
    "graphic-chart-500",
    "graphic-blurred-background",
    "graphic-device",
    "page-title",
    "preview-100",
    "preview-50",
    "preview-25",
    "preview-50-4k",
    "export-1080p30",
    "export-4k30",
    "export-4k60",
    "export-1080p30-layers-3",
    "export-1080p30-layers-6",
    "export-4k30-layers-3",
    "export-4k30-layers-6",
    "open-20-files",
];

const FPS: u32 = 30;
const FPS_60: u32 = 60;
const MEDIA: &str = "media";
const FHD: (u32, u32) = (1920, 1080);
const UHD: (u32, u32) = (3840, 2160);

const NORMAL: ColorSettings = ColorSettings {
    range: ColorRange::Normal,
    precision: ColorPrecision::Standard,
    blending: ColorBlending::Classic,
};
const HIGH: ColorSettings = ColorSettings {
    precision: ColorPrecision::High,
    ..NORMAL
};
const LIGHT: ColorSettings = ColorSettings {
    blending: ColorBlending::Light,
    ..NORMAL
};
const HDR: ColorSettings = ColorSettings {
    range: ColorRange::Hdr,
    ..NORMAL
};

/// One case's raw result. `samples` are in `unit`; `extra` holds counters and side figures.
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

    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.cache/bench/render");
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
        "frame-next-1080p" => sequential(name, dir, FHD, 1.0, NORMAL, quick),
        "frame-next-4k" => sequential(name, dir, UHD, 1.0, NORMAL, quick),
        "frame-next-4k-hdr" => sequential(name, dir, UHD, 1.0, HDR, quick),
        "seek-random-1080p" => seek_random(name, dir, FHD, quick),
        "seek-random-4k" => seek_random(name, dir, UHD, quick),
        "layers-1" => layers(name, dir, 1, false, false, NORMAL, quick),
        "layers-2" => layers(name, dir, 2, false, false, NORMAL, quick),
        "layers-3" => layers(name, dir, 3, false, false, NORMAL, quick),
        "layers-2-same-file" => layers(name, dir, 2, true, false, NORMAL, quick),
        "layers-3-text" => layers(name, dir, 3, false, true, NORMAL, quick),
        "layers-3-text-high" => layers(name, dir, 3, false, true, HIGH, quick),
        "layers-3-text-light" => layers(name, dir, 3, false, true, LIGHT, quick),
        "layers-3-text-hdr" => layers(name, dir, 3, false, true, HDR, quick),
        "graphic-title" => graphic(name, dir, title(), quick),
        "graphic-chart-500" => graphic(name, dir, chart(), quick),
        "graphic-blurred-background" => graphic(name, dir, blurred_background(), quick),
        "graphic-device" => graphic(name, dir, device(), quick),
        "page-title" => page(name, dir, quick),
        "preview-100" => sequential(name, dir, FHD, 1.0, NORMAL, quick),
        "preview-50" => sequential(name, dir, FHD, 0.5, NORMAL, quick),
        "preview-25" => sequential(name, dir, FHD, 0.25, NORMAL, quick),
        "preview-50-4k" => sequential(name, dir, UHD, 0.5, NORMAL, quick),
        "export-1080p30" => export_case(name, dir, FHD, FPS, 1, quick),
        "export-4k30" => export_case(name, dir, UHD, FPS, 1, quick),
        "export-4k60" => export_case(name, dir, UHD, FPS_60, 1, quick),
        "export-1080p30-layers-3" => export_case(name, dir, FHD, FPS, 3, quick),
        "export-1080p30-layers-6" => export_case(name, dir, FHD, FPS, 6, quick),
        "export-4k30-layers-3" => export_case(name, dir, UHD, FPS, 3, quick),
        "export-4k30-layers-6" => export_case(name, dir, UHD, FPS, 6, quick),
        "open-20-files" => open_many(name, dir, 20),
        _ => Err(format!("unknown case `{name}`").into()),
    }
}

fn pick<T>(quick: bool, full: T, few: T) -> T {
    if quick { few } else { full }
}

fn fps(rate: u32) -> BenchResult<FrameRate> {
    Ok(FrameRate::new(rate, 1)?)
}

/// Ticks in one frame at the bench frame rate.
fn step() -> BenchResult<i64> {
    Ok(fps(FPS)?.ticks_per_frame().0)
}

/// Ticks in `secs` seconds.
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
fn write_clip(path: &Path, w: u32, h: u32, secs: u32, rate: u32) -> BenchResult<()> {
    let mut settings = ExportSettings::new(w, h, fps(rate)?, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Auto;
    let mut encoder = Encoder::create(path, &settings)?;
    for n in 0..secs * rate {
        encoder.push_video(&picture(w, h, n)?, i64::from(n))?;
    }
    encoder.finish()?;
    Ok(())
}

fn new_project(w: u32, h: u32, rate: u32) -> BenchResult<Project> {
    Ok(Project::new("bench", Canvas::new(w, h, fps(rate)?))?)
}

fn add_asset(project: &mut Project, file: &str) -> Id {
    let id = project.alloc_id();
    let path = format!("{MEDIA}/{file}");
    project.assets.push(Asset::new(id, AssetKind::Video, path));
    id
}

/// Puts a clip at the start of layer `layer` (0 is the main track, 1 the first overlay, ...).
fn place(project: &mut Project, layer: usize, asset: Id, duration: Ticks, trim_in: Ticks) {
    let id = project.alloc_id();
    let mut clip = Clip::media(id, asset, Ticks(0), duration, trim_in);
    // An opaque layer would hide the ones under it, and they would not be drawn.
    clip.opacity = if layer == 0 { 1.0 } else { 0.9 };
    place_clip(project, layer, clip);
}

/// Puts a title at the start of layer `layer`.
fn place_text(project: &mut Project, layer: usize, duration: Ticks) {
    let id = project.alloc_id();
    let content = Box::new(TextContent::new("Title"));
    place_clip(
        project,
        layer,
        Clip::new(id, ClipKind::Text(content), Ticks(0), duration, Ticks(0)),
    );
}

fn white(kind: NodeKind) -> Node {
    Node {
        fill: Some(Paint::solid(Rgba::WHITE)),
        ..Node::new(kind)
    }
}

fn words(text: &str, size: f64) -> Node {
    let mut content = TextContent::new(text);
    content.size = size;
    Node::text(content)
}

/// Two lines over a bar, moving in together.
fn title() -> Vec<Node> {
    let bar = NodeKind::Rectangle {
        corner_radius: 24.0,
    };
    let bar = Node {
        shadow: Some(Shadow {
            color: Rgba::BLACK,
            dx: 0.0,
            dy: 12.0,
            blur: 24.0,
        }),
        fill: Some(Paint::solid(Rgba::new(20, 30, 60, 255))),
        ..Node::new(bar)
    };
    let lines = [
        ("A title of a video", 96.0, 40.0),
        ("and its second line", 48.0, 180.0),
    ];
    let lines = lines.map(|(text, size, y)| words(text, size).at(0.0, y, 1200.0, 100.0));
    let children = [bar.at(0.0, 0.0, 1200.0, 300.0)].into_iter().chain(lines);
    vec![Node::group(children.collect()).at(360.0, 700.0, 1200.0, 300.0)]
}

/// 480 bars and 19 labels that stand still, and one line that moves over them.
fn chart() -> Vec<Node> {
    let line = NodeKind::Rectangle { corner_radius: 0.0 };
    let mut nodes: Vec<Node> = (0..480u32)
        .map(|i| {
            let height = 100.0 + f64::from(i * 37 % 700);
            let kind = NodeKind::Rectangle { corner_radius: 1.0 };
            white(kind).at(f64::from(i) * 4.0, 1000.0 - height, 3.0, height)
        })
        .collect();
    nodes.extend(
        (0..19u32)
            .map(|i| words(&format!("{i}0"), 24.0).at(f64::from(i) * 100.0, 1020.0, 100.0, 40.0)),
    );
    nodes.insert(0, white(line).at(0.0, 0.0, 4.0, 1080.0));
    nodes
}

/// Large soft shapes, one of them moving: the slowest scene of OpenDesigner.
fn blurred_background() -> Vec<Node> {
    (0..4u32)
        .map(|i| {
            let at = f64::from(i) * 400.0;
            Node {
                blur: 120.0,
                ..white(NodeKind::Ellipse {}).at(at, at / 2.0, 900.0, 700.0)
            }
        })
        .collect()
}

/// A phone, turned, with a group of words on its screen, as high as the frame.
fn device() -> Vec<Node> {
    let shown = Node {
        id: Id(1),
        ..Node::group(title()).at(0.0, 0.0, 600.0, 1300.0)
    };
    let phone = Device {
        turn: -28.0,
        tilt: 8.0,
        screen: Some(Screen::Node { node: Id(1) }),
        ..Device::default()
    };
    let phone = Node::new(NodeKind::Device(Box::new(phone)));
    vec![phone.at(0.0, 0.0, 1920.0, 1080.0), shown]
}

/// Playback-order frames of a graphic whose first node moves over a video-less canvas.
fn graphic(name: &'static str, dir: &Path, nodes: Vec<Node>, quick: bool) -> BenchResult<Case> {
    let mut project = new_project(FHD.0, FHD.1, FPS)?;
    let track = project.alloc_id();
    project.timeline.overlay.push(Track::new(track));
    let graphic = Graphic {
        nodes,
        ..Graphic::new(f64::from(FHD.0), f64::from(FHD.1))
    };
    let clip = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(graphic)),
        start: Ticks(0),
        duration: span(10),
        trim_in: Ticks(0),
    };
    let node = apply(&mut project, clip)?.created[1];
    let key = |time, x| Keyframe {
        time,
        value: KeyValue::Point { point: [x, 100.0] },
        interpolation: Interpolation::EaseInOut,
    };
    let track = KeyframeTrack::new(vec![key(Ticks(0), 0.0), key(span(10), 900.0)])?;
    let path = PropertyPath::Node {
        node,
        property: NodeProperty::Position,
    };
    let clips = &mut project.timeline.overlay[0].clips;
    clips[0].keyframes.insert(path, track);
    let renderer = open_renderer(dir, 1.0)?;
    let step = step()?;
    drop(renderer.render_frame(&project, Ticks(0))?);
    let frames = pick(quick, 120, 10);
    let times: Vec<Ticks> = (1..=frames).map(|k| Ticks(i64::from(k) * step)).collect();
    Ok(Case {
        name,
        unit: "ms",
        samples: time_frames(&renderer, &project, &times)?,
        extra: Vec::new(),
    })
}

/// A scene in HTML: a card with a shadow, and three lines of text that come in one after the other.
const PAGE: &str = "<meta name=\"size\" content=\"1920x1080\"><style>\
@keyframes in { from { opacity: 0; transform: translateY(60px) } }\
.card { position: absolute; left: 160px; top: 540px; width: 900px; padding: 48px; border-radius: 32px; background: linear-gradient(90deg, #14213d, #274690); box-shadow: 0 24px 60px #0008; color: #fff }\
p { margin: 0 0 16px; font: 700 64px Inter; animation: in 2s ease-out both } p + p { font-size: 40px; animation-delay: 1s } p + p + p { animation-delay: 2s }\
</style><div class=\"card\"><p>A quiet morning</p><p>Forty kilometres on foot</p><p>and one very old bridge</p></div>";

fn page(name: &'static str, dir: &Path, quick: bool) -> BenchResult<Case> {
    let mut project = new_project(FHD.0, FHD.1, FPS)?;
    let track = project.alloc_id();
    project.timeline.overlay.push(Track::new(track));
    let clip = Operation::AddClip {
        track,
        kind: ClipKind::Page(Box::new(Page::new(PAGE.to_owned()))),
        start: Ticks(0),
        duration: span(10),
        trim_in: Ticks(0),
    };
    apply(&mut project, clip)?;
    let renderer = open_renderer(dir, 1.0)?;
    let step = step()?;
    drop(renderer.render_frame(&project, Ticks(0))?);
    let frames = pick(quick, 80, 10);
    let times: Vec<Ticks> = (1..=frames).map(|k| Ticks(i64::from(k) * step)).collect();
    Ok(Case {
        name,
        unit: "ms",
        samples: time_frames(&renderer, &project, &times)?,
        extra: Vec::new(),
    })
}

fn place_clip(project: &mut Project, layer: usize, clip: Clip) {
    if layer == 0 {
        project.timeline.main.clips.push(clip);
        return;
    }
    while project.timeline.overlay.len() < layer {
        let track = project.alloc_id();
        project.timeline.overlay.push(Track::new(track));
    }
    project.timeline.overlay[layer - 1].clips.push(clip);
}

/// A project with one `clip.mp4` of `secs` seconds on the main track.
fn single_clip(dir: &Path, (w, h): (u32, u32), secs: u32, rate: u32) -> BenchResult<Project> {
    write_clip(&dir.join(MEDIA).join("clip.mp4"), w, h, secs, rate)?;
    let mut project = new_project(w, h, rate)?;
    let asset = add_asset(&mut project, "clip.mp4");
    place(&mut project, 0, asset, span(secs), Ticks(0));
    Ok(project)
}

fn open_renderer(dir: &Path, preview_scale: f64) -> BenchResult<Renderer> {
    let options = RenderOptions {
        preview_scale,
        use_proxies: false,
        hardware: HwPolicy::Auto,
        ..RenderOptions::default()
    };
    Ok(Renderer::new(dir, options)?)
}

/// Renders `times` in order and returns each call's wall time in milliseconds.
fn time_frames(renderer: &Renderer, project: &Project, times: &[Ticks]) -> BenchResult<Vec<f64>> {
    let mut samples = Vec::with_capacity(times.len());
    for &t in times {
        let start = Instant::now();
        let frame = renderer.render_frame(project, t)?;
        samples.push(start.elapsed().as_secs_f64() * 1e3);
        drop(frame);
    }
    Ok(samples)
}

fn counters(c: RenderCounters) -> Vec<(&'static str, f64)> {
    vec![
        ("decoders_opened", c.decoders_opened as f64),
        ("seeks", c.seeks as f64),
        ("frames_converted", c.frames_converted as f64),
    ]
}

/// Frames in playback order at the bench frame rate. The first frame is rendered before timing
/// starts so the decoder open is not counted here; it shows up in `decoders_opened`.
fn sequential(
    name: &'static str,
    dir: &Path,
    size: (u32, u32),
    preview_scale: f64,
    color: ColorSettings,
    quick: bool,
) -> BenchResult<Case> {
    let secs = pick(quick, 10, 2);
    let frames = pick(quick, 20, 120);
    let mut project = single_clip(dir, size, secs, FPS)?;
    project.canvas.color = color;
    let renderer = open_renderer(dir, preview_scale)?;
    let step = step()?;
    drop(renderer.render_frame(&project, Ticks(0))?);
    let times: Vec<Ticks> = (1..=frames).map(|k| Ticks(i64::from(k) * step)).collect();
    let samples = time_frames(&renderer, &project, &times)?;
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: counters(renderer.counters()),
    })
}

/// Random frame times from a fixed-seed generator, so both quick and full runs see the same
/// sequence of seeks.
fn seek_random(name: &'static str, dir: &Path, size: (u32, u32), quick: bool) -> BenchResult<Case> {
    let secs = pick(quick, 10, 2);
    let seeks = pick(quick, 10, 60);
    let project = single_clip(dir, size, secs, FPS)?;
    let renderer = open_renderer(dir, 1.0)?;
    let range = span(secs).0 - step()?;
    drop(renderer.render_frame(&project, Ticks(0))?);
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let times: Vec<Ticks> = (0..seeks)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            Ticks(((state >> 33) as i64) % range)
        })
        .collect();
    let samples = time_frames(&renderer, &project, &times)?;
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: counters(renderer.counters()),
    })
}

/// `layer_count` full-screen 1080p layers, all playing from the start. `same_file` points every
/// layer at one file, 4 seconds apart in it: two cuts of one recording shown together. `text` adds one title layer
/// above them.
fn layers(
    name: &'static str,
    dir: &Path,
    layer_count: usize,
    same_file: bool,
    text: bool,
    color: ColorSettings,
    quick: bool,
) -> BenchResult<Case> {
    let secs = pick(quick, 10, 2);
    let frames = pick(quick, 60, 10);
    // Layers of one file show different moments of it. At the same moment one frame would serve all.
    let apart = pick(quick, 4, 1);
    let files = if same_file { 1 } else { layer_count };
    let names: Vec<String> = (0..files).map(|i| format!("clip{i}.mp4")).collect();
    for file in &names {
        write_clip(&dir.join(MEDIA).join(file), FHD.0, FHD.1, secs, FPS)?;
    }
    let mut project = new_project(FHD.0, FHD.1, FPS)?;
    project.canvas.color = color;
    let assets: Vec<Id> = names.iter().map(|f| add_asset(&mut project, f)).collect();
    for layer in 0..layer_count {
        let asset = if same_file { assets[0] } else { assets[layer] };
        let trim_in = if same_file { layer as u32 * apart } else { 0 };
        place(
            &mut project,
            layer,
            asset,
            span(secs - trim_in),
            span(trim_in),
        );
    }
    if text {
        place_text(&mut project, layer_count, span(secs));
    }
    let renderer = open_renderer(dir, 1.0)?;
    let step = step()?;
    drop(renderer.render_frame(&project, Ticks(0))?);
    let times: Vec<Ticks> = (1..=frames).map(|k| Ticks(i64::from(k) * step)).collect();
    let samples = time_frames(&renderer, &project, &times)?;
    Ok(Case {
        name,
        unit: "ms",
        samples,
        extra: counters(renderer.counters()),
    })
}

/// Export through the same path the app uses, with the preset's default encoder. The sample is
/// the wall time of the whole export. `one_by_one_s` is the time of the same frames drawn and
/// encoded one after the other, for comparison.
fn export_case(
    name: &'static str,
    dir: &Path,
    size: (u32, u32),
    rate: u32,
    layer_count: usize,
    quick: bool,
) -> BenchResult<Case> {
    let secs = pick(quick, 10, 2);
    let mut project = new_project(size.0, size.1, rate)?;
    for layer in 0..layer_count {
        let file = format!("clip{layer}.mp4");
        write_clip(&dir.join(MEDIA).join(&file), size.0, size.1, secs, rate)?;
        let asset = add_asset(&mut project, &file);
        place(&mut project, layer, asset, span(secs), Ticks(0));
    }
    let out = dir.join("export.mp4");
    let request = ExportRequest::from_preset(Preset::Mp4H264, out.clone());
    let start = Instant::now();
    export(dir, &project, &request, &mut |_| {}, &CancelToken::new())?;
    let wall = start.elapsed().as_secs_f64();
    let bytes = fs::metadata(&out)?.len() as f64;
    let start = Instant::now();
    one_by_one(dir, &project, size, &dir.join("one.mp4"))?;
    let before = start.elapsed().as_secs_f64();
    Ok(Case {
        name,
        unit: "s",
        samples: vec![wall],
        extra: vec![
            ("media_seconds", f64::from(secs)),
            ("realtime_factor", f64::from(secs) / wall),
            ("output_bytes", bytes),
            ("one_by_one_s", before),
        ],
    })
}

fn one_by_one(dir: &Path, project: &Project, size: (u32, u32), out: &Path) -> BenchResult<()> {
    let rate = project.canvas.frame_rate;
    let settings = ExportSettings::new(size.0, size.1, rate, VideoCodec::H264, Container::Mp4);
    let mut encoder = Encoder::create(out, &settings)?;
    let renderer = Renderer::new(dir, RenderOptions::default())?;
    let frames = project.duration().0 / rate.ticks_per_frame().0;
    for index in 0..frames {
        let frame = renderer.render_frame(project, rate.frame_start(index)?)?;
        encoder.push_video(&frame, index)?;
    }
    encoder.finish()?;
    Ok(())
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

/// Opens `count` one-second 1080p files at once (one layer each), renders the first frame, and
/// reports resident memory before and after. The sample is the memory after.
fn open_many(name: &'static str, dir: &Path, count: usize) -> BenchResult<Case> {
    let mut project = new_project(FHD.0, FHD.1, FPS)?;
    for layer in 0..count {
        let file = format!("clip{layer}.mp4");
        write_clip(&dir.join(MEDIA).join(&file), FHD.0, FHD.1, 1, FPS)?;
        let asset = add_asset(&mut project, &file);
        place(&mut project, layer, asset, span(1), Ticks(0));
    }
    let renderer = open_renderer(dir, 1.0)?;
    let before = rss_mib()?;
    drop(renderer.render_frame(&project, Ticks(0))?);
    let after = rss_mib()?;
    let mut extra = counters(renderer.counters());
    extra.push(("rss_before_mib", before));
    Ok(Case {
        name,
        unit: "MiB",
        samples: vec![after],
        extra,
    })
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
