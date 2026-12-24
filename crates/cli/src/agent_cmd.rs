//! `reframe agent`: the built-in agent without the app, with the user's own key.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Args, Subcommand};
use reframe_agent::conversation::{Conversation, Outcome};
use reframe_agent::engine::{Engine, Event, Message, Settings, SharedProvider};
use reframe_agent::model::{ApiKey, Cancel, Capabilities, ModelInfo};
use reframe_agent::project::ProjectTools;
use reframe_agent::service::Service;
use reframe_agent::skills::Skilled;
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use reframe_skills::Library;
use reframe_tools::desk::Desk;
use reframe_tools::policy::{Mode, Policy};

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Edit a project by a request in words. The project is saved, and the conversation is kept in
    /// its `conversations` folder.
    Run {
        request: String,
        /// The project folder.
        #[arg(long)]
        project: PathBuf,
        #[command(flatten)]
        model: ModelArgs,
        /// Describe the edit, do not make it.
        #[arg(long)]
        plan: bool,
        /// Start with this skill; `reframe skill list` names them.
        #[arg(long, conflicts_with = "no_skills")]
        skill: Option<String>,
        /// Work without skills, to compare.
        #[arg(long)]
        no_skills: bool,
    },
    /// The models a key can use.
    Models {
        #[command(flatten)]
        service: ServiceArgs,
    },
}

#[derive(Args)]
pub struct ServiceArgs {
    /// anthropic, open_ai, gemini, open_router, ollama, lm_studio or custom. The key is read from
    /// the variable that service usually uses, such as ANTHROPIC_API_KEY.
    #[arg(long, value_parser = service)]
    service: Service,
    /// Address of a server of your own, such as http://localhost:11434/v1.
    #[arg(long)]
    address: Option<String>,
}

#[derive(Args)]
pub struct ModelArgs {
    #[command(flatten)]
    service: ServiceArgs,
    /// As the service names it; `reframe agent models` lists them.
    #[arg(long)]
    model: String,
    /// How often the model may use tools.
    #[arg(long, default_value_t = 60)]
    rounds: u32,
}

fn service(text: &str) -> Result<Service, String> {
    let known = Service::ALL.map(Service::id).join(", ");
    Service::from_id(text).ok_or_else(|| format!("choose one of {known}"))
}

impl ServiceArgs {
    fn connect(&self) -> Result<SharedProvider, String> {
        let variable = self.service.key_variable();
        let key = std::env::var(variable).ok().filter(|key| !key.is_empty());
        if key.is_none() && self.service.needs_key() {
            return Err(format!(
                "set {variable} to your key for {}",
                self.service.name()
            ));
        }
        let key = key
            .map(ApiKey::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        let connected = self.service.connect(self.address.as_deref(), key);
        connected.map_err(|error| error.to_string())
    }
}

pub fn run(command: AgentCommand) -> Result<(), String> {
    match command {
        AgentCommand::Models { service } => {
            let models = service.connect()?.models(&Cancel::new());
            for model in models.map_err(|error| error.to_string())? {
                println!("{}  {}", model.id, model.name);
            }
            Ok(())
        }
        AgentCommand::Run {
            request,
            project,
            model,
            plan,
            skill,
            no_skills,
        } => {
            let provider = model.service.connect()?;
            let settings = settings(&*provider, &model)?;
            let mode = if plan { Mode::Plan } else { Mode::Edit };
            let library = if no_skills {
                Library::default()
            } else {
                Library::built_in()
            };
            if let Some(name) = &skill {
                library.find(name).map_err(|error| error.to_string())?;
            }
            let message = Message {
                skill,
                ..Message::new(request)
            };
            let outcome = edit(&project, provider, settings, mode, library, message)?;
            match outcome {
                Outcome::Finished => Ok(()),
                other => Err(format!("the agent stopped before it was done: {other:?}")),
            }
        }
    }
}

/// Asks the provider what the model can do. One that does not say gets the usual.
fn settings(
    provider: &dyn reframe_agent::model::Provider,
    args: &ModelArgs,
) -> Result<Settings, String> {
    let models = provider
        .models(&Cancel::new())
        .map_err(|error| error.to_string())?;
    let known = models
        .into_iter()
        .find(|model: &ModelInfo| model.id == args.model);
    let capabilities = known.map_or_else(Capabilities::default, |model| model.capabilities);
    if !capabilities.tools {
        return Err("this model cannot use tools, which editing needs".to_owned());
    }
    let mut settings = Settings::new(&args.model, capabilities);
    settings.limits.rounds = args.rounds;
    Ok(settings)
}

/// One request on the project in `folder`. The agent runs on a thread, the project stays here.
pub fn edit(
    folder: &Path,
    provider: SharedProvider,
    settings: Settings,
    mode: Mode,
    library: Library,
    message: Message,
) -> Result<Outcome, String> {
    let mut state = EditorState::with_audio(silent_factory());
    let summary = state
        .open_project(folder, false)
        .map_err(|e| e.to_string())?;
    if summary.recoverable_ops > 0 {
        return Err("this project holds unsaved edits; run `reframe recover` first".to_owned());
    }
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("Reframe", Policy::alone(mode, ["export"]));
    let tools = ProjectTools::new(caller, |tool| {
        // Recordings are only sent where somebody can agree to it.
        !matches!(tool.name, "ask_user" | "show_user" | "watch")
    });
    let tools = Skilled::new(tools, library);
    let conversation = Conversation::create(&folder.join("conversations"));
    let mut conversation = conversation.map_err(|error| error.to_string())?;
    let agent = std::thread::Builder::new().name("agent".to_owned());
    let agent = agent.spawn(move || {
        Engine {
            provider: &*provider,
            tools: &tools,
            settings: &settings,
            mailbox: &(),
            cancel: &Cancel::new(),
            on_event: &mut print,
        }
        .run(&mut conversation, message)
    });
    let agent = agent.map_err(|error| error.to_string())?;
    desk.attend(&mut state, || agent.is_finished())
        .map_err(|error| error.to_string())?;
    agent.join().map_err(|_| "the agent broke".to_owned())
}

/// Words go to standard output; what the agent does goes beside it.
fn print(event: Event) {
    match event {
        Event::Text(text) => {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
        Event::ToolCalled(call) => {
            let arguments = call.arguments.to_string();
            let start: String = arguments.chars().take(200).collect();
            eprintln!("\n> {} {start}", call.name);
        }
        Event::ToolDone { output, .. } if output.is_error => eprintln!("  {}", output.text),
        Event::Plan(steps) => {
            for step in steps {
                eprintln!("  [{:?}] {}", step.state, step.text);
            }
        }
        Event::TurnEnded { .. } => println!(),
        Event::Used { usage, .. } => eprintln!(
            "  {} tokens read ({} from the cache), {} written",
            usage.input, usage.cached_input, usage.output
        ),
        Event::TurnStarted { .. }
        | Event::Thought(_)
        | Event::ToolStarted { .. }
        | Event::ToolDone { .. }
        | Event::Delivered { .. }
        | Event::Shortened => {}
    }
}
