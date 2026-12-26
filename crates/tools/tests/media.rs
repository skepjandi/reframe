#![allow(clippy::unwrap_used, clippy::panic)]
//! Tools that look, listen, run in the background and write files.

mod common;

use common::Bench;
use reframe_tools::{Call, Code, Effect, Part, Started};
use serde_json::{Value, json};

fn seconds(value: &Value) -> f64 {
    value.as_str().unwrap().parse().unwrap()
}

#[test]
fn a_file_is_seen_and_heard_before_it_is_placed() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let few = bench
        .call("look", json!({ "media": video, "at": ["1", "9"] }))
        .unwrap();
    let pictures = few
        .parts
        .iter()
        .filter(|p| matches!(p, Part::Jpeg(jpeg) if jpeg.starts_with(&[0xff, 0xd8])));
    assert_eq!(pictures.count(), 2);
    let many = bench
        .call("look", json!({ "media": video, "count": 30 }))
        .unwrap();
    assert_eq!(many.parts.len(), 2);
    assert!(many.untrusted, "pictures may show words");

    let heard = bench.ok("listen", json!({ "media": video }));
    assert!(heard["loudness_lufs"].as_f64().unwrap() < 0.0);
    assert_eq!(heard["to"], "10");
    let part = bench.ok(
        "listen",
        json!({ "media": video, "from": "4.5", "to": "5.5" }),
    );
    assert_eq!(part["loudness_lufs"], Value::Null);
    // Nothing of this touched the project.
    assert_eq!(bench.state.project().clip_count(), 0);
    assert_eq!(bench.fails("look", json!({})).code, Code::NotNow);
}

/// Two seconds, half of them a tone.
fn write_sound(path: &std::path::Path) {
    let samples = (0..96_000_u32).flat_map(|n| {
        let phase = f64::from(n) * 440.0 * std::f64::consts::TAU / 48_000.0;
        let loud = if n < 48_000 { 16_000.0 } else { 0.0 };
        ((phase.sin() * loud) as i16).to_le_bytes()
    });
    let samples: Vec<u8> = samples.collect();
    let size = samples.len() as u32;
    let mut file = b"RIFF".to_vec();
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(48_000_u32.to_le_bytes());
    file.extend(96_000_u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend(size.to_le_bytes());
    file.extend(samples);
    std::fs::write(path, file).unwrap();
}

#[test]
fn a_file_with_sound_only_is_heard_whole_and_in_part() {
    let mut bench = Bench::new();
    let file = bench.folder.path().join("tone.wav");
    write_sound(&file);
    let sound = bench.state.import_media(&[file]).unwrap().imported[0].0;
    let heard = bench.ok("listen", json!({ "media": sound }));
    assert!(heard["loudness_lufs"].as_f64().unwrap() < 0.0);
    assert_eq!(heard["to"], "2");
    let part = bench.ok("listen", json!({ "media": sound, "from": "0", "to": "1" }));
    assert!(part["true_peak_dbtp"].as_f64().unwrap() > -10.0);
    let error = bench.fails("look", json!({ "media": sound }));
    assert!(error.message.contains("no picture"), "{error}");
}

#[test]
fn every_export_preset_of_the_catalogue_can_be_exported() {
    let mut bench = Bench::new();
    let found = bench.ok("list_catalog", json!({ "of": "export_presets" }));
    let offered = found["items"].as_array().unwrap();
    assert!(offered.iter().any(|preset| preset["id"] == "mp4-h264"));
    assert!(offered.iter().all(|preset| preset["id"] != "png-sequence"));
    for preset in offered {
        // Refused for the empty timeline, and for no other reason.
        let error = bench.fails("export", json!({ "name": "a", "preset": preset["id"] }));
        assert_ne!(error.field.as_deref(), Some("preset"), "{error}");
    }
    let error = bench.fails("export", json!({ "name": "a", "preset": "png-sequence" }));
    assert!(error.message.contains("in the editor"), "{error}");
}

#[test]
fn a_missing_file_is_named_without_the_folders_of_the_computer() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video }]));
    let project = bench.folder.path().join("project");
    std::fs::remove_file(project.join("media").join("beach.mp4")).unwrap();
    let private = bench.folder.path().file_name().unwrap().to_str().unwrap();
    let private = private.to_owned();
    for (tool, arguments) in [
        ("look", json!({ "at": ["1"] })),
        ("listen", json!({})),
        ("export", json!({ "name": "cut" })),
    ] {
        let error = bench.fails(tool, arguments);
        assert!(error.message.contains("beach.mp4"), "{tool}: {error}");
        assert!(!error.message.contains(&private), "{tool}: {error}");
    }
}

#[test]
fn a_short_part_can_be_watched_with_its_sound() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let watched = bench.call("watch", json!({ "media": video, "from": "1", "to": "2.5" }));
    let watched = watched.unwrap();
    let Part::Mp4(file) = &watched.parts[1] else {
        panic!("no video: {watched:?}");
    };
    let kept = tempfile::NamedTempFile::with_suffix(".mp4").unwrap();
    std::fs::write(kept.path(), file).unwrap();
    let info = reframe_media::probe(kept.path()).unwrap();
    let seconds = info.duration.as_secs_f64();
    assert!((1.4..=1.6).contains(&seconds), "{seconds}");
    let picture = info.video.as_ref().unwrap();
    assert!(picture.width.max(picture.height) <= 480 && info.audio.is_some());
    let fails = |bench: &mut Bench, from, to| {
        let error = bench.fails("watch", json!({ "media": video, "from": from, "to": to }));
        error.field.unwrap()
    };
    assert_eq!(fails(&mut bench, "3", "3"), "from");
    let whole = json!({ "do": "add_media", "media": video });
    bench.edit(json!([whole, whole, whole, whole]));
    let error = bench.fails("watch", json!({ "from": "0", "to": "31" }));
    assert_eq!(error.field.as_deref(), Some("to"));
}

#[test]
fn the_timeline_is_seen_as_it_is_cut() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video, "from": "8", "to": "10" }]));
    let error = bench.fails("look", json!({ "at": ["2.5"] }));
    assert_eq!(error.field.as_deref(), Some("at"));
    assert_eq!(
        bench.fails("look", json!({ "count": 37 })).field.as_deref(),
        Some("count")
    );
    assert_eq!(
        bench
            .call("look", json!({ "count": 3 }))
            .unwrap()
            .parts
            .len(),
        4
    );
}

#[test]
fn a_tool_that_takes_long_belongs_to_the_turn() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let made = bench.edit(json!([{ "do": "add_media", "media": video, "as": "a" }]));
    let clip = &made["made"]["a"]["id"];
    let marks = json!({ "label": "Mark pauses", "edit": { "do": "mark_silences", "clip": clip, "seconds": 0.5 } });
    bench.ok("smart_edit", marks);
    let history = bench.ok("history", json!({}));
    assert_eq!(history["newest_first"][0]["step"], "Mark pauses");
    assert_eq!(history["newest_first"][0]["by"], "this turn");
    let turn = bench.turn.clone();
    assert_eq!(bench.state.undo_turn(&turn).unwrap(), 2);
    // The user stopped the turn with that.
    let error = bench.fails(
        "smart_edit",
        json!({ "label": "x", "edit": { "do": "find_shorts", "media": video } }),
    );
    assert_eq!(error.code, Code::NotNow);
}

#[test]
fn speech_needs_a_model_and_the_answer_says_so_without_a_path() {
    let mut bench = Bench::new();
    let models = tempfile::tempdir().unwrap();
    bench.state.set_models_dir(models.path().to_path_buf());
    let video = bench.video.0;
    let error = bench.fails("get_transcript", json!({ "media": video }));
    assert_eq!(error.code, Code::Missing);
    let ask = json!({ "label": "Write down", "edit": { "do": "transcribe", "media": video } });
    let error = bench.fails("smart_edit", ask);
    assert_eq!(error.code, Code::Missing);
    let place = models.path().display().to_string();
    assert!(!format!("{error:?}").contains(&place), "{error:?}");
}

#[test]
fn an_export_lands_in_the_project() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video, "to": "1" }]));
    let done = bench.ok("export", json!({ "name": "Cut 1" }));
    assert_eq!(done["exported"], "exports/Cut 1.mp4");
    let file = bench.folder.path().join("project/exports/Cut 1.mp4");
    assert!(file.metadata().unwrap().len() > 1000);
    let done = bench.ok("export", json!({ "name": "Cut 1", "preset": "wav" }));
    assert_eq!(done["exported"], "exports/Cut 1.wav");
    let error = bench.fails("export", json!({ "name": "../out" }));
    assert_eq!(error.field.as_deref(), Some("name"));
}

#[test]
fn media_and_captions_are_found_by_what_is_in_them() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let found = bench.ok("find_media", json!({ "query": "BEACH", "kind": "video" }));
    assert_eq!(found["media"][0]["media"], video);
    assert_eq!(seconds(&found["media"][0]["duration"]), 10.0);
    assert!(
        bench.ok("find_media", json!({ "query": "forest" }))["media"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    bench.edit(json!([
        { "do": "add_media", "media": video },
        { "do": "add_caption", "text": "Down to the water", "from": "3", "to": "5" }
    ]));
    let captions = json!({ "from": "4", "to": "6", "captions": true });
    let lines = bench.ok("get_transcript", captions);
    assert_eq!(lines["lines"][0]["text"], "Down to the water");
    // The caption stays with the clip that is heard, so it is found through the file as well.
    let found = bench.ok("find_media", json!({ "query": "water" }));
    assert_eq!(found["media"][0]["said"][0]["from"], "3");
    let project = bench.ok("get_project", json!({ "from": "2", "to": "3" }));
    assert_eq!(project["clips"][0]["name"], "beach.mp4");
    assert_eq!(project["duration"], "10");
}

#[test]
fn the_user_is_shown_things_and_asked() {
    let mut bench = Bench::new();
    let made = bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "as": "a" }]));
    let clip = &made["made"]["a"]["id"];
    let revision = bench.state.revision();
    bench.ok("show_user", json!({ "at": "4", "clips": [clip] }));
    assert_eq!(bench.state.playhead().as_secs_f64(), 4.0);
    assert_eq!(bench.state.revision(), revision, "showing is no edit");
    let question = json!({ "question": "Which?", "options": ["A", "B"] });
    let asked = bench.start("ask_user", &question).ok();
    assert!(matches!(asked, Some(Started::Ask(question)) if question.options == ["A", "B"]));
    assert!(Call::parse("ask_user", &json!({ "question": "Which?" })).is_err());
}

#[test]
fn the_effect_of_a_call_is_known_before_it_runs() {
    let effect = |name: &str, arguments: Value| Call::parse(name, &arguments).unwrap().effect();
    let edits = json!({ "label": "x", "base_revision": 0, "edits": [] });
    assert_eq!(effect("apply_edits", edits), Effect::Edit);
    let trial = json!({ "label": "x", "base_revision": 0, "edits": [], "dry_run": true });
    assert_eq!(effect("apply_edits", trial), Effect::Read);
    assert_eq!(effect("history", json!({})), Effect::Read);
    assert_eq!(
        effect("history", json!({ "undo_own_turn": true })),
        Effect::Edit
    );
    assert_eq!(effect("export", json!({ "name": "x" })), Effect::File);
}

/// Finds the left half of every picture.
struct LeftHalf;

impl reframe_session::pick::Finder for LeftHalf {
    fn find(
        &self,
        _: &str,
        _: &dyn Fn() -> reframe_session::error::Result<reframe_frame::Frame>,
        points: &[reframe_neural::choose::Point],
        _: Option<[f64; 4]>,
    ) -> reframe_session::error::Result<Option<reframe_session::pick::Shape>> {
        let [point] = points else {
            return Ok(None);
        };
        assert!(
            (point.at[0] - 0.25).abs() < 1e-6 && (point.at[1] - 0.5).abs() < 1e-6,
            "{point:?}"
        );
        let corners = [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0], [0.0, 0.0]];
        let points = corners.map(|[x, y]| [x, y, 1.0]).to_vec();
        Ok(Some(reframe_session::pick::Shape {
            outlines: vec![reframe_core::graphic::brush::Stroke {
                points: reframe_core::graphic::brush::Track(points),
                size: 0.002,
                softness: 0.0,
                strength: 1.0,
                erase: false,
                area: true,
                color: None,
            }],
            bounds: [0.0, 0.0, 0.5, 1.0],
        }))
    }
}

#[test]
fn an_agent_points_at_a_thing_and_it_becomes_a_layer() {
    let mut bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("two.png");
    let picture = reframe_frame::Frame::filled(400, 200, [90, 120, 60, 255]).unwrap();
    std::fs::write(&file, reframe_media::encode_png(&picture).unwrap()).unwrap();
    let media = bench.state.import_media(&[file]).unwrap().imported[0];
    bench.edit(json!([{ "do": "still", "width": 1000, "height": 800, "name": "Card" }]));
    let clip = bench.state.project().stills[0].clip.id.0;
    let place = json!([{ "do": "place", "media": media.0, "name": "photo", "x": 100, "y": 200, "width": 800, "height": 400 }]);
    let revision = bench.state.revision();
    bench.ok(
        "edit_graphic",
        json!({ "label": "Photo", "base_revision": revision, "clip": clip, "edits": place }),
    );

    let ask = |more: serde_json::Value| {
        let mut edit = json!({ "do": "pick_thing", "clip": clip, "node": "photo", "then": "layer", "name": "left" });
        for (key, value) in more.as_object().unwrap() {
            edit[key] = value.clone();
        }
        json!({ "label": "Lift it out", "edit": edit })
    };
    let models = tempfile::tempdir().unwrap();
    bench.state.set_models_dir(models.path().to_path_buf());
    let error = bench.fails("smart_edit", ask(json!({ "on": [[300, 400]] })));
    assert_eq!(error.code, Code::Missing);
    bench.state.set_finder(std::sync::Arc::new(LeftHalf));
    let error = bench.fails("smart_edit", ask(json!({ "on": [[30, 400]] })));
    assert_eq!(error.code, Code::InvalidValue);
    let error = bench.fails("smart_edit", ask(json!({ "frame": [1, 2, 3] })));
    assert_eq!(error.field.as_deref(), Some("frame"));
    bench.ok("smart_edit", ask(json!({ "on": [[300, 400]] })));
    let graphic = bench.state.project().stills[0].graphic().unwrap();
    let left = graphic
        .nodes
        .iter()
        .find(|node| node.name == "left")
        .unwrap();
    assert!(left.by_agent && left.brush.is_some());
    assert!(left.x == 100.0 && left.width.unwrap() < 430.0, "{left:?}");
    assert!(
        bench.state.selected_nodes().is_empty(),
        "the user's selection is theirs"
    );
}

/// Reads one line in the upper part of every picture, and one of which it is not sure.
struct TwoLines;

impl reframe_session::pick::Reader for TwoLines {
    fn read(
        &self,
        _: &reframe_frame::Frame,
        _: &dyn Fn() -> bool,
    ) -> reframe_session::error::Result<Vec<reframe_neural::read::Line>> {
        let line = |text: &str, sure, y: f64| reframe_neural::read::Line {
            text: text.to_owned(),
            sure,
            corners: [[20.0, y], [380.0, y], [20.0, y + 60.0], [380.0, y + 60.0]],
        };
        Ok(vec![line("HI", 0.99, 20.0), line("H?", 0.4, 110.0)])
    }
}

#[test]
fn an_agent_takes_a_flat_picture_apart_and_is_told_what_is_left_in_it() {
    let mut bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("flyer.png");
    let mut picture = reframe_frame::Frame::filled(400, 200, [20, 40, 90, 255]).unwrap();
    for y in 35..65 {
        for x in (100..120).chain(140..160).chain(200..215) {
            picture.set_pixel(x, y, [250, 250, 250, 255]);
        }
    }
    std::fs::write(&file, reframe_media::encode_png(&picture).unwrap()).unwrap();
    let media = bench.state.import_media(&[file]).unwrap().imported[0];
    bench.edit(json!([{ "do": "still", "width": 400, "height": 200, "name": "Flyer" }]));
    let clip = bench.state.project().stills[0].clip.id.0;
    let place = json!([{ "do": "place", "media": media.0, "name": "flyer", "x": 0, "y": 0, "width": 400, "height": 200 }]);
    let revision = bench.state.revision();
    bench.ok(
        "edit_graphic",
        json!({ "label": "Flyer", "base_revision": revision, "clip": clip, "edits": place }),
    );
    bench.state.set_reader(std::sync::Arc::new(TwoLines));
    let ask = json!({ "label": "Take it apart", "edit": { "do": "take_apart", "clip": clip, "node": "flyer" } });
    let told = bench.ok("smart_edit", ask);
    assert_eq!(
        told["result"]["still_in_the_picture"],
        json!(["H?"]),
        "{told}"
    );
    let graphic = bench.state.project().stills[0].graphic().unwrap();
    let text = graphic.nodes.iter().find(|node| node.name == "HI").unwrap();
    assert!(text.by_agent && text.y > 20.0 && text.y < 60.0, "{text:?}");
}
