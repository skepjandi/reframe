# Project Format

> **Status: Model implemented; operations and history are design.** `crates/core/src/project.rs` implements the model below with validation and a JSON round trip (tests: byte-identical round trip, overlap, missing and wrong-kind assets, empty and negative clips, duplicate ids, path escapes, canvas and name limits, hostile files). Operations, history and autosave are Phase 1.

## Folder

A project is a folder:

```
my-video.reframe/
├── project.json        # the model below
├── media/              # imported or copied sources; the only place assets may live
├── cache/              # thumbnails, waveforms, proxies (disposable, rebuilt on demand)
└── autosave/           # journal for crash recovery (Phase 1)
```

`reframe new <folder>` creates the first two entries; `reframe info <folder>` validates and summarizes. Everything is plain files: no database, no archive, so the project diffs in git, syncs through any file-sync tool, and opens without the app. Sources are **never modified**: every edit is data in `project.json`.

## Model

```
Project { format_version, name, canvas, assets[], timeline, next_id }
  Canvas   { width, height, frame_rate: {num, den} }
  Asset    { id, kind: video|audio|image, path: "media/…" }
  Timeline { overlay: Track[], main: Track, audio: Track[] }
  Track    { id, clips: Clip[] }            // sorted by start, never overlapping within a track
  Clip     { id, asset, start, duration, trim_in }   // all Ticks
```

The timeline has **exactly one main track** (it is a field, not a list entry), any number of overlay tracks (picture-in-picture, text, stickers, effects) and audio tracks, like CapCut's spine-and-overlays editing and OpenCut classic's `SceneTracks` (*read* in a 2026-10 analysis). Main and overlay tracks hold video and image clips; audio tracks hold audio clips.

### Validation rules (`Project::validate`)

| Rule | Error |
|------|-------|
| `format_version` not newer than this build | `UnsupportedVersion` |
| Name 1 to 200 characters | `BadName` |
| Canvas sides even, 16 to 8192 | `BadCanvas` |
| At most 64 tracks | `TooManyTracks` |
| Frame rate is an exact whole number of ticks (checked at deserialization) | `Malformed` |
| Every id unique, and below `next_id` | `DuplicateId`, `IdBeyondCounter` |
| Asset paths are `media/` + relative, forward slashes, no empty or `.`/`..` parts, no NUL | `BadAssetPath` |
| Every clip names an existing asset of an allowed kind for its track | `MissingAsset`, `WrongTrackKind` |
| Clip duration positive; start and `trim_in` not negative | `EmptyClip`, `NegativeTime` |
| Clips on a track sorted and non-overlapping (touching is fine) | `Overlap` |
| File no larger than 16 MiB | `TooLarge` |

A project file is **untrusted input**: `Project::from_json` bounds the size and validates before returning. See [Security](./security.md#project-and-media-files).

## Planned additions

Each lands with a format-version bump and a migration that keeps older projects loading ([AGENTS.md](../../AGENTS.md#second-order-thinking-before-every-change)):

| Addition | Phase |
|----------|-------|
| Clip transform (position, scale, rotation, crop, flip), opacity, blend mode | 2 |
| Text clips (content, style) and sticker clips | 2–3 |
| Markers | 2 |
| Keyframe tracks per property with eases | 3 |
| Speed (constant and curve), reverse, freeze | 3 |
| Effects, filters, adjustments, masks, transitions as data referencing built-in or pack effects | 3 |
| Audio gain, fades, volume keyframes | 2–3 |
| Compound clips (nested timelines) | 3 |
| Captions as a typed list with word timing | 4 |
| Asset metadata cache (duration, size, codec) | 2 |

## Operations

Every change is an **operation**: a typed value validated by `core` (schema, ids exist, bounds, no overlap) before it is applied. The GUI, the CLI and any later automation all go through the same list ([AGENTS.md](../../AGENTS.md#architecture-invariants) invariant 4). The first set, mirroring the [parity](./capcut-parity.md) basics:

`ImportAsset`, `AddTrack`, `RemoveTrack`, `AddClip`, `MoveClip`, `TrimClip`, `SplitClip`, `RemoveClip{ripple}`, `SetTransform`, `AddMarker`, `SetCanvas`, `AddText`, `SetClipProperty`.

Rules: operations are pure with respect to the project (no I/O); each returns the **inverse** operation and a change set (which tracks, clips and time range changed) so history and the engine's cache invalidation need no diffing.

## History and autosave

- **History:** an undo and redo stack of `(operation, inverse)` pairs with coalescing for drags (one gesture, one undo step). Time-bounded and size-bounded.
- **Autosave:** the operation stream is appended to `autosave/` as a journal and `project.json` is rewritten atomically (`project.json.part`, then rename) on save. After a crash the journal is replayed onto the last saved project. Recovery never overwrites the saved file without asking.
- **Missing media:** opening a project whose `media/` files moved shows which assets are missing and lets the user relink; the editor never silently drops a clip. (A common complaint about browser editors: the OpenCut-classic analysis found projects stored in browser storage with no project file at all; *read*.)

## Open questions

- JSON only, or JSON plus a binary snapshot for very large projects (benchmark in Phase 1).
- Stable ids across copy and paste and across templates.
- Whether `media/` may hold links to files elsewhere (large libraries) and how those relink.
