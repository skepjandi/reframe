//! What is selected: clips (several allowed, in the order they were picked) and a track.
//! Selection is session state, not project state: it never goes through undo.

use reframe_core::{Id, Project};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectMode {
    /// The given clips become the selection.
    Replace,
    /// The given clips are added.
    Add,
    /// Each given clip flips in or out of the selection.
    Toggle,
}

impl SelectMode {
    pub fn parse(name: &str) -> Option<SelectMode> {
        match name {
            "replace" => Some(SelectMode::Replace),
            "add" => Some(SelectMode::Add),
            "toggle" => Some(SelectMode::Toggle),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    clips: Vec<Id>,
    track: Option<Id>,
}

impl Selection {
    pub fn clips(&self) -> &[Id] {
        &self.clips
    }

    pub fn track(&self) -> Option<Id> {
        self.track
    }

    pub fn contains(&self, clip: Id) -> bool {
        self.clips.contains(&clip)
    }

    /// The clip the inspector shows: the one picked last.
    pub fn primary(&self) -> Option<Id> {
        self.clips.last().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    /// Applies `mode`. Ids that do not exist in `project` are ignored; duplicates collapse.
    pub fn select(&mut self, project: &Project, ids: &[Id], mode: SelectMode) {
        let valid: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| project.timeline.find_clip(*id).is_some())
            .collect();
        if mode == SelectMode::Replace {
            self.clips.clear();
        }
        for id in valid {
            match (mode, self.clips.iter().position(|c| *c == id)) {
                (SelectMode::Toggle, Some(at)) => {
                    self.clips.remove(at);
                }
                (_, Some(_)) => {}
                (_, None) => self.clips.push(id),
            }
        }
    }

    pub fn select_track(&mut self, project: &Project, track: Option<Id>) -> bool {
        match track {
            Some(id) if project.timeline.track(id).is_none() => false,
            other => {
                self.track = other;
                true
            }
        }
    }

    pub fn clear(&mut self) {
        self.clips.clear();
    }

    /// Drops what no longer exists after an edit or an undo.
    pub fn prune(&mut self, project: &Project) {
        self.clips
            .retain(|id| project.timeline.find_clip(*id).is_some());
        if let Some(track) = self.track
            && project.timeline.track(track).is_none()
        {
            self.track = None;
        }
    }

    pub fn reset(&mut self) {
        *self = Selection::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::{Clip, Ticks};

    fn project() -> (Project, Id, Id) {
        let mut project = Project::untitled();
        let asset = project.alloc_id();
        project.assets.push(reframe_core::Asset {
            id: asset,
            kind: reframe_core::AssetKind::Video,
            path: "media/a.mp4".into(),
        });
        let a = project.alloc_id();
        let b = project.alloc_id();
        project
            .timeline
            .main
            .clips
            .push(Clip::media(a, asset, Ticks(0), Ticks(10), Ticks(0)));
        project
            .timeline
            .main
            .clips
            .push(Clip::media(b, asset, Ticks(10), Ticks(10), Ticks(0)));
        (project, a, b)
    }

    #[test]
    fn modes_and_primary() {
        let (project, a, b) = project();
        let mut sel = Selection::default();
        assert!(sel.is_empty());
        assert_eq!(sel.primary(), None);
        sel.select(&project, &[a], SelectMode::Replace);
        sel.select(&project, &[b, a], SelectMode::Add);
        assert_eq!(sel.clips(), [a, b]);
        assert_eq!(sel.primary(), Some(b));
        sel.select(&project, &[a], SelectMode::Toggle);
        assert_eq!(sel.clips(), [b]);
        sel.select(&project, &[a], SelectMode::Toggle);
        assert_eq!(sel.clips(), [b, a]);
        sel.select(&project, &[a], SelectMode::Replace);
        assert_eq!(sel.clips(), [a]);
        assert!(sel.contains(a) && !sel.contains(b));
        sel.clear();
        assert!(sel.is_empty());
    }

    #[test]
    fn unknown_ids_are_ignored_and_pruned() {
        let (mut project, a, b) = project();
        let mut sel = Selection::default();
        sel.select(&project, &[Id(999), a, a], SelectMode::Replace);
        assert_eq!(sel.clips(), [a]);
        sel.select(&project, &[b], SelectMode::Add);
        project.timeline.main.clips.retain(|c| c.id != a);
        sel.prune(&project);
        assert_eq!(sel.clips(), [b]);
    }

    #[test]
    fn tracks() {
        let (project, ..) = project();
        let mut sel = Selection::default();
        let main = project.timeline.main.id;
        assert!(sel.select_track(&project, Some(main)));
        assert_eq!(sel.track(), Some(main));
        assert!(!sel.select_track(&project, Some(Id(777))));
        assert_eq!(sel.track(), Some(main));
        assert!(sel.select_track(&project, None));
        assert_eq!(sel.track(), None);
        sel.select_track(&project, Some(main));
        // A project whose tracks have different ids drops the stale track selection.
        let mut gone = Project::untitled();
        gone.timeline.main.id = Id(4242);
        sel.prune(&gone);
        assert_eq!(sel.track(), None);
        sel.reset();
        assert_eq!(sel, Selection::default());
    }

    #[test]
    fn parse_modes() {
        assert_eq!(SelectMode::parse("replace"), Some(SelectMode::Replace));
        assert_eq!(SelectMode::parse("add"), Some(SelectMode::Add));
        assert_eq!(SelectMode::parse("toggle"), Some(SelectMode::Toggle));
        assert_eq!(SelectMode::parse("x"), None);
    }
}
