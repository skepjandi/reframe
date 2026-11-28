# Prior Art

> **Status: Research** (as of 2026-11-28). Facts come from each product's public pages and the sources named; inferences are labelled. **Read this session:** the OpenCut repository page and file list (GitHub API), two third-party analyses of OpenCut, CapCut's own PC and how-to pages, a CapCut availability matrix, `cxx-qt`'s README and issue #1250, Qt's LGPL obligations page. **Not read this session:** the source of any project below, and the other editors' current state (marked `[INFERENCE]`).

## OpenCut

[OpenCut-app/OpenCut](https://github.com/OpenCut-app/OpenCut): "The open-source CapCut alternative", MIT. GitHub's API reported **99,505 stars, 9,964 forks, 390 issues** on 2026-11-28.

**Two codebases share the name.** The editor you can use today is the TypeScript web app, archived as `opencut-classic`; `opencut.app` still runs it. The main repository is a **ground-up rewrite** whose README opens with "OpenCut is being rewritten from the ground up" and lists what is coming: an Editor API, first-class third-party plugins, "desktop, mobile, and browser from one codebase (Rust core)", an MCP server, a headless mode and a scripting tab. It also says it is "not set up to take outside contributions yet". A 2026-10 analysis (Satyajit Ghana) found the rewrite checkout to be a scaffold: a web app whose `/editor` route said "Coming soon", a GPUI desktop app described as "just a window that opens", a 15-line API worker, and `crates/media` holding only an FFmpeg setup script; a 2026-09 analysis (Text Matrix) describes the same layout. Today's file list shows `apps/web`, `apps/api`, `apps/desktop` (components and panels named browser, inspector, preview, timeline), `moon`/`proto` tooling and a Cargo workspace. We did not run either app.

What the classic editor does (from the 2026-10 analysis; we did not read its source):

| Area | OpenCut classic | Reframe |
|------|-----------------|---------|
| Time | `MediaTime`, an `i64` at 120,000 ticks per second, rational frame rates, non-exact rates rejected | 705,600,000 ticks per second so 44.1 kHz samples are exact too ([Media Engine](./media-engine.md#time)) |
| Timeline model | `SceneTracks { overlay[], main, audio[] }`; every element has start, duration, trim start and end; effects attach to clips or sit on effect tracks | Same shape, implemented ([Project Format](./project-format.md)) |
| Frame render | Scene builder to render nodes; `sourceTime = trimStart + clipTime × rate` | Same arithmetic, one function for preview and export |
| Compositor | Rust to WebAssembly, `wgpu` with WebGL2 fallback; blend modes, Gaussian blur, jump-flood mask feather | `wgpu` natively ([Media Engine](./media-engine.md#gpu-compositor)) |
| Decode and export | WebCodecs through mediabunny; export one frame at a time, whole file in memory; measured about 26x slower than real time without a GPU | Native decode and hardware encode, streamed to disk |
| Audio | Mixed to a 44.1 kHz stereo buffer at export; SoundTouch for pitch-preserving speed | `cpal` clock, `rubato`, time-stretch spike |
| Storage | Projects in IndexedDB, media in the Origin Private File System; no project file | A folder anyone can open ([Project Format](./project-format.md#folder)) |
| AI | Whisper captions in the browser (transformers.js, ONNX, 4-bit) | whisper.cpp on device ([AI Features](./ai-features.md)) |

What the rewrite plans that we share: **logic in a Rust core, UI shells replaceable; FFmpeg pinned with checksums as an LGPL shared build; plugin-first; Editor API, MCP and headless**. We take the ideas, write our own code, and note OpenCut is MIT while the classic repository is archived. Where we differ: Qt instead of GPUI (GPUI targets desktop `[INFERENCE]`), five platforms from the start, and a measured CapCut parity list.

## CapCut

ByteDance's editor on iOS, Android, macOS, Windows and Web. The feature list is in [CapCut Parity](./capcut-parity.md). Two facts shape the plan:

- **CapCut is three editors.** Mobile, Desktop and Web differ in templates, AI tools, subtitle import, export options and paid features; a matrix maintained by a third party (updated 2026-11-24) records conflicts even between CapCut's own help pages (desktop template search, caption import formats, credit purchase on mobile). Our target is the union.
- **Gating is the product's business model.** Pro features, AI credits, region and rollout locks decide what appears. We gate nothing.

## Other editors

`[INFERENCE]` from general knowledge; not re-read this session.

| Project | Notes for us |
|---------|--------------|
| Kdenlive | Qt/QML on the MLT framework, desktop only, GPL. Proof that Qt carries a serious NLE; GPL means we read ideas, not code |
| Shotcut | Qt and MLT, GPL; desktop only |
| Olive | Qt NLE in C++, GPL, long rewrite history |
| OpenShot | Qt, Python and libopenshot, GPL |
| Flowblade | GTK, GPL |
| DaVinci Resolve, Premiere, Final Cut | Closed; the pro reference for scopes and colour; not our target |
| Palmier Pro | A Swift, macOS-only editor with an MCP surface, mentioned in the Text Matrix analysis (not looked at) |

Lesson common to the GPL editors: none targets phones, and most share one engine (MLT) between preview and export, which is the property we keep with the single frame graph.

## Gap this project fills

A **free, open, offline editor with CapCut's breadth that runs on all five platforms** and whose project is a folder you own. CapCut has the breadth and none of the openness; OpenCut has the openness and, today, no editor; the GPL desktop editors have editors and no phones.
