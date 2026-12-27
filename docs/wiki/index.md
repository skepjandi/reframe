# reframe Wiki

> Project knowledge base for contributors and AI agents. All pages are automatically synced to the [GitHub Wiki](https://github.com/skepjandi/reframe/wiki) on every merge to `main`.

**Project status: foundation plus classical AI.** The Cargo workspace, integer-time core (`reframe-core`), headless CLI, Qt shell skeleton, and the model-free classical `reframe-ai` slice exist and are tested. Other features remain design. Pages describe the *intended* design and carry a `Status` banner until the code lands; claims not yet checked are labelled `[INFERENCE]`.

reframe is a local-first video editor for **iOS, Android, macOS, Windows and Linux**, from one codebase: a Rust core under a Qt 6 Quick (QML) shell. No account, no analytics, no server of ours. **The repository is public and open source under the Mozilla Public License 2.0** ([LICENSE](../../LICENSE)).

## Pages

| Page | Description |
|------|-------------|
| [Roadmap](./roadmap.md) | Goal, principles, phases with exit criteria, Phase 0 spikes, performance budgets, **risks**, open questions, decision log |
| [Feature Checklist](./feature-checklist.md) | Every feature, its phase, how we build it, its status, and what we deliberately do not build |
| [Architecture](./architecture.md) | Crates, trust zones, threads, data flow, the "core is UI-agnostic" rule, platforms |
| [Qt Shell](./qt-shell.md) | Why Qt, QML / `Editor` object / `EditorState` layers, desktop and touch layouts, **Qt licensing and the iOS problem**, mobile build status |
| [App Session](./app-session.md) | The `crates/app` editor session: `EditorState` and the `Editor` object, every action, the published JSON, workers, and the current QML wiring state |
| [Transparency and image sequences](./transparency.md) | Exports without a background, PNG sequences, animated WebP, and how soft edges stay clean |
| [Timelines for Other Editors](./timeline-export.md) | The cut as an OpenTimelineIO file: what goes along and what does not |
| [Media Engine](./media-engine.md) | Time, decode, GPU compositing, audio, export, FFmpeg policy, per-platform codecs, performance |
| [Mobile Build](./mobile-build.md) | Android and iOS build and self-test status, packaging scripts, evidence tables |
| [VM Testing](./vm-testing.md) | Driving the macOS app in a Tart virtual machine without touching the host desktop: boot, input, accessibility tree, exports, limits |
| [Store Release](./store-release.md) | Bundle IDs, and how to build the `.pkg` (Mac App Store), `.ipa` (iOS) and `.aab` (Google Play); signing, upload, store rules |
| [Project Format](./project-format.md) | The project folder, the timeline model, operations, history and autosave |
| [AI Features](./ai-features.md) | On-device captions, cutout, denoise, stabilization, tracking and the rest: models, licences, platform limits |
| [Media Crate](./media-crate.md) | The vendored LGPL FFmpeg build, bindings decision, probe/decode/encode/GIF API, test evidence |
| [Engine Crate](./engine-crate.md) | CPU reference compositor: transform, 17 blend modes, masks, chroma key, 34 transitions, benchmark |
| [FX Crate](./fx-crate.md) | Colour grading, LUTs, 35 filters, 39 effects, text rendering and animation; generated id tables |
| [Audio Crate](./audio-crate.md) | Mixer, resampling, loudness, time-stretch, DSP, playback clock, recorder |
| [Render Crate](./render-crate.md) | The integration crate: frame graph, smart processing, audio plan, thumbnails, export |
| [Model Research](./model-research.md) | Verified licences, sizes and runtimes for on-device neural models; what is legally gated |
| [Classical AI Crate](./ai-crate.md) | Implemented model-free scene, beat, VAD, tracking, stabilization, flow/interpolation, auto-reframe, audio cleanup, colour, deflicker, upscaling and planners |
| [Neural Crate](./neural-crate.md) | The on-device model runtime: Whisper transcription, Silero VAD, U2-Net-P matte, optional RNNoise, the model store |
| [HTML Pages](./html-pages.md) | Scenes written in HTML and CSS: what a page may contain, limits, and what is refused |
| [HTML Trial](./html-trial.md) | Can Blitz draw scenes written in HTML and CSS? Pages, speed, size, faults and conditions, on five platforms |
| [Generate Crate](./generate-crate.md) | Pictures (FLUX.2 klein) and speech (Kokoro) on the user's own device: how, memory and time, limits |
| [Update Crate](./update-crate.md) | Self-update from GitHub Releases on Windows and Linux: release check, verified download, in-place install, the opt-in setting |
| [Agent Crate](./agent-crate.md) | The model layer of the built-in agent: streamed, tool-using conversations with the user's own provider (Anthropic, OpenAI, Gemini, OpenAI-compatible servers) |
| [Agent Tools](./agent-tools.md) | Every tool and edit an agent can use, with arguments; generated from the code |
| [Chat and AI Settings](./chat-and-ai-settings.md) | The Chat workspace, providers, keys, consent and what was sent |
| [Agent Skills](./agent-skills.md) | Editing know-how for agents: the built-in skills, trust, writing your own, installing them for other agents |
| [Agent Helpers](./agent-helpers.md) | Agents that do a part of the work and bring back a result: rights, budgets, writing your own |
| [Library](./library.md) | Icons, shapes, backgrounds, sounds and music that come with reframe, folders of the user, and whose work a file is |
| [Agent Evaluation](./agent-evaluation.md) | Tasks for the agent, graded by the project that comes out: running them, comparing, writing one |
| [Footage Index](./footage-index.md) | What is known about media files (speech, shots, sound): how it is made, stored and read by the agent's tools |
| [Edit Checks](./edit-checks.md) | Mistakes in an edit that can be measured, and numbers about its pace: `check_edit` and `reframe check` |
| [Pointing at Things](./pointing-at-things.md) | Notes on the picture: how the user shows an agent what they mean |
| [Agent Security](./agent-security.md) | What an agent may do without asking, and what a fooled one can do at worst |
| [Importing Graphics](./import-graphics.md) | SVG and Lottie files as graphics that can be edited, and what is refused |
| [Stills](./stills.md) | Thumbnails, covers and store screenshots of a project, and the rules of those who take them |
| [Servers for the Agent](./servers-for-the-agent.md) | Tools the user adds for the built-in agent, over the Model Context Protocol, and what has to be allowed |
| [Connect an Agent](./connect-an-agent.md) | `reframe mcp`: Claude Code, Codex, Gemini CLI and others edit a project |
| [Agents You Already Have](./outside-agents.md) | Claude Code, Codex, Gemini CLI, opencode and others in reframe's own chat, over the Agent Client Protocol |
| [Work in the Background](./background-work.md) | How an export or the agent goes on when a phone's user leaves the app |
| [Design System](./design-system.md) | The visual direction, tokens, type, icons, motion, adaptive layouts, accessibility |
| [Translations](./translations.md) | Adding a language, writing text that can be translated, the test languages |
| [Security](./security.md) | Assets, trust boundaries, hostile media and project files, network destinations |
| [Dependencies](./dependencies.md) | The vetted package list with evidence, the exceptions, the banned list |
| [Development Guide](./development-guide.md) | Toolchain, commands, repository layout, conventions |
| [Benchmarks](./benchmarks.md) | `cargo xtask bench`: the render and app cases, which roadmap budgets they measure, how to record and compare a baseline |

## AI Agent Note

If you are an AI agent modifying this repository, read [Architecture](./architecture.md), [Security](./security.md) and the current phase in the [Roadmap](./roadmap.md) before making significant changes. See `AGENTS.md` for the wiki-first rule and the architecture invariants.

## Documentation Philosophy

- **For contributors:** `docs/wiki/` is the source of truth; `CHANGELOG.md` records individual changes.
- **For AI agents:** names, paths and schema fields are precise. Intent is labelled as intent; unverified claims are labelled `[INFERENCE]`.
- **Wiki sync:** edit `docs/wiki/*.md` and open a PR. `.github/workflows/sync-wiki.yml` mirrors changes to the GitHub Wiki.

## See Also

- [GitHub Wiki](https://github.com/skepjandi/reframe/wiki)
- [CHANGELOG.md](../../CHANGELOG.md)
- [AGENTS.md](../../AGENTS.md)
