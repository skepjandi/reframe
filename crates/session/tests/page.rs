//! Scenes in HTML and CSS as a person uses them: added, changed by name, filled from a table.
#![allow(clippy::unwrap_used, clippy::panic)]

use reframe_core::{ClipKind, Ticks};
use reframe_render::{RenderOptions, Renderer};
use reframe_session::audio_engine::silent_factory;
use reframe_session::batch::{Batch, table_for};
use reframe_session::page::ready::READY;
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const PAGE: &str = r#"<!doctype html>
<html>
<head>
<meta name="size" content="1920x1080">
<style>
:root { --accent: #ffcc00; }
@keyframes rise { from { opacity: 0; } to { opacity: 1; } }
#title { color: var(--accent); animation: rise 2s both; }
</style>
</head>
<body>
<h1 id="title" data-control="Price">10 euros</h1>
</body>
</html>
"#;

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args);
    assert!(result.ok, "{name}: {:?}", result.error);
    result.data
}

fn pages(state: &EditorState) -> Vec<String> {
    let clips = state.project().timeline.tracks();
    let clips = clips.flat_map(|(track, _)| &track.clips);
    let pages = clips.filter_map(|clip| match &clip.kind {
        ClipKind::Page(page) => Some(page.html().to_owned()),
        _ => None,
    });
    pages.collect()
}

/// A click on words finds them where they are seen, also when the scene is moved and smaller.
#[test]
fn words_are_found_where_they_are_seen() {
    let mut state = EditorState::with_audio(silent_factory());
    let html = r#"<!doctype html><html><head><meta name="size" content="1000x500"><style>
        body { margin: 0; font: 40px Inter; } div { position: absolute; width: 300px; height: 60px; }
        #a { left: 0; top: 0; } #b { left: 100px; top: 400px; transform: translateX(50px); }
        </style></head><body><div id="a" data-control="First">One</div>
        <div id="b" data-control="Second">Two</div></body></html>"#;
    must(&mut state, "add_page", json!({ "html": html }));
    let clip = state.selection().primary().unwrap();
    must(&mut state, "seek", json!({ "time": "0" }));
    let canvas = &state.project().canvas;
    let (w, h) = (f64::from(canvas.width), f64::from(canvas.height));
    let mut at = |x: f64, y: f64| {
        let found = must(
            &mut state,
            "page_words_at",
            json!({ "clip": clip.0, "x": x, "y": y }),
        );
        found["name"].as_str().map(str::to_owned)
    };
    // It is laid out for the canvas: 500 of its pixels are the shorter side of that.
    let by = w.min(h) / 500.0;
    assert_eq!(at(20.0 * by, 20.0 * by).as_deref(), Some("First"));
    assert_eq!(at(200.0 * by, 430.0 * by).as_deref(), Some("Second"));
    assert_eq!(
        at(110.0 * by, 430.0 * by),
        None,
        "it was moved away from there"
    );
    assert_eq!(at(250.0 * by, 300.0 * by), None);
}

fn html_of(state: &EditorState) -> String {
    pages(state).remove(0)
}

#[test]
fn a_page_is_added_changed_and_undone() {
    let mut state = EditorState::with_audio(silent_factory());
    must(&mut state, "add_page", json!({ "html": PAGE }));
    let clip = state.selection().primary().unwrap();
    let clip = state.project().timeline.clip(clip).unwrap();
    assert_eq!(clip.duration, Ticks::from_secs(2).unwrap(), "as it moves");

    let data = must(&mut state, "controls", json!({}));
    assert_eq!(data["problem"], Value::Null);
    assert_eq!(data["controls"][0]["name"], "Price");
    assert_eq!(data["controls"][1]["name"], "Accent");
    assert_eq!(data["controls"][1]["kind"], "color");

    let price = json!({ "name": "Price", "value": "12 < 15 euros" });
    must(&mut state, "set_control", price);
    assert!(html_of(&state).contains(">12 &lt; 15 euros</h1>"));
    let element = json!({ "element": "title", "html": "<p id=\"title\">New</p>" });
    must(&mut state, "set_page_element", element);
    assert!(html_of(&state).contains("<p id=\"title\">New</p>"));
    for _ in 0..2 {
        must(&mut state, "undo", json!({}));
    }
    assert_eq!(html_of(&state), PAGE);

    let script = PAGE.replace("<body>", "<body><script>1</script>");
    let refused = call(&mut state, "set_page", json!({ "html": script }));
    assert!(refused.error.unwrap().contains("line 11"));
    assert_eq!(html_of(&state), PAGE);
}

#[test]
fn a_table_makes_a_video_for_every_price() {
    let mut state = EditorState::with_audio(silent_factory());
    must(&mut state, "add_page", json!({ "html": PAGE }));
    let table = table_for(state.project()).unwrap();
    assert_eq!(table, "file,Price,Accent\nfirst,10 euros,#ffcc00\n");
    let rows = "file,Price,Accent\nde,10 Euro,#FF0000\npl,45 zł,#00FF00\n";
    let batch = Batch::read(state.project(), rows).unwrap();
    let polish = batch.project(1).unwrap();
    let text = polish.to_json().unwrap();
    assert!(text.contains("45 zł") && text.contains("#00FF00"));
}

/// What the export shows at the beginning.
fn drawn(state: &EditorState) -> reframe_frame::Frame {
    let renderer = Renderer::new(state.root(), RenderOptions::default()).unwrap();
    renderer.render_frame(state.project(), Ticks::ZERO).unwrap()
}

/// A PNG of one pixel in `color`.
fn picture(color: [u8; 3]) -> Vec<u8> {
    let [r, g, b] = color;
    let pixel = reframe_frame::Raster::from_rgba(1, 1, vec![r, g, b, 255]).unwrap();
    reframe_media::encode_png(&pixel).unwrap()
}

#[test]
fn a_foreign_page_comes_in_with_its_pictures_and_goes_out_again() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    std::fs::create_dir_all(site.join("img")).unwrap();
    std::fs::write(site.join("img/my photo.png"), picture([9, 9, 9])).unwrap();
    std::fs::write(dir.path().join("secret.png"), picture([1, 2, 3])).unwrap();
    std::fs::write(site.join("look.css"), "h1 { color: red; cursor: help }").unwrap();
    let html = "<link rel=stylesheet href=look.css><script>1</script><h1>Hi</h1>\
                <img src='img/my%20photo.png'><img src='img/my%20photo.png'>\
                <img src='../secret.png'><img src='https://example.com/a.png'>";
    std::fs::write(site.join("index.html"), html).unwrap();

    let mut state = EditorState::with_audio(silent_factory());
    let unsaved = call(&mut state, "import_page", json!({ "path": site }));
    assert!(!unsaved.ok, "pictures need a folder");
    let folder = dir.path().join("p.reframe");
    must(&mut state, "save_project_as", json!({ "folder": folder }));
    let data = must(&mut state, "import_page", json!({ "path": site }));
    let notes = data["notes"].to_string();
    for part in ["programs", "secret.png", "example.com", "cursor"] {
        assert!(notes.contains(part), "{part}: {notes}");
    }
    assert_eq!(state.project().assets.len(), 1, "once, though shown twice");
    assert_eq!(html_of(&state).matches("src=\"media:").count(), 2);
    assert!(html_of(&state).contains("color: red"));

    let first = drawn(&state);
    assert!(
        first
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|[r, g, b, _]| *r > 200 && *g < 60 && *b < 60),
        "red words"
    );
    let out = dir.path().join("saved.html");
    must(&mut state, "save_page", json!({ "path": out }));
    let saved = std::fs::read_to_string(&out).unwrap();
    assert_eq!(saved.matches("src=\"data:image/png;base64,").count(), 2);
    let again = must(&mut state, "import_page", json!({ "path": out }));
    assert_eq!(again["notes"], json!([]));
    let pages = pages(&state);
    let plain = |html: &str| {
        let ids = html
            .split("media:")
            .map(|part| part.trim_start_matches(char::is_numeric));
        ids.collect::<Vec<_>>().join("media:")
    };
    assert_eq!(plain(&pages[0]), plain(&pages[1]));

    must(&mut state, "undo", json!({}));
    must(&mut state, "undo", json!({}));
    assert!(state.project().assets.is_empty(), "one step for all of it");

    must(&mut state, "import_page", json!({ "path": out }));
    assert_eq!(drawn(&state), first, "it looks as it did before");
}

#[test]
fn a_page_comes_out_of_a_zip_file_and_from_the_clipboard() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let files = [
        ("site/index.html", b"<h1>Hi</h1><img src=a.png>".to_vec()),
        ("site/a.png", picture([4, 5, 6])),
        ("../outside.png", picture([4, 5, 6])),
    ];
    for (name, bytes) in files {
        zip.start_file(name, options).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    let folder = dir.path().join("p.reframe");
    must(&mut state, "save_project_as", json!({ "folder": folder }));
    let data = must(&mut state, "import_page", json!({ "path": path }));
    assert_eq!(data["notes"], json!([]));
    assert_eq!(state.project().assets.len(), 1);

    must(&mut state, "paste_page", json!({ "text": PAGE }));
    assert!(
        pages(&state).contains(&PAGE.to_owned()),
        "as it was written"
    );
    let nothing = call(
        &mut state,
        "paste_page",
        json!({ "text": "<script>1</script>" }),
    );
    assert!(nothing.error.unwrap().contains("nothing to show"));
}

#[test]
fn every_page_of_ours_is_allowed_and_takes_long_words() {
    let long = "A much longer piece of text than anybody had in mind when this was made ".repeat(3);
    let listed = must(
        &mut EditorState::with_audio(silent_factory()),
        "pages",
        json!({}),
    );
    assert_eq!(listed["pages"].as_array().unwrap().len(), READY.len());
    for page in READY {
        let mut state = EditorState::with_audio(silent_factory());
        must(&mut state, "add_ready_page", json!({ "page": page.id }));
        let controls = must(&mut state, "controls", json!({}))["controls"].clone();
        let texts = controls.as_array().unwrap().iter();
        let texts = texts.filter(|control| control["kind"] == "text");
        let names: Vec<&str> = texts
            .map(|control| control["name"].as_str().unwrap())
            .collect();
        assert!(names.len() > 1, "{}", page.id);
        for name in names {
            for words in ["", long.as_str(), "<b>&"] {
                let set = json!({ "name": name, "value": words });
                must(&mut state, "set_control", set);
            }
        }
    }
}
