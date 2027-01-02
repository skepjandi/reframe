# App session (`crates/session`)

> **Status: Implemented session API and editor wiring.** The properties, actions and JSON formats below describe the Rust session and are covered by its tests. `main.qml` routes the clip editing panels through validated session actions; current live wiring and known gaps are listed at the end.

## Overview

Two layers, one rule:

| Layer | Where | What it is |
|-------|-------|-----------|
| `EditorState` | `crates/session/src/state.rs` | The editor session in its own crate, `reframe-session`, with no Qt and no `unsafe`. The app, `reframe smart` and the tests drive the same named actions. It holds the open project (a `ProjectStore` with its lock and autosave journal, or an in-memory scratch project), the selection, the playhead, zoom, preview/media/export workers, the audio clock. Unit-tested without a window |
| `Editor` QObject | `crates/app/src/editor.rs` | The one QObject QML talks to (cxx-qt, `org.reframe.app`). Forwards every call to `EditorState`, publishes the JSON snapshots as properties. No project logic lives here |

Supporting modules in `crates/session/src`: `look.rs` (what a choice in a grid looks like), `actions.rs` (editing actions), `smart.rs` (AI actions), `dispatch.rs` (the JSON entry point), `props.rs` (clip properties by path), `snapshots.rs` + `schema.rs` (the published JSON), `preview.rs` (pictures; `providers.rs` and `cpp/frame_provider.cpp` in `crates/app` hand them to QML), `media.rs` (asset facts and the media worker), `export_job.rs` (exports), `recent.rs`, `events.rs`, `selection.rs`, `audio_engine.rs`, `text.rs`, `registries.rs`, `error.rs`.

The invariant: **every project change goes through `EditorState::apply(Operation)`**, which runs the operation through the history (so it is undoable and journaled), prunes the selection, bumps the revision, refreshes cached facts and asks the preview for a new picture. QML never constructs an operation, never does time arithmetic, never touches the project file. Time is `Ticks` (1 tick = 1/705,600,000 s, an integer); pixel geometry (`x`, `width`, `playhead_x`) is computed in Rust from the zoom and published in the JSON, so QML only places things.

History coalescing: one action is normally one undo step. A slider drag is bracketed with `begin_gesture` / `end_gesture`, and edits inside a gesture merge into one step; typing and sliders coalesce without a gesture when consecutive edits carry the same key with less than a second between them (successive `set_property` calls on the same clip+path merge into one step, for example). `undo`/`redo` end the active gesture first.

**Turns of the agent** (`turns.rs`). `begin_turn` returns an id; `agent_edit` runs any editing actions for it on a copy of the project and applies the difference as one undo step, so a batch happens completely or not at all. The batch names the revision the agent last read. The session remembers the last 500 changes and who made them. If someone else changed a clip the batch touches, or the same captions, canvas, markers or track order, the batch is refused with `AppError::Stale`, which says what changed; edits elsewhere are no conflict. The project is kept before the turn's first edit (`versions`). Undo, redo and restoring a version stop the running turn: its later edits are refused.

## The `Editor` QObject

Registered as a QML element `Editor` in the module `org.reframe.app` (`#[qml_element]` in `editor.rs`). cxx-qt gives every property a change signal, so QML binds with `onProjectChanged`-style handlers or plain property assignments.

### Properties

| QML name | Type | Changes when |
|----------|------|--------------|
| `snapshot` | string (JSON) | With `project`; the legacy small summary the first shell skeleton binds to (name, canvas, fps, `duration_secs`, track/clip counts). Kept so existing QML keeps working |
| `message` | string | Every action: empty on success, the error text of the last failed action (cleared by the next successful one) |
| `project` | string (JSON) | Any project change: edits, undo/redo, open/save/rename, recovery |
| `timeline` | string (JSON) | Timeline edits, waveforms and thumbnails that got ready. Not the timeline but [what changed in it](#timeline); `TimelineStore.qml` puts it together |
| `inspector` | string (JSON) | When its content changed: another selection, an edit of the selected clip, or a keyframed value at the playhead |
| `importStatus` | string (JSON) | Progress and result of `start_import` |
| `assets` | string (JSON) | Import/remove, media-worker results (probe, posters, waveforms, failures) |
| `history` | string (JSON) | Every undoable change or undo/redo |
| `registries` | string (JSON) | Never after startup (static tables); published by `refresh()` |
| `exportStatus` | string (JSON) | Export start, progress (at most one event per 50 ms), finish/failure/cancel |
| `shortcuts` | string (JSON) | Keymap loaded from the app config directory; after rebind/reset |
| `recent` | string (JSON array) | When the recent list changes (open/new/save-as touch it) |
| `previewUrl` | string | When a preview picture was published: `image://frames/<generation>`, empty before the first one |
| `playing` | bool | Play/pause |
| `playhead` | string (JSON) | `{playhead, playing, loop_enabled, loop_start, loop_end, load, sound_pending}`, ticks: seek, playback (the audio clock), pause, loop |
| `selection` | string (JSON) | `{clips: [ids], primary: id or null, track: id or null}` |
| `zoom` | string (JSON) | `{pps}`, pixels per second |
| `teleprompter` | string (JSON) | `{position_lines, countdown_seconds, playing, time, duration}` while the script runs; it has its own clock (`run_teleprompter`), independent of the playhead |
| `smartStatus` | string (JSON) | The running smart tool: `{state, tool, done, total, fraction, data, error}` |

Only the snapshots that changed are republished; `poll()` decides which by comparing a `Changed` set the state keeps.

### Invokables

| QML signature | Returns | Does |
|---------------|---------|------|
| `invoke(action, argsJson)` | string (JSON) | Runs any action by name; the return is the [`ActionResult`](#action-results) JSON below |
| `poll()` | — | Handles worker events and the audio clock, then republishes what changed. Called by the notifier whenever a worker reports and by the ticker while playing |
| `refresh()` | — | Republishes every snapshot |
| `undo()`, `redo()` | — | Hot paths; failures appear on `message` |
| `play()`, `pause()`, `togglePlay()` | — | Transport hot paths |
| `seek(time)` | — | Moves the playhead to `time` ticks (clamped to the timeline) |
| `setConfigDir(dir)` | — | Where `recent-projects.json` and `keymap.json` are kept; an empty string clears it |
| `newProject(name, width, height, fps_num, fps_den)` | — | Starts a scratch project in memory (kept for the first shell skeleton; `invoke("new_project", …)` with a folder is the real entry) |

All hot-path invokables return nothing on success; a rejection becomes `message` and (for transport) nothing else. Errors from `invoke` are both in the returned JSON and on `message`.

### Threading

Three worker threads plus a ticker, all owned by the session:

- **Preview** (`reframe-preview`, `preview.rs`) renders the picture at the playhead.
- **Media** (`media.rs`) probes imported files, makes each asset's poster picture and waveform peaks, so import returns at once.
- **Export** (`reframe-export`, `export_job.rs`) runs `reframe_render::export` with progress and cancel.
- **Ticker** (`reframe-tick`) sleeps 16 ms and only wakes the GUI thread while `playing` is true.

Workers report through an event queue; the queue's notifier (installed in `initialize`) queues a `poll()` onto the GUI thread through cxx-qt's `Threading`. `initialize` also registers the image-provider hub and reads `REFRAME_CONFIG_DIR` as the default config directory.

## Action results

`invoke` returns this JSON (serde struct `ActionResult` in `schema.rs`):

```json
{ "ok": true, "error": null, "created": [12, 13], "data": { … } }
```

| Field | Type | Meaning |
|-------|------|---------|
| `ok` | bool | False when the action was refused |
| `error` | string or null | The readable message when `ok` is false (and on `message`) |
| `created` | array of ids | Ids the action created: clips, tracks, assets, markers, cues, effect instances |
| `data` | any JSON | What the action reports: a count, a path, a list. `null` when there is nothing |

## How `invoke` parses arguments

`invoke(action, argsJson)` takes a JSON object of arguments (`null`, omitted or empty string means no arguments). The parsing rules (`dispatch.rs`):

- **Ids** (clips, tracks, assets, markers, uids): a JSON integer **or a decimal string** — a JavaScript number cannot hold every `u64`, so QML may pass `"12345678901234567"`.
- **Times/ticks**: a JSON integer, or a decimal string, or a float with a zero fraction within ±2^53. Everywhere ticks; the one exception is `set_property`, where a property of `type: "seconds"` takes seconds.
- **Numbers**: finite; booleans are real booleans; absent or `null` means "not given".
- **Colours**: `#RRGGBB[AA]` strings.
- **Paths**: a plain path or a `file://` URL (what a QML file dialog returns), percent-decoded, with the leading slash before a Windows drive letter dropped.
- A missing required argument is `"missing argument \"key\""`; a malformed one names the expected type. Unknown action: `"there is no action …"`. Bad JSON: `"the arguments are not valid JSON: …"`.

Every action that edits clips takes `alone` (default false): it then leaves out the clips linked to the named ones or grouped with them.

Every action's refusal is a typed `AppError` (`error.rs`): `Invalid` (a malformed or out-of-range argument), `NotFound` (the thing named does not exist), `State` (the action cannot run now: no folder, nothing selected, export already running), plus pass-through `Store`/`Op`/`Project`/`Render`/`Media`/`Audio`/`Ai`/`Caption`/`Time` errors and `Io { context, source }`. The message is always readable text; nothing panics on input.

## Action reference

Grouped as `ACTIONS` in `dispatch.rs` groups them. "—" in *created/data* means the standard `{ok, error, created: [], data: null}`.

### Session

| Action | Arguments | created / data | Refuses when |
|--------|-----------|----------------|--------------|
| `new_project` | `kind?` (`video` (default), `photo`, `design`), `name?` (default "Untitled", or the name of the photo), `width`, `height` (u32; for a design they may be left out when there is a `purpose`, for a photo they are not used), `purpose?` (id of [what a still is for](./stills.md)), `photo?` (path), `fps_num?` (default 30), `fps_den?` (default 1), `folder?` (path), `discard?` | — | Bad frame rate, canvas or size; a photo that is no picture; a photo without a folder. With `folder` the project is created there; without one it is a scratch project in memory, or in the library on a phone. On failure the current project stays open and nothing is left on the disk |
| `open_project` | `folder` (path) | data: `missing_media` `[{asset, path}]`, `migrated_from` (number or null), `unavailable` `[{clip, what, id}]` (effects and animations this build does not have; kept, but not drawn), `recoverable_ops` (count), `journal_damaged` (bool) | The folder is not a project, or is locked by another process, or is already open ("that project is already open") |
| `save_project` | — | — | Scratch project: "this project has no folder yet; use save_project_as" |
| `save_project_as` | `folder` (path) | — | The project already has a folder; the store cannot be created there |
| `recover_project` | — | data: `applied`, `journal_damaged`, `stopped_early` | Scratch project: "there is nothing to recover". The window offers it after `open_project` reports `recoverable_ops`. Until then every edit and save is refused with data `{recovery: count}` and no `last_error`; the window then asks again |
| `discard_recovery` | — | — | "there is nothing to discard" |
| `recent_projects` | — | data: the recent list `[{path, name, folder, exists, modified, poster}]` (same as the `recent` property); `folder` is the project folder's own name | — |
| `forget_recent` | `folder` (path) | — | — (a missing config directory is fine) |

### History

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `undo` | — | data: `{done: bool}` | `done` is false when the history was empty; also ends an active gesture |
| `redo` | — | data: `{done: bool}` | |
| `undo_turn` | `turn` | data: `{steps}` | Takes a whole turn of the agent back; refused when something was edited after it |
| `versions` | — | data: `{versions: [{id, turn, label, made_at}]}` | The project before each turn, newest first; still there after a restart |
| `restore_version` | `version` | — | Goes back to one of them, as one undoable step |
| `drafts` | — | data: `{drafts: [{number, agent, label, made_at, finished}]}` | Copies of the project that others work in ([project format](project-format.md)); still there after a restart |
| `look_at_draft` | `draft`? | — | Shows a draft in the player, or the project again; changes nothing |
| `accept_draft` | `draft` | — | Brings a draft into the project as one undoable step. Refused, with what clashes, when both changed the same thing |
| `discard_draft` | `draft` | — | Throws a draft away |
| `begin_gesture` | — | data: `{gesture: id}` | Every edit until `end_gesture` merges into one undo step |
| `end_gesture` | — | — | |

### Selection

| Action | Arguments | Notes |
|--------|-----------|-------|
| `select` | `clips?` (array of ids, default none), `mode?` `"replace"` \| `"add"` \| `"toggle"` (default replace) | |
| `select_under` | `x`, `y` in canvas pixels | A click on the picture: selects the topmost clip there at the playhead, or nothing; data: `{clip: id \| null}`. Of a graphic only what is drawn counts; clips on locked and hidden tracks and adjustment layers are passed over |
| `select_track` | `track?` (id or null) | Selects a track's clips; null clears it. "that track does not exist" |
| `clear_selection` | — | |
| `select_all` | — | Every clip on every track |

### Transport and view

| Action | Arguments | Notes |
|--------|-----------|-------|
| `play` | — | "the timeline is empty, there is nothing to play"; audio-device failures pass through |
| `pause` | — | Cannot fail |
| `toggle_play` | — | |
| `seek` | `time` (ticks) | Clamped to `[0, duration]` |
| `seek_frame` | `frame` (i64) | Frame number of the project's frame rate; negative goes to 0 |
| `step_frames` | `frames` (i64) | Whole frames, exact integer time; "that is too many frames" on overflow |
| `jump_to_edge` | `forward?` (bool, default true) | Previous/next clip edge or marker; beyond the last one the end, before the first the start |
| `set_loop` | `enabled?` (default true), `start?`/`end?` (ticks, both or neither) | Without a range: the span of the selected clips, else the whole project. "the loop must start at or after 0, end after it starts and stay inside the project" |
| `set_snapping` | `on?` (default true) | |
| `set_zoom` | `pps` (f64) | Pixels per second, clamped 1..4000 (default 80) |
| `zoom_by` | `factor` (f64 > 0) | Multiplies the zoom |
| `zoom_to_fit` | `width` (f64 px > 0) | Whole project in `width` pixels; empty timeline resets to the default zoom |
| `set_preview_scale` | `scale` (0.05..1) | "the preview scale must be 0.05 to 1" |

### Project

| Action | Arguments | Notes |
|--------|-----------|-------|
| `rename_project` | `name` (string) | |
| `set_project_kind` | `kind` (`video`, `photo`, `design`) | what is shown first when the project is opened; one undo step |
| `set_canvas` | `width`, `height` (u32), `fps_num?`/`fps_den?` (`fps_den` needs `fps_num`) | Keeps the background |
| `set_aspect` | `preset` (aspect id, see registries), `long_side?` (u32, default: the canvas's current longer side) | "there is no aspect preset …" |
| `set_background` | `background` (JSON object: the core `Background` — solid colour, blurred copy or image) | |
| `set_color` | `color` (JSON object: the core `ColorSettings`: `range` `normal` or `hdr`, `precision` `standard` or `high`, `blending` `classic` or `light`; what is left out is the default) | One undo step |
| `try_color` | `color?` (as in `set_color`; none ends it) | The player shows the project with these colours. The project does not change; `set_color` ends the trial |
| `set_scopes` | `on?` (default true) | Measure the preview, for `image://scopes/…` |
| `set_hdr_view` | `window?`, `marks?` (default false) | For an HDR project: keep the light of the preview, for `image://frames/hdr/…`, and draw stripes over everything brighter than white |
| `set_magnet` | `on?` (default true) | Magnetic timeline: clips close gaps on delete/move |

### Assets

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `start_import` | `paths`, `picked?` (bool) | data: `{batch}` | The same as `import_media` on a worker (`import_job.rs`), one file at a time; batches wait for each other. The `importStatus` property reports `{state, batch, name, files, file, fraction, created, failed}`. Each file becomes one undo step when it is there. `picked` moves a file out of the folder `reframe-imports`, where a phone's picker put a copy for us |
| `cancel_import` | none | none | Stops within one 4 MB block and drops what waits. Files that arrived stay; nothing half copied is left |
| `import_media` | `paths` (array of paths, or one string) | created: the new asset ids; data: `{failed: [{path, error}]}` | Copies into `media/` and registers the asset; one bad file never stops the others. Scratch project: "save the project to a folder before importing media". Probing, posters and waveforms happen on the media worker |
| `fonts` | none | data: `{families}` | The bundled families and the ones installed on the device (looked up once, on the first call) |
| `remove_asset` | `asset` (id) | created: none | Core refuses when clips still use it |
| `asset_waveform` | `asset` (id), `buckets?` (u32, default 400) | data: `{peaks: [[min, max], …]}` | Uses the worker's peaks when they match, else decodes. Missing file or asset fails |
| `bundled_assets` | none | data: `{installed, packs}` | Lists the local generated starter packs and their asset keys; `installed` is false when the pack directory is unavailable |
| `licences` | none | data: `{installed, error, target, components}` | Lists the licence texts in the `licenses/` folder beside the app (`components` sorted by kind then name, each with `name, version, license, kind, source, files, libraries`); without a usable folder it lists the built-in reframe licence with `installed` false, and `error` is set when the index itself is broken |
| `licence_text` | `file` (a path listed in the catalogue) | data: `{text}` | Reads one licence file as UTF-8; a path not listed in the index is refused, so the dialog cannot read arbitrary files |
| `import_bundled` | `key` (catalog key) | created: the new asset id | Copies a bundled LUT or PNG, or a sound of the library, into `media/` through `import_media`; templates are data files and are not imported as media |
| `search_library` | `kind?` (`icon`, `shape`, `background`, `sound`, `music`, `sticker`, `favourite`, `own`), `query?` | data: `{items: [{key, name, kind, group, path, favourite}], folders}` | At most 240, names that begin with the words first ([Library](./library.md)) |
| `add_from_library` | `key`, `at?` (ticks, default playhead), `colors?` (`#rrggbb`, with spaces between) | created: clips | One undo step, its file included |
| `listen_to_library` | `key?` | — | Plays a sound once without changing the project; without `key` it stops |
| `set_favourite`, `set_library_folder` | `key` or `folder`, `on?` | — | Kept in `library.json` of the app's settings folder |
| `suggest_sounds` | — | created: clips | Quiet effects on transitions, cuts and entrances |
| `set_credit` | `asset`, `title?`, `author?`, `licence?`, `source?` | — | Whose work a file is; all empty removes it |
| `credits` | — | data: `{used: [{asset, name, terms, credit}], text}` | For the files the video uses. `start_export` with `credits: true` writes `text` beside the video |
| `clip_waveform` | `clip` (id), `buckets?` (default 200) | data: `{peaks: …}` | The span the clip plays (trim, speed, reverse applied). "that clip makes no sound" |

### Tracks

| Action | Arguments | Notes |
|--------|-----------|-------|
| `add_track` | `kind` `"overlay"` \| `"audio"` (`"main"` is refused: "the main track always exists"), `index?` (u32) | |
| `remove_track` | `track` (id) | The main track cannot be removed (core) |
| `reorder_track` | `track` (id), `index` (u32) | Position within its group |
| `set_track_switch` | `track` (id), `switch` `"locked"` \| `"muted"` \| `"hidden"` \| `"solo"`, `on?` (default true) | | Locked tracks refuse clip add/move/trim/split/delete/duplicate with "track is locked"; solo applies to audio tracks and hidden to picture tracks |

### Clips

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `add_to_timeline` | `asset` (id) or `assets` (ids), `track?`, `start?` (ticks, default the playhead) | created: the clip ids | Several assets are one undo step: pictures follow one another, sounds all begin at `start`. With neither `track` nor `start` pictures go behind the main clip at the playhead, and the playhead goes to the last of them, so what is added one after another keeps its order. Without an explicit `start`, the playhead moves to the end of the added clips so the next default add follows them; explicit starts leave it unchanged. Video/images onto the main (or given) track; sounds onto the given track or a free audio track, else a new one; stills last 5 s. A LUT is refused ("a LUT is applied to a clip's color settings"); missing or unreadable assets are refused |
| `add_text` | `text?` (default "Text"), `preset?` (text-preset id), `track?`, `start?` (default the playhead), `duration?` (default 3 s) | created: the clip id | Font size defaults to 7% of the canvas's shorter side; the overlay track is a free one, else a new one on top |
| `add_sticker` | `asset` (id, image or video), `track?`, `start?`, `duration?` | created: the clip id | |
| `split_at_playhead` | `clip?` or `clips?` (ids) | created: the new clip ids | `clips` cuts exactly those; otherwise `clip`, else the selected clips under the playhead, else every clip under it; only strictly inside cuts. "there is no clip under the playhead to split" |
| `delete_clips` | `clips?` (ids, default the selection), `ripple?` (default true) | | "select a clip first" |
| `duplicate_clips` | `clips?` | created: the new ids | Each copy goes to the first free place after its original |
| `move_clips` | `clips` (ids), `delta` (ticks) | | Moves them together, keeping their distances |
| `group_clips` | `clips?` | created: the compound clip | Turns the clips, which lie on one track of pictures, into one compound clip |
| `ungroup_clip` | `clip?` | created: the clips | Puts the parts of a compound clip back |
| `trim_clip` | `clip` (id), `edge` `"head"` \| `"tail"`, `delta` (ticks), `ripple?` (default false), `snap?` (default false) | | With `snap`, the edge is pulled to a nearby clip edge, marker or the playhead first (8 screen pixels at the current zoom). An edge pulled past the other one stops where one frame is left |
| `move_clip` | `clip` (id), `track?` (default its own), `start` (ticks), `snap?` | | With `snap`, either edge is pulled to a nearby target |

### Properties and keyframes

`clip?` everywhere means "the named clip, else the primary selected one" ("select a clip first"). Paths are the inspector's `path` strings (see [Inspector sections](#inspector-sections)). Values are what the inspector's `type` says: numbers, seconds for `type: "seconds"`, booleans, choice strings, `#RRGGBB[AA]` colours, text.

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `link_clips` / `unlink_clips` | `clips?` (ids, default selection) | | Unlinking needs a linked clip |
| `sync_link` | `clip?` | | Moves the clips linked to it back in sync |
| `make_group` | `clips?`, `name?` | created: the group id | Moves together from now on. `group_clips` makes one compound clip instead |
| `release_group` | `clip?` | | The outermost group around the clip |
| `set_follow` | `clips?` or `marker`, `on?` (default true) | | Keep the place on the main-track clip below. New titles and stickers over a clip, and markers, start with it on |
| `set_property` | `clip?`, `path` (string), `value` (JSON) | — | On a keyframed property with the playhead inside the clip, sets a keyframe at the playhead instead. Successive edits of the same clip+path merge into one undo step |
| `get_property` | `clip?`, `path` | data: the current value (keyframes sampled at the playhead) | |
| `set_keyframe` | `clip?`, `path`, `value?` (default the current value), `interpolation?` (`"linear"`, `"hold"`, `"ease_in"`, `"ease_out"`, `"ease_in_out"` or a cubic object) | created: none | "move the playhead inside the clip to add a keyframe" |
| `remove_keyframe` | `clip?`, `path` | | "…has no keyframe at the playhead" |
| `toggle_keyframe` | `clip?`, `path` | | Adds if there is none at the playhead, else removes |

### Looks

| Action | Arguments | Notes |
|--------|-----------|-------|
| `apply_filter` | `clip?`, `filter` (filter id), `intensity?` (0..1, default 1) | "there is no filter …" |
| `remove_filter` | `clip?` | |
| `add_effect` | `clip?`, `effect` (effect id), `params?` (object `{name: number or bool}`) | Params are validated against the effect's schema: `bool` takes a number or bool (non-zero is true), `int`/`seed` need whole numbers, `float`/`angle` any finite number. Unknown effect or parameter, or out of range, is refused. The instance's `uid` is in `created` |
| `remove_effect` | `clip?`, `uid` (the effect instance id) | |
| `reorder_effect` | `clip?`, `uid`, `index` (u32) | Effects render in list order |
| `set_transition` | `clip?`, `edge` (`"head"` \| `"tail"`), `kind` (transition id), `duration?` (ticks, default 0.5 s, shortened to fit the clip) | "there is no transition …" |
| `remove_transition` | `clip?`, `edge` | |
| `set_animation` | `clip?`, `slot` (`"in"` \| `"out"` \| `"loop"`), `animation` (id from `animations_in_out` / `animations_loop`), `duration?` (ticks, default 0.5 s, clamped to the clip) | "there is no In animation …" |
| `remove_animation` | `clip?`, `slot` | |
| `set_camera_move` | `clip?`, `preset` (id from `camera_presets`, or `travel`), `from?`, `to?`, `still_text?` | An animation over the whole clip in place of the one there. `travel` needs a node of a graphic in `from` or `to`. `still_text` sets the depth of the texts in a graphic to 0 |
| `put_on_device` | `clip?`, `model?` | Shows the clip on the screen of a `phone`, `phone_punch_hole`, `tablet`, `laptop` or `monitor`; without a model the one that suits its shape. The sound of a video goes on in an audio clip of its own, which moves with it. On a clip that has a device it changes the model. Afterwards `device.*` can be read and set like other properties |
| `remove_camera_move` | `clip?` | In a clip without a move, as from older projects, it removes the keyframes of place, size and turn |
| `set_lut` | `clip?`, `lut?` (asset id; none removes it) | |
| `set_lut_colors` | `lut` (asset id), `colors` (JSON object: `input` and `output`, each `normal`, `hlg` or `pq`; what is left out is `normal`) | for every clip that uses the look |
| `set_curves` | `clip?`, `curves` (`{master, red, green, blue}`, each a list of `{x, y}`) | |
| `set_hsl` | `clip?`, `shift` (`{range, hue, saturation, luminance}`) | One colour range at a time |
| `follow_motion` | `overlay?` (default the primary selection) | Moves a sticker or text with what is under it |
| `set_mask` | `clip?`, `shape` (`linear`, `mirror`, `circle`, `rectangle`, `heart`, `star`) | An existing mask keeps its place, size and softness; a new one covers the middle 60% |
| `remove_mask` | `clip?` | |
| `set_chroma_key` | `clip?`, `color?` (default green), `intensity?` (0..100, default 40), `shadow?` (0..100, default 0) | |
| `remove_chroma_key` | `clip?` | |
| `start_color_pick` | `clip?`, `on?` (default true) | The player shows the clip alone in the colours its key works on, until `pick_color` or `on: false`. The project does not change |
| `pick_color` | `x`, `y` (0..1 across the player's picture) | data: `{color}`; ends the pick |
| `colors_around` | `x`, `y`, `reach?` (default 4) | data: `{colors}`, row by row, null outside of the picture. For a magnifier; changes nothing |
| `used_colors` | | data: `{colors}`: at most 24 of the project, the most used first, without those of the brand kit |

### Charts, templates and batches

| Action | Arguments | What it does |
|--------|-----------|--------------|
| `add_chart`, `set_chart`, `chart` | `data` (a table), `set`, `clip?` | Adds a chart, changes one, reads it as a table |
| `templates` | none | data: `templates[]{id, name, description, own, duration, controls[]}` |
| `add_template` | `template` (id), `values?`, `track?`, `start?`, `duration?` | Adds a graphic from a template. A picture control named Logo takes the first logo of the brand kit |
| `controls`, `set_control` | `clip?`; `name`, `value` | What a graphic or a page lets one change, and why a page is not shown |
| `add_page`, `set_page`, `set_page_element` | `html`, `start?`; `clip?`, `html`; `clip?`, `element`, `html` | Puts a [page](./project-format.md#pages) on the timeline for as long as it moves, replaces it, replaces one element by its `id` |
| `page_to_layers` | `clip?` | Puts a graphic in the place of a page. `data.layers` counts them, `data.notes` says what is not as it was |
| `page_words_at` | `clip?`, `x`, `y` | `data.name` of the words at a place of the canvas, for `set_control` |
| `pages`, `add_ready_page` | none; `page`, `start?` | The pages that come with reframe (`assets/pages`), and adding one. data: `pages[]{id, name, description}` |
| `import_page`, `paste_page` | `path`, `credit?`, `start?`; `text` | A [page from elsewhere](./html-pages.md#pages-from-elsewhere). data: `notes[]`, what was left out |
| `save_page` | `clip?`, `path` | One `.html` file with the pictures in it. data: `notes[]` |
| `detach_template` | `clip?` | Makes it a plain graphic |
| `save_template`, `delete_template` | `name`; `template` | The user's own, in `templates/` of the config folder |
| `import_template`, `export_template` | `path` | A template as a file |
| `save_batch_table` | `path` | A table with all columns and one row, to fill in |
| `start_batch` | `table` (path), `output` (folder), and the options of `start_export` | One video per row, with the progress and cancel of an export |

### Inside of a graphic

One graphic can be open (`crates/session/src/drawing/`): a tap on the picture is then for its nodes. Points are canvas pixels. The geometry is `reframe_core::graphic::arrange`, pure functions that give ordinary operations; the session only holds what is open, selected and being dragged. Selecting another clip closes the graphic.

| Action | Arguments | What it does |
|--------|-----------|--------------|
| `open_graphic` | `clip?` | Opens a graphic. A text or sticker becomes one that looks the same |
| `close_graphic` | none | |
| `pick_node` | `x`, `y`, `reach?`, `add?`, `enter?` | Selects the topmost node there, within `reach`. `enter` (a double click) goes into a group; data `type` says that a text wants to be typed in |
| `pick_nodes` | `x`, `y`, `x2`, `y2`, `add?` | Selects what an area touches |
| `select_nodes` | `nodes` or `all`, `add?` | From the list of layers |
| `step_node` | `back?` | The next node, for the keyboard |
| `leave_group` | none | One step out: of a group, of the selection, of the graphic |
| `start_drag`, `drag_to`, `end_drag` | `grip` (`move`, `resize`, `rotate`, `pivot`), `side_x?`, `side_y?`, `x`, `y`; then `x`, `y`, `uniform?`, `centered?`, `snap?`, `grid?` (canvas pixels between its lines) | A drag is one undo step. Every step is worked out from the start of the drag, so nothing adds up. Data `guides`: lines `[x1, y1, x2, y2]` for what it caught on |
| `nudge_nodes` | `dx`, `dy` | In units of the graphic |
| `arrange_nodes` | `how` | `left`, `center`, `right`, `top`, `middle`, `bottom`, `spread_across`, `spread_down`, `front`, `forward`, `backward`, `back`, `group`, `ungroup`, `unite`, `subtract`, `intersect`, `exclude`, `flatten`, `mask` (the upper one cuts the others), `release_mask`, `duplicate`, `delete`, `cut`, `copy`, `paste`, `copy_style`, `paste_style` |
| `move_layer` | `node`, `parent?`, `index` | Another place in the tree; it stays where it is seen |
| `set_layer` | `node`, `set` (`name`, `hidden`, `locked`) | |
| `draw_node` | `tool`, `x`, `y`, `x2`, `y2`, `uniform?`, `picture?` | Draws from corner to corner, or in the usual size for a click. Without an open graphic it makes one at the playhead |
| `draw_path` | `points` (`{at, before?, after?}`), `closed?`, `from?` | The pen. With `from`, an end as `pen_end` gives it, the selected path goes on from there |
| `pen_end` | `x`, `y`, `reach?` | Data: `end` and `at` of an open line near the pointer, or `end: null` |
| `open_points`, `close_points` | `node?` | Shows the points of a path or shape in `graphic.points`. A shape becomes a path when one is changed, not before |
| `pick_point`, `pick_points` | like `pick_node`, `pick_nodes` | Data: `found` is `handle` (with `side`), `point`, `line` or null. `select_nodes` with `all`, `step_node`, `nudge_nodes`, `leave_group` and `arrange_nodes` `delete` are about points while they are shown |
| `add_point` | `x`, `y`, `reach?` | On the line; it looks as before |
| `nudge_handle` | `side` (`before`, `after`), `dx`, `dy` | Of the chosen points |
| `edit_points` | `how` (`corner`, `smooth`, `symmetric`, `add`, `delete`, `cut`, `join`, `close`, `reverse`, `simplify`), `within?` | `simplify` goes at most `within` canvas pixels off the line. Dragging: `start_drag` with the grip `points` or `handle` (`side?`; without one both are pulled out of a corner); `centered` parts the handles |
| `edit_gradient` | `path` (as in `graphic.gradients`), `how` (`start`, `end`, `stop`, `add`, `remove`, `color`), `index?`, `x?`, `y?` or `at?`, `color?` | data: `{index}`. A stop stays between those beside it |
| `open_crop`, `close_crop` | `node?` | While a picture is cropped the player shows all of it, and `graphic.crop` says where the crop is. In a photo project the page is as large as the photo meanwhile, and gets as large as what is left. Everything until `close_crop` is one undo step; selecting something else closes it |
| `crop_photo` | `left?`, `top?`, `right?`, `bottom?` (parts of the picture), `ratio?` (width by height) | Sides that are given move, the others stay, or follow with a `ratio`. Both sides of an axis move the crop |
| `turn_photo`, `flip_photo`, `level_photo` | `left?`; `down?`; `degrees?` or `x`, `y`, `x2`, `y2` | A line on the canvas becomes level or upright, whichever is nearer |
| `place_part` | `part`, `x?`, `y?`, `width?`, `height?`, `rotation?` (canvas), `feather?` | A changed part of the selected picture, from `graphic.parts` |
| `open_brush`, `close_brush` | `for`: `layer`, `part`, `cutout`, `painting`, `clone` or `heal`; `part?` | The brush paints on the selected layer until something else is selected. `part` without a number adds a part; `painting` without a painting selected adds one. `graphic.brush` says what is open. A part in which nothing is changed yet is shown in a colour |
| `brush_stroke` | `points` ([x, y, pressure] on the canvas), `size?` (canvas pixels), `softness?`, `strength?`, `erase?`, `color?`, `on?` | A stroke, or with `on` the next points of the one that is being drawn. All of a stroke is one undo step |
| `take_from` | `x`, `y` | Where `clone` and `heal` copy from. The next stroke says how far away that is, and later ones keep it |
| `clear_brush`, `turn_brush_over` | `full?` | Takes all strokes away; swaps what a mask shows and hides |
| `show_original` | `on?` (default true) | The player shows pictures without what was done to their colours. The project does not change |
| `to_path` | | Shapes, and texts in one colour without outline, shadow or box, become paths |
| `set_node`, `toggle_node_key` | `path`, `value` | A row of the inspector, for all selected nodes that have it. What is animated gets a key at the playhead |
| `style_words` | `from`, `to`, `set` | A look for some letters of the selected text |
| `try_motion` | `preset?`, `slot?`, `part?` | Shows an animation on the player without changing anything |
| `add_motion`, `set_motion`, `remove_motion` | `preset`, `slot`; `animation`, `set`; `animation` | `set` takes the fields of the project file, or `from` and `to` as dragged on the bars |

### Speed and audio

| Action | Arguments | Notes |
|--------|-----------|-------|
| `set_speed` | `clip?`, `rate` (0.01..100) | Same as `set_property path:"speed"` |
| `reverse` | `clip?`, `on?` (default true) | |
| `freeze_frame` | `clip?` (default the primary selection, else the clip under the playhead), `duration?` (ticks, default 2 s) | Holds the picture at the playhead, splitting the clip there |
| `extract_audio` | `clip?` | Mutes the original and adds the sound as an audio clip |

### Markers

| Action | Arguments | created |
|--------|-----------|---------|
| `add_marker` | `label?` (default ""), `time?` (default the playhead), `color?` (default green) | the marker id; without a label, that of the marker that is there already |
| `move_marker` | `marker` (id), `time` (ticks) | |
| `remove_marker` | `marker` (id) | |

### Stills

[Stills](./stills.md) are pictures that belong to the project and are not in the video.

| Action | Arguments | Result | Notes |
|---|---|---|---|
| `still_purposes` | | data: `{id, name, sizes, formats, count, megabytes, source, checked}[]` | What a still can be for, with the rules |
| `add_still` | `purpose?`, `width?` and `height?`, `name?`, `at?` (ticks), `template?`, `title?`, `set?` | created: the still, its graphic and its picture | Opens it in the player |
| `copy_still` | `still`, `purpose?`, `width?` and `height?` | created: the still and its graphic | The same design in another size; opens it |
| `set_still` | `still`, `name?`, `width?` and `height?`, `purpose?` (empty: none), `slices?`, `set?`, `background?`, `guides?` (`{x: [], y: []}`), `index?` | | With `slices` the size of one of them stays |
| `translate_still` | `still`, `language`, `words` (`{node, text}[]`) | | All words of the language; none remove it |
| `remove_still` | `still` | | |
| `open_still` | `still?`, `language?` | | The player shows it and its graphic is selected; without one the video is back |
| `look_at` | `x`, `y` (left top corner in pixels of the still), `scale` (pixels to draw for one of the still), `width`, `height` (pixels to draw); nothing for all of it | Only the player: the project stays as it is |
| `find_moments`, `close_moments` | `eyes?` | `eyes` and the model for faces is not here (an offer) | Looks for good moments in the background; `project.still_moments` follows. Its `eyes` says whether people have their eyes open in them, which it finds out whenever the model is here |
| `export_stills` | `folder`, `stills?` (ids), `format?` (`png`, `jpeg`, `webp`, `svg` or `pdf`), `layers?` (of one still), `scale?`, `camera?` (`none`, `without_place` or `all`), `anyway?`, `replace?` | | Runs as an export (`exportStatus`). Nothing is written when something is wrong. `exportStatus.notes` says what in the files is not as in the project |
| `copy_as` | `format` (`png` or `svg`), `scale?` | `file` or `text`, `notes` | The selected layers, or all of the open graphic, for the clipboard: a PNG among the temporary files that the caller deletes, or a text |
| `still_to_video` | `still?` | | Puts a copy of a still on the timeline at the playhead |
| `paste_svg` | `text` | `notes` | An SVG into the open graphic, or onto the timeline when none is open. The checks of an import apply |

### Captions

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `import_captions` | `text` (string) **or** `path` (file), `format` (`srt`, `vtt`, `lrc`, `ass`; with `path` the extension is the default), `replace?` (default false), `lane?` (0..3, default 0), `language?` | created: the cue ids; data: `{cues: count}` | Oversized files are refused |
| `export_captions` | `format`, `path?` (writes the file), `lane?` (0..3, default all lanes) | data: `{format, text}`, or `{format, path}` when `path` was given | "the project has no captions" |
| `export_timeline` | `path`, `draw?` (`nothing`, `graphics`, `effects`) | data: `{path, lost: [{text, count, first}], drawing}` | Writes the cut as an OpenTimelineIO file ([Timelines for Other Editors](./timeline-export.md)). The project has to have a folder. `lost` names what does not go along, `first` in ticks |
| `add_cue` | `text?` (default "Caption"), `start?`/`end?` (seconds, default playhead and 2 seconds later), `lane?` (0..3, default 0), `language?` | created: cue id. Inside a clip with sound the caption belongs to that clip | |
| `update_cue` | `cue` (id), `clip?`, `text?`, `start_ticks?`/`end_ticks?` or `start?`/`end?` (seconds), on the timeline | | `clip` says on which clip the caption was edited, when several show it |
| `remove_cue` | `cue` (id) | | |
| `split_cue` | `cue` (id), `clip?`, `at?` (seconds, default playhead) | created: new cue id | The split point must be strictly inside the cue |
| `merge_cues` | `cue` (id) | | Merges this cue with the next cue |
| `style_cues` | `cues?` (ids, default all), `style?` (CaptionStyle or null to clear) | | |
| `attach_captions` | `preview?` (default false) | data: `{attached, shortened, left, clips}`. Ties timeline cues to the clip they are heard on: main track first, then sound tracks, then overlays, none that is muted. `preview` only counts | "no caption lies on a clip with sound" |
| `remove_all_captions` | — | created: none | "the project has no captions" |
| `set_brief` | `purpose?`, `audience?`, `platform?`, `tone?` (500 letters), `length?` (ticks), `aspect?` (preset id), `must_include?`, `must_avoid?`, `notes?` (20 texts), `reference?` (id of a video, 0 for none) | | What the video is for. An empty value clears a part; what the user sets, an agent leaves alone |
| `set_teleprompter` | `script?`, `speed?` (hundredths of lines/s), `font_size?`, `mirror?`, `countdown_seconds?` (0..60) | | Validated, undoable settings |
| `run_teleprompter` | `play?`, `time?` (ticks), `lines?` (how many the script takes on this screen) | | Runs the script's own clock: a script is read before there is footage and may be longer than the timeline. It stops at the end, and starting again begins anew. Recording a voice-over starts it when there is a script |

### Voice-over

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `start_voiceover` | — | | Needs a saved project. The microphone is opened at 48 kHz mono when it offers that, else in its own format. Not available on iOS and Android yet |
| `stop_voiceover` | — | created: asset, clip; data: `{asset, frames, secs, truncated}` | One channel, mixed from the inputs that carry sound, placed where the playhead was when the recording started |
| `cancel_voiceover` | — | | Throws the take away |

### Smart

The editor uses `start_smart`: the analysis runs on a worker, progress is in `smartStatus`, and the result is applied on the session thread as one undo step; `cancel_smart` leaves the project as it was. The single actions below do the same work on the calling thread, for scripts and tests. Sound is analysed as a mono 22.05 kHz decode and sources over 20 minutes are refused ("that is too long to analyse").

| Action | Arguments | Notes |
|--------|-----------|-------|
| `start_smart` | `tool` (`stabilize`, `deflicker`, `auto_reframe`, `living_photo`, `color_match`, `beat_markers`, `remove_silences`, `auto_cut`, `find_shorts`) and that tool's arguments | One at a time |
| `cancel_smart` | — | |

| Action | Arguments | created / data | Notes |
|--------|-----------|----------------|-------|
| `auto_cut` | `music` (asset id with sound), `sources?` (ids, default every video/image asset except the music), `min_shot_secs?`, `max_shot_secs?`, `target_shot_secs?` | created: the new clip/track ids; data: `{shots, bpm, on_beat}` | Cuts the sources into shots that change on the beat, replaces the main track, puts the music on a new audio track. One undo step. "there are no videos or images to cut", "the sources are too short to cut" |
| `beat_markers` | `clip?` (default the primary selection), `beats_per_bar?` (default 4) | created: the marker ids; data: `{markers, bpm}` | Downbeats get their bar position as the label. Reversed or speed-ramped clips are refused |
| `remove_silences` | `clip?` | created: the new clip ids; data: `{keeps, removed}` | The clip is replaced by the parts where someone speaks, back to back. Speed-changed clips are refused; "no speech was found in that clip" |

### Export

| Action | Arguments | Notes |
|--------|-----------|-------|
| `start_export` | `output` (path), `preset?` (export-preset id; without one the output's extension picks), `colors?` (`normal`, `deep`, `hlg`, `pq`; HDR needs an HDR project), `also_normal?` (a second file beside an HDR one), `short_side?` (u32, 16..8192; `None` keeps the canvas size), `fps_num?`/`fps_den?`, `start?`/`end?` (ticks, individually optional; the default is the whole timeline), `loudness?` (LUFS), `crf?` (0..51) or `bitrate_kbps?` (positive; mutually exclusive), `upscale?` (classical scale 1.0..4.0), `cover?` (bool), `cover_time?` (ticks; default first frame), `transparent?` (no canvas background; refused by formats without transparency), `clip?` (only this clip), `software?` (default false) | "an export is already running"; preset/range/resolution validation as above |
| `export_colors` | — | What this device can write: `{preset id: [colours]}`. Every encoder is opened once, then the answer is kept |
| `cancel_export` | — | "no export is running" |

## Published JSON

Ids and times are JSON integers. Times are ticks; QML may hand them back to `invoke` as integers **or strings** (a JS number cannot hold every `i64`). The typed forms are the serde structs in `schema.rs` — the tests deserialize every published string back into those, so this documentation and the code cannot drift apart.

### `project`

| Field | Type | Meaning |
|-------|------|---------|
| `name` | string | |
| `width`, `height` | u32 | Canvas size |
| `fps_num`, `fps_den` | u32 | Frame rate as a fraction |
| `fps` | f64 | The same as a number for display |
| `aspect` | string | `"9:16"`, `"16:9"`, …, `"47:20"` for 2.35:1, or `"custom"` |
| `duration` | i64 | Project length in ticks |
| `clip_count`, `asset_count`, `marker_count`, `cue_count` | usize | |
| `magnet` | bool | Magnetic timeline on |
| `background` | JSON | The canvas background as stored in the project file |
| `color` | JSON | The core `ColorSettings` of the project |
| `tried_color` | JSON or null | What the player shows instead while a setting is tried |
| `hdr_video_count` | usize | Videos in the media pool with HLG or PQ highlights |
| `brief` | object | `{purpose, audience, platform, tone, length, aspect, must_include, must_avoid, reference, notes, by_user}`; empty parts are not known, `by_user` names those the user set |
| `folder` | string or null | `null` for an unsaved scratch project |
| `dirty` | bool | Edits not in `project.json` yet |
| `revision` | u64 | Bumps on every change; use it as a cache key |
| `recovery_pending` | usize | Journal ops from a crashed session waiting for `recover_project` |
| `missing_media` | `[{asset, path}]` | Assets whose file is not in `media/`; they are reported, never dropped |

### `timeline`

`EditorState::timeline_json()` is the whole timeline, for tests and tools. The window gets `timeline_delta()`, which holds only what changed since the last one:

```
{ full: bool, header: {…}|null, captions: […]|null, tracks: […]|null, clips: […], removed: [ids] }
```

`null` means unchanged. `header` has the fields below without `tracks` and `captions`; `tracks` come without their clips; `clips` are the new and changed ones. The first one after a project is opened has `full: true` and replaces everything. Moving the playhead, selecting and zooming never send a timeline. A test holds a playhead step under 500 bytes and the change of one clip to that clip, in a project with 500 clips.

No pixel positions are published: QML computes them from ticks and `zoom.pps`.

| Field | Type | Meaning |
|-------|------|---------|
| `duration` | i64 | Timeline length in ticks |
| `snapping` | bool | Drag snapping on |
| `magnet` | bool | |
| `tracks` | array | Overlay tracks top to bottom, then the main track, then audio tracks |
| `markers` | array | `{id, time, label, color}`; `color` is `#RRGGBBAA` (the alpha is always written) |
| `captions` | array | `{id, clip, start, end, start_secs, end_secs, text, lane, language, style}` as shown; `clip` is the clip the caption moves with, or `null`. Two clips that play the same words give two rows of one `id`; ticks and seconds are both published, `style` is the effective cue style |
| `teleprompter` | object | `{script, speed, font_size, mirror, countdown_seconds}` project settings

A track is `{id, kind ("overlay"|"main"|"audio"), index (position within its group), name, locked, muted, hidden, solo, magnetic, clip_ids, clips}`; `clip_ids` is the order of its clips.

A clip:

| Field | Type | Meaning |
|-------|------|---------|
| `id`, `track` | u64 | |
| `kind` | string | `"video"`, `"image"`, `"audio"`, `"text"`, `"sticker"`, `"effect"` (adjustment layer), `"compound"`, `"freeze"` |
| `name` | string | Media name, the text's first 40 characters, or the kind's label |
| `asset` | u64 or null | |
| `start`, `duration`, `end`, `trim_in` | i64 | Ticks; `end = start + duration` |
| `speed` | f64, `reversed` | bool | |
| `muted`, `has_audio`, `missing` | bool | |
| `effect_count` | usize | |
| `has_keyframes` | bool | |
| `link` | int, absent when not linked | Clips with one number are linked |
| `out_of_sync` | int (ticks), absent when in sync | How much later than the clip it is linked to this one plays |
| `group` | int, absent without one | The outermost group |
| `follow` | bool, absent when false | Keeps its place on the main-track clip below |
| `transition_in`, `transition_out` | object or null | `{kind, duration}` (ticks) |
| `thumb` | string or null | `image://thumbs/clip/<id>/<count>/<height>/<key>` |
| `thumb_count` | usize | How many pictures the strip holds (1..64, sized by the clip's width at the default zoom) |
| `waveform` | string or null | `image://waveforms/clip/<id>/<key>/<asset duration>`. The view adds `/<from>/<columns>/<clip width>/<height>/<rrggbb>`: the part it needs of the clip at the present zoom, in pixels |

The thumbnail URL's `<height>` is 56 px; `<key>` is a hash of the clip's trim, duration, speed and count, so the URL changes (and the `Image` reloads) whenever the strip's content would change. A trailing extra segment (a cache-buster QML appends) is accepted and ignored.

### `inspector`

The primary selected clip; all-zeroes with `clip: null` when nothing is selected.

| Field | Type | Meaning |
|-------|------|---------|
| `clip` | u64 or null | |
| `count` | usize | How many clips are selected |
| `kind`, `name` | string | As in the timeline |
| `start`, `duration` | i64 | |
| `playhead_in_clip` | i64 or null | The playhead relative to the clip's start, when inside it (keyframes use it) |
| `look_key` | string | For the pictures of the option tiles (`thumbs/look/…`): changes when they do; "" when the clip has none |
| `sections` | array | See below |
| `effects` | array | `{uid, id, name, enabled, properties}`; each property's `path` is `effect.<uid>.<param>`, which `set_property` accepts |
| `filter` | `{id, amount}` or null | `amount` is the intensity (0..1) |
| `transition_in`, `transition_out`, `animation_in`, `animation_out`, `animation_loop`, `animation_whole` | `{id, amount}` or null | For transitions and animations `amount` is the length in ticks |
| `mask` | `{shape, invert, roundness, points, inner_ratio}` or null | `roundness` is the rectangle corner radius, `points` and `inner_ratio` describe a star; mask parameters are in the `mask` inspector section |
| `chroma_key` | bool | Set (the parameters are the `chroma` section) |
| `lut`, `curves`, `hsl`, `cutout` | id or null, objects, bool | The colour tools and the background cutout as set |
| `measuring` | `{stabilize, deflicker}`: `running` or `failed`; a tool that is fine is left out | The clip is shown without it because its video is being measured in the background, or that failed ([Analysis](./project-format.md#analysis)). `start_export` is refused meanwhile |
| `stage` | object or null | `clip`/`mask` boxes in canvas pixels as the renderer places them at the playhead, keyframes included (`x`/`y` are centers; stickers and text at their own size), plus source dimensions used to convert handle drags |
| `graphic` | object or null | The open graphic: `layers`, selected `nodes` with their `boxes`, `sections` of rows as below, `animations` with their times, and the selected text (`crates/session/src/drawing/shown.rs`) |
| `keyframes` | array | `{path, keys: [{time (clip-relative), value, interpolation}]}` |

#### Inspector sections

A section is `{id, label, properties}`; a property is:

| Field | Type | Meaning |
|-------|------|---------|
| `path` | string | What `set_property`/`get_property`/`set_keyframe` take |
| `label` | string | |
| `type` | string | `"number"`, `"seconds"`, `"bool"`, `"choice"`, `"color"`, `"text"`, `"font"` |
| `value`, `default` | JSON | `value` samples keyframes at the playhead when animated |
| `min`, `max`, `step` | f64 or null | For numbers and seconds |
| `unit` | string or null | `"px"`, `"deg"`, `"dB"`, `"x"` |
| `options` | array of strings | For choices |
| `keyframable` | bool | The path can carry keyframes |
| `keyframed` | bool | It has a keyframe track |
| `key_here` | bool | A keyframe exists exactly at the playhead |

Which sections a clip gets (`props.rs`): an audio-only clip gets just `audio`; every other clip gets `transform` (`transform.position_x/_y` (px), `scale_x/_y`, `rotation` (deg), `anchor_x/_y` (0..1), `flip_h`, `flip_v`), `crop` (`crop.left/top/right/bottom`, 0..0.99), `opacity` (0..1), `blend` (choice, default `"normal"`) and `adjust` (one `adjust.<name>` per adjustment; the ranges are the registries' `adjustments`). Media, freeze and compound clips also get `speed` (`speed` 0.01..100, `reverse`). Clips with sound also get `audio` (`audio.volume` (dB), `audio.pan`, `audio.mute`, `audio.fade_in`/`fade_out` in seconds, `audio.noise_reduction`, `audio.enhance_voice`, `audio.duck` (bool) with `audio.duck.amount_db` (dB), `audio.duck.attack`/`release` (seconds), `audio.vocal_isolation` (`off`/`isolate`/`remove`), `audio.loudness_normalize`, `audio.voice_effect` — `"none"` plus voice presets). Ducking uses energy-based VAD on other clips and is limited by VAD accuracy; vocal modes are classical mid/side center extraction, not learned separation. The `set_property` session action commits these values as undoable `SetAudioProps` operations; the CLI `ops apply` accepts the same operation in JSON. Durations of `type: "seconds"` are exchanged in seconds so QML never converts ticks.

### `assets`

`{assets: [...]}`, one per asset in the project:

| Field | Type | Meaning |
|-------|------|---------|
| `id`, `name`, `path` | u64, string, string | `path` is relative to the project folder (`media/clip.mp4`) |
| `kind` | string | `"video"`, `"audio"`, `"image"`, `"lut"` |
| `duration` | i64 | Probed length; 0 for a still |
| `width`, `height` | u32 | |
| `fps` | f64 or null | |
| `has_video`, `has_audio`, `missing` | bool | |
| `error` | string or null | Why probing a present file failed |
| `uses` | usize | How many clips use it |
| `poster` | string or null | `image://thumbs/asset/<id>` once the media worker made the poster |
| `lut_colors` | JSON or null | For a look: what its table expects and gives |
| `waveform_buckets` | usize | Peak count of the asset waveform once made (read them with `asset_waveform`) |

### `history`

`{can_undo, can_redo, undo_label, redo_label, undo_count, redo_count, turn}` — labels are the action names ("Split", "Trim", …) or what the agent called its edit, counts for badges. `turn` is the agent's newest turn with edits: `{id, label, steps, clips, can_undo}`, where `clips` are those it made or changed.

### `exportStatus`

| Field | Type | Meaning |
|-------|------|---------|
| `state` | string | `"idle"`, `"running"`, `"finished"`, `"failed"`, `"cancelled"` |
| `done`, `total` | u64 | Frames (or samples) done and total; 0/0 before the first progress event |
| `fraction` | f64 | `done / total`, exactly 1 when finished |
| `output` | string or null | The destination path (set as soon as the export starts) |
| `error` | string or null | Why it failed |

### `recent`

`[{path, name, folder, exists, modified, poster}]`, most recent first; `folder` is the project folder's own name, `exists` whether `project.json` is still there, `modified` when it was last saved (ms since 1970, 0 when unknown), `poster` the file of a small picture of the project, or "". With a project library, the projects found in it, last saved first.

### `registries`

Static picker tables, built once from the engine and core catalogues (`registries.rs`):

| Field | Content |
|-------|---------|
| `filters` | `{id, name, category}` |
| `effects` | `{id, name, category, params: [{name, kind ("float"\|"int"\|"bool"\|"angle"\|"seed"), min, max, default}]}` |
| `transitions` | `{id, name, default_duration}` (ticks; 0.5 s) |
| `animations_in_out`, `animations_loop` | Animation ids ([list](./project-format.md#animations)) for `set_animation`'s `in`/`out` and `loop` slots |
| `camera_presets` | Camera-move ids for `set_camera_move`: push/pull, pan, drift, Ken Burns and shake |
| `blend_modes` | Blend-mode ids (serde names like `"color_dodge"`), the `blend` choice |
| `text_presets` | `{id, name, category, animation}` — `animation` is the character animation the preset includes |
| `text_animations` | `{effects: […], units: ["char", "word", "line"]}` — combined as `<unit>_<effect>` for `char_animation` |
| `voice_presets` | `{id, name}` — chipmunk, deep, robot, echo, telephone, megaphone, cave |
| `aspect_presets` | `{id, label, ratio_w, ratio_h, width, height}` — the canvas for a 1920-pixel long side; ids like `vertical9x16` |
| `export_presets` | `{id, label, extension, kind ("video"\|"audio"\|"gif")}` — mp4-h264, mp4-hevc, webm-vp9, webm-av1, mkv-ffv1, mp3, wav, flac, m4a, ogg, gif |
| `export_resolutions` | Shorter side in pixels: 480, 720, 1080, 1440, 2160 |
| `export_frame_rates` | 24, 25, 30, 50, 60 |
| `adjustments` | `{path ("adjust.<name>"), label, min, max, default}` |
| `mask_shapes` | linear, mirror, circle, rectangle, heart, star |
| `interpolations` | linear, hold, ease_in, ease_out, ease_in_out, cubic |
| `caption_formats` | srt, vtt, lrc, ass |
| `scopes` | For `normal` and `hdr`: the unit, the levels to draw as lines and the targets of the vectorscope; `skin_tone` in degrees |

## Preview pipeline

- Every request carries a **generation number**. `request_preview` (on seek, on any edit, on a scale change) hands the worker an `Arc` of the project at the current revision; a request a newer one overtook is dropped before it renders, one overtaken while rendering is dropped before it is published. A fast scrub never shows an old picture after a new one. Counters (`requested`, `rendered`, `skipped`, `discarded`) are exposed for tests.
- The worker keeps one `Renderer` while the project root is unchanged. Playback and scrubbing render at the session's preview scale (0.05..1, default 0.5).
- **At the end** no clip is active any more, so the player keeps the last frame there (`Project::picture_time`). The playhead itself is at the end: what is added next goes behind the last clip. A click in the player, a still of the moment and the cover of an export mean that frame too.
- **Still picture.** When no request follows for 250 ms, the same moment is rendered again at full scale from the original files, under a generation of its own. A paused preview is therefore the picture an export writes.
- **Late frames.** During playback, frames that take longer than they last lower the quality in steps (70, 50, 35% of the chosen scale). The next pause brings it back. `EditorState::load` says so: `Reduced`, or `Behind` when even the lowest step is late.
- After each frame of playback the worker reads the next one ahead (`Renderer::decode_ahead`).
- When a picture is published, the event wakes `poll()`, which sets `previewUrl` to `image://frames/<generation>`. The **generation in the URL exists to make QML's `Image` reload**; the provider always returns the newest published picture, whatever the URL names (a newer picture is never worse). No picture yet is the error "no preview picture yet".
- The C++ side (`cpp/frame_provider.cpp`) registers the image providers before any QML loads. All call `reframe_provider_image(id)` in `providers.rs`, which resolves through the active session's `ProviderHub` (RGBA8, straight alpha). Qt loads the pictures of an engine one after the other on **one thread**, so there are two kinds:
  - `frames`, `scopes` and `versions` hand out pictures that exist already (`QQuickImageProvider`). Nothing that takes long belongs here: the player would wait for it.
  - `thumbs` and `waveforms` make theirs when asked (`QQuickAsyncImageProvider`), each on a thread of its own, one at a time, the newest request first. Thumbnails of a long video take seconds.
- Image ids:
  - `frames/<generation>` — the preview picture.
  - `frames/hdr/<generation>` — the PQ signal of the newest picture of an HDR project, while `set_hdr_view` has `window`. Twice as wide: Qt Quick turns every picture into 8 bits, so the high bytes are on the left and the low bytes on the right, and `shaders/hdr_view.frag` puts them together.
  - `scopes/<waveform|vectorscope|histogram>/<generation>` — a diagram of the newest picture (`reframe_engine::Scopes`, 256 pixels square), while `set_scopes` is on. It measures the picture before it is made ready for a normal screen, so HDR projects show nits.
  - `waveforms/clip/<id>/<key>/<asset duration>/<from>/<columns>/<clip width>/<height>/<rrggbb>` — a part of a clip's waveform, one bar per column, drawn from the peaks of the whole file (100 per second, `waveform.rs`). Coarser levels above them keep a picture of an hour as cheap as one of a second. Trim, speed and direction are applied on the way.
  - `thumbs/clip/<id>/<count>/<height>[/<cache-buster>]` — a strip of `count` thumbnails of one clip, cut by the renderer and stacked side by side. The URL in `timeline` clips carries the cache key; any trailing segment is ignored.
  - `thumbs/look/<clip>/<kind>/<choice>/<height>/<key>[/<phase>]` — what a choice does before it is picked (`look.rs`): the clip alone, without its own filter, look, effects and motion, with this one applied. `kind` is `filter`, `lut`, `effect`, `head` or `tail` (transitions), `in`, `out`, `loop` or `whole` (animations), or `text` (a text style; the clip is not looked at). `phase` 0 to 7 is a moment of something that moves; without one it is half way. The clip is drawn once and the choice put over its picture; animations are drawn by the renderer. The newest 160 pictures are kept; a clip that is gone gives a transparent pixel.
  - `thumbs/asset/<id>[/<cache-buster>]` — the media worker's poster picture (120 px tall).
  - `versions/<draft>/<picture>[/<cache-buster>]` — a picture of a version that is offered for choice, drawn beforehand.

## Export jobs

`start_export` builds a render request from the dialog's choices (`build_request`): preset by id or by the output's extension, resolution from `short_side` (both sides even, aspect kept, 16..8192), frame rate, range, loudness target, CRF or bitrate, classical upscale and optional attached-picture cover at a chosen tick, software-only encoders. MP4 supports covers, while MOV and other containers return a clear unsupported-container error. The job runs `reframe_render::export` on its own thread — full scale from the original media, `.part` file and rename on success, cancellation leaves no part and keeps an existing destination (details in [Render crate](./render-crate.md)).

Progress events are coalesced to at most one per 50 ms (the last one always arrives); each event wakes `poll()`, which updates `exportStatus`. The last event is `ExportFinished`: the state becomes `finished` with `output` set, `failed` with the error, or `cancelled`. `cancel_export` sets the cancel token; the worker notices and reports `"cancelled"`. The job is joined when its result is handled; dropping the session cancels and joins it too.

## Session lifecycle

- **Project library**: `set_project_library {folder}` keeps every project in one folder. Phones and tablets have no usable folder dialog, so there the shell sets it to the app's own storage: a new project gets a folder by itself (so autosave covers it from the first edit), `save_project_as` without a folder makes a copy in it, the recent list is what is found there (an app's storage path can change with an update), `delete_project {folder}` deletes one that is not open, and going to the background saves.
- **New**: `new_project` with a folder creates a real project there (`project.json`, `media/`, the lock); without one it is a scratch project in memory (the session starts with a scratch 1080x1920 vertical 30 fps project). On failure the current project stays open.
- **Photo and design** (`crates/session/src/begin.rs`): the same file with an empty timeline and one still, which is open afterwards and whenever the project is opened, as long as nothing is on the timeline. A photo is copied into `media/`; the still has its size, made smaller only when no still can be that large.
- **Open**: `open_project` reports missing media (kept, flagged) and any journal operations a crashed session left behind; `recover_project` replays them (`recovery_pending` in `project` says how many), `discard_recovery` throws them away. A file reappearing on disk clears its `missing` flag on the next refresh.
- **Save / save as**: `save_project` writes `project.json` atomically and starts a fresh autosave journal; `save_project_as` gives a scratch project a folder. For a project that has one it copies the project with its media and unsaved edits, and editing goes on in the copy; the original keeps its last save. A folder that already holds a project is never written over. `new_project` and `open_project` take `discard` (true when the user gave the unsaved edits up, so they are not offered for recovery later); `discard_changes` does the same when the window closes.
- **The autosave journal** is owned by the core `ProjectStore`: every applied operation is journaled, so a crash loses nothing that was not already saved. This crate only reads the counters and drives the two recovery actions.
- **Recent projects**: `recent-projects.json` in the config directory (`setConfigDir`, or `REFRAME_CONFIG_DIR` at startup), at most 20 entries, most recent first. A missing or damaged file reads as an empty list: losing a convenience list never stops the editor.
- **Keyboard shortcuts**: `keymap.json` in that same config directory. `shortcuts` publishes `{groups: [{title, items: [{id, label, keys, custom}]}], bindings: {actionId: [sequence]}}`; key sequences use `Ctrl+Alt+Shift+Key` names. `rebind_shortcut` atomically persists a validated sequence and reports stolen bindings; `reset_shortcuts` restores registry defaults. A damaged, oversized or wrong-version file falls back to defaults.

## Testing

The session is tested without a window, because it has no Qt in it:
- Each module carries its own `#[cfg(test)]` suite: `dispatch.rs` (argument parsing, `file://` decoding, action coverage), `props.rs` (property paths), `preview.rs` (stale-request dropping, image ids), `providers.rs`, `export_job.rs` (sizes and request building), `registries.rs`, `recent.rs`, `shortcuts.rs` (registry defaults, rebind/conflict, persistence, corrupt-file fallback and atomic writes), `selection.rs`, `text.rs`, `audio_engine.rs`, `events.rs`, `schema.rs` (published JSON round trips), `error.rs`.
- `EditorState::with_audio` accepts an audio backend factory, so tests plug `reframe_audio`'s `NullBackend` (a fake clock) and run playback, seek and the playhead-following logic deterministically.
- Each module carries its own `#[cfg(test)]` suite: `dispatch.rs` (argument parsing, `file://` decoding, action coverage), `props.rs` (property paths), `preview.rs` (stale-request dropping, image ids), `providers.rs`, `export_job.rs` (sizes and request building), `registries.rs`, `recent.rs`, `selection.rs`, `text.rs`, `audio_engine.rs`, `events.rs`, `schema.rs` (published JSON round trips), `error.rs`.
- `crates/session/tests/session.rs` starts an export through the `start_export` action with bitrate, classical upscale and cover-time options, probes the attached picture and decodes the scaled video output.
- The session exposes test hooks: `wait_for_event(timeout)` blocks for the next worker event, `FrameProvider::wait_for(generation, timeout)` for a picture, `stats()` for the drop counters, and the typed snapshot structs deserialize every published string.
- `--selftest-e2e` runs the real `main.qml` with a locally generated H.264 fixture and the `UiDriver`: it imports and drops media at a frame-quantized tick/track, sets project-backed teleprompter settings, imports a second-language caption lane, verifies undo/redo, splits by keyboard, trims by dragging, rebinds Split to a new key and verifies the old key no longer splits, resets the keymap, applies a filter, adds text and a keyframe, exports, and checks the saved project and decoded output.

## Current QML wiring

`main.qml` instantiates `Editor`, parses its snapshots and routes these interactions through `invoke` or the transport invokables:

- Project: new scratch project (on a phone with a canvas shape from `aspect_presets`), open folder, save/save-as, recent-project opening, undo/redo.
- Media: import through the file dialog or OS-file drop (on a phone what was picked goes straight on the timeline); asset posters; drag or tap selected media into a frame-quantized timeline tick/compatible track; add selected media by double-click/button (a tap on a phone); import generated starter WAV/PNG/LUT assets from Media's Included with Reframe menu via `bundled_assets` and `import_bundled`.
- Player: preview provider, play/pause, seek and frame stepping.
- Timeline: selection, move, trim, split, delete, markers, snapping and zoom; ticks are passed to Rust. Track headers expose lock, mute/hide and audio solo controls; locked structural edits are refused by the core.
- Inspector: generic boolean, choice and text/number property editors, keyframe toggle.
- Tools: filter/effect parameter and keyframe controls, transition-in/out, clip animation in/out/loop, chroma-key and mask shape/feather/invert/expansion editors; canvas ratio and solid/blur-main/image backgrounds; transform and mask handles on the player. Caption cues can be added, edited, split, merged, styled and removed; files can be imported/exported by lane and language. The full-screen teleprompter (with recording) and shortcut customization are also wired. A dialog or menu keeps the pointer to itself; the mask's handles show only while the Mask tool is open, the clip's otherwise. Desktop and phone export options expose CRF/bitrate, classical scale and cover frame; desktop writes through its file dialog, while phone export writes to Movies and shows progress, cancellation and the outcome.
- Crash recovery: opening a project that reports `recoverable_ops` shows a dialog to recover or discard the journal, and after *Decide later* a bar over the timeline with both; the desktop top bar shows export progress with a cancel button on every tool, and failed or cancelled exports raise a toast. Verified by hand in a macOS 27 VM; other OSes and phones are not.
- Waveform rendering, media drag-and-drop into a timeline position and the track lock/mute controls are wired (see Media and Timeline above). Session tests cover clip editing, bilingual caption lanes, shortcuts, export options and the other flows. Phone and other OS editing workflows remain unverified.
