//! Drafts: copies of the open project that others work in, while the user and the agent go on. One
//! timeline has one writer, so a draft reaches the project as a whole or not at all: as one undo
//! step, and only when nothing it changed was changed in the project too.
//!
//! Each draft has an editor of its own, so every tool works in it as in the project. It names the
//! project's media and cannot import, export or save.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use reframe_core::Project;
use reframe_core::draft::{self, Draft, DraftNote, MAX_DRAFTS};
use reframe_core::merge::merge;

use crate::audio_engine::silent_factory;
use crate::error::{AppError, Result};
use crate::state::{Doc, EditorState};
use crate::turns::{AgentEdits, EditReceipt};

struct Kept {
    /// Its project is the one of the editor while there is one.
    draft: Draft,
    editor: Option<Box<EditorState>>,
    /// The revision of the editor that is on disk; `None` when the newest state is not.
    saved: Option<u64>,
}

impl Kept {
    fn revision(&self) -> u64 {
        self.editor.as_ref().map_or(0, |editor| editor.revision)
    }

    fn project(&self) -> &Project {
        let editor = self.editor.as_ref();
        editor.map_or(&self.draft.project, |editor| editor.project())
    }
}

#[derive(Default)]
pub(crate) struct Drafts {
    all: BTreeMap<u32, Kept>,
    /// The one the player shows.
    shown: Option<u32>,
}

impl Drafts {
    /// The project has a new folder, and what was saved is in the old one.
    pub(crate) fn save_again(&mut self) {
        for kept in self.all.values_mut() {
            kept.saved = None;
        }
    }
}

fn gone() -> AppError {
    AppError::missing("there is no such draft; it was applied or thrown away")
}

impl EditorState {
    /// Whether this is the editor of a draft.
    pub fn is_draft(&self) -> bool {
        self.media_root.is_some()
    }

    pub(crate) fn refuse_in_draft(&self) -> Result<()> {
        if self.is_draft() {
            let reason = "this is not possible in a draft; do it in the project when it is applied";
            return Err(AppError::state(reason));
        }
        Ok(())
    }

    /// Makes a draft of the project as it is now and returns its number. `agent` is who will work in
    /// it, `label` what for.
    pub fn open_draft(&mut self, agent: &str, label: &str) -> Result<u32> {
        self.refuse_in_draft()?;
        if self.drafts.all.len() >= MAX_DRAFTS {
            return Err(AppError::state(format!(
                "there are {MAX_DRAFTS} drafts already; apply or discard one first"
            )));
        }
        // Above every other one, so that their new ids never meet.
        let last = self.drafts.all.last_key_value();
        let number = last.map_or(1, |(number, _)| number.saturating_add(1));
        let base = self.project().clone();
        let mut project = base.clone();
        if !project.set_apart(number) {
            return Err(AppError::state("this project has no room for a draft"));
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let short = |text: &str| text.chars().take(200).collect();
        let note = DraftNote {
            number,
            agent: short(agent),
            label: short(label),
            made_at: now.map_or(0, |since| since.as_secs()),
            finished: false,
            offered: false,
        };
        let kept = Kept {
            draft: Draft {
                note,
                base,
                project,
            },
            editor: None,
            saved: None,
        };
        self.drafts.all.insert(number, kept);
        self.changed.project = true;
        Ok(number)
    }

    /// The drafts of the open project, oldest first.
    pub fn drafts(&self) -> Vec<DraftNote> {
        let all = self.drafts.all.values();
        all.map(|kept| kept.draft.note.clone()).collect()
    }

    pub fn draft_project(&self, number: u32) -> Result<&Project> {
        self.drafts
            .all
            .get(&number)
            .map(Kept::project)
            .ok_or_else(gone)
    }

    /// The editor of a draft, to work in it. One that was finished is open again.
    pub fn draft_editor(&mut self, number: u32) -> Result<&mut EditorState> {
        let kept = self.drafts.all.get_mut(&number).ok_or_else(gone)?;
        if std::mem::take(&mut kept.draft.note.finished) {
            kept.saved = None;
        }
        self.draft_view(number)
    }

    /// The same editor, for somebody who only looks.
    pub fn draft_view(&mut self, number: u32) -> Result<&mut EditorState> {
        let kept = self.drafts.all.get(&number).ok_or_else(gone)?;
        let fresh = kept
            .editor
            .is_none()
            .then(|| Box::new(self.editor_of(&kept.draft.project)));
        let root = self.root();
        let kept = self.drafts.all.get_mut(&number).ok_or_else(gone)?;
        let editor = match (&mut kept.editor, fresh) {
            (Some(editor), _) => editor,
            (none, Some(fresh)) => none.insert(fresh),
            (None, None) => return Err(gone()),
        };
        editor.media_root = Some(root);
        Ok(editor)
    }

    fn editor_of(&self, project: &Project) -> EditorState {
        let mut editor = EditorState::with_audio(silent_factory());
        editor.media_root = Some(self.root());
        editor.models_dir.clone_from(&self.models_dir);
        editor.cutout.clone_from(&self.cutout);
        // Reading the media once is enough.
        editor.assets = self.assets.clone();
        editor.footage = self.footage.lend();
        editor.set_job_limit(1);
        editor.events.wake_like(&self.events);
        editor.doc = Doc::scratch(project.clone());
        editor.after_project_replaced();
        editor
    }

    /// Whoever worked in the draft is done. It waits for a decision, and its editor goes. One in
    /// which nothing was changed is thrown away.
    pub fn finish_draft(&mut self, number: u32) -> Result<()> {
        let kept = self.drafts.all.get_mut(&number).ok_or_else(gone)?;
        if let Some(editor) = kept.editor.take() {
            kept.draft.project = editor.project().clone();
        }
        kept.draft.note.finished = true;
        kept.saved = None;
        let (base, made) = (&kept.draft.base, &kept.draft.project);
        if base.changes_to(made).is_empty() {
            return self.discard_draft(number);
        }
        self.changed.project = true;
        Ok(())
    }

    /// The project with the draft in it.
    fn with_draft(&self, number: u32) -> Result<Project> {
        let kept = self.drafts.all.get(&number).ok_or_else(gone)?;
        merge(&kept.draft.base, self.project(), kept.project()).map_err(|conflicts| {
            let named: Vec<String> = conflicts.iter().take(8).map(ToString::to_string).collect();
            let more = conflicts.len().saturating_sub(named.len());
            let more = match more {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            AppError::Stale(format!(
                "the project was changed where the draft changed it too: {}{more}. Nothing was applied",
                named.join(", ")
            ))
        })
    }

    /// What applying the draft would change.
    pub fn draft_changes(&self, number: u32) -> Result<EditReceipt> {
        let merged = self.with_draft(number)?;
        Ok(EditReceipt {
            changes: self.project().changes_to(&merged),
            revision: self.revision,
            duration: merged.duration(),
        })
    }

    /// Shows the draft in the player instead of the project, or the project again. Nothing is
    /// changed.
    pub fn look_at_draft(&mut self, number: Option<u32>) -> Result<()> {
        let shown = number.map(|number| self.draft_project(number).cloned());
        self.show_instead(shown.transpose()?);
        self.drafts.shown = number;
        Ok(())
    }

    /// Brings the draft into the project for the running `turn`, as one undo step. The draft stays.
    pub(crate) fn bring_in(&mut self, number: u32, turn: &str) -> Result<EditReceipt> {
        let merged = self.with_draft(number)?;
        let note = &self.drafts.all.get(&number).ok_or_else(gone)?.draft.note;
        let edits = AgentEdits {
            turn: turn.to_owned(),
            label: Some(format!("{}: {}", note.agent, note.label)),
            base_revision: self.revision,
            dry_run: false,
        };
        let ((), receipt) = self.agent_edit(edits, |state| {
            let op = state.project().change_into(&merged);
            state.apply(op).map(drop)
        })?;
        Ok(receipt)
    }

    /// The same, and the draft is gone afterwards.
    pub fn apply_draft(&mut self, number: u32, turn: &str) -> Result<EditReceipt> {
        let receipt = self.bring_in(number, turn)?;
        self.discard_draft(number)?;
        Ok(receipt)
    }

    pub(crate) fn mark_offered(&mut self, number: u32) -> Result<()> {
        let kept = self.drafts.all.get_mut(&number).ok_or_else(gone)?;
        kept.draft.note.offered = true;
        kept.saved = None;
        Ok(())
    }

    /// The same when the user decides it. It is a turn of its own, and can be taken back as one.
    pub fn accept_draft(&mut self, number: u32) -> Result<EditReceipt> {
        let kept = self.drafts.all.get(&number).ok_or_else(gone)?;
        let (agent, label) = (kept.draft.note.agent.clone(), kept.draft.note.label.clone());
        let turn = self.begin_turn(&agent, &label);
        let applied = self.apply_draft(number, &turn);
        self.end_turn(&turn);
        applied
    }

    pub fn discard_draft(&mut self, number: u32) -> Result<()> {
        self.drafts.all.remove(&number).ok_or_else(gone)?;
        if self.drafts.shown == Some(number) {
            self.look_at_draft(None)?;
        }
        self.changed.project = true;
        if let Some(folder) = self.folder() {
            draft::remove(folder, number)?;
        }
        Ok(())
    }

    /// Reads the drafts that an earlier session left behind.
    pub(crate) fn load_drafts(&mut self) {
        let Some(folder) = self.folder() else {
            return;
        };
        let (offered, kept): (Vec<Draft>, Vec<Draft>) = draft::load_all(folder)
            .into_iter()
            .partition(|draft| draft.note.offered);
        for draft in offered {
            // One that cannot be deleted now is tried again the next time.
            let _ = draft::remove(folder, draft.note.number);
        }
        let read = kept.into_iter().map(|draft| {
            let kept = Kept {
                draft,
                editor: None,
                saved: Some(0),
            };
            (kept.draft.note.number, kept)
        });
        self.drafts.all = read.collect();
    }

    /// Looks after the tools that run in drafts, and saves what changed in them.
    pub(crate) fn follow_drafts(&mut self) {
        let mut failed = None;
        for kept in self.drafts.all.values_mut() {
            if let Some(editor) = &mut kept.editor {
                editor.poll();
            }
            let revision = kept.revision();
            let (Some(folder), true) = (self.doc.folder(), kept.saved != Some(revision)) else {
                continue;
            };
            if let Some(editor) = &kept.editor {
                kept.draft.project = editor.project().clone();
            }
            // What cannot be saved now is tried again after the next change, not all the time.
            kept.saved = Some(revision);
            failed = draft::save(folder, &kept.draft).err().or(failed);
        }
        if let Some(error) = failed {
            self.set_error(Some(error.to_string()));
        }
    }
}
