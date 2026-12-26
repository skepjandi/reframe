//! `reframe agent`: the built-in agent without the app, with the user's own key.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use clap::{Args, Subcommand};
use reframe_agent::conversation::{Conversation, Outcome};
use reframe_agent::engine::{Engine, Event, Message, Settings, SharedProvider};
use reframe_agent::helpers::{Delegating, Helper, Helpers, Room, Roster, Staff, State};
use reframe_agent::model::{ApiKey, Cancel, Capabilities, ModelInfo, Paced};
use reframe_agent::project::{ProjectTools, ProjectWorkshop};
use reframe_agent::service::Service;
use reframe_agent::skills::Skilled;
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use reframe_skills::Library;
use reframe_tools::desk::Desk;
use reframe_tools::policy::{Mode, Policy};
use reframe_tools::{DRAFT, Tool};

use crate::eval;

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
        #[command(flatten)]
        helpers: HelperArgs,
    },
    /// Give an agent the tasks of a suite and grade what comes out. It uses your key and costs money.
    Eval(eval::EvalArgs),
    /// Hold the graders of a suite against its own solutions and mistakes. No model, no cost.
    EvalCheck(eval::CheckArgs),
    /// Show two results of `eval` side by side to a person who does not know which is which.
    Compare(eval::CompareArgs),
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

#[derive(Args)]
pub struct HelperArgs {
    /// Another, usually cheaper model of the same service for the agent's helpers.
    #[arg(long)]
    helper_model: Option<String>,
    /// A folder with helpers of your own, one .md file each.
    #[arg(long)]
    helpers: Option<PathBuf>,
    /// Work without helpers, to compare.
    #[arg(long, conflicts_with_all = ["helper_model", "helpers"])]
    no_helpers: bool,
    /// Have a first full cut reviewed by a helper that did not make it.
    #[arg(long, conflicts_with = "no_helpers")]
    reviews: bool,
}

impl HelperArgs {
    fn roster(&self) -> Roster {
        if self.no_helpers {
            return Roster::default();
        }
        let roster = Roster::built_in();
        let Some(folder) = &self.helpers else {
            return roster;
        };
        let roster = roster.with_mine(folder);
        for left in roster.left() {
            eprintln!("  helper {}: {}", left.file, left.reason);
        }
        roster
    }
}

/// Who does the work, with which know-how.
pub struct Crew {
    pub staff: Staff,
    pub skills: Library,
    pub roster: Roster,
    /// Offers the stand-in for a model that makes pictures.
    pub painter: bool,
}

impl ModelArgs {
    /// Asks the provider about the models that were named.
    pub fn crew(&self, helpers: &HelperArgs, skills: bool) -> Result<Crew, String> {
        let provider: SharedProvider = Arc::new(Paced::new(self.service.connect()?));
        let mut main = settings(&*provider, &self.model, self.rounds)?;
        if helpers.reviews {
            main = main.with_reviews();
        }
        let helper = helpers.helper_model.as_ref();
        let helper = helper.map(|name| settings(&*provider, name, self.rounds));
        Ok(Crew {
            painter: false,
            staff: Staff {
                provider,
                main,
                helper: helper.transpose()?,
            },
            skills: if skills {
                Library::built_in()
            } else {
                Library::default()
            },
            roster: helpers.roster(),
        })
    }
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
        AgentCommand::Eval(args) => eval::run(args),
        AgentCommand::EvalCheck(args) => eval::check(&args),
        AgentCommand::Compare(args) => eval::compare(&args),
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
            helpers,
        } => {
            let mode = if plan { Mode::Plan } else { Mode::Edit };
            let crew = model.crew(&helpers, !no_skills)?;
            if let Some(name) = &skill {
                crew.skills.find(name).map_err(|error| error.to_string())?;
            }
            let message = Message {
                skill,
                ..Message::new(request)
            };
            let outcome = edit(&project, crew, mode, message)?;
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
    name: &str,
    rounds: u32,
) -> Result<Settings, String> {
    let models = provider
        .models(&Cancel::new())
        .map_err(|error| error.to_string())?;
    let known = models
        .into_iter()
        .find(|model: &ModelInfo| model.id == name);
    let capabilities = known.map_or_else(Capabilities::default, |model| model.capabilities);
    if !capabilities.tools {
        return Err(format!("{name} cannot use tools, which editing needs"));
    }
    let mut settings = Settings::new(name, capabilities);
    settings.limits.rounds = rounds;
    Ok(settings)
}

/// One request on the project in `folder`. The agent runs on a thread, the project stays here.
pub fn edit(folder: &Path, crew: Crew, mode: Mode, message: Message) -> Result<Outcome, String> {
    let mut state = EditorState::with_audio(silent_factory());
    let summary = state
        .open_project(folder, false)
        .map_err(|e| e.to_string())?;
    if summary.recoverable_ops > 0 {
        return Err("this project holds unsaved edits; run `reframe recover` first".to_owned());
    }
    let place = folder.join("conversations");
    let conversation = Conversation::create(&place).map_err(|error| error.to_string())?;
    let mut seat = seat(&crew, mode, conversation, &place, vec![message], print)?;
    seat.desk
        .attend(&mut state, || seat.agent.is_finished())
        .map_err(|error| error.to_string())?;
    Ok(seat.end()?.0)
}

/// An agent at work. Whoever owns the project serves the desk until it is over.
pub struct Seat {
    pub desk: Desk,
    pub agent: JoinHandle<(Outcome, Conversation)>,
}

impl Seat {
    pub fn is_over(&self) -> bool {
        self.agent.is_finished()
    }

    pub fn end(self) -> Result<(Outcome, Conversation), String> {
        self.agent.join().map_err(|_| "the agent broke".to_owned())
    }
}

/// Starts an agent that works off `messages`, one turn each, until one does not finish.
pub fn seat(
    crew: &Crew,
    mode: Mode,
    mut conversation: Conversation,
    place: &Path,
    messages: Vec<Message>,
    mut on_event: impl FnMut(Event) + Send + 'static,
) -> Result<Seat, String> {
    let mut desk = Desk::new(Arc::new(|| {}));
    let caller = desk.seat("Reframe", Policy::alone(mode, ["export", DRAFT]));
    // Nobody sits at a screen, and recordings are only sent where somebody can agree to it.
    let offered = |tool: &Tool| {
        !matches!(
            tool.name,
            "ask_user" | "offer_versions" | "show_user" | "watch"
        )
    };
    let kept = Conversation::helpers_folder(place, conversation.id());
    let kept = kept.map_err(|error| error.to_string())?;
    let painter = caller.clone();
    let workshop = ProjectWorkshop::new(caller.clone(), crew.skills.clone(), offered);
    let drafts = crew.roster.all().iter().any(|helper| helper.drafts);
    let (provider, settings) = (Arc::clone(&crew.staff.provider), crew.staff.main.clone());
    let helpers = Helpers::new(
        crew.staff.clone(),
        crew.roster.clone(),
        workshop,
        Room::DESKTOP,
        Some(kept),
        report,
    );
    let tools = ProjectTools::with_drafts(caller, |tool| {
        offered(tool) && (drafts || tool.name != DRAFT)
    });
    let tools = eval::Painter {
        tools,
        caller: crew.painter.then_some(painter),
    };
    let tools = Skilled::new(tools, crew.skills.clone());
    let tools = Delegating::new(tools, helpers);
    let agent = std::thread::Builder::new().name("agent".to_owned());
    let agent = agent.spawn(move || {
        let mut outcome = Outcome::Finished;
        for message in messages {
            outcome = Engine {
                provider: &*provider,
                tools: &tools,
                settings: &settings,
                mailbox: &(),
                cancel: &Cancel::new(),
                on_event: &mut on_event,
            }
            .run(&mut conversation, message);
            if outcome != Outcome::Finished {
                break;
            }
        }
        (outcome, conversation)
    });
    let agent = agent.map_err(|error| error.to_string())?;
    Ok(Seat { desk, agent })
}

fn report(helper: &Helper) {
    let how = match (helper.state, &helper.reason) {
        (State::Queued | State::Waiting, _) => return,
        (State::Running, _) => "begins".to_owned(),
        (State::Done, _) if helper.partial => "ran out of budget and told what it had".to_owned(),
        (State::Done, _) => "is done".to_owned(),
        (_, Some(reason)) => format!("could not do it: {reason}"),
        (_, None) => "was stopped".to_owned(),
    };
    eprintln!("  {} {how}", helper.name);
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
        | Event::Proposal(_)
        | Event::Shortened => {}
    }
}
