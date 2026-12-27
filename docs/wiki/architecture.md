# Architecture

> **Status: Implemented, except the GPU compositor.** Every crate in the table below exists under `crates/` and is tested; pictures are composited on the CPU. Cargo packages are `reframe-<name>`; library names are `reframe_<name>`.

## What this solves

reframe is a native video editor for the five platforms people edit on, with the features working offline: no accounts, no cloud projects, no credit-metered AI, no watermark, and project files you own.

## Overview

Three trust zones:

| Zone | What runs there | Trust |
|------|-----------------|-------|
| **App** | The Qt shell (QML and the `app` crate), the project in memory, the engine, the audio thread | Trusted. Owns the project. |
| **Core** | `core` crate: time, project model, operations, history, validation | Trusted. The only code that mutates a project. |
| **Files and network** | Imported media, project files, model files, anything fetched | **Untrusted.** Parsed with bounds; reaches the project only through validated operations ([Security](./security.md)). |

```mermaid
flowchart LR
  subgraph Device
    UI["App (Qt Quick shell: QML + app crate)"]
    Core["core (project, operations, history)"]
    Engine["engine (frame graph, GPU compositor, text, effects)"]
    Media["media (FFmpeg decode/encode, hw codecs)"]
    Audio["audio (mixer, clock, time-stretch)"]
    AI["ai (on-device models)"]
    CLI["cli (headless)"]
    Files[("Project folder\n(project.json + media/)")]
  end
  UI <--> Core
  CLI <--> Core
  Core <--> Files
  UI -->|"frame request at time t"| Engine
  Engine --> Media
  Engine --> Core
  UI --> Audio
  Audio --> Media
  UI --> AI
  AI --> Core
  Agent["agent (the user's own model provider)"]
```

## The central rule: the core is UI-agnostic

The principle: business logic lives in a Rust core and each app is a shell that owns rendering and interaction, never logic. We use Qt as the shell. The Qt app and the headless CLI are two front ends over one set of operations. Consequences:

- The GUI has no private write path. Anything the GUI can edit, an operation can edit.
- Batch renders (`reframe export …`) need no window.
- The compositor is golden-tested without a window ([Development Guide](./development-guide.md#testing)).
- Swapping the shell (for a web build, say) touches only `app/` and its bridge.

## Crates

| Crate | Responsibility | Depends on Qt? |
|-------|----------------|----------------|
| `core` | Integer time, the project model, operations, history, validation, the project store with autosave, caption files ([Project Format](./project-format.md)) | no |
| `frame` | The picture and sound buffers the other crates pass around | no |
| `media` | Probe, decode with seek, encode and mux over the pinned LGPL FFmpeg; hardware codecs ([Media Crate](./media-crate.md)). One of the two crates that may use `unsafe` | no |
| `engine` | The compositor: transforms, masks, blend modes ([Engine Crate](./engine-crate.md)) | no |
| `gpu` | The same placing and mixing on the graphics card, checked against `engine` ([Engine Crate](./engine-crate.md#on-the-graphics-card)) | no |
| `fx` | Effects, filters, transitions, text, LUTs, backgrounds ([FX Crate](./fx-crate.md)) | no |
| `audio` | Mixer, playback clock, resampling, time-stretch, waveforms, loudness ([Audio Crate](./audio-crate.md)) | no |
| `ai` | Classical analysis: motion, scenes, beats, speech, reframing, colour ([AI Crate](./ai-crate.md)) | no |
| `neural` | On-device models the user installs: transcription, cutout ([Neural Crate](./neural-crate.md)) | no |
| `html` | What an HTML page in a project may contain; reads and refuses, draws nothing ([HTML Pages](./html-pages.md)) | no |
| `page` | Draws HTML pages with Blitz; the only crate that knows it ([HTML Pages](./html-pages.md#how-it-is-drawn)) | no |
| `generate` | Makes pictures and speech with models the user downloaded ([Generate Crate](./generate-crate.md)) | no |
| `render` | Turns a project and a time into a picture or sound, for the preview and for export alike ([Render Crate](./render-crate.md)) | no |
| `session` | The editor session: the open project, its named actions, snapshots, previews, exports and jobs ([App Session](./app-session.md)) | no |
| `tools` | What an agent can do in an open project: the typed tools and edits ([Agent Tools](./agent-tools.md)) | no |
| `assistant` | What the chat and the AI settings do, without Qt: keys, consent, the conversation as a list of changes ([Chat and AI Settings](./chat-and-ai-settings.md)) | no |
| `skills` | Editing know-how as text, in the open Agent Skills format: reading, trust, handing out ([Agent Skills](./agent-skills.md)) | no |
| `mcp` | The same tools for other programs, over the Model Context Protocol; desktop only ([Connect an Agent](./connect-an-agent.md)) | no |
| `acp` | Starts an agent the user already has and turns what it reports into the events of the built-in one; desktop only ([Agents You Already Have](./outside-agents.md)) | no |
| `outside` | The other direction: calls servers the user added, over the same protocol ([Servers for the Agent](./servers-for-the-agent.md)) | no |
| `vector` | Reads SVG and Lottie files of strangers as graphics, and writes SVG ([Importing Graphics](./import-graphics.md)) | no |
| `agent` | The built-in agent's connection to the user's own model provider ([Agent Crate](./agent-crate.md)) | no |
| `access` | Files the user chose: written whole or not at all, also where the sandbox of the Mac App Store allows one file and nothing beside it, and folders that open again after a restart ([Store Release](./store-release.md#the-sandbox-of-the-mac-app-store)) | no |
| `update` | Signed self-updates for Windows and Linux ([Update Crate](./update-crate.md)) | no |
| `cli` | The `reframe` command, on `core` and, with the `render` feature, on `render` and `session` | no |
| `app` | The window: the `Editor` QObject, image providers, the media picker and the QML ([Qt Shell](./qt-shell.md#layers)). The other crate that may use `unsafe` | **yes** |
| `mobile` | The static library that the iOS app links | through `app` |
| `xtask` | `cargo xtask`: the pinned FFmpeg, starter packs, licence texts, release keys, benchmarks, the project schema | no |

Platform shims (share sheet, photo-library picker, background export, permissions, hardware-codec glue) live in small per-OS source trees under `platform/{ios,android,macos,windows,linux}/`, never in `core` or `engine`. They are the only non-Rust, non-QML code besides the Qt bridge.

`app` is the only crate that touches Qt, and the only one that may contain `unsafe` (generated FFI). `media` and `platform/*` need `unsafe` for FFmpeg and OS APIs; each such use carries a `// SAFETY:` comment naming the invariant, and the exception is recorded in the [decision log](./roadmap.md#decision-log) when `media` lands.

## Threads

| Thread | Work | Rule |
|--------|------|------|
| Qt UI | QML, input, scene graph | Never decodes, never blocks on the engine |
| Engine | Builds the frame graph, drives the GPU, owns the frame cache | One owner of GPU resources |
| Decode pool | Seek and decode per source, ahead of the playhead | Bounded queue; stale seeks are dropped (generation counter) |
| Audio | Real-time mix and output | No allocation, no locks, no I/O. It is the **master clock** during playback |
| Export | Pulls frames and samples through the same graph, encodes, muxes | Cancelable; writes `*.part`, renames on success |

Edits come from the UI thread as operations into `core`; the engine observes a change set and invalidates only affected cache entries.

## Data flow of one edit and one frame

```mermaid
sequenceDiagram
  participant U as User
  participant UI as App
  participant C as Core
  participant E as Engine
  participant M as Media
  U->>UI: drag clip edge (trim)
  UI->>C: apply(TrimClip{clip, new_in, new_duration})
  C->>C: validate, apply, push history
  C-->>UI: change set
  UI->>E: invalidate(range), request frame at t
  E->>C: read clips active at t
  E->>M: decode source frame at trim_in + (t - start) * speed
  M-->>E: frame (GPU texture or CPU buffer)
  E->>E: composite layers, effects, text
  E-->>UI: frame texture
```

## Platforms

| Platform | Qt target | Rust target | Hardware codecs | Status |
|----------|-----------|-------------|-----------------|--------|
| macOS | Qt 6 (Metal) | `aarch64-apple-darwin`, `x86_64-apple-darwin` | VideoToolbox | skeleton builds |
| Windows | Qt 6 (Direct3D) | `x86_64-pc-windows-msvc` (+ arm64 later) | Media Foundation, NVENC/QSV/AMF | CI job written, unverified |
| Linux | Qt 6 (Vulkan/OpenGL; X11 and Wayland) | `x86_64-unknown-linux-gnu` | VAAPI | CI job written, unverified |
| Android | Qt 6 for Android | `aarch64-linux-android` | MediaCodec | Phase 0 spike |
| iOS | Qt 6 for iOS | `aarch64-apple-ios` | VideoToolbox | Phase 0 spike, **licensing blocked** ([Qt Shell](./qt-shell.md#licensing)) |

The hardware-codec column is `[INFERENCE]` from FFmpeg's and each OS's documented codec APIs; the Phase 0 codec spike verifies each.

## Non-goals

- A hosted service of ours: accounts, cloud projects, cloud rendering, template marketplace ([Feature Checklist](./feature-checklist.md#deliberate-non-goals)).
- Real-time multi-user collaboration. Projects are folders; sync them with the user's own tools.
- Copying other products' proprietary assets (effects, fonts, music, templates, stickers) or branding.
- A web build in v1.
