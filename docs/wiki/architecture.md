# Architecture

> **Status: Partially implemented.** `core` (integer time, project model, validation), `cli` and the Qt shell skeleton (`app`) exist under `crates/` and are tested. `media`, `engine`, `audio`, `ai` and `xtask` are design only. Cargo packages are `reframe-<name>`; library names are `reframe_<name>`.

## What this solves

CapCut is the default editor for short-form video, and it is closed: accounts, cloud projects, credit-metered AI, proprietary assets, and a watermark/export story that changes by region and plan ([CapCut Parity](./capcut-parity.md)). OpenCut set out to be the open alternative and is [mid-rewrite onto a Rust core with no editor yet](./prior-art.md#opencut). Reframe is that alternative as a native app on the five platforms people edit on, with the features working offline.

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
```

## The central rule: the core is UI-agnostic

OpenCut's rewrite states it as a principle: business logic lives in a Rust core and each app is a shell that owns rendering and interaction, never logic. We adopt it with Qt as the shell. The Qt app and the headless CLI are two front ends over one set of operations. Consequences:

- The GUI has no private write path. Anything the GUI can edit, an operation can edit.
- Batch renders (`reframe export …`) need no window.
- The compositor is golden-tested without a window ([Development Guide](./development-guide.md#testing)).
- Swapping the shell (for a web build, say) touches only `app/` and its bridge.

## Crates

| Crate | Responsibility | Depends on Qt? | Status |
|-------|----------------|----------------|--------|
| `core` | `Ticks`/`FrameRate` integer time, `Project`/`Timeline`/`Track`/`Clip`/`Asset`, validation, JSON round trip. Next: operations, history, autosave ([Project Format](./project-format.md)) | no | built (time, model) |
| `cli` | The `reframe` command: `new`, `info`; later `export`, `ops` | no | built |
| `app` | The Qt Quick editor: the `Editor` QObject, the Qt-free `EditorState`, the QML ([Qt Shell](./qt-shell.md#layers)) | **yes** | skeleton |
| `media` | Probe, decode with seek, encode, mux; pinned LGPL FFmpeg; hardware codecs ([Media Engine](./media-engine.md)) | no | Phase 0 spike |
| `engine` | Frame graph built from the timeline at time `t`, GPU compositor, transforms, masks, blend modes, effects, transitions, text, LUTs. The **same** code serves preview and export | no | Phase 0 spike |
| `audio` | Mixer, playback clock, resampling, time-stretch, peaks and waveforms, loudness | no | design |
| `ai` | On-device models behind one trait: speech to text, cutout, denoise, stabilization, tracking, scene and beat detection ([AI Features](./ai-features.md)) | no | design |
| `xtask` | `cargo xtask`: fetch pinned FFmpeg and models with checksums, package per platform | no | design |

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

- A hosted service of ours: accounts, cloud projects, cloud rendering, template marketplace ([CapCut Parity](./capcut-parity.md#deliberate-non-goals)).
- Real-time multi-user collaboration. Projects are folders; sync them with the user's own tools.
- Copying CapCut's proprietary assets (effects, fonts, music, templates, stickers) or branding.
- A web build in v1.
