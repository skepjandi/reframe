//! Stills through the tools of an agent.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::Bench;
use serde_json::json;

const CARD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720">
<rect id="back" x="0" y="0" width="1280" height="720" fill="#123a5c"/>
<text id="title" x="640" y="380" font-size="120" fill="#ffffff" text-anchor="middle">Bread</text></svg>"##;

#[test]
fn an_agent_draws_a_thumbnail_translates_it_and_makes_another_size() {
    let mut bench = Bench::new();
    let video = bench.state.project().timeline.clone();
    bench.edit(json!([
        { "do": "still", "purpose": "youtube", "width": 1280, "height": 720, "as": "card" },
    ]));
    let clip = bench.state.project().stills[0].clip.id;
    assert!(
        bench.state.project_snapshot().open_still.is_none(),
        "the user's player is left alone"
    );
    let revision = bench.state.revision();
    bench.ok(
        "edit_graphic",
        json!({ "label": "Draw", "base_revision": revision, "clip": clip.0, "svg": CARD }),
    );
    bench.edit(json!([
        { "do": "translate_still", "clip": clip.0, "language": "de", "words": [{ "node": "title", "text": "Brot" }] },
        { "do": "still", "like": clip.0, "purpose": "story" },
    ]));
    let project = bench.state.project();
    let [card, story] = &project.stills[..] else {
        panic!("{:?}", project.stills)
    };
    assert_eq!((story.width, story.height), (1080, 1920));
    assert_eq!(story.languages[0].words[0].text, "Brot");
    assert_eq!(card.purpose.as_deref(), Some("youtube"));
    assert_eq!(project.timeline, video);

    let told = bench.ok("get_project", json!({}));
    assert_eq!(told["stills"][0]["clip"], clip.0);
    assert_eq!(told["stills"][1]["languages"], json!(["de"]));
    let words = json!([{ "node": "titel", "text": "x" }]);
    let error = bench.edit_fails(json!([
        { "do": "translate_still", "clip": clip.0, "language": "de", "words": words },
    ]));
    assert_eq!(error.field.as_deref(), Some("words"));
    assert_eq!(error.choices[0], "title");

    // Pictures of both, under one name, and then without the first one.
    bench.edit(json!([{ "do": "remove_still", "clip": clip.0 }]));
    assert_eq!(bench.state.project().stills.len(), 1);
    let seen = bench.call(
        "look",
        json!({ "still": bench.state.project().stills[0].clip.id.0 }),
    );
    assert_eq!(seen.unwrap().parts.len(), 2, "words and one picture");
    let exported = bench.ok("export", json!({ "name": "Pictures", "stills": true }));
    assert_eq!(exported["exported"], "exports/Pictures");
    let folder = bench.state.folder().unwrap().join("exports/Pictures");
    assert!(folder.join("story.jpg").is_file() && folder.join("de/story.jpg").is_file());
}

#[test]
fn a_still_begins_with_a_picture_of_the_video() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video }]));
    let assets = bench.state.project().assets.len();
    bench.edit(json!([
        { "do": "still", "purpose": "youtube", "title": "Hey", "at": "1" },
    ]));
    let project = bench.state.project();
    assert_eq!(
        (project.stills.len(), project.assets.len()),
        (1, assets + 1)
    );
    let picture = &project.assets[assets];
    assert!(bench.state.folder().unwrap().join(&picture.path).is_file());
}

/// The layers of the first still as they are saved, by name.
fn layers(bench: &Bench) -> std::collections::BTreeMap<String, String> {
    let project = bench.state.project();
    let graphic = project.stills[0].graphic().unwrap();
    let nodes = graphic.nodes.iter();
    nodes
        .map(|node| (node.name.clone(), serde_json::to_string(node).unwrap()))
        .collect()
}

fn changed(
    one: &std::collections::BTreeMap<String, String>,
    other: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    let names = one.keys().chain(other.keys());
    let names: std::collections::BTreeSet<_> = names.collect();
    let differ = names
        .into_iter()
        .filter(|name| one.get(*name) != other.get(*name));
    differ.cloned().collect()
}

#[test]
fn a_request_about_one_layer_leaves_the_others_as_they_are() {
    const POSTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1400">
<rect id="background" width="1000" height="1400" fill="#102030"/>
<rect id="saxophone" x="300" y="500" width="400" height="500" fill="#cc8833"/>
<text id="title" x="100" y="300" font-size="160" fill="#ffffff">Jazz Night</text>
<text id="date" x="100" y="420" font-size="60" fill="#ffcc00">Friday 8 pm</text>
<text id="place" x="100" y="1250" font-size="60" fill="#ffffff">Blue Room</text></svg>"##;
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "still", "width": 1000, "height": 1400, "name": "Poster" }]));
    let clip = bench.state.project().stills[0].clip.id;
    let draw = |bench: &mut Bench, more: serde_json::Value| {
        let mut call =
            json!({ "label": "Draw", "base_revision": bench.state.revision(), "clip": clip.0 });
        for (key, value) in more.as_object().unwrap() {
            call[key] = value.clone();
        }
        bench.ok("edit_graphic", call);
    };
    // One that was there before the agent came.
    let empty = layers(&bench);
    draw(&mut bench, json!({ "svg": POSTER }));
    let graphic = bench.state.project().stills[0].graphic().unwrap();
    for node in &graphic.nodes {
        assert_eq!(
            node.by_agent,
            !empty.contains_key(&node.name),
            "{}",
            node.name
        );
    }

    // By hand, between two requests.
    let title = graphic
        .nodes
        .iter()
        .find(|node| node.name == "title")
        .unwrap()
        .id;
    let changes = json!({ "x": 140 }).as_object().unwrap().clone();
    let by_hand = reframe_core::Operation::UpdateNode {
        clip,
        node: title,
        changes,
    };
    bench.state.apply(by_hand).unwrap();

    let before = layers(&bench);
    draw(
        &mut bench,
        json!({ "edits": [{ "do": "set", "node": "date", "changes": [{ "property": "y", "value": 1280 }] }] }),
    );
    let moved = layers(&bench);
    assert_eq!(changed(&before, &moved), ["date"]);

    let other = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1400"><circle id="trumpet" cx="500" cy="750" r="200" fill="#ccaa33"/></svg>"##;
    draw(
        &mut bench,
        json!({ "svg": other, "edits": [{ "do": "remove", "node": "saxophone" }] }),
    );
    let swapped = layers(&bench);
    assert_eq!(changed(&moved, &swapped), ["saxophone", "trumpet"]);

    // Another shape is another still; the first one stays.
    bench.edit(json!([{ "do": "still", "like": clip.0, "width": 1000, "height": 1000 }]));
    assert_eq!(layers(&bench), swapped);
    let square = bench.state.project().stills[1].graphic().unwrap();
    assert_eq!(square.nodes.len(), swapped.len());

    let told = bench.ok("check_edit", json!({ "still": clip.0 }));
    assert!(
        told["findings"].is_array() && told.get("numbers").is_none(),
        "{told}"
    );
    let wrong = bench.call("check_edit", json!({ "still": 9999 }));
    assert_eq!(wrong.unwrap_err().field.as_deref(), Some("still"));
}
