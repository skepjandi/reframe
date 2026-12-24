#![allow(clippy::unwrap_used, clippy::panic)]
//! Whole sessions with an agent that follows a script (`mock/agent.rs`).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use reframe_acp::{
    Command, Ending, Endpoint, News, OutsideAgent, PermissionKind, Places, Setting, Start,
};
use reframe_agent::conversation::Outcome;
use reframe_agent::engine::{Event, Message};
use reframe_agent::plan::StepState;

struct Chat {
    agent: OutsideAgent,
    news: Receiver<News>,
    folder: tempfile::TempDir,
}

fn start(scene: &str) -> Chat {
    let folder = tempfile::tempdir().unwrap();
    let (sender, news) = channel();
    let start = Start {
        command: Command {
            program: PathBuf::from(env!("CARGO_BIN_EXE_mock-agent")),
            args: vec![scene.to_owned()],
        },
        places: Places::of_this_computer(),
        folder: folder.path().join("work"),
        endpoint: Endpoint {
            url: "http://127.0.0.1:1/mcp".to_owned(),
            secret: "s3cret".to_owned(),
        },
        tools: vec!["apply_edits".to_owned(), "export".to_owned()],
    };
    let agent = OutsideAgent::start(start, move |news| {
        let _ = sender.send(news);
    });
    Chat {
        agent: agent.unwrap(),
        news,
        folder,
    }
}

impl Chat {
    fn next(&self) -> News {
        self.news.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    /// Everything up to and with the first that is wanted.
    fn until(&self, wanted: impl Fn(&News) -> bool) -> Vec<News> {
        let mut seen = Vec::new();
        loop {
            let news = self.next();
            let found = wanted(&news);
            seen.push(news);
            if found {
                return seen;
            }
            assert!(!matches!(seen.last(), Some(News::Ended(_))), "{seen:?}");
        }
    }

    fn turn(&self, name: &str, words: &str) -> (Vec<News>, Outcome) {
        self.agent.say(name, Message::new(words));
        self.end_of_turn(name)
    }

    fn end_of_turn(&self, name: &str) -> (Vec<News>, Outcome) {
        let seen = self.until(|news| matches!(news, News::Chat(Event::TurnEnded { .. })));
        let Some(News::Chat(Event::TurnEnded { turn, outcome })) = seen.last().cloned() else {
            panic!("no end");
        };
        assert_eq!(turn, name);
        (seen, outcome)
    }

    fn ending(&self) -> Ending {
        loop {
            if let News::Ended(ending) = self.next() {
                return ending;
            }
        }
    }
}

fn words(seen: &[News]) -> String {
    let text = seen.iter().filter_map(|news| match news {
        News::Chat(Event::Text(text)) => Some(text.as_str()),
        _ => None,
    });
    text.collect()
}

#[test]
fn a_whole_turn_arrives_as_the_events_of_our_own_agent() {
    let chat = start("");
    chat.agent.say("t1", Message::new("tour"));
    let seen = chat.until(|news| matches!(news, News::Permission(_)));
    let Some(News::Permission(asked)) = seen.last() else {
        panic!("not asked");
    };
    assert_eq!(
        asked.title, "ls -la",
        "only the agent's own command is asked"
    );
    let kinds: Vec<PermissionKind> = asked.options.iter().map(|option| option.kind).collect();
    assert_eq!(
        kinds,
        [
            PermissionKind::AllowAlways,
            PermissionKind::AllowOnce,
            PermissionKind::RejectOnce
        ]
    );
    let events: Vec<&Event> = seen
        .iter()
        .filter_map(|news| match news {
            News::Chat(event) => Some(event),
            _ => None,
        })
        .collect();
    let [
        Event::TurnStarted { turn },
        Event::Thought(thought),
        Event::Plan(plan),
        Event::ToolStarted { name, .. },
        Event::ToolCalled(call),
        Event::ToolDone { output, .. },
    ] = events[..]
    else {
        panic!("{events:?}");
    };
    assert_eq!((turn.as_str(), thought.as_str()), ("t1", "Hm."));
    assert_eq!(
        (plan[0].state, plan[1].state),
        (StepState::Done, StepState::Doing)
    );
    assert_eq!(
        (name.as_str(), call.name.as_str()),
        ("apply_edits", "apply_edits")
    );
    assert_eq!(
        (&call.arguments["label"], output.text.as_str()),
        (&"Trim".into(), "ok")
    );

    chat.agent.answer(asked.id, Some("no"));
    let (seen, outcome) = chat.end_of_turn("t1");
    assert_eq!((words(&seen).as_str(), outcome), ("no", Outcome::Finished));
    let cost = Some((0.25, "USD".to_owned()));
    assert!(seen.contains(&News::Used {
        context: 1200,
        cost
    }));
    // The next turn is a turn of its own.
    let (seen, outcome) = chat.turn("t2", "Hello");
    assert_eq!(
        (words(&seen).as_str(), outcome),
        ("Hello", Outcome::Finished)
    );
}

#[test]
fn the_agent_gets_our_server_an_empty_folder_and_the_rules_once() {
    let chat = start("");
    let mut message = Message::new("echo");
    message.context = Some("Selected: clip 3".to_owned());
    chat.agent.say("t1", message.clone());
    let (seen, _) = chat.end_of_turn("t1");
    let told: serde_json::Value = serde_json::from_str(&words(&seen)).unwrap();
    let work = chat.folder.path().join("work");
    assert_eq!(told["session"]["cwd"], work.to_str().unwrap());
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0);
    let server = &told["session"]["mcpServers"][0];
    assert_eq!(told["session"]["mcpServers"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&server["type"], &server["name"]),
        (&"http".into(), &"reframe".into())
    );
    assert_eq!(server["headers"][0]["value"], "Bearer s3cret");
    // The user's words are the first block as they are, so that a command works.
    assert_eq!(told["prompt"][0]["text"], "echo");
    let context = told["prompt"][1]["text"].as_str().unwrap();
    assert!(context.contains("use_skill") && context.contains("Selected: clip 3"));

    chat.agent.say("t2", message);
    let (seen, _) = chat.end_of_turn("t2");
    let told: serde_json::Value = serde_json::from_str(&words(&seen)).unwrap();
    let context = told["prompt"][1]["text"].as_str().unwrap();
    assert!(!context.contains("use_skill") && context.contains("Selected: clip 3"));
}

#[test]
fn stop_ends_the_turn_and_what_it_asked() {
    let chat = start("");
    chat.agent.say("t1", Message::new("long"));
    chat.until(|news| matches!(news, News::Chat(Event::Text(_))));
    chat.agent.stop();
    assert_eq!(chat.end_of_turn("t1").1, Outcome::Stopped);
    chat.agent.say("t2", Message::new("held"));
    chat.until(|news| matches!(news, News::Permission(_)));
    chat.agent.stop();
    let (seen, outcome) = chat.end_of_turn("t2");
    assert_eq!(
        (words(&seen).as_str(), outcome),
        (r#"{"outcome":"cancelled"}"#, Outcome::Stopped)
    );
    // It goes on after that.
    assert_eq!(chat.turn("t3", "Hello").1, Outcome::Finished);
}

#[test]
fn an_agent_that_does_not_stop_is_ended() {
    let chat = start("");
    chat.agent.say("t1", Message::new("deaf"));
    chat.until(|news| matches!(news, News::Chat(Event::Text(_))));
    let since = Instant::now();
    chat.agent.stop();
    assert_eq!(chat.end_of_turn("t1").1, Outcome::Stopped);
    assert_eq!(chat.ending(), Ending::Unresponsive);
    assert!(since.elapsed() < Duration::from_secs(18));
}

#[test]
fn a_crash_ends_the_turn_with_the_agents_last_words() {
    let chat = start("");
    chat.agent.say("t1", Message::new("crash"));
    let (_, outcome) = chat.end_of_turn("t1");
    let Outcome::Failed { code, message } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(code, "agent");
    assert!(message.contains("out of memory"), "{message}");
    assert!(matches!(chat.ending(), Ending::Failed(_)));

    let chat = start("dies");
    let Ending::Failed(why) = chat.ending() else {
        panic!("it lives");
    };
    assert!(why.contains("no such model file"), "{why}");
}

#[test]
fn a_refused_message_is_said_and_the_session_goes_on() {
    let chat = start("");
    let (_, outcome) = chat.turn("t1", "refuse");
    assert!(matches!(outcome, Outcome::Failed { message, .. } if message.contains("busy")));
    assert_eq!(chat.turn("t2", "Hello").1, Outcome::Finished);
}

#[test]
fn an_agent_that_needs_a_sign_in_says_how() {
    let ways = vec!["Log in with Mock".to_owned()];
    assert_eq!(
        start("sign-in").ending(),
        Ending::SignIn { ways: ways.clone() }
    );
    // The sign-in can also end later.
    let chat = start("");
    let (_, outcome) = chat.turn("t1", "logged out");
    assert!(matches!(outcome, Outcome::Failed { code, .. } if code == "sign_in"));
    assert_eq!(chat.ending(), Ending::SignIn { ways });
}

#[test]
fn an_agent_that_cannot_reach_the_project_is_not_used() {
    assert!(matches!(start("no-http").ending(), Ending::Unfit(_)));
    let ending = start("old").ending();
    assert!(
        matches!(&ending, Ending::Failed(why) if why.contains("version")),
        "{ending:?}"
    );
}

#[test]
fn its_own_settings_can_be_changed() {
    let chat = start("");
    let current = |seen: &[News], id: &str| {
        let Some(News::Settings(all)) = seen.last() else {
            panic!("{seen:?}");
        };
        let found = |setting: &&Setting| setting.name == id;
        let setting = all.iter().find(found).unwrap();
        (setting.id.clone(), setting.current.clone())
    };
    let settings = |chat: &Chat| chat.until(|news| matches!(news, News::Settings(_)));
    // The agent may tell of its commands before or after we know the session.
    let mut first = Vec::new();
    let mut commands = None;
    while first.is_empty() || commands.is_none() {
        match chat.next() {
            News::Commands(all) => commands = Some(all),
            news @ News::Settings(_) => first.push(news),
            _ => {}
        }
    }
    let (model, small) = current(&first, "Model");
    let (mode, asks) = current(&first, "Mode");
    assert_eq!((small.as_str(), asks.as_str()), ("small", "ask"));
    assert_eq!(commands.unwrap()[0].name, "compact");
    chat.agent.set(&model, "large");
    assert_eq!(current(&settings(&chat), "Model").1, "large");
    chat.agent.set(&mode, "go");
    assert_eq!(current(&settings(&chat), "Mode").1, "go");
    chat.agent.set(&model, "huge");
    let seen = settings(&chat);
    assert!(seen.iter().any(|news| matches!(news, News::Notice(_))));
    assert_eq!(current(&seen, "Model").1, "large");
}

#[test]
fn closing_ends_the_program_even_in_the_middle() {
    let chat = start("");
    chat.agent.say("t1", Message::new("long"));
    chat.until(|news| matches!(news, News::Chat(Event::Text(_))));
    let since = Instant::now();
    chat.agent.close();
    assert!(since.elapsed() < Duration::from_secs(15));
    let mut last = None;
    while let Ok(news) = chat.news.recv_timeout(Duration::from_millis(10)) {
        last = Some(news);
    }
    assert_eq!(last, Some(News::Ended(Ending::Closed)));
}
