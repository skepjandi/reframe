#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Cropping a photo on the player, and the panels for light and colour on it.

use std::fs;
use std::path::PathBuf;

use reframe_core::graphic::Node;
use reframe_core::visual::HslRange;
use reframe_core::{ClipKind, Id};
use reframe_frame::Frame;
use reframe_session::audio_engine::silent_factory;
use reframe_session::drawing::{CropJson, GraphicJson};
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

struct Desk {
    state: EditorState,
    file: PathBuf,
    _dir: tempfile::TempDir,
}

/// A photo project of 400 by 200: the left half is red, the right one blue.
fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let mut picture = Frame::new(400, 200).unwrap();
    for y in 0..200 {
        for x in 0..400 {
            let color = if x < 200 {
                [200, 30, 30, 255]
            } else {
                [30, 30, 200, 255]
            };
            picture.set_pixel(x, y, color);
        }
    }
    let file = dir.path().join("Beach.jpg");
    fs::write(&file, reframe_media::encode_jpeg(&picture, 95).unwrap()).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    let folder = dir.path().join("project");
    let args = json!({ "kind": "photo", "photo": file, "folder": folder });
    must(&mut state, "new_project", args);
    must(&mut state, "open_graphic", json!({}));
    let id = node(&state).id;
    must(&mut state, "select_nodes", json!({ "nodes": [id.0] }));
    Desk {
        state,
        file,
        _dir: dir,
    }
}

fn node(state: &EditorState) -> Node {
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    graphic.nodes[0].clone()
}

fn size(state: &EditorState) -> (u32, u32) {
    let still = &state.project().stills[0];
    (still.width, still.height)
}

fn graphic(state: &EditorState) -> GraphicJson {
    state.inspector_snapshot().graphic.unwrap()
}

fn crop(state: &EditorState) -> CropJson {
    graphic(state).crop.expect("it is being cropped")
}

fn color(state: &mut EditorState, x: f64, y: f64) -> [u8; 3] {
    let picked = must(state, "pick_color", json!({ "x": x, "y": y }));
    let color: reframe_core::Rgba = picked["color"].as_str().unwrap().parse().unwrap();
    [color.r, color.g, color.b]
}

fn is_red([r, _, b]: [u8; 3]) -> bool {
    r > 150 && b < 90
}

#[test]
fn the_page_gets_as_large_as_what_is_left_of_the_photo_and_back() {
    let mut desk = desk();
    let state = &mut desk.state;
    let bytes = fs::read(&desk.file).unwrap();
    let before = state.project().stills.clone();
    must(state, "open_crop", json!({}));
    let shown = crop(state);
    assert_eq!(
        (shown.left, shown.right, shown.size),
        (0.0, 0.0, [400, 200])
    );
    must(state, "crop_photo", json!({ "right": 0.5 }));
    must(state, "crop_photo", json!({ "right": 0.5, "top": 0.1 }));
    // All of the photo is still seen, on a page of its size.
    assert_eq!(size(state), (400, 200));
    assert!(!is_red(color(state, 0.9, 0.5)));
    let frame = crop(state).frame;
    assert_eq!(
        (frame.x, frame.y, frame.width, frame.height),
        (200.0, 100.0, 400.0, 200.0)
    );
    must(state, "close_crop", json!({}));
    assert_eq!(size(state), (200, 180));
    assert!(is_red(color(state, 0.9, 0.5)));
    let own = node(state);
    assert_eq!((own.x, own.y, own.width), (0.0, 0.0, Some(200.0)));
    // Opened again the rest is still there.
    must(state, "open_crop", json!({}));
    assert_eq!(size(state), (400, 200));
    let again = crop(state);
    assert!(
        (again.right - 0.5).abs() < 1e-6 && (again.top - 0.1).abs() < 1e-6,
        "{again:?}"
    );
    must(state, "close_crop", json!({}));
    assert_eq!(size(state), (200, 180));
    // The second time changed nothing that has to be taken back twice, and the first was one step.
    let mut steps = 0;
    while state.project().stills != before {
        must(state, "undo", json!({}));
        steps += 1;
        assert!(steps < 4, "too many steps back");
    }
    assert!(fs::read(&desk.file).unwrap() == bytes);
}

#[test]
fn a_crop_keeps_its_shape_and_its_other_side() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_crop", json!({}));
    must(state, "crop_photo", json!({ "ratio": 1 }));
    let square = crop(state);
    assert_eq!(square.size, [200, 200]);
    assert!((square.left - 0.25).abs() < 1e-9, "{square:?}");
    // The right side is pulled in: the left one stays, and the height follows.
    must(state, "crop_photo", json!({ "right": 0.5, "ratio": 1 }));
    let smaller = crop(state);
    assert!((smaller.left - 0.25).abs() < 1e-9);
    assert_eq!(smaller.size, [100, 100]);
    assert!(
        (smaller.top - 0.25).abs() < 1e-9,
        "from the middle: {smaller:?}"
    );
    // The lower right corner far outside: as large as there is room.
    must(
        state,
        "crop_photo",
        json!({ "right": 0, "bottom": 0, "ratio": 1 }),
    );
    let largest = crop(state);
    assert_eq!(largest.size, [150, 150]);
    // Moved: both sides are given.
    must(state, "crop_photo", json!({ "left": 0.5, "right": 0.125 }));
    assert_eq!(crop(state).size, [150, 150]);
    // Nothing is never left.
    must(state, "crop_photo", json!({ "left": 5 }));
    assert!(crop(state).size[0] >= 8);
    assert!(!call(state, "crop_photo", json!({ "left": "far" })).ok);
}

#[test]
fn turned_and_mirrored_the_crop_stays_on_the_same_part() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_crop", json!({}));
    // The left, red half.
    must(state, "crop_photo", json!({ "right": 0.5 }));
    must(state, "turn_photo", json!({}));
    let turned = crop(state);
    assert_eq!(size(state), (200, 400));
    assert_eq!((turned.bottom, turned.right), (0.5, 0.0));
    assert!(is_red(color(state, 0.5, 0.1)) && !is_red(color(state, 0.5, 0.9)));
    // Upside down as it is seen.
    must(state, "flip_photo", json!({ "down": true }));
    assert_eq!(crop(state).top, 0.5);
    assert!(is_red(color(state, 0.5, 0.9)));
    must(state, "turn_photo", json!({ "left": true }));
    must(state, "close_crop", json!({}));
    assert_eq!(size(state), (200, 200));
    for (x, y) in [(0.1, 0.1), (0.9, 0.9)] {
        assert!(is_red(color(state, x, y)));
    }
}

#[test]
fn a_line_that_should_be_level_makes_it_level() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_crop", json!({}));
    // Falls to the right by about 5.7 degrees.
    must(
        state,
        "level_photo",
        json!({ "x": 100, "y": 100, "x2": 200, "y2": 110 }),
    );
    let level = crop(state).straighten;
    assert!((level + 5.71).abs() < 0.01, "{level}");
    // An upright one.
    must(state, "level_photo", json!({ "degrees": 0 }));
    must(
        state,
        "level_photo",
        json!({ "x": 100, "y": 0, "x2": 90, "y2": 100 }),
    );
    let level = crop(state).straighten;
    assert!((level + 5.71).abs() < 0.01, "{level}");
    assert!(
        !call(
            state,
            "level_photo",
            json!({ "x": 1, "y": 1, "x2": 1, "y2": 1 })
        )
        .ok
    );
}

#[test]
fn a_picture_among_others_is_cropped_in_its_place() {
    let mut desk = desk();
    let state = &mut desk.state;
    let asset = state.project().assets[0].id;
    let drawn =
        json!({ "tool": "image", "picture": asset.0, "x": 100, "y": 50, "x2": 200, "y2": 100 });
    must(state, "draw_node", drawn);
    let id = state.selected_nodes()[0];
    let place = |state: &EditorState| {
        let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
            panic!("no graphic");
        };
        let node = graphic.node(id).unwrap();
        [node.x, node.y, node.width.unwrap(), node.height.unwrap()]
    };
    let before = place(state);
    must(state, "open_crop", json!({}));
    must(state, "crop_photo", json!({ "left": 0.5, "bottom": 0.2 }));
    let after = place(state);
    let [x, y, w, h] = before;
    let expected = [x + w / 2.0, y, w / 2.0, h * 0.8];
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(near(after, expected), "{after:?} {expected:?}");
    // Something else is selected: that ends it. The page stays as it is.
    must(state, "select_nodes", json!({ "nodes": [] }));
    assert!(graphic(state).crop.is_none());
    assert_eq!(size(state), (400, 200));
}

#[test]
fn the_panels_of_a_clip_change_the_selected_photo() {
    let mut desk = desk();
    let state = &mut desk.state;
    let set = json!({ "path": "adjust.exposure", "value": 25 });
    must(state, "set_property", set);
    let shift = json!({ "range": "blue", "hue": 10, "saturation": 5, "luminance": 0 });
    must(state, "set_hsl", json!({ "shift": shift }));
    let curves = json!({ "master": [{ "x": 0, "y": 0.1 }, { "x": 1, "y": 1 }] });
    must(state, "set_curves", json!({ "curves": curves }));
    let filter = reframe_fx::filters::all()[0].id;
    must(
        state,
        "apply_filter",
        json!({ "filter": filter, "intensity": 0.5 }),
    );
    let photo = *node(state).photo.unwrap();
    assert_eq!(photo.adjustments.exposure, 25.0);
    assert_eq!(photo.adjustments.hsl[0].range, HslRange::Blue);
    assert_eq!(photo.adjustments.curves.master.len(), 2);
    assert_eq!(photo.filter.as_ref().unwrap().intensity, 0.5);
    let clip = &state.project().stills[0].clip;
    assert!(clip.filter.is_none() && clip.adjustments == Default::default());
    // And show what it has.
    let shown = state.inspector_snapshot();
    assert_eq!(shown.hsl[0]["hue"], 10.0);
    let rows = shown
        .sections
        .iter()
        .flat_map(|section| &section.properties);
    let row = rows
        .clone()
        .find(|row| row.path == "adjust.exposure")
        .unwrap();
    assert_eq!(row.value, 25.0);
    // Back at rest nothing is left behind.
    must(state, "set_curves", json!({ "curves": {} }));
    must(
        state,
        "set_hsl",
        json!({ "shift": { "range": "blue", "hue": 0, "saturation": 0, "luminance": 0 } }),
    );
    must(state, "remove_filter", json!({}));
    let photo = *node(state).photo.unwrap();
    assert!(photo.adjustments.hsl.is_empty() && photo.filter.is_none());
    assert_eq!(photo.adjustments.curves, Default::default());
    // With nothing selected they are about the graphic.
    must(state, "select_nodes", json!({ "nodes": [] }));
    must(
        state,
        "set_property",
        json!({ "path": "adjust.exposure", "value": 5 }),
    );
    assert_eq!(state.project().stills[0].clip.adjustments.exposure, 5.0);
}

#[test]
fn the_look_goes_to_another_picture_and_the_crop_does_not() {
    let mut desk = desk();
    let state = &mut desk.state;
    let first = node(state).id;
    must(
        state,
        "set_node",
        json!({ "path": "photo.adjustments.contrast", "value": 30 }),
    );
    must(
        state,
        "set_node",
        json!({ "path": "photo.crop.left", "value": 0.2 }),
    );
    must(state, "arrange_nodes", json!({ "how": "copy_style" }));
    let asset = state.project().assets[0].id;
    let drawn =
        json!({ "tool": "image", "picture": asset.0, "x": 100, "y": 50, "x2": 200, "y2": 100 });
    must(state, "draw_node", drawn);
    let second = state.selected_nodes()[0];
    assert_ne!(first, second);
    must(
        state,
        "set_node",
        json!({ "path": "photo.adjustments.grain", "value": 9 }),
    );
    must(state, "arrange_nodes", json!({ "how": "paste_style" }));
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    let photo = graphic.node(second).unwrap().photo.clone().unwrap();
    assert_eq!(
        (photo.adjustments.contrast, photo.adjustments.grain),
        (30.0, 0.0)
    );
    assert_eq!(photo.crop.left, 0.0);
}

#[test]
fn the_original_is_seen_while_it_is_asked_for() {
    let mut desk = desk();
    let state = &mut desk.state;
    let plain = color(state, 0.25, 0.5);
    must(
        state,
        "set_node",
        json!({ "path": "photo.adjustments.saturation", "value": -100 }),
    );
    let grey = color(state, 0.25, 0.5);
    assert!(grey[0].abs_diff(grey[2]) < 12, "{grey:?}");
    let revision = state.revision();
    must(state, "show_original", json!({}));
    assert_eq!(color(state, 0.25, 0.5), plain);
    must(state, "show_original", json!({ "on": false }));
    assert_eq!(color(state, 0.25, 0.5), grey);
    assert_eq!(state.revision(), revision);
}

#[test]
fn a_part_of_the_photo_is_changed_and_taken_away() {
    let mut desk = desk();
    let state = &mut desk.state;
    let set = |state: &mut EditorState, path: &str, value: Value| {
        must(state, "set_node", json!({ "path": path, "value": value }));
    };
    set(state, "photo.local.more", json!("circle"));
    set(state, "photo.local.0.mask.center_x", json!(0.25));
    set(state, "photo.local.0.adjustments.exposure", json!(40));
    set(state, "photo.local.0.mask.feather", json!(0));
    let photo = *node(state).photo.unwrap();
    assert_eq!(photo.local[0].adjustments.exposure, 40.0);
    assert_eq!(photo.local[0].mask.center_x, 0.25);
    assert!(color(state, 0.25, 0.5)[0] > 230, "lighter in the middle");
    assert!(color(state, 0.02, 0.05)[0] < 215, "and not in the corner");
    set(state, "photo.local.0.mask.shape", json!("none"));
    assert!(node(state).photo.unwrap().local.is_empty());
}

#[test]
fn without_the_model_a_cutout_is_offered_and_nothing_changes() {
    let mut desk = desk();
    let state = &mut desk.state;
    let before = state.revision();
    let refused = call(
        state,
        "set_node",
        json!({ "path": "photo.cutout", "value": true }),
    );
    assert!(!refused.ok && refused.error.unwrap().contains("u2netp"));
    assert_eq!(state.revision(), before);
}

#[test]
fn what_cannot_be_cropped_says_why() {
    let mut desk = desk();
    let state = &mut desk.state;
    for action in ["crop_photo", "turn_photo", "flip_photo"] {
        assert!(
            !call(state, action, json!({})).ok,
            "{action} without a crop"
        );
    }
    let drawn = json!({ "tool": "rectangle", "x": 1, "y": 1, "x2": 50, "y2": 50 });
    must(state, "draw_node", drawn);
    assert!(!call(state, "open_crop", json!({})).ok);
    let id = Id(node(state).id.0);
    must(
        state,
        "set_layer",
        json!({ "node": id.0, "set": { "locked": true } }),
    );
    assert!(!call(state, "open_crop", json!({ "node": id.0 })).ok);
}

#[test]
fn a_part_is_placed_by_its_handles_on_a_turned_photo_too() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_crop", json!({}));
    must(state, "turn_photo", json!({}));
    must(state, "flip_photo", json!({}));
    must(state, "close_crop", json!({}));
    must(
        state,
        "set_node",
        json!({ "path": "photo.local.more", "value": "circle" }),
    );
    let to = json!({ "part": 0, "x": 50, "y": 300, "width": 80, "height": 120, "rotation": 20 });
    must(state, "place_part", to);
    let shown = &graphic(state).parts[0].place;
    let place = [shown.x, shown.y, shown.width, shown.height, shown.rotation];
    let expected = [50.0, 300.0, 80.0, 120.0, 20.0];
    assert!(
        place
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "{place:?}"
    );
    assert!(!call(state, "place_part", json!({ "part": 3, "x": 1, "y": 1 })).ok);
}

/// A photo as a camera writes it: with its maker and the place.
fn with_camera_data(jpeg: &[u8]) -> Vec<u8> {
    let entry = |tag: u16, kind: u16, count: u32, value: [u8; 4]| {
        let mut out = tag.to_le_bytes().to_vec();
        out.extend(kind.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(value);
        out
    };
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0".to_vec();
    exif.extend(2u16.to_le_bytes());
    exif.extend(entry(0x010F, 2, 4, *b"Cam\0"));
    exif.extend(entry(0x8825, 4, 1, 38u32.to_le_bytes()));
    exif.extend([0; 4]);
    exif.extend(1u16.to_le_bytes());
    exif.extend(entry(0x0001, 2, 2, *b"N\0\0\0"));
    exif.extend([0; 4]);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend((exif.len() as u16 + 2).to_be_bytes());
    out.extend(exif);
    out.extend(&jpeg[2..]);
    out
}

#[test]
fn camera_data_goes_out_only_when_it_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let picture = Frame::filled(64, 48, [10, 90, 200, 255]).unwrap();
    let file = dir.path().join("Beach.jpg");
    let jpeg = reframe_media::encode_jpeg(&picture, 90).unwrap();
    fs::write(&file, with_camera_data(&jpeg)).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    let folder = dir.path().join("project");
    let args = json!({ "kind": "photo", "photo": file, "folder": folder });
    must(&mut state, "new_project", args);
    for (camera, maker, place) in [
        ("none", false, false),
        ("without_place", true, false),
        ("all", true, true),
    ] {
        for format in ["jpeg", "png", "webp"] {
            let out = dir.path().join(format!("{camera}-{format}"));
            let args = json!({ "folder": out, "format": format, "camera": camera });
            must(&mut state, "export_stills", args);
            let start = std::time::Instant::now();
            while state.export_status().state == ExportState::Running {
                assert!(start.elapsed().as_secs() < 20);
                state.poll();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let made = fs::read_dir(&out).unwrap().next().unwrap().unwrap().path();
            let data = reframe_media::camera_data(&made);
            let has = |tag: u16| {
                let tag = tag.to_le_bytes();
                data.as_ref()
                    .is_some_and(|data| data.windows(2).any(|two| two == tag))
            };
            assert_eq!(
                (has(0x010F), has(0x8825)),
                (maker, place),
                "{camera} {format}"
            );
        }
    }
    assert!(
        !call(
            &mut state,
            "export_stills",
            json!({ "folder": dir.path(), "camera": "some" })
        )
        .ok
    );
}

fn undo_steps(state: &mut EditorState) -> usize {
    let mut steps = 0;
    while must_undo(state) {
        steps += 1;
    }
    for _ in 0..steps {
        state.redo().unwrap();
    }
    steps
}

fn must_undo(state: &mut EditorState) -> bool {
    state.undo().unwrap()
}

#[test]
fn a_stroke_is_one_step_and_lies_where_the_pointer_was() {
    let mut desk = desk();
    let state = &mut desk.state;
    // Turned, so that the picture of the file lies otherwise than what is seen.
    must(state, "open_crop", json!({}));
    must(state, "turn_photo", json!({}));
    must(state, "close_crop", json!({}));
    let before = undo_steps(state);
    must(state, "open_brush", json!({ "for": "part" }));
    let look =
        |points: Value, on: bool| json!({ "points": points, "size": 20, "softness": 0, "on": on });
    must(state, "brush_stroke", look(json!([[50, 100, 1]]), false));
    must(
        state,
        "brush_stroke",
        look(json!([[90, 100, 1], [150, 100, 1]]), true),
    );
    let part = &node(state).photo.unwrap().local[0];
    let brush = part.brush.clone().unwrap();
    assert_eq!(brush.strokes.len(), 1);
    let points = &brush.strokes[0].points.0;
    // What is 100 down and 50 across in the turned picture is 100 across and 150 down in the file.
    assert_eq!(points.first().unwrap()[..2], [0.25, 0.75]);
    assert_eq!(points.last().unwrap()[..2], [0.25, 0.25]);
    assert!((brush.strokes[0].size - 0.1).abs() < 1e-9);
    must(state, "brush_stroke", look(json!([[20, 20, 0.5]]), false));
    let shown = graphic(state).brush.unwrap();
    assert_eq!(
        (shown.what.as_str(), shown.part, shown.strokes),
        ("part", Some(0), 2)
    );
    // The new part, and two strokes.
    assert_eq!(undo_steps(state), before + 3);
    // The brush stays at hand after a step back, but the stroke cannot go on.
    must(state, "undo", json!({}));
    assert_eq!(graphic(state).brush.unwrap().strokes, 1);
    let on = look(json!([[1, 1, 1]]), true);
    assert!(!call(state, "brush_stroke", on).ok);
}

#[test]
fn a_layer_is_hidden_in_part_turned_over_and_shown_again() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_brush", json!({ "for": "layer" }));
    let args = json!({ "points": [[10, 10, 1], [60, 60, 1]], "size": 30, "erase": true });
    must(state, "brush_stroke", args);
    let brush = node(state).brush.unwrap();
    assert!(brush.full && brush.strokes[0].erase);
    must(state, "turn_brush_over", json!({}));
    let brush = node(state).brush.unwrap();
    assert!(!brush.full && !brush.strokes[0].erase);
    must(state, "clear_brush", json!({ "full": true }));
    assert!(node(state).brush.is_none());
    must(state, "clear_brush", json!({ "full": false }));
    assert!(!node(state).brush.unwrap().full);
    must(state, "select_nodes", json!({ "nodes": [] }));
    assert!(graphic(state).brush.is_none());
}

#[test]
fn a_painting_is_made_when_there_is_none() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_brush", json!({ "for": "painting" }));
    let args = json!({ "points": [[200, 100, 1]], "size": 40, "color": "#ff0000" });
    must(state, "brush_stroke", args);
    let shown = graphic(state);
    assert_eq!(
        shown
            .layers
            .iter()
            .filter(|own| own.kind == "painting")
            .count(),
        1
    );
    // It is found where something is painted, and nowhere else.
    let painting = shown.nodes[0];
    must(state, "pick_node", json!({ "x": 200, "y": 100 }));
    assert_eq!(graphic(state).nodes, [painting]);
    must(state, "pick_node", json!({ "x": 20, "y": 100 }));
    assert_ne!(graphic(state).nodes, [painting]);
}

#[test]
fn a_repair_copies_from_where_it_was_told_or_finds_a_place() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_brush", json!({ "for": "clone" }));
    let args = json!({ "points": [[100, 100, 1]], "size": 20 });
    assert!(!call(state, "brush_stroke", args.clone()).ok);
    must(state, "take_from", json!({ "x": 180, "y": 100 }));
    must(state, "brush_stroke", args.clone());
    let from = node(state).photo.unwrap().repairs[0].from;
    assert!((from[0] - 0.2).abs() < 1e-6 && from[1].abs() < 1e-6);
    // The next stroke copies from as far away.
    must(
        state,
        "brush_stroke",
        json!({ "points": [[50, 50, 1]], "size": 20 }),
    );
    assert_eq!(node(state).photo.unwrap().repairs[1].from, from);
    // Near the border between red and blue it takes from the red side.
    must(state, "open_brush", json!({ "for": "heal" }));
    must(
        state,
        "brush_stroke",
        json!({ "points": [[175, 100, 1]], "size": 20 }),
    );
    let repairs = node(state).photo.unwrap().repairs;
    assert!(repairs[2].heal);
    assert!(
        175.0 + repairs[2].from[0] * 400.0 < 190.0,
        "{:?}",
        repairs[2].from
    );
    must(state, "clear_brush", json!({}));
    assert!(node(state).photo.unwrap().repairs.is_empty());
}

/// What the editor does for each new point, without drawing the picture.
#[test]
#[ignore = "measures"]
fn how_long_a_stroke_takes_after_many() {
    let mut desk = desk();
    let state = &mut desk.state;
    must(state, "open_brush", json!({ "for": "layer" }));
    let way = |from: usize, to: usize| -> Vec<[f64; 3]> {
        let point = |i: usize| {
            let t = i as f64 / 30.0;
            [200.0 + 150.0 * (t * 1.3).cos(), 100.0 + 80.0 * t.sin(), 1.0]
        };
        (from..to).map(point).collect()
    };
    for stroke in 0..500 {
        must(
            state,
            "brush_stroke",
            json!({ "points": way(stroke, stroke + 60), "size": 20 }),
        );
    }
    must(
        state,
        "brush_stroke",
        json!({ "points": way(0, 1), "size": 20 }),
    );
    let mut times = Vec::new();
    for step in 1..12 {
        let args =
            json!({ "points": way(step * 5, step * 5 + 5), "size": 20, "on": true }).to_string();
        let start = std::time::Instant::now();
        state.invoke_json("brush_stroke", &args);
        let done = start.elapsed();
        let snapshot = serde_json::to_string(&state.inspector_snapshot()).unwrap();
        times.push((done, start.elapsed() - done, snapshot.len()));
    }
    println!("{times:?}");
}
