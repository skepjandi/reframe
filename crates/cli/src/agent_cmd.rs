//! `reframe agent`: the built-in agent without the app, with the user's own key or ChatGPT plan.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;

use clap::{Args, Subcommand};
use reframe_agent::chatgpt::Issuer;
use reframe_agent::conversation::{Conversation, Outcome};
use reframe_agent::engine::{Engine, Event, Message, Settings, SharedProvider};
use reframe_agent::helpers::{Delegating, Helper, Helpers, Room, Roster, Staff, State};
use reframe_agent::model::{ApiKey, Cancel, Capabilities, ModelInfo, Paced};
use reframe_agent::project::{ProjectTools, ProjectWorkshop};
use reframe_agent::service::Service;
use reframe_agent::signin::SignIn;
use reframe_agent::skills::Skilled;
use reframe_assistant::account;
use reframe_assistant::secrets::{NoStore, SecretError, SecretStore, System};
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use reframe_skills::Library;
use reframe_tools::desk::Desk;
use reframe_tools::policy::{Mode, Policy};
use reframe_tools::{DRAFT, Tool};
use zeroize::Zeroizing;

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
    /// Sign in to a provider, or keep its key in the system's key store. ChatGPT opens the browser,
    /// as OpenRouter does; for the others, paste the key when asked or pipe it in.
    Login {
        /// anthropic, open_ai, chat_gpt, gemini, open_router, ollama, lm_studio or custom.
        #[arg(long, value_parser = service)]
        service: Service,
    },
    /// Forget a provider's key, or sign out of it.
    Logout {
        #[arg(long, value_parser = service)]
        service: Service,
    },
    /// The models a key can use.
    Models {
        #[command(flatten)]
        service: ServiceArgs,
    },
}

#[derive(Args)]
pub struct ServiceArgs {
    /// anthropic, open_ai, chat_gpt, gemini, open_router, ollama, lm_studio or custom. The key is
    /// read from the variable that service usually uses, such as ANTHROPIC_API_KEY, or else from
    /// what `agent login` or the app kept.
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

/// Where keys are kept. `REFRAME_KEY_STORE=off` leaves the system's store alone, for scripts and
/// tests that must use only what they were given.
fn key_store() -> Arc<dyn SecretStore> {
    if std::env::var_os("REFRAME_KEY_STORE").is_some_and(|value| value == "off") {
        Arc::new(NoStore(SecretError::Unavailable))
    } else {
        Arc::new(System::default())
    }
}

impl ServiceArgs {
    fn connect(&self) -> Result<SharedProvider, String> {
        let service = self.service;
        let variable = service.key_variable();
        let given = std::env::var(variable).ok().filter(|key| !key.is_empty());
        let key = match given {
            Some(key) => Some(ApiKey::new(key).map_err(|error| error.to_string())?),
            None => {
                let store = key_store();
                if service == Service::ChatGpt {
                    let signed_in = account::load(&*store).is_ok_and(|account| account.is_some());
                    return if signed_in {
                        Ok(Arc::new(account::Plan { store }))
                    } else {
                        Err("sign in first: reframe agent login --service chat_gpt".to_owned())
                    };
                }
                account::key(service, &*store, &Cancel::new()).map_err(|e| e.to_string())?
            }
        };
        if key.is_none() && service.needs_key() {
            return Err(format!(
                "set {variable} to your key for {}, or run: reframe agent login --service {}",
                service.name(),
                service.id()
            ));
        }
        let connected = service.connect(self.address.as_deref(), key);
        connected.map_err(|error| error.to_string())
    }
}

fn login(service: Service) -> Result<(), String> {
    let store = key_store();
    let kept = |error: SecretError| error.to_string();
    let failed = |error: reframe_agent::model::ModelError| error.to_string();
    let interactive = std::io::stdin().is_terminal();
    match service {
        Service::ChatGpt => {
            let (host, known) = account::starting(&*store).map_err(kept)?;
            let issuer = Issuer::openai().map_err(failed)?;
            let signin = issuer.sign_in(&host, known).map_err(failed)?;
            browse(&signin.url());
            let account = signin.finish(&Cancel::new()).map_err(failed)?;
            account::keep(&*store, &account).map_err(kept)?;
            let who = account.email.as_deref().unwrap_or("your account");
            println!("Signed in to ChatGPT as {who}.");
        }
        Service::OpenRouter if interactive => {
            let signin = SignIn::start().map_err(failed)?;
            browse(&signin.url());
            let key = signin.finish(&Cancel::new()).map_err(failed)?;
            store.set(service.id(), &key).map_err(kept)?;
            println!("Signed in to OpenRouter.");
        }
        _ => {
            let key = if interactive {
                eprint!("Key for {}: ", service.name());
                console::Term::stderr()
                    .read_secure_line()
                    .map_err(|error| error.to_string())?
            } else {
                let mut line = String::new();
                std::io::stdin()
                    .lock()
                    .read_line(&mut line)
                    .map_err(|error| error.to_string())?;
                line
            };
            let key = Zeroizing::new(key.trim().to_owned());
            ApiKey::new(key.as_str()).map_err(failed)?;
            store.set(service.id(), &key).map_err(kept)?;
            println!("The key for {} is kept.", service.name());
        }
    }
    Ok(())
}

/// Opens the page for the user, and shows it for when that does not work.
fn browse(url: &str) {
    eprintln!("Sign in at this address, on this computer:\n\n{url}\n");
    let mut open = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut open = Command::new("rundll32");
        open.arg("url.dll,FileProtocolHandler");
        open
    } else {
        Command::new("xdg-open")
    };
    // The address is printed; a computer without a browser to start loses nothing.
    let _ = open
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn logout(service: Service) -> Result<(), String> {
    let store = key_store();
    let kept = |error: SecretError| error.to_string();
    if service == Service::ChatGpt {
        if let Some(account) = account::forget(&*store).map_err(kept)? {
            let revoked =
                Issuer::openai().and_then(|issuer| issuer.revoke(&account, &Cancel::new()));
            if revoked.is_err() {
                eprintln!("OpenAI did not confirm it; disconnect reframe in ChatGPT's settings.");
            }
        }
    } else {
        store.delete(service.id()).map_err(kept)?;
    }
    println!("Signed out of {}.", service.name());
    Ok(())
}

pub fn run(command: AgentCommand) -> Result<(), String> {
    match command {
        AgentCommand::Eval(args) => eval::run(args),
        AgentCommand::EvalCheck(args) => eval::check(&args),
        AgentCommand::Compare(args) => eval::compare(&args),
        AgentCommand::Login { service } => login(service),
        AgentCommand::Logout { service } => logout(service),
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
