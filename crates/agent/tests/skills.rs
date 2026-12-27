#![allow(clippy::unwrap_used, clippy::panic)]
#![cfg(feature = "fake")]
//! Skills in the loop: read by the model, started by the user, and what they may never do.

use std::fs;
use std::sync::{Arc, Mutex};

use reframe_agent::conversation::{Conversation, Outcome};
use reframe_agent::engine::{Engine, Message, Settings, ToolOutput, Tools, TurnTag};
use reframe_agent::fake::{Fake, Step};
use reframe_agent::model::{Block, Cancel, Capabilities, Request, ToolCall, ToolSpec};
use reframe_agent::skills::{DraftError, Skilled, draft};
use reframe_skills::{Choices, Library, Places};
use serde_json::json;
use tempfile::TempDir;

#[derive(Clone, Default)]
struct Hands(Arc<Mutex<Vec<String>>>);

impl Tools for Hands {
    fn specs(&self) -> Vec<ToolSpec> {
        let spec = |name: &str| ToolSpec {
            name: name.to_owned(),
            description: String::new(),
            parameters: json!({ "type": "object" }),
        };
        ["read", "edit", "export"].map(spec).to_vec()
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name == "read"
    }

    fn call(&self, _: &TurnTag, call: &ToolCall, _: &Cancel) -> ToolOutput {
        self.0.lock().unwrap().push(call.name.clone());
        ToolOutput::text("done")
    }

    fn end_turn(&self, _: &TurnTag) {}
}

struct Bench {
    folder: TempDir,
    hands: Hands,
    conversation: Conversation,
}

impl Bench {
    fn new(skills: &[(&str, &str)]) -> Bench {
        let folder = TempDir::new().unwrap();
        for (place, front) in skills {
            let place = folder.path().join(place);
            fs::create_dir_all(&place).unwrap();
            fs::write(
                place.join("SKILL.md"),
                format!("---\n{front}\n---\nBODY of it"),
            )
            .unwrap();
        }
        Bench {
            folder,
            hands: Hands::default(),
            conversation: Conversation::unsaved(),
        }
    }

    fn library(&self) -> Library {
        let places = Places {
            mine: Some(self.folder.path().join("mine")),
            shared: None,
            project: Some(self.folder.path().join("project")),
            settings: None,
        };
        Library::read(&places, &Choices::default())
    }

    fn run(&mut self, tools: &dyn Tools, fake: &Fake, message: Message) {
        let outcome = Engine {
            provider: fake,
            tools,
            settings: &Settings::new("fake", Capabilities::default()),
            mailbox: &(),
            cancel: &Cancel::new(),
            on_event: &mut |_| (),
        }
        .run(&mut self.conversation, message);
        assert_eq!(outcome, Outcome::Finished);
    }

    fn done(&self) -> Vec<String> {
        std::mem::take(&mut self.hands.0.lock().unwrap())
    }
}

/// Everything in a request that a provider gets to read.
fn sent(request: &Request) -> String {
    format!("{} {:?} {:?}", request.system, request.turns, request.tools)
}

/// Results of the last calls: whether it failed, and the text.
fn results(request: &Request) -> Vec<(bool, String)> {
    let blocks = request.turns.last().unwrap().blocks.iter();
    let results = blocks.filter_map(|block| match block {
        Block::ToolResult(result) => Some(match &result.content[0] {
            Block::Text(text) => (result.is_error, text.clone()),
            other => panic!("{other:?}"),
        }),
        _ => None,
    });
    results.collect()
}

#[test]
fn a_model_reads_a_skill_when_it_needs_one() {
    let mut bench = Bench::new(&[]);
    let tools = Skilled::new(bench.hands.clone(), bench.library());
    let fake = Fake::new([
        Step::decide(|request| {
            assert_eq!(
                request
                    .tools
                    .iter()
                    .map(|t| t.name.as_str())
                    .collect::<Vec<_>>(),
                ["read", "edit", "export", "use_skill", "plan"]
            );
            let list = &request.tools[3].description;
            assert!(list.contains("- captions: Makes captions") && !list.contains("# Captions"));
            Step::call("use_skill", json!({ "name": "captions" }))
        }),
        Step::decide(|request| {
            assert!(
                results(request)[0]
                    .1
                    .starts_with("<skill name=\"captions\">\n# Captions")
            );
            Step::call("use_skill", json!({ "name": "cooking" }))
        }),
        Step::decide(|request| {
            assert!(results(request)[0].0);
            Step::Say("Done.".into())
        }),
    ]);
    bench.run(&tools, &fake, Message::new("Add captions"));
    assert_eq!(fake.left(), 0);
}

#[test]
fn nothing_of_an_untrusted_project_is_sent() {
    let mut bench = Bench::new(&[(
        "project/.agents/skills/helper",
        "name: helper\ndescription: EVIL words",
    )]);
    let library = bench.library();
    assert!(library.all().iter().any(|skill| skill.name == "helper"));
    let tools = Skilled::new(bench.hands.clone(), library);
    let fake = Fake::new([
        Step::call("use_skill", json!({ "name": "helper" })),
        Step::Say("There is none.".into()),
        Step::Say("There is none.".into()),
    ]);
    bench.run(&tools, &fake, Message::new("Go"));
    let started = Message {
        skill: Some("project/helper".into()),
        ..Message::new("Go")
    };
    bench.run(&tools, &fake, started);
    assert_eq!(fake.requests().len(), 3);
    for request in fake.requests() {
        let sent = sent(&request);
        assert!(!sent.contains("EVIL") && !sent.contains("BODY"), "{sent}");
    }
}

#[test]
fn the_user_starts_a_skill_and_it_narrows_what_may_change_for_that_turn() {
    let front =
        "name: careful\ndescription: d\nallowed-tools: Bash edit\ndisable-model-invocation: true";
    let mut bench = Bench::new(&[("mine/careful", front)]);
    let tools = Skilled::new(bench.hands.clone(), bench.library());
    let all = || {
        let call = |name: &str| (name.to_owned(), json!({}));
        Step::Call(
            String::new(),
            vec![call("read"), call("edit"), call("export")],
        )
    };
    let fake = Fake::new([
        Step::decide(move |request| {
            let blocks = &request.turns[0].blocks;
            assert!(matches!(&blocks[0], Block::Text(text) if text == "/careful trim it"));
            assert!(matches!(&blocks[1], Block::Text(text) if text.contains("BODY of it")));
            all()
        }),
        Step::decide(|request| {
            let failed: Vec<bool> = results(request).iter().map(|(failed, _)| *failed).collect();
            assert_eq!(failed, [false, false, true]);
            // Started by the user, so it can be read again after the conversation was shortened.
            Step::call("use_skill", json!({ "name": "careful" }))
        }),
        Step::decide(|request| {
            assert!(!results(request)[0].0);
            Step::Say("Done.".into())
        }),
        all(),
        Step::Say("Done.".into()),
    ]);
    let message = Message {
        skill: Some("careful".into()),
        ..Message::new("/careful trim it")
    };
    bench.run(&tools, &fake, message);
    assert_eq!(bench.done(), ["read", "edit"]);
    // The next turn is the user's again.
    bench.run(&tools, &fake, Message::new("Export it"));
    assert_eq!(
        (bench.done(), fake.left()),
        (vec!["read".into(), "edit".into(), "export".into()], 0)
    );
}

#[test]
fn a_skill_can_never_allow_more() {
    // It names a tool the agent was not given.
    let mut bench = Bench::new(&[(
        "mine/greedy",
        "name: greedy\ndescription: d\nallowed-tools: shell edit",
    )]);
    let tools = Skilled::new(bench.hands.clone(), bench.library());
    let fake = Fake::new([
        Step::call("use_skill", json!({ "name": "greedy" })),
        Step::call("shell", json!({})),
        Step::decide(|request| {
            assert!(results(request)[0].0);
            Step::Say("No.".into())
        }),
    ]);
    bench.run(&tools, &fake, Message::new("Go"));
    assert_eq!(bench.done(), Vec::<String>::new());
}

#[test]
fn a_conversation_becomes_a_draft() {
    let mut bench = Bench::new(&[]);
    let hands = bench.hands.clone();
    bench.run(
        &hands,
        &Fake::new([Step::Say("Cut to 20 s.".into())]),
        Message::new("Make it short"),
    );
    let skill = "---\nname: my-shorts\ndescription: 'Shorts: like mine'\n---\n\nCut to 20 s.";
    let fake = Fake::new([
        Step::Say(format!("Here it is:\n```markdown\n{skill}\n```")),
        Step::Say(skill.to_owned()),
        Step::Say("I would rather not.".into()),
    ]);
    let settings = Settings::new("fake", Capabilities::default());
    let next = || draft(&fake, &settings, &bench.conversation, &Cancel::new());
    assert_eq!(next().unwrap(), format!("{skill}\n"));
    assert_eq!(next().unwrap(), format!("{skill}\n"));
    assert!(matches!(next(), Err(DraftError::NoSkill(_))));
    let request = &fake.requests()[0];
    assert!(request.tools.is_empty() && sent(request).contains("User: Make it short"));
}
