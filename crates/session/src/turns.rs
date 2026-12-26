//! Turns of the agent: one request of the user and every edit made for it. A turn is marked in the
//! history, can be taken back as a whole, and starts from a kept version of the project. Its edits
//! never overwrite something that changed since the agent last looked.

use std::collections::{BTreeSet, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use reframe_core::checkpoint::Checkpoint;
use reframe_core::history::TurnSteps;
use reframe_core::origin::Origin;
use reframe_core::{ChangeKind, ChangeSet, Id, Project, Ticks};

use crate::error::{AppError, Result};
use crate::schema::TurnJson;
use crate::state::{Doc, EditorState};

/// How many changes are remembered. An agent that read the project before that reads it again.
const MAX_CHANGES: usize = 500;

/// One change of the open project.
#[derive(Debug, Clone)]
struct Change {
    /// The revision it led to.
    revision: u64,
    turn: Option<String>,
    label: String,
    changes: ChangeSet,
}

/// What changed since the project was opened, by whom.
#[derive(Debug, Default)]
pub(crate) struct ChangeLog {
    /// Changes up to this revision are not known.
    from: u64,
    changes: VecDeque<Change>,
}

impl ChangeLog {
    pub(crate) fn restart(&mut self, revision: u64) {
        self.from = revision;
        self.changes.clear();
    }

    pub(crate) fn add(&mut self, revision: u64, origin: &Origin, label: String, set: &ChangeSet) {
        self.changes.push_back(Change {
            revision,
            turn: origin.turn().map(str::to_owned),
            label: origin.label.clone().unwrap_or(label),
            changes: set.clone(),
        });
        if self.changes.len() > MAX_CHANGES
            && let Some(oldest) = self.changes.pop_front()
        {
            self.from = oldest.revision;
        }
    }

    fn by_hand(&self, revision: u64) -> Option<Vec<UserChange>> {
        let by_hand = |change: &&Change| change.revision > revision && change.turn.is_none();
        let changes = self.changes.iter().filter(by_hand);
        let changes = changes.map(|change| UserChange {
            label: change.label.clone(),
            clips: change.changes.clips.clone(),
        });
        (revision >= self.from).then(|| changes.collect())
    }

    /// The changes after `revision` that `turn` did not make; `None` when they are not all known.
    fn by_others(&self, revision: u64, turn: &str) -> Option<Vec<&Change>> {
        let others =
            |change: &&Change| change.revision > revision && change.turn.as_deref() != Some(turn);
        (revision >= self.from).then(|| self.changes.iter().filter(others).collect())
    }
}

/// A turn that runs.
#[derive(Debug, Clone)]
pub(crate) struct ActiveTurn {
    id: String,
    agent: String,
    label: String,
    /// The version before its first edit is kept.
    kept: bool,
    /// The user took something back meanwhile: the turn may not edit any more.
    stopped: bool,
}

/// Edits of the agent, applied all or none.
#[derive(Debug, Clone)]
pub struct AgentEdits {
    pub turn: String,
    /// Shown as the name of the undo step.
    pub label: Option<String>,
    /// The revision of the project the agent last saw.
    pub base_revision: u64,
    /// Only find out what would happen.
    pub dry_run: bool,
}

/// What the edits did, or would do.
#[derive(Debug, Clone, PartialEq)]
pub struct EditReceipt {
    pub changes: ChangeSet,
    pub revision: u64,
    pub duration: Ticks,
}

fn overlap(a: &ChangeSet, b: &ChangeSet) -> bool {
    let shared = |kind: ChangeKind| a.kinds.contains(&kind) && b.kinds.contains(&kind);
    let whole = [
        ChangeKind::Canvas,
        ChangeKind::Markers,
        ChangeKind::Pins,
        ChangeKind::Stills,
        ChangeKind::Captions,
        ChangeKind::Meta,
        ChangeKind::Magnet,
    ];
    a.clips.iter().any(|id| b.clips.contains(id))
        || whole.into_iter().any(shared)
        || ([ChangeKind::TrackStructure, ChangeKind::TrackSwitches]
            .into_iter()
            .any(shared)
            && a.tracks.iter().any(|id| b.tracks.contains(id)))
}

fn stale(changes: &[&Change]) -> AppError {
    let labels: BTreeSet<&str> = changes.iter().map(|change| change.label.as_str()).collect();
    let clips: BTreeSet<Id> = changes
        .iter()
        .flat_map(|change| change.changes.clips.iter().copied())
        .collect();
    let list = |parts: Vec<String>| {
        let more = parts.len().saturating_sub(8);
        let shown = parts.into_iter().take(8).collect::<Vec<_>>().join(", ");
        if more > 0 {
            format!("{shown} and {more} more")
        } else {
            shown
        }
    };
    let what = list(labels.into_iter().map(str::to_owned).collect());
    let where_ = list(clips.iter().map(Id::to_string).collect());
    let clips = if where_.is_empty() {
        String::new()
    } else {
        format!(" (clips {where_})")
    };
    AppError::Stale(format!(
        "the project changed since you read it: {what}{clips}"
    ))
}

/// Something the user did, for telling an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserChange {
    /// The name of the undo step.
    pub label: String,
    /// The clips it touched.
    pub clips: Vec<Id>,
}

impl EditorState {
    /// What was changed by hand after `revision`, oldest first. `None` when that is not known any
    /// more.
    pub fn changes_by_user(&self, revision: u64) -> Option<Vec<UserChange>> {
        self.log.by_hand(revision)
    }

    /// The clips `turn` touched that are still there.
    pub fn clips_changed_by(&self, turn: &str) -> Vec<Id> {
        let of_turn = |change: &&Change| change.turn.as_deref() == Some(turn);
        let changes = self.log.changes.iter().filter(of_turn);
        let clips: BTreeSet<Id> = changes
            .flat_map(|c| c.changes.clips.iter().copied())
            .collect();
        let there = |clip: &Id| self.project().clip(*clip).is_some();
        clips.into_iter().filter(there).collect()
    }

    /// Shows a kept version in the player instead of the project, or the project again. Nothing
    /// is changed.
    pub fn look_at_version(&mut self, id: Option<&str>) -> Result<()> {
        let version = id.map(|id| self.version(id)).transpose()?;
        self.show_instead(version);
        Ok(())
    }

    /// Starts a turn and returns its id. Others may run beside it: the agent of the app and a
    /// connected one, for example.
    pub fn begin_turn(&mut self, agent: &str, label: &str) -> String {
        self.end_gesture();
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |since| since.as_nanos());
        // Two can begin within one tick of the clock.
        self.turns_begun += 1;
        let id = format!("turn-{now:x}-{}", self.turns_begun);
        self.turns.push(ActiveTurn {
            id: id.clone(),
            agent: agent.to_owned(),
            label: label.to_owned(),
            kept: false,
            stopped: false,
        });
        id
    }

    pub fn end_turn(&mut self, turn: &str) {
        self.turns.retain(|running| running.id != turn);
    }

    /// Whether the user stopped a running turn by taking an edit back.
    pub fn turn_stopped(&self, turn: &str) -> bool {
        self.turns
            .iter()
            .any(|running| running.id == turn && running.stopped)
    }

    /// Runs `edit` for the running turn and records everything it did as one undo step. When it
    /// fails, nothing changes. The same when something it touches was changed by someone else after
    /// `base_revision`: the agent has to read the project again.
    ///
    /// `edit` works on a copy of the project through the ordinary editing actions. It cannot save.
    /// What it imports goes into the folder of the project, and away again when it is not used.
    pub fn agent_edit<T, E: From<AppError>>(
        &mut self,
        edits: AgentEdits,
        edit: impl FnOnce(&mut EditorState) -> Result<T, E>,
    ) -> Result<(T, EditReceipt), E> {
        let edited = self.edit_for_turn(edits, edit);
        self.forget_unused_files();
        edited
    }

    fn edit_for_turn<T, E: From<AppError>>(
        &mut self,
        edits: AgentEdits,
        edit: impl FnOnce(&mut EditorState) -> Result<T, E>,
    ) -> Result<(T, EditReceipt), E> {
        let turn = self.running_turn(&edits.turn)?;
        if edits.base_revision > self.revision {
            return Err(AppError::invalid("base_revision is not one of this project").into());
        }
        if self.log.by_others(edits.base_revision, &turn.id).is_none() {
            let reason = "the project changed too much since you read it";
            return Err(AppError::Stale(reason.to_owned()).into());
        }
        self.end_gesture();
        let (result, edited) = self.on_a_copy(edit);
        let others = self.log.by_others(edits.base_revision, &turn.id);
        let others = others.unwrap_or_default();
        let done = match result {
            Ok(done) => done,
            Err(error) if others.is_empty() => return Err(error),
            // Most likely because of what changed: the clip is gone, or shorter.
            Err(_) => return Err(stale(&others).into()),
        };
        let mut receipt = EditReceipt {
            changes: self.project().changes_to(&edited),
            revision: self.revision,
            duration: edited.duration(),
        };
        let hit = |change: &&&Change| overlap(&change.changes, &receipt.changes);
        let hits: Vec<&Change> = others.iter().filter(hit).copied().collect();
        if !hits.is_empty() {
            return Err(stale(&hits).into());
        }
        if edits.dry_run || receipt.changes.is_empty() {
            return Ok((done, receipt));
        }
        self.keep_version(&turn)?;
        let origin = Origin::agent(&turn.id, &turn.agent, edits.label.as_deref());
        let before = self.project_arc();
        self.apply_from(self.project().change_into(&edited), origin)?;
        self.note_touched(&before);
        receipt.revision = self.revision;
        Ok((done, receipt))
    }

    /// Starts a tool that takes its time (`start`) for the running turn. What it changes when it is
    /// done belongs to the turn.
    pub fn start_for_turn(
        &mut self,
        turn: &str,
        label: &str,
        start: impl FnOnce(&mut EditorState) -> Result<()>,
    ) -> Result<()> {
        self.running_turn(turn)?;
        start(self)?;
        self.job_turn = Some((turn.to_owned(), label.to_owned()));
        Ok(())
    }

    /// Applies what the running tool worked out, for whoever asked for it.
    pub(crate) fn apply_job<T>(
        &mut self,
        apply: impl FnOnce(&mut EditorState) -> Result<T>,
    ) -> Result<T> {
        let Some((turn, label)) = self.job_turn.take() else {
            return apply(self);
        };
        let edits = AgentEdits {
            turn,
            label: Some(label),
            base_revision: self.revision,
            dry_run: false,
        };
        Ok(self.agent_edit(edits, apply)?.0)
    }

    fn running_turn(&self, id: &str) -> Result<ActiveTurn> {
        let turn = self.turns.iter().find(|turn| turn.id == id).cloned();
        let turn = turn.ok_or_else(|| AppError::state("this turn is over"))?;
        if turn.stopped {
            return Err(AppError::state("the user stopped this turn"));
        }
        Ok(turn)
    }

    /// Runs `edit` on a copy of the open project and returns the copy.
    fn on_a_copy<T>(&mut self, edit: impl FnOnce(&mut EditorState) -> T) -> (T, Project) {
        let copy = Doc::scratch(self.project().clone());
        self.original = Some(std::mem::replace(&mut self.doc, copy));
        let view = (self.revision, self.playhead, self.selection.clone());
        let result = edit(self);
        self.end_gesture();
        (self.revision, self.playhead, self.selection) = view;
        self.forget_snapshot();
        let edited = self.project().clone();
        if let Some(open) = self.original.take() {
            self.doc = open;
        }
        (result, edited)
    }

    fn keep_version(&mut self, turn: &ActiveTurn) -> Result<()> {
        if turn.kept {
            return Ok(());
        }
        if let Doc::Stored(store) = &self.doc {
            store.checkpoint(&turn.id, &turn.label)?;
        }
        for running in self.turns.iter_mut().filter(|other| other.id == turn.id) {
            running.kept = true;
        }
        Ok(())
    }

    /// Takes a whole turn back. Refused when something was edited after it, because undo goes
    /// backwards only; the version before the turn can be restored then.
    pub fn undo_turn(&mut self, turn: &str) -> Result<usize> {
        self.stop_turns();
        self.take_back(turn)
    }

    /// The same for the agent itself, which goes on afterwards.
    pub fn undo_own_turn(&mut self, turn: &str) -> Result<usize> {
        self.running_turn(turn)?;
        self.take_back(turn)
    }

    fn take_back(&mut self, turn: &str) -> Result<usize> {
        match self.history().turn_steps(turn) {
            TurnSteps::OnTop(steps) => {
                for _ in 0..steps {
                    self.step_back()?;
                }
                Ok(steps)
            }
            TurnSteps::Buried => Err(AppError::state(
                "there are newer edits; restore the version from before this turn instead",
            )),
            TurnSteps::Gone => Err(AppError::missing("this turn has no edits to undo")),
        }
    }

    /// The versions kept before turns of the agent, newest first.
    pub fn versions(&self) -> Vec<Checkpoint> {
        match &self.doc {
            Doc::Memory(_) => Vec::new(),
            Doc::Stored(store) => store.checkpoints(),
        }
    }

    /// A kept version, to look at. The open project stays as it is.
    pub fn version(&self, id: &str) -> Result<Project> {
        match &self.doc {
            Doc::Memory(_) => Err(AppError::missing("a project in no folder has no versions")),
            Doc::Stored(store) => Ok(store.checkpoint_project(id)?),
        }
    }

    /// Goes back to a kept version. This is an edit of its own, so it can be undone.
    pub fn restore_version(&mut self, id: &str) -> Result<()> {
        let op = self.project().change_into(&self.version(id)?);
        self.stop_turns();
        self.end_gesture();
        let origin = Origin {
            label: Some("restore_version".to_owned()),
            ..Origin::default()
        };
        self.apply_from(op, origin)?;
        Ok(())
    }

    /// The user takes something back: whatever agents were doing is based on what is gone.
    pub(crate) fn stop_turns(&mut self) {
        for turn in &mut self.turns {
            turn.stopped = true;
        }
    }

    /// The newest turn with edits that can still be seen in the history.
    pub(crate) fn last_turn(&self) -> Option<TurnJson> {
        let newest = self
            .history()
            .steps()
            .find(|step| step.origin.turn().is_some())?;
        let turn = newest.origin.turn()?;
        let mut all = ChangeSet::default();
        let mut steps = 0;
        for step in self.history().steps() {
            if step.origin.turn() == Some(turn) {
                all.merge(step.changes);
                steps += 1;
            }
        }
        // Clips the turn removed are nowhere to be shown.
        let project = self.project();
        all.clips
            .retain(|id| project.timeline.find_clip(*id).is_some());
        Some(TurnJson {
            id: turn.to_owned(),
            label: newest.label,
            steps,
            clips: all.clips.iter().map(|id| id.0).collect(),
            can_undo: matches!(self.history().turn_steps(turn), TurnSteps::OnTop(_)),
        })
    }
}
