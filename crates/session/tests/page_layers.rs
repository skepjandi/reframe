//! A page looks the same once it is made of layers, and moves the same.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::Path;

use reframe_core::graphic::{NodeKind, NodeProperty};
use reframe_core::keyframe::Interpolation;
use reframe_core::property::PropertyPath;
use reframe_core::{ClipKind, Id, Ticks};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer};
use reframe_session::audio_engine::silent_factory;
use reframe_session::page::ready::READY;
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args);
    assert!(result.ok, "{name}: {:?}", result.error);
    result.data
}

fn with(html: &str) -> (EditorState, Id) {
    let mut state = EditorState::with_audio(silent_factory());
    must(&mut state, "add_page", json!({ "html": html }));
    let clip = state.selection().primary().unwrap();
    (state, clip)
}

fn pictures(state: &EditorState, clip: Id, moves: bool) -> Vec<Frame> {
    // Not smaller: a page is laid out in whole pixels of the picture.
    let renderer = Renderer::new(state.root(), RenderOptions::default()).unwrap();
    let length = state.project().timeline.clip(clip).unwrap().duration;
    let at = |share: f64| Ticks((length.0 as f64 * share) as i64);
    let frame = |share| renderer.render_frame(state.project(), at(share)).unwrap();
    // On the way, and at rest.
    let moments: &[f64] = if moves { &[0.3, 0.98] } else { &[0.5] };
    moments.iter().map(|share| frame(*share)).collect()
}

/// How far apart two pictures are on average, from 0 to 1, and the share of pixels that anybody would see
/// to be different. Edges of letters may fall between other pixels, so a pixel is compared with all
/// around it.
fn apart(a: &Frame, b: &Frame) -> (f64, f64) {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let (w, h) = (a.width() as usize, a.height() as usize);
    let (one, two) = (a.data().as_chunks::<4>().0, b.data().as_chunks::<4>().0);
    let seen = |pixel: &[u8; 4]| {
        let alpha = f64::from(pixel[3]) / 255.0;
        [0, 1, 2].map(|part| f64::from(pixel[part]) / 255.0 * alpha)
    };
    let far = |a: &[u8; 4], b: &[u8; 4]| {
        let (a, b) = (seen(a), seen(b));
        (0..3)
            .map(|part| (a[part] - b[part]).abs())
            .fold(0.0, f64::max)
    };
    let (mut sum, mut odd) = (0.0, 0_usize);
    for y in 0..h {
        for x in 0..w {
            let own = &one[y * w + x];
            let here = far(own, &two[y * w + x]);
            sum += here;
            if here <= 0.12 {
                continue;
            }
            let around = (y.saturating_sub(2)..(y + 3).min(h))
                .flat_map(|y| (x.saturating_sub(2)..(x + 3).min(w)).map(move |x| y * w + x));
            let nearest = around.map(|at| far(own, &two[at])).fold(1.0, f64::min);
            odd += usize::from(nearest > 0.12);
        }
    }
    let all = (w * h) as f64;
    (sum / all, odd as f64 / all)
}

fn save(name: &str, pictures: &[Frame]) {
    let Some(folder) = std::env::var_os("REFRAME_PICTURES") else {
        return;
    };
    for (index, picture) in pictures.iter().enumerate() {
        let file = Path::new(&folder).join(format!("{name}-{index}.png"));
        std::fs::write(file, reframe_media::encode_png(picture).unwrap()).unwrap();
    }
}

/// The share of odd pixels, for every page that is not nearly the same.
fn compared(name: &str, html: &str) -> f64 {
    let (mut state, clip) = with(html);
    let ClipKind::Page(page) = &state.project().timeline.clip(clip).unwrap().kind else {
        panic!("a page");
    };
    let moves = page.length().is_some();
    let before = pictures(&state, clip, moves);
    let start = std::time::Instant::now();
    let told = must(&mut state, "page_to_layers", json!({}));
    let took = start.elapsed().as_millis();
    let after = pictures(&state, clip, moves);
    save(&format!("{name}-a"), &before);
    save(&format!("{name}-b"), &after);
    let far: Vec<(f64, f64)> = before
        .iter()
        .zip(&after)
        .map(|(a, b)| apart(a, b))
        .collect();
    let keys: usize = state
        .project()
        .timeline
        .clip(clip)
        .unwrap()
        .keyframes
        .values()
        .map(|track| track.len())
        .sum();
    let numbers: Vec<String> = far
        .iter()
        .map(|(mean, odd)| format!("{mean:.4}/{odd:.4}"))
        .collect();
    println!("{name}: {} keys {keys} {took} ms {told}", numbers.join(" "));
    must(&mut state, "undo", json!({}));
    let kind = &state.project().timeline.clip(clip).unwrap().kind;
    assert!(matches!(kind, ClipKind::Page(_)), "one step back");
    far.iter().map(|(_, odd)| *odd).fold(0.0, f64::max)
}

#[test]
fn every_page_looks_the_same_as_layers() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../html/tests/pages");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    files.sort();
    let mut wrong = Vec::new();
    let mut check = |name: &str, html: &str| {
        // Some of them show what is not allowed.
        if reframe_html::check(html).is_ok()
            && !html.contains("media:")
            && compared(name, html) > MOST_ODD
        {
            wrong.push(name.to_owned());
        }
    };
    for file in files {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        check(&name, &std::fs::read_to_string(file).unwrap());
    }
    for page in READY {
        check(page.id, page.html);
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

const MOST_ODD: f64 = 0.02;

const PAGE: &str = r#"<!doctype html><html><head><meta name="size" content="1920x1080"><style>
@keyframes up { from { opacity: 0; transform: translateY(80px); } to { opacity: 1; transform: none; } }
body { margin: 0; background: #102030; }
#card { position: absolute; left: 200px; top: 300px; width: 800px; height: 300px; border-radius: 24px;
  background: #ffffff; border: 4px solid #ff0000; box-shadow: 0 10px 40px rgba(0, 0, 0, 0.5);
  animation: up 1s cubic-bezier(0.2, 0.9, 0.3, 1) 0.5s both; }
#title { margin: 40px; font: 700 80px/1.2 Inter; color: #112233; }
b { color: #ff0000; }
</style></head><body><div id="card"><div id="title">Upwards <b>now</b></div></div></body></html>"#;

#[test]
fn boxes_words_and_movement_can_be_changed() {
    let (mut state, clip) = with(PAGE);
    must(&mut state, "page_to_layers", json!({}));
    let clip = state.project().timeline.clip(clip).unwrap();
    let ClipKind::Graphic(graphic) = &clip.kind else {
        panic!("a graphic");
    };
    let mut nodes = Vec::new();
    graphic.visit(&mut |node| nodes.push(node));
    let card = nodes.iter().find(|node| node.name == "card").unwrap();
    assert_eq!((card.x, card.y), (200.0, 300.0));
    let shape = nodes
        .iter()
        .find(|node| matches!(node.kind, NodeKind::Rectangle { corner_radius } if corner_radius == 24.0))
        .unwrap();
    assert!(shape.shadow.is_some() && shape.stroke.is_some() && shape.fill.is_some());
    let title = nodes.iter().find(|node| node.name == "title").unwrap();
    let NodeKind::Text { content, .. } = &title.kind else {
        panic!("a text");
    };
    assert_eq!(
        (content.text.as_str(), content.size, content.weight),
        ("Upwards now", 80.0, 700)
    );
    assert_eq!((content.spans.len(), content.spans[0].from), (1, 8));

    let track = |property| {
        let path = PropertyPath::Node {
            node: card.id,
            property,
        };
        clip.keyframes.get(&path).unwrap().keys().to_vec()
    };
    let up = track(NodeProperty::Position);
    assert!(up.len() <= 4, "as few keys as the page has: {up:?}");
    let curve = Interpolation::Cubic {
        x1: 0.2,
        y1: 0.9,
        x2: 0.3,
        y2: 1.0,
    };
    assert!(up.iter().any(|key| key.interpolation == curve), "{up:?}");
    assert!(track(NodeProperty::Opacity).len() <= 4);
}

#[test]
fn only_a_page_becomes_layers() {
    let mut state = EditorState::with_audio(silent_factory());
    let refused = call(&mut state, "page_to_layers", json!({}));
    assert!(!refused.ok);
    let (mut state, _) = with(PAGE);
    must(&mut state, "page_to_layers", json!({}));
    assert!(
        !call(&mut state, "page_to_layers", json!({})).ok,
        "it is one no more"
    );
}

/// What a graphic cannot have is drawn, and becomes a picture of the project.
#[test]
fn a_box_with_other_looks_becomes_a_picture() {
    let page = PAGE.replace(
        "background: #ffffff;",
        "background: repeating-linear-gradient(90deg, #ffffff 0px, #ffffff 20px, #dddddd 20px, #dddddd 40px);",
    );
    let page = page.replace("box-shadow:", "box-shadow: inset 0 0 30px #0000ff,");
    let folder = tempfile::tempdir().unwrap();
    let (mut state, clip) = with(&page);
    must(
        &mut state,
        "save_project_as",
        json!({ "folder": folder.path().join("p") }),
    );
    let before = pictures(&state, clip, true);
    let told = must(&mut state, "page_to_layers", json!({}));
    assert_eq!(told["notes"], json!([]), "nothing is lost");
    let after = pictures(&state, clip, true);
    save("pattern-a", &before);
    save("pattern-b", &after);
    for (before, after) in before.iter().zip(&after) {
        let (mean, odd) = apart(before, after);
        assert!(odd < 0.01, "{mean} {odd}");
    }
    assert_eq!(state.project().assets.len(), 1);
    must(&mut state, "undo", json!({}));
    assert_eq!(state.project().assets.len(), 0, "one step back");
}
