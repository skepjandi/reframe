#![allow(clippy::unwrap_used, clippy::panic)]
//! Versions to choose from: what the project holds before, after and after a change of mind.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::Bench;
use reframe_core::Project;
use reframe_media::CancelToken;
use reframe_session::state::EditorState;
use reframe_session::versions::PICTURES;
use reframe_tools::desk::{Answer, Asked, Caller, Desk, Turn};
use reframe_tools::policy::{Mode, Policy};
use reframe_tools::{Code, Part, Reply, Result, Started};
use serde_json::{Value, json};

fn offer() -> Value {
    let mark = |label: &str| json!([{ "do": "add_marker", "at": "1", "label": label }]);
    json!({ "question": "Which opening?", "versions": [
        { "tries": "Calm", "edits": mark("calm") },
        { "tries": "Fast", "edits": mark("fast").to_string() },
        { "tries": "Dark", "edits": [
            { "do": "set", "clips": ["$first"], "changes": [{ "property": "opacity", "value": 0 }] }] },
    ] })
}

/// A project with one clip, and the offer about it.
fn bench() -> (Bench, Value) {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "to": "3" }]));
    let clip = bench.state.project().timeline.main.clips[0].id.0;
    let text = offer().to_string().replace("\"$first\"", &clip.to_string());
    (bench, serde_json::from_str(&text).unwrap())
}

fn labels(project: &Project) -> Vec<&str> {
    project.markers.iter().map(|m| m.label.as_str()).collect()
}

/// Offers, and answers with `answer` when asked. Returns what the agent is told.
fn choose(
    state: &mut EditorState,
    desk: &mut Desk,
    caller: &Caller,
    offer: Value,
    answer: &str,
) -> Result<Reply> {
    let theirs = caller.clone();
    let turn = Turn {
        name: "t".into(),
        label: "Make it".into(),
    };
    let agent = std::thread::spawn(move || {
        theirs.call(&turn, "offer_versions", offer, &CancelToken::new())
    });
    let limit = Instant::now() + Duration::from_secs(60);
    while !agent.is_finished() {
        desk.wait(state, Duration::from_millis(5));
        state.poll();
        for ask in desk.questions() {
            let Asked::Question(question) = &ask.what else {
                panic!("a question")
            };
            assert_eq!(question.options, ["Calm", "Fast", "Dark", "None of these"]);
            assert_eq!(question.versions.len(), 3);
            assert!(
                labels(state.project()).is_empty(),
                "nothing is in the project before"
            );
            desk.answer(ask.id, Answer::Text(answer.to_owned()), state)
                .unwrap();
        }
        assert!(Instant::now() < limit);
    }
    agent.join().unwrap()
}

fn text(reply: &Reply) -> String {
    let texts = reply.parts.iter().filter_map(|part| match part {
        Part::Text(text) => Some(text.as_str()),
        Part::Jpeg(_) | Part::Mp4(_) => None,
    });
    texts.collect()
}

fn draft(state: &EditorState, label: &str) -> u32 {
    let offer = state.offer().unwrap();
    offer
        .versions
        .iter()
        .find(|v| v.label == label)
        .unwrap()
        .draft
}

#[test]
fn a_pick_is_one_step_and_can_be_changed() {
    let (bench, offer) = bench();
    let mut state = bench.state;
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("reframe", Policy::new(Mode::Edit));
    let before = state.project().clone();
    let told = choose(&mut state, &mut desk, &caller, offer, "Fast\na bit shorter").unwrap();
    let told = text(&told);
    assert!(
        told.contains("Fast") && told.contains("a bit shorter"),
        "{told}"
    );
    assert_eq!(labels(state.project()), ["fast"]);
    let fast = state.project().clone();
    let picked = |state: &EditorState| state.offer().unwrap().picked(state.revision());
    assert_eq!(picked(&state), Some(draft(&state, "Fast")));

    // Another one takes its place, and does not come on top.
    state.choose_version(draft(&state, "Calm")).unwrap();
    assert_eq!(labels(state.project()), ["calm"]);
    assert!(state.choose_version(draft(&state, "Calm")).is_err());
    state.choose_version(draft(&state, "Fast")).unwrap();
    assert_eq!(state.project().markers, fast.markers);
    assert_eq!(state.project().timeline, fast.timeline);

    // One undo is back at the beginning, and any of them can be picked again.
    assert!(state.undo().unwrap());
    assert_eq!(
        (state.project().markers.len(), &state.project().timeline),
        (0, &before.timeline)
    );
    assert_eq!(picked(&state), None);
    state.choose_version(draft(&state, "Dark")).unwrap();
    assert_eq!(state.project().timeline.main.clips[0].opacity, 0.0);
}

#[test]
fn what_the_user_changed_meanwhile_is_not_overwritten() {
    let (bench, offer) = bench();
    let mut state = bench.state;
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("reframe", Policy::new(Mode::Edit));
    let told = choose(
        &mut state,
        &mut desk,
        &caller,
        offer,
        "None of these\ntoo loud",
    )
    .unwrap();
    assert_eq!(text(&told), "None of these\ntoo loud");
    assert!(state.project().markers.is_empty());
    let clip = state.project().timeline.main.clips[0].id.0;
    let set = json!({ "clip": clip, "path": "opacity", "value": 0.5 });
    assert!(state.invoke("set_property", &set).ok);
    // The same property: refused. Something else: both are there.
    let refused = state.choose_version(draft(&state, "Dark")).unwrap_err();
    assert!(
        refused.to_string().contains("Nothing was applied"),
        "{refused}"
    );
    state.choose_version(draft(&state, "Calm")).unwrap();
    assert_eq!(state.project().timeline.main.clips[0].opacity, 0.5);
    assert_eq!(labels(state.project()), ["calm"]);
    // A refused change of mind leaves the one that was picked.
    assert!(state.choose_version(draft(&state, "Dark")).is_err());
    assert_eq!(labels(state.project()), ["calm"]);
}

#[test]
fn a_new_offer_takes_the_place_of_the_old_one_and_a_bad_one_leaves_nothing() {
    let (mut bench, offer) = bench();
    for (broken, why) in [
        (
            json!({ "question": "Which?", "versions": [offer["versions"][0]] }),
            "one is no choice",
        ),
        (
            json!({ "question": "Which?", "versions": [offer["versions"][0], offer["versions"][0]] }),
            "twice the same",
        ),
        (
            json!({ "question": "Which?", "versions": [offer["versions"][0], { "tries": "x" }] }),
            "nothing in it",
        ),
        (
            json!({ "question": "Which?", "versions": [offer["versions"][0],
            { "tries": "x", "edits": [{ "do": "remove_markers", "markers": [999] }] }] }),
            "an edit that fails",
        ),
        (
            json!({ "question": "Which?", "versions": [offer["versions"][0], { "tries": "x", "draft": 99 }] }),
            "no such draft",
        ),
    ] {
        bench.fails("offer_versions", broken);
        assert!(
            bench.state.drafts().is_empty() && bench.state.offer().is_none(),
            "{why}"
        );
    }
    for _ in 0..4 {
        let started = bench.start("offer_versions", &offer).unwrap();
        assert!(matches!(started, Started::Ask(_)));
        assert_eq!(bench.state.drafts().len(), 3);
    }
    // Nobody chooses after a restart.
    bench.state.save_project().unwrap();
    let folder = bench.folder.path().join("project");
    drop(bench.state);
    let mut again = EditorState::with_audio(reframe_session::audio_engine::silent_factory());
    again.open_project(&folder, false).unwrap();
    assert!(again.drafts().is_empty());
}

#[test]
fn the_loops_show_each_version_and_begin_before_the_difference() {
    let (mut bench, offer) = bench();
    bench.start("offer_versions", &offer).unwrap();
    let limit = Instant::now() + Duration::from_secs(60);
    while bench.state.loops().ready() < PICTURES {
        assert!(Instant::now() < limit, "they are never drawn");
        std::thread::sleep(Duration::from_millis(5));
    }
    let shade = |label: &str, n: usize| {
        let picture = bench.state.loops().picture(draft(&bench.state, label), n);
        let picture = picture.unwrap();
        picture.data()[picture.data().len() / 2]
    };
    // The video gets brighter; the version without its clip stays black.
    assert!(shade("Calm", 25) > shade("Calm", 0) + 20);
    assert_eq!(shade("Dark", 0).max(shade("Dark", 25)), 0);
    // What is thrown away has no pictures.
    let calm = draft(&bench.state, "Calm");
    bench.start("offer_versions", &offer).unwrap();
    assert!(bench.state.loops().picture(calm, 0).is_none());
}

#[test]
fn a_helper_cannot_offer_from_its_draft() {
    let (mut bench, offer) = bench();
    let draft = bench.state.open_draft("drafter", "Short").unwrap();
    let editor = bench.state.draft_editor(draft).unwrap();
    let turn = editor.begin_turn("drafter", "Short");
    let mut policy = Policy::new(Mode::Edit);
    let refused = policy.start(editor, &turn, "offer_versions", &offer);
    assert_eq!(refused.err().map(|e| e.code), Some(Code::NotNow));
}
