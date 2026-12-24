//! Runs helpers: some at a time, each on a thread, and every step on disk.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::definition::{Budget, Definition, Roster, Which};
use super::saved::{Helper, State};
use super::tool::Reporting;
use crate::conversation::{Conversation, Outcome, Record, sum};
use crate::engine::{Engine, Event, Mailbox, Message, Note, Settings, SharedProvider, Tools};
use crate::model::{Cancel, Usage};
use crate::prompt;

/// How often a helper is reminded to report.
const REMINDERS: u32 = 2;
/// For the report of a helper whose budget ran out.
const LAST_ROUNDS: u32 = 2;
const LAST_TIME: Duration = Duration::from_secs(90);
const LAST_TOKENS: u64 = 60_000;
/// From this part of a limit on, it is told to come to an end.
const NEARLY: f64 = 0.75;
const MAX_TASK: usize = 20_000;

/// How many helpers there may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub at_once: usize,
    /// In one turn of the main agent.
    pub in_a_turn: usize,
}

impl Room {
    pub const DESKTOP: Room = Room {
        at_once: 3,
        in_a_turn: 12,
    };
    /// Phones end apps that take too much memory. The results are the same, only later.
    pub const PHONE: Room = Room {
        at_once: 1,
        in_a_turn: 12,
    };
}

/// The models helpers work with.
#[derive(Clone)]
pub struct Staff {
    /// Share it with the main agent: a [`crate::model::Paced`].
    pub provider: SharedProvider,
    pub main: Settings,
    /// The user's choice for helpers.
    pub helper: Option<Settings>,
}

/// Gives a helper its tools.
pub trait Workshop: Send + Sync {
    /// The name of `helper` is what the user reads when it asks for something. What the definition
    /// wants is only a wish: a helper never gets more than the agent it works for. `sees`: its
    /// model reads pictures.
    ///
    /// # Errors
    /// In words for the main agent.
    fn tools(
        &self,
        helper: &Helper,
        definition: &Definition,
        sees: bool,
    ) -> Result<Box<dyn Tools>, String>;

    /// The draft that the helper called `name` was given.
    fn draft(&self, _name: &str) -> Option<u32> {
        None
    }

    /// Whether there is enough to do for it. A helper that is started for little costs more than it
    /// saves.
    ///
    /// # Errors
    /// In words for the main agent, which does the work itself then.
    fn is_worth_it(&self, _: &Definition) -> Result<(), String> {
        Ok(())
    }

    /// Holds what a helper reports against what is really there.
    ///
    /// # Errors
    /// In words for the helper, which corrects itself.
    fn check(&self, _result: &Value) -> Result<(), String> {
        Ok(())
    }
}

type OnChange = Arc<dyn Fn(&Helper) + Send + Sync>;

struct Entry {
    helper: Helper,
    cancel: Cancel,
    /// What was said to it and not heard yet.
    mail: VecDeque<String>,
    /// Only when nothing is saved: its conversation between two tasks.
    kept: Option<Conversation>,
    /// What it used for turns before this one.
    before: (Usage, Option<u64>),
    /// Its turn is over, so the next one hears what became of it.
    late: bool,
}

/// A result nobody took yet.
struct News {
    turn: Option<String>,
    note: Note,
}

struct Inner {
    staff: Staff,
    entries: BTreeMap<String, Entry>,
    queue: VecDeque<String>,
    running: usize,
    news: Vec<News>,
}

struct Shared {
    /// Held from a change of state until it is saved and told, so that an older one never comes
    /// after a newer one. Taken before `inner`.
    changes: Mutex<()>,
    inner: Mutex<Inner>,
    changed: Condvar,
    roster: Roster,
    workshop: Arc<dyn Workshop>,
    room: Room,
    place: Option<PathBuf>,
    on_change: OnChange,
}

/// The helpers of one conversation. Clones share them.
#[derive(Clone)]
pub struct Helpers {
    shared: Arc<Shared>,
}

impl Helpers {
    /// `place` is [`Conversation::helpers_folder`]; without it nothing outlives the program.
    /// `on_change` is called from many threads, one change after the other. It may look at the
    /// helpers, but not start, stop or ask one.
    pub fn new(
        staff: Staff,
        roster: Roster,
        workshop: impl Workshop + 'static,
        room: Room,
        place: Option<PathBuf>,
        on_change: impl Fn(&Helper) + Send + Sync + 'static,
    ) -> Helpers {
        let saved = place.as_deref().map(Helper::load).unwrap_or_default();
        let entry = |helper: Helper| {
            let entry = Entry {
                cancel: Cancel::new(),
                mail: VecDeque::new(),
                kept: None,
                before: (helper.usage, helper.cost),
                late: false,
                helper,
            };
            (entry.helper.name.clone(), entry)
        };
        Helpers {
            shared: Arc::new(Shared {
                changes: Mutex::new(()),
                inner: Mutex::new(Inner {
                    staff,
                    entries: saved.into_iter().map(entry).collect(),
                    queue: VecDeque::new(),
                    running: 0,
                    news: Vec::new(),
                }),
                changed: Condvar::new(),
                roster,
                workshop: Arc::new(workshop),
                room,
                place,
                on_change: Arc::new(on_change),
            }),
        }
    }

    pub fn roster(&self) -> &Roster {
        &self.shared.roster
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn changes(&self) -> MutexGuard<'_, ()> {
        let changes = self.shared.changes.lock();
        changes.unwrap_or_else(PoisonError::into_inner)
    }

    /// Other models, from the next task on.
    pub fn change_staff(&self, staff: Staff) {
        self.inner().staff = staff;
    }

    /// All of them, oldest first.
    pub fn list(&self) -> Vec<Helper> {
        let mut all: Vec<Helper> = self
            .inner()
            .entries
            .values()
            .map(|entry| entry.helper.clone())
            .collect();
        let number = |helper: &Helper| {
            helper
                .name
                .rsplit('-')
                .next()
                .and_then(|n| n.parse::<u64>().ok())
        };
        all.sort_by_key(|helper| (number(helper), helper.name.clone()));
        all
    }

    /// Everything a helper did, for the user to read.
    pub fn records(&self, name: &str) -> Vec<Record> {
        let inner = self.inner();
        let Some(entry) = inner.entries.get(name) else {
            return Vec::new();
        };
        if let Some(kept) = &entry.kept {
            return kept.records().to_vec();
        }
        let place = self
            .shared
            .place
            .as_deref()
            .zip(entry.helper.conversation.as_deref());
        place
            .and_then(|(place, id)| Conversation::peek(place, id).ok())
            .unwrap_or_default()
    }

    /// Starts one for `turn`. Returns its name.
    ///
    /// # Errors
    /// In words for the main agent.
    pub fn start(&self, turn: &str, agent: &str, task: &str) -> Result<String, String> {
        let known = || {
            self.roster()
                .all()
                .iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let definition = self.roster().get(agent);
        let definition = definition
            .ok_or_else(|| format!("there is no helper {agent:?}; there are: {}", known()))?;
        fits(task)?;
        self.shared.workshop.is_worth_it(definition)?;
        let changes = self.changes();
        let mut inner = self.inner();
        let of_turn = |entry: &&Entry| entry.helper.turn.as_deref() == Some(turn);
        if inner.entries.values().filter(of_turn).count() >= self.shared.room.in_a_turn {
            let most = self.shared.room.in_a_turn;
            return Err(format!(
                "{most} helpers are the most for one request; do the rest yourself"
            ));
        }
        let same = inner.entries.values().filter(of_turn);
        let same = same.filter(|entry| entry.helper.agent == agent).count();
        let most = usize::try_from(definition.at_most).unwrap_or(usize::MAX);
        if most > 0 && same >= most {
            return Err(format!(
                "{agent} is called at most {most} times for one request; finish with what you know"
            ));
        }
        // Numbers go on over all kinds, so that the user never mixes two up.
        let last = inner
            .entries
            .keys()
            .filter_map(|name| name.rsplit('-').next()?.parse::<u64>().ok())
            .max();
        let name = format!("{agent}-{}", last.unwrap_or(0) + 1);
        let helper = Helper {
            name: name.clone(),
            agent: agent.to_owned(),
            turn: Some(turn.to_owned()),
            task: String::new(),
            state: State::Stopped,
            reason: None,
            result: None,
            partial: false,
            usage: Usage::default(),
            cost: None,
            draft: None,
            conversation: None,
        };
        let entry = Entry {
            helper,
            cancel: Cancel::new(),
            mail: VecDeque::new(),
            kept: None,
            before: (Usage::default(), None),
            late: false,
        };
        inner.entries.insert(name.clone(), entry);
        self.enqueue(inner, &name, Some(turn), task);
        drop(changes);
        self.pump();
        Ok(name)
    }

    /// Says something to a helper. One that works hears it soon; one that is done begins again with
    /// all it knows. `turn` is the main agent's; the user has none.
    ///
    /// # Errors
    /// In words, when there is no such helper.
    pub fn tell(&self, name: &str, turn: Option<&str>, text: &str) -> Result<(), String> {
        fits(text)?;
        let changes = self.changes();
        let mut inner = self.inner();
        let entry = inner
            .entries
            .get_mut(name)
            .ok_or_else(|| format!("there is no helper {name:?}"))?;
        if self.roster().get(&entry.helper.agent).is_none() {
            return Err(format!(
                "the helper {} is not there any more",
                entry.helper.agent
            ));
        }
        if entry.helper.state.is_over() {
            self.enqueue(inner, name, turn, text);
            drop(changes);
            self.pump();
        } else {
            entry.mail.push_back(text.to_owned());
        }
        Ok(())
    }

    /// The caller holds `changes`, and lets go of it before [`Helpers::pump`].
    fn enqueue(
        &self,
        mut inner: MutexGuard<'_, Inner>,
        name: &str,
        turn: Option<&str>,
        task: &str,
    ) {
        if let Some(entry) = inner.entries.get_mut(name) {
            entry.cancel = Cancel::new();
            entry.before = (entry.helper.usage, entry.helper.cost);
            entry.late = false;
            entry.helper = Helper {
                turn: turn.map(str::to_owned),
                task: task.to_owned(),
                state: State::Queued,
                reason: None,
                result: None,
                partial: false,
                ..entry.helper.clone()
            };
            let helper = entry.helper.clone();
            inner.queue.push_back(name.to_owned());
            drop(inner);
            self.tell_everybody(&helper);
        }
    }

    /// The caller holds `changes`.
    fn tell_everybody(&self, helper: &Helper) {
        if let Some(place) = &self.shared.place {
            // A state that is not on disk shows as an earlier one after a restart, which is no harm.
            let _ = helper.save(place);
        }
        (self.shared.on_change)(helper);
    }

    /// Lets the next ones begin while there is room.
    fn pump(&self) {
        loop {
            let mut inner = self.inner();
            if inner.running >= self.shared.room.at_once {
                return;
            }
            let Some(name) = inner.queue.pop_front() else {
                return;
            };
            inner.running += 1;
            drop(inner);
            let (theirs, helper) = (self.clone(), name.clone());
            let thread = std::thread::Builder::new().name("helper".to_owned());
            let spawned = thread.spawn(move || {
                let end = theirs.work(&helper);
                theirs.over(&helper, end);
            });
            if spawned.is_err() {
                self.over(&name, End::failed("the system has no room for it"));
            }
        }
    }

    /// Stops one. What it did stays, and it can be asked again.
    pub fn stop(&self, name: &str) -> bool {
        let mut inner = self.inner();
        let queued = inner.queue.iter().position(|waiting| waiting == name);
        let Some(entry) = inner
            .entries
            .get(name)
            .filter(|entry| !entry.helper.state.is_over())
        else {
            return false;
        };
        let cancel = entry.cancel.clone();
        if let Some(at) = queued {
            inner.queue.remove(at);
            drop(inner);
            self.settle(name, End::stopped());
        } else {
            drop(inner);
            cancel.cancel();
        }
        true
    }

    /// Stops all of them.
    pub fn stop_all(&self) {
        let names: Vec<String> = self.inner().entries.keys().cloned().collect();
        for name in names {
            self.stop(&name);
        }
    }

    /// The turn is over: stops who still works for it. What became of them the next turn hears.
    pub(super) fn end_turn(&self, turn: &str) {
        let mut inner = self.inner();
        for news in &mut inner.news {
            news.turn.take_if(|of| of == turn);
        }
        let mut names = Vec::new();
        for entry in inner.entries.values_mut() {
            if entry.helper.turn.as_deref() == Some(turn) && !entry.helper.state.is_over() {
                entry.late = true;
                names.push(entry.helper.name.clone());
            }
        }
        drop(inner);
        for name in names {
            self.stop(&name);
        }
    }

    /// The user was asked something by these helpers, and by no others. The owner of the project
    /// knows that.
    pub fn waiting_for_user(&self, names: &[String]) {
        let next = |helper: &Helper| match (helper.state, names.contains(&helper.name)) {
            (State::Running, true) => Some(State::Waiting),
            (State::Waiting, false) => Some(State::Running),
            _ => None,
        };
        // Asked many times a second, and mostly nothing is new.
        if !self
            .inner()
            .entries
            .values()
            .any(|entry| next(&entry.helper).is_some())
        {
            return;
        }
        let _changes = self.changes();
        let mut inner = self.inner();
        let mut changed = Vec::new();
        for entry in inner.entries.values_mut() {
            if let Some(state) = next(&entry.helper) {
                entry.helper.state = state;
                changed.push(entry.helper.clone());
            }
        }
        drop(inner);
        for helper in changed {
            self.tell_everybody(&helper);
        }
    }

    /// What the helpers of a turn used in it.
    pub(super) fn used(&self, turn: &str) -> (Usage, Option<u64>) {
        let inner = self.inner();
        let of_turn = |entry: &&Entry| entry.helper.turn.as_deref() == Some(turn);
        let mut all = (Usage::default(), None);
        for entry in inner.entries.values().filter(of_turn) {
            let (usage, cost) = entry.spent();
            all.0 = sum(all.0, usage);
            all.1 = add(all.1, cost);
        }
        all
    }

    /// Results for `turn`. `None`: nobody works for it any more and everything was handed over.
    pub(super) fn news(&self, turn: &str, wait: Duration) -> Option<Vec<Note>> {
        let end = Instant::now() + wait;
        let mut inner = self.inner();
        loop {
            let of_turn = |news: &News| news.turn.as_deref().is_none_or(|of| of == turn);
            let (ready, rest) = std::mem::take(&mut inner.news)
                .into_iter()
                .partition(of_turn);
            inner.news = rest;
            let ready: Vec<News> = ready;
            if !ready.is_empty() {
                return Some(ready.into_iter().map(|news| news.note).collect());
            }
            let works = |entry: &Entry| {
                entry.helper.turn.as_deref() == Some(turn) && !entry.helper.state.is_over()
            };
            if !inner.entries.values().any(works) {
                return None;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Some(Vec::new());
            }
            let woken = self.shared.changed.wait_timeout(inner, left);
            inner = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    // ------------------------------------------------------------ one helper at work

    fn over(&self, name: &str, end: End) {
        self.settle(name, end);
        self.inner().running -= 1;
        self.pump();
    }

    /// Writes the end down, and then tells the main agent: what it hears of is on disk.
    fn settle(&self, name: &str, end: End) {
        let _changes = self.changes();
        let Some(mut helper) = self
            .inner()
            .entries
            .get(name)
            .map(|entry| entry.helper.clone())
        else {
            return;
        };
        helper.state = end.state;
        helper.reason = end.reason;
        helper.result = end.result;
        helper.partial = end.partial;
        helper.draft = end.draft.or(helper.draft);
        self.tell_everybody(&helper);

        let mut inner = self.inner();
        let Some(entry) = inner.entries.get_mut(name) else {
            return;
        };
        entry.helper = helper.clone();
        entry.kept = end.kept;
        // Said when it was about to finish.
        let unheard: Vec<String> = entry.mail.drain(..).collect();
        let (usage, cost) = entry.spent();
        let turn = helper.turn.clone().filter(|_| !entry.late);
        let note = Note {
            text: told(&helper),
            usage,
            cost,
        };
        let again = !unheard.is_empty() && helper.state != State::Stopped;
        inner.news.push(News {
            turn: turn.clone(),
            note,
        });
        if again {
            self.enqueue(inner, name, turn.as_deref(), &unheard.join("\n\n"));
        } else {
            drop(inner);
        }
        self.shared.changed.notify_all();
    }

    fn work(&self, name: &str) -> End {
        let changes = self.changes();
        let mut inner = self.inner();
        let staff = inner.staff.clone();
        let Some(entry) = inner.entries.get_mut(name) else {
            return End::stopped();
        };
        let Some(definition) = self.roster().get(&entry.helper.agent) else {
            return End::failed("its definition is gone");
        };
        entry.helper.state = State::Running;
        let (task, cancel, kept) = (
            entry.helper.task.clone(),
            entry.cancel.clone(),
            entry.kept.take(),
        );
        let place = self.shared.place.as_deref();
        let conversation = match (kept, place, &entry.helper.conversation) {
            (Some(kept), _, _) => Ok(kept),
            (None, Some(place), Some(id)) => Conversation::open(place, id),
            (None, Some(place), None) => Conversation::create(place),
            (None, None, _) => Ok(Conversation::unsaved()),
        };
        let mut conversation = match conversation {
            Ok(conversation) => conversation,
            Err(error) => return End::failed(&error.to_string()),
        };
        if place.is_some() {
            entry.helper.conversation = Some(conversation.id().to_owned());
        }
        let helper = entry.helper.clone();
        drop(inner);
        self.tell_everybody(&helper);
        drop(changes);

        let settings = settings(&staff, definition);
        let sees = settings.capabilities.images;
        let tools = match self.shared.workshop.tools(&helper, definition, sees) {
            Ok(tools) => Reporting::new(tools, definition, Arc::clone(&self.shared.workshop)),
            Err(reason) => return End::failed(&reason),
        };
        let run = Run {
            helpers: self,
            name,
            provider: &staff.provider,
            settings,
            budget: definition.budget,
            cancel: &cancel,
        };
        let mut end = run.carry_out(&mut conversation, tools, task);
        end.draft = self.shared.workshop.draft(name);
        if place.is_none() {
            end.kept = Some(conversation);
        }
        end
    }

    fn note_usage(&self, name: &str, usage: Usage, cost: Option<u64>) {
        if let Some(entry) = self.inner().entries.get_mut(name) {
            entry.helper.usage = usage;
            entry.helper.cost = cost;
        }
    }

    fn heard(&self, name: &str) -> Vec<Message> {
        let mut inner = self.inner();
        let mail = inner
            .entries
            .get_mut(name)
            .map(|entry| std::mem::take(&mut entry.mail));
        mail.unwrap_or_default()
            .into_iter()
            .map(Message::new)
            .collect()
    }
}

impl Entry {
    /// For the present task.
    fn spent(&self) -> (Usage, Option<u64>) {
        let (now, before) = (self.helper.usage, self.before.0);
        let usage = Usage {
            input: now.input - before.input,
            cached_input: now.cached_input - before.cached_input,
            cache_write: now.cache_write - before.cache_write,
            output: now.output - before.output,
        };
        let cost = self
            .helper
            .cost
            .map(|cost| cost - self.before.1.unwrap_or(0));
        (usage, cost)
    }
}

pub(super) fn add(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    }
}

fn fits(task: &str) -> Result<(), String> {
    if task.trim().is_empty() || task.len() > MAX_TASK {
        return Err(format!("a task has 1 to {MAX_TASK} letters"));
    }
    Ok(())
}

fn settings(staff: &Staff, definition: &Definition) -> Settings {
    let chosen = match definition.model {
        Which::Helper => staff.helper.as_ref(),
        Which::Main => None,
    };
    let mut settings = chosen.unwrap_or(&staff.main).clone();
    let rights = if definition.drafts {
        prompt::HELPER_DRAFTS
    } else {
        prompt::HELPER_READS
    };
    settings.system = format!("{}{rights}\n\n{}", prompt::HELPER, definition.instructions);
    settings.proposes = false;
    settings.limits.rounds = definition.budget.rounds;
    settings.limits.time = definition.budget.time();
    settings.limits.tokens = definition.budget.tokens;
    // One helper cannot spend more than the whole turn may.
    settings.limits.cost = staff.main.limits.cost;
    settings
}

/// What the main agent reads about it. A helper reads what others wrote, so its words are no more
/// to be trusted than theirs.
fn told(helper: &Helper) -> String {
    let name = &helper.name;
    let state = match helper.state {
        State::Done if helper.partial => "ran out of budget; this is what it had",
        State::Done => "done",
        State::Stopped => "was stopped",
        _ => "failed",
    };
    let mut text = format!("<helper name=\"{name}\">\n{state}");
    if let Some(reason) = &helper.reason {
        text.push_str(": ");
        text.push_str(reason);
    }
    if let Some(result) = &helper.result {
        // Inside of JSON this is the same letter.
        let inside = result.to_string().replace('<', "\\u003c");
        text.push_str(&format!(
            "\n<from_the_project>\n{inside}\n</from_the_project>"
        ));
    }
    if let Some(draft) = helper.draft {
        text.push_str(&format!(
            "\nIf it changed something, that is in draft {draft} and not in the project. Look at it with `draft`, then apply, keep or discard it."
        ));
    }
    text.push_str("\n</helper>");
    text
}

struct End {
    state: State,
    reason: Option<String>,
    result: Option<Value>,
    partial: bool,
    kept: Option<Conversation>,
    draft: Option<u32>,
}

impl End {
    fn new(state: State, reason: Option<&str>) -> End {
        End {
            state,
            reason: reason.map(str::to_owned),
            result: None,
            partial: false,
            kept: None,
            draft: None,
        }
    }

    fn failed(reason: &str) -> End {
        End::new(State::Failed, Some(reason))
    }

    fn stopped() -> End {
        End::new(State::Stopped, None)
    }

    fn done(result: Value, partial: bool) -> End {
        End {
            result: Some(result),
            partial,
            ..End::new(State::Done, None)
        }
    }
}

/// One task of one helper.
struct Run<'a> {
    helpers: &'a Helpers,
    name: &'a str,
    provider: &'a SharedProvider,
    settings: Settings,
    budget: Budget,
    cancel: &'a Cancel,
}

impl Run<'_> {
    fn carry_out(mut self, conversation: &mut Conversation, tools: Reporting, task: String) -> End {
        let begun = Instant::now();
        let mut message = task;
        for _ in 0..=REMINDERS {
            let outcome = self.turn(conversation, &tools, std::mem::take(&mut message), begun);
            if let Some(result) = tools.take() {
                return End::done(result, false);
            }
            match outcome {
                Outcome::Finished => prompt::REPORT.clone_into(&mut message),
                Outcome::Stopped => return End::stopped(),
                Outcome::Limit(_) => return self.last_words(conversation, tools, begun),
                Outcome::Failed { message, .. } => return End::failed(&message),
            }
        }
        End::failed("it never gave a result")
    }

    /// The budget ran out: only reporting is left.
    fn last_words(
        mut self,
        conversation: &mut Conversation,
        tools: Reporting,
        begun: Instant,
    ) -> End {
        let tools = tools.only_report();
        let limits = &mut self.settings.limits;
        (limits.rounds, limits.time, limits.tokens) = (LAST_ROUNDS, LAST_TIME, LAST_TOKENS);
        let outcome = self.turn(
            conversation,
            &tools,
            prompt::OUT_OF_BUDGET.to_owned(),
            begun,
        );
        match (tools.take(), outcome) {
            (Some(result), _) => End::done(result, true),
            (None, Outcome::Stopped) => End::stopped(),
            _ => End::failed("its budget ran out before it had a result"),
        }
    }

    fn turn(
        &mut self,
        conversation: &mut Conversation,
        tools: &Reporting,
        message: String,
        begun: Instant,
    ) -> Outcome {
        let (usage, cost) = conversation.used();
        let mail = Mail {
            run: self,
            begun,
            seen: Mutex::new((0, 0, tools.is_last())),
        };
        let (helpers, name) = (self.helpers, self.name);
        Engine {
            provider: &**self.provider,
            tools,
            settings: &self.settings,
            mailbox: &mail,
            cancel: self.cancel,
            on_event: &mut |event| {
                if let Event::Used {
                    usage: more,
                    cost: price,
                } = event
                {
                    helpers.note_usage(name, sum(usage, more), add(cost, price));
                    let mut seen = mail.seen.lock().unwrap_or_else(PoisonError::into_inner);
                    seen.0 += 1;
                    seen.1 = more.input.saturating_sub(more.cached_input) + more.output;
                }
            },
        }
        .run(conversation, Message::new(message))
    }
}

/// What a helper hears while it works: what was said to it, and once that it has to come to an end.
struct Mail<'a> {
    run: &'a Run<'a>,
    begun: Instant,
    /// Answers so far, tokens so far, and whether it was warned.
    seen: Mutex<(u32, u64, bool)>,
}

impl Mailbox for Mail<'_> {
    fn take(&self) -> Vec<Message> {
        let mut heard = self.run.helpers.heard(self.run.name);
        let budget = self.run.budget;
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let near = f64::from(seen.0) >= f64::from(budget.rounds) * NEARLY
            || seen.1 as f64 >= budget.tokens as f64 * NEARLY
            || self.begun.elapsed().as_secs_f64() >= budget.time().as_secs_f64() * NEARLY;
        if near && !seen.2 {
            seen.2 = true;
            heard.push(Message::new(prompt::NEARLY_OUT));
        }
        heard
    }
}
