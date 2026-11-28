# Qt Shell

> **Status: Skeleton implemented on macOS.** `crates/app` builds a Qt Quick window with `cxx-qt` 0.10.0 and Qt 6.12.0 (Homebrew) on macOS arm64, and an offscreen test loads it with no QML warnings. Windows, Linux, Android and iOS are **not built** here. Facts marked *read* come from pages fetched on 2026-11-28; API claims from memory are `[INFERENCE]`. The reasoning behind the stack is shared with the sibling project OpenDesigner, whose desktop shell uses the same pattern.

## Why Qt

The shell is not where the risk is: the preview surface and timeline are custom rendering under any toolkit. Everything around them (text input and IME, accessibility, native dialogs and menus, high-DPI, file pickers, packaging for five platforms) is something Qt ships and a young Rust UI toolkit leaves to us. Qt is also the one mature toolkit that targets all five platforms from one QML codebase.

Alternatives considered: GPUI (OpenCut's desktop choice; fast, pre-1.0, no mobile), Flutter, Tauri or a webview, per-platform native shells (SwiftUI, Jetpack Compose, WinUI, GTK). The decision is logged in the [Roadmap](./roadmap.md#decision-log). Because the core never imports a UI toolkit ([Architecture](./architecture.md#the-central-rule-the-core-is-ui-agnostic)), the choice is replaceable.

Costs, stated plainly:

- **Two languages, one build.** Rust core and glue, QML for presentation. `cxx-qt` generates the C++ the `QObject` needs; Cargo drives the build in Cargo-only mode (no CMake yet).
- **`cxx-qt` is pre-1.0** (0.10.0, 2026-08-24; MIT or Apache-2.0; MSRV 1.85; KDAB), pinned exactly. Its README says CI runs on Linux, Windows, macOS and WebAssembly and that other Qt platforms "should work" but are not tested regularly (*read*).
- **Mobile builds are uncharted** ([below](#mobile)).
- **Heavier distribution and LGPL obligations** ([Licensing](#licensing)).

## Layers

```
 QML (presentation)  ──►  editor.rs (one QObject, cxx-qt)  ──►  state.rs (Qt-free)  ──►  core / engine / media / audio
```

| Layer | Where | Rule |
|-------|-------|------|
| QML | `crates/app/qml/` | Window, panels, gestures, theme. Reads JSON the editor publishes and calls its invokables. No project logic, no parsing beyond reading that JSON |
| The editor object | `crates/app/src/editor.rs` | `Editor` is a `QObject` with properties (JSON strings and flags) and invokables. Every action calls `EditorState`, reports a rejection as a message, republishes the snapshot |
| `EditorState` | `crates/app/src/state.rs` | The editor's state and actions without Qt, unit-tested without a window |
| Rust crates | `crates/core`, later `engine`, `media`, `audio`, `ai` | Never depend on Qt |

Two cxx-qt/QML pitfalls from the sibling project: a QML property named `onFoo` is parsed as a signal handler, and an invokable `setX` collides with the generated setter of a property `x`. Multi-word properties need an explicit `cxx_name` to be camelCase in QML.

## Window layout

Desktop (the familiar editor layout; the arrangement is functional convention shared with CapCut, OpenCut's desktop shell and every NLE, not CapCut's visual design):

```
┌──────────────────────────────────────────────────────────────┐
│ top bar: project · aspect ratio · undo/redo · export          │
├────────────┬─────────────────────────────────┬───────────────┤
│ tool rail  │                                 │ details       │
│ + panel:   │   player (preview)              │ (video, audio,│
│ media,     │                                 │  speed, anim, │
│ audio,     │                                 │  adjust …)    │
│ text, fx,  │                                 │               │
│ transitions│                                 │               │
├────────────┴─────────────────────────────────┴───────────────┤
│ timeline: ruler · overlay tracks · main track · audio tracks  │
└──────────────────────────────────────────────────────────────┘
```

The shell skeleton implements this frame with the Media, Player, Details and Timeline panels (`qml/main.qml`, `qml/Panel.qml`) and an empty-project canvas shaped by the project's aspect ratio.

Phone (portrait): the player on top, the timeline below it, a **bottom toolbar** of the selected clip's tools that opens as a sheet; media pool and details open as full-height sheets. Tablet and landscape phones use the desktop layout with narrower side panels. The layout switches on window width and pointer type, not on OS, so a small desktop window and a tablet behave the same.

Touch targets are at least 48 dp (Android) and 44 pt (iOS) `[INFERENCE]` from the platforms' human-interface guidance; the [Design System](./design-system.md) lists the rest.

## Timeline rendering

The timeline is the hardest UI: 500+ clips, thumbnails, waveforms, a playhead, snapping, drag and pinch-zoom at 60 fps. Options: delegates in a `ListView`/`Repeater` (simple, slow past a few hundred items), a custom `QQuickItem` with scene-graph nodes (fast, more C++/Rust glue), or drawing clips as one batched texture. The Phase 0 timeline spike decides; whichever wins, clip geometry is computed in Rust from `Ticks` and pixels-per-second so QML never does time arithmetic.

## Preview surface

How engine frames reach Qt Quick is a Phase 0 spike with three candidates, detailed in [Media Engine](./media-engine.md#preview-surface). The shell exposes the result as one QML item, so the choice does not leak into panels.

## Qt version and modules

Local development: Qt 6.12.0 from Homebrew (`qmake -v` read 2026-11-28). CI for the sibling project uses Qt 6.8.3 on Windows and the distribution's Qt 6.4 on Ubuntu 24.04. The Qt minor used for releases is **not chosen**: a 2025 report in `cxx-qt` issue #1250 had Qt 6.9.3 working on iOS and 6.10.1 showing UI errors, so the minor is pinned per platform after the mobile spikes.

**Linked modules** are listed in one constant, `QT_MODULES` in `crates/app/build.rs`, currently `Quick` (plus what `cxx-qt-lib`'s `qt_full` feature brings: Core, Gui, Qml). **QML imports at runtime:** `QtQuick`, `QtQuick.Controls` (the Basic style, which takes our theme), `QtQuick.Layouts`. None is on the GPL-only list below.

## Licensing

Qt's open-source licensing: most modules are available under LGPLv3 or GPLv3; some are **GPLv3 only** under the open-source option. Reframe's own code is currently **proprietary** ([LICENSE](../../LICENSE)); a closed-source app may link LGPLv3 Qt **dynamically** if it meets the LGPL duties below (notice, license text, Qt source offer, user can re-link and run the result). Qt's page also says static linking can pull the application itself under the LGPL, so the dynamic-linking rule is not optional. The later open-source licence must be chosen compatible with this (MPL-2.0 is a candidate, not a decision).

| Rule | Why |
|------|-----|
| Link Qt **dynamically**, never statically (desktop and Android) | LGPLv3 relinking |
| Ship license texts and a Qt attribution in the app (About dialog, `THIRD_PARTY`) | LGPLv3 |
| Use only modules offered under LGPLv3 | GPL-only code would force the app to GPL |
| The linked-module list in `crates/app/build.rs` and the QML imports above are an allowlist reviewed in PRs | [Invariant 11](../../AGENTS.md#architecture-invariants) |

**Banned: Qt modules under GPLv3 only** (list from the sibling project's check against Qt 6.12; re-verify when the Qt version is pinned): Qt Canvas Painter, Qt CoAP, Qt Graphs, Qt GRPC, Qt HTTP Server, Qt Lottie Animation, Qt MQTT, Qt Network Authorization, Qt Qml Compiler, Qt Quick 3D, Qt Quick 3D Physics, Qt Quick Timeline, Qt Virtual Keyboard, Qt Wayland Compositor. Qt Quick Timeline (keyframe animation for QML objects) and Qt Lottie are tempting for a video editor and are out: our keyframes and animated stickers are our own data rendered by `engine`. Platform deployment tools can copy banned plug-ins into a bundle although nothing imports them (found by the sibling project with `macdeployqt`), so every packaging script deletes banned names and fails if any remain.

**Banned: GPL-only third-party libraries**, for example KDDockWidgets. Docking, if we need it, is QML `SplitView` plus our own panel manager.

### The iOS problem

Qt's current "Obligations of the GPL and LGPL" page (*read* 2026-11-28) says, among the LGPL requirements: the user must be able to change and re-link the library and **run the re-linked binary** ("in practice this forbids the creation of closed devices, also known as tivoization"); and "some means of distribution, such as online application stores, may have rules that are in conflict with LGPL, in which case those cannot be used with the LGPL licensing option of Qt". It recommends the commercial licence for non-open-source projects and in cases of doubt. On iOS Qt is normally built static, which the same page says can pull the application itself under the LGPL.

A September 2026 Stack Overflow question describes building Qt 6.10.3 as shared frameworks for iOS and wrapping plug-ins as frameworks, with the licensing side asked separately and **no answers** (*read*). We treat that as unproven.

So: **Android and desktop (direct downloads, Flatpak, and Google Play once its rules are checked against the LGPL in Phase 0) use LGPL Qt dynamically. The Apple App Store is blocked until a decision is made.** Because Reframe is closed source for now, the "static linking pulls the app under the LGPL" risk is a larger problem than it would be for an open project, which makes option 1 the likely answer. Options, in order of cost: (1) a commercial Qt licence for iOS builds only, which leaves everything else on LGPL; (2) distribute iOS outside the App Store where the platform permits it; (3) a native iOS shell (SwiftUI) over the same Rust core, which the UI-agnostic core allows and which gives up "one UI codebase" on iOS. This is a Phase 0 decision ([Roadmap](./roadmap.md#risks) risk 1); none of this page is legal advice.

## Mobile

| Platform | State | Known issues |
|----------|-------|--------------|
| Android | Not built. Rust targets `aarch64-linux-android` and others are installed on the development machine; Qt for Android and the NDK are not set up | `cxx-qt` Android builds are untested upstream; Qt's Android deployment (Gradle) wraps the Rust staticlib/cdylib `[INFERENCE]` |
| iOS | Not built. `aarch64-apple-ios` and `aarch64-apple-ios-sim` targets are installed | Issue #1250: needed patches for framework include paths and `.prl` handling, fat static libraries needing `lipo` thinning (gone with Qt 6.9.3 and iOS SDK 26.2 per the reporter), wrong SDK `libz`/`libSystem` picked up from `LIBRARY_PATH`; one report of Qt 6.10.1 UI errors. Build was by hand through Qt Creator and CMake, not Cargo-only |

Because Cargo-only mode is unlikely to be enough on mobile, the build may move to CMake with `cxx_qt_import_crate`, which the `cxx-qt` book documents `[INFERENCE]`. That is a build-system decision logged by the PR that makes it.

## Icons, theme and text

See [Design System](./design-system.md). Icons are vendored vector SVGs drawn through one `Icon` component, never emoji or Unicode symbols.

## Testing

The editor's logic is unit-tested in `state.rs` without Qt. `crates/app/tests/selftest.rs` runs the real binary offscreen (`QT_QPA_PLATFORM=offscreen`, `QT_QUICK_BACKEND=software`) with `--selftest`, which loads `qml/main.qml`, then `Qt.quit()`s; the test fails on a non-zero exit, any `qml:` warning or any `Error` in the log. That is how mistakes in QML are caught: there is no `qmllint` step because it cannot resolve the module registered by `cxx-qt-build` and would add noise (sibling project's finding). Gestures need a scripted session driven from QML as the sibling project does; that arrives with the first interactive panels.
