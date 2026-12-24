#![allow(clippy::unwrap_used, clippy::panic)]
//! What an agent learns about footage: its speech, its shots, and pictures that cost no more for a
//! long file than for a short one.

mod common;
#[path = "common/speech.rs"]
mod speech;

use std::sync::Arc;

use common::Bench;
use reframe_core::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::{CancelToken, ImageSource};
use reframe_render::{RenderOptions, Renderer};
use reframe_session::footage::Part as Known;
use reframe_tools::{Code, Part, Reply};
use serde_json::{Value, json};
use speech::FakeSpeech;

fn listening() -> Bench {
    let mut bench = Bench::new();
    bench.state.set_speech_engine(Arc::new(FakeSpeech));
    bench
}

fn seconds(value: &Value) -> f64 {
    value.as_str().unwrap().parse().unwrap()
}

/// The size of the only picture in an answer.
fn size(reply: &Reply) -> (u32, u32) {
    let pictures = reply.parts.iter().filter_map(|part| match part {
        Part::Jpeg(jpeg) => Some(ImageSource::from_bytes(jpeg).unwrap()),
        Part::Text(_) | Part::Mp4(_) => None,
    });
    let pictures: Vec<ImageSource> = pictures.collect();
    assert_eq!(pictures.len(), 1);
    (pictures[0].width(), pictures[0].height())
}

fn text(reply: &Reply) -> &str {
    match &reply.parts[0] {
        Part::Text(text) => text,
        Part::Jpeg(_) | Part::Mp4(_) => panic!("text comes first"),
    }
}

#[test]
fn speech_is_read_without_captions_and_words_that_a_cut_hits_are_named() {
    let mut bench = listening();
    let video = bench.video.0;
    // Loud from 2 to 4 and from 6 to 8, and heard a little early.
    let file = bench.ok("get_transcript", json!({ "media": video, "words": true }));
    assert_eq!(file["of"], "speech");
    assert_eq!(file["language"], "en");
    let lines = file["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!((seconds(&lines[0]["from"]) - 2.0).abs() < 0.3);
    assert!(
        lines[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("one two three")
    );
    assert!(
        bench.state.project().captions.is_empty(),
        "reading adds none"
    );

    // "two" lasts half a second; the clip begins in its middle, at double speed.
    let two = &lines[0]["words"][1];
    let middle = f64::midpoint(seconds(&two[0]), seconds(&two[1])) - 0.1;
    let made = bench.edit(json!([
        { "do": "add_media", "media": video, "from": format!("{middle:.3}"), "to": "5", "as": "a" },
        { "do": "set", "clips": ["$a"], "changes": [{ "property": "speed", "value": 2 }] }
    ]));
    let cut = bench.ok("get_transcript", json!({ "words": true }));
    let line = &cut["lines"][0];
    assert_eq!(line["clip"], made["made"]["a"]["id"]);
    assert_eq!(line["words"][0][2], "two");
    assert_eq!(seconds(&line["words"][0][0]), 0.0);
    assert_eq!(line["words_cut_off"].as_array().unwrap().len(), 1);
    let three = &line["words"][1];
    assert!((seconds(&three[1]) - seconds(&three[0]) - 0.25).abs() < 0.002);

    // Captions are something else, and a second step.
    assert_eq!(
        bench.ok("get_transcript", json!({ "captions": true }))["lines"],
        json!([])
    );
    let ask = json!({ "label": "Captions", "edit": { "do": "transcribe", "media": video } });
    assert_eq!(bench.ok("smart_edit", ask)["captions"], 2);
    let captions = bench.ok("get_transcript", json!({ "captions": true }));
    assert_eq!(captions["of"], "captions");
    assert!(captions["lines"][0]["caption"].is_u64());
}

#[test]
fn spoken_words_are_found_with_times_to_cut_at() {
    let mut bench = listening();
    let video = bench.video.0;
    let before = bench.ok("find_media", json!({ "query": "two three" }));
    assert_eq!(before["media"], json!([]));
    assert_eq!(before["speech_not_searched"], json!([video]));
    let file = bench.ok("get_transcript", json!({ "media": video, "words": true }));
    let words = &file["lines"][1]["words"];
    let found = bench.ok("find_media", json!({ "query": "Two, three!" }));
    let said = found["media"][0]["said"].as_array().unwrap();
    assert_eq!(said.len(), 2);
    assert_eq!(said[1]["from"], words[1][0]);
    assert_eq!(said[1]["to"], words[2][1]);
    assert_eq!(found["media"][0]["has_transcript"], true);
}

#[test]
fn every_shot_is_seen_with_its_times() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let seen = bench
        .call("look", json!({ "media": video, "per_shot": true }))
        .unwrap();
    // It only gets brighter, slowly.
    let about = text(&seen);
    assert!(about.starts_with("shots: 0 to 10, seen at "), "{about}");
    assert!(!about.contains(";"), "one shot only: {about}");
    assert!(seen.untrusted);
    bench.edit(json!([
        { "do": "add_media", "media": video, "from": "1", "to": "2" },
        { "do": "add_media", "media": video, "from": "8", "to": "10" }
    ]));
    let clips = bench.call("look", json!({ "per_shot": true })).unwrap();
    assert_eq!(
        text(&clips),
        "shots: 0 to 1, seen at 0.5; 1 to 3, seen at 2"
    );
    assert_eq!(clips.parts.len(), 3);
    let error = bench.fails("look", json!({ "per_shot": true, "count": 3 }));
    assert_eq!(error.field.as_deref(), Some("per_shot"));
}

#[test]
fn a_look_shows_the_picture_that_is_exported() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([
        { "do": "add_media", "media": video, "from": "3", "to": "9" },
        { "do": "add_text", "text": "Hi", "at": "0", "duration": "6" }
    ]));
    let seen = bench.call("look", json!({ "at": ["2.5"] })).unwrap();
    let options = RenderOptions::default();
    let renderer = Renderer::new(bench.state.root(), options).unwrap();
    let at = Ticks(TICKS_PER_SECOND * 5 / 2);
    let exported = renderer.render_frame(bench.state.project(), at).unwrap();
    let exported = reframe_media::encode_jpeg(&exported, 80).unwrap();
    assert_eq!(seen.parts[1], Part::Jpeg(exported));
}

#[test]
fn pictures_stay_small_however_long_and_large_the_video_is() {
    let mut bench = Bench::new();
    let folder = bench.folder.path().join("large");
    // An hour of one title in 4K.
    bench
        .state
        .new_project("Large", 3840, 2160, FrameRate::FPS_30, Some(&folder), true)
        .unwrap();
    bench.turn = bench.state.begin_turn("Reframe", "Test");
    bench.edit(json!([{ "do": "add_text", "text": "Hi", "at": "0", "duration": "3600" }]));
    let mut look = |arguments: Value| size(&bench.call("look", arguments).unwrap());
    let (width, height) = look(json!({ "count": 36 }));
    assert!(width <= 1568 && height <= 1568, "{width}x{height}");
    let (width, height) = look(json!({ "count": 12, "detail": "high" }));
    assert!(width <= 1568 && height <= 1568, "{width}x{height}");
    assert_eq!(look(json!({ "at": ["9"], "detail": "low" })), (384, 216));
    assert_eq!(look(json!({ "at": ["9"] })), (768, 432));
    // Closer to one quarter of the picture, as large as a whole one.
    let area = json!({ "x": 0.5, "y": 0.5, "width": 0.25, "height": 0.25 });
    assert_eq!(look(json!({ "at": ["9"], "area": area })), (768, 432));
    let error = bench.fails("look", json!({ "count": 13, "detail": "high" }));
    assert_eq!(error.field.as_deref(), Some("count"));
    let area = json!({ "x": 0.9, "y": 0, "width": 0.5, "height": 1 });
    let error = bench.fails("look", json!({ "at": ["9"], "area": area }));
    assert_eq!(error.field.as_deref(), Some("area"));
}

#[test]
fn a_file_without_sound_or_picture_is_refused_by_name() {
    let mut bench = listening();
    let file = bench.folder.path().join("still.jpg");
    let grey = Frame::filled(32, 18, [90, 90, 90, 255]).unwrap();
    std::fs::write(&file, reframe_media::encode_jpeg(&grey, 90).unwrap()).unwrap();
    let imported = bench.state.import_media(&[file]).unwrap();
    let still = imported.imported[0].0;
    let error = bench.fails("get_transcript", json!({ "media": still }));
    assert_eq!(error.code, Code::Missing);
    let error = bench.fails("look", json!({ "media": still, "per_shot": true }));
    assert_eq!(error.field.as_deref(), Some("media"));
    assert_eq!(
        bench.fails("get_transcript", json!({})).code,
        Code::Missing,
        "the timeline is empty"
    );
}

#[test]
fn a_draft_reads_the_speech_of_its_project_and_leaves_the_index_alone() {
    let mut bench = listening();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video }]));
    let asset = bench.video;
    let number = bench.state.open_draft("drafter-1", "Shorter").unwrap();
    let draft = bench.state.draft_editor(number).unwrap();
    // Nothing is known yet, and the worker of the project finds it out.
    let ask = draft.footage().ask(asset, Known::Speech, None).unwrap();
    let known = ask.wait(&CancelToken::new(), |_, _| {}).unwrap();
    drop(ask);
    assert!(known.speech.is_some());
    draft.poll();
    let project = bench.state.footage();
    assert!(project.known(asset).speech.is_some());
    bench.state.discard_draft(number).unwrap();
    // The worker goes on when the draft is gone.
    let ask = project.ask(asset, Known::Sound, None).unwrap();
    assert!(
        ask.wait(&CancelToken::new(), |_, _| {})
            .unwrap()
            .sound
            .is_some()
    );
}
