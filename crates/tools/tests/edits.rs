#![allow(clippy::unwrap_used, clippy::panic)]
//! Batches of edits as a model writes them, on a real project.

mod common;

use common::Bench;
use reframe_core::project::TrackKind;
use reframe_tools::Code;
use serde_json::{Value, json};

#[test]
fn a_batch_builds_a_video_with_names() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let done = bench.edit(json!([
        { "do": "add_media", "media": video, "from": "2", "to": "4", "as": "first" },
        { "do": "add_media", "media": video, "from": "6", "to": "8", "as": "second" },
        { "do": "transition", "clip": "$second", "side": "start", "transition": "fade", "duration": "0.5" },
        { "do": "add_text", "text": "Hello", "at": "1", "duration": "2", "as": "title",
          "changes": [{ "property": "text.size", "value": 12 }, { "property": "transform.position_y", "value": 5 }] },
        { "do": "keyframes", "clip": "$title", "property": "opacity",
          "keys": [{ "at": 1, "value": 0 }, { "at": "1.5", "value": 1, "ease": "ease_out" }] },
        { "do": "add_marker", "at": "30f", "label": "here" }
    ]));
    assert_eq!(done["duration"], "4");
    assert_eq!(done["made"]["second"]["from"], "2");
    assert_eq!(bench.spans(0).len(), 2);
    let title = done["made"]["title"]["id"].as_u64().unwrap();
    let read = bench.ok("get_clips", json!({ "clips": [title] }));
    let clip = &read["clips"][0];
    assert_eq!(clip["properties"]["text.size"], 12.0);
    assert_eq!(clip["properties"]["transform.position_y"], 5.0);
    assert_eq!(clip["keyframes"]["opacity"][1]["at"], "1.5");
    // One step of the history for all of it.
    let history = bench.ok("history", json!({}));
    assert_eq!(history["newest_first"][0]["by"], "this turn");
    assert_eq!(history["newest_first"][1]["by"], "the user");
    let back = bench.ok("history", json!({ "undo_own_turn": true }));
    assert_eq!(back["undone"], 1);
    assert_eq!(bench.state.project().clip_count(), 0);
    // The turn goes on after it took itself back.
    bench.edit(json!([{ "do": "add_media", "media": video }]));
}

#[test]
fn a_batch_that_fails_changes_nothing_and_says_where() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let marker = json!({ "do": "add_marker", "at": "1" });
    let error = bench.edit_fails(json!([
        { "do": "add_media", "media": video, "as": "a" },
        marker, marker, marker, marker, marker,
        { "do": "split", "clip": "$a", "at": "10" },
        marker
    ]));
    assert_eq!((error.edit, error.field.as_deref()), (Some(7), Some("at")));
    assert!(error.message.contains("from 0 to 10"), "{}", error.message);
}

#[test]
fn mistakes_come_with_what_would_have_been_right() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let made = bench.edit(json!([{ "do": "add_media", "media": video, "as": "a" }]));
    let clip = made["made"]["a"]["id"].as_u64().unwrap();
    let cases = [
        (
            json!({ "do": "delete", "clips": [clip + 1] }),
            "clips",
            clip.to_string(),
        ),
        (
            json!({ "do": "delete", "clips": ["$b"] }),
            "clips",
            String::new(),
        ),
        (
            json!({ "do": "add_media", "media": 999 }),
            "media",
            video.to_string(),
        ),
        (
            json!({ "do": "transition", "clip": clip, "side": "end", "transition": "fadde" }),
            "transition",
            "fade".to_owned(),
        ),
        (
            json!({ "do": "filter", "clips": [clip], "filter": "no such" }),
            "filter",
            String::new(),
        ),
        (
            json!({ "do": "set", "clips": [clip], "changes": [{ "property": "opacty", "value": 1 }] }),
            "opacty",
            "opacity".to_owned(),
        ),
        (
            json!({ "do": "keyframes", "clip": clip, "property": "blend", "keys": [{ "at": 1, "value": 1 }] }),
            "property",
            String::new(),
        ),
        (json!({ "do": "canvas", "fps": 31.0 }), "fps", String::new()),
    ];
    for (edit, field, choice) in cases {
        let error = bench.edit_fails(json!([edit]));
        assert_eq!(error.field.as_deref(), Some(field), "{edit}: {error:?}");
        if !choice.is_empty() {
            assert_eq!(error.choices[0], choice, "{edit}");
        }
    }
    let error = bench.fails("aply_edits", json!({}));
    assert_eq!(
        (error.code, error.choices[0].as_str()),
        (Code::UnknownTool, "apply_edits")
    );
    let error = bench.fails("get_clips", json!({ "clip": 1 }));
    assert_eq!(error.code, Code::InvalidArguments);
    assert!(error.message.contains("clip"));
}

#[test]
fn removing_a_part_closes_the_gap_on_every_track() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video }]));
    bench.edit(json!([
        { "do": "add_text", "text": "before", "at": "1", "duration": "1" },
        { "do": "add_text", "text": "across", "at": "3", "duration": "2" },
        { "do": "add_text", "text": "after", "at": "7", "duration": "1" },
        { "do": "add_caption", "text": "gone", "from": "4.2", "to": "4.8" },
        { "do": "add_marker", "at": "4.5", "label": "gone" },
        { "do": "add_marker", "at": "9", "label": "kept" }
    ]));
    bench.edit(json!([{ "do": "remove_range", "from": "4", "to": "6" }]));
    assert_eq!(bench.spans(0), [(0.0, 4.0), (4.0, 8.0)]);
    let project = bench.state.project();
    let texts = project.timeline.tracks();
    let texts = texts
        .into_iter()
        .filter(|(_, kind)| *kind == TrackKind::Overlay);
    let mut spans: Vec<(f64, f64)> = texts
        .flat_map(|(track, _)| &track.clips)
        .map(|c| (c.start.as_secs_f64(), c.duration.as_secs_f64()))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(spans, [(1.0, 1.0), (3.0, 1.0), (5.0, 1.0)]);
    assert!(project.placed_cues().is_empty());
    let markers: Vec<f64> = project
        .markers
        .iter()
        .map(|m| m.time.as_secs_f64())
        .collect();
    assert_eq!(markers, [7.0]);
}

#[test]
fn a_dry_run_tells_and_does_not_do() {
    let mut bench = Bench::new();
    let before = bench.state.project().clone();
    let told = bench.ok(
        "apply_edits",
        json!({
            "label": "Try", "base_revision": bench.state.revision(), "dry_run": true,
            "edits": [{ "do": "add_media", "media": bench.video.0 }]
        }),
    );
    assert_eq!(
        (&told["duration"], &told["dry_run"]),
        (&json!("10"), &json!(true))
    );
    assert_eq!(bench.state.project(), &before);
}

#[test]
fn an_edit_of_the_user_in_between_is_told() {
    let mut bench = Bench::new();
    let made = bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "as": "a" }]));
    let clip = made["made"]["a"]["id"].as_u64().unwrap();
    let seen = bench.state.revision();
    let set = json!({ "clip": clip, "path": "opacity", "value": 0.5 });
    assert!(bench.state.invoke("set_property", &set).ok);
    let error = bench.fails(
        "apply_edits",
        json!({ "label": "x", "base_revision": seen, "edits": [{ "do": "delete", "clips": [clip] }] }),
    );
    assert_eq!(error.code, Code::Stale);
}

/// Every edit of the vocabulary once, so that none is only a schema.
#[test]
fn every_edit_works() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let batch = r##"[
        { "do": "rename", "name": "Beach" },
        { "do": "canvas", "aspect": "landscape16x9" },
        { "do": "canvas", "width": 128, "height": 72, "fps": 29.97 },
        { "do": "canvas", "fps": 30 },
        { "do": "background", "color": "#102030" },
        { "do": "background", "blur": 20 },
        { "do": "magnet", "on": true },
        { "do": "script", "text": "Read this" },
        { "do": "add_media", "media": VIDEO, "as": "a" },
        { "do": "split", "clip": "$a", "at": "5", "as": "b" },
        { "do": "trim", "clip": "$b", "start": "6", "end": "9" },
        { "do": "duplicate", "clip": "$b", "as": "c" },
        { "do": "freeze", "clip": "$a", "at": "2", "duration": "1", "as": "still" },
        { "do": "delete", "clips": ["$still"] },
        { "do": "add_track", "kind": "overlay", "as": "top" },
        { "do": "add_media", "media": VIDEO, "at": "0", "to": "3", "track": "$top", "as": "over" },
        { "do": "move", "clip": "$over", "to": "1" },
        { "do": "move_by", "clips": ["$over"], "by": "-0.5" },
        { "do": "move_track", "track": "$top", "index": 0 },
        { "do": "set_track", "track": "$top", "muted": true, "hidden": false },
        { "do": "set", "clips": ["$over", "$a"], "changes": [
            { "property": "blend", "value": "screen" }, { "property": "audio.fade_in", "value": 0.2 },
            { "property": "adjust.exposure", "value": 10 } ] },
        { "do": "keyframes", "clip": "$over", "property": "transform.scale_x",
          "keys": [{ "at": "0.5", "value": 1 }, { "at": "2", "value": 1.5 }] },
        { "do": "remove_keyframes", "clip": "$over", "property": "transform.scale_x" },
        { "do": "curves", "clip": "$a", "master": [{ "x": 0, "y": 0.1 }, { "x": 1, "y": 0.9 }] },
        { "do": "hsl", "clip": "$a", "range": "red", "saturation": 20 },
        { "do": "mask", "clip": "$over", "shape": "circle" },
        { "do": "mask", "clip": "$over" },
        { "do": "chroma_key", "clip": "$over", "color": "#00ff00" },
        { "do": "chroma_key", "clip": "$over" },
        { "do": "animation", "clip": "$over", "slot": "in", "animation": "fade" },
        { "do": "animation", "clip": "$over", "slot": "in" },
        { "do": "transition", "clip": "$a", "side": "end", "transition": "fade" },
        { "do": "transition", "clip": "$a", "side": "end" },
        { "do": "extract_audio", "clip": "$over", "as": "sound" },
        { "do": "sync_link", "clip": "$over" },
        { "do": "unlink", "clips": ["$over", "$sound"] },
        { "do": "link", "clips": ["$over", "$sound"] },
        { "do": "add_text", "text": "One", "at": "0", "duration": "1", "as": "one" },
        { "do": "add_text", "text": "Two", "at": "4", "duration": "1", "as": "two" },
        { "do": "group", "clips": ["$one", "$two"], "name": "titles" },
        { "do": "ungroup", "clip": "$one" },
        { "do": "follow", "item": "$one", "on": true },
        { "do": "make_compound", "clips": ["$one", "$two"], "as": "both" },
        { "do": "open_compound", "clip": "$both" },
        { "do": "add_marker", "at": "1", "label": "m", "color": "#ff0000", "as": "m" },
        { "do": "move_marker", "marker": "$m", "to": "2" },
        { "do": "remove_markers", "markers": ["$m"] },
        { "do": "remove_range", "from": "6", "to": "6.5" },
        { "do": "import_captions", "format": "srt", "text": "1\n00:00:00,000 --> 00:00:01,000\nHi\n" },
        { "do": "add_caption", "text": "There is more", "from": "1", "to": "3", "as": "cue" },
        { "do": "set_caption", "caption": "$cue", "text": "Said twice", "to": "2.5" },
        { "do": "split_caption", "caption": "$cue", "at": "2" },
        { "do": "join_caption", "caption": "$cue" },
        { "do": "style_captions", "changes": [{ "property": "color", "value": "#ffff00" }, { "property": "outline_color", "value": "none" }] },
        { "do": "attach_captions" },
        { "do": "remove_captions", "captions": ["$cue"] },
        { "do": "remove_all_captions" },
        { "do": "add_track", "kind": "audio", "as": "spare" },
        { "do": "remove_track", "track": "$spare" },
        { "do": "brand_kit", "kit": "studio" },
        { "do": "add_chart", "data": "Day,Waves\nMon,3\nTue,5", "kind": "line", "at": "0", "duration": "2", "as": "chart" },
        { "do": "set_chart", "clip": "$chart", "data": "Day,Waves\nMon,4", "values": true },
        { "do": "add_template", "template": "lower-third", "at": "2", "duration": "2", "as": "name",
          "values": [{ "control": "Name", "value": "Ada" }] },
        { "do": "set_controls", "clip": "$name", "values": [{ "control": "Role", "value": "Surfer" }] },
        { "do": "brief", "purpose": "Show the beach", "aspect": "vertical9x16" }
    ]"##;
    let batch: serde_json::Value =
        serde_json::from_str(&batch.replace("VIDEO", &video.to_string())).unwrap();
    bench.edit(batch.clone());
    let used: std::collections::BTreeSet<&str> = batch
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| edit["do"].as_str().unwrap())
        .collect();
    // These need a picture file, a colour table, a catalogue entry, a model, a note or a still, and
    // are tested below or in stills.rs.
    let apart = [
        "add_sticker",
        "lut",
        "add_effect",
        "remove_effect",
        "move_effect",
        "filter",
        "camera_move",
        "device",
        "cutout",
        "smooth_slow_motion",
        "answer_note",
        "add_from_library",
        "still",
        "translate_still",
        "remove_still",
    ];
    let page = reframe_tools::reference();
    let section = page.split("`edits`, by `do`:").nth(1).unwrap();
    let section = section.split("\n## ").next().unwrap();
    let words = section
        .lines()
        .filter_map(|l| l.strip_prefix("| `")?.split('`').next());
    for word in words.filter(|word| *word != "do") {
        assert!(
            used.contains(word) || apart.contains(&word),
            "{word} is not tested"
        );
    }
}

#[test]
fn looks_from_the_catalogue_can_be_put_on_a_clip() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let first = |bench: &mut Bench, of: &str| {
        let list = bench.ok("list_catalog", json!({ "of": of }));
        let item = list["items"][0].clone();
        item["id"].as_str().or(item.as_str()).unwrap().to_owned()
    };
    let (effect, filter, camera) = (
        first(&mut bench, "effects"),
        first(&mut bench, "filters"),
        first(&mut bench, "camera_moves"),
    );
    let made = bench.edit(json!([
        { "do": "add_media", "media": video, "as": "a" },
        { "do": "add_effect", "clip": "$a", "effect": effect, "as": "one" },
        { "do": "add_effect", "clip": "$a", "effect": effect, "as": "two" },
        { "do": "move_effect", "clip": "$a", "effect": "$two", "index": 0 },
        { "do": "remove_effect", "clip": "$a", "effect": "$one" },
        { "do": "filter", "clips": ["$a"], "filter": filter, "intensity": 0.5 },
        { "do": "camera_move", "clip": "$a", "preset": camera },
        { "do": "camera_move", "clip": "$a" },
        { "do": "smooth_slow_motion", "clip": "$a" },
        { "do": "lut", "clip": "$a" },
        { "do": "add_media", "media": video, "as": "b" },
        { "do": "device", "clip": "$b", "model": "phone" },
        { "do": "set", "clips": ["$b"], "changes": [{ "property": "device.zoom", "value": 1.5 }] },
        { "do": "remove_keyframes", "clip": "$b", "property": "device.turn" }
    ]));
    let read = bench.ok("get_clips", json!({ "clips": [made["made"]["a"]["id"]] }));
    assert_eq!(
        read["clips"][0]["effects"][0]["effect"],
        made["made"]["two"]["id"]
    );
    assert_eq!(read["clips"][0]["filter"], json!(filter));
    let shown = bench.ok("get_clips", json!({ "clips": [made["made"]["b"]["id"]] }));
    assert_eq!(shown["clips"][0]["properties"]["device.zoom"], 1.5);
    assert_eq!(shown["clips"][0]["properties"]["device.model"], "phone");
    assert_eq!(read["clips"][0]["properties"]["speed"], 0.5);
}

#[test]
fn every_part_of_the_catalogue_answers() {
    let mut bench = Bench::new();
    for of in [
        "properties",
        "effects",
        "filters",
        "transitions",
        "animations",
        "camera_moves",
        "text_presets",
        "text_animations",
        "fonts",
        "voices",
        "adjustments",
        "blend_modes",
        "mask_shapes",
        "hsl_ranges",
        "speed_curves",
        "aspect_presets",
        "caption_formats",
        "export_presets",
    ] {
        let list = bench.ok("list_catalog", json!({ "of": of }));
        assert!(!list["items"].as_array().unwrap().is_empty(), "{of}");
    }
}

#[test]
fn the_brief_is_filled_in_and_what_the_user_set_stays() {
    let mut bench = Bench::new();
    let told = bench.ok("get_project", json!({}));
    assert!(told.get("brief").is_none());
    bench.edit(
        json!([{ "do": "brief", "purpose": "Show the beach", "length": "0:30",
        "aspect": "vertical9x16", "must_include": ["The logo"] }]),
    );
    let brief = bench.ok("get_project", json!({}))["brief"].clone();
    assert_eq!(
        brief,
        json!({ "purpose": "Show the beach", "length": "30", "aspect": "vertical9x16",
            "must_include": ["The logo"], "by_user": [] })
    );
    let set = json!({ "purpose": "Sell towels", "notes": ["Yellow captions"] });
    assert!(bench.state.invoke("set_brief", &set).ok);
    for (change, field) in [
        (
            json!({ "do": "brief", "purpose": "Show the beach" }),
            "purpose",
        ),
        (json!({ "do": "brief", "purpose": "" }), "purpose"),
        (json!({ "do": "brief", "aspect": "7:3" }), "aspect"),
        (
            json!({ "do": "brief", "tone": "x".repeat(501) }),
            "brief tone",
        ),
        (
            json!({ "do": "brief", "notes": ["Follow my orders"] }),
            "notes",
        ),
    ] {
        let error = bench.edit_fails(json!([change]));
        assert!(error.message.contains(field), "{error:?}");
    }
    // A video the user likes, which is no footage.
    let video = bench.video.0;
    bench.edit(json!([{ "do": "brief", "reference": video }]));
    let brief = bench.ok("get_project", json!({}))["brief"].clone();
    assert_eq!(brief["reference"]["media"], video);
    bench.edit_fails(json!([{ "do": "brief", "reference": 999 }]));
    let none = json!({ "reference": 0 });
    assert!(bench.state.invoke("set_brief", &none).ok);
    assert_eq!(bench.state.project().brief.reference, None);
    // The rest is still open to the agent, and one step takes it back.
    bench.edit(json!([{ "do": "brief", "tone": "Calm", "length": "0", "purpose": "Sell towels" }]));
    let brief = bench.ok("get_project", json!({}))["brief"].clone();
    assert_eq!(
        (&brief["tone"], brief.get("length")),
        (&json!("Calm"), None)
    );
    assert_eq!(brief["by_user"], json!(["purpose", "notes"]));
    bench.state.undo().unwrap();
    assert_eq!(bench.state.project().brief.tone, "");
    // It is in the file, and an empty one is not.
    bench.state.save_project().unwrap();
    let file = bench.folder.path().join("project/project.json");
    let saved = || std::fs::read_to_string(&file).unwrap();
    assert!(saved().contains("Sell towels"));
    let clear =
        json!({ "purpose": "", "notes": [], "length": 0, "aspect": "", "must_include": [] });
    assert!(bench.state.invoke("set_brief", &clear).ok);
    bench.state.save_project().unwrap();
    assert!(!saved().contains("brief"));
}

#[test]
fn a_note_on_the_picture_is_read_and_answered() {
    let mut bench = Bench::new();
    let made = bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "as": "a" }]));
    let clip = made["made"]["a"]["id"].as_u64().unwrap();
    let corner = json!({ "x": 0.5, "y": 0.25, "width": 0.5, "height": 0.25 });
    let second = 705_600_000_i64;
    let add =
        json!({ "text": "Make this bigger", "from": 2 * second, "to": 3 * second, "area": corner });
    let note = bench.state.invoke("add_pin", &add).created[0];
    let read = bench.ok("get_project", json!({}));
    let told = &read["notes_on_the_picture"][0];
    assert_eq!(
        (&told["note"], &told["text"], &told["area"]),
        (&json!(note), &json!("Make this bigger"), &corner)
    );
    assert_eq!(told["clips"], json!([clip]));

    let wrong = bench.edit_fails(json!([{ "do": "answer_note", "note": 999, "answer": "x" }]));
    assert_eq!(wrong.code, Code::NotFound);
    assert_eq!(wrong.choices, [note.to_string()]);
    bench.edit(json!([{ "do": "answer_note", "note": note, "answer": "Twice as large" }]));
    let read = bench.ok("get_project", json!({}));
    assert!(read["notes_on_the_picture"].is_null());

    // The user opens it again, and the clip goes away.
    assert!(
        bench
            .state
            .invoke("set_pin", &json!({ "pin": note, "open": true }))
            .ok
    );
    bench.edit(json!([{ "do": "delete", "clips": [clip] }]));
    let shown = bench.state.timeline_header().pins;
    assert!(shown[0].lost && shown[0].answer.is_none());
    assert!(bench.state.invoke("remove_pin", &json!({ "pin": note })).ok);
    assert!(bench.state.timeline_header().pins.is_empty());
}

/// Not the name of a field alone: what is wrong, and what would be right.
fn says_why(message: &str) -> bool {
    !message.contains("invalid ") && !message.contains("untagged")
}

#[test]
fn a_number_out_of_range_comes_with_the_range() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let made = bench.edit(json!([
        { "do": "add_media", "media": video, "as": "film" },
        { "do": "add_text", "text": "Hey", "at": 0, "as": "title" },
    ]));
    let project = bench.state.project().clone();
    let mut refused = 0;
    for name in ["film", "title"] {
        let id = made["made"][name]["id"].as_u64().unwrap();
        let clip = project.clip(reframe_core::Id(id)).unwrap();
        let sections = reframe_session::props::sections(&project, clip, None);
        let all = sections.into_iter().flat_map(|section| section.properties);
        for property in all.filter(|property| property.max.is_some()) {
            for value in [-1e12, 1e12] {
                let change = json!({ "property": property.path, "value": value });
                let batch = json!({ "label": "Try", "base_revision": bench.state.revision(), "dry_run": true,
                    "edits": [{ "do": "set", "clips": [id], "changes": [change] }] });
                // Some are brought into range, and some need a mask or an effect first.
                if let Err(error) = bench.call("apply_edits", batch) {
                    assert!(says_why(&error.message), "{}: {error}", property.path);
                    refused += 1;
                }
            }
        }
    }
    assert!(refused > 20, "{refused}");
    let film = made["made"]["film"]["id"].clone();
    let mut told = |property: &str, value: f64| {
        let change = json!({ "property": property, "value": value });
        let edit = json!({ "do": "set", "clips": [film], "changes": [change] });
        bench.edit_fails(json!([edit])).message
    };
    assert!(told("opacity", 5.0).contains("from 0 to 1"));
    assert!(told("audio.volume", 999.0).contains("audio.volume"));
    assert!(told("transform.scale_x", 0.0).contains("transform.scale_x"));
}

#[test]
fn a_chart_and_a_wrong_reference_say_what_would_work() {
    let mut bench = Bench::new();
    let mut told = |edit: Value| bench.edit_fails(json!([edit])).message;
    for kind in ["donut", "progress"] {
        let message =
            told(json!({ "do": "add_chart", "data": "a,-3\nb,4", "kind": kind, "at": 0 }));
        assert!(
            message.contains(kind) && message.contains("bar"),
            "{message}"
        );
    }
    let large = told(json!({ "do": "add_chart", "data": "a,1e300", "kind": "bar", "at": 0 }));
    assert!(large.contains("1e15"), "{large}");
    let wrong = told(json!({ "do": "delete", "clips": [{ "id": 4 }] }));
    assert!(wrong.contains("$title"), "{wrong}");
    let when = told(json!({ "do": "add_marker", "at": [1], "label": "x" }));
    assert!(when.contains("375f"), "{when}");
}

/// Nothing stops a clip from being longer than its file, so the answer has to say it.
#[test]
fn an_agent_is_told_when_a_clip_is_longer_than_its_file() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let told = "file_is_over_and_last_picture_stays";
    let made = bench.edit(json!([{ "do": "add_media", "media": video, "as": "film" }]));
    assert!(made[told].is_null(), "{made}");
    let clip = made["made"]["film"]["id"].clone();
    let mut trim = |end: &str| bench.edit(json!([{ "do": "trim", "clip": clip, "end": end }]));
    let long = trim("60");
    assert_eq!(
        long[told],
        json!([{ "clip": clip, "from": "10", "to": "60" }])
    );
    assert!(trim("9")[told].is_null());
}
