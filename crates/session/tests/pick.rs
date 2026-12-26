#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Choosing a thing in a photo and what becomes of it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reframe_core::graphic::Node;
use reframe_core::graphic::brush::{Stroke, Track};
use reframe_core::{ClipKind, Ticks};
use reframe_frame::Frame;
use reframe_neural::choose::Point;
use reframe_render::{RenderOptions, Renderer};
use reframe_session::audio_engine::silent_factory;
use reframe_session::error::Result;
use reframe_session::pick::{Finder, PickJson, Shape};
use reframe_session::schema::ActionResult;
use reframe_session::smart_job::SmartState;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const W: u32 = 600;
const H: u32 = 400;
/// The thing: a disc.
const DISC: [f64; 3] = [220.0, 180.0, 90.0];

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args.clone());
    assert!(result.ok, "{name} {args}: {:?}", result.error);
    result.data
}

/// Knows where the disc is, and finds nothing elsewhere.
#[derive(Default)]
struct Knows {
    asked: AtomicU32,
    read: Mutex<Vec<String>>,
    slow: bool,
}

impl Finder for Knows {
    fn find(
        &self,
        key: &str,
        load: &dyn Fn() -> Result<Frame>,
        points: &[Point],
        frame: Option<[f64; 4]>,
    ) -> Result<Option<Shape>> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        if self.slow {
            std::thread::sleep(Duration::from_millis(60));
        }
        let mut read = self.read.lock().unwrap();
        if !read.contains(&key.to_owned()) {
            let picture = load()?;
            assert_eq!((picture.width(), picture.height()), (W, H));
            read.push(key.to_owned());
        }
        let [cx, cy, r] = DISC;
        let (w, h) = (f64::from(W), f64::from(H));
        let on = |p: &Point| (p.at[0] * w - cx).hypot(p.at[1] * h - cy) < r;
        if frame.is_none() && !points.iter().all(|p| on(p) != p.away) {
            return Ok(None);
        }
        let points = (0..=90).map(|i| {
            let angle = f64::from(i) * std::f64::consts::TAU / 90.0;
            [(cx + r * angle.cos()) / w, (cy + r * angle.sin()) / h, 1.0]
        });
        Ok(Some(Shape {
            outlines: vec![Stroke {
                points: Track(points.collect()),
                size: 1.5 / h,
                softness: 1.0,
                strength: 1.0,
                erase: false,
                area: true,
                color: None,
            }],
            bounds: [(cx - r) / w, (cy - r) / h, (cx + r) / w, (cy + r) / h],
        }))
    }
}

/// Grass with a disc on it.
fn picture() -> Frame {
    let mut picture = Frame::new(W, H).unwrap();
    for (x, y) in (0..W).flat_map(|x| (0..H).map(move |y| (x, y))) {
        let far = (f64::from(x) + 0.5 - DISC[0]).hypot(f64::from(y) + 0.5 - DISC[1]);
        let on = (DISC[2] - far + 0.5).clamp(0.0, 1.0);
        let grain = f64::from((x * 7 + y * 13) % 11);
        let grass = [70.0 + grain, 130.0 + grain + f64::from(x) / 12.0, 60.0];
        let disc = [210.0 - grain, 60.0 + f64::from(y) / 6.0, 50.0];
        let mix = |c: usize| (grass[c] + (disc[c] - grass[c]) * on) as u8;
        picture.set_pixel(x, y, [mix(0), mix(1), mix(2), 255]);
    }
    picture
}

struct Desk {
    state: EditorState,
    finder: Arc<Knows>,
    _dir: tempfile::TempDir,
}

fn desk(slow: bool) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let file: PathBuf = dir.path().join("Meadow.png");
    std::fs::write(&file, reframe_media::encode_png(&picture()).unwrap()).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    let finder = Arc::new(Knows {
        slow,
        ..Knows::default()
    });
    state.set_finder(Arc::clone(&finder) as Arc<dyn Finder>);
    let args = json!({ "kind": "photo", "photo": file, "folder": dir.path().join("project") });
    must(&mut state, "new_project", args);
    must(&mut state, "open_graphic", json!({}));
    let id = nodes(&state)[0].id;
    must(&mut state, "select_nodes", json!({ "nodes": [id.0] }));
    Desk {
        state,
        finder,
        _dir: dir,
    }
}

fn nodes(state: &EditorState) -> Vec<Node> {
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    graphic.nodes.clone()
}

fn pick(state: &EditorState) -> Option<PickJson> {
    state.inspector_snapshot().graphic.unwrap().pick
}

fn until(state: &mut EditorState, done: impl Fn(&EditorState) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !done(state) {
        assert!(Instant::now() < limit, "it never ends");
        state.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn found(state: &mut EditorState) -> PickJson {
    until(state, |state| pick(state).unwrap().state != "looking");
    pick(state).unwrap()
}

fn finished(state: &mut EditorState) {
    until(state, |state| {
        state.smart_status().state != SmartState::Running
    });
    assert_eq!(state.smart_status().error, None);
}

fn drawn(state: &EditorState) -> Frame {
    let shown = state.project().stills[0].as_project(state.project(), None);
    let renderer = Renderer::new(state.root(), RenderOptions::default()).unwrap();
    renderer.render_frame(&shown, Ticks::ZERO).unwrap()
}

/// The mean difference of all values, and the largest.
fn apart(one: &Frame, other: &Frame) -> (f64, u8) {
    assert_eq!((one.width(), one.height()), (other.width(), other.height()));
    let all = one
        .data()
        .iter()
        .zip(other.data())
        .map(|(a, b)| a.abs_diff(*b));
    let sum: f64 = all.clone().map(f64::from).sum();
    (sum / one.data().len() as f64, all.max().unwrap())
}

fn chosen(state: &mut EditorState, x: f64, y: f64) {
    must(state, "open_pick", json!({}));
    must(state, "pick_at", json!({ "x": x, "y": y }));
    assert_eq!(found(state).state, "found");
}

#[test]
fn places_are_asked_about_until_the_thing_is_found() {
    let mut desk = desk(true);
    let state = &mut desk.state;
    must(state, "open_pick", json!({}));
    assert_eq!(pick(state).unwrap().state, "empty");
    // Three places in a row: the newest question counts, and those between are not asked.
    for (x, y, away) in [(220, 180, false), (240, 180, false), (500, 60, true)] {
        must(state, "pick_at", json!({ "x": x, "y": y, "away": away }));
    }
    assert_eq!(pick(state).unwrap().state, "looking");
    assert!(!call(state, "use_pick", json!({ "as": "layer" })).ok);
    let shown = found(state);
    assert_eq!((shown.state.as_str(), shown.points.len()), ("found", 3));
    assert_eq!(desk.finder.asked.load(Ordering::Relaxed), 2);
    let xs = shown.outlines[0].iter().step_by(2).copied();
    let left = xs.fold(f64::INFINITY, f64::min);
    assert!((left - (DISC[0] - DISC[2])).abs() < 0.2, "{left}");
    // One place that is not on it, and back again.
    must(state, "pick_at", json!({ "x": 580, "y": 20 }));
    assert_eq!(found(state).state, "nothing");
    must(state, "pick_back", json!({}));
    assert_eq!(found(state).state, "found");
    assert_eq!(
        desk.finder.read.lock().unwrap().len(),
        1,
        "the picture is read once"
    );
    must(
        state,
        "pick_in",
        json!({ "x": 100, "y": 60, "to_x": 330, "to_y": 290 }),
    );
    assert_eq!(found(state).points.len(), 0);
    must(state, "pick_back", json!({}));
    assert_eq!(pick(state).unwrap().state, "empty");
    assert!(!call(state, "pick_at", json!({ "x": -5, "y": 10 })).ok);
    must(state, "select_nodes", json!({ "nodes": [] }));
    assert!(pick(state).is_none());
    assert!(!call(state, "pick_at", json!({ "x": 5, "y": 10 })).ok);
}

#[test]
fn a_lifted_thing_lies_where_it_was_and_leaves_nothing_behind() {
    let mut desk = desk(false);
    let state = &mut desk.state;
    let (project, before) = (state.project().clone(), drawn(state));
    chosen(state, 220.0, 180.0);
    must(state, "use_pick", json!({ "as": "layer" }));
    finished(state);
    assert!(pick(state).is_none());
    let after = drawn(state);
    let (mean, most) = apart(&before, &after);
    assert!(mean < 0.15 && most < 40, "{mean} {most}");

    let [ground, thing] = &nodes(state)[..] else {
        panic!("{:?}", nodes(state));
    };
    assert!(ground.brush.is_none());
    // Its layer is as large as the thing, not as the picture.
    let (w, h) = (thing.width.unwrap(), thing.height.unwrap());
    assert!(
        (180.0..200.0).contains(&w) && (180.0..200.0).contains(&h),
        "{w} {h}"
    );
    // Moved away, no trace of it is left.
    assert_eq!(
        state.selected_nodes(),
        [thing.id],
        "it is ready to be moved"
    );
    must(state, "set_node", json!({ "path": "x", "value": 400 }));
    let moved = drawn(state);
    for (x, y) in (100..300)
        .step_by(3)
        .flat_map(|x| (80..280).step_by(3).map(move |y| (x, y)))
    {
        let [r, g, _, a] = moved.pixel(x, y).unwrap();
        assert!(g > r && a == 255, "{x} {y}: {r} {g}");
    }
    let [r, g, ..] = moved.pixel(400 + 95, 180).unwrap();
    assert!(r > g, "it is at its new place");

    must(state, "undo", json!({}));
    must(state, "undo", json!({}));
    assert_eq!(state.project().stills, project.stills);
    assert_eq!(state.project().assets, project.assets);
    assert_eq!(apart(&before, &drawn(state)).1, 0);
}

#[test]
fn it_fits_in_a_picture_that_is_turned_cropped_or_coloured() {
    for changes in [
        json!({ "photo": { "turns": 1 }, "width": 266.667, "height": 400 }),
        json!({ "photo": { "flip_h": true, "straighten": 8 } }),
        json!({ "photo": { "crop": { "left": 0.1, "top": 0.05, "right": 0.3, "bottom": 0.2 } }, "kind": { "fit": "cover" } }),
        json!({ "photo": { "adjustments": { "exposure": 30, "saturation": -40 } } }),
        json!({ "rotation": 20, "scale_x": 0.8, "scale_y": 0.8 }),
        json!({ "x": 60, "y": 30, "width": 300, "height": 380 }),
    ] {
        let mut desk = desk(false);
        let state = &mut desk.state;
        let node = nodes(state)[0].id;
        let clip = state.project().stills[0].clip.id;
        let op = reframe_core::Operation::UpdateNode {
            clip,
            node,
            changes: changes.as_object().unwrap().clone(),
        };
        state.apply(op).unwrap();
        let before = drawn(state);
        must(state, "open_pick", json!({}));
        must(
            state,
            "pick_in",
            json!({ "x": 0, "y": 0, "to_x": 600, "to_y": 400 }),
        );
        assert_eq!(found(state).state, "found");
        must(state, "use_pick", json!({ "as": "layer" }));
        finished(state);
        assert_eq!(nodes(state).len(), 2);
        let (mean, most) = apart(&before, &drawn(state));
        assert!(mean < 0.35 && most < 70, "{changes}: {mean} {most}");
    }
}

#[test]
fn it_is_hidden_kept_alone_or_a_part_to_change() {
    let mut desk = desk(false);
    let state = &mut desk.state;
    let alpha = |state: &EditorState, x: u32| drawn(state).pixel(x, 180).unwrap()[3];
    for (how, on, off) in [("hide", 0, 255), ("keep", 255, 0)] {
        chosen(state, 220.0, 180.0);
        must(state, "use_pick", json!({ "as": how }));
        finished(state);
        assert_eq!((alpha(state, 220), alpha(state, 500)), (on, off), "{how}");
        must(state, "undo", json!({}));
    }
    chosen(state, 220.0, 180.0);
    must(state, "use_pick", json!({ "as": "part" }));
    finished(state);
    let photo = nodes(state)[0].photo.clone().unwrap();
    assert!(photo.local[0].brush.as_ref().unwrap().strokes[0].area);

    // In a row there is no room for one more on the same place.
    must(state, "undo", json!({}));
    must(state, "open_pick", json!({}));
    must(state, "set_cutout", json!({ "on": false }));
}

#[test]
fn without_the_model_it_says_which_one() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Meadow.png");
    std::fs::write(&file, reframe_media::encode_png(&picture()).unwrap()).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    state.set_models_dir(dir.path().join("models"));
    let args = json!({ "kind": "photo", "photo": file, "folder": dir.path().join("project") });
    must(&mut state, "new_project", args);
    must(&mut state, "open_graphic", json!({}));
    let id = nodes(&state)[0].id;
    must(&mut state, "select_nodes", json!({ "nodes": [id.0] }));
    let error = state.open_pick().err().unwrap();
    let models = reframe_session::downloads::together("sam2-1-tiny-picture");
    let offer = state.model_offer(&models).unwrap().unwrap();
    assert!(error.to_string().contains("vision_encoder"), "{error}");
    assert_eq!(offer.models.len(), 4, "all four files are offered as one");
    assert_eq!(offer.bytes, 67_005_504 + 314_925 + 10_454_016 + 229_799);
}

/// `REFRAME_SAM=<folder>` with the model's four files and `REFRAME_PHOTO=<file>:<x>,<y>`: lifts what is at that
/// place, and writes the three pictures beside the photo.
#[test]
#[ignore = "needs the model and a photo"]
fn a_real_thing_is_lifted() {
    let models = PathBuf::from(std::env::var("REFRAME_SAM").unwrap());
    let wanted = std::env::var("REFRAME_PHOTO").unwrap();
    let (file, place) = wanted.rsplit_once(':').unwrap();
    let (x, y) = place.split_once(',').unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    state.set_models_dir(models);
    let args = json!({ "kind": "photo", "photo": file, "folder": dir.path().join("project") });
    must(&mut state, "new_project", args);
    must(&mut state, "open_graphic", json!({}));
    let id = nodes(&state)[0].id;
    must(&mut state, "select_nodes", json!({ "nodes": [id.0] }));
    let before = drawn(&state);
    must(&mut state, "open_pick", json!({}));
    let place = json!({ "x": x.parse::<f64>().unwrap(), "y": y.parse::<f64>().unwrap() });
    for _ in 0..2 {
        let start = Instant::now();
        must(&mut state, "pick_at", place.clone());
        let shown = found(&mut state);
        println!(
            "{} in {:?}: {} outlines",
            shown.state,
            start.elapsed(),
            shown.outlines.len()
        );
        println!("{}", shown.error);
    }
    must(&mut state, "use_pick", json!({ "as": "layer" }));
    finished(&mut state);
    let after = drawn(&state);
    println!("mean and largest difference: {:?}", apart(&before, &after));
    let thing = nodes(&state)[1].id;
    let save = |name: &str, frame: &Frame| {
        let file = format!("{}-{name}.png", file.trim_end_matches(".jpg"));
        std::fs::write(file, reframe_media::encode_png(frame).unwrap()).unwrap();
    };
    save("same", &after);
    must(
        &mut state,
        "set_layer",
        json!({ "node": thing.0, "set": { "hidden": true } }),
    );
    save("behind", &drawn(&state));
    must(
        &mut state,
        "set_layer",
        json!({ "node": thing.0, "set": { "hidden": false } }),
    );
    let ground = nodes(&state)[0].id;
    must(
        &mut state,
        "set_layer",
        json!({ "node": ground.0, "set": { "hidden": true } }),
    );
    save("thing", &drawn(&state));
}
