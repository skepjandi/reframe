#![allow(clippy::unwrap_used, clippy::panic)]
//! Agents on their own threads, one project, and a user who answers.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::Bench;
use reframe_media::CancelToken;
use reframe_session::downloads::{Answer as Served, Transport};
use reframe_session::state::EditorState;
use reframe_tools::desk::{Answer, Asked, Caller, Desk, Turn};
use reframe_tools::policy::{Decision, Mode, Outside, Policy};
use reframe_tools::{Code, Effect, Part, Reply, Result};
use serde_json::{Value, json};

fn desk() -> Desk {
    Desk::new(Arc::new(|| {}))
}

fn turn(name: &str) -> Turn {
    Turn {
        name: name.to_owned(),
        label: "Test".to_owned(),
    }
}

fn mark(revision: u64) -> Value {
    mark_at("1", revision)
}

fn mark_at(at: &str, revision: u64) -> Value {
    json!({ "label": "Mark", "base_revision": revision, "edits": [{ "do": "add_marker", "at": at }] })
}

/// Serves until `calls`, which run on a thread of their own, are done. `user` sees the desk.
fn during<T: Send + 'static>(
    state: &mut EditorState,
    desk: &mut Desk,
    calls: impl FnOnce() -> T + Send + 'static,
    mut user: impl FnMut(&mut Desk, &mut EditorState),
) -> T {
    let thread = std::thread::spawn(calls);
    let limit = Instant::now() + Duration::from_secs(60);
    while !thread.is_finished() {
        desk.wait(state, Duration::from_millis(5));
        state.poll();
        user(desk, state);
        assert!(Instant::now() < limit, "a call never ends");
    }
    thread.join().unwrap()
}

fn call(caller: &Caller, name: &str, tool: &str, arguments: Value) -> Result<Reply> {
    caller.call(&turn(name), tool, arguments, &CancelToken::new())
}

fn code<T>(result: Result<T>) -> Option<Code> {
    result.err().map(|error| error.code)
}

#[test]
fn calls_of_one_name_are_one_turn() {
    let Bench { mut state, .. } = Bench::new();
    let mut desk = desk();
    let caller = desk.seat("Claude", Policy::new(Mode::Edit));
    let revision = state.revision();
    let results = during(
        &mut state,
        &mut desk,
        move || {
            [
                ("one", mark_at("1", revision)),
                ("one", mark_at("2", revision)),
                ("two", mark_at("3", revision)),
            ]
            .map(|(name, edit)| call(&caller, name, "apply_edits", edit).is_ok())
        },
        |_, _| {},
    );
    // The turn before made the project another one than "two" says it read; markers overlap.
    assert_eq!(results, [true, true, false]);
    let shown = state.history_snapshot().turn.unwrap();
    assert_eq!(shown.steps, 2);
}

#[test]
fn two_agents_work_side_by_side_without_overwriting_each_other() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    let made = bench.edit(json!([
        { "do": "add_media", "media": video, "as": "a" },
        { "do": "add_text", "text": "Hi", "at": "1", "as": "b" }
    ]));
    let (a, b) = (
        made["made"]["a"]["id"].clone(),
        made["made"]["b"]["id"].clone(),
    );
    let mut state = bench.state;
    let mut desk = desk();
    let first = desk.seat("One", Policy::new(Mode::Edit));
    let second = desk.seat("Two", Policy::new(Mode::Edit));
    let revision = state.revision();
    let set = move |clip: &Value, value: f64| {
        json!({ "label": "Fade", "base_revision": revision, "edits": [
            { "do": "set", "clips": [clip], "changes": [{ "property": "opacity", "value": value }] }] })
    };
    let results = during(
        &mut state,
        &mut desk,
        move || {
            [
                call(&first, "x", "apply_edits", set(&a, 0.5)),
                call(&second, "x", "apply_edits", set(&b, 0.4)),
                call(&second, "x", "apply_edits", set(&a, 0.3)),
            ]
            .map(code)
        },
        |_, _| {},
    );
    assert_eq!(results, [None, None, Some(Code::Stale)]);
}

#[test]
fn the_user_answers_and_the_call_goes_on() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([{ "do": "add_media", "media": video, "to": "0.5" }]));
    let mut state = bench.state;
    let mut desk = desk();
    let caller = desk.seat("Claude", Policy::new(Mode::Edit));
    let question = json!({ "question": "Which?", "options": ["Long", "Short"] });
    let mut seen = Vec::new();
    let results = during(
        &mut state,
        &mut desk,
        move || {
            let told = call(&caller, "x", "ask_user", question).unwrap();
            let refused = call(&caller, "x", "export", json!({ "name": "No" }));
            let done = call(&caller, "x", "export", json!({ "name": "Yes" })).unwrap();
            (told, code(refused), done)
        },
        |desk, state| {
            for ask in desk.questions() {
                assert_eq!(ask.agent, "Claude");
                let answer = match &ask.what {
                    Asked::Question(question) => Answer::Text(question.options[1].clone()),
                    Asked::Approval(approval) if approval.arguments[0].1 == "No" => {
                        // An answer of the wrong kind leaves the question open.
                        let wrong = Answer::Text("yes".to_owned());
                        assert!(desk.answer(ask.id, wrong, state).is_err());
                        Answer::Decision(Decision::No)
                    }
                    Asked::Approval(_) => Answer::Decision(Decision::Once),
                    Asked::Models(_) => panic!("no model is needed"),
                };
                desk.answer(ask.id, answer, state).unwrap();
                assert!(
                    desk.answer(ask.id, Answer::Text(String::new()), state)
                        .is_err()
                );
                seen.push(ask.id);
            }
        },
    );
    assert_eq!(results.0.parts, [Part::Text("Short".to_owned())]);
    assert_eq!(results.1, Some(Code::Refused));
    assert!(matches!(&results.2.parts[0], Part::Text(text) if text.contains("Yes.mp4")));
    assert_eq!(seen.len(), 3);
    assert!(!desk.is_busy());
}

/// A network without a connection, which counts what is asked of it.
#[derive(Default)]
struct Down(AtomicUsize);

impl Transport for Down {
    fn get(&self, _: &str, _: u64, _: &CancelToken) -> std::result::Result<Served, String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Err("there is no connection".to_owned())
    }
}

#[test]
fn a_call_that_lacks_a_model_asks_the_user_and_goes_on() {
    // One finds out at once that a model is missing, the other in the background.
    let cut_out = |clip: u64, revision: u64| {
        let edits = json!([{ "do": "cutout", "clip": clip, "on": true }]);
        (
            "apply_edits",
            json!({ "label": "Cut out", "base_revision": revision, "edits": edits }),
        )
    };
    let listen = |_, _| ("get_transcript", json!({}));
    let calls: [&dyn Fn(u64, u64) -> (&'static str, Value); 2] = [&cut_out, &listen];
    for make in calls {
        let mut bench = Bench::new();
        let made = bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "as": "a" }]));
        let clip = made["made"]["a"]["id"].as_u64().unwrap();
        let (tool, arguments) = make(clip, bench.state.revision());
        let mut state = bench.state;
        let models = bench.folder.path().join("models");
        state.set_models_dir(models.clone());
        let mut desk = desk();
        let caller = desk.seat("Claude", Policy::new(Mode::Edit));
        let mut run = |state: &mut EditorState,
                       user: &mut dyn FnMut(&mut Desk, &mut EditorState)| {
            let (caller, arguments) = (caller.clone(), arguments.clone());
            let calling = move || call(&caller, "x", tool, arguments);
            during(state, &mut desk, calling, |desk, state| user(desk, state)).unwrap_err()
        };
        // A program without a network cannot offer anything.
        let error = run(&mut state, &mut |desk, _| {
            assert!(desk.questions().is_empty())
        });
        assert_eq!(error.code, Code::Missing, "{tool}");

        let network = Arc::new(Down::default());
        state.set_transport(Arc::clone(&network) as Arc<dyn Transport>);
        let say = |decision: Decision| {
            move |desk: &mut Desk, state: &mut EditorState| {
                for ask in desk.questions() {
                    assert!(matches!(&ask.what, Asked::Models(offer) if offer.bytes > 1_000_000));
                    let always = Answer::Decision(Decision::Conversation);
                    assert!(desk.answer(ask.id, always, state).is_err());
                    desk.answer(ask.id, Answer::Decision(decision), state)
                        .unwrap();
                }
            }
        };
        let error = run(&mut state, &mut say(Decision::No));
        assert_eq!(
            (error.code, network.0.load(Ordering::Relaxed)),
            (Code::Refused, 0)
        );
        let error = run(&mut state, &mut say(Decision::Once));
        assert_eq!(error.code, Code::Missing);
        assert!(error.message.contains("there is no connection"), "{error}");
        assert!(network.0.load(Ordering::Relaxed) > 0);

        // The files come from elsewhere while it asks. They are none, so the call runs again and
        // fails for another reason.
        let error = run(&mut state, &mut |desk, state| {
            for ask in desk.questions() {
                let Asked::Models(offer) = ask.what else {
                    panic!("another question");
                };
                let store = state.model_store().unwrap();
                std::fs::create_dir_all(&models).unwrap();
                for id in offer.models {
                    let entry = store.manifest().get(&id).unwrap();
                    let file = std::fs::File::create(models.join(&entry.file)).unwrap();
                    file.set_len(entry.size).unwrap();
                }
            }
        });
        assert!(
            !matches!(error.code, Code::Missing | Code::Refused),
            "{tool}: {error:?}"
        );
        assert!(!desk.is_busy());
    }
}

fn outside(tool: &str, arguments: Value, may_repeat: bool) -> Outside {
    Outside {
        server: "server-1".to_owned(),
        name: "Stock".to_owned(),
        tool: tool.to_owned(),
        arguments,
        parts: Vec::new(),
        may_repeat,
        here: false,
    }
}

#[test]
fn nothing_goes_to_a_server_before_the_user_saw_all_of_it() {
    let mut state = Bench::new().state;
    let mut desk = desk();
    let caller = desk.seat("Claude", Policy::new(Mode::Edit));
    let sent = json!({ "query": "x".repeat(5_000) });
    let calls = [
        outside("search", sent.clone(), false),
        outside("search", sent, false),
        outside("buy", json!({ "id": 1 }), true),
        outside("buy", json!({ "id": 2 }), true),
        outside("search", json!({ "query": "x".repeat(9_000) }), false),
    ];
    let mut seen = Vec::new();
    let results = during(
        &mut state,
        &mut desk,
        move || {
            calls.map(|call| {
                let result = caller.may_call_outside(&turn("x"), call, &CancelToken::new());
                code(result)
            })
        },
        |desk, state| {
            for ask in desk.questions() {
                let Asked::Approval(approval) = ask.what else {
                    panic!("another question");
                };
                assert_eq!(approval.server.as_deref(), Some("Stock"));
                seen.push((approval.arguments[0].1.len(), approval.may_repeat));
                let decision = match seen.len() {
                    1 => Decision::No,
                    // It cannot be allowed for longer when the user did not say so before.
                    _ => Decision::Conversation,
                };
                desk.answer(ask.id, Answer::Decision(decision), state)
                    .unwrap();
            }
        },
    );
    let refused = Some(Code::Refused);
    assert_eq!(
        results,
        [refused, None, None, None, Some(Code::InvalidValue)]
    );
    // Shown whole; the second purchase was allowed with the first, the long one never asked.
    assert_eq!(seen, [(5_000, false), (5_000, false), (1, true)]);
}

#[test]
fn in_plan_mode_and_without_a_user_nothing_goes_out() {
    let mut state = Bench::new().state;
    let mut desk = desk();
    let plan = desk.seat("Claude", Policy::new(Mode::Plan));
    let alone = desk.seat("Claude", Policy::alone(Mode::Edit, ["export"]));
    let results = during(
        &mut state,
        &mut desk,
        move || {
            [plan, alone].map(|caller| {
                let call = outside("search", json!({}), true);
                code(caller.may_call_outside(&turn("x"), call, &CancelToken::new()))
            })
        },
        |desk, _| assert!(desk.questions().is_empty()),
    );
    assert_eq!(results, [Some(Code::Refused); 2]);
}

#[test]
fn stopping_ends_whatever_a_call_waits_for() {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0 }]));
    let mut state = bench.state;
    let mut desk = desk();
    let caller = desk.seat("Claude", Policy::new(Mode::Edit));
    for (tool, arguments) in [
        ("export", json!({ "name": "x" })),
        (
            "ask_user",
            json!({ "question": "Which?", "options": ["A", "B"] }),
        ),
    ] {
        let cancel = CancelToken::new();
        let (theirs, ours) = (caller.clone(), cancel.clone());
        let result = during(
            &mut state,
            &mut desk,
            move || theirs.call(&turn("x"), tool, arguments, &ours),
            |desk, _| {
                if !desk.questions().is_empty() {
                    cancel.cancel();
                }
            },
        );
        assert_eq!(code(result), Some(Code::Cancelled), "{tool}");
        assert!(desk.questions().is_empty());
    }
    // The user takes something back: that stops the turn, also while it asks.
    let result = during(
        &mut state,
        &mut desk,
        {
            let caller = caller.clone();
            move || call(&caller, "y", "export", json!({ "name": "x" }))
        },
        |desk, state| {
            if !desk.questions().is_empty() {
                state.undo().unwrap();
            }
        },
    );
    assert_eq!(code(result), Some(Code::Cancelled));
}

#[test]
fn a_project_that_was_closed_answers_nobody() {
    let desk_gone = {
        let mut desk = desk();
        desk.seat("Claude", Policy::new(Mode::Edit))
    };
    let result = call(&desk_gone, "x", "get_project", json!({}));
    assert_eq!(code(result), Some(Code::Failed));
}

#[test]
fn an_agent_that_leaves_takes_its_questions_along() {
    let Bench { mut state, .. } = Bench::new();
    let mut desk = desk();
    let caller = desk.seat("Claude", Policy::new(Mode::Edit));
    let other = caller.clone();
    let cancel = CancelToken::new();
    let theirs = cancel.clone();
    let result = during(
        &mut state,
        &mut desk,
        move || other.call(&turn("x"), "export", json!({ "name": "x" }), &theirs),
        |desk, _| {
            if !desk.questions().is_empty() {
                cancel.cancel();
            }
        },
    );
    assert_eq!(code(result), Some(Code::Cancelled));
    drop(caller);
    desk.serve(&mut state);
    assert!(desk.questions().is_empty() && !desk.is_busy());
}

#[test]
fn a_helper_sits_beside_its_agent_and_never_above_it() {
    let bench = Bench::new();
    let mut state = bench.state;
    let mut desk = desk();
    let main = desk.seat("Reframe", Policy::new(Mode::Edit));
    let tools = ["get_project", "apply_edits", "export"].map(str::to_owned);
    let reads = main.helper("scout-1", &tools, Effect::View);
    let writes = main.helper("draft-1", &tools, Effect::File);
    let revision = state.revision();
    let mut asked = Vec::new();
    let helpers = (reads.clone(), writes.clone());
    let results = during(
        &mut state,
        &mut desk,
        move || {
            let (reads, writes) = helpers;
            let export = json!({ "name": "x" });
            [
                code(call(&reads, "a", "get_project", json!({}))),
                code(call(&reads, "a", "apply_edits", mark(revision))),
                code(call(&reads, "a", "look", json!({}))),
                code(call(&writes, "a", "apply_edits", mark(revision))),
                code(call(&writes, "a", "export", export)),
            ]
        },
        |desk, state| {
            for ask in desk.questions() {
                asked.push(ask.agent.clone());
                desk.answer(ask.id, Answer::Decision(Decision::No), state)
                    .unwrap();
            }
        },
    );
    let refused = Some(Code::Refused);
    assert_eq!(results, [None, refused, refused, None, refused]);
    // The user reads who asks.
    assert_eq!(asked, ["draft-1"]);

    // The user wants a plan only, while the helper is at work.
    desk.policy_mut(&main).unwrap().set_mode(Mode::Plan);
    let revision = state.revision();
    let helper = writes.clone();
    let planned = during(
        &mut state,
        &mut desk,
        move || call(&helper, "b", "apply_edits", mark(revision)),
        |_, _| {},
    );
    assert_eq!(code(planned), refused);

    // Without its agent it has no business here.
    drop(main);
    let gone = during(
        &mut state,
        &mut desk,
        move || call(&writes, "c", "get_project", json!({})),
        |_, _| {},
    );
    assert_eq!(code(gone), Some(Code::Failed));
}

fn told(reply: Result<Reply>) -> Value {
    let reply = reply.unwrap();
    let Part::Text(text) = &reply.parts[0] else {
        panic!("text comes first")
    };
    let text = text.strip_prefix("<from_the_project>\n").unwrap_or(text);
    let json = text.lines().next().unwrap();
    serde_json::from_str(json).unwrap()
}

#[test]
fn a_helper_that_edits_works_in_a_draft_and_the_agent_decides() {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "to": "2" }]));
    let mut state = bench.state;
    let mut desk = desk();
    // Even where every edit of the project is asked for.
    let main = desk.seat("Reframe", Policy::new(Mode::Ask));
    let before = state.project().clone();
    let tools = ["get_project", "apply_edits", "smart_edit", "export"].map(str::to_owned);
    let (agent, wanted) = (main.clone(), tools.clone());
    let made = during(
        &mut state,
        &mut desk,
        move || {
            let (helper, draft) = agent.draft_helper("drafter-1", "Mark it", &wanted).unwrap();
            let revision = told(call(&helper, "a", "get_project", json!({})))["revision"].clone();
            let done = call(
                &helper,
                "a",
                "apply_edits",
                mark(revision.as_u64().unwrap()),
            );
            assert_eq!(code(done), None);
            let export = call(&helper, "a", "export", json!({ "name": "x" }));
            assert_eq!(code(export), Some(Code::Refused));
            // Going on later is going on in the same draft.
            drop(helper);
            let (_, again) = agent.draft_helper("drafter-1", "More", &wanted).unwrap();
            assert_eq!(draft, again);
            let (_, other) = agent.draft_helper("drafter-2", "Nothing", &wanted).unwrap();
            assert_ne!(draft, other);
            draft
        },
        |desk, _| assert!(desk.questions().is_empty()),
    );
    desk.serve(&mut state);
    assert_eq!(state.project(), &before);
    let left: Vec<u32> = state.drafts().iter().map(|note| note.number).collect();
    assert_eq!(left, [made]);

    let decide = move |what: &str| json!({ "draft": made, "do": what });
    let agent = main.clone();
    let mut asked = 0;
    let results = during(
        &mut state,
        &mut desk,
        move || {
            let look = call(&agent, "b", "draft", decide("look")).unwrap();
            assert!(look.parts.iter().any(|part| matches!(part, Part::Jpeg(_))));
            let changes = told(call(&agent, "b", "draft", decide("changes")));
            assert_eq!(changes["dry_run"], true);
            let kept = told(call(&agent, "b", "draft", decide("keep")));
            let applied = code(call(&agent, "b", "draft", decide("apply")));
            let twice = code(call(&agent, "b", "draft", decide("apply")));
            (kept["kept_as"].clone(), applied, twice)
        },
        |desk, state| {
            for ask in desk.questions() {
                asked += 1;
                desk.answer(ask.id, Answer::Decision(Decision::Once), state)
                    .unwrap();
            }
        },
    );
    assert_eq!((results.1, results.2), (None, Some(Code::NotFound)));
    assert_eq!(asked, 3);
    assert_eq!(state.project().markers.len(), 1);
    assert!(state.undo().unwrap());
    assert_eq!(state.project(), &before);

    // What was kept is a project of its own, media included.
    let kept = bench.folder.path().join(results.0.as_str().unwrap());
    let mut other = EditorState::with_audio(reframe_session::audio_engine::silent_factory());
    let opened = other.open_project(&kept, false).unwrap();
    assert!(opened.missing_media.is_empty());
    assert_eq!(other.project().markers.len(), 1);

    // With a plan only, nobody edits anywhere.
    desk.policy_mut(&main).unwrap().set_mode(Mode::Plan);
    let planned = during(
        &mut state,
        &mut desk,
        move || {
            let (helper, _) = main.draft_helper("drafter-3", "x", &tools).unwrap();
            let revision = told(call(&helper, "a", "get_project", json!({})))["revision"].clone();
            code(call(
                &helper,
                "a",
                "apply_edits",
                mark(revision.as_u64().unwrap()),
            ))
        },
        |_, _| {},
    );
    assert_eq!(planned, Some(Code::Refused));
}
