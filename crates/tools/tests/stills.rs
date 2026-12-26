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
