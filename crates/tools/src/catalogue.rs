//! The list of tools, what each may do, and which editor action each one stands for.

use std::fmt::Write;

use reframe_core::{Clip, ClipKind, Ticks};
use reframe_session::state::EditorState;
use reframe_session::turns::AgentEdits;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::apply::{self, MAX_EDITS};
use crate::check::CheckEdit;
use crate::draft::Draft;
use crate::edit::AgentEdit;
use crate::error::{Code, PrivateFolders, Result, ToolError};
use crate::export::Export;
use crate::find::FindMedia;
use crate::graphic::{Done, EditGraphic};
use crate::layers::Locks;
use crate::listen::Listen;
use crate::look::Look;
use crate::page::EditPage;
use crate::read::{GetClips, GetProject, ListCatalog};
use crate::smart::SmartEdit;
use crate::speech::GetTranscript;
use crate::time::show;
use crate::versions::{self, OfferVersions};
use crate::view::{AskUser, History, ShowUser};
use crate::watch::Watch;
use crate::{
    Started, check, draft, export, find, graphic, listen, look, page, read, schema, smart, speech,
    view, watch,
};

/// The tool that lets the user choose. Only where there is a window.
pub const OFFER: &str = "offer_versions";
/// Only for an agent whose helpers make drafts; for others there is nothing to decide.
pub const DRAFT: &str = "draft";
/// A request that is longer than this is a mistake or an attack.
const MAX_ARGUMENTS: usize = 1 << 20;
const MAX_LABEL: usize = 120;

/// What carrying out a call can lead to. Permissions go by this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Reads the project and its media.
    Read,
    /// Changes what the user sees, not the project.
    View,
    /// Changes the project; the user can undo it.
    Edit,
    /// Writes a file outside of the project data.
    File,
    /// Talks to another computer.
    Network,
    /// Costs money.
    Cost,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyEdits {
    /// What this step does, in a few words; the user sees it in the undo menu
    pub label: String,
    /// `revision` of the last answer that described the project
    pub base_revision: u64,
    /// Carried out in order, all or none
    pub edits: Vec<AgentEdit>,
    /// Only tell what would happen
    pub dry_run: Option<bool>,
}

/// One tool, as a provider gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub parameters: Value,
    /// The most its calls can do.
    pub effect: Effect,
}

macro_rules! tools {
    ($($name:literal $variant:ident($args:ty) $effect:ident $description:literal)*) => {
        /// A request that was checked against its schema.
        #[derive(Debug, Clone, PartialEq)]
        pub enum Call {
            $($variant($args),)*
        }

        /// Every tool, always in the same order: providers keep what a request starts with.
        pub fn catalogue() -> Vec<Tool> {
            vec![$(Tool {
                name: $name,
                description: $description,
                parameters: schema::of::<$args>(),
                effect: Effect::$effect,
            },)*]
        }

        impl Call {
            pub fn parse(name: &str, arguments: &Value) -> Result<Call> {
                match name {
                    $($name => arguments_of(arguments).map(Call::$variant),)*
                    _ => Err(ToolError {
                        code: Code::UnknownTool,
                        ..ToolError::unknown("tool", name, [$($name),*])
                    }),
                }
            }

            pub fn name(&self) -> &'static str {
                match self {
                    $(Call::$variant(_) => $name,)*
                }
            }
        }
    };
}

tools! {
    "get_project" GetProject(GetProject) Read
        "The project at a glance: size, length, tracks, and every clip with its number and times. Times are seconds of the timeline; every tool also takes \"1:02.5\", frames (\"375f\") and timecode (\"00:01:02:15\"). Start here, and again when an edit is refused as stale."
    "get_clips" GetClips(GetClips) Read
        "Everything about some clips: every property that `set` can change, effects, keyframes, transitions, links, and which part of the media file they show."
    "find_media" FindMedia(FindMedia) Read
        "The files that can be used, by name, kind or words spoken in them. The times of spoken words are ready to cut with."
    "get_transcript" GetTranscript(GetTranscript) Read
        "What is said, with times: on the timeline as it is cut, or in one media file in its own time. `words_cut_off` are words that a cut goes through. Speech is written down the first time it is asked for, which takes a while."
    "list_catalog" ListCatalog(ListCatalog) Read
        "The exact names of what the editor has: effects with their parameters, filters, transitions, animations, text presets, fonts, properties and more. Never guess a name."
    "look" Look(Look) Read
        "See pictures of the timeline, as they will be exported, or of a media file. Up to 4 moments come as single pictures, more as one sheet with the time above each. For footage you do not know, begin with `per_shot`."
    "watch" Watch(Watch) Read
        "Watch up to 30 seconds move, with sound, of the timeline or of a media file. For what still pictures cannot show: whether a movement is smooth, a cut falls on the beat, an animation looks right. It costs more than `look`, so find the place first."
    "listen" Listen(Listen) Read
        "Measure the sound of the timeline or of a media file: loudness, where there is speech and where not, and the beats of music."
    "check_edit" CheckEdit(CheckEdit) Read
        "Look for mistakes that can be measured: gaps, black or frozen pictures, flashes, words cut through, distorted sound, music over speech, text that is too small, short, cut off or hard to see, wrong length or shape. Also numbers about pace. With `still`, the layers of a design. Use it before you say that you are done."
    "apply_edits" ApplyEdits(ApplyEdits) Edit
        "Change the project. All edits happen in order or none does, and together they are one undo step. Clips are named by their numbers; `as` gives something new a name that later edits of the same batch use as `$name`. Where the main track closes gaps, a cut moves what comes after it: give times as they are at that point of the batch, or work from the end."
    "edit_graphic" EditGraphic(EditGraphic) Edit
        "Draw and animate titles, shapes, diagrams and whole designs: write SVG, then change parts by their ids. Name each for what it is. Pictures of the project go in as `<image href=\"media:12\" …>`. The answer lists the parts from the bottom to the top; `get_clips` gives a graphic back as SVG. Then `look` and `check_edit`."
    "edit_page" EditPage(EditPage) Edit
        "Tables, lists, comparisons, code or app screens as a page of HTML and CSS with `@keyframes`: write it once, then change single elements. No scripts or links; pictures are `media:12`; `data-control=\"Name\"` lets the user change words. Mistakes come back with their line."
    "smart_edit" SmartEdit(SmartEdit) Edit
        "Edits that need to watch or listen to the media first, and take a while: transcribe, remove pauses, cut to music, stabilize and more. One at a time."
    "history" History(History) Edit
        "The last steps and who made them. Can take back what this turn did."
    "show_user" ShowUser(ShowUser) View
        "Show the user a moment or some clips in the editor."
    "ask_user" AskUser(AskUser) View
        "Ask the user one question, only when the answer changes the edit and cannot be found out."
    "offer_versions" OfferVersions(OfferVersions) View
        "Let the user compare 2 to 4 versions side by side and pick one; only that one comes into the project, as one undo step. For what is a matter of taste, such as a title, a look or an opening, when the versions really differ. Not for small edits."
    "draft" Draft(Draft) File
        "Decide about the draft of a helper that edits. It worked in a copy of the project; nothing of it is in the project before you `apply` it. Look at it first. When the project was changed in the same places meanwhile, applying is refused and tells where."
    "export" Export(Export) File
        "Write the finished video into the `exports` folder of the project."
}

fn arguments_of<T: DeserializeOwned>(arguments: &Value) -> Result<T> {
    let size = arguments.to_string().len();
    if size > MAX_ARGUMENTS {
        return Err(ToolError::new(
            Code::InvalidArguments,
            "the arguments are too long",
        ));
    }
    T::deserialize(arguments).map_err(|error| {
        // The text names the field and what was expected, and may repeat a long value.
        let message: String = error.to_string().chars().take(400).collect();
        ToolError::new(Code::InvalidArguments, message)
    })
}

impl Call {
    /// What this very call can lead to.
    pub fn effect(&self) -> Effect {
        match self {
            Call::ApplyEdits(args) if args.dry_run == Some(true) => Effect::Read,
            Call::History(args) if args.undo_own_turn != Some(true) => Effect::Read,
            Call::ApplyEdits(_)
            | Call::EditGraphic(_)
            | Call::EditPage(_)
            | Call::SmartEdit(_)
            | Call::History(_) => Effect::Edit,
            Call::ShowUser(_) | Call::AskUser(_) | Call::OfferVersions(_) => Effect::View,
            Call::Draft(args) => args.effect(),
            Call::Export(_) => Effect::File,
            Call::GetProject(_)
            | Call::GetClips(_)
            | Call::FindMedia(_)
            | Call::GetTranscript(_)
            | Call::ListCatalog(_)
            | Call::Look(_)
            | Call::Watch(_)
            | Call::Listen(_)
            | Call::CheckEdit(_) => Effect::Read,
        }
    }

    /// Carries the call out for `turn`, the running turn of the session. Only
    /// [`crate::policy::Policy`] may ask for that.
    pub(crate) fn start(&self, state: &mut EditorState, turn: &str) -> Result<Started> {
        let folders = PrivateFolders::of(state);
        match self.begin(state, turn) {
            Ok(Started::Work(work)) => Ok(Started::Work(Box::new(move |cancel| {
                work(cancel).map_err(|error| folders.hide(error))
            }))),
            started => started.map_err(|error| folders.hide(error)),
        }
    }

    fn begin(&self, state: &mut EditorState, turn: &str) -> Result<Started> {
        Ok(match self {
            Call::GetProject(args) => Started::Done(read::project(state, args)?),
            Call::GetClips(args) => Started::Done(read::clips(state, args)?),
            Call::FindMedia(args) => find::media(state, args)?,
            Call::GetTranscript(args) => speech::transcript(state, args)?,
            Call::ListCatalog(args) => {
                let args = args.clone();
                let own = match args.of {
                    read::Catalog::BrandKits => state.kits(),
                    read::Catalog::Templates => state.templates(),
                    _ => Value::Null,
                };
                // Looking for fonts reads the disk.
                Started::Work(Box::new(move |_| read::catalog(&args, &own)))
            }
            Call::Look(args) => Started::Work(look::look(state, args)?),
            Call::Watch(args) => Started::Work(watch::watch(state, args)?),
            Call::Listen(args) => Started::Work(listen::listen(state, args)?),
            Call::CheckEdit(args) => Started::Work(check::check(state, args)?),
            Call::ApplyEdits(args) => Started::Done(apply_edits(state, turn, args)?),
            Call::EditGraphic(args) => Started::Done(edit_graphic(state, turn, args)?),
            Call::EditPage(args) => Started::Done(edit_page(state, turn, args)?),
            Call::SmartEdit(args) => {
                label(&args.label)?;
                Started::Job(smart::start(state, turn, args)?)
            }
            Call::History(args) => Started::Done(view::history(state, turn, args)?),
            Call::ShowUser(args) => Started::Done(view::show_user(state, args)?),
            Call::AskUser(args) => Started::Ask(view::ask(args)?),
            Call::OfferVersions(args) => Started::Ask(versions::offer(state, args)?),
            Call::Draft(args) => draft::start(state, turn, args)?,
            Call::Export(args) => Started::Job(export::start(state, args)?),
        })
    }
}

fn label(label: &str) -> Result<()> {
    if label.trim().is_empty() || label.chars().count() > MAX_LABEL {
        let reason = format!("say in 1 to {MAX_LABEL} letters what the step does");
        return Err(ToolError::invalid(reason).at("label"));
    }
    Ok(())
}

fn apply_edits(state: &mut EditorState, turn: &str, args: &ApplyEdits) -> Result<crate::Reply> {
    label(&args.label)?;
    if args.edits.is_empty() || args.edits.len() > MAX_EDITS {
        let reason = format!("a batch has 1 to {MAX_EDITS} edits");
        return Err(ToolError::invalid(reason).at("edits"));
    }
    let dry_run = args.dry_run == Some(true);
    let edits = AgentEdits {
        turn: turn.to_owned(),
        label: Some(args.label.trim().to_owned()),
        base_revision: args.base_revision,
        dry_run,
    };
    let (made, receipt) = state.agent_edit(edits, |state| {
        let locks = Locks::of(state.project());
        let made = apply::run(state, &args.edits)?;
        locks.check(state.project()).map(|()| made)
    })?;
    view::receipt(state, &receipt, &made, dry_run)
}

fn edit_graphic(state: &mut EditorState, turn: &str, args: &EditGraphic) -> Result<crate::Reply> {
    let edits = args.edits.as_ref().map_or(0, Vec::len);
    let (done, revision) = drawn(
        state,
        turn,
        (&args.label, args.base_revision),
        edits,
        |state| graphic::run(state, args),
    )?;
    let parts = |clip: &Clip| graphic::parts(state.project(), clip);
    placed(state, &done, revision, "graphic", parts)
}

fn edit_page(state: &mut EditorState, turn: &str, args: &EditPage) -> Result<crate::Reply> {
    let edits = args.edits.as_ref().map_or(0, Vec::len);
    let (done, revision) = drawn(
        state,
        turn,
        (&args.label, args.base_revision),
        edits,
        |state| page::run(state, args),
    )?;
    // It may have become a graphic.
    let clip = state.project().clip(done.clip);
    if clip.is_some_and(|clip| matches!(clip.kind, ClipKind::Graphic(_))) {
        let parts = |clip: &Clip| graphic::parts(state.project(), clip);
        return placed(state, &done, revision, "graphic", parts);
    }
    placed(state, &done, revision, "page", page::parts)
}

/// Runs the change of one clip as a step of the agent.
fn drawn(
    state: &mut EditorState,
    turn: &str,
    (name, base_revision): (&str, u64),
    edits: usize,
    change: impl FnOnce(&mut EditorState) -> Result<Done>,
) -> Result<(Done, u64)> {
    label(name)?;
    if edits > MAX_EDITS {
        let reason = format!("a batch has at most {MAX_EDITS} edits");
        return Err(ToolError::invalid(reason).at("edits"));
    }
    let edits = AgentEdits {
        turn: turn.to_owned(),
        label: Some(name.trim().to_owned()),
        base_revision,
        dry_run: false,
    };
    let (done, receipt) = state.agent_edit(edits, |state| {
        let locks = Locks::of(state.project());
        let done = change(state)?;
        locks.check(state.project()).map(|()| done)
    })?;
    Ok((done, receipt.revision))
}

/// Where the clip is now and what is in it.
fn placed(
    state: &EditorState,
    done: &Done,
    revision: u64,
    kind: &str,
    parts: impl Fn(&Clip) -> Value,
) -> Result<crate::Reply> {
    let clip = state.project().clip(done.clip);
    let mut out = json!({ "revision": revision, "clip": done.clip.0 });
    out[kind] = clip.map(parts).into();
    if let Some(clip) = clip {
        out["from"] = show(clip.start).into();
        out["to"] = show(Ticks(clip.start.0 + clip.duration.0)).into();
    }
    if !done.notes.is_empty() {
        out["notes"] = json!(done.notes);
    }
    Ok(crate::Reply::json(&out)?.from_others())
}

/// What an action of the editor has to do with the tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Covered {
    /// The tool, and the edit in it, that does the same.
    By(&'static str),
    /// Why an agent cannot do it.
    Left(&'static str),
}

/// For every action of the editor: which tool does it, or why none does. A test compares this with
/// the list of actions, so a new action needs a decision.
pub fn coverage() -> Vec<(&'static str, Covered)> {
    use Covered::{By, Left};
    const PROJECTS: &str = "which project is open is up to the user";
    const SETTINGS: &str = "settings belong to the user";
    const MICROPHONE: &str = "only the user switches the microphone on";
    const VIEW: &str = "how the user looks at the timeline is theirs";
    const FILES: &str = "it takes a path on this computer";
    const BY_HAND: &str =
        "for working on the picture by hand; the operations under it are the same";
    const GESTURE: &str = "for dragging with the mouse";
    vec![
        ("new_project", Left(PROJECTS)),
        ("open_project", Left(PROJECTS)),
        ("save_project", Left(PROJECTS)),
        ("save_project_as", Left(PROJECTS)),
        ("set_project_library", Left(PROJECTS)),
        ("delete_project", Left(PROJECTS)),
        ("recover_project", Left(PROJECTS)),
        ("discard_recovery", Left(PROJECTS)),
        ("recent_projects", Left(PROJECTS)),
        ("forget_recent", Left(PROJECTS)),
        ("discard_changes", Left(PROJECTS)),
        ("shortcuts", Left(SETTINGS)),
        ("rebind_shortcut", Left(SETTINGS)),
        ("reset_shortcuts", Left(SETTINGS)),
        ("undo", By("history")),
        ("redo", Left("an agent makes the edit again instead")),
        ("undo_turn", By("history")),
        ("versions", Left("going back past a turn is up to the user")),
        (
            "restore_version",
            Left("going back past a turn is up to the user"),
        ),
        ("drafts", Left("its helpers tell it which drafts there are")),
        ("look_at_draft", Left(VIEW)),
        ("accept_draft", Left("the user's own decision")),
        ("discard_draft", Left("the user's own decision")),
        ("begin_gesture", Left(GESTURE)),
        ("end_gesture", Left(GESTURE)),
        ("select", By("show_user")),
        ("select_under", Left(GESTURE)),
        ("select_track", By("show_user")),
        ("clear_selection", By("show_user")),
        ("select_all", By("show_user")),
        ("play", By("show_user")),
        ("pause", By("show_user")),
        ("toggle_play", By("show_user")),
        ("seek", By("show_user")),
        ("seek_frame", By("show_user")),
        ("step_frames", By("show_user")),
        ("jump_to_edge", By("show_user")),
        ("set_loop", By("show_user")),
        ("set_snapping", Left(VIEW)),
        ("set_zoom", Left(VIEW)),
        ("zoom_by", Left(VIEW)),
        ("zoom_to_fit", Left(VIEW)),
        ("set_preview_scale", Left(VIEW)),
        ("rename_project", By("apply_edits rename")),
        ("look_at", Left("what the user looks at is up to them")),
        (
            "set_project_kind",
            Left("what opens first is up to the user"),
        ),
        ("set_canvas", By("apply_edits canvas")),
        ("set_aspect", By("apply_edits canvas")),
        ("set_background", By("apply_edits background")),
        (
            "set_color",
            Left("HDR changes the look of the whole project; a person who sees it decides"),
        ),
        ("try_color", Left(SETTINGS)),
        ("set_scopes", Left(SETTINGS)),
        ("set_hdr_view", Left(SETTINGS)),
        ("set_magnet", By("apply_edits magnet")),
        (
            "bundled_assets",
            Left("the media of the project are what the user chose"),
        ),
        ("fonts", By("list_catalog")),
        ("licences", Left("a page for people")),
        ("licence_text", Left("a page for people")),
        (
            "import_bundled",
            Left("the media of the project are what the user chose"),
        ),
        ("search_library", By("list_catalog")),
        ("add_from_library", By("apply_edits add_from_library")),
        ("listen_to_library", Left("for the user's ears")),
        ("set_favourite", Left("the user's own list")),
        ("set_library_folder", Left("the user's own folders")),
        ("suggest_sounds", Left("one tap for the user")),
        (
            "set_credit",
            Left("whose work a file is, only the user knows"),
        ),
        ("credits", Left("for publishing the video")),
        ("import_media", Left(FILES)),
        ("start_import", Left(FILES)),
        ("cancel_import", Left("imports are started by the user")),
        (
            "remove_asset",
            Left("taking files out of the project is up to the user"),
        ),
        ("asset_waveform", By("listen")),
        ("clip_waveform", By("listen")),
        ("add_track", By("apply_edits add_track")),
        ("remove_track", By("apply_edits remove_track")),
        ("reorder_track", By("apply_edits move_track")),
        ("set_track_switch", By("apply_edits set_track")),
        ("add_to_timeline", By("apply_edits add_media")),
        ("add_text", By("apply_edits add_text")),
        ("add_chart", By("apply_edits add_chart")),
        ("set_chart", By("apply_edits set_chart")),
        ("chart", By("get_clips")),
        ("add_sticker", By("apply_edits add_sticker")),
        ("split_at_playhead", By("apply_edits split")),
        ("delete_clips", By("apply_edits delete")),
        ("duplicate_clips", By("apply_edits duplicate")),
        ("trim_clip", By("apply_edits trim")),
        ("move_clip", By("apply_edits move")),
        ("move_clips", By("apply_edits move_by")),
        ("group_clips", By("apply_edits make_compound")),
        ("ungroup_clip", By("apply_edits open_compound")),
        ("link_clips", By("apply_edits link")),
        ("unlink_clips", By("apply_edits unlink")),
        ("sync_link", By("apply_edits sync_link")),
        ("make_group", By("apply_edits group")),
        ("release_group", By("apply_edits ungroup")),
        ("set_follow", By("apply_edits follow")),
        ("set_property", By("apply_edits set")),
        ("get_property", By("get_clips")),
        ("set_keyframe", By("apply_edits keyframes")),
        ("remove_keyframe", By("apply_edits remove_keyframes")),
        ("toggle_keyframe", By("apply_edits keyframes")),
        ("apply_filter", By("apply_edits filter")),
        ("remove_filter", By("apply_edits filter")),
        ("set_lut", By("apply_edits lut")),
        (
            "set_lut_colors",
            Left("only the person who has the table knows what it was made for"),
        ),
        ("set_curves", By("apply_edits curves")),
        ("set_hsl", By("apply_edits hsl")),
        ("add_effect", By("apply_edits add_effect")),
        ("remove_effect", By("apply_edits remove_effect")),
        ("reorder_effect", By("apply_edits move_effect")),
        ("set_transition", By("apply_edits transition")),
        ("remove_transition", By("apply_edits transition")),
        ("set_animation", By("apply_edits animation")),
        ("remove_animation", By("apply_edits animation")),
        ("set_camera_move", By("apply_edits camera_move")),
        ("remove_camera_move", By("apply_edits camera_move")),
        ("put_on_device", By("apply_edits device")),
        ("set_mask", By("apply_edits mask")),
        ("remove_mask", By("apply_edits mask")),
        ("set_chroma_key", By("apply_edits chroma_key")),
        ("remove_chroma_key", By("apply_edits chroma_key")),
        ("start_color_pick", Left("for clicking on the picture")),
        ("pick_color", Left("for clicking on the picture")),
        ("colors_around", Left("for clicking on the picture")),
        ("used_colors", Left("for choosing a colour by hand")),
        ("set_speed", By("apply_edits set")),
        ("reverse", By("apply_edits set")),
        ("freeze_frame", By("apply_edits freeze")),
        ("extract_audio", By("apply_edits extract_audio")),
        ("add_marker", By("apply_edits add_marker")),
        ("move_marker", By("apply_edits move_marker")),
        ("remove_marker", By("apply_edits remove_markers")),
        ("add_pin", Left("notes are what the user tells the agent")),
        ("set_pin", By("apply_edits answer_note")),
        ("remove_pin", Left("only the user deletes a note")),
        ("still_purposes", By("list_catalog")),
        ("add_still", By("apply_edits still")),
        ("copy_still", By("apply_edits still")),
        ("set_still", By("apply_edits still")),
        ("translate_still", By("apply_edits translate_still")),
        ("remove_still", By("apply_edits remove_still")),
        (
            "open_still",
            Left("what the player shows is up to the user"),
        ),
        ("find_moments", By("look")),
        ("close_moments", Left("the search of the interface")),
        ("export_stills", By("export")),
        ("import_captions", By("apply_edits import_captions")),
        ("export_captions", By("get_transcript")),
        (
            "export_timeline",
            Left("the user takes the cut to another program"),
        ),
        ("add_cue", By("apply_edits add_caption")),
        ("update_cue", By("apply_edits set_caption")),
        ("remove_cue", By("apply_edits remove_captions")),
        ("split_cue", By("apply_edits split_caption")),
        ("merge_cues", By("apply_edits join_caption")),
        ("style_cues", By("apply_edits style_captions")),
        ("attach_captions", By("apply_edits attach_captions")),
        ("remove_all_captions", By("apply_edits remove_all_captions")),
        ("set_brief", By("apply_edits brief")),
        ("kits", By("list_catalog")),
        ("use_kit", By("apply_edits brand_kit")),
        ("set_brand", Left("what a kit contains is up to the user")),
        ("save_kit", Left("the kits of the user are theirs")),
        ("delete_kit", Left("the kits of the user are theirs")),
        (
            "import_kit",
            Left("the user chooses files outside of the project"),
        ),
        (
            "export_kit",
            Left("the user chooses files outside of the project"),
        ),
        ("set_default_kit", Left("a setting of the user")),
        (
            "suggest_palette",
            Left("it is a start for the user's own kit"),
        ),
        ("set_teleprompter", By("apply_edits script")),
        ("run_teleprompter", Left("the user reads from it")),
        ("start_smart", By("smart_edit")),
        ("cancel_smart", Left("stopping the turn stops its tools")),
        (
            "follow_motion",
            Left("it needs the playhead on the thing to follow; keyframes do the same"),
        ),
        ("auto_cut", By("smart_edit cut_to_music")),
        ("beat_markers", By("smart_edit mark_beats")),
        ("remove_silences", By("smart_edit remove_silences")),
        ("mark_silences", By("smart_edit mark_silences")),
        ("mark_scenes", By("smart_edit mark_scenes")),
        (
            "attach_track",
            Left("it takes measured motion data; keyframes do the same"),
        ),
        ("stabilize", By("smart_edit stabilize")),
        ("deflicker", By("smart_edit deflicker")),
        ("slowmo", By("apply_edits smooth_slow_motion")),
        ("color_match", By("smart_edit match_color")),
        ("auto_reframe", By("smart_edit follow_subject")),
        ("living_photo", By("smart_edit living_photo")),
        ("find_shorts", By("smart_edit find_shorts")),
        ("add_short", By("apply_edits add_media")),
        ("set_cutout", By("apply_edits cutout")),
        ("transcribe", By("smart_edit transcribe")),
        (
            "cancel_transcription",
            Left("stopping the turn stops its tools"),
        ),
        ("open_graphic", Left(BY_HAND)),
        ("close_graphic", Left(BY_HAND)),
        ("pick_node", Left(BY_HAND)),
        ("pick_nodes", Left(BY_HAND)),
        ("select_nodes", Left(BY_HAND)),
        ("step_node", Left(BY_HAND)),
        ("leave_group", Left(BY_HAND)),
        ("start_drag", Left(BY_HAND)),
        ("drag_to", Left(BY_HAND)),
        ("end_drag", Left(BY_HAND)),
        ("nudge_nodes", Left(BY_HAND)),
        ("arrange_nodes", By("edit_graphic align")),
        ("move_layer", By("edit_graphic order")),
        ("set_layer", By("edit_graphic set")),
        ("add_picture", By("edit_graphic place")),
        ("open_mark", Left("for marking on the picture")),
        ("close_mark", Left("for marking on the picture")),
        ("mark", Left("for marking on the picture")),
        ("mark_back", Left("for marking on the picture")),
        (
            "show_result",
            Left("for choosing by hand; undo brings the old picture back"),
        ),
        ("unused_results", Left("for tidying up by hand")),
        ("delete_unused_results", Left("deletes files of the user")),
        ("draw_node", By("edit_graphic place")),
        ("draw_path", By("edit_graphic")),
        ("pen_end", Left(BY_HAND)),
        ("open_points", Left(BY_HAND)),
        ("close_points", Left(BY_HAND)),
        ("pick_point", Left(BY_HAND)),
        ("pick_points", Left(BY_HAND)),
        ("add_point", By("edit_graphic set")),
        ("nudge_handle", Left(BY_HAND)),
        ("edit_points", By("edit_graphic set")),
        ("edit_gradient", By("edit_graphic set")),
        ("open_crop", Left(BY_HAND)),
        ("close_crop", Left(BY_HAND)),
        ("crop_photo", By("edit_graphic set")),
        ("turn_photo", By("edit_graphic set")),
        ("flip_photo", By("edit_graphic set")),
        ("level_photo", By("edit_graphic set")),
        ("show_original", Left(BY_HAND)),
        ("place_part", By("edit_graphic set")),
        ("open_pick", Left(BY_HAND)),
        ("close_pick", Left(BY_HAND)),
        ("pick_at", By("smart_edit pick_thing")),
        ("pick_in", By("smart_edit pick_thing")),
        ("pick_back", Left(BY_HAND)),
        ("use_pick", By("smart_edit pick_thing")),
        ("open_brush", Left(BY_HAND)),
        ("close_brush", Left(BY_HAND)),
        ("brush_stroke", By("edit_graphic set")),
        ("take_from", Left(BY_HAND)),
        ("clear_brush", By("edit_graphic set")),
        ("turn_brush_over", By("edit_graphic set")),
        ("to_path", By("edit_graphic set")),
        ("set_node", By("edit_graphic set")),
        ("toggle_node_key", Left(BY_HAND)),
        ("style_words", Left(BY_HAND)),
        ("try_motion", Left(BY_HAND)),
        ("add_motion", By("edit_graphic animate")),
        ("set_motion", By("edit_graphic animate")),
        ("remove_motion", By("edit_graphic still")),
        ("templates", By("list_catalog")),
        ("add_template", By("apply_edits add_template")),
        ("controls", By("get_clips")),
        ("set_control", By("apply_edits set_controls")),
        (
            "detach_template",
            Left("the controls are for the user to keep or give up"),
        ),
        (
            "save_template",
            Left("the templates of the user are theirs"),
        ),
        (
            "delete_template",
            Left("the templates of the user are theirs"),
        ),
        ("import_template", Left(FILES)),
        ("export_template", Left(FILES)),
        ("start_batch", Left(FILES)),
        ("save_batch_table", Left(FILES)),
        ("generate_proxies", Left(SETTINGS)),
        ("cancel_proxies", Left(SETTINGS)),
        ("set_use_proxies", Left(SETTINGS)),
        ("start_voiceover", Left(MICROPHONE)),
        ("stop_voiceover", Left(MICROPHONE)),
        ("cancel_voiceover", Left(MICROPHONE)),
        ("model_offer", Left("only the user allows a download")),
        ("download_models", Left("only the user allows a download")),
        ("cancel_download", Left("only the user allows a download")),
        ("delete_model", Left(SETTINGS)),
        ("check_edit", By("check_edit")),
        ("close_check", Left("stopping the turn stops its tools")),
        ("start_dictation", Left(MICROPHONE)),
        ("stop_dictation", Left(MICROPHONE)),
        ("close_dictation", Left(MICROPHONE)),
        ("export_colors", By("export")),
        ("import_vector", Left("only the user picks files")),
        ("save_vector", Left("only the user picks files")),
        ("paste_svg", By("edit_graphic")),
        ("add_page", By("edit_page")),
        ("pages", Left(BY_HAND)),
        ("add_ready_page", Left(BY_HAND)),
        ("import_page", Left("only the user picks files")),
        ("page_words_at", Left(GESTURE)),
        ("page_to_layers", By("edit_page")),
        ("save_page", Left("only the user picks files")),
        ("paste_page", By("edit_page")),
        ("set_page", By("edit_page")),
        ("set_page_element", By("edit_page")),
        ("copy_as", Left("the clipboard is the user's")),
        ("still_to_video", Left(BY_HAND)),
        ("start_export", By("export")),
        ("cancel_export", Left("stopping the turn stops its tools")),
    ]
}

/// The page of the wiki about the tools.
pub fn reference() -> String {
    let mut page = String::from(
        "# Agent Tools\n\n> **Generated** by `UPDATE_REFERENCE=1 cargo test -p reframe-tools --test catalogue`. Do not edit.\n\nWhat an agent can do in an open project, the same in the chat, over MCP and on the command line. How it is built: [Agent Crate](agent-crate.md).\n",
    );
    // Writing to a string cannot fail.
    for tool in catalogue() {
        let _ = write!(
            page,
            "\n## `{}`\n\n{}\n\nEffect: {}.\n\n",
            tool.name,
            tool.description,
            format!("{:?}", tool.effect).to_lowercase()
        );
        arguments(&mut page, &tool.parameters);
    }
    page.push_str("\n## What no tool does\n\n| Action of the editor | Why |\n|---|---|\n");
    for (action, covered) in coverage() {
        if let Covered::Left(why) = covered {
            let _ = writeln!(page, "| `{action}` | {why} |");
        }
    }
    page
}

fn arguments(page: &mut String, schema: &Value) {
    let fields = schema["properties"].as_object();
    let Some(fields) = fields.filter(|fields| !fields.is_empty()) else {
        page.push_str("No arguments.\n");
        return;
    };
    page.push_str("| Argument | Kind | About |\n|---|---|---|\n");
    for (name, field) in fields {
        let about = field["description"].as_str().unwrap_or_default();
        let needed = if required(schema, name) {
            ""
        } else {
            ", optional"
        };
        let _ = writeln!(page, "| `{name}` | {}{needed} | {about} |", kind(field));
    }
    for (name, field) in fields {
        let choices = field["anyOf"]
            .as_array()
            .or(field["items"]["anyOf"].as_array());
        let tagged = |choice: &&Value| choice["properties"]["do"].is_object();
        let choices: Vec<&Value> = choices.into_iter().flatten().filter(tagged).collect();
        if choices.is_empty() {
            continue;
        }
        let _ = write!(
            page,
            "\n`{name}`, by `do`:\n\n| `do` | With | About |\n|---|---|---|\n"
        );
        for choice in choices {
            let word = choice["properties"]["do"]["enum"][0]
                .as_str()
                .unwrap_or_default();
            let with = choice["properties"].as_object().into_iter().flatten();
            let with = with.filter(|(name, _)| *name != "do").map(|(name, _)| {
                let mark = if required(choice, name) { "" } else { "?" };
                format!("`{name}`{mark}")
            });
            let with = with.collect::<Vec<_>>().join(", ");
            let about = choice["description"].as_str().unwrap_or_default();
            let _ = writeln!(page, "| `{word}` | {with} | {about} |");
        }
    }
}

fn required(schema: &Value, name: &str) -> bool {
    let needed = schema["required"].as_array();
    needed.is_some_and(|needed| needed.iter().any(|field| field == name))
}

fn kind(field: &Value) -> String {
    if let Some(words) = field["enum"].as_array() {
        let words = words.iter().filter_map(Value::as_str);
        return words
            .map(|w| format!("`{w}`"))
            .collect::<Vec<_>>()
            .join(", ");
    }
    if field["anyOf"].is_array() {
        let tagged = field["anyOf"][0]["properties"].is_object();
        return if tagged { "object" } else { "number or text" }.to_owned();
    }
    match field["type"].as_str() {
        Some("array") => format!("list of {}", kind(&field["items"])),
        Some(kind) => kind.to_owned(),
        None => "any".to_owned(),
    }
}
