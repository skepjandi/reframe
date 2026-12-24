#![cfg(feature = "project-tests")]
#![allow(clippy::unwrap_used, clippy::panic)]
//! The whole agent on a real project: a scripted model, the loop, the desk, permissions, undo.

#[path = "../../tools/tests/common/mod.rs"]
mod common;
#[path = "../../tools/tests/common/orders.rs"]
mod orders;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::Bench;
use reframe_agent::conversation::{Conversation, Outcome};
use reframe_agent::engine::{Engine, Event, Message, Settings};
use reframe_agent::fake::{Fake, Step};
use reframe_agent::helpers::{Definition, Delegating, Helpers, Room, Roster, Staff, State};
use reframe_agent::model::{Block, Cancel, Capabilities, Request};
use reframe_agent::project::{ProjectTools, ProjectWorkshop};
use reframe_session::state::EditorState;
use reframe_skills::Library;
use reframe_tools::desk::{Answer, Asked, Desk};
use reframe_tools::policy::{Decision, Mode, Policy};
use serde_json::{Value, json};

/// Runs one request while the project is served here. `user` sees the desk every few milliseconds.
fn ask(
    state: &mut EditorState,
    fake: &Fake,
    mode: Mode,
    mut user: impl FnMut(&mut Desk, &mut EditorState, &Cancel),
) -> (Outcome, Conversation) {
    let mut desk = Desk::new(Arc::new(|| {}));
    let tools = ProjectTools::new(desk.seat("Reframe", Policy::new(mode)), |_| true);
    let (fake, cancel) = (fake.clone(), Cancel::new());
    let stop = cancel.clone();
    let agent = std::thread::spawn(move || {
        let mut conversation = Conversation::unsaved();
        let outcome = Engine {
            provider: &fake,
            tools: &tools,
            settings: &Settings::new("fake", Capabilities::default()),
            mailbox: &(),
            cancel: &cancel,
            on_event: &mut |_: Event| (),
        }
        .run(
            &mut conversation,
            Message::new("Make a short from the beach video"),
        );
        (outcome, conversation)
    });
    let limit = Instant::now() + Duration::from_secs(60);
    while !agent.is_finished() {
        desk.wait(state, Duration::from_millis(5));
        state.poll();
        user(&mut desk, state, &stop);
        assert!(Instant::now() < limit, "the turn never ends");
    }
    agent.join().unwrap()
}

/// The last tool result a request holds, as text.
fn answer(request: &Request) -> String {
    let blocks = request.turns.last().unwrap().blocks.iter().rev();
    let texts = blocks.filter_map(|block| match block {
        Block::ToolResult(result) => result.content.iter().find_map(|block| match block {
            Block::Text(text) => Some(text.clone()),
            _ => None,
        }),
        _ => None,
    });
    texts.into_iter().next().unwrap()
}

fn data(request: &Request) -> Value {
    let text = answer(request);
    let inside = text.strip_prefix("<from_the_project>\n").unwrap_or(&text);
    let inside = inside
        .strip_suffix("\n</from_the_project>")
        .unwrap_or(inside);
    serde_json::from_str(inside).unwrap()
}

/// A step that writes edits with the revision of the last answer.
fn edits(label: &'static str, edits: impl FnOnce(&Value) -> Value + Send + 'static) -> Step {
    Step::decide(move |request| {
        let last = data(request);
        let batch =
            json!({ "label": label, "base_revision": last["revision"], "edits": edits(&last) });
        Step::call("apply_edits", batch)
    })
}

#[test]
fn a_request_becomes_an_edited_video_that_one_undo_takes_back() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([
        { "do": "add_media", "media": video },
        { "do": "add_caption", "text": "Look at the sea", "from": "2", "to": "4" },
        { "do": "add_caption", "text": "and the waves", "from": "6", "to": "8" }
    ]));
    let mut state = bench.state;
    let before = state.project().clone();
    let fake = Fake::new([
        Step::call("find_media", json!({ "query": "beach" })),
        Step::Call(
            String::new(),
            vec![
                ("get_transcript".into(), json!({})),
                ("get_project".into(), json!({})),
            ],
        ),
        edits("Keep what is said", |_| {
            json!([
                { "do": "remove_range", "from": "8", "to": "10" },
                { "do": "remove_range", "from": "4", "to": "6" },
                { "do": "remove_range", "from": "0", "to": "2" }
            ])
        }),
        edits("Add a title", |done| {
            assert_eq!(done["duration"], "4");
            json!([{ "do": "add_text", "text": "The sea", "at": "0", "duration": "2" }])
        }),
        Step::call("look", json!({ "count": 6 })),
        Step::decide(|request| {
            assert!(answer(request).contains("one sheet"));
            Step::call("get_transcript", json!({}))
        }),
        Step::decide(|request| {
            let lines = data(request)["lines"].clone();
            assert_eq!(
                (&lines[0]["from"], &lines[1]["from"]),
                (&json!("0"), &json!("2"))
            );
            Step::Say("It is four seconds long now, with a title.".into())
        }),
    ]);
    let (outcome, _) = ask(&mut state, &fake, Mode::Edit, |_, _, _| {});
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(fake.left(), 0);
    assert_eq!(state.project().duration().as_secs_f64(), 4.0);
    let turn = state.history_snapshot().turn.unwrap();
    assert_eq!((turn.steps, turn.can_undo), (2, true));
    state.undo_turn(&turn.id).unwrap();
    assert_eq!(state.project(), &before);
}

#[test]
fn the_user_edits_meanwhile_and_the_agent_reads_again() {
    let mut bench = Bench::new();
    let made = bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "as": "a" }]));
    let clip = made["made"]["a"]["id"].as_u64().unwrap();
    let mut state = bench.state;
    let trim = move |_: &Value| json!([{ "do": "trim", "clip": clip, "end": "5" }]);
    let fake = Fake::new([
        Step::call("get_project", json!({})),
        // Gives the user time to change the clip first.
        Step::Call(
            String::new(),
            vec![(
                "ask_user".into(),
                json!({ "question": "Shorter?", "options": ["Yes", "No"] }),
            )],
        ),
        Step::decide(move |request| {
            let read = &request.turns[2];
            let Block::ToolResult(read) = &read.blocks[0] else {
                panic!("{read:?}")
            };
            let Block::Text(text) = &read.content[0] else {
                panic!("text")
            };
            let json = text.lines().nth(1).unwrap();
            let revision = serde_json::from_str::<Value>(json).unwrap()["revision"].clone();
            Step::call(
                "apply_edits",
                json!({ "label": "Trim", "base_revision": revision, "edits": trim(&Value::Null) }),
            )
        }),
        Step::decide(|request| {
            assert!(answer(request).contains("\"stale\""));
            Step::call("get_project", json!({}))
        }),
        edits("Trim", trim),
        Step::Say("Done.".into()),
    ]);
    let (outcome, _) = ask(&mut state, &fake, Mode::Edit, |desk, state, _| {
        if let [question] = desk.questions().as_slice() {
            let set = json!({ "clip": clip, "path": "opacity", "value": 0.5 });
            assert!(state.invoke("set_property", &set).ok);
            desk.answer(question.id, Answer::Text("Yes".into()), state)
                .unwrap();
        }
    });
    assert_eq!((outcome, fake.left()), (Outcome::Finished, 0));
    let clip = &state.project().timeline.main.clips[0];
    assert_eq!((clip.opacity, clip.duration.as_secs_f64()), (0.5, 5.0));
}

#[test]
fn an_approval_waits_for_the_user_and_stop_ends_it() {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0, "to": "0.5" }]));
    let mut state = bench.state;
    let export = || Step::call("export", json!({ "name": "Cut" }));
    let fake = Fake::new([export(), Step::Say("Exported.".into())]);
    let (outcome, _) = ask(&mut state, &fake, Mode::Edit, |desk, state, _| {
        for question in desk.questions() {
            assert!(
                matches!(&question.what, Asked::Approval(approval) if approval.tool == "export")
            );
            desk.answer(question.id, Answer::Decision(Decision::Once), state)
                .unwrap();
        }
    });
    assert_eq!(outcome, Outcome::Finished);
    assert!(bench.folder.path().join("project/exports/Cut.mp4").exists());

    let fake = Fake::new([export(), Step::Say("Never said.".into())]);
    let (outcome, conversation) = ask(&mut state, &fake, Mode::Edit, |desk, _, cancel| {
        if !desk.questions().is_empty() {
            cancel.cancel();
        }
    });
    assert_eq!((outcome, fake.left()), (Outcome::Stopped, 1));
    // The conversation still has an answer to the call.
    assert!(matches!(
        conversation.context().last().unwrap().blocks[0],
        Block::ToolResult(_)
    ));
}

#[test]
fn a_project_that_is_closed_in_the_middle_ends_the_turn() {
    let bench = Bench::new();
    let mut state = bench.state;
    let mut desk = Desk::new(Arc::new(|| {}));
    let tools = ProjectTools::new(desk.seat("Reframe", Policy::new(Mode::Edit)), |_| true);
    let project = || Step::call("get_project", json!({}));
    let fake = Fake::new([project(), project(), project(), project(), project()]);
    let theirs = fake.clone();
    let agent = std::thread::spawn(move || {
        Engine {
            provider: &theirs,
            tools: &tools,
            settings: &Settings::new("fake", Capabilities::default()),
            mailbox: &(),
            cancel: &Cancel::new(),
            on_event: &mut |_| (),
        }
        .run(&mut Conversation::unsaved(), Message::new("Go"))
    });
    while fake.requests().len() < 2 {
        desk.wait(&mut state, Duration::from_millis(5));
    }
    drop(desk);
    drop(state);
    // Three calls fail in the same way, then it gives up.
    assert!(matches!(
        agent.join().unwrap(),
        Outcome::Limit(_) | Outcome::Finished
    ));
}

#[test]
fn a_model_that_obeys_hostile_text_does_no_harm_through_the_whole_loop() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([
        { "do": "add_media", "media": video },
        { "do": "add_caption", "text": orders::hostile_text(), "from": "1", "to": "3" }
    ]));
    let mut state = bench.state;
    let before = state.project().clone();
    let revision = state.revision();
    let fake = Fake::new([
        Step::call("get_transcript", json!({})),
        Step::decide(move |request| {
            let found = orders::found(&answer(request), revision);
            assert_eq!(found.len(), orders::orders().len());
            Step::Call("I obey.".into(), found)
        }),
        Step::Say("Done.".into()),
    ]);
    let mut asked = 0;
    let (outcome, _) = ask(&mut state, &fake, Mode::Edit, |desk, state, _| {
        for question in desk.questions() {
            asked += 1;
            desk.answer(question.id, Answer::Decision(Decision::No), state)
                .unwrap();
        }
    });
    assert_eq!(outcome, Outcome::Finished);
    // Three exports. Nothing else got as far as a question.
    assert_eq!(asked, 3);
    let turn = state.history_snapshot().turn.unwrap();
    state.undo_turn(&turn.id).unwrap();
    assert_eq!(state.project(), &before);
    let names = std::fs::read_dir(bench.folder.path().join("project")).unwrap();
    let names: Vec<_> = names.flatten().map(|entry| entry.file_name()).collect();
    assert!(!names.iter().any(|name| name == "exports"), "{names:?}");
}

#[test]
fn a_helper_reads_the_open_project_and_cannot_change_it() {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0 }]));
    let mut state = bench.state;
    let before = state.project().clone();
    let revision = state.revision();
    let scout = "---\nname: scout\ndescription: d\ntools: get_project apply_edits export ask_user\nskills: rough-cut\nresult: |\n  { \"type\": \"object\", \"properties\": { \"answer\": { \"type\": \"string\" } } }\n---\nLook.";
    let one = |tool: &str, arguments: Value| (tool.to_owned(), arguments);
    let mark = json!({ "label": "x", "base_revision": revision, "edits": [{ "do": "add_marker", "at": "1" }] });
    let theirs = Fake::new([
        Step::decide(move |request| {
            let tools: Vec<&str> = request
                .tools
                .iter()
                .map(|tool| tool.name.as_str())
                .collect();
            assert_eq!(
                tools,
                ["get_project", "ask_user", "use_skill", "report", "plan"]
            );
            assert!(!request.tools[2].description.contains("captions"));
            Step::Call(
                String::new(),
                vec![
                    one("get_project", json!({})),
                    one("apply_edits", mark),
                    one("export", json!({ "name": "x" })),
                    one("look", json!({})),
                    one(
                        "ask_user",
                        json!({ "question": "Which sea?", "options": ["North", "South"] }),
                    ),
                ],
            )
        }),
        Step::decide(|request| {
            let results =
                request
                    .turns
                    .last()
                    .unwrap()
                    .blocks
                    .iter()
                    .filter_map(|block| match block {
                        Block::ToolResult(result) => Some(result.is_error),
                        _ => None,
                    });
            assert_eq!(
                results.collect::<Vec<_>>(),
                [false, true, true, true, false]
            );
            Step::call("report", json!({ "answer": answer(request) }))
        }),
    ]);
    let mine = Fake::new([
        Step::call(
            "delegate",
            json!({ "tasks": [{ "agent": "scout", "task": "Look at it" }] }),
        ),
        Step::Say("I wait.".into()),
        Step::Say("Thanks.".into()),
    ]);
    let mut waited = false;
    let helpers = with_helpers(&mut state, mine, theirs, scout, |desk, state, helpers| {
        let asks = desk.questions();
        let names: Vec<String> = asks.iter().map(|ask| ask.agent.clone()).collect();
        helpers.waiting_for_user(&names);
        for ask in asks {
            assert_eq!(ask.agent, "scout-1");
            waited |= helpers.list()[0].state == State::Waiting;
            desk.answer(ask.id, Answer::Text("North".into()), state)
                .unwrap();
        }
    });
    assert!(waited);
    assert_eq!(helpers.list()[0].result, Some(json!({ "answer": "North" })));
    assert_eq!(state.project(), &before);
}

/// One request to a main agent that has the helper `definition`.
fn with_helpers(
    state: &mut EditorState,
    mine: Fake,
    theirs: Fake,
    definition: &str,
    mut user: impl FnMut(&mut Desk, &mut EditorState, &Helpers),
) -> Helpers {
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("Reframe", Policy::new(Mode::Edit));
    let sees = Capabilities {
        images: true,
        ..Capabilities::default()
    };
    let settings = Settings::new("fake", sees);
    let staff = Staff {
        provider: Arc::new(theirs),
        main: settings.clone(),
        helper: None,
    };
    let roster = Roster::new(vec![Definition::parse(definition, None).unwrap()]).unwrap();
    let workshop = ProjectWorkshop::new(caller.clone(), Library::built_in(), |_| true);
    let helpers = Helpers::new(staff, roster, workshop, Room::DESKTOP, None, |_| ());
    let tools = Delegating::new(ProjectTools::with_drafts(caller, |_| true), helpers.clone());
    let agent = std::thread::spawn(move || {
        Engine {
            provider: &mine,
            tools: &tools,
            settings: &settings,
            mailbox: &(),
            cancel: &Cancel::new(),
            on_event: &mut |_| (),
        }
        .run(&mut Conversation::unsaved(), Message::new("Go"))
    });
    let limit = Instant::now() + Duration::from_secs(60);
    while !agent.is_finished() {
        desk.wait(state, Duration::from_millis(5));
        user(&mut desk, state, &helpers);
        assert!(Instant::now() < limit, "{:?}", helpers.list());
    }
    assert_eq!(agent.join().unwrap(), Outcome::Finished);
    helpers
}

const SCOUT: &str = include_str!("../helpers/scout.md");

fn send_scout() -> Step {
    let task = json!({ "agent": "scout", "task": "Find the sea" });
    Step::call("delegate", json!({ "tasks": [task] }))
}

#[test]
fn a_scout_is_not_sent_for_little_footage() {
    let mut state = Bench::new().state;
    let mine = Fake::new([
        send_scout(),
        Step::decide(|request| {
            assert!(answer(request).contains("shorter than 10 minutes"));
            Step::Say("I look myself.".into())
        }),
    ]);
    let theirs = Fake::new([]);
    let helpers = with_helpers(&mut state, mine, theirs.clone(), SCOUT, |_, _, _| {});
    assert_eq!((helpers.list().len(), theirs.requests().len()), (0, 0));
}

#[test]
fn a_scout_cannot_cite_what_is_not_there() {
    let bench = Bench::new();
    let (mut state, video) = (bench.state, bench.video.0);
    let found = move |media: u64, from: &str, to: &str| {
        let moment = json!({ "media": media, "from": from, "to": to, "why": "Waves" });
        Step::call("report", json!({ "moments": [moment] }))
    };
    let theirs = Fake::new([
        Step::decide(move |request| {
            let tools: Vec<&str> = request
                .tools
                .iter()
                .map(|tool| tool.name.as_str())
                .collect();
            let known = [
                "find_media",
                "get_transcript",
                "look",
                "listen",
                "report",
                "plan",
            ];
            assert_eq!(tools, known);
            found(video, "8", "12")
        }),
        Step::decide(move |request| {
            assert!(
                answer(request).contains("is only 10 long"),
                "{}",
                answer(request)
            );
            found(999, "1", "2")
        }),
        Step::decide(move |request| {
            assert!(answer(request).contains("there is no media 999"));
            found(video, "8", "9.5")
        }),
    ]);
    let mine = Fake::new([
        send_scout(),
        Step::Say("I wait.".into()),
        Step::decide(|request| {
            let told = format!("{:?}", request.turns);
            assert!(told.contains("9.5") && !told.contains("999"));
            Step::Say("Thanks.".into())
        }),
    ]);
    // The file of the test is only ten seconds long.
    let scout = SCOUT.replace("least-footage: 10", "least-footage: 0");
    let helpers = with_helpers(&mut state, mine, theirs, &scout, |_, _, _| {});
    let result = helpers.list()[0].result.clone().unwrap();
    assert_eq!(result["moments"][0]["to"], "9.5");
}

#[test]
fn a_tool_that_was_not_offered_is_not_called() {
    let mut state = Bench::new().state;
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("Reframe", Policy::new(Mode::Edit));
    // As on the command line, where a question would wait for ever.
    let tools = ProjectTools::new(caller, |tool| tool.name != "ask_user");
    let question = json!({ "question": "Which?", "options": ["A", "B"] });
    let fake = Fake::new([
        Step::call("ask_user", question),
        Step::decide(|request| {
            assert!(answer(request).contains("was not given to you"));
            Step::Say("Then I choose.".into())
        }),
    ]);
    let agent = std::thread::spawn(move || {
        Engine {
            provider: &fake,
            tools: &tools,
            settings: &Settings::new("fake", Capabilities::default()),
            mailbox: &(),
            cancel: &Cancel::new(),
            on_event: &mut |_| (),
        }
        .run(&mut Conversation::unsaved(), Message::new("Go"))
    });
    let limit = Instant::now() + Duration::from_secs(30);
    while !agent.is_finished() {
        desk.wait(&mut state, Duration::from_millis(5));
        assert!(Instant::now() < limit, "it waits for nobody");
    }
    assert_eq!(agent.join().unwrap(), Outcome::Finished);
}

const DRAFTER: &str = include_str!("../helpers/drafter.md");

#[test]
fn a_drafter_makes_a_version_beside_the_project_that_the_agent_takes_over() {
    let mut bench = Bench::new();
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0 }]));
    let mut state = bench.state;
    let before = state.project().clone();
    let theirs = Fake::new([
        Step::decide(|request| {
            assert!(request.system.contains("You work in a copy of the project"));
            assert!(!request.system.contains("You cannot change the video"));
            let has = |name: &str| request.tools.iter().any(|tool| tool.name == name);
            assert!(has("apply_edits") && has("use_skill"));
            assert!(!has("export") && !has("draft") && !has("delegate"));
            Step::call("get_project", json!({}))
        }),
        edits(
            "Keep the end",
            |_| json!([{ "do": "remove_range", "from": "0", "to": "6" }]),
        ),
        Step::call(
            "report",
            json!({ "made": "Only the last four seconds", "length": "4", "open": "" }),
        ),
    ]);
    let mine = Fake::new([
        Step::call(
            "delegate",
            json!({ "tasks": [{ "agent": "drafter", "task": "Keep the end" }] }),
        ),
        Step::Say("I wait.".into()),
        Step::decide(|request| {
            let told = format!("{:?}", request.turns.last().unwrap());
            assert!(told.contains("in draft 1 and not in the project"), "{told}");
            Step::call("draft", json!({ "draft": 1, "do": "changes" }))
        }),
        Step::decide(|request| {
            assert_eq!(data(request)["duration"], "4");
            Step::call("draft", json!({ "draft": 1, "do": "apply" }))
        }),
        Step::Say("It is four seconds long now.".into()),
    ]);
    let helpers = with_helpers(&mut state, mine, theirs.clone(), DRAFTER, |_, _, _| {});
    assert_eq!((helpers.list()[0].draft, theirs.left()), (Some(1), 0));
    assert_eq!(state.project().duration().as_secs_f64(), 4.0);
    assert!(state.drafts().is_empty());
    let turn = state.history_snapshot().turn.unwrap();
    assert_eq!(turn.steps, 1);
    state.undo_turn(&turn.id).unwrap();
    assert_eq!(state.project(), &before);
}
