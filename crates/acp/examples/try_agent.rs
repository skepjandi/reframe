//! Shows what an agent reports, to try one that reframe does not know yet:
//! `cargo run -p reframe-acp --example try_agent -- opencode acp`. With `--say "..."` first, it also
//! sends a message, which may cost something at the agent's provider. There is no project behind it.
#![allow(clippy::print_stdout)]

use std::sync::mpsc::channel;
use std::time::Duration;

use reframe_acp::{Command, Endpoint, News, OutsideAgent, Places, Start, find};
use reframe_agent::engine::{Event, Message};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let says = args.first().is_some_and(|first| first == "--say") && args.len() > 1;
    let words = says.then(|| args.drain(..2).nth(1)).flatten();
    let places = Places::of_this_computer();
    if args.is_empty() {
        for found in find(&places) {
            println!("{}: {:?}", found.name, found.state);
        }
        return Ok(());
    }
    let command = Command {
        program: args.remove(0).into(),
        args,
    };
    let command = places.resolve(&command).ok_or("there is no such program")?;
    println!("starting {command}");
    let folder = std::env::temp_dir().join("reframe-try-agent");
    let endpoint = Endpoint {
        url: "http://127.0.0.1:9/mcp".to_owned(),
        secret: "nothing".to_owned(),
    };
    let start = Start {
        command,
        places,
        folder,
        endpoint,
        tools: Vec::new(),
    };
    let (sender, news) = channel();
    let agent = OutsideAgent::start(start, move |news| {
        let _ = sender.send(news);
    })?;
    if let Some(words) = &words {
        agent.say("try", Message::new(words));
    }
    // The first start can download the program.
    let mut patience = Duration::from_secs(240);
    while let Ok(news) = news.recv_timeout(patience) {
        println!("{news:?}");
        match news {
            News::Ready { .. } if words.is_none() => patience = Duration::from_secs(5),
            News::Ended(_) | News::Chat(Event::TurnEnded { .. }) => break,
            _ => {}
        }
    }
    agent.close();
    Ok(())
}
