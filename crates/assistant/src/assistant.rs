//! What the interface talks to. It lives on the thread that owns the project; the agent works on
//! its own and reports back.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use reframe_agent::agent::{Agent, When};
use reframe_agent::chatgpt::{Account, Issuer};
use reframe_agent::conversation::{Conversation, Listed, Record};
use reframe_agent::engine::{Event, Message, Settings as TurnSettings, SharedProvider};
use reframe_agent::helpers::{Delegating, Helper, Helpers, Room, Roster, Staff};
use reframe_agent::model::{Cancel, ModelError, ModelInfo, Paced, Provider, Usage, fetch_text};
use reframe_agent::notes::{NoteError, Notes};
use reframe_agent::project::{ProjectTools, ProjectWorkshop};
use reframe_agent::service::Service;
use reframe_agent::signin::SignIn;
use reframe_agent::skills::{Skilled, draft};
use reframe_core::brief::{BriefChange, Who};
use reframe_neural::models::ModelStore;
use reframe_outside::{
    Connection, Credentials, OutsideError, OutsideTool, Place, SignIn as ServerSignIn,
};
use reframe_session::state::EditorState;
use reframe_session::versions::PICTURES;
use reframe_skills::{ADDRESS, MAX_BYTES, hand};
use reframe_tools::desk::{Answer, Caller, Desk, Wake};
use reframe_tools::policy::{Decision, Mode, Policy};
use reframe_tools::{OFFER, Tool, export};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::account;
use crate::chat::Chat;
use crate::context;
use crate::making::{ForAgent, Jobs, Making, OnDevice, Purse, Works, now};
#[cfg(feature = "connect")]
use crate::outside::{self, Heard, Opening, Outside};
use crate::provider::{Chosen, Gate, Rules};
use crate::secrets::{SecretError, SecretStore, SessionStore};
use crate::servers::{Kept, Reaching, Servers};
use crate::settings::{Choice, Model, Settings};
use crate::skills::Skills;
use crate::things;

/// Words are drawn this often while they arrive, not one by one.
const WORDS: Duration = Duration::from_millis(50);
const FOLDER: &str = "conversations";
/// In the settings folder: where the user's own agents start. Empty, and never the project's folder.
#[cfg(feature = "connect")]
const OUTSIDE: &str = "outside-agents";
/// In the settings folder: the user's own helpers.
const HELPERS: &str = "helpers";
const ROOM: Room = if cfg!(any(target_os = "ios", target_os = "android")) {
    Room::PHONE
} else {
    Room::DESKTOP
};
const MAX_MESSAGE: usize = 50_000;
const MAX_SKILL: usize = 64 * 1024;
/// Newer community skills are looked for this often by themselves, in seconds.
const SKILLS_EVERY: u64 = 24 * 60 * 60;

/// Every action [`Assistant::act`] knows.
pub const ACTIONS: &[&str] = &[
    "accept",
    "accept_draft",
    "accept_server",
    "add_note",
    "add_server",
    "agree_agent",
    "answer",
    "answer_making",
    "change_note",
    "change_waiting",
    "changes",
    "choose_agent",
    "choose_model",
    "choose_service",
    "choose_version",
    "compare",
    "connect",
    "connect_studio",
    "delete_conversation",
    "delete_key",
    "delete_note",
    "delete_notes",
    "delete_skill",
    "details",
    "discard_draft",
    "disconnect_studio",
    "dismiss_making",
    "draft_skill",
    "drop_draft",
    "edit_skill",
    "exported_file",
    "find",
    "find_agents",
    "forget_making_notes",
    "guess_key",
    "helper_chat",
    "import_skill",
    "keep_for_session",
    "keep_note",
    "leave_agent",
    "look_at_draft",
    "look_at_server",
    "make",
    "new_conversation",
    "new_skill",
    "open_conversation",
    "price_making",
    "remove_server",
    "renew_token",
    "revoke",
    "save_skill",
    "send",
    "send_pictures",
    "sent",
    "set_address",
    "set_agent_option",
    "set_key",
    "set_limit",
    "set_making_limit",
    "set_mode",
    "set_price",
    "set_reviews",
    "set_sending",
    "set_skill_updates",
    "set_versions",
    "show_skill",
    "sign_in",
    "sign_in_server",
    "stop",
    "stop_helper",
    "stop_server",
    "stop_sign_in",
    "switch_making",
    "switch_note",
    "switch_server",
    "switch_skill",
    "take_back",
    "tell_helper",
    "test",
    "trust_server_tool",
    "trust_skill",
    "undo_turn",
    "update_skills",
];

/// What a thread worked out for the settings.
enum Done {
    Models(Service, Result<Vec<ModelInfo>, ModelError>),
    SignedIn(Result<Signed, ModelError>),
    /// The page on which the user signs in to one of their servers.
    Page(String, String),
    /// What a server offers now.
    Server(String, Result<Option<Vec<OutsideTool>>, OutsideError>),
    /// The text of a skill, or why there is none.
    Skill(Result<String, String>),
    /// The newest community skills, and whether the user asked for them just now.
    Community(bool, Result<String, String>),
}

/// What a sign-in in the browser brought.
enum Signed {
    OpenRouter(Zeroizing<String>),
    ChatGpt(Box<Account>),
}

/// What the agent and its helpers say from their threads.
enum Report {
    Agent(Event),
    Helper(Box<Helper>),
}

#[derive(Debug, Clone, Default, PartialEq)]
enum Test {
    #[default]
    None,
    Running,
    Ok,
    Failed(&'static str),
}

pub struct Assistant {
    folder: Option<PathBuf>,
    settings: Settings,
    secrets: Arc<dyn SecretStore>,
    /// Whether the store has a key for the chosen provider, or why it cannot tell. Asked once, not
    /// with every look at the settings.
    key: Result<bool, SecretError>,
    /// The address of the signed-in account, asked together with `key`.
    email: Option<String>,
    gate: Arc<Gate>,
    wake: Wake,

    models: Vec<ModelInfo>,
    test: Test,
    /// Why no skill arrived.
    problem: Option<String>,
    signing: Option<(Cancel, String)>,
    done: (Sender<Done>, Receiver<Done>),

    desk: Desk,
    /// The project these belong to: [`EditorState::opened`].
    opened: u64,
    skills: Skills,
    /// What the user likes, for every project.
    notes: Notes,
    /// The notes this conversation began with. New ones count from the next one on, because the
    /// text before a conversation stays the same.
    told: Notes,
    /// The agent goes by skills or tools that are not the current ones.
    outdated: bool,
    servers: Servers,
    works: Works,
    jobs: Jobs,
    /// Who can make media, as it was published.
    makers: Vec<&'static str>,
    making_changed: bool,
    project: Option<PathBuf>,
    caller: Option<Caller>,
    agent: Option<Agent>,
    helpers: Option<Helpers>,
    /// The names of those that are not done.
    at_work: BTreeSet<String>,
    conversation: Option<Conversation>,
    current: String,
    saved: Vec<Listed>,
    events: Option<Receiver<Report>>,
    chat: Chat,
    /// The turn that runs, as the agent calls it.
    turn: Option<String>,
    /// Texts of messages that wait, by number.
    texts: Vec<(u64, String)>,
    usage: (Usage, Option<u64>),
    /// Where the agent left the project.
    seen: Option<u64>,
    comparing: bool,
    /// The draft the player shows.
    looking: Option<u32>,
    /// Drafts that wait for a decision.
    drafts: Vec<u32>,
    /// The offer that was published: which one, what was picked, and how much of it is drawn.
    offered: Option<(u64, Option<u32>, usize)>,
    /// The clips the last turn changed, for marking them.
    marked: Vec<u64>,
    drawn: Instant,
    words: bool,
    status_changed: bool,
    /// Work ahead of time waits for the device to cool down.
    resting: bool,
    settings_changed: bool,
    #[cfg(feature = "connect")]
    connection: crate::connect::Connection,
    /// What programs from outside make media with, and for which project that was told.
    #[cfg(feature = "connect")]
    makers_out: crate::connect::Makers,
    #[cfg(feature = "connect")]
    makers_for: Option<PathBuf>,
    /// The user's own agent, while it runs.
    #[cfg(feature = "connect")]
    outside: Option<Outside>,
    /// The last thing it wanted to be known, apart from the conversation.
    #[cfg(feature = "connect")]
    notice: Option<String>,
}

type Outcome = Result<Value, String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    text: String,
    /// Waits until the turn is over.
    #[serde(default)]
    after: bool,
    /// Kinds of context the user took away.
    #[serde(default)]
    without: Vec<String>,
}

fn read<T: serde::de::DeserializeOwned>(arguments: &Value) -> Result<T, String> {
    T::deserialize(arguments).map_err(|error| error.to_string())
}

fn text<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    let text = arguments[name].as_str();
    text.ok_or_else(|| format!("`{name}` is missing"))
}

fn number(arguments: &Value, name: &str) -> Result<u64, String> {
    let number = arguments[name].as_u64();
    number.ok_or_else(|| format!("`{name}` is missing"))
}

/// Of a list. No list is as long as this number can be.
fn place(index: u64) -> usize {
    usize::try_from(index).unwrap_or(usize::MAX)
}

fn flag(arguments: &Value, name: &str) -> Result<bool, String> {
    let flag = arguments[name].as_bool();
    flag.ok_or_else(|| format!("`{name}` is missing"))
}

fn changed_clips(state: &EditorState, turn: &str) -> Vec<u64> {
    let clips = state.clips_changed_by(turn).into_iter();
    clips.map(|clip| clip.0).collect()
}

impl Assistant {
    /// `secrets` keeps the keys; `wake` is called from other threads when [`Assistant::poll`] has
    /// something to do.
    pub fn new(secrets: Arc<dyn SecretStore>, wake: Wake) -> Assistant {
        let works = Works {
            purse: Arc::default(),
            secrets: Arc::clone(&secrets),
            engine: Arc::new(OnDevice::default()),
            store: None,
            folder: None,
            turn: Arc::default(),
            tries: Arc::default(),
            elsewhere: None,
        };
        Assistant {
            folder: None,
            settings: Settings::default(),
            secrets,
            key: Ok(false),
            gate: Arc::default(),
            wake: Arc::clone(&wake),
            models: Vec::new(),
            test: Test::None,
            problem: None,
            signing: None,
            email: None,
            done: channel(),
            desk: Desk::new(Arc::clone(&wake)),
            opened: 0,
            skills: Skills::default(),
            notes: Notes::default(),
            told: Notes::default(),
            outdated: false,
            servers: Servers::default(),
            works,
            jobs: Jobs::new(Arc::clone(&wake)),
            makers: Vec::new(),
            making_changed: true,
            project: None,
            caller: None,
            agent: None,
            helpers: None,
            at_work: BTreeSet::new(),
            conversation: None,
            current: String::new(),
            saved: Vec::new(),
            events: None,
            chat: Chat::default(),
            turn: None,
            texts: Vec::new(),
            usage: (Usage::default(), None),
            seen: None,
            comparing: false,
            looking: None,
            drafts: Vec::new(),
            offered: None,
            marked: Vec::new(),
            drawn: Instant::now(),
            words: false,
            status_changed: true,
            resting: false,
            settings_changed: true,
            #[cfg(feature = "connect")]
            connection: crate::connect::Connection::default(),
            #[cfg(feature = "connect")]
            makers_out: crate::connect::Makers::default(),
            #[cfg(feature = "connect")]
            makers_for: None,
            #[cfg(feature = "connect")]
            outside: None,
            #[cfg(feature = "connect")]
            notice: None,
        }
    }

    /// Reads the settings from the app's settings folder.
    pub fn set_folder(&mut self, folder: &Path) {
        self.settings = Settings::load(folder);
        self.servers = Servers::load(folder);
        self.works.purse = Arc::new(Purse::load(folder));
        self.works.folder = Some(folder.to_path_buf());
        self.making_changed = true;
        self.folder = Some(folder.to_path_buf());
        self.skills.set_settings(folder);
        self.notes = Notes::load(folder);
        self.told = self.notes.clone();
        self.outdated = true;
        self.look_for_key();
        self.after_settings();
        #[cfg(feature = "connect")]
        self.connection.set(
            self.settings.connect,
            &mut self.desk,
            Some(folder),
            &self.makers_out,
        );
        let since = now().saturating_sub(self.settings.skills_checked);
        if self.settings.skill_updates && since >= SKILLS_EVERY {
            self.update_skills(false);
        }
    }

    /// `~/.agents/skills`, which agents on a desktop share.
    pub fn set_shared_skills(&mut self, folder: PathBuf) {
        self.skills.set_shared(folder);
        self.settings_changed = true;
    }

    // ------------------------------------------------------------ settings

    /// Spreads new settings to whoever goes by them.
    fn after_settings(&mut self) {
        self.gate.set(Rules {
            agreed: self
                .settings
                .agreed()
                .then(|| self.settings.address().map(str::to_owned))
                .flatten(),
            pictures: self.settings.pictures,
            media: self.settings.media,
        });
        if let Some(policy) = self
            .caller
            .as_ref()
            .and_then(|caller| self.desk.policy_mut(caller))
            && policy.mode() != self.settings.mode
        {
            policy.set_mode(self.settings.mode);
        }
        if let (Some(agent), Some(staff)) = (&self.agent, self.staff()) {
            agent.change_model(Arc::clone(&staff.provider), staff.main.clone());
            if let Some(helpers) = &self.helpers {
                helpers.change_staff(staff);
            }
        }
        self.settings_changed = true;
        self.status_changed = true;
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        change(&mut self.settings);
        self.after_settings();
        match &self.folder {
            Some(folder) => self
                .settings
                .save(folder)
                .map_err(|error| error.to_string()),
            None => Ok(()),
        }
    }

    fn change_provider(
        &mut self,
        change: impl FnOnce(&mut crate::settings::Provider),
    ) -> Result<Value, String> {
        let service = self.settings.service.ok_or("choose a provider first")?;
        self.change_settings(|settings| {
            change(settings.providers.entry(service).or_default());
        })?;
        Ok(Value::Null)
    }

    fn chosen(&self) -> Option<Chosen> {
        Some(Chosen {
            service: self.settings.service?,
            address: self.settings.address()?.to_owned(),
            secrets: Arc::clone(&self.secrets),
            gate: Arc::clone(&self.gate),
        })
    }

    fn turn_settings(&self) -> Option<(SharedProvider, TurnSettings)> {
        let provider = Arc::new(self.chosen()?);
        let model = self.settings.provider()?.1.model.as_ref()?;
        Some((provider, self.settings_for(model)))
    }

    fn settings_for(&self, model: &Model) -> TurnSettings {
        let mut settings = TurnSettings::new(&model.id, model.capabilities.clone());
        settings.capabilities.images &= self.settings.pictures;
        settings.effort = self.settings.effort;
        settings.price = model.price;
        // A cent is 10,000 millionths of a dollar.
        settings.limits.cost = self.settings.cents.map(|cents| u64::from(cents) * 10_000);
        settings
    }

    /// The models of the agent and its helpers. One [`Paced`] provider sends for all of them, and
    /// behind it stands the [`Gate`], so what holds for the agent holds for every helper.
    fn staff(&self) -> Option<Staff> {
        let (provider, mut main) = self.turn_settings()?;
        if self.settings.reviews {
            main = main.with_reviews();
        }
        let helper = self.settings.provider()?.1.helper.as_ref();
        Some(Staff {
            provider: Arc::new(Paced::new(provider)),
            main: main.with_notes(&self.told),
            helper: helper.map(|model| self.settings_for(model)),
        })
    }

    fn look_for_key(&mut self) {
        self.email = None;
        self.key = match self.settings.service {
            Some(Service::ChatGpt) => account::load(&*self.secrets).map(|account| {
                self.email = account.as_ref().and_then(|account| account.email.clone());
                account.is_some()
            }),
            Some(service) => self.secrets.get(service.id()).map(|key| key.is_some()),
            None => Ok(false),
        };
        self.making_changed = true;
    }

    /// The user's own agent, if one is chosen and this build and system can start it.
    fn own_agent(&self) -> Option<&Choice> {
        // The Mac App Store's sandbox would hold the program too.
        let boxed = std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some();
        let choice = self.settings.outside.as_ref();
        choice.filter(|_| cfg!(feature = "connect") && !boxed)
    }

    /// Why the agent cannot work yet: `no_provider`, `no_key`, `no_model`, `no_consent`,
    /// `no_agent_consent`, or `ready`.
    fn readiness(&self) -> &'static str {
        if let Some(choice) = self.own_agent() {
            return if choice.agreed {
                "ready"
            } else {
                "no_agent_consent"
            };
        }
        let Some(service) = self.settings.service else {
            return "no_provider";
        };
        if self.settings.address().is_none() || (service.needs_key() && self.key != Ok(true)) {
            return "no_key";
        }
        if self
            .settings
            .provider()
            .is_none_or(|(_, provider)| provider.model.is_none())
        {
            return "no_model";
        }
        if !self.settings.agreed() {
            return "no_consent";
        }
        "ready"
    }

    pub fn settings_json(&self) -> String {
        let services = Service::ALL.into_iter().map(|service| {
            let set_up = self.settings.providers.get(&service);
            json!({
                "id": service.id(),
                "name": service.name(),
                "needs_key": service.needs_key(),
                "takes_address": service.takes_address(),
                "address": set_up.and_then(|p| p.address.as_deref()).or(service.address()),
                "signs_in": service.signs_in(),
                "takes_key": service.takes_key(),
            })
        });
        let provider = self.settings.provider().map(|(_, provider)| provider);
        let models = self.models.iter().filter(|model| model.capabilities.tools);
        let test = match &self.test {
            Test::None => json!({ "state": "none" }),
            Test::Running => json!({ "state": "running" }),
            Test::Ok => json!({ "state": "ok" }),
            Test::Failed(code) => json!({ "state": "failed", "code": code }),
        };
        #[cfg(feature = "connect")]
        let connect = self.connection.json();
        #[cfg(not(feature = "connect"))]
        let connect = json!({ "available": false });
        json!({
            "services": services.collect::<Vec<_>>(),
            "service": self.settings.service.map(Service::id),
            "address": self.settings.address(),
            "has_key": self.key == Ok(true),
            "account": self.email,
            "model": provider.and_then(|provider| provider.model.as_ref()),
            "helper": provider.and_then(|provider| provider.helper.as_ref()),
            "models": models.map(|model| json!({ "id": model.id, "name": model.name })).collect::<Vec<_>>(),
            "test": test,
            "agreed": self.settings.agreed(),
            "pictures": self.settings.pictures,
            "versions": self.settings.versions,
            "media": self.settings.media,
            "cents": self.settings.cents,
            "reviews": self.settings.reviews,
            "ready": self.readiness(),
            "key_store": self.key.err().map(|error| match error {
                SecretError::Unavailable => "unavailable",
                SecretError::Locked => "locked",
                SecretError::Failed => "failed",
            }),
            "signing_in": self.signing.as_ref().map(|(_, url)| url),
            "connect": connect,
            "agent": self.own_agent(),
            "skills": self.skills.json(),
            "skill_problem": self.problem,
            "skill_updates": self.settings.skill_updates,
            "servers": self.servers.json(self.project.as_deref()),
            "notes": self.notes.all(),
        })
        .to_string()
    }

    fn on_thread(&self, name: &str, work: impl FnOnce() -> Done + std::marker::Send + 'static) {
        let (done, wake) = (self.done.0.clone(), Arc::clone(&self.wake));
        let thread = std::thread::Builder::new().name(name.to_owned());
        // Without a thread nothing happens, and the user presses again.
        let _ = thread.spawn(move || {
            let _ = done.send(work());
            wake();
        });
    }

    // ------------------------------------------------------------ generated media

    fn change_making(&mut self, state: &EditorState, action: &str, arguments: &Value) -> Outcome {
        self.making_changed = true;
        let result = match action {
            "price_making" => return Ok(self.works.price(state, arguments)),
            "make" => {
                let works = self.works.clone();
                let id = self.jobs.begin(works, state, arguments)?;
                return Ok(json!({ "job": id }));
            }
            "dismiss_making" => {
                self.jobs.dismiss(number(arguments, "job")?);
                return Ok(Value::Null);
            }
            "answer_making" => {
                let yes = flag(arguments, "yes")?;
                self.jobs.answer(number(arguments, "job")?, yes);
                return Ok(Value::Null);
            }
            "connect_studio" => self.works.connect(arguments),
            "disconnect_studio" => {
                let chat = self.settings.service.map(Service::id);
                self.works.disconnect(arguments, chat)
            }
            "switch_making" => self.works.purse.switch(flag(arguments, "on")?),
            "send_pictures" => self.works.purse.send_pictures(flag(arguments, "on")?),
            "set_making_limit" => {
                let project = self.project.as_deref().ok_or("save the project first")?;
                let cents = number(arguments, "cents")?;
                self.works.purse.set_limit(project, cents)
            }
            _ => self.works.purse.forget_notes(),
        };
        result?;
        // A key can be the one of the chat too.
        self.look_for_key();
        // The agent gets or loses the tool with the next message.
        self.outdated = true;
        self.settings_changed = true;
        Ok(Value::Null)
    }

    /// Follows the models on this device and what the panel started.
    fn poll_making(&mut self, state: &mut EditorState) {
        let folder = state.models_dir().ok();
        let known = self.works.store.as_ref().map(ModelStore::dir);
        if folder.as_deref() != known {
            self.works.store = state.model_store().ok();
            self.making_changed = true;
        }
        let makers: Vec<_> = self.works.ready().iter().map(|maker| maker.id()).collect();
        if makers != self.makers {
            self.makers = makers;
            self.outdated = true;
            self.making_changed = true;
        }
        self.making_changed |= self.jobs.poll(&self.works, state);
        #[cfg(feature = "connect")]
        if self.making_changed || self.makers_for != self.project {
            self.makers_out.set(&self.works, self.project.as_deref());
            self.makers_for.clone_from(&self.project);
        }
    }

    pub fn making_changed(&mut self) -> bool {
        std::mem::take(&mut self.making_changed)
    }

    /// Who can make media, what it cost here, and what is being made.
    pub fn making_json(&self) -> String {
        let chat = self.settings.service.filter(|_| self.key == Ok(true));
        let mut json = self
            .works
            .json(self.project.as_deref(), chat.map(Service::id));
        json["jobs"] = self.jobs.json(self.opened);
        json.to_string()
    }

    // ------------------------------------------------------------ the user's servers

    fn add_server(&mut self, arguments: &Value) -> Outcome {
        let place = match arguments["address"].as_str() {
            Some(address) => Place::Remote {
                address: address.trim().to_owned(),
            },
            None => {
                let mut words = text(arguments, "command")?.split_whitespace();
                Place::Program {
                    program: words.next().ok_or("name a program")?.to_owned(),
                    arguments: words.map(str::to_owned).collect(),
                    environment: std::collections::BTreeMap::new(),
                }
            }
        };
        let id = self.servers.add(text(arguments, "name")?, place)?;
        self.look_at_server(&id, false)
    }

    /// Connects to a server and lists its tools, after the user signed in there if `sign_in`.
    fn look_at_server(&mut self, id: &str, sign_in: bool) -> Outcome {
        let config = self.servers.config(id);
        let config = config.ok_or("this server is not there any more")?;
        let busy = if sign_in { "signing_in" } else { "connecting" };
        let stop = self.servers.begin(id, busy);
        self.settings_changed = true;
        let keys = Arc::new(Kept(Arc::clone(&self.secrets)));
        let (id, page, wake) = (id.to_owned(), self.done.0.clone(), Arc::clone(&self.wake));
        self.on_thread("agent-server", move || {
            let look = || {
                if sign_in {
                    let signing = ServerSignIn::begin(&config)?;
                    let _ = page.send(Done::Page(id.clone(), signing.url.clone()));
                    wake();
                    signing.finish(&*keys, &stop)?;
                }
                Connection::open(&config, keys, &stop)?
                    .tools(&stop)
                    .map(Some)
            };
            let found = match look() {
                Err(OutsideError::Stopped) => Ok(None),
                other => other,
            };
            Done::Server(id, found)
        });
        Ok(Value::Null)
    }

    fn change_server(&mut self, action: &str, arguments: &Value) -> Outcome {
        let id = text(arguments, "server")?;
        match action {
            "accept_server" => self.servers.accept(id)?,
            "stop_server" => self.servers.stop(id),
            "switch_server" => {
                let here = arguments["here"].as_bool().unwrap_or(false);
                let project = self.project.as_deref().filter(|_| here);
                if here && project.is_none() {
                    return Err("save the project first".to_owned());
                }
                self.servers.switch(id, flag(arguments, "on")?, project)?;
            }
            "trust_server_tool" => {
                let trust = read(&arguments["trust"])?;
                self.servers
                    .set_trust(id, text(arguments, "tool")?, trust)?;
            }
            _ => {
                self.servers.remove(id)?;
                Kept(Arc::clone(&self.secrets)).delete(id);
            }
        }
        // The agent gets other tools with the next message.
        self.outdated = true;
        self.settings_changed = true;
        Ok(Value::Null)
    }

    fn start_test(&mut self) -> Outcome {
        let chosen = self.chosen().ok_or("choose a provider first")?;
        self.test = Test::Running;
        self.settings_changed = true;
        self.on_thread("agent-models", move || {
            Done::Models(chosen.service, chosen.models(&Cancel::new()))
        });
        Ok(Value::Null)
    }

    fn sign_in(&mut self) -> Outcome {
        self.stop_signing();
        let cancel = Cancel::new();
        let stop = cancel.clone();
        let (url, wait): (
            String,
            Box<dyn FnOnce() -> Result<Signed, ModelError> + std::marker::Send>,
        ) = match self.settings.service {
            Some(Service::ChatGpt) => {
                let (host, known) =
                    account::starting(&*self.secrets).map_err(|error| error.to_string())?;
                let signin = Issuer::openai()
                    .and_then(|issuer| issuer.sign_in(&host, known))
                    .map_err(|error| error.to_string())?;
                let url = signin.url();
                let wait = move || Ok(Signed::ChatGpt(Box::new(signin.finish(&stop)?)));
                (url, Box::new(wait))
            }
            Some(Service::OpenRouter) => {
                let signin = SignIn::start().map_err(|error| error.to_string())?;
                let url = signin.url();
                let wait = move || signin.finish(&stop).map(Signed::OpenRouter);
                (url, Box::new(wait))
            }
            _ => return Err("there is no sign-in for this provider".to_owned()),
        };
        self.signing = Some((cancel, url.clone()));
        self.settings_changed = true;
        self.on_thread("agent-signin", move || Done::SignedIn(wait()));
        Ok(json!({ "url": url }))
    }

    fn stop_signing(&mut self) {
        if let Some((cancel, _)) = self.signing.take() {
            cancel.cancel();
            self.settings_changed = true;
        }
    }

    fn set_key(&mut self, key: &str) -> Outcome {
        let service = self.settings.service.ok_or("choose a provider first")?;
        if !service.takes_key() {
            return Err("sign in instead of pasting a key".to_owned());
        }
        // Checks its form; what is kept is what the user gave.
        let key = Zeroizing::new(key.trim().to_owned());
        reframe_agent::model::ApiKey::new(key.as_str()).map_err(|error| error.code())?;
        let kept = self.secrets.set(service.id(), &key);
        kept.map_err(|error| error.to_string())?;
        self.look_for_key();
        self.after_settings();
        self.start_test()
    }

    fn finish(&mut self, done: Done) {
        self.settings_changed = true;
        match done {
            Done::Models(service, result) if self.settings.service == Some(service) => match result
            {
                Ok(models) => {
                    self.models = models;
                    self.test = Test::Ok;
                }
                Err(error) => self.test = Test::Failed(error.code()),
            },
            Done::Models(..) => {}
            Done::Page(server, url) => self.servers.show_page(&server, url),
            Done::Server(server, result) => self.servers.found(&server, result),
            Done::Skill(result) => {
                self.problem = result.as_ref().err().cloned();
                self.skills.arrived(result.ok());
            }
            Done::Community(asked, result) => match self.skills.newer_arrived(result) {
                Ok(changed) => {
                    self.outdated |= changed;
                    // Not written down, it is only looked for again at the next start.
                    let _ = self.change_settings(|settings| settings.skills_checked = now());
                }
                Err(error) if asked => self.problem = Some(error),
                Err(_) => {}
            },
            Done::SignedIn(result) => {
                self.signing = None;
                match result {
                    Ok(signed) => self.signed_in(signed),
                    Err(ModelError::Cancelled) => {}
                    Err(error) => self.test = Test::Failed(error.code()),
                }
            }
        }
    }

    fn signed_in(&mut self, signed: Signed) {
        let service = match signed {
            Signed::OpenRouter(_) => Service::OpenRouter,
            Signed::ChatGpt(_) => Service::ChatGpt,
        };
        let _ = self.change_settings(|settings| {
            settings.service = Some(service);
            settings.providers.entry(service).or_default();
        });
        let kept = match signed {
            Signed::OpenRouter(key) => self.set_key(&key).is_ok(),
            Signed::ChatGpt(account) => {
                let kept = account::keep(&*self.secrets, &account).is_ok();
                self.look_for_key();
                self.after_settings();
                kept && self.start_test().is_ok()
            }
        };
        if !kept {
            self.look_for_key();
            self.test = Test::Failed("key_not_kept");
        }
    }

    /// Deletes the pasted key, or signs out: here at once, at the provider on a thread.
    fn forget_key(&mut self) -> Outcome {
        let service = self.settings.service.ok_or("choose a provider first")?;
        if service == Service::ChatGpt {
            let account = account::forget(&*self.secrets).map_err(|error| error.to_string())?;
            if let Some(account) = account {
                // Without a thread or a connection the user can still disconnect in ChatGPT.
                let thread = std::thread::Builder::new().name("agent-signout".to_owned());
                let _ = thread.spawn(move || {
                    Issuer::openai().and_then(|issuer| issuer.revoke(&account, &Cancel::new()))
                });
            }
        } else {
            let deleted = self.secrets.delete(service.id());
            deleted.map_err(|error| error.to_string())?;
        }
        self.look_for_key();
        self.models.clear();
        self.test = Test::None;
        self.after_settings();
        Ok(Value::Null)
    }

    // ------------------------------------------------------------ the conversation

    fn place(&self) -> Option<PathBuf> {
        self.project.as_ref().map(|folder| folder.join(FOLDER))
    }

    /// Where the helpers of a conversation are kept.
    fn helpers_place(&self, conversation: &str) -> Option<PathBuf> {
        Conversation::helpers_folder(&self.place()?, conversation).ok()
    }

    /// What the last request was about, if it did not get to its end and nothing runs.
    fn unfinished(&self) -> Option<String> {
        let idle = self.turn.is_none();
        idle.then(|| self.chat.unfinished()).flatten()
    }

    fn list(&mut self) {
        let place = self.place();
        self.saved = place
            .map(|place| Conversation::list(&place))
            .unwrap_or_default();
        self.status_changed = true;
    }

    /// Follows the project that is open.
    fn follow(&mut self, state: &EditorState) {
        let folder = state.folder().map(Path::to_path_buf);
        if state.opened() == self.opened {
            if folder != self.project {
                // It was in memory only and got a folder, or another one.
                self.skills.set_project(folder.as_deref());
                self.settings_changed = true;
                self.project = folder;
                self.status_changed = true;
                self.close_agent();
                if let (Some(place), Some(conversation)) = (self.place(), &mut self.conversation)
                    && conversation.keep_in(&place).is_ok()
                {
                    conversation.id().clone_into(&mut self.current);
                }
                self.list();
            }
            return;
        }
        self.opened = state.opened();
        self.close_agent();
        self.skills.set_project(folder.as_deref());
        self.settings_changed = true;
        self.project = folder;
        self.caller = None;
        self.seen = None;
        self.comparing = false;
        self.looking = None;
        let last = self.place().and_then(|place| {
            let id = Conversation::list(&place).into_iter().next()?.id;
            Conversation::open(&place, &id).ok()
        });
        self.show(last);
    }

    /// Ends the agent and takes its conversation back.
    fn close_agent(&mut self) {
        if let Some(helpers) = self.helpers.take() {
            helpers.stop_all();
        }
        self.at_work.clear();
        #[cfg(feature = "connect")]
        if let Some(outside) = self.outside.take() {
            self.caller = None;
            self.conversation = Some(outside.close());
        }
        if let Some(agent) = self.agent.take() {
            // A running turn is stopped first; its calls are answered by the desk, which nobody
            // serves here. Dropping the seat answers them.
            self.caller = None;
            self.conversation = if agent.is_working() {
                None
            } else {
                agent.close()
            };
        }
        self.events = None;
        self.turn = None;
        self.texts.clear();
    }

    /// Shows `conversation`, or an empty one that begins with the first message.
    fn show(&mut self, conversation: Option<Conversation>) {
        self.close_agent();
        self.told = self.notes.clone();
        let records = conversation.as_ref().map(Conversation::records);
        let id = conversation.as_ref().map(Conversation::id);
        let helpers = id.and_then(|id| self.helpers_place(id));
        let helpers = helpers.map(|place| Helper::load(&place));
        self.chat = Chat::read(records.unwrap_or_default(), &helpers.unwrap_or_default());
        self.marked.clear();
        self.usage = conversation
            .as_ref()
            .map(Conversation::used)
            .unwrap_or_default();
        self.current = conversation
            .as_ref()
            .map_or_else(String::new, |c| c.id().to_owned());
        self.conversation = conversation;
        self.list();
    }

    fn send(&mut self, state: &EditorState, message: Send) -> Outcome {
        let ready = self.readiness();
        if ready != "ready" {
            return Err(ready.to_owned());
        }
        let words = message.text.trim();
        if words.is_empty() || words.len() > MAX_MESSAGE {
            return Err("a message has 1 to 50,000 letters".to_owned());
        }
        let skill = match hand::command(self.skills.library(), words) {
            // The user's own agent has commands of its own that look the same.
            Some(Err(_)) if self.own_agent().is_some() => None,
            Some(found) => Some(found.map_err(|error| error.to_string())?.id()),
            None => None,
        };
        #[cfg(feature = "connect")]
        if self.own_agent().is_some() {
            return self.send_outside(state, words, &message.without, skill.as_deref());
        }
        if self.outdated && !self.is_working() {
            self.close_agent();
        }
        self.start_agent()?;
        let chips = context::chips(state, self.seen);
        let looked_at = context::text(&chips, &message.without, self.unfinished().is_some());
        let told: Vec<String> = [looked_at, things::named(state, words)]
            .into_iter()
            .flatten()
            .collect();
        let sent = Message {
            context: (!told.is_empty()).then(|| told.join("\n")),
            skill,
            ..Message::new(words)
        };
        let when = if message.after {
            When::After
        } else {
            When::Soon
        };
        let agent = self
            .agent
            .as_ref()
            .ok_or("the agent could not be started")?;
        let id = agent.send(sent, when);
        self.texts.push((id, words.to_owned()));
        self.status_changed = true;
        Ok(json!({ "message": id }))
    }

    /// Says something to the user's own agent, and starts it for the first message.
    #[cfg(feature = "connect")]
    fn send_outside(
        &mut self,
        state: &EditorState,
        words: &str,
        without: &[String],
        skill: Option<&str>,
    ) -> Outcome {
        self.start_outside()?;
        let chips = context::chips(state, self.seen);
        let looked_at = context::text(&chips, without, self.unfinished().is_some());
        let mut context: Vec<String> = [looked_at, things::named(state, words)]
            .into_iter()
            .flatten()
            .collect();
        if let Some(skill) = skill {
            // The user's own ones are not on the server, so the text goes along.
            let library = self.skills.library();
            let skill = library.find(skill).map_err(|error| error.to_string())?;
            context.push(hand::give(library, skill, None)?.text);
        }
        let outside = self.outside.as_mut();
        let outside = outside.ok_or("the agent could not be started")?;
        let id = outside.send(Message {
            context: (!context.is_empty()).then(|| context.join("\n\n")),
            ..Message::new(words)
        });
        self.texts.push((id, words.to_owned()));
        self.notice = None;
        self.status_changed = true;
        Ok(json!({ "message": id }))
    }

    #[cfg(feature = "connect")]
    fn start_outside(&mut self) -> Result<(), String> {
        if self.outside.is_some() {
            return Ok(());
        }
        let choice = self.own_agent().ok_or("choose an agent first")?;
        let places = reframe_acp::Places::of_this_computer();
        let (name, command) = outside::command(choice, &places)?;
        let folder = match &self.folder {
            Some(folder) => folder.join(OUTSIDE).join(&choice.id),
            None => std::env::temp_dir().join("reframe-agent").join(&choice.id),
        };
        self.close_agent();
        let conversation = match (self.conversation.take(), self.place()) {
            (Some(conversation), _) => conversation,
            (None, Some(place)) => Conversation::create(&place).map_err(|e| e.to_string())?,
            (None, None) => Conversation::unsaved(),
        };
        conversation.id().clone_into(&mut self.current);
        let caller = self.desk.seat(&name, Policy::new(self.settings.mode));
        let opened = Outside::open(Opening {
            name,
            command,
            places,
            folder,
            caller: caller.clone(),
            conversation,
            wake: Arc::clone(&self.wake),
            makers: self.makers_out.clone(),
        });
        match opened {
            Ok(outside) => {
                self.caller = Some(caller);
                self.outside = Some(outside);
                Ok(())
            }
            Err((reason, conversation)) => {
                self.conversation = Some(conversation);
                Err(reason)
            }
        }
    }

    /// Takes in what the user's own agent said, and lets it go on.
    #[cfg(feature = "connect")]
    fn hear_outside(&mut self, state: &EditorState) {
        let Some(outside) = &mut self.outside else {
            return;
        };
        // What waits begins first: if the program is gone already, that turn says why.
        let mut heard = outside.go_on();
        heard.extend(outside.hear());
        heard.extend(outside.go_on());
        if !heard.is_empty() {
            self.status_changed = true;
        }
        for heard in heard {
            match heard {
                Heard::Event(event) => self.take(event, state),
                Heard::Notice(text) => self.notice = Some(text),
                Heard::Ended => {
                    // The next message starts it again. What waited is not lost without a word.
                    let unsaid: Vec<String> =
                        self.texts.iter().map(|(_, text)| text.clone()).collect();
                    if !unsaid.is_empty() {
                        self.notice = Some(format!("Not sent: {}", unsaid.join(" / ")));
                    }
                    self.close_agent();
                    return;
                }
            }
        }
    }

    fn start_agent(&mut self) -> Result<(), String> {
        if self.agent.is_some() {
            return Ok(());
        }
        if self.own_agent().is_some() {
            return Err("the agent you chose has helpers of its own".to_owned());
        }
        let staff = self.staff().ok_or("no_model")?;
        let conversation = match (self.conversation.take(), self.place()) {
            (Some(conversation), _) => conversation,
            (None, Some(place)) => Conversation::create(&place).map_err(|e| e.to_string())?,
            (None, None) => Conversation::unsaved(),
        };
        conversation.id().clone_into(&mut self.current);
        let caller = self.desk.seat("reframe", Policy::new(self.settings.mode));
        let can = &staff.main.capabilities;
        let offered: fn(&Tool) -> bool = match (can.images, can.video && self.settings.media) {
            (true, true) => |_| true,
            (true, false) => |tool| tool.name != "watch",
            (false, true) => |tool| tool.name != "look",
            (false, false) => |tool| !matches!(tool.name, "look" | "watch"),
        };
        let (provider, settings) = (Arc::clone(&staff.provider), staff.main.clone());
        let place = match self.place() {
            Some(_) => self.helpers_place(conversation.id()),
            None => None,
        };
        let (report, events) = channel();
        let (theirs, wake) = (report.clone(), Arc::clone(&self.wake));
        let library = self.skills.library().clone();
        let mut roster = Roster::built_in();
        if let Some(folder) = &self.folder {
            roster = roster.with_mine(&folder.join(HELPERS));
        }
        let helpers = Helpers::new(
            staff,
            roster,
            ProjectWorkshop::new(caller.clone(), library.clone(), offered),
            ROOM,
            place,
            move |helper| {
                let _ = theirs.send(Report::Helper(Box::new(helper.clone())));
                wake();
            },
        );
        let versions = self.settings.versions;
        let mine = move |tool: &Tool| offered(tool) && (versions || tool.name != OFFER);
        let tools = ProjectTools::with_drafts(caller.clone(), mine);
        // What goes out or costs money is for the agent the user talks to, not for its helpers.
        let tools = Reaching {
            tools,
            servers: self.servers.active(self.project.as_deref()),
            credentials: Arc::new(Kept(Arc::clone(&self.secrets))),
            caller: caller.clone(),
        };
        let studio = self.project.clone().map(|project| ForAgent {
            works: self.works.clone(),
            project,
            caller: caller.clone(),
        });
        let tools = Making { tools, studio };
        let tools = Skilled::new(tools, library);
        let tools = Delegating::new(tools, helpers.clone());
        self.helpers = Some(helpers);
        self.outdated = false;
        self.caller = Some(caller);
        let wake = Arc::clone(&self.wake);
        let agent = Agent::start(
            provider,
            Arc::new(tools),
            conversation,
            settings,
            move |event| {
                // Words are fetched at the pace they are drawn.
                let words = matches!(event, Event::Text(_) | Event::Thought(_));
                let _ = report.send(Report::Agent(event));
                if !words {
                    wake();
                }
            },
        );
        self.agent = Some(agent.map_err(|error| error.to_string())?);
        self.events = Some(events);
        Ok(())
    }

    fn take(&mut self, event: Event, state: &EditorState) {
        match event {
            Event::Text(_) | Event::Thought(_) => {
                self.words = true;
                self.chat.take(event);
                return;
            }
            Event::TurnStarted { turn } => {
                self.turn = Some(turn);
                self.marked.clear();
            }
            Event::Delivered { message } => {
                if let Some(at) = self.texts.iter().position(|(id, ..)| *id == message) {
                    let (_, text) = self.texts.remove(at);
                    self.chat.user(text, 0);
                    // The first message gives the conversation its name.
                    self.list();
                }
            }
            Event::Used { usage, cost } => self.usage = (usage, cost),
            Event::TurnEnded { turn, outcome } => {
                let caller = self.caller.as_ref();
                let id = caller.and_then(|caller| self.desk.turn_of(caller, &turn));
                let id = id.unwrap_or_default().to_owned();
                self.marked = changed_clips(state, &id);
                self.chat.end(id, outcome);
                self.turn = None;
                self.seen = Some(state.revision());
            }
            other => self.chat.take(other),
        }
        self.status_changed = true;
    }

    /// Gives back what is only kept to be faster the next time.
    pub fn release_memory(&self) {
        self.works.engine.release();
    }

    /// Does what others left to do: calls of agents, their reports, results for the settings.
    pub fn poll(&mut self, state: &mut EditorState) {
        self.follow(state);
        // Only for someone who works with an agent: it takes time and power.
        state.set_index_ahead(self.readiness() == "ready");
        if self.resting != state.rests_for_the_device() {
            self.resting = !self.resting;
            self.status_changed = true;
        }
        while let Ok(done) = self.done.1.try_recv() {
            self.finish(done);
        }
        self.desk.serve(state);
        self.poll_making(state);
        if let Some(events) = self.events.take() {
            for report in events.try_iter() {
                match report {
                    Report::Agent(event) => self.take(event, state),
                    Report::Helper(helper) => self.hear_of(&helper),
                }
            }
            self.events = Some(events);
        }
        #[cfg(feature = "connect")]
        self.hear_outside(state);
        // One is ready when its helper has left the desk, which nobody else tells.
        let drafts = state.drafts().into_iter().filter(|draft| draft.finished);
        let drafts: Vec<u32> = drafts.map(|draft| draft.number).collect();
        if drafts != self.drafts {
            self.drafts = drafts;
            self.status_changed = true;
        }
        let offered = state
            .offer()
            .map(|offer| (offer.id, offer.picked(state.revision())));
        let offered = offered.map(|(id, picked)| (id, picked, state.loops().ready()));
        if offered != self.offered {
            self.offered = offered;
            self.status_changed = true;
        }
        let questions = self.questions();
        if self.chat.ask(&questions) {
            self.status_changed = true;
        }
        if let Some(helpers) = &self.helpers {
            let asking: Vec<String> = questions.into_iter().map(|ask| ask.agent).collect();
            helpers.waiting_for_user(&asking);
        }
    }

    fn hear_of(&mut self, helper: &Helper) {
        if helper.state.is_over() {
            self.at_work.remove(&helper.name);
        } else {
            self.at_work.insert(helper.name.clone());
        }
        self.chat.helper(helper);
        self.status_changed = true;
    }

    /// Whether the interface should look again soon, without being woken.
    pub fn is_working(&self) -> bool {
        self.turn.is_some()
            || !self.texts.is_empty()
            || !self.at_work.is_empty()
            || self.jobs.is_working()
    }

    pub fn wants_attention(&self) -> bool {
        !self.questions().is_empty()
    }

    /// Everything somebody waits for the user to answer.
    fn questions(&self) -> Vec<reframe_tools::desk::Ask> {
        #[allow(unused_mut)]
        let mut questions = self.desk.questions();
        #[cfg(feature = "connect")]
        questions.extend(self.outside.iter().flat_map(Outside::asks));
        questions
    }

    // ------------------------------------------------------------ what the interface shows

    /// The changes of the chat, when there are any and it is time to draw them.
    pub fn chat_json(&mut self) -> Option<String> {
        if !self.chat.has_changes() {
            return None;
        }
        if self.words && !self.status_changed && self.drawn.elapsed() < WORDS {
            return None;
        }
        self.words = false;
        self.drawn = Instant::now();
        serde_json::to_string(&self.chat.delta()).ok()
    }

    /// The whole chat with the next [`Assistant::chat_json`].
    pub fn start_over(&mut self) {
        self.chat.start_over();
        self.making_changed = true;
        self.status_changed = true;
        self.settings_changed = true;
    }

    pub fn settings_changed(&mut self) -> bool {
        std::mem::take(&mut self.settings_changed)
    }

    pub fn status_changed(&mut self) -> bool {
        std::mem::take(&mut self.status_changed)
    }

    pub fn status_json(&self, state: &EditorState) -> String {
        let waiting = self.agent.as_ref().map(Agent::waiting).unwrap_or_default();
        let waiting = waiting.iter().map(|waiting| {
            json!({ "id": waiting.id, "text": waiting.text, "after": waiting.when == When::After })
        });
        #[allow(unused_mut)]
        let mut waiting: Vec<Value> = waiting.collect();
        #[allow(unused_mut)]
        let mut own = Value::Null;
        #[cfg(feature = "connect")]
        if let Some(outside) = &self.outside {
            waiting.extend(outside.waiting());
            let settings = outside.settings.iter().map(|setting| {
                let choices = setting.choices.iter();
                let choices = choices.map(|c| json!({ "value": c.value, "label": c.name }));
                json!({ "id": setting.id, "name": setting.name, "current": setting.current,
                    "choices": choices.collect::<Vec<_>>() })
            });
            let commands = outside.commands.iter();
            let commands =
                commands.map(|c| json!({ "call": c.name, "description": c.description }));
            let used = outside.used.as_ref();
            own = json!({
                "name": outside.name,
                "settings": settings.collect::<Vec<_>>(),
                "commands": commands.collect::<Vec<_>>(),
                "context": used.map(|(tokens, _)| tokens),
                "cost": used.and_then(|(_, cost)| cost.as_ref()),
            });
        }
        #[cfg(feature = "connect")]
        let notice = self.notice.as_deref();
        #[cfg(not(feature = "connect"))]
        let notice: Option<&str> = None;
        let (usage, cost) = self.usage;
        json!({
            "own_agent": own,
            "notice": notice,
            "ready": self.readiness(),
            "working": self.turn.is_some(),
            "unfinished": self.unfinished().filter(|_| waiting.is_empty()),
            "waiting": waiting,
            "chips": context::chips(state, self.seen),
            "mode": self.settings.mode,
            "asking": self.wants_attention(),
            "comparing": self.comparing,
            "drafts": self.drafts,
            "looking": self.looking,
            "offer": state.offer().map(|offer| json!({
                "id": offer.id,
                "versions": offer.versions.iter().map(|version| {
                    json!({ "draft": version.draft, "label": version.label })
                }).collect::<Vec<_>>(),
                "picked": offer.picked(state.revision()),
                "ready": state.loops().ready(),
                "pictures": PICTURES,
            })),
            "helpers": self.at_work,
            "changed": self.marked,
            "conversation": self.current,
            "conversations": self.saved,
            "tokens": usage.input + usage.output,
            "cached": usage.cached_input,
            "cost": cost,
            "resting": self.resting,
            "traffic": reframe_agent::model::traffic(),
        })
        .to_string()
    }

    // ------------------------------------------------------------ actions

    /// Runs an action of the interface.
    pub fn act(&mut self, state: &mut EditorState, action: &str, arguments: &Value) -> Outcome {
        self.follow(state);
        let result = self.run(state, action, arguments);
        self.poll(state);
        result
    }

    fn run(&mut self, state: &mut EditorState, action: &str, arguments: &Value) -> Outcome {
        match action {
            // ---- provider
            "choose_service" => {
                let service = Service::from_id(text(arguments, "service")?);
                let service = service.ok_or("there is no such provider")?;
                self.models.clear();
                self.test = Test::None;
                self.change_settings(|settings| {
                    settings.service = Some(service);
                    settings.providers.entry(service).or_default();
                })?;
                self.look_for_key();
                Ok(Value::Null)
            }
            "set_address" => {
                let address = text(arguments, "address")?.trim();
                reframe_agent::model::Endpoint::parse(address)
                    .map_err(|error| error.to_string())?;
                self.change_provider(|provider| provider.address = Some(address.to_owned()))
            }
            "guess_key" => {
                let guess = Service::guess(text(arguments, "key")?);
                Ok(json!({ "service": guess.map(Service::id) }))
            }
            "set_key" => self.set_key(text(arguments, "key")?),
            "delete_key" => self.forget_key(),
            "keep_for_session" => {
                self.secrets = Arc::new(SessionStore::default());
                self.works.secrets = Arc::clone(&self.secrets);
                self.look_for_key();
                self.after_settings();
                Ok(Value::Null)
            }
            "sign_in" => self.sign_in(),
            "connect_studio"
            | "disconnect_studio"
            | "answer_making"
            | "dismiss_making"
            | "send_pictures"
            | "forget_making_notes"
            | "make"
            | "price_making"
            | "set_making_limit"
            | "switch_making" => self.change_making(state, action, arguments),
            "add_server" => self.add_server(arguments),
            "look_at_server" => {
                let id = text(arguments, "server")?.to_owned();
                self.look_at_server(&id, false)
            }
            "sign_in_server" => {
                let id = text(arguments, "server")?.to_owned();
                self.look_at_server(&id, true)
            }
            "accept_server" | "remove_server" | "switch_server" | "trust_server_tool"
            | "stop_server" => self.change_server(action, arguments),
            "stop_sign_in" => {
                self.stop_signing();
                Ok(Value::Null)
            }
            "test" => self.start_test(),
            "choose_model" => {
                let id = text(arguments, "model")?;
                let helper = arguments["helper"].as_bool().unwrap_or(false);
                let found = self.models.iter().find(|model| model.id == id);
                let model = found.map(|model| Model {
                    id: model.id.clone(),
                    name: model.name.clone(),
                    capabilities: model.capabilities.clone(),
                    price: None,
                });
                if model.is_none() && !(helper && id.is_empty()) {
                    return Err("there is no such model".to_owned());
                }
                self.change_provider(|provider| {
                    if helper {
                        provider.helper = model;
                    } else {
                        provider.model = model;
                    }
                })
            }
            "set_price" => {
                let price = read(arguments)?;
                self.change_provider(|provider| {
                    if let Some(model) = &mut provider.model {
                        model.price = Some(price);
                    }
                })
            }
            "accept" => {
                let address = self.settings.address().map(str::to_owned);
                self.change_provider(|provider| provider.agreed = address)
            }
            "revoke" => {
                self.stop();
                self.change_provider(|provider| provider.agreed = None)
            }
            "set_sending" => {
                let (pictures, media) = (flag(arguments, "pictures")?, flag(arguments, "media")?);
                let before = (self.settings.pictures, self.settings.media);
                let tools_change = (pictures, media) != before;
                self.change_settings(|settings| {
                    (settings.pictures, settings.media) = (pictures, media);
                })?;
                // The agent gets other tools with the next turn.
                self.outdated |= tools_change;
                Ok(Value::Null)
            }
            "set_reviews" => {
                let on = flag(arguments, "on")?;
                self.change_settings(|settings| settings.reviews = on)?;
                Ok(Value::Null)
            }
            "set_limit" => {
                let cents = arguments["cents"]
                    .as_u64()
                    .and_then(|c| u32::try_from(c).ok());
                self.change_settings(|settings| settings.cents = cents.filter(|cents| *cents > 0))?;
                Ok(Value::Null)
            }
            "set_versions" => {
                let on = flag(arguments, "on")?;
                self.change_settings(|settings| settings.versions = on)?;
                self.outdated = true;
                Ok(Value::Null)
            }
            "set_mode" => {
                let mode: Mode = read(&arguments["mode"])?;
                self.change_settings(|settings| settings.mode = mode)?;
                Ok(Value::Null)
            }
            "sent" => Ok(json!({ "requests": self.gate.sent() })),
            // ---- an agent the user already has
            #[cfg(feature = "connect")]
            "find_agents" => Ok(outside::list(&reframe_acp::Places::of_this_computer())),
            #[cfg(feature = "connect")]
            "choose_agent" => {
                self.refuse_while_working()?;
                let choice = Choice {
                    id: text(arguments, "id")?.to_owned(),
                    command: arguments["command"].as_str().map(str::to_owned),
                    agreed: false,
                };
                // Says now what is missing, not with the first message.
                let places = reframe_acp::Places::of_this_computer();
                let (name, command) = outside::command(&choice, &places)?;
                self.close_agent();
                self.change_settings(|settings| settings.outside = Some(choice))?;
                Ok(json!({ "name": name, "command": command.to_string() }))
            }
            #[cfg(feature = "connect")]
            "agree_agent" => {
                self.change_settings(|settings| {
                    if let Some(choice) = &mut settings.outside {
                        choice.agreed = true;
                    }
                })?;
                Ok(Value::Null)
            }
            #[cfg(feature = "connect")]
            "leave_agent" => {
                self.refuse_while_working()?;
                self.close_agent();
                self.change_settings(|settings| settings.outside = None)?;
                Ok(Value::Null)
            }
            #[cfg(feature = "connect")]
            "set_agent_option" => {
                let outside = self.outside.as_ref().ok_or("the agent does not run")?;
                outside.set(text(arguments, "id")?, text(arguments, "value")?);
                Ok(Value::Null)
            }
            // ---- other programs
            #[cfg(feature = "connect")]
            "connect" => {
                let on = flag(arguments, "on")?;
                self.change_settings(|settings| settings.connect = on)?;
                self.connection
                    .set(on, &mut self.desk, self.folder.as_deref(), &self.makers_out);
                Ok(Value::Null)
            }
            #[cfg(feature = "connect")]
            "renew_token" => {
                let folder = self.folder.clone().ok_or("there is no settings folder")?;
                self.connection
                    .renew(&mut self.desk, &folder, &self.makers_out);
                self.settings_changed = true;
                Ok(Value::Null)
            }
            // ---- conversation
            "find" => Ok(json!({ "things": things::find(state, text(arguments, "text")?) })),
            "send" => {
                let message = read(arguments)?;
                self.send(state, message)
            }
            "stop" => {
                self.stop();
                Ok(Value::Null)
            }
            "change_waiting" => {
                let (id, words) = (number(arguments, "id")?, text(arguments, "text")?);
                #[allow(unused_mut)]
                let mut changed = self
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.change(id, words));
                #[cfg(feature = "connect")]
                if let Some(outside) = &mut self.outside {
                    changed |= outside.change(id, words);
                }
                if changed && let Some(known) = self.texts.iter_mut().find(|(at, ..)| *at == id) {
                    words.clone_into(&mut known.1);
                }
                self.status_changed = true;
                Ok(json!({ "changed": changed }))
            }
            "take_back" => {
                let id = number(arguments, "id")?;
                #[allow(unused_mut)]
                let mut taken = self.agent.as_ref().is_some_and(|agent| agent.take_back(id));
                #[cfg(feature = "connect")]
                if let Some(outside) = &mut self.outside {
                    taken |= outside.take_back(id);
                }
                if taken {
                    self.texts.retain(|(at, ..)| *at != id);
                }
                self.status_changed = true;
                Ok(json!({ "taken": taken }))
            }
            "answer" => {
                let id = number(arguments, "ask")?;
                #[cfg(feature = "connect")]
                if Outside::asked(id) {
                    let given = text(arguments, "text")?;
                    let outside = self.outside.as_mut().ok_or("the agent is gone")?;
                    outside.answer(id, given)?;
                    self.chat.answered(id, given);
                    self.status_changed = true;
                    return Ok(Value::Null);
                }
                let (answer, given) = match arguments["decision"].as_str() {
                    // Yes, but not to all of it.
                    Some("once")
                        if arguments["without"]
                            .as_array()
                            .is_some_and(|own| !own.is_empty()) =>
                    {
                        let without: Vec<usize> = read(&arguments["without"])?;
                        (Answer::Without(without), "once".to_owned())
                    }
                    Some(decision) => {
                        let known: Decision = read(&arguments["decision"])?;
                        (Answer::Decision(known), decision.to_owned())
                    }
                    None => {
                        let words = text(arguments, "text")?.to_owned();
                        (Answer::Text(words.clone()), words)
                    }
                };
                let answered = self.desk.answer(id, answer, state);
                answered.map_err(|error| error.message)?;
                self.chat.answered(id, &given);
                self.status_changed = true;
                Ok(Value::Null)
            }
            "details" => {
                let index = usize::try_from(number(arguments, "index")?).unwrap_or(usize::MAX);
                self.chat
                    .details(index)
                    .ok_or_else(|| "there is no such step".to_owned())
            }
            "changes" => {
                let clips = changed_clips(state, text(arguments, "turn")?);
                Ok(json!({ "clips": clips }))
            }
            "exported_file" => {
                let index = usize::try_from(number(arguments, "index")?).unwrap_or(usize::MAX);
                let exported = self.chat.exported(index);
                let file = exported
                    .zip(state.folder())
                    .and_then(|(exported, root)| export::exported_file(root, exported));
                let file = file.ok_or("this export is not there any more")?;
                let folder = file.parent().unwrap_or(&file);
                Ok(json!({ "file": file, "folder": folder }))
            }
            "undo_turn" => {
                let undone = state.undo_turn(text(arguments, "turn")?);
                let steps = undone.map_err(|error| error.to_string())?;
                self.marked.clear();
                self.status_changed = true;
                Ok(json!({ "steps": steps }))
            }
            "compare" => {
                let turn = arguments["turn"].as_str();
                let version = turn.and_then(|turn| {
                    let mut versions = state.versions().into_iter();
                    versions.rfind(|version| version.turn == turn)
                });
                if turn.is_some() && version.is_none() {
                    return Err("the version before this turn is not there any more".to_owned());
                }
                let shown = state.look_at_version(version.as_ref().map(|v| v.id.as_str()));
                shown.map_err(|error| error.to_string())?;
                self.looking = None;
                self.comparing = version.is_some();
                self.status_changed = true;
                Ok(Value::Null)
            }
            // ---- helpers
            "helper_chat" => {
                let records = self.helper_records(text(arguments, "helper")?)?;
                let mut chat = Chat::read(&records, &[]);
                if let Some(index) = arguments["details"].as_u64() {
                    let index = usize::try_from(index).unwrap_or(usize::MAX);
                    let details = chat.details(index);
                    return details.ok_or_else(|| "there is no such step".to_owned());
                }
                serde_json::to_value(chat.delta().items).map_err(|error| error.to_string())
            }
            "tell_helper" => {
                let (helper, words) = (text(arguments, "helper")?, text(arguments, "text")?);
                let ready = self.readiness();
                if ready != "ready" {
                    return Err(ready.to_owned());
                }
                self.start_agent()?;
                let helpers = self.helpers.as_ref().ok_or("there are no helpers")?;
                helpers.tell(helper, None, words)?;
                Ok(Value::Null)
            }
            "stop_helper" => {
                let helper = text(arguments, "helper")?;
                let stopped = self.helpers.as_ref().is_some_and(|all| all.stop(helper));
                Ok(json!({ "stopped": stopped }))
            }
            "look_at_draft" => {
                let draft = arguments["draft"].as_u64().map(u32::try_from).transpose();
                let draft = draft.map_err(|_| "there is no such draft")?;
                state
                    .look_at_draft(draft)
                    .map_err(|error| error.to_string())?;
                self.looking = draft;
                self.comparing = false;
                self.status_changed = true;
                Ok(Value::Null)
            }
            "accept_draft" | "discard_draft" => {
                let draft = u32::try_from(number(arguments, "draft")?);
                let draft = draft.map_err(|_| "there is no such draft")?;
                let decided = if action == "accept_draft" {
                    state.accept_draft(draft).map(|receipt| {
                        self.marked = receipt.changes.clips.iter().map(|clip| clip.0).collect();
                    })
                } else {
                    state.discard_draft(draft)
                };
                self.status_changed = true;
                decided.map_err(|error| error.to_string())?;
                self.looking = self.looking.filter(|shown| *shown != draft);
                Ok(Value::Null)
            }
            // Another version than the one that was picked, as long as they are there.
            "choose_version" => {
                self.refuse_while_working()?;
                let draft = u32::try_from(number(arguments, "draft")?);
                let draft = draft.map_err(|_| "there is no such version")?;
                let receipt = state.choose_version(draft).map_err(|e| e.to_string())?;
                self.marked = receipt.changes.clips.iter().map(|clip| clip.0).collect();
                self.status_changed = true;
                Ok(Value::Null)
            }
            // ---- notes about the user's taste
            "keep_note" => {
                let index = usize::try_from(number(arguments, "index")?).unwrap_or(usize::MAX);
                let keep = flag(arguments, "keep")?;
                let proposed = self.chat.proposed(index);
                let (note, everywhere) = proposed.ok_or("this was decided already")?;
                let note = note.to_owned();
                if keep && everywhere {
                    self.change_notes(|notes| notes.add(&note))?;
                } else if keep {
                    let mut notes = state.project().brief.notes.clone();
                    notes.push(note);
                    let change = BriefChange {
                        notes: Some(notes),
                        ..BriefChange::default()
                    };
                    let kept = state.set_brief(change, Who::User);
                    kept.map_err(|error| error.to_string())?;
                }
                self.chat.decided(index, keep);
                Ok(Value::Null)
            }
            "add_note" => {
                let words = text(arguments, "text")?;
                self.change_notes(|notes| notes.add(words))
            }
            "change_note" => {
                let (index, words) = (number(arguments, "index")?, text(arguments, "text")?);
                self.change_notes(|notes| notes.change(place(index), words))
            }
            "switch_note" => {
                let (index, on) = (number(arguments, "index")?, flag(arguments, "on")?);
                self.change_notes(|notes| notes.switch(place(index), on))
            }
            "delete_note" => {
                let index = number(arguments, "index")?;
                self.change_notes(|notes| notes.delete(place(index)))
            }
            "delete_notes" => self.change_notes(|notes| {
                notes.delete_all();
                Ok(())
            }),
            // ---- skills
            "show_skill" => self.skills.show(text(arguments, "id")?),
            "switch_skill" => {
                let on = flag(arguments, "on")?;
                self.skills.switch(text(arguments, "id")?, on)?;
                self.after_skills()
            }
            "trust_skill" => {
                let digest = text(arguments, "digest")?;
                self.skills.trust(text(arguments, "id")?, digest)?;
                self.after_skills()
            }
            "delete_skill" => {
                self.skills.delete(text(arguments, "id")?)?;
                self.after_skills()
            }
            "new_skill" => {
                self.skills.begin();
                self.after_skills()
            }
            "edit_skill" => {
                self.skills.edit(text(arguments, "id")?)?;
                self.after_skills()
            }
            "drop_draft" => {
                self.skills.drop_draft();
                self.after_skills()
            }
            "save_skill" => {
                let replace = arguments["replace"].as_bool().unwrap_or(false);
                let name = self.skills.save(text(arguments, "text")?, replace)?;
                self.after_skills()?;
                Ok(json!({ "name": name }))
            }
            "import_skill" => {
                if let Some(path) = arguments["path"].as_str() {
                    let path = reframe_session::dispatch::path_from_url(path);
                    self.skills.import(&path)?;
                    return self.after_skills();
                }
                let address = text(arguments, "address")?.to_owned();
                self.load_skill("skill-import", move || {
                    let text = fetch_text(&address, MAX_SKILL, &Cancel::new());
                    text.map_err(|error| error.to_string())
                })
            }
            "update_skills" => {
                self.update_skills(true);
                Ok(Value::Null)
            }
            "set_skill_updates" => {
                let on = flag(arguments, "on")?;
                self.change_settings(|settings| settings.skill_updates = on)?;
                self.settings_changed = true;
                if on {
                    self.update_skills(true);
                }
                Ok(Value::Null)
            }
            "draft_skill" => {
                self.refuse_while_working()?;
                if self.readiness() != "ready" {
                    return Err(self.readiness().to_owned());
                }
                let (provider, settings) = self.turn_settings().ok_or("no_model")?;
                self.close_agent();
                let conversation = self.conversation.as_ref();
                let conversation = conversation.filter(|c| !c.records().is_empty());
                let conversation = conversation.ok_or("there is no conversation yet")?.copy();
                self.load_skill("skill-draft", move || {
                    let text = draft(&*provider, &settings, &conversation, &Cancel::new());
                    text.map_err(|error| error.to_string())
                })
            }
            "new_conversation" => {
                self.refuse_while_working()?;
                self.show(None);
                self.chat.start_over();
                Ok(Value::Null)
            }
            "open_conversation" => {
                self.refuse_while_working()?;
                let place = self.place().ok_or("this project is not saved")?;
                let opened = Conversation::open(&place, text(arguments, "id")?);
                self.show(Some(opened.map_err(|error| error.to_string())?));
                Ok(Value::Null)
            }
            "delete_conversation" => {
                self.refuse_while_working()?;
                let place = self.place().ok_or("this project is not saved")?;
                let id = text(arguments, "id")?;
                if id == self.current {
                    self.show(None);
                    self.chat.start_over();
                    self.conversation = None;
                }
                Conversation::delete(&place, id).map_err(|error| error.to_string())?;
                self.list();
                Ok(Value::Null)
            }
            other => Err(format!("there is no action {other:?}")),
        }
    }

    fn change_notes(
        &mut self,
        change: impl FnOnce(&mut Notes) -> Result<(), NoteError>,
    ) -> Outcome {
        change(&mut self.notes).map_err(|error| error.to_string())?;
        if let Some(folder) = &self.folder {
            self.notes.save(folder).map_err(|error| error.to_string())?;
        }
        self.settings_changed = true;
        Ok(Value::Null)
    }

    fn after_skills(&mut self) -> Outcome {
        self.outdated = true;
        self.settings_changed = true;
        Ok(Value::Null)
    }

    fn load_skill(
        &mut self,
        name: &str,
        work: impl FnOnce() -> Result<String, String> + std::marker::Send + 'static,
    ) -> Outcome {
        if self.skills.is_busy() {
            return Err("another skill is being loaded".to_owned());
        }
        self.problem = None;
        self.skills.wait();
        self.settings_changed = true;
        self.on_thread(name, move || Done::Skill(work()));
        Ok(Value::Null)
    }

    /// Loads the collection of community skills that reframe's repository has now. Nothing is sent but
    /// the request.
    fn update_skills(&mut self, asked: bool) {
        if self.skills.is_updating() {
            return;
        }
        if asked {
            self.problem = None;
        }
        self.skills.look_for_newer();
        self.settings_changed = true;
        self.on_thread("skill-update", move || {
            let text = fetch_text(ADDRESS, MAX_BYTES, &Cancel::new());
            Done::Community(asked, text.map_err(|error| error.to_string()))
        });
    }

    fn refuse_while_working(&self) -> Result<(), String> {
        if self.is_working() {
            return Err("stop the agent first".to_owned());
        }
        Ok(())
    }

    /// Everything a helper did. It can be read without a provider.
    fn helper_records(&self, name: &str) -> Result<Vec<Record>, String> {
        if let Some(helpers) = &self.helpers {
            return Ok(helpers.records(name));
        }
        let place = self.helpers_place(&self.current);
        let place = place.ok_or("this conversation is not saved")?;
        let mut all = Helper::load(&place).into_iter();
        let known = all.find(|helper| helper.name == name);
        let id = known.and_then(|helper| helper.conversation);
        let id = id.ok_or("there is no such helper")?;
        Conversation::peek(&place, &id).map_err(|error| error.to_string())
    }

    fn stop(&mut self) {
        if let Some(agent) = &self.agent {
            agent.stop();
        }
        #[cfg(feature = "connect")]
        if let Some(outside) = &self.outside {
            outside.stop();
        }
        // Also those the user asked something, which work for no turn.
        if let Some(helpers) = &self.helpers {
            helpers.stop_all();
        }
        self.status_changed = true;
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.stop_signing();
    }
}
