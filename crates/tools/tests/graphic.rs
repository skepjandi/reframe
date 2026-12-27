#![allow(clippy::unwrap_used, clippy::panic)]
//! Graphics as a model makes and changes them.

mod common;

use common::Bench;
use reframe_core::graphic::{ImageFit, Node, NodeKind, Paint};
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

// ------------------------------------------------------------------------------------- layers

/// A photo in the project, red or blue.
fn photo(draws: &mut Draws, name: &str, color: [u8; 4]) -> u64 {
    let file = draws.0.folder.path().join(name);
    let picture = reframe_frame::Frame::filled(80, 40, color).unwrap();
    std::fs::write(&file, reframe_media::encode_jpeg(&picture, 90).unwrap()).unwrap();
    draws.0.state.import_media(&[file]).unwrap().imported[0].0
}

fn node(draws: &Draws, clip: u64, name: &str) -> Node {
    let ClipKind::Graphic(graphic) = &draws.clip(clip).kind else {
        panic!("no graphic");
    };
    let mut found = None;
    graphic.visit(&mut |node| {
        if node.name == name {
            found = Some(node.clone());
        }
    });
    found.unwrap_or_else(|| panic!("no {name}"))
}

/// A person locks a layer in the layer list.
fn lock(draws: &mut Draws, clip: u64, name: &str) {
    let id = node(draws, clip, name).id;
    let mut done = |action: &str, args: Value| {
        let out = draws.0.state.invoke_json(action, &args.to_string());
        assert!(out.contains("\"ok\":true"), "{action}: {out}");
    };
    done("open_graphic", json!({ "clip": clip }));
    done(
        "set_layer",
        json!({ "node": id.0, "set": { "locked": true } }),
    );
}

#[test]
fn a_poster_has_a_photo_as_a_layer_that_can_be_swapped() {
    let mut draws = Draws::new();
    let (red, blue) = (
        photo(&mut draws, "red.jpg", [200, 0, 0, 255]),
        photo(&mut draws, "blue.jpg", [0, 0, 200, 255]),
    );
    let poster = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 36">
        <rect id="background" width="64" height="36" fill="#222222"/>
        <image id="product" href="media:{red}" x="4" y="4" width="30" height="20" preserveAspectRatio="xMidYMid slice"/>
        <text id="headline" x="38" y="12" font-size="6" fill="#ffffff">Sale</text>
        <rect id="button" x="38" y="22" width="20" height="8" rx="2" fill="#ff8800"/></svg>"##
    );
    let made = draws.draw(json!({ "svg": poster, "at": 0, "duration": 4 }));
    let clip = made["clip"].as_u64().unwrap();
    assert_eq!(made["graphic"]["parts"].as_array().unwrap().len(), 4);
    assert_eq!(part(&made, "product")["media"], red);
    assert!(part(&made, "product").get("under").is_none());

    let before = draws.clip(clip).clone();
    let swap = json!({ "do": "replace", "node": "product", "media": blue });
    draws.draw(json!({ "clip": clip, "edits": [swap] }));
    let (was, is) = (&before.kind, &draws.clip(clip).kind);
    let (ClipKind::Graphic(was), ClipKind::Graphic(is)) = (was, is) else {
        panic!("no graphic");
    };
    let changed: Vec<&str> = was
        .nodes
        .iter()
        .zip(&is.nodes)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.name.as_str())
        .collect();
    assert_eq!(changed, ["product"]);
    let NodeKind::Image { asset, fit, .. } = node(&draws, clip, "product").kind else {
        panic!("no picture");
    };
    assert_eq!((asset.0, fit), (blue, ImageFit::Cover));

    // Read as SVG and drawn again it is the same design.
    let read = draws.0.ok("get_clips", json!({ "clips": [clip] }));
    let svg = read["clips"][0]["svg"].as_str().unwrap().to_owned();
    let again = draws.draw(json!({ "svg": svg, "at": 5, "duration": 2 }));
    assert_eq!(part(&again, "product")["media"], blue);
    assert_eq!(part(&again, "product")["size"], json!([30.0, 20.0]));

    // A number from nowhere, a sound or a path is no picture.
    let video = draws.0.video.0;
    for wrong in ["999".to_owned(), video.to_string(), "../a.jpg".to_owned()] {
        let edit = json!({ "do": "place", "media": wrong });
        let error = draws.fails(json!({ "clip": clip, "edits": [edit] }));
        assert_eq!(error.field.as_deref(), Some("media"));
        assert!(error.choices.contains(&red.to_string()), "{error:?}");
    }
    let foreign = svg.replace(&format!("media:{blue}"), "media:999");
    let error = draws.fails(json!({ "svg": foreign, "at": 1 }));
    assert!(error.choices.contains(&blue.to_string()), "{error:?}");
    let elsewhere = svg.replace(&format!("media:{blue}"), "https://example.com/a.png");
    draws.fails(json!({ "svg": elsewhere, "at": 1 }));
}

#[test]
fn layers_are_placed_grouped_copied_cut_and_lined_up() {
    let mut draws = Draws::new();
    let red = photo(&mut draws, "red.jpg", [200, 0, 0, 255]);
    let clip = draws.card();
    let place =
        json!({ "do": "place", "media": red, "name": "photo", "x": 2, "y": 2, "width": 20 });
    let under = json!({ "do": "order", "node": "photo", "below": "bar" });
    let answer = draws.draw(json!({ "clip": clip, "edits": [place, under] }));
    // Its shape decides about the height, and it lies under the bar.
    assert_eq!(part(&answer, "photo")["size"], json!([20.0, 10.0]));
    let names = |answer: &Value| -> Vec<String> {
        let parts = answer["graphic"]["parts"].as_array().unwrap().iter();
        parts
            .map(|part| part["name"].as_str().unwrap_or("").to_owned())
            .collect()
    };
    assert_eq!(names(&answer), ["photo", "bar", "name", "dot"]);

    let seen = |answer: &Value, name: &str| part(answer, name)["shows_at"].clone();
    let before = (seen(&answer, "bar"), seen(&answer, "name"));
    let group = json!({ "do": "group", "nodes": ["bar", "name"], "name": "label" });
    let answer = draws.draw(json!({ "clip": clip, "edits": [group] }));
    let label = part(&answer, "label")["node"].clone();
    assert_eq!(part(&answer, "bar")["in"], label);
    assert_eq!(
        before,
        (seen(&answer, "bar"), seen(&answer, "name")),
        "nothing moves"
    );

    let edits = json!([
        { "do": "duplicate", "node": "label", "name": "second" },
        { "do": "set", "node": "second", "changes": [{ "property": "y", "value": 2 }] },
    ]);
    let answer = draws.draw(json!({ "clip": clip, "edits": edits }));
    assert_eq!(part(&answer, "second")["kind"], "group");
    assert_eq!(
        names(&answer).iter().filter(|name| *name == "bar").count(),
        2
    );
    let edits = json!([{ "do": "remove", "node": "second" }, { "do": "ungroup", "node": "label" }]);
    let answer = draws.draw(json!({ "clip": clip, "edits": edits }));
    assert_eq!(before, (seen(&answer, "bar"), seen(&answer, "name")));

    let mask = json!({ "do": "mask", "node": "photo", "by": "dot" });
    let answer = draws.draw(json!({ "clip": clip, "edits": [mask] }));
    assert_eq!(
        part(&answer, "photo")["cut_by"],
        part(&answer, "dot")["node"]
    );
    let all = json!({ "do": "mask", "node": "photo" });
    draws.draw(json!({ "clip": clip, "edits": [all] }));
    assert!(node(&draws, clip, "photo").matte.is_none());

    let edits = json!([
        { "do": "align", "nodes": ["photo", "bar"], "to": "right" },
        { "do": "align", "nodes": ["dot"], "to": "center" },
    ]);
    let answer = draws.draw(json!({ "clip": clip, "edits": edits }));
    let right = |name: &str| {
        let area = seen(&answer, name);
        area[0].as_f64().unwrap() + area[2].as_f64().unwrap()
    };
    assert!((right("photo") - right("bar")).abs() < 0.11);
    assert!((seen(&answer, "dot")[0].as_f64().unwrap() + 4.0 - 32.0).abs() < 0.11);
    let spread = json!({ "do": "align", "nodes": ["photo", "bar"], "to": "spread_down" });
    let error = draws.fails(json!({ "clip": clip, "edits": [spread] }));
    assert_eq!(error.field.as_deref(), Some("nodes"));
    let spread = json!({ "do": "align", "nodes": ["photo", "bar", "dot"], "to": "spread_down" });
    draws.draw(json!({ "clip": clip, "edits": [spread] }));
}

#[test]
fn what_lies_under_another_layer_is_said() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let over = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 36"><rect id="cover" width="64" height="36" fill="#000000"/></svg>"##;
    let answer = draws.draw(json!({ "clip": clip, "svg": over }));
    let cover = part(&answer, "cover")["node"].clone();
    assert_eq!(part(&answer, "dot")["under"], json!([cover]));
    assert!(part(&answer, "cover").get("under").is_none());
}

#[test]
fn a_locked_layer_is_left_alone() {
    let mut draws = Draws::new();
    let clip = draws.card();
    lock(&mut draws, clip, "name");
    let set = |node: &str| json!({ "do": "set", "node": node, "changes": [{ "property": "x", "value": 1 }] });
    for edit in [
        set("name"),
        json!({ "do": "remove", "node": "name" }),
        json!({ "do": "animate", "node": "name", "preset": "fade", "when": "in" }),
        json!({ "do": "mask", "node": "name", "by": "dot" }),
    ] {
        let error = draws.fails(json!({ "clip": clip, "edits": [set("bar"), edit.clone()] }));
        assert!(error.message.contains("locked"), "{edit}: {error:?}");
    }
    // The other tool does not get around it.
    let id = node(&draws, clip, "name").id;
    let error = draws.0.edit_fails(json!([
        { "do": "keyframes", "clip": clip, "property": format!("node.{}.opacity", id.0), "keys": [{ "at": 2, "value": 0.2 }] },
    ]));
    assert!(error.message.contains("locked"), "{error:?}");
    let answer = draws.draw(json!({ "clip": clip, "edits": [set("bar")] }));
    assert!(part(&answer, "name")["locked"].is_string());
}

#[test]
fn one_layer_is_seen_alone_and_all_with_their_outlines() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let mut look = |args: Value| {
        let reply = draws.0.call("look", args).unwrap();
        let picture = reply.parts.into_iter().find_map(|part| match part {
            reframe_tools::Part::Jpeg(bytes) => Some(bytes),
            _ => None,
        });
        let file = draws.0.folder.path().join("seen.jpg");
        std::fs::write(&file, picture.unwrap()).unwrap();
        let seen = reframe_media::ImageSource::open(&file).unwrap();
        reframe_frame::Frame::clone(seen.frame_at(reframe_core::Ticks::ZERO))
    };
    let whole = look(json!({ "still": clip }));
    let dot = look(json!({ "still": clip, "layer": "dot" }));
    let boxes = look(json!({ "still": clip, "outlines": true }));
    let at = |picture: &reframe_frame::Frame, x: f64, y: f64| {
        let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
        picture
            .pixel((x / 64.0 * w) as u32, (y / 36.0 * h) as u32)
            .unwrap()
    };
    // The bar is blue in the whole and gone when only the dot is shown.
    let blue = |[r, _, b, _]: [u8; 4]| b > 150 && r < 80;
    assert!(blue(at(&whole, 30.0, 30.5)) && !blue(at(&dot, 30.0, 30.5)));
    assert_eq!(at(&whole, 54.0, 26.0)[0] / 8, at(&dot, 54.0, 26.0)[0] / 8);
    assert_ne!(whole.data(), boxes.data());
    let error = draws
        .0
        .fails("look", json!({ "still": clip, "layer": "dott" }));
    assert_eq!(error.choices[0], "dot");
    draws.0.fails("look", json!({ "layer": "dot" }));
}

#[test]
fn gradients_shadows_and_blend_modes_are_written_as_in_css() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let set = |property: &str, value: Value| json!({ "do": "set", "node": "bar", "changes": [{ "property": property, "value": value }] });
    let edits = json!([
        set(
            "fill",
            json!("linear-gradient(90deg, #ff0000, #0000ff 80%)")
        ),
        set("shadow", json!("4 6 12 #00000080")),
        set("blend", json!("multiply")),
    ]);
    draws.draw(json!({ "clip": clip, "edits": edits }));
    let bar = node(&draws, clip, "bar");
    let Some(Paint::Linear { from, to, stops }) = &bar.fill else {
        panic!("{:?}", bar.fill);
    };
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-9;
    assert!(near(*from, [0.0, 0.5]) && near(*to, [1.0, 0.5]));
    assert_eq!((stops[0].at, stops[1].at), (0.0, 0.8));
    let shadow = bar.shadow.unwrap();
    assert_eq!(
        (shadow.dx, shadow.dy, shadow.blur, shadow.color.a),
        (4.0, 6.0, 12.0, 128)
    );
    for (property, wrong) in [
        ("fill", "linear-gradient(#ff0000)"),
        ("fill", "repeating-linear-gradient(#ff0000, #00ff00)"),
        ("shadow", "4 6 #000000"),
        ("blend", "mulitply"),
    ] {
        draws.fails(json!({ "clip": clip, "edits": [set(property, json!(wrong))] }));
    }
}

/// How an agent changes a field of a layer.
enum Reach {
    /// This edit of a layer called `it`, with `other` beside it.
    By(Value),
    /// Why it cannot.
    Not(&'static str),
}

/// Every field of a layer. A new one does not compile here until somebody says how an agent reaches it.
fn reach(node: Node) -> Vec<(&'static str, Reach)> {
    use Reach::{By, Not};
    let Node {
        id: _,
        name: _,
        kind: _,
        hidden: _,
        locked: _,
        by_agent: _,
        x: _,
        y: _,
        width: _,
        height: _,
        pin: _,
        safe: _,
        depth: _,
        rotation: _,
        scale_x: _,
        scale_y: _,
        pivot_x: _,
        pivot_y: _,
        opacity: _,
        blend: _,
        matte: _,
        blur: _,
        shadow: _,
        fill: _,
        stroke: _,
        fills: _,
        strokes: _,
        corners: _,
        photo: _,
        grow: _,
        hand: _,
        scroll: _,
        brush: _,
    } = node;
    let set = |property: &str, value: Value| {
        By(
            json!({ "do": "set", "node": "it", "changes": [{ "property": property, "value": value }] }),
        )
    };
    vec![
        ("id", Not("the project gives it out")),
        ("name", set("name", json!("bottle"))),
        (
            "kind",
            Not("each kind has fields of its own: text, radius, fit, a picture"),
        ),
        ("hidden", set("hidden", json!(true))),
        ("locked", Not("a lock is the user's")),
        ("by_agent", Not("the tool says so itself")),
        ("x", set("x", json!(3))),
        ("y", set("y", json!(3))),
        ("width", set("width", json!(9))),
        ("height", set("height", json!(9))),
        ("pin", set("pin_x", json!("end"))),
        ("safe", set("safe", json!(true))),
        ("fills", set("more_fills", json!("#fff 50%"))),
        ("strokes", set("more_strokes", json!("#fff 3"))),
        (
            "corners",
            Not("a drawing has paths; `radius` is for pictures and rectangles"),
        ),
        ("grow", set("grow", json!("across"))),
        (
            "photo",
            Not("a drawing has no pictures; `exposure`, `crop` and the others are for those"),
        ),
        ("brush", set("hide", json!("0.1 0.5: 0.2 0.3, 0.4 0.5"))),
        ("depth", set("depth", json!(0.5))),
        ("rotation", set("rotation", json!(12))),
        ("scale_x", set("scale_x", json!(2))),
        ("scale_y", set("scale_y", json!(2))),
        ("pivot_x", set("pivot_x", json!(0))),
        ("pivot_y", set("pivot_y", json!(0))),
        ("opacity", set("opacity", json!(0.4))),
        ("blend", set("blend", json!("screen"))),
        (
            "matte",
            By(json!({ "do": "mask", "node": "it", "by": "other" })),
        ),
        ("blur", set("blur", json!(3))),
        ("shadow", set("shadow", json!("1 1 2 #000000"))),
        ("fill", set("fill", json!("#123456"))),
        ("stroke", set("stroke", json!("#654321"))),
        ("hand", set("hand", json!("marker"))),
        (
            "scroll",
            Not("only a group with a size scrolls: tested by itself"),
        ),
    ]
}

#[test]
fn an_agent_reaches_every_field_of_a_layer() {
    const TWO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 36">
      <rect id="other" x="1" y="1" width="8" height="8" fill="#ffffff"/>
      <rect id="it" x="10" y="10" width="20" height="12" fill="#1144cc"/></svg>"##;
    let field = |node: &Node, name: &str| serde_json::to_value(node).unwrap().get(name).cloned();
    let two = || {
        let mut draws = Draws::new();
        let made = draws.draw(json!({ "svg": TWO, "at": 0, "duration": 4 }));
        (draws, made["clip"].as_u64().unwrap())
    };
    let (mut draws, clip) = two();
    let before = node(&draws, clip, "it");
    for (name, reach) in reach(before.clone()) {
        let edit = match reach {
            Reach::By(edit) => edit,
            Reach::Not(why) => {
                assert!(!why.is_empty(), "{name}");
                continue;
            }
        };
        let (mut draws, clip) = two();
        draws.draw(json!({ "clip": clip, "edits": [edit] }));
        let ClipKind::Graphic(graphic) = &draws.clip(clip).kind else {
            panic!("no graphic");
        };
        let after = graphic.node(before.id).unwrap();
        assert_ne!(field(after, name), field(&before, name), "{name}");
    }
    let edits = json!([
        { "do": "group", "nodes": ["it", "other"], "name": "both" },
        { "do": "set", "node": "both", "changes": [{ "property": "scroll_x", "value": 5 }] },
    ]);
    draws.draw(json!({ "clip": clip, "edits": edits }));
    assert_eq!(node(&draws, clip, "both").scroll, Some([5.0, 0.0]));
}

#[test]
fn an_agent_gives_a_shape_another_outline() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let before = node(&draws, clip, "bar");
    let set = |d: &str| json!({ "clip": clip, "edits": [{ "do": "set", "node": "bar", "changes": [{ "property": "d", "value": d }] }] });
    // An arrow that reaches 10 to the right of the box and 2 above it.
    draws.draw(set("M0 0H30V-2L50 6L30 14V12H0Z"));
    let bar = node(&draws, clip, "bar");
    assert!(matches!(bar.kind, NodeKind::Path { .. }));
    assert_eq!((bar.x, bar.y), (before.x, before.y - 2.0));
    assert_eq!((bar.width, bar.height), (Some(50.0), Some(16.0)));
    assert_eq!(bar.fill, before.fill);
    let mistake = draws.fails(set("a line to the right"));
    assert_eq!(mistake.field.as_deref(), Some("d"), "{mistake:?}");
    let on_text = json!({ "clip": clip, "edits": [{ "do": "set", "node": "name", "changes": [{ "property": "d", "value": "M0 0L1 1" }] }] });
    draws.fails(on_text);
}

#[test]
fn an_agent_combines_shapes_and_makes_one_path_of_them() {
    let mut draws = Draws::new();
    let clip = draws.card();
    let set = |value: &str| json!([{ "do": "set", "node": "badge", "changes": [{ "property": "combine", "value": value }] }]);
    let group = json!([{ "do": "group", "nodes": ["bar", "dot"], "name": "badge" }]);
    draws.draw(json!({ "clip": clip, "edits": group }));
    let mistake = draws.fails(json!({ "clip": clip, "edits": set("melt") }));
    assert!(
        mistake.choices.contains(&"exclude".to_owned()),
        "{mistake:?}"
    );
    let told = draws.draw(json!({ "clip": clip, "edits": set("unite") }));
    assert_eq!(part(&told, "badge")["combine"], "unite");
    let fill = json!([{ "do": "set", "node": "badge", "changes": [{ "property": "fill", "value": "#00ff00" }] }]);
    draws.draw(json!({ "clip": clip, "edits": fill }));
    draws.draw(json!({ "clip": clip, "edits": set("flatten") }));
    let badge = node(&draws, clip, "badge");
    assert!(matches!(badge.kind, NodeKind::Path { .. }));
    assert_eq!(badge.fill, Some(Paint::solid(Rgba::new(0, 255, 0, 255))));
    draws.fails(json!({ "clip": clip, "edits": set("flatten") }));
    // A picture has no outline to combine.
    let photo = photo(&mut draws, "sun.png", [255, 200, 0, 255]);
    let place = json!([
        { "do": "place", "media": photo, "name": "sun", "x": 0, "y": 0, "width": 10, "height": 10 },
        { "do": "group", "nodes": ["sun", "name"], "name": "badge2" },
        { "do": "set", "node": "badge2", "changes": [{ "property": "combine", "value": "unite" }] },
    ]);
    draws.fails(json!({ "clip": clip, "edits": place }));
}

#[test]
fn an_agent_gives_a_shape_more_looks() {
    use reframe_core::graphic::LineAlign;
    use reframe_core::visual::BlendMode;
    let mut draws = Draws::new();
    let clip = draws.card();
    let set = |name: &str, property: &str, value: Value| json!([{ "do": "set", "node": name, "changes": [{ "property": property, "value": value }] }]);
    let mut change = |name: &str, property: &str, value: Value| {
        draws.draw(json!({ "clip": clip, "edits": set(name, property, value) }));
        node(&draws, clip, name)
    };
    let bar = change(
        "bar",
        "more_fills",
        json!("#ff000080; linear-gradient(90deg, #000, #fff) multiply 50%"),
    );
    assert_eq!(bar.fills.len(), 2);
    assert_eq!(
        (bar.fills[1].blend, bar.fills[1].opacity),
        (BlendMode::Multiply, 0.5)
    );
    let bar = change("bar", "more_strokes", json!("#fff 12; #000 4 inside 50%"));
    assert_eq!(bar.strokes[0].look.width, 12.0);
    assert_eq!(bar.strokes[1].look.align, LineAlign::Inside);
    let bar = change("bar", "more_strokes", json!("none"));
    assert!(bar.strokes.is_empty());
    change("bar", "stroke", json!("#123456"));
    let bar = change("bar", "stroke_align", json!("outside"));
    assert_eq!(bar.stroke.unwrap().align, LineAlign::Outside);
    let bar = change(
        "bar",
        "fill",
        json!("conic-gradient(from 90deg, #000, #fff)"),
    );
    assert!(matches!(bar.fill, Some(Paint::Angular { angle, .. }) if angle == 0.0));

    let group = json!([{ "do": "group", "nodes": ["bar", "dot"], "name": "badge" }]);
    draws.draw(json!({ "clip": clip, "edits": group }));
    draws.fails(json!({ "clip": clip, "edits": set("badge", "padding", json!(5)) }));
    for (name, property, value) in [
        ("badge", "stack", json!("row")),
        ("badge", "padding", json!("1 2 3 4")),
        ("badge", "wrap", json!(true)),
        ("bar", "grow", json!("across")),
    ] {
        draws.draw(json!({ "clip": clip, "edits": set(name, property, value) }));
    }
    let NodeKind::Group {
        stack: Some(stack), ..
    } = node(&draws, clip, "badge").kind
    else {
        panic!("no row");
    };
    assert_eq!((stack.padding, stack.wrap), ([1.0, 2.0, 3.0, 4.0], true));
    let grow = node(&draws, clip, "bar").grow;
    assert_eq!((grow.x, grow.y), (true, false));
    for (name, property, value) in [
        ("bar", "more_fills", "#fff melt"),
        ("bar", "more_strokes", "4 #fff"),
        ("bar", "grow", "up"),
        ("bar", "stroke_align", "left"),
    ] {
        draws.fails(json!({ "clip": clip, "edits": set(name, property, json!(value)) }));
    }
    let photo = photo(&mut draws, "sun.png", [255, 200, 0, 255]);
    let place = json!([{ "do": "place", "media": photo, "name": "sun", "x": 0, "y": 0, "width": 10, "height": 10 }]);
    draws.draw(json!({ "clip": clip, "edits": place }));
    for (radius, corners) in [
        (json!("4 4 0 0"), Some([4.0, 4.0, 0.0, 0.0])),
        (json!(3), None),
    ] {
        draws.draw(json!({ "clip": clip, "edits": set("sun", "radius", radius) }));
        assert_eq!(node(&draws, clip, "sun").corners, corners);
    }
    draws.fails(json!({ "clip": clip, "edits": set("sun", "radius", json!("1 2 3")) }));
}

#[test]
fn an_agent_develops_a_picture() {
    use reframe_core::visual::MaskShape;
    let mut draws = Draws::new();
    let clip = draws.card();
    let photo = photo(&mut draws, "sun.png", [255, 200, 0, 255]);
    let place = json!([{ "do": "place", "media": photo, "name": "sun", "x": 0, "y": 0, "width": 10, "height": 10 }]);
    draws.draw(json!({ "clip": clip, "edits": place }));
    let set = |name: &str, property: &str, value: Value| {
        let change = json!({ "property": property, "value": value });
        json!({ "clip": clip, "edits": [{ "do": "set", "node": name, "changes": [change] }] })
    };
    for (property, value) in [
        ("exposure", json!(20)),
        ("vignette", json!(35)),
        ("crop", json!("0.1 0 0.2 0")),
        ("straighten", json!(-3.5)),
        ("quarter_turns", json!(1)),
        ("mirror", json!("across")),
        ("focus", json!("0.5 0")),
        ("filter", json!("mono 80%")),
        (
            "parts",
            json!(
                "circle 0.3 0.4 0.5 0.5 40 exposure 20 contrast 10; linear invert 0.5 0.5 1 1 60 shadows 30"
            ),
        ),
        (
            "repairs",
            json!("heal 0.05 0.1 0: 0.4 0.5, 0.45 0.5; clone 0.1 0 -0.2: 0.8 0.8"),
        ),
    ] {
        draws.draw(set("sun", property, value));
    }
    let own = *node(&draws, clip, "sun").photo.unwrap();
    assert_eq!(
        (own.adjustments.exposure, own.adjustments.vignette),
        (20.0, 35.0)
    );
    assert_eq!(
        (own.crop.top, own.crop.bottom, own.straighten),
        (0.1, 0.2, -3.5)
    );
    assert_eq!((own.turns, own.flip_h, own.flip_v), (1, true, false));
    assert_eq!(own.focus, [0.5, 0.0]);
    let filter = own.filter.unwrap();
    assert_eq!((filter.id.as_str(), filter.intensity), ("mono", 0.8));
    assert_eq!(own.local.len(), 2);
    assert_eq!((own.repairs.len(), own.repairs[0].heal), (2, true));
    assert_eq!(own.repairs[1].from, [0.0, -0.2]);
    assert_eq!(own.local[0].mask.shape, MaskShape::Circle);
    assert_eq!(own.local[0].adjustments.contrast, 10.0);
    assert!(own.local[1].mask.invert);
    for (name, property, value) in [
        ("sun", "exposure", json!(400)),
        ("sun", "filter", json!("grayest")),
        ("sun", "crop", json!("0.6 0 0.6 0")),
        ("sun", "repairs", json!("heal 0.05: 0.5 0.5")),
        ("sun", "hide", json!("0.05 0.5: here")),
        ("bar", "repairs", json!("heal 0.05 0 0: 0.5 0.5")),
        ("sun", "parts", json!("blob 1 1 1 1 1")),
        (
            "sun",
            "parts",
            json!("circle 0.3 0.4 0.5 0.5 40 brightest 3"),
        ),
        ("sun", "lut", json!(photo)),
        ("bar", "exposure", json!(3)),
    ] {
        draws.fails(set(name, property, value));
    }
    let told = draws.draw(set("sun", "parts", json!("none")));
    let told = &part(&told, "sun")["photo"];
    assert_eq!(
        told["adjustments"],
        json!({ "exposure": 20.0, "vignette": 35.0 })
    );
}
