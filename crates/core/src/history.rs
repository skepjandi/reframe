//! Undo and redo. Entries pair an operation with its inverse; a gesture id (not a clock) merges the
//! many operations a drag or slider scrub produces into one undo step.

use crate::apply::apply;
use crate::op::{Applied, ChangeSet, OpError, Operation};
use crate::origin::{Entered, Origin};
use crate::project::Project;

/// Identifies one continuous user gesture (a drag, a scrub). Chosen by the caller.
pub type GestureId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryLimits {
    pub max_entries: usize,
    /// Total weight (see [`crate::op::Patch::weight`]) of all undo and redo entries.
    pub max_weight: usize,
}

impl Default for HistoryLimits {
    fn default() -> Self {
        HistoryLimits {
            max_entries: 500,
            max_weight: 500_000,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    /// The most recent forward operation of this step (for labels and logs).
    op: Operation,
    /// Applying this moves the project across the step.
    inverse: Operation,
    changes: ChangeSet,
    gesture: Option<GestureId>,
    origin: Origin,
    weight: usize,
}

fn weight_of(inverse: &Operation) -> usize {
    match inverse {
        Operation::Restore { patch } => patch.weight(),
        _ => 1,
    }
}

/// What an undo or redo did: the operation applied and its result.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub op: Operation,
    pub applied: Applied,
}

#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    limits: HistoryLimits,
}

impl Entry {
    fn label(&self) -> String {
        let label = self.origin.label.clone();
        label.unwrap_or_else(|| self.op.name())
    }
}

/// A step that can be undone.
#[derive(Debug, Clone)]
pub struct Recorded<'a> {
    pub label: String,
    pub origin: &'a Origin,
    pub changes: &'a ChangeSet,
}

/// Where the steps of a turn are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnSteps {
    /// They are the last ones: so many undos take the turn back.
    OnTop(usize),
    /// Somebody edited after some of them.
    Buried,
    /// There are none: undone already, or from an earlier session.
    Gone,
}

impl History {
    pub fn new(limits: HistoryLimits) -> History {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            limits,
        }
    }

    /// Apply `op` and record it. Operations that change nothing are not recorded. A new
    /// operation clears the redo stack. Consecutive operations with the same `gesture` become
    /// one undo step.
    pub fn apply(
        &mut self,
        project: &mut Project,
        op: Operation,
        entered: impl Into<Entered>,
    ) -> Result<Applied, OpError> {
        let Entered { gesture, origin } = entered.into();
        let applied = apply(project, op.clone())?;
        if applied.changes.is_empty() {
            return Ok(applied);
        }
        self.redo.clear();
        let merges = |e: &Entry| gesture.is_some() && e.gesture == gesture && e.origin == origin;
        let merge = self.undo.last().is_some_and(merges);
        if merge {
            if let Some(last) = self.undo.last_mut() {
                last.op = op;
                last.changes.merge(&applied.changes);
                if let (Operation::Restore { patch }, Operation::Restore { patch: later }) =
                    (&mut last.inverse, &applied.inverse)
                {
                    patch.absorb(later);
                }
                last.weight = weight_of(&last.inverse);
            }
        } else {
            self.undo.push(Entry {
                op,
                weight: weight_of(&applied.inverse),
                inverse: applied.inverse.clone(),
                changes: applied.changes.clone(),
                gesture,
                origin,
            });
        }
        self.enforce_limits();
        Ok(applied)
    }

    /// Stop merging into the newest step (the gesture ended).
    pub fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.gesture = None;
        }
    }

    pub fn undo(&mut self, project: &mut Project) -> Result<Option<Step>, OpError> {
        let Some(entry) = self.undo.pop() else {
            return Ok(None);
        };
        match apply(project, entry.inverse.clone()) {
            Ok(applied) => {
                self.redo.push(Entry {
                    op: entry.op,
                    weight: weight_of(&applied.inverse),
                    inverse: applied.inverse.clone(),
                    changes: applied.changes.clone(),
                    gesture: None,
                    origin: entry.origin,
                });
                Ok(Some(Step {
                    op: entry.inverse,
                    applied,
                }))
            }
            Err(error) => {
                self.undo.push(entry);
                Err(error)
            }
        }
    }

    pub fn redo(&mut self, project: &mut Project) -> Result<Option<Step>, OpError> {
        let Some(entry) = self.redo.pop() else {
            return Ok(None);
        };
        match apply(project, entry.inverse.clone()) {
            Ok(applied) => {
                self.undo.push(Entry {
                    op: entry.op,
                    weight: weight_of(&applied.inverse),
                    inverse: applied.inverse.clone(),
                    changes: applied.changes.clone(),
                    gesture: None,
                    origin: entry.origin,
                });
                Ok(Some(Step {
                    op: entry.inverse,
                    applied,
                }))
            }
            Err(error) => {
                self.redo.push(entry);
                Err(error)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// What the next undo reverts: the label its author gave, or the operation's name.
    pub fn undo_label(&self) -> Option<String> {
        self.undo.last().map(Entry::label)
    }

    pub fn redo_label(&self) -> Option<String> {
        self.redo.last().map(Entry::label)
    }

    /// The steps that can be undone, newest first.
    pub fn steps(&self) -> impl Iterator<Item = Recorded<'_>> {
        self.undo.iter().rev().map(|entry| Recorded {
            label: entry.label(),
            origin: &entry.origin,
            changes: &entry.changes,
        })
    }

    /// Whether the steps of `turn` can be undone together.
    pub fn turn_steps(&self, turn: &str) -> TurnSteps {
        let of_turn = |step: &Recorded<'_>| step.origin.turn() == Some(turn);
        let on_top = self.steps().take_while(of_turn).count();
        let all = self.steps().filter(of_turn).count();
        match (on_top, all) {
            (_, 0) => TurnSteps::Gone,
            (top, all) if top == all => TurnSteps::OnTop(all),
            _ => TurnSteps::Buried,
        }
    }

    /// What the next undo would change (for highlighting before the user commits).
    pub fn undo_changes(&self) -> Option<&ChangeSet> {
        self.undo.last().map(|e| &e.changes)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    fn total_weight(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(|e| e.weight).sum()
    }

    fn enforce_limits(&mut self) {
        while self.undo.len() > self.limits.max_entries
            || (self.total_weight() > self.limits.max_weight && self.undo.len() > 1)
        {
            self.undo.remove(0);
        }
    }
}
