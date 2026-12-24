//! `reframe skill`: the editing know-how that is part of reframe, for the agents of other programs.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use clap::{Subcommand, ValueEnum};
use reframe_skills::install::{Change, install, plan};
use reframe_skills::{Library, Mine};

#[derive(Subcommand)]
pub enum SkillCommand {
    /// The skills that are part of reframe.
    List,
    /// The whole text of one.
    Show { name: String },
    /// Copy them to where another agent looks for skills. Every path is shown first.
    Install {
        /// Which agent they are for.
        #[arg(long = "for", value_enum, required_unless_present = "to")]
        agent: Option<Agent>,
        /// A folder of your choice instead.
        #[arg(long, conflicts_with = "agent")]
        to: Option<PathBuf>,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
    },
    /// Tell whether a folder or a SKILL.md follows the format, and what reframe makes of it.
    Check { path: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Agent {
    /// Claude Code: `.claude/skills` in your home folder.
    Claude,
    /// Codex, Gemini CLI, opencode, Cursor and others: `.agents/skills` in your home folder.
    Agents,
}

impl Agent {
    fn folder(self) -> Result<PathBuf, String> {
        let home = std::env::home_dir().ok_or("your home folder is not known; use --to")?;
        Ok(home.join(match self {
            Agent::Claude => ".claude/skills",
            Agent::Agents => ".agents/skills",
        }))
    }
}

pub fn run(command: SkillCommand) -> Result<(), String> {
    let library = Library::built_in();
    match command {
        SkillCommand::List => {
            for skill in library.all() {
                println!("{}  {}", skill.name, skill.description);
            }
            Ok(())
        }
        SkillCommand::Show { name } => {
            let skill = library.find(&name).map_err(|error| error.to_string())?;
            let pack = library.open(skill).map_err(|error| error.to_string())?;
            print!("{}", pack.text);
            Ok(())
        }
        SkillCommand::Install { agent, to, yes } => {
            let folder = match (to, agent) {
                (Some(folder), _) => folder,
                (None, Some(agent)) => agent.folder()?,
                (None, None) => return Err("say where: --for or --to".to_owned()),
            };
            put(&folder, yes)
        }
        SkillCommand::Check { path } => check(&path),
    }
}

fn put(folder: &Path, yes: bool) -> Result<(), String> {
    let plan = plan(folder);
    let mut changes = 0;
    for copy in &plan {
        let what = match copy.change {
            Change::New => "new",
            Change::Replace => "replace",
            Change::Same => "up to date",
            Change::Taken => "left alone, it is not from reframe",
        };
        changes += usize::from(matches!(copy.change, Change::New | Change::Replace));
        println!("{}  ({what})", copy.path.display());
    }
    if changes == 0 {
        println!("Nothing to do.");
        return Ok(());
    }
    if !yes && !agreed(changes)? {
        return Err("nothing was written".to_owned());
    }
    let written = install(&plan).map_err(|error| error.to_string())?;
    println!("{written} files written.");
    Ok(())
}

fn agreed(count: usize) -> Result<bool, String> {
    let mut input = std::io::stdin().lock();
    if !input.is_terminal() {
        return Err("nobody is there to ask; nothing was written. Use --yes to agree".to_owned());
    }
    print!("Write these {count} files? [y/N] ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut answer = String::new();
    input
        .read_line(&mut answer)
        .map_err(|error| error.to_string())?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn check(path: &Path) -> Result<(), String> {
    let pack = Mine::look(path).map_err(|refusal| refusal.to_string())?;
    let document = &pack.document;
    println!("{}: {}", document.name, document.description);
    for file in &pack.files {
        println!("  with {}", file.path);
    }
    if pack.scripts {
        println!("  its scripts are not run");
    }
    for note in &document.notes {
        println!("  note: {note}");
    }
    Ok(())
}
