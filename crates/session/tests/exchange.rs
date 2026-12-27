#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Designs out as SVG, PDF and parts of them, and SVG in.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reframe_core::graphic::NodeKind;
use reframe_core::{ClipKind, Id, ProjectKind};
use reframe_frame::Frame;
use reframe_session::audio_engine::silent_factory;
use reframe_session::export_job::ExportState;
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args.clone());
    assert!(result.ok, "{name} {args}: {:?}", result.error);
    result.data
}

const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200" viewBox="0 0 400 200">
  <rect id="card" x="20" y="20" width="160" height="100" rx="12" fill="#2255cc"/>
  <circle id="sun" cx="300" cy="80" r="40" fill="#ffcc00" stroke="#aa3300" stroke-width="6"/>
  <text id="words" x="40" y="170" font-family="Noto Sans" font-size="32" fill="#111111">Hello</text>
</svg>"##;

struct Desk {
    state: EditorState,
    dir: tempfile::TempDir,
}

/// A design that begins with an SVG file.
fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Card.svg");
    fs::write(&file, DRAWING).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    let folder = dir.path().join("project");
    let args = json!({ "kind": "design", "drawing": file, "folder": folder });
    must(&mut state, "new_project", args);
    Desk { state, dir }
}

fn export(state: &mut EditorState, args: Value) -> Result<PathBuf, String> {
    let folder = PathBuf::from(args["folder"].as_str().unwrap());
    let started = call(state, "export_stills", args);
    if !started.ok {
        return Err(started.error.unwrap_or_default());
    }
    let begin = Instant::now();
    while state.export_status().state == ExportState::Running {
        assert!(begin.elapsed() < Duration::from_secs(30));
        state.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    match state.export_status().state {
        ExportState::Finished => Ok(folder),
        _ => Err(state.export_status().error.clone().unwrap_or_default()),
    }
}

fn only_file(folder: &Path) -> PathBuf {
    let mut files = fs::read_dir(folder).unwrap();
    let file = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());
    file
}

fn picture(file: &Path) -> Frame {
    let picture = reframe_media::ImageSource::open(file).unwrap();
    picture.frame_at(reframe_core::Ticks::ZERO).as_ref().clone()
}

fn named(state: &EditorState, name: &str) -> Id {
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    let mut found = None;
    graphic.visit(&mut |node| {
        if node.name == name {
            found = Some(node.id);
        }
    });
    found.unwrap_or_else(|| panic!("no {name}"))
}

fn differs(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let pairs = a.data().iter().zip(b.data());
    pairs.filter(|(a, b)| a.abs_diff(**b) > 32).count() as f64 / a.data().len() as f64
}

#[test]
fn an_svg_is_a_design_of_its_size_and_comes_out_the_same() {
    let mut desk = desk();
    let state = &mut desk.state;
    let project = state.project();
    assert_eq!(project.kind, ProjectKind::Design);
    assert_eq!(project.name, "Card");
    let still = &project.stills[0];
    assert_eq!((still.width, still.height), (400, 200));
    let out = |name: &str| desk.dir.path().join(name);
    let png = export(state, json!({ "folder": out("a"), "format": "png" })).unwrap();
    let svg = export(state, json!({ "folder": out("b"), "format": "svg" })).unwrap();
    let svg = only_file(&svg);
    assert_eq!(svg.extension().unwrap(), "svg");
    let text = fs::read_to_string(&svg).unwrap();
    assert!(
        text.contains("id=\"sun\"") && text.contains("Hello"),
        "{text}"
    );
    // In again, and as a picture once more.
    let mut again = EditorState::with_audio(silent_factory());
    let args = json!({ "kind": "design", "drawing": svg, "folder": out("again") });
    must(&mut again, "new_project", args);
    let twice = export(&mut again, json!({ "folder": out("c"), "format": "png" })).unwrap();
    let far = differs(&picture(&only_file(&png)), &picture(&only_file(&twice)));
    assert!(far < 0.01, "{far}");
}

#[test]
fn a_pdf_has_a_page_for_each_and_nothing_stays_after_a_failure() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(
        state,
        "add_still",
        json!({ "width": 300, "height": 300, "name": "Second" }),
    );
    let folder = desk.dir.path().join("pdf");
    let args = json!({ "folder": folder, "format": "pdf", "anyway": true });
    let file = only_file(&export(state, args.clone()).unwrap());
    let bytes = fs::read(&file).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.windows(8).any(|part| part == b"/Count 2"));
    // The file is there already.
    assert!(export(state, args).is_err());
    assert_eq!(only_file(&folder), file);
    // A photo whose file is gone.
    let photo = desk.dir.path().join("photo.png");
    let red = Frame::filled(64, 64, [255, 0, 0, 255]).unwrap();
    fs::write(&photo, reframe_media::encode_png(&red).unwrap()).unwrap();
    let made = call(state, "import_media", json!({ "paths": [photo] }));
    let asset = made.created[0];
    must(state, "open_graphic", json!({}));
    let at = json!({ "tool": "image", "x": 10, "y": 10, "x2": 60, "y2": 60, "picture": asset });
    must(state, "draw_node", at);
    let path = state
        .project()
        .asset(Id(asset))
        .unwrap()
        .path
        .as_str()
        .to_owned();
    fs::remove_file(desk.dir.path().join("project").join(path)).unwrap();
    for format in ["pdf", "svg", "png"] {
        let folder = desk.dir.path().join(format!("gone-{format}"));
        let args = json!({ "folder": folder, "format": format, "anyway": true });
        assert!(export(state, args).is_err(), "{format}");
        assert!(!folder.exists(), "{format}");
    }
}

#[test]
fn only_what_is_selected_comes_out_at_the_wanted_size() {
    let mut desk = desk();
    let state = &mut desk.state;
    let (still, sun) = (state.project().stills[0].id, named(state, "sun"));
    let folder = desk.dir.path().join("sun");
    let args = json!({ "folder": folder, "format": "png", "stills": [still.0], "layers": [sun.0], "scale": 3 });
    let part = picture(&only_file(&export(state, args).unwrap()));
    // 80 and the line around it, three times as large.
    assert!(part.width().abs_diff(258) <= 3 && part.height().abs_diff(258) <= 3);
    assert_eq!(part.pixel(0, 0).unwrap()[3], 0);
    assert_eq!(part.pixel(129, 129).unwrap(), [255, 204, 0, 255]);
    let folder = desk.dir.path().join("sun-svg");
    let args = json!({ "folder": folder, "format": "svg", "stills": [still.0], "layers": [sun.0] });
    let text = fs::read_to_string(only_file(&export(state, args).unwrap())).unwrap();
    assert!(
        text.contains("id=\"sun\"") && !text.contains("id=\"card\""),
        "{text}"
    );
    let layers = json!({ "folder": desk.dir.path().join("x"), "layers": [sun.0] });
    assert!(export(state, layers).is_err());
}

#[test]
fn layers_go_to_the_clipboard_and_svg_comes_from_it() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_graphic", json!({}));
    let card = named(state, "card");
    must(state, "select_nodes", json!({ "nodes": [card.0] }));
    let copied = must(state, "copy_as", json!({ "format": "svg" }));
    let text = copied["text"].as_str().unwrap().to_owned();
    assert!(text.contains("id=\"card\"") && !text.contains("sun"));
    let copied = must(state, "copy_as", json!({ "format": "png", "scale": 2 }));
    let file = PathBuf::from(copied["file"].as_str().unwrap());
    let part = picture(&file);
    fs::remove_file(file).unwrap();
    assert_eq!((part.width(), part.height()), (320, 200));
    must(state, "paste_svg", json!({ "text": text }));
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    let pasted = graphic.nodes.last().unwrap();
    assert!(matches!(&pasted.kind, NodeKind::Group { children, .. } if children.len() == 1));
    must(state, "undo", json!({}));
    for bad in [
        "",
        "no svg",
        "<svg",
        "<!DOCTYPE x [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    ] {
        assert!(
            !call(state, "paste_svg", json!({ "text": bad })).ok,
            "{bad}"
        );
    }
}

#[test]
fn a_still_becomes_a_clip_in_one_step() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "still_to_video", json!({}));
    assert_eq!(state.project().clip_count(), 1);
    assert_eq!(state.project().stills.len(), 1);
    must(state, "undo", json!({}));
    assert_eq!(state.project().clip_count(), 0);
    // Without an open still it has to be said which.
    must(state, "open_still", json!({}));
    assert!(!call(state, "still_to_video", json!({})).ok);
}
