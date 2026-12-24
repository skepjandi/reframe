//! Versions to choose from. Each one is a draft (`drafts.rs`), so nothing is in the project before the
//! user picks one, and picking is one undo step. They stay until the next offer, so that the choice can
//! be changed.
//!
//! To compare them, a few seconds of each are drawn small beforehand and shown in a loop. All loops
//! follow one clock and cost no decoding while they play.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reframe_core::{Project, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_render::options::MIN_PREVIEW_SCALE;
use reframe_render::{CutoutResolver, RenderOptions, Renderer};

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};
use crate::state::EditorState;
use crate::turns::EditReceipt;

/// Pictures of one loop.
pub const PICTURES: usize = 40;
/// Of a loop. The clock in `VersionsDialog.qml` goes by it.
pub const PER_SECOND: i64 = 10;
/// Four loops of 40 pictures stay below 64 MB.
const PIXELS: f64 = 100_000.0;
/// Shown before the first place where the versions differ.
const BEFORE: Ticks = Ticks(TICKS_PER_SECOND / 2);
const WAKE_EVERY: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// The number of its draft.
    pub draft: u32,
    /// What it tries, in a few words.
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub id: u64,
    pub versions: Vec<Version>,
    /// The one that was picked last, and the revision of the project right after.
    picked: Option<(u32, u64)>,
}

impl Offer {
    /// The one that is in the project, as far as nothing else happened since.
    pub fn picked(&self, revision: u64) -> Option<u32> {
        let (draft, at) = self.picked?;
        (at == revision).then_some(draft)
    }
}

#[derive(Default)]
struct Drawn {
    /// Whose pictures these are. A thread that draws for an earlier offer stops.
    offer: u64,
    pictures: BTreeMap<u32, Vec<Arc<Frame>>>,
}

/// The loops of the current offer. Cheap to clone; all clones are the same.
#[derive(Clone, Default)]
pub struct Loops(Arc<Mutex<Drawn>>);

impl Loops {
    fn lock(&self) -> MutexGuard<'_, Drawn> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, offer: u64) {
        *self.lock() = Drawn {
            offer,
            pictures: BTreeMap::new(),
        };
    }

    /// `false`: nobody wants it any more.
    fn add(&self, offer: u64, draft: u32, picture: Arc<Frame>) -> bool {
        let mut drawn = self.lock();
        if drawn.offer != offer {
            return false;
        }
        drawn.pictures.entry(draft).or_default().push(picture);
        true
    }

    /// Picture `n` of a version, or the newest there is.
    pub fn picture(&self, draft: u32, n: usize) -> Option<Arc<Frame>> {
        let drawn = self.lock();
        let pictures = drawn.pictures.get(&draft)?;
        pictures.get(n).or(pictures.last()).cloned()
    }

    /// How many pictures every version has.
    pub fn ready(&self) -> usize {
        let drawn = self.lock();
        drawn.pictures.values().map(Vec::len).min().unwrap_or(0)
    }
}

#[derive(Default)]
pub(crate) struct Versions {
    count: u64,
    offer: Option<Offer>,
    pub(crate) loops: Loops,
}

/// When picture `n` is taken. A version that ends before stands still on its last picture.
fn moment(project: &Project, from: Ticks, n: usize) -> Ticks {
    let last = project.duration().0 - project.canvas.frame_rate.ticks_per_frame().0;
    let at = from.0 + n as i64 * (TICKS_PER_SECOND / PER_SECOND);
    Ticks(at.min(last).max(0))
}

fn draw(
    renderer: &Renderer,
    projects: &[(u32, Project)],
    from: Ticks,
    offer: u64,
    loops: &Loops,
    sink: &EventSink,
) {
    // One picture of each in turn, so that all loops begin together.
    for n in 0..PICTURES {
        for (draft, project) in projects {
            // What cannot be drawn, a missing file for example, is black here as in the player.
            let picture = renderer
                .render_frame(project, moment(project, from, n))
                .or_else(|_| {
                    Frame::filled(2, 2, [0, 0, 0, 255]).map_err(reframe_render::RenderError::from)
                });
            let Ok(picture) = picture else {
                return;
            };
            if !loops.add(offer, *draft, Arc::new(picture)) {
                return;
            }
        }
        if (n + 1) % WAKE_EVERY == 0 || n == 0 {
            sink.send(Event::VersionsDrawn);
        }
    }
}

impl EditorState {
    /// What the user can choose from, without versions that were thrown away meanwhile.
    pub fn offer(&self) -> Option<Offer> {
        let mut offer = self.versions.offer.clone()?;
        let there = |version: &Version| self.draft_project(version.draft).is_ok();
        offer.versions.retain(there);
        (!offer.versions.is_empty()).then_some(offer)
    }

    pub fn loops(&self) -> &Loops {
        &self.versions.loops
    }

    /// Offers finished drafts to choose from, in place of the offer before. The loops begin at `from`,
    /// or shortly before the first place where a version differs from the project.
    pub fn offer_versions(&mut self, versions: Vec<Version>, from: Option<Ticks>) -> Result<()> {
        let mut projects = Vec::new();
        for version in &versions {
            projects.push((version.draft, self.draft_project(version.draft)?.clone()));
        }
        let kept: Vec<u32> = versions.iter().map(|version| version.draft).collect();
        self.withdraw_offer(&kept)?;
        for draft in kept {
            self.mark_offered(draft)?;
        }
        let differs = |(_, project): &(u32, Project)| {
            let (from, _) = self.project().changes_to(project).time_range?;
            Some(Ticks((from.0 - BEFORE.0).max(0)))
        };
        let from = from.or_else(|| projects.iter().filter_map(differs).min());
        self.versions.count += 1;
        let id = self.versions.count;
        self.versions.offer = Some(Offer {
            id,
            versions,
            picked: None,
        });
        self.versions.loops.begin(id);

        let canvas = &self.project().canvas;
        let size = f64::from(canvas.width) * f64::from(canvas.height);
        let options = RenderOptions {
            preview_scale: (PIXELS / size).sqrt().clamp(MIN_PREVIEW_SCALE, 1.0),
            use_proxies: true,
            ..RenderOptions::default()
        };
        let cutout: Option<Arc<dyn CutoutResolver>> = self.cutout.clone();
        let renderer = match cutout {
            Some(cutout) => Renderer::with_cutout_resolver(self.root(), options, cutout)?,
            None => Renderer::new(self.root(), options)?,
        };
        let (loops, sink) = (self.versions.loops.clone(), self.events.sink());
        let from = from.unwrap_or(Ticks::ZERO);
        // Without a thread there are no loops, and the versions can be looked at in the player.
        let _ = std::thread::Builder::new()
            .name("reframe-versions".to_owned())
            .spawn(move || draw(&renderer, &projects, from, id, &loops, &sink));
        Ok(())
    }

    /// Throws away what was offered, except `kept`.
    pub(crate) fn withdraw_offer(&mut self, kept: &[u32]) -> Result<()> {
        self.versions.loops.begin(0);
        let Some(offer) = self.versions.offer.take() else {
            return Ok(());
        };
        for version in offer.versions {
            let there = self.draft_project(version.draft).is_ok();
            if there && !kept.contains(&version.draft) {
                self.discard_draft(version.draft)?;
            }
        }
        Ok(())
    }

    /// Brings a version into the project for the running `turn`, as one undo step. When another one of
    /// the offer is in it and nothing happened since, that one is taken back first.
    pub fn pick_version(&mut self, draft: u32, turn: &str) -> Result<EditReceipt> {
        let gone = || AppError::missing("this version is not offered any more");
        let offer = self.versions.offer.as_ref().ok_or_else(gone)?;
        if !offer.versions.iter().any(|version| version.draft == draft) {
            return Err(gone());
        }
        let before = offer.picked(self.revision);
        if before == Some(draft) {
            return Err(AppError::state("this version is in the project already"));
        }
        let took_back = before.is_some() && self.step_back()?;
        let applied = self.bring_in(draft, turn);
        if applied.is_err() && took_back {
            self.step_forward()?;
        }
        let revision = self.revision;
        if let Some(offer) = &mut self.versions.offer {
            offer.picked = match &applied {
                Ok(_) => Some((draft, revision)),
                Err(_) => before.map(|before| (before, revision)),
            };
        }
        applied
    }

    /// The same when the user decides it later. It is a turn of its own, and can be taken back as one.
    pub fn choose_version(&mut self, draft: u32) -> Result<EditReceipt> {
        let offer = self.offer();
        let known = offer.iter().flat_map(|offer| &offer.versions);
        let label = known.clone().find(|version| version.draft == draft);
        let label = label.map_or_else(String::new, |version| version.label.clone());
        let turn = self.begin_turn("reframe", &label);
        let picked = self.pick_version(draft, &turn);
        self.end_turn(&turn);
        picked
    }
}
