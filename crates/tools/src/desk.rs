//! Where agents and the open project meet. A project belongs to one thread, the interface's for
//! example, and agents run on others. They hand their calls in through a [`Caller`] and wait; the
//! owner of the project calls [`Desk::serve`] whenever it is woken, and shows the user what
//! [`Desk::questions`] holds.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use reframe_core::Made;
use reframe_media::CancelToken;
use reframe_session::downloads::Offer;
use reframe_session::error::AppError;
use reframe_session::remake::{Landed, Landing, Site, Source, Want};
use reframe_session::state::EditorState;
use serde_json::Value;

use crate::error::{Code, Result, ToolError};
use crate::policy::{Approval, Decision, Mode, Outside, Policy, Step};
use crate::{Effect, Footage, Job, Part, Question, Reply, Started, versions};

/// An edit is saved when nothing happened for so long.
const QUIET: Duration = Duration::from_millis(500);
/// For a question the owner of the project answers at once.
const PATIENCE: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(50);
const MAX_TURNS: usize = 200;

/// Wakes the owner of the desk so that it serves.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The turn a call belongs to, as the caller names it. The first call with a name begins it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub name: String,
    /// What the user asked for.
    pub label: String,
}

enum Order {
    Call {
        seat: u64,
        turn: Turn,
        tool: String,
        arguments: Value,
        cancel: CancelToken,
        answer: Sender<Result<Reply>>,
    },
    /// A helper takes a seat, given by the agent at `parent`.
    Join {
        seat: u64,
        parent: u64,
        agent: String,
        tools: Vec<String>,
        effect: Effect,
        /// It works in a draft and not in the project: what for, and who wants to know its number.
        draft: Option<(String, Sender<Result<u32>>)>,
    },
    Footage {
        answer: Sender<Footage>,
    },
    /// What of the project a model that makes pictures would be given.
    Source {
        seat: u64,
        want: Want,
        site: Site,
        answer: Sender<Result<Source>>,
    },
    /// The pictures it made.
    Land {
        seat: u64,
        turn: Turn,
        answers: Box<Answers>,
        answer: Sender<Result<Landed>>,
    },
    /// Something from outside: a call to allow, or a file it brought.
    Outside {
        seat: u64,
        turn: Turn,
        what: FromOutside,
        cancel: CancelToken,
        answer: Sender<Result<Reply>>,
    },
    EndTurn {
        seat: u64,
        name: String,
    },
    Leave {
        seat: u64,
    },
    /// A tool found out in the background that a model is missing.
    Lacks {
        call: Handed,
        error: ToolError,
    },
}

/// Pictures that came back, to be taken in as one step.
#[derive(Debug, Clone, PartialEq)]
pub struct Answers {
    /// With their sizes in pixels.
    pub files: Vec<(PathBuf, [u32; 2])>,
    pub made: Made,
    pub landing: Landing,
}

enum FromOutside {
    Call(Outside),
    File(PathBuf, Option<Made>),
}

/// One agent at the desk, with its own permissions.
struct Seat {
    agent: String,
    policy: Policy,
    /// Who it works for. It goes by the mode of that agent, and has nothing to do without it.
    parent: Option<u64>,
    /// Where it works, when that is not the project itself.
    draft: Option<u32>,
    /// The caller's name of its turn, and the session's.
    turn: Option<(String, String)>,
}

/// A call that was handed in and not answered.
struct Handed {
    seat: u64,
    turn: String,
    tool: String,
    arguments: Value,
    cancel: CancelToken,
    answer: Sender<Result<Reply>>,
}

impl Handed {
    /// Hands the answer over. Nobody waits any more? Then nobody misses it.
    fn answer(self, reply: Result<Reply>) {
        let _ = self.answer.send(reply.map(Reply::marked));
    }
}

struct Open {
    call: Handed,
    waits: Waits,
}

enum Waits {
    Approval(Approval),
    Question(Question),
    Models(Lacking),
    /// Whether something may be sent to a server of the user.
    Outside(Approval, Outside),
    Job(Job),
}

/// A call that works once these models are installed. It runs again then.
struct Lacking {
    offer: Offer,
    /// What the call answers without them.
    error: ToolError,
    agreed: bool,
}

/// Something only the user can answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// Names it for [`Desk::answer`].
    pub id: u64,
    pub agent: String,
    pub what: Asked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Approval(Approval),
    Question(Question),
    /// Whether to download these. [`Decision::Once`] or [`Decision::No`].
    Models(Offer),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Decision(Decision),
    /// Yes, but not to these of [`Approval::parts`].
    Without(Vec<usize>),
    Text(String),
}

pub struct Desk {
    inbox: Receiver<Order>,
    outbox: Sender<Order>,
    wake: Wake,
    seats: BTreeMap<u64, Seat>,
    open: BTreeMap<u64, Open>,
    /// Numbers for seats and questions. Callers draw some too, for their helpers.
    next: Arc<AtomicU64>,
    /// Seat, the caller's name and the session's name of the last turns.
    turns: VecDeque<(u64, String, String)>,
}

/// What somebody at the desk works in.
fn place_of(state: &mut EditorState, draft: Option<u32>) -> Result<&mut EditorState> {
    match draft {
        Some(number) => Ok(state.draft_editor(number)?),
        None => Ok(state),
    }
}

/// The draft of `agent`: the one it worked in before, or a new one.
fn draft_for(state: &mut EditorState, agent: &str, label: &str) -> Result<u32> {
    let known = state.drafts().into_iter().find(|note| note.agent == agent);
    match known {
        Some(note) => Ok(note.number),
        None => Ok(state.open_draft(agent, label)?),
    }
}

/// In a draft nothing of the user's changes, so nobody is asked before each step. They decide when
/// it is applied.
fn mode_for(parent: Mode, in_draft: bool) -> Mode {
    match parent {
        Mode::Ask if in_draft => Mode::Edit,
        mode => mode,
    }
}

fn draw(numbers: &AtomicU64) -> u64 {
    numbers.fetch_add(1, Ordering::Relaxed) + 1
}

impl Desk {
    pub fn new(wake: Wake) -> Desk {
        let (outbox, inbox) = channel();
        Desk {
            inbox,
            outbox,
            wake,
            seats: BTreeMap::new(),
            open: BTreeMap::new(),
            next: Arc::default(),
            turns: VecDeque::new(),
        }
    }

    /// Lets an agent work in the project. `agent` is what the user reads.
    pub fn seat(&mut self, agent: &str, policy: Policy) -> Caller {
        let seat = draw(&self.next);
        let agent = agent.to_owned();
        let entry = Seat {
            agent,
            policy,
            parent: None,
            draft: None,
            turn: None,
        };
        self.seats.insert(seat, entry);
        Caller {
            seat: Arc::new(Place {
                seat,
                outbox: self.outbox.clone(),
                wake: Arc::clone(&self.wake),
                numbers: Arc::clone(&self.next),
            }),
        }
    }

    /// What the session calls the turn that `caller` calls `name`.
    pub fn turn_of(&self, caller: &Caller, name: &str) -> Option<&str> {
        let mut turns = self.turns.iter().rev();
        let found = turns.find(|(seat, known, _)| *seat == caller.seat.seat && known == name);
        found.map(|(_, _, id)| id.as_str())
    }

    /// What a helper may do changes with the agent it works for. `false`: that one is gone.
    fn follow_parent(&mut self, seat: u64) -> bool {
        let Some(parent) = self.seats.get(&seat).and_then(|seat| seat.parent) else {
            return true;
        };
        let Some(mode) = self.seats.get(&parent).map(|parent| parent.policy.mode()) else {
            return false;
        };
        if let Some(seat) = self.seats.get_mut(&seat) {
            let mode = mode_for(mode, seat.draft.is_some());
            if seat.policy.mode() != mode {
                seat.policy.set_mode(mode);
            }
        }
        true
    }

    pub fn policy_mut(&mut self, caller: &Caller) -> Option<&mut Policy> {
        let seat = self.seats.get_mut(&caller.seat.seat);
        seat.map(|seat| &mut seat.policy)
    }

    /// Takes in what was handed in and hands out what is ready. Never waits.
    pub fn serve(&mut self, state: &mut EditorState) {
        while let Ok(order) = self.inbox.try_recv() {
            self.take(order, state);
        }
        self.follow(state);
    }

    /// Waits up to `limit` for a call. For a program that does nothing else.
    pub fn wait(&mut self, state: &mut EditorState, limit: Duration) {
        if let Ok(order) = self.inbox.recv_timeout(limit) {
            self.take(order, state);
        }
        self.serve(state);
    }

    /// Serves until `over`, for a program that does nothing else, and saves the project whenever it
    /// is quiet for a moment.
    ///
    /// # Errors
    /// When the project cannot be saved.
    pub fn attend(
        &mut self,
        state: &mut EditorState,
        mut over: impl FnMut() -> bool,
    ) -> Result<(), AppError> {
        let (mut seen, mut since) = (state.revision(), Instant::now());
        while !over() {
            self.wait(state, TICK);
            state.poll();
            if state.revision() != seen {
                (seen, since) = (state.revision(), Instant::now());
            }
            if state.is_dirty() && !self.is_busy() && since.elapsed() > QUIET {
                state.save_project()?;
                seen = state.revision();
            }
        }
        if state.is_dirty() {
            state.save_project()?;
        }
        Ok(())
    }

    /// Whether calls wait for the user or for a tool in the background.
    pub fn is_busy(&self) -> bool {
        !self.open.is_empty()
    }

    fn take(&mut self, order: Order, state: &mut EditorState) {
        match order {
            Order::Call {
                seat,
                turn,
                tool,
                arguments,
                cancel,
                answer,
            } => {
                if cancel.is_cancelled() || !self.follow_parent(seat) {
                    return;
                }
                let Some(place) = self.seats.get_mut(&seat) else {
                    return;
                };
                let state = match place_of(state, place.draft) {
                    Ok(state) => state,
                    Err(error) => {
                        let _ = answer.send(Err(error));
                        return;
                    }
                };
                let name = turn.name.clone();
                let turn = place.turn(&turn, state);
                let known = |(at, _, id): &(u64, String, String)| *at == seat && *id == turn;
                if !self.turns.iter().any(known) {
                    self.turns.push_back((seat, name, turn.clone()));
                    if self.turns.len() > MAX_TURNS {
                        self.turns.pop_front();
                    }
                }
                let call = Handed {
                    seat,
                    turn,
                    tool,
                    arguments,
                    cancel,
                    answer,
                };
                self.start(call, state);
            }
            Order::Join {
                seat,
                parent,
                agent,
                tools,
                effect,
                draft,
            } => {
                let Some(giver) = self.seats.get(&parent) else {
                    return;
                };
                let tools: Vec<&str> = tools.iter().map(String::as_str).collect();
                let mut policy = giver.policy.narrowed(&tools, effect);
                let mut number = None;
                if let Some((label, answer)) = draft {
                    let made = draft_for(state, &agent, &label);
                    number = made.as_ref().ok().copied();
                    let _ = answer.send(made);
                    if number.is_none() {
                        return;
                    }
                    policy.set_mode(mode_for(giver.policy.mode(), true));
                }
                let entry = Seat {
                    agent,
                    policy,
                    parent: Some(parent),
                    draft: number,
                    turn: None,
                };
                self.seats.insert(seat, entry);
            }
            Order::Footage { answer } => {
                let _ = answer.send(Footage::of(state));
            }
            Order::Lacks { call, error } => self.refused(call, error, state),
            Order::Source {
                seat,
                want,
                site,
                answer,
            } => {
                let Some(place) = self.seats.get(&seat) else {
                    return;
                };
                let source =
                    place_of(state, place.draft).and_then(|state| Ok(state.source(want, &site)?));
                let _ = answer.send(source);
            }
            Order::Land {
                seat,
                turn,
                answers,
                answer,
            } => {
                let Some(place) = self.seats.get_mut(&seat) else {
                    return;
                };
                place.turn(&turn, state);
                let Answers {
                    files,
                    made,
                    landing,
                } = *answers;
                let landed = place_of(state, place.draft)
                    .and_then(|state| Ok(state.land(&files, &made, &landing, true)?));
                let _ = answer.send(landed);
            }
            Order::Outside {
                seat,
                turn,
                what,
                cancel,
                answer,
            } => {
                let Some(place) = self.seats.get_mut(&seat) else {
                    return;
                };
                let turn = place.turn(&turn, state);
                let call = Handed {
                    seat,
                    turn,
                    tool: String::new(),
                    arguments: Value::Null,
                    cancel,
                    answer,
                };
                match what {
                    FromOutside::Call(outside) => match place.policy.outside(&outside) {
                        Ok(None) => call.answer(Ok(Reply::text(""))),
                        Ok(Some(approval)) => self.keep(call, Waits::Outside(approval, outside)),
                        Err(error) => call.answer(Err(error)),
                    },
                    FromOutside::File(path, made) => call.answer(bring_in(state, path, made)),
                }
            }
            Order::EndTurn { seat, name } => {
                let Some(place) = self.seats.get_mut(&seat) else {
                    return;
                };
                if let Some((_, turn)) = place.turn.take_if(|(known, _)| *known == name) {
                    place.policy.drop_questions();
                    // A draft that is gone has no turns either.
                    if let Ok(state) = place_of(state, place.draft) {
                        state.end_turn(&turn);
                    }
                }
            }
            Order::Leave { seat } => {
                let Some(left) = self.seats.remove(&seat) else {
                    return;
                };
                if let (Some((_, turn)), Ok(state)) = (left.turn, place_of(state, left.draft)) {
                    state.end_turn(&turn);
                }
                if let Some(draft) = left.draft {
                    // Whether it was thrown away meanwhile does not matter to anybody.
                    let _ = state.finish_draft(draft);
                }
                for open in self.open.values().filter(|open| open.call.seat == seat) {
                    open.call.cancel.cancel();
                }
            }
        }
    }

    fn start(&mut self, call: Handed, state: &mut EditorState) {
        let Some(place) = self.seats.get_mut(&call.seat) else {
            return;
        };
        let step = place
            .policy
            .start(state, &call.turn, &call.tool, &call.arguments);
        match step {
            Ok(Step::Started(started)) => self.started(started, call),
            Ok(Step::Ask(approval)) => self.keep(call, Waits::Approval(approval)),
            Err(error) => self.refused(call, error, state),
        }
    }

    /// Hands the error over, unless the user can do something about it.
    fn refused(&mut self, call: Handed, error: ToolError, state: &EditorState) {
        let models: Vec<&str> = error.models.iter().map(String::as_str).collect();
        let offer = match models.is_empty() || !state.can_download() {
            true => None,
            false => state.model_offer(&models).ok().flatten(),
        };
        match offer {
            Some(offer) => {
                let agreed = false;
                self.keep(
                    call,
                    Waits::Models(Lacking {
                        offer,
                        error,
                        agreed,
                    }),
                );
            }
            None => call.answer(Err(error)),
        }
    }

    fn keep(&mut self, call: Handed, waits: Waits) {
        let id = draw(&self.next);
        self.open.insert(id, Open { call, waits });
    }

    fn started(&mut self, started: Started, call: Handed) {
        match started {
            Started::Done(reply) => call.answer(Ok(reply)),
            Started::Ask(question) => self.keep(call, Waits::Question(question)),
            Started::Job(job) => self.keep(call, Waits::Job(job)),
            Started::Work(work) => {
                let (back, wake) = (self.outbox.clone(), Arc::clone(&self.wake));
                let run = move || match work(&call.cancel) {
                    Err(error) if !error.models.is_empty() => {
                        let _ = back.send(Order::Lacks { call, error });
                        wake();
                    }
                    result => call.answer(result),
                };
                // Without a thread the call is dropped, which the caller is told.
                let thread = std::thread::Builder::new().name("agent-tool".to_owned());
                let _ = thread.spawn(run);
            }
        }
    }

    /// Looks after calls that are under way.
    fn follow(&mut self, state: &mut EditorState) {
        let mut over = Vec::new();
        let mut ready = Vec::new();
        for (id, open) in &self.open {
            let call = &open.call;
            let draft = self.seats.get(&call.seat).and_then(|seat| seat.draft);
            let state = match place_of(state, draft) {
                Ok(state) => state,
                Err(error) => {
                    over.push((*id, Err(error)));
                    continue;
                }
            };
            let stopped = call.cancel.is_cancelled() || state.turn_stopped(&call.turn);
            if stopped {
                if let Waits::Job(job) = open.waits {
                    job.cancel(state);
                }
                over.push((*id, Err(ToolError::new(Code::Cancelled, "cancelled"))));
            } else if let Waits::Job(job) = open.waits
                && let Ok(result) = job.result(state)
            {
                over.push((*id, result));
            } else if let Waits::Models(lacking) = &open.waits {
                match lacking.outcome(state) {
                    Some(Ok(())) => ready.push(*id),
                    Some(Err(error)) => over.push((*id, Err(error))),
                    None => {}
                }
            }
        }
        for id in ready {
            if let Some(open) = self.open.remove(&id) {
                self.start(open.call, state);
            }
        }
        for (id, result) in over {
            if let Some(open) = self.open.remove(&id) {
                open.call.answer(result);
            }
        }
    }

    /// What waits for the user, oldest first.
    pub fn questions(&self) -> Vec<Ask> {
        let open = self.open.iter().filter_map(|(id, open)| {
            let what = match &open.waits {
                Waits::Approval(approval) => Asked::Approval(approval.clone()),
                Waits::Question(question) => Asked::Question(question.clone()),
                Waits::Models(lacking) if !lacking.agreed => Asked::Models(lacking.offer.clone()),
                Waits::Outside(approval, _) => Asked::Approval(approval.clone()),
                Waits::Models(_) | Waits::Job(_) => return None,
            };
            let agent = self.seats.get(&open.call.seat)?.agent.clone();
            let id = *id;
            Some(Ask { id, agent, what })
        });
        open.collect()
    }

    /// The user answered. This is the only way to allow something.
    pub fn answer(&mut self, id: u64, answer: Answer, state: &mut EditorState) -> Result<()> {
        let over = || ToolError::not_now("this question is over");
        let fits = |open: &mut Open| {
            matches!(
                (&open.waits, &answer),
                (Waits::Approval(_) | Waits::Outside(..), Answer::Decision(_))
                    | (Waits::Outside(..), Answer::Without(_))
                    | (Waits::Question(_), Answer::Text(_))
                    | (
                        Waits::Models(Lacking { agreed: false, .. }),
                        Answer::Decision(Decision::Once | Decision::No)
                    )
            )
        };
        let std::collections::btree_map::Entry::Occupied(mut entry) = self.open.entry(id) else {
            return Err(over());
        };
        if !fits(entry.get_mut()) {
            return Err(ToolError::invalid("this answer does not fit the question"));
        }
        let Open { call, waits } = entry.remove();
        match (waits, answer) {
            (Waits::Approval(approval), Answer::Decision(decision)) => {
                let seat = self.seats.get_mut(&call.seat).ok_or_else(over)?;
                let state = place_of(state, seat.draft)?;
                let policy = &mut seat.policy;
                match policy.decide(approval.id, decision, state, &call.turn) {
                    Ok(started) => self.started(started, call),
                    Err(error) => self.refused(call, error, state),
                }
            }
            (Waits::Outside(_, outside), Answer::Decision(decision)) => {
                if decision == Decision::No {
                    call.answer(Err(ToolError::new(Code::Refused, "the user said no")));
                    return Ok(());
                }
                if decision == Decision::Conversation {
                    let seat = self.seats.get_mut(&call.seat).ok_or_else(over)?;
                    seat.policy.allow_outside(&outside);
                }
                call.answer(Ok(Reply::text("")));
            }
            (Waits::Outside(..), Answer::Without(parts)) => {
                let parts: Vec<_> = parts.iter().map(usize::to_string).collect();
                call.answer(Ok(Reply::text(parts.join(" "))));
            }
            (Waits::Models(mut lacking), Answer::Decision(Decision::Once)) => {
                match state.download_models(&lacking.offer.agreed()) {
                    Ok(()) => {
                        lacking.agreed = true;
                        self.keep(call, Waits::Models(lacking));
                    }
                    Err(error) => call.answer(Err(error.into())),
                }
            }
            (Waits::Models(lacking), Answer::Decision(_)) => {
                let names = lacking.offer.names.join(" and ");
                let message = format!("the user does not want to download {names} now");
                call.answer(Err(ToolError::new(Code::Refused, message)));
            }
            (Waits::Question(question), Answer::Text(text)) => {
                let text: String = text.chars().take(4000).collect();
                let draft = self.seats.get(&call.seat).and_then(|seat| seat.draft);
                let reply = match question.version(&text) {
                    Some((version, label, note)) => place_of(state, draft)
                        .and_then(|state| versions::pick(state, &call.turn, version, label, note)),
                    None => Ok(Reply::text(text)),
                };
                call.answer(reply);
            }
            _ => {}
        }
        Ok(())
    }
}

/// Takes a file into the project the way every other one comes in.
fn bring_in(state: &mut EditorState, path: PathBuf, made: Option<Made>) -> Result<Reply> {
    if let Some(made) = made {
        return Ok(Reply::text(state.import_made(&path, made)?.to_string()));
    }
    let report = state.import_media(&[path])?;
    let made = report.imported.first();
    let made = made.ok_or_else(|| ToolError::invalid("this is no picture, sound or video"))?;
    Ok(Reply::text(made.to_string()))
}

impl Lacking {
    /// `Ok` when the call can run now, an error when it never will.
    fn outcome(&self, state: &EditorState) -> Option<Result<()>> {
        let models = &self.offer.models;
        if models
            .iter()
            .all(|model| state.model_installed(model).unwrap_or(false))
        {
            return Some(Ok(()));
        }
        if !self.agreed || models.iter().any(|model| state.is_fetching(model)) {
            return None;
        }
        let reason = models
            .iter()
            .find_map(|model| state.download_failure(model));
        let reason = reason.unwrap_or("the user stopped it");
        let message = format!("{}: the download failed: {reason}", self.error.message);
        Some(Err(ToolError::new(self.error.code, message)))
    }
}

impl Seat {
    /// The session's turn for the caller's name; a new name ends the one before.
    fn turn(&mut self, turn: &Turn, state: &mut EditorState) -> String {
        if let Some((name, id)) = &self.turn
            && *name == turn.name
        {
            return id.clone();
        }
        if let Some((_, before)) = self.turn.take() {
            state.end_turn(&before);
        }
        let id = state.begin_turn(&self.agent, &turn.label);
        self.turn = Some((turn.name.clone(), id.clone()));
        id
    }
}

struct Place {
    seat: u64,
    outbox: Sender<Order>,
    wake: Wake,
    numbers: Arc<AtomicU64>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = self.outbox.send(Order::Leave { seat: self.seat });
        (self.wake)();
    }
}

/// An agent's side of the desk. Dropping the last copy gives up the seat.
#[derive(Clone)]
pub struct Caller {
    seat: Arc<Place>,
}

impl Caller {
    fn send(&self, order: Order) -> bool {
        let sent = self.seat.outbox.send(order).is_ok();
        (self.seat.wake)();
        sent
    }

    /// A seat for a helper of this agent: some of its tools, up to `effect`, and no approvals. It is
    /// worth nothing once this agent is gone.
    #[must_use]
    pub fn helper(&self, agent: &str, tools: &[String], effect: Effect) -> Caller {
        self.join(agent, tools, effect, None)
    }

    /// The same for a helper that edits: it works in a draft of the project, and gets the draft's
    /// number. Whoever sat there under the same name before goes on in the same draft. When the
    /// helper leaves, the draft waits for a decision; one without a change is gone.
    ///
    /// # Errors
    /// When there are too many drafts, or the project is not open any more.
    pub fn draft_helper(
        &self,
        agent: &str,
        label: &str,
        tools: &[String],
    ) -> Result<(Caller, u32)> {
        let (answer, answers) = channel();
        let draft = Some((label.to_owned(), answer));
        let caller = self.join(agent, tools, Effect::Edit, draft);
        let gone = |_| ToolError::new(Code::Failed, "the project is not open any more");
        let number = answers.recv_timeout(PATIENCE).map_err(gone)??;
        Ok((caller, number))
    }

    fn join(
        &self,
        agent: &str,
        tools: &[String],
        effect: Effect,
        draft: Option<(String, Sender<Result<u32>>)>,
    ) -> Caller {
        let seat = draw(&self.seat.numbers);
        self.send(Order::Join {
            seat,
            parent: self.seat.seat,
            agent: agent.to_owned(),
            tools: tools.to_vec(),
            effect,
            draft,
        });
        Caller {
            seat: Arc::new(Place {
                seat,
                outbox: self.seat.outbox.clone(),
                wake: Arc::clone(&self.seat.wake),
                numbers: Arc::clone(&self.seat.numbers),
            }),
        }
    }

    /// The files of the project and their lengths. `None` when the project is not open any more.
    pub fn footage(&self) -> Option<Footage> {
        let (answer, answers) = channel();
        if !self.send(Order::Footage { answer }) {
            return None;
        }
        answers.recv_timeout(PATIENCE).ok()
    }

    /// Hands a call in and waits for the answer.
    pub fn call(
        &self,
        turn: &Turn,
        tool: &str,
        arguments: Value,
        cancel: &CancelToken,
    ) -> Result<Reply> {
        self.ask(cancel, |answer| Order::Call {
            seat: self.seat.seat,
            turn: turn.clone(),
            tool: tool.to_owned(),
            arguments,
            cancel: cancel.clone(),
            answer,
        })
    }

    /// Returns once the user allowed a call of a tool from outside. The caller carries it out.
    ///
    /// # Errors
    /// [`Code::Refused`] when it may not, by the mode or by the user's word.
    pub fn may_call_outside(&self, turn: &Turn, call: Outside, cancel: &CancelToken) -> Result<()> {
        self.may_call_parts(turn, call, cancel).map(|_| ())
    }

    /// The same for a call with [`Outside::parts`]. Returns those of them the user left out.
    pub fn may_call_parts(
        &self,
        turn: &Turn,
        call: Outside,
        cancel: &CancelToken,
    ) -> Result<Vec<usize>> {
        let reply = self.send_outside(turn, FromOutside::Call(call), cancel)?;
        let Some(Part::Text(left_out)) = reply.parts.first() else {
            return Ok(Vec::new());
        };
        Ok(left_out
            .split(' ')
            .filter_map(|own| own.parse().ok())
            .collect())
    }

    /// What of the project a model that makes pictures would be given. Nothing is read yet.
    pub fn source(&self, want: Want, site: Site, cancel: &CancelToken) -> Result<Source> {
        self.ask(cancel, |answer| Order::Source {
            seat: self.seat.seat,
            want,
            site,
            answer,
        })
    }

    /// Puts pictures that were made where they belong.
    pub fn land(&self, turn: &Turn, answers: Answers, cancel: &CancelToken) -> Result<Landed> {
        self.ask(cancel, |answer| Order::Land {
            seat: self.seat.seat,
            turn: turn.clone(),
            answers: Box::new(answers),
            answer,
        })
    }

    /// Takes a file that a tool from outside brought into the project, and returns its number.
    /// `made` says who generated it.
    pub fn bring_in(
        &self,
        turn: &Turn,
        file: PathBuf,
        made: Option<Made>,
        cancel: &CancelToken,
    ) -> Result<Reply> {
        self.send_outside(turn, FromOutside::File(file, made), cancel)
    }

    fn send_outside(&self, turn: &Turn, what: FromOutside, cancel: &CancelToken) -> Result<Reply> {
        self.ask(cancel, |answer| Order::Outside {
            seat: self.seat.seat,
            turn: turn.clone(),
            what,
            cancel: cancel.clone(),
            answer,
        })
    }

    fn ask<T>(
        &self,
        cancel: &CancelToken,
        order: impl FnOnce(Sender<Result<T>>) -> Order,
    ) -> Result<T> {
        let (answer, answers) = channel();
        let gone = || ToolError::new(Code::Failed, "the project is not open any more");
        if !self.send(order(answer)) {
            return Err(gone());
        }
        let mut told = false;
        loop {
            match answers.recv_timeout(Duration::from_millis(100)) {
                Ok(reply) => return reply,
                Err(RecvTimeoutError::Disconnected) if cancel.is_cancelled() => {
                    return Err(ToolError::new(Code::Cancelled, "cancelled"));
                }
                Err(RecvTimeoutError::Disconnected) => return Err(gone()),
                // The desk looks for that only when it serves.
                Err(RecvTimeoutError::Timeout) if cancel.is_cancelled() && !told => {
                    told = true;
                    (self.seat.wake)();
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub fn end_turn(&self, name: &str) {
        self.send(Order::EndTurn {
            seat: self.seat.seat,
            name: name.to_owned(),
        });
    }
}
