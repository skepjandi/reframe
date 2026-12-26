#![allow(clippy::unwrap_used, clippy::panic)]
//! Graphics as a model makes and changes them.

mod common;

use common::Bench;
use reframe_core::graphic::NodeKind;
use reframe_core::{Clip, ClipKind, Id, Rgba};
use reframe_tools::ToolError;
use serde_json::{Value, json};

const CARD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 36">
  <rect id="bar" x="4" y="20" width="40" height="12" fill="#1144cc"/>
  <text id="name" x="6" y="28" font-size="8" fill="#ffffff">Ada</text>
  <circle id="dot" cx="54" cy="26" r="4" fill="#ff8800"/>
</svg>"##;

struct Draws(Bench);

impl Draws {
    fn new() -> Draws {
        let mut bench = Bench::new();
        bench.edit(json!([{ "do": "add_media", "media": bench.video.0 }]));
        Draws(bench)
    }

    fn request(&self, mut fields: Value) -> Value {
        fields["label"] = "Draw".into();
        fields["base_revision"] = self.0.state.revision().into();
        fields
    }

    fn draw(&mut self, fields: Value) -> Value {
        let request = self.request(fields);
        self.0.ok("edit_graphic", request)
    }

    fn fails(&mut self, fields: Value) -> ToolError {
        let request = self.request(fields);
        let before = self.0.state.project().clone();
        let error = self.0.fails("edit_graphic", request);
        assert_eq!(self.0.state.project(), &before, "nothing changes");
        error
    }

    fn card(&mut self) -> u64 {
        let made = self.draw(json!({ "svg": CARD, "at": 1, "duration": 4 }));
        made["clip"].as_u64().unwrap()
    }

    fn clip(&self, id: u64) -> &Clip {
        self.0.state.project().clip(Id(id)).unwrap()
    }

    /// Where a part is designed to be.
    fn at(&self, clip: u64, name: &str) -> (f64, f64) {
        let ClipKind::Graphic(graphic) = &self.clip(clip).kind else {
            panic!("no graphic");
        };
        let mut found = None;
        graphic.visit(&mut |node| {
            if node.name == name {
                found = Some((node.x, node.y));
            }
        });
        found.unwrap()
    }
}

fn part<'a>(answer: &'a Value, name: &str) -> &'a Value {
    let parts = answer["graphic"]["parts"].as_array().unwrap();
    let part = parts.iter().find(|part| part["name"] == name);
    part.unwrap_or_else(|| panic!("no {name}: {answer:#}"))
}

#[test]
fn a_drawing_becomes_a_clip_whose_parts_have_names() {
    let mut draws = Draws::new();
    let made = draws.draw(json!({ "svg": CARD, "at": 1, "duration": 4 }));
    assert_eq!((&made["from"], &made["to"]), (&json!("1"), &json!("5")));
    assert_eq!(part(&made, "name")["text"], "Ada");
    let clip = made["clip"].as_u64().unwrap();
    // It can be read back as it was written, and by its names.
    let read = draws.0.ok("get_clips", json!({ "clips": [clip] }));
    let svg = read["clips"][0]["svg"].to_string();
    assert!(svg.contains("Ada") && svg.contains("dot"), "{svg}");
    assert!(draws.0.state.undo().unwrap());
    assert!(draws.0.state.project().clip(Id(clip)).is_none());
}

/// The case OpenDesigner fails: keyframes that were baked for the old place pull it back.
#[test]
fn a_part_can_be_moved_after_it_was_animated() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let rise = json!({ "do": "animate", "node": "name", "preset": "rise", "when": "in" });
    draws.draw(json!({ "clip": clip, "edits": [rise] }));
    let (x, y) = draws.at(clip, "name");
    let up =
        json!({ "do": "set", "node": "name", "changes": [{ "property": "y", "value": y - 10.0 }] });
    let answer = draws.draw(json!({ "clip": clip, "edits": [up] }));
    assert_eq!(draws.at(clip, "name"), (x, y - 10.0));
    assert_eq!(part(&answer, "name")["moves"][0]["preset"], "rise");
    let canvas = [64.0, 36.0];
    let places = |seconds: f64| {
        let time = reframe_core::Ticks((seconds * reframe_core::TICKS_PER_SECOND as f64) as i64);
        let node = part(&answer, "name")["node"].as_u64().unwrap();
        let all = reframe_render::node_places(canvas, draws.clip(clip), time);
        all.into_iter()
            .find(|place| place.node == Id(node))
            .unwrap()
            .area[1]
    };
    // It comes from below and stays at the new place.
    assert!(places(0.05) > places(2.0) + 0.5);
    assert_eq!(places(1.0), places(3.0));
}

#[test]
fn another_movement_of_a_kind_replaces_the_first_and_what_waits_goes_on_waiting() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let edits = json!([
        { "do": "animate", "node": "bar", "preset": "wipe_left", "when": "in", "duration": 0.4 },
        { "do": "animate", "node": "name", "preset": "fade", "when": "in", "after": "bar", "delay": "-0.1" },
    ]);
    let answer = draws.draw(json!({ "clip": clip, "edits": edits }));
    let from = |answer: &Value, name: &str| part(answer, name)["moves"][0]["from"].clone();
    assert_eq!(from(&answer, "name"), "1.3");
    let slower = json!({ "do": "animate", "node": "bar", "preset": "pop", "when": "in", "duration": 1, "ease": "easeOutBack" });
    let answer = draws.draw(json!({ "clip": clip, "edits": [slower] }));
    assert_eq!(from(&answer, "name"), "1.9");
    assert_eq!(draws.clip(clip).animations.len(), 2);
    let still = json!({ "do": "still", "node": "name" });
    draws.draw(json!({ "clip": clip, "edits": [still] }));
    assert_eq!(draws.clip(clip).animations.len(), 1);
}

#[test]
fn looks_are_set_with_familiar_words() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let set = |node: &str, property: &str, value: Value| json!({ "do": "set", "node": node, "changes": [{ "property": property, "value": value }] });
    let edits = json!([
        set("name", "text", json!("Grace")),
        set("name", "fill", json!("#fc0")),
        set("name", "font_size", json!(9)),
        set("bar", "stroke", json!("#000000")),
        set("bar", "stroke_width", json!(1)),
        set("bar", "scale", json!(1.1)),
        set("bar", "pin_x", json!("stretch")),
        { "do": "order", "node": "dot", "below": "bar" },
    ]);
    draws.draw(json!({ "clip": clip, "edits": edits }));
    let ClipKind::Graphic(graphic) = &draws.clip(clip).kind else {
        panic!("no graphic");
    };
    let names: Vec<&str> = graphic.nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["dot", "bar", "name"]);
    let NodeKind::Text { content, .. } = &graphic.nodes[2].kind else {
        panic!("no text");
    };
    assert_eq!(
        (content.text.as_str(), content.size, content.color),
        ("Grace", 9.0, Rgba::new(255, 204, 0, 255))
    );
    assert_eq!(graphic.nodes[1].stroke.as_ref().unwrap().width, 1.0);
    // Added on top, in the same measure.
    let star = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 36"><path id="star" d="M1 1L5 1L3 5Z" fill="#ffffff"/></svg>"##;
    let answer = draws.draw(json!({ "clip": clip, "svg": star }));
    assert_eq!(answer["graphic"]["parts"].as_array().unwrap().len(), 4);
}

#[test]
fn a_mistake_says_what_would_be_right_and_changes_nothing() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let edit = |edit: Value| json!({ "clip": clip, "edits": [edit] });
    let animate = |more: Value| {
        let mut edit = json!({ "do": "animate", "node": "name", "preset": "fade", "when": "in" });
        let more = more.as_object().unwrap().clone();
        edit.as_object_mut().unwrap().extend(more);
        edit
    };
    for (request, hint) in [
        (json!({ "at": 1 }), "svg"),
        (json!({ "svg": CARD }), "begins"),
        (json!({ "svg": "<svg", "at": 1 }), ""),
        (edit(json!({ "do": "remove", "node": "nmae" })), "name"),
        (
            edit(
                json!({ "do": "set", "node": "bar", "changes": [{ "property": "colour", "value": "#fff" }] }),
            ),
            "",
        ),
        (
            edit(
                json!({ "do": "set", "node": "bar", "changes": [{ "property": "text", "value": "x" }] }),
            ),
            "for text",
        ),
        (edit(animate(json!({ "preset": "swoosh" }))), ""),
        (edit(animate(json!({ "ease": "fast" }))), "ease"),
        (edit(animate(json!({ "after": "dot" }))), "animate it first"),
        (edit(animate(json!({ "delay": "-1" }))), "after"),
        (
            edit(json!({ "do": "still", "node": "name" })),
            "nothing moves",
        ),
        (
            json!({ "clip": clip, "svg": CARD.replace("0 0 64 36", "0 0 640 360") }),
            "viewBox",
        ),
    ] {
        let error = draws.fails(request.clone());
        let told = format!("{error:?}");
        assert!(told.contains(hint), "{request}: {told}");
    }
    let video = draws.0.state.project().timeline.main.clips[0].id.0;
    draws.fails(json!({ "clip": video, "svg": CARD }));
}

#[test]
fn a_title_becomes_a_graphic_when_it_is_drawn_on() {
    let mut draws = Draws::new();
    draws
        .0
        .edit(json!([{ "do": "add_text", "text": "Hello", "at": 2, "as": "title" }]));
    let clip = draws.0.state.project().timeline.overlay[0].clips[0].id.0;
    let whole = json!({ "do": "animate", "preset": "fade", "when": "out" });
    let answer = draws.draw(json!({ "clip": clip, "edits": [whole] }));
    assert_eq!(answer["graphic"]["parts"][0]["text"], "Hello");
    assert_eq!(answer["graphic"]["moves"][0]["when"], "out");
}

#[test]
fn a_word_is_circled_and_the_circle_goes_along() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let edits = json!([
        { "do": "mark", "on": "name", "shape": "circle", "name": "ring", "color": "#f00", "first_word": 0 },
        { "do": "animate", "node": "ring", "preset": "draw", "when": "in", "duration": 0.6 },
        { "do": "set", "node": "bar", "changes": [
            { "property": "hand", "value": "marker" },
            { "property": "shading", "value": "hachure" },
            { "property": "boil", "value": 0.125 },
        ] },
        { "do": "particles", "look": "confetti", "name": "party", "count": 40 },
    ]);
    let answer = draws.draw(json!({ "clip": clip, "edits": edits }));
    assert_eq!(part(&answer, "ring")["moves"][0]["preset"], "draw");
    let ring = |draws: &Draws| {
        let node = Id(part(&answer, "ring")["node"].as_u64().unwrap());
        let time = reframe_core::Ticks(2 * reframe_core::TICKS_PER_SECOND);
        let places = reframe_render::node_places([64.0, 36.0], draws.clip(clip), time);
        places.into_iter().find(|p| p.node == node).unwrap().area
    };
    let before = ring(&draws);
    let right = json!({ "do": "set", "node": "name", "changes": [{ "property": "x", "value": draws.at(clip, "name").0 + 10.0 }] });
    draws.draw(json!({ "clip": clip, "edits": [right] }));
    assert!((ring(&draws)[0] - before[0] - 10.0).abs() < 1e-6);
    // Shading needs a hand to shade with.
    let shade = json!({ "do": "set", "node": "dot", "changes": [{ "property": "shading", "value": "cross" }] });
    let error = draws.fails(json!({ "clip": clip, "edits": [shade] }));
    assert!(error.message.contains("hand"), "{error:?}");
}

#[test]
fn an_icon_comes_from_the_library_and_a_file_of_the_user_does_not() {
    let mut bench = Bench::new();
    let found = bench.ok(
        "list_catalog",
        json!({ "of": "library", "search": "arrow right" }),
    );
    let items = found["items"].as_array().unwrap();
    let icon = items.iter().find(|item| item["kind"] == "icon").unwrap();
    bench.edit(json!([
        { "do": "add_from_library", "key": icon["key"], "at": 0, "colors": ["#ffcc00"], "as": "arrow" },
    ]));
    let overlay = &bench.state.project().timeline.overlay;
    assert_eq!(
        overlay.iter().map(|track| track.clips.len()).sum::<usize>(),
        1
    );
    // The user keeps their own sounds in a folder; an agent that knows its name gets nothing.
    let secret = bench.folder.path().join("beach.mp4");
    let folder = bench.folder.path().to_owned();
    bench.state.invoke(
        "set_library_folder",
        &json!({ "folder": folder, "on": true }),
    );
    let error = bench.edit_fails(json!([
        { "do": "add_from_library", "key": secret, "at": 0 },
    ]));
    assert_eq!(error.field.as_deref(), Some("key"));
}

fn media_files(bench: &Bench) -> Vec<String> {
    let folder = bench.state.folder().unwrap().join("media");
    let mut files: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    files
}

#[test]
fn a_sound_and_a_sticker_of_the_library_become_media_of_the_project() {
    let mut bench = Bench::new();
    let before = bench.state.project().clone();
    assert_eq!(media_files(&bench), ["beach.mp4"]);
    let sound = json!({ "do": "add_from_library", "key": "sfx/whoosh", "at": "1" });
    let sticker = json!({ "do": "add_from_library", "key": "stickers/star", "at": "0" });

    // Neither a batch that fails nor one that is only tried leaves a file behind.
    bench.edit_fails(json!([sound, { "do": "delete", "clips": [9999] }]));
    let mut tried = json!({ "label": "Try", "edits": [sound] });
    tried["base_revision"] = bench.state.revision().into();
    tried["dry_run"] = true.into();
    bench.ok("apply_edits", tried);
    assert_eq!(media_files(&bench), ["beach.mp4"]);
    assert_eq!(bench.state.project(), &before);

    bench.edit(json!([sound, sound, sticker]));
    let project = bench.state.project().clone();
    assert_eq!(project.clip_count(), 3);
    assert_eq!(project.assets.len(), 3, "the same sound is one file");
    assert_eq!(media_files(&bench).len(), 3);
    let folder = bench.state.folder().unwrap().to_owned();
    for asset in &project.assets {
        assert!(folder.join(&asset.path).is_file(), "{}", asset.path);
    }
    bench.state.undo().unwrap();
    assert_eq!(bench.state.project().assets, before.assets, "one step");
    bench.state.redo().unwrap();
    assert_eq!(bench.state.project().timeline, project.timeline);
}

#[test]
fn presets_with_a_shape_of_their_own_ask_for_it() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let mut told = |more: Value| {
        let mut edit = json!({ "do": "animate", "node": "dot", "when": "once" });
        for (key, value) in more.as_object().unwrap() {
            edit[key] = value.clone();
        }
        draws.fails(json!({ "clip": clip, "edits": [edit] }))
    };
    for preset in ["path", "morph"] {
        let error = told(json!({ "preset": preset }));
        assert_eq!(error.field.as_deref(), Some("d"), "{error}");
        assert!(error.message.contains("SVG path"), "{error}");
        let error = told(json!({ "preset": preset, "d": "a circle" }));
        assert_eq!(error.field.as_deref(), Some("d"), "{error}");
    }
    let error = told(json!({ "preset": "fade", "when": "in", "d": "M0 0 L1 1" }));
    assert!(error.message.contains("`morph`"), "{error}");
}
