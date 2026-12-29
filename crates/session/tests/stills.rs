//! Stills as a person makes them: from a moment of the video, for a store, in two languages, as files.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reframe_core::graphic::{Graphic, Node, NodeKind, Paint};
use reframe_core::still::Still;
use reframe_core::text::TextContent;
use reframe_core::{Id, Operation, Rgba};
use reframe_frame::Frame;
use reframe_media::{ImageSource, PictureFormat, encode_picture};
use reframe_session::audio_engine::silent_factory;
use reframe_session::export_job::ExportState;
use reframe_session::schema::ActionResult;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    let result = call(state, name, args);
    assert!(result.ok, "{name}: {:?}", result.error);
    result
}

/// A project of one picture: fine lines on the left, blue on the right.
fn bench() -> (tempfile::TempDir, EditorState) {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    let folder = dir.path().join("project");
    must(&mut state, "save_project_as", json!({ "folder": folder }));
    let mut frame = Frame::filled(640, 360, [30, 80, 200, 255]).unwrap();
    for (x, y) in (0..360).flat_map(|y| (0..320).map(move |x| (x, y))) {
        if (x / 3 + y / 3) % 2 == 0 {
            frame.set_pixel(x, y, [240, 200, 60, 255]);
        }
    }
    let file = dir.path().join("lines.png");
    std::fs::write(
        &file,
        encode_picture(&frame, PictureFormat::Png, 0).unwrap(),
    )
    .unwrap();
    let report = state.import_media(&[file]).unwrap();
    let asset = report.imported[0];
    must(
        &mut state,
        "set_aspect",
        json!({ "preset": "landscape16x9" }),
    );
    must(&mut state, "add_to_timeline", json!({ "asset": asset.0 }));
    (dir, state)
}

/// Waits for the files, and returns what went wrong.
fn export(state: &mut EditorState, args: Value) -> Option<String> {
    must(state, "export_stills", args);
    let limit = Instant::now() + Duration::from_secs(120);
    while state.export_status().state == ExportState::Running {
        assert!(Instant::now() < limit, "the export hangs");
        state.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let status = state.export_status();
    match status.state {
        ExportState::Finished => None,
        _ => Some(status.error.clone().unwrap()),
    }
}

fn files(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(next).into_iter().flatten().flatten() {
            match entry.path().is_dir() {
                true => open.push(entry.path()),
                false => found.push(entry.path()),
            }
        }
    }
    let name = |path: PathBuf| {
        let short = path.strip_prefix(folder).unwrap();
        short.display().to_string().replace('\\', "/")
    };
    let mut found: Vec<String> = found.into_iter().map(name).collect();
    found.sort();
    found
}

fn read(path: &Path) -> Frame {
    let source = ImageSource::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    Frame::clone(source.frame_at(reframe_core::Ticks::ZERO))
}

/// A button with a word on it.
fn button(name: &str, word: &str, purpose: &str, [width, height]: [u32; 2]) -> Still {
    let (wide, high) = (f64::from(width), f64::from(height));
    let mut graphic = Graphic::new(wide, high);
    let mut shape = Node::new(NodeKind::Rectangle { corner_radius: 0.0 });
    (shape.x, shape.y) = (wide * 0.3, high * 0.4);
    (shape.width, shape.height) = (Some(wide * 0.4), Some(high * 0.2));
    shape.fill = Some(Paint::Solid {
        color: Rgba::new(200, 30, 30, 255),
    });
    let mut content = TextContent::new(word);
    content.size = high * 0.05;
    let mut text = Node::new(NodeKind::Text {
        content: Box::new(content),
        fit: Default::default(),
        vertical: Default::default(),
    });
    (text.x, text.y) = (wide * 0.5, high * 0.5);
    graphic.nodes = vec![shape, text];
    let mut still = Still::new(name, width, height, graphic);
    still.purpose = Some(purpose.to_owned());
    still
}

fn add(state: &mut EditorState, still: Still) -> Id {
    let still = Box::new(still);
    state.apply(Operation::AddStill { still }).unwrap();
    state.project().stills.last().unwrap().id
}

#[test]
fn a_thumbnail_is_made_from_a_moment_with_its_title_where_there_is_room() {
    let (_dir, mut state) = bench();
    let before = state.project().timeline.clone();
    let made = must(
        &mut state,
        "add_still",
        json!({ "purpose": "youtube", "at": 0, "title": "Fresh Bread", "width": 1280, "height": 720 }),
    );
    let still = state.project().still(Id(made.created[0])).unwrap().clone();
    assert_eq!((still.width, still.height), (1280, 720));
    let nodes = &still.graphic().unwrap().nodes;
    assert!(matches!(nodes[0].kind, NodeKind::Image { .. }));
    assert!(nodes[1].x > 600.0, "beside the lines: {}", nodes[1].x);
    assert_eq!(state.project().timeline, before, "the video is untouched");

    // It is in the player and selected, so that everything that edits a graphic edits it.
    let shown = state.project_snapshot();
    assert_eq!(shown.open_still.unwrap().still.id, still.id.0);
    assert_eq!(state.selection().clips(), [still.clip.id]);
    assert_eq!(shown.stills[0].about, "YouTube thumbnail, 1280 × 720");

    // One step takes back the still; the player shows the video again.
    must(&mut state, "undo", json!({}));
    assert!(state.project().stills.is_empty());
    assert_eq!(state.project_snapshot().open_still, None);
    assert!(state.selection().clips().is_empty());
}

#[test]
fn undoing_a_new_picture_of_a_design_shows_the_one_before() {
    let mut state = EditorState::with_audio(silent_factory());
    let size = json!({ "kind": "design", "width": 800, "height": 600 });
    must(&mut state, "new_project", size);
    let open = |state: &EditorState| state.project_snapshot().open_still.unwrap().still.id;
    let first = open(&state);
    must(&mut state, "copy_still", json!({ "still": first }));
    let copy = state.project().stills.last().unwrap().id.0;
    must(&mut state, "open_still", json!({ "still": copy }));
    must(&mut state, "undo", json!({}));
    assert_eq!(state.project().stills.len(), 1);
    assert_eq!(open(&state), first, "not an empty video");
}

#[test]
fn a_template_lies_over_the_picture_and_keeps_its_controls() {
    let (dir, mut state) = bench();
    let made = must(
        &mut state,
        "add_still",
        json!({ "purpose": "youtube", "template": "title", "at": 0, "title": "Fresh Bread" }),
    );
    let still = state.project().still(Id(made.created[0])).unwrap();
    let graphic = still.graphic().unwrap();
    assert!(matches!(graphic.nodes[0].kind, NodeKind::Image { .. }));
    let first = &graphic.controls[0];
    assert_eq!(graphic.control_value(first), json!("Fresh Bread"));
    let folder = dir.path().join("out");
    assert_eq!(export(&mut state, json!({ "folder": folder })), None);
    let picture = read(&folder.join("youtube-thumbnail.jpg"));
    assert_eq!((picture.width(), picture.height()), (3840, 2160));
}

#[test]
fn one_design_goes_into_other_sizes_and_each_is_changed_alone() {
    let (_dir, mut state) = bench();
    let first = add(&mut state, button("Card", "Buy", "youtube", [1280, 720]));
    let made = must(
        &mut state,
        "copy_still",
        json!({ "still": first.0, "purpose": "story" }),
    );
    let copy = state.project().still(Id(made.created[0])).unwrap();
    assert_eq!((copy.width, copy.height), (1080, 1920));
    let node = copy.graphic().unwrap().nodes[1].id;
    assert_ne!(
        state
            .project()
            .still(first)
            .unwrap()
            .graphic()
            .unwrap()
            .nodes[1]
            .id,
        node
    );
    let lost = call(
        &mut state,
        "copy_still",
        json!({ "still": first.0, "purpose": "tiktok" }),
    );
    assert!(
        lost.error.unwrap().contains("youtube"),
        "it names those there are"
    );
}

#[test]
fn a_set_that_breaks_a_rule_writes_nothing_and_names_the_file_and_the_rule() {
    let (dir, mut state) = bench();
    for (name, size) in [("One", [1206, 2622]), ("Two", [1000, 2000])] {
        let mut still = button(name, "Buy", "app_store_iphone", size);
        still.set = "Store".to_owned();
        add(&mut state, still);
    }
    let folder = dir.path().join("out");
    let wrong = export(&mut state, json!({ "folder": folder })).unwrap();
    assert!(
        wrong.contains("store/02-two.png: it has 1000 × 2000 pixels"),
        "{wrong}"
    );
    assert!(wrong.contains("1206 × 2622"), "{wrong}");
    assert!(!wrong.contains("01-one"), "{wrong}");
    assert!(!folder.exists());

    // A picture that can be seen through is refused by Apple, and by itself fine.
    let clear = state.project().stills[1].id;
    must(
        &mut state,
        "set_still",
        json!({ "still": clear.0, "width": 1179, "height": 2556, "background": "#00000000" }),
    );
    let wrong = export(&mut state, json!({ "folder": folder })).unwrap();
    assert!(wrong.contains("seen through"), "{wrong}");
    must(
        &mut state,
        "set_still",
        json!({ "still": clear.0, "purpose": "" }),
    );
    assert_eq!(export(&mut state, json!({ "folder": folder })), None);
    assert_eq!(files(&folder), ["store/01-one.png", "store/02-two.png"]);
    let two = read(&folder.join("store/02-two.png"));
    assert_eq!((two.width(), two.height()), (1179, 2556));
    assert_eq!(two.pixel(0, 0).unwrap()[3], 0);

    // What is there is not replaced without being asked.
    let wrong = export(&mut state, json!({ "folder": folder })).unwrap();
    assert!(wrong.contains("there already"), "{wrong}");
    assert_eq!(
        export(&mut state, json!({ "folder": folder, "replace": true })),
        None
    );
}

#[test]
fn a_wide_picture_is_cut_into_screens_that_line_up() {
    let (dir, mut state) = bench();
    let id = add(
        &mut state,
        button("Wide", "Buy", "app_store_iphone", [1206, 2622]),
    );
    must(
        &mut state,
        "set_still",
        json!({ "still": id.0, "slices": 3 }),
    );
    assert_eq!(state.project().still(id).unwrap().width, 3 * 1206);
    let folder = dir.path().join("out");
    let asked = json!({ "folder": folder, "anyway": true });
    assert_eq!(export(&mut state, asked), None);
    assert_eq!(files(&folder), ["wide-1.png", "wide-2.png", "wide-3.png"]);
    let parts: Vec<Frame> = (1..=3)
        .map(|n| read(&folder.join(format!("wide-{n}.png"))))
        .collect();
    assert!(
        parts
            .iter()
            .all(|part| (part.width(), part.height()) == (1206, 2622))
    );
    let red = |part: &Frame, x: u32| part.pixel(x, 1311).unwrap()[0] == 200;
    // The button is as wide as the design, from 0.3 to 0.7 of it, and goes over both seams.
    let row = |x: u32| red(&parts[(x / 1206) as usize], x % 1206);
    let edge = (0..3618).find(|x| row(*x)).unwrap();
    assert!((1..3617).contains(&edge));
    let last = (0..3618).rev().find(|x| row(*x)).unwrap();
    assert_eq!(
        edge + last,
        3617,
        "it stays in the middle of the whole picture"
    );
}

#[test]
fn a_translation_that_grows_out_of_its_button_is_reported() {
    let (dir, mut state) = bench();
    let id = add(&mut state, button("Card", "Buy", "youtube", [1280, 720]));
    let node = state.project().still(id).unwrap().graphic().unwrap().nodes[1].id;
    let mut say = |language: &str, text: &str| {
        let words = json!([{ "node": node.0, "text": text }]);
        let args = json!({ "still": id.0, "language": language, "words": words });
        must(&mut state, "translate_still", args);
    };
    say("fr", "Acheter");
    say("de", "Jetzt gleich im Geschäft kaufen und sparen");
    let folder = dir.path().join("out");
    let wrong = export(&mut state, json!({ "folder": folder })).unwrap();
    assert!(wrong.contains("de/card: \"Buy\" grows out"), "{wrong}");
    assert!(!wrong.contains("fr/"), "{wrong}");
    assert!(!folder.exists());
    let asked = json!({ "folder": folder, "anyway": true, "format": "webp" });
    let refused = export(&mut state, asked).unwrap();
    assert!(
        refused.contains("JPEG and PNG"),
        "rules hold in any case: {refused}"
    );
    assert_eq!(
        export(&mut state, json!({ "folder": folder, "anyway": true })),
        None
    );
    assert_eq!(files(&folder), ["card.jpg", "de/card.jpg", "fr/card.jpg"]);
    let german = read(&folder.join("de/card.jpg"));
    assert_ne!(german.data(), read(&folder.join("card.jpg")).data());
    // Without words the language is gone.
    let args = json!({ "still": id.0, "language": "de", "words": [] });
    must(&mut state, "translate_still", args);
    assert_eq!(state.project().still(id).unwrap().languages.len(), 1);
}

#[test]
fn an_open_still_is_shown_whatever_the_playhead_says() {
    let (_dir, mut state) = bench();
    let still = json!({ "purpose": "youtube", "at": 0, "title": "Bread" });
    must(&mut state, "add_still", still);
    state.seek_frame(100).unwrap();
    let wanted = state.request_preview().unwrap();
    let shown = state.preview().wait_for(wanted, Duration::from_secs(60));
    let shown = shown.unwrap().frame.unwrap();
    // The lines of the video that the thumbnail was made from, not an empty canvas.
    let row = (0..shown.width() / 4).map(|x| shown.pixel(x, shown.height() / 2).unwrap());
    let (dark, light) = (row.clone().map(|p| p[0]).min(), row.map(|p| p[0]).max());
    assert!(dark.unwrap() + 60 < light.unwrap(), "{dark:?} {light:?}");
}

/// Drags the selection of the open still by hand.
fn drag(state: &mut EditorState, from: [f64; 2], to: [f64; 2]) {
    let start = json!({ "grip": "move", "x": from[0], "y": from[1] });
    must(state, "start_drag", start);
    must(state, "drag_to", json!({ "x": to[0], "y": to[1] }));
    must(state, "end_drag", json!({}));
}

#[test]
fn a_still_is_edited_by_hand_in_its_own_size() {
    let (_dir, mut state) = bench();
    let made = must(&mut state, "add_still", json!({ "purpose": "story" }));
    let id = Id(made.created[0]);
    // The playhead of the video has nothing to say here.
    state.seek_frame(100).unwrap();
    let size = |state: &EditorState| {
        let still = state.project().still(id).unwrap();
        (still.width, still.height)
    };
    assert_eq!(size(&state), (1080, 1920));
    let corners = json!({ "tool": "rectangle", "x": 100, "y": 1500, "x2": 500, "y2": 1800 });
    must(&mut state, "draw_node", corners);
    let clips = |state: &EditorState| state.project().timeline.clip_count();
    assert_eq!(clips(&state), 1, "it was drawn into the video");
    let around = |state: &EditorState| state.inspector_snapshot().graphic.unwrap().around.unwrap();
    let before = around(&state);
    assert_eq!([before.x, before.y], [300.0, 1650.0]);
    drag(&mut state, [300.0, 1650.0], [400.0, 1450.0]);
    let after = around(&state);
    assert_eq!([after.x, after.y], [400.0, 1450.0]);
    assert_eq!(state.inspector_snapshot().playhead_in_clip, Some(0));
    // It is a picture: nothing in it moves.
    let still = |state: &EditorState| state.project().still(id).unwrap().clone();
    let whole = json!({ "slot": "in", "animation": "fade" });
    for (action, args) in [
        ("toggle_node_key", json!({ "path": "opacity" })),
        ("add_motion", json!({ "preset": "fade", "slot": "in" })),
        ("toggle_keyframe", json!({ "path": "opacity" })),
        ("set_animation", whole),
    ] {
        let refused = call(&mut state, action, args);
        let error = refused.error.unwrap();
        assert_eq!(error, "a still does not move", "{action}");
    }
    assert!(still(&state).clip.keyframes.is_empty());
    let shown = state.inspector_snapshot();
    let nodes = shown.graphic.unwrap().sections;
    let all = shown.sections.iter().chain(&nodes);
    assert!(all.flat_map(|s| &s.properties).all(|p| !p.keyframable));
    let faint = json!({ "path": "opacity", "value": 0.5 });
    must(&mut state, "set_property", faint);
    let moved = json!({ "path": "transform.position_x", "value": 40.0 });
    must(&mut state, "set_property", moved);
    let clip = still(&state).clip;
    assert_eq!((clip.opacity, clip.transform.position_x), (0.5, 40.0));
    must(&mut state, "open_still", json!({}));
    assert!(state.inspector_snapshot().graphic.is_none());
}

#[test]
fn what_moves_in_the_video_is_pasted_into_a_still_at_rest() {
    let (_dir, mut state) = bench();
    let corners = json!({ "tool": "rectangle", "x": 100, "y": 100, "x2": 500, "y2": 400 });
    must(&mut state, "draw_node", corners);
    let video = state.inspector_snapshot().clip.unwrap();
    must(&mut state, "toggle_node_key", json!({ "path": "opacity" }));
    let fade = json!({ "preset": "fade", "slot": "in" });
    must(&mut state, "add_motion", fade);
    must(&mut state, "arrange_nodes", json!({ "how": "copy" }));

    must(&mut state, "add_still", json!({ "purpose": "youtube" }));
    for how in ["paste", "duplicate"] {
        must(&mut state, "arrange_nodes", json!({ "how": how }));
    }
    let still = &state.project().stills[0];
    assert_eq!(still.graphic().unwrap().nodes.len(), 2);
    assert!(still.clip.keyframes.is_empty() && still.clip.animations.is_empty());

    must(&mut state, "open_still", json!({}));
    must(&mut state, "open_graphic", json!({ "clip": video }));
    must(&mut state, "arrange_nodes", json!({ "how": "paste" }));
    let clip = state.project().timeline.clip(Id(video)).unwrap();
    assert_eq!((clip.keyframes.len(), clip.animations.len()), (2, 2));
}

#[test]
fn asking_for_open_eyes_needs_the_model() {
    let (dir, mut state) = bench();
    state.set_config_dir(Some(dir.path().join("config")));
    let refused = call(&mut state, "find_moments", json!({ "eyes": true }));
    // Without a way to the network the message is all there is; the app has one and asks.
    assert!(!refused.ok);
    let error = refused.error.unwrap();
    assert!(error.contains("face_landmarker.task"), "{error}");
    let offer = state.model_offer(&["face-landmarker"]).unwrap().unwrap();
    assert_eq!(offer.bytes, 3_758_596);
    assert_eq!(state.project_snapshot().still_moments["state"], "idle");
}

#[test]
fn good_moments_are_found_in_the_background() {
    let (_dir, mut state) = bench();
    must(&mut state, "find_moments", json!({}));
    let limit = Instant::now() + Duration::from_secs(60);
    let told = loop {
        state.poll();
        let told = state.project_snapshot().still_moments;
        if told["state"] != "running" {
            break told;
        }
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(told["state"], "finished", "{told}");
    assert_eq!(told["moments"][0]["room"], "right", "{told}");
    assert_eq!(told["eyes"], false, "{told}");
    must(&mut state, "close_moments", json!({}));
    assert_eq!(state.project_snapshot().still_moments["state"], "idle");
}
