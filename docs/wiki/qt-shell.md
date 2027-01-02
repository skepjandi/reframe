# Qt Shell

> **Status: Implemented on macOS.** `crates/app` builds a Qt Quick window with `cxx-qt` 0.10.0 and Qt 6.12.0 (Homebrew) on macOS arm64, and an offscreen test loads it with no QML warnings. Windows and Linux are **not built** here; Android (emulator) and iOS (simulator) build and pass `--selftest` ([Mobile Build](./mobile-build.md)). Facts marked *read* come from pages fetched on 2026-11-28; API claims from memory are `[INFERENCE]`. The reasoning behind the stack is shared with the sibling project OpenDesigner, whose desktop shell uses the same pattern. The editor session behind the window — the `Editor` QObject, its JSON snapshots and every action — is documented in [App Session](./app-session.md).

## Why Qt

The shell is not where the risk is: the preview surface and timeline are custom rendering under any toolkit. Everything around them (text input and IME, accessibility, native dialogs and menus, high-DPI, file pickers, packaging for five platforms) is something Qt ships and a young Rust UI toolkit leaves to us. Qt is also the one mature toolkit that targets all five platforms from one QML codebase.

Alternatives considered: GPUI (fast, pre-1.0, no mobile), Flutter, Tauri or a webview, per-platform native shells (SwiftUI, Jetpack Compose, WinUI, GTK). The decision is logged in the [Roadmap](./roadmap.md#decision-log). Because the core never imports a UI toolkit ([Architecture](./architecture.md#the-central-rule-the-core-is-ui-agnostic)), the choice is replaceable.

Costs, stated plainly:

- **Two languages, one build.** Rust core and glue, QML for presentation. `cxx-qt` generates the C++ the `QObject` needs; Cargo drives the build in Cargo-only mode (no CMake yet).
- **`cxx-qt` is pre-1.0** (0.10.0, 2026-08-24; MIT or Apache-2.0; MSRV 1.85; KDAB), pinned exactly. Its README says CI runs on Linux, Windows, macOS and WebAssembly and that other Qt platforms "should work" but are not tested regularly (*read*).
- **Mobile builds work for development** ([below](#mobile)); distribution (signing, stores) is open.
- **Heavier distribution and LGPL obligations** ([Licensing](#licensing)).

## Layers

```
 QML (presentation)  ──►  editor.rs (one QObject, cxx-qt)  ──►  state.rs (Qt-free)  ──►  core / engine / media / audio
```

| Layer | Where | Rule |
|-------|-------|------|
| QML | `crates/app/qml/` | Window, panels, gestures, theme. Reads JSON the editor publishes and calls its invokables. No project logic, no parsing beyond reading that JSON |
| Exports leaving a phone | `crates/app/src/share.rs`, `ios/share.mm`, `android/package/src/surf/reframe/Exports.java`, `crates/app/cpp/share_android.cpp` | An export is written to the app's own folder. On Android 10 and later it then moves to the shared folder for its kind through `MediaStore`, which takes no permission; on 9 it can only be shared. On iOS the user saves it to Photos (permission to add, not to read) or shares it. Only exports the user started from the sheet move; those of an agent stay in the project |
| Phone import pickers | `crates/app/src/media_picker.rs`, `ios/media_picker.mm`, `android/package/src/surf/reframe/ReframeActivity.java`, `crates/app/cpp/media_picker_android.cpp` | On iOS and Android the Import action opens an `ImportSheet` (Photos & videos, Files); desktop opens the file dialog. `Editor.pickMedia(kind)` starts a native picker (iOS: `PHPickerViewController`, photos only; Android: system photo picker and document picker, through a `QtActivity` subclass that copies each content URI into the cache and answers over JNI) and returns `false` where there is none, so the shell falls back to `FileDialog`. The answer arrives as the `mediaPicked(paths, failed)` signal and goes through `import_media`. Qt's own Android `FileDialog` returns `content://` URLs that `import_media` cannot open, which is why Android Files is native too. Built and linked by `ios/CMakeLists.txt` (PhotosUI) and `build.rs` (Android only). Android was exercised on an API 37 arm64 emulator (photo picker, two items, both imported into a saved project); iOS was built and linked for the simulator but not run: the only simulator runtime that runs Qt's x86_64 iOS build is iOS 18, which is not installed, so `PHPickerViewController` is unexercised and no phone was used `[INFERENCE]` |
| Sharing into reframe | `ShareActivity.java`, `ReframeActivity.java`, `crates/app/src/media_picker.rs`, `ShareSheet.qml` | Android only. *Share* in another app opens reframe and asks: a new project, or the open one. Then the files take the way of the pickers. iOS needs an extension of its own with a shared app group, which is not there |
| The updater object | `crates/app/src/updater.rs`, `qml/UpdateDialog.qml` | `Updater` is a second small `QObject`: a `state` JSON property (`supported`, `phase`, `current`, `latest`, `notes`, `downloaded`, `total`, `error`, `auto_check`) and `setConfigDir`, `check`, `install`, `setAutoCheck`, `restart`. All logic is in `reframe-update` ([Update Crate](./update-crate.md)); `supported` is false on store builds and development runs, which hides the menu entry. `--selftest` never calls `setConfigDir`, so tests make no network request |
| The editor object | `crates/app/src/editor.rs` | `Editor` is a `QObject` whose properties are the JSON snapshots the session publishes (`project`, `timeline`, `inspector`, `assets`, `history`, `registries`, `exportStatus`, `recent`, plus `previewUrl`, `playing`, `playhead` and the last error `message`). One invokable, `invoke(action, argsJson)`, runs every action; a few hot paths (`undo`, `redo`, `play`, `pause`, `togglePlay`, `seek`) have their own. Worker threads (preview, media, export) wake it through a notifier; a 16 ms ticker runs only while playing |
| `EditorState` | `crates/session/src/state.rs` | The editor's session and actions without Qt (project store, history, selection, playhead, zoom, workers), unit-tested without a window |
| Rust crates | `crates/core`, later `engine`, `media`, `audio`, `ai` | Never depend on Qt |

Two cxx-qt/QML pitfalls from the sibling project: a QML property named `onFoo` is parsed as a signal handler, and an invokable `setX` collides with the generated setter of a property `x`. Multi-word properties need an explicit `cxx_name` to be camelCase in QML.

The whole session API — every property, invokable, action name, argument and JSON field — is documented in [App Session](./app-session.md); QML never does time arithmetic, so all geometry arrives pre-computed in the snapshots.

## Window layout

Desktop (the familiar editor layout; the arrangement is functional convention shared by every NLE):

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

The reusable component library and fixture-driven UI test are built. `main.qml` partially wires the live `Editor`: project open/save/recent, import/add media, preview and transport, timeline edits, generic inspector fields, filter/effect/text/audio/caption actions and simple export. Advanced controls remain incomplete; see [App Session](./app-session.md#current-qml-wiring). `--selftest-e2e` exercises the real window with synthesized input and generated media, then decodes the exported output.

### The window's frame

On macOS, Windows and Linux the editor's top bar is the title bar; the system's own is gone. How it looks is in [DESIGN.md](../../DESIGN.md#components). `WindowChrome.qml` says which system does what and how much room the bar's content leaves; `WindowFrame.qml` lies over everything in the window, dialogs included; `WindowDragArea.qml` moves the window (`startSystemMove`) and maximizes it on a double click; `WindowButtons.qml` draws minimize, maximize and close.

| System | What stays the system's | How |
|--------|-------------------------|-----|
| macOS | Its three buttons, shadow, corners, full screen | `cpp/window_chrome_macos.mm`: Qt's `ExpandedClientAreaHint` and `NoTitleBarBackgroundHint`, a hidden title and an empty unified toolbar, in whose height AppKit centres the buttons. The bar's height and left inset are measured from the buttons, not from the safe area, which macOS 27 makes higher (66 against 52). The flags are set after the window exists: set from the start, Qt makes it higher by a title bar |
| Windows | Shadow, corners, resizing, snapping, animations | `cpp/window_chrome_windows.cpp` filters native messages: `WM_NCCALCSIZE` gives the caption's place to the content (Qt measures the frame afterwards), `WM_NCHITTEST` answers for the top edge and reports our maximize button as the system's, so that Windows 11 offers its window layouts. Qt's `ExpandedClientAreaHint` is not used here: in 6.9 it draws a caption of its own over ours |
| Linux | Moving and resizing (the window manager's) | `FramelessWindowHint`, our border, and edges that call `startSystemResize` |

Two traps on Windows. Messages from the queue reach the filter with a null `result`. And a maximized window that covers a screen without a taskbar is full screen to Qt, which would hide the buttons, so it leaves one pixel free.

A dialog uses `Overlay.modal: Scrim { }`: that is how the frame knows to take the bar over while the dialog is open. The HDR picture and the component gallery are windows with the system's title bar.

*New project* (`NewProjectSheet`) is one dialog for desktop and phone: video, photo or design, its size, and, when an agent can answer, what to make. The open project stays until the new one is there; a description that was not used stays in the field.

Phone: the app opens on a **project list** (`ProjectHome`: New project, recent projects). On iOS and Android projects live in the app's own storage ([project library](./app-session.md#session-lifecycle)): no folder is ever asked for, picked media goes straight on the timeline, a card's menu deletes the project, and going to the background saves. This flow is verified on macOS at phone width with `--e2e-library=<folder>`, not yet on a device. The editor is its own phone arrangement, not the desktop one squeezed: a top bar (back, project name over the canvas summary, overflow, Export), an edge-to-edge player with one transport row (time, play, undo and redo), a flat timeline, and a bottom **toolbar that follows the selection**: the tools when nothing is selected, the clip's actions and tools (Split, Adjust, Speed, Volume, Filters, Effects, Transitions, Duplicate, Delete) when one is. A tool opens its panel **docked under the timeline** (`DockedPanel`), so the player and the clip stay on screen; Done or the Back key closes it. Menus are **action sheets**, dialogs dock to the bottom edge, and New project and Export are bottom sheets with no file dialog (the export goes to the Movies folder). Wider than tall, the phone turns to two columns (player left, editing right). Tablet and landscape tablets use the desktop layout with narrower side panels. The layout switches on window width and pointer type, not on OS, so a small desktop window and a tablet behave the same.

Touch targets are at least 48 dp (Android) and 44 pt (iOS) `[INFERENCE]` from the platforms' human-interface guidance; the [Design System](./design-system.md) lists the rest.

## File dialogs, and files the app is started with

`QtQuick.Dialogs` shows the dialogs of the system. On Linux Qt reaches them through `xdg-desktop-portal`, with a plug-in that it loads by itself only in Flatpak and Snap. `crates/app/src/portal.rs` sets `QT_QPA_PLATFORMTHEME=xdgdesktopportal` before Qt starts, when there is a session bus, a portal service and a backend with a file chooser, and the user has not set another theme. It is not set blindly, because the plug-in shows nothing at all when no portal answers. Then Qt Quick's own dialogs are used, which cannot make a folder: `backend.nativeDialogs` is false, and saving a project asks for the folder in a field with a new one suggested.

`main.qml` gives the arguments of the program to `reframe_session::opened`: a project opens, other files are imported as if they had been dropped on the window. Qt takes its own options out first, and what begins with `-` is no file. The Linux package registers for MP4, WebM and QuickTime (`surf.reframe.desktop`).

## Timeline rendering

The timeline is the hardest UI: 500+ clips, thumbnails, waveforms, a playhead, snapping, drag and pinch-zoom at 60 fps. Options: delegates in a `ListView`/`Repeater` (simple, slow past a few hundred items), a custom `QQuickItem` with scene-graph nodes (fast, more C++/Rust glue), or drawing clips as one batched texture. Whichever wins, clip geometry is computed in Rust from `Ticks` and pixels-per-second and published in the timeline JSON (`x`, `width`, `playhead_x`), so QML never does time arithmetic ([App Session](./app-session.md#published-json)).

## Preview surface

Engine frames reach Qt Quick through a `QQuickImageProvider` (`cpp/frame_provider.cpp` calling into `preview.rs`): the session publishes `previewUrl` as `image://frames/<generation>`, and clip thumbnails and asset posters come from the same bridge (`image://thumbs/…`), on a thread of their own so that the player never waits for them. Details in [App Session](./app-session.md#preview-pipeline); the design options considered are in [Media Engine](./media-engine.md#preview-surface). The shell exposes the result as one QML item, so the choice does not leak into panels.

### HDR on screen

`qml/HdrWindow.qml` is a window of its own for the picture of an HDR project (macOS, iOS from 16 on, and Windows). Everything else is drawn for normal screens.

- It asks for scRGB with `_qt_sg_hdr_format`, a property that Qt 6.9.3 reads when it makes the window's swap chain (`QSGRhiSupport::applySwapChainFormat`). On a screen without HDR, Qt silently takes the normal format, so `cpp/hdr_window.cpp` reads what it became and sets `showsHdr`. It needs `rhi/qrhi.h`; `build.rs` finds the folder.
- Qt Quick turns every picture into 8 bits. `image://frames/hdr/<generation>` therefore holds the high and the low bytes of the 16-bit PQ signal side by side, and `shaders/hdr_view.frag` joins them, converts to linear BT.709 and scales to the window's white: 1.0 on a Mac, 203/80 on Windows.
- `shaders/build.sh` compiles the shader with `qsb`; the result is committed.
- Android and Linux do not offer it: Qt Quick draws there with OpenGL, which has no HDR windows in Qt 6.9. It would need the app to be drawn with Vulkan.
- **After a Qt update**, check that the property still works: on an HDR screen the window's title must be "HDR picture".

## Qt version and modules

Local development: Qt 6.12.0 from Homebrew (`qmake -v` read 2026-11-28). Releases and CI use **Qt 6.9.3 on every platform** (`.qt-version`, read by the workflows, `scripts/qt-env.sh`). **6.9 is the minimum**: the interface uses `SafeArea`, which older versions do not have. The Windows and Linux releases up to 1.1.2 were built with 6.8.3 and logged QML errors for it. A 2025 report in `cxx-qt` issue #1250 had 6.9.3 working on iOS and 6.10.1 showing UI errors, so a newer minor is taken deliberately. The mobile spikes ([Mobile Build](./mobile-build.md)) used **6.9.3 on all three kits** (macOS, Android, iOS), which built and passed `--selftest` on Android and iOS; 6.10 and later were not tried on mobile.

**No natively compiled QML functions before Qt 6.10.3.** Qt's collector marks what such a function holds. In 6.9.3 that loop takes a child from its list instead of the element it just looked at, so it never ends and takes all memory once the element has something in it. It happens only when the collector runs at that very moment: twice in 56 runs of the UI self-test on Linux. `reframe_choose_qml_code` (`crates/app/cpp/frame_provider.cpp`) therefore sets `QML_DISK_CACHE=aot-bytecode,qmlc` on these versions, unless it is set already. The bytecode still comes ready-made with the app. It costs next to nothing: 16.2 instead of 15.7 ms for a step of scrolling 500 clips, 582 instead of 569 ms to start (release build, Ubuntu 22.04 on CI, medians of 6 and 5 runs). It can go when `.qt-version` is 6.10.3 or later.

**Linked modules** are listed in `QT_MODULES` in `crates/app/build.rs`, currently `Quick` (plus `cxx-qt-lib`'s `qt_full`: Core, Gui, Qml). **QML imports at runtime:** `QtCore`, `QtQuick`, `QtQuick.Controls`, `QtQuick.Layouts`, and `QtQuick.Dialogs`. Qt Quick Dialogs 2 provides the file/folder dialogs; its Qt 6.12 headers offer the LGPL-3.0-only option (`LicenseRef-Qt-Commercial OR LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only`, checked 2026-11-29). The QML runtime import needs no extra desktop C++ link; static mobile linking remains to be verified. None is GPL-only.

## Licensing

Qt's open-source licensing: most modules are available under LGPLv3 or GPLv3; some are **GPLv3 only** under the open-source option. reframe's own code is licensed under **MPL-2.0** ([LICENSE](../../LICENSE)); an MPL-2.0 app may link LGPLv3 Qt **dynamically** if it meets the LGPL duties below (notice, license text, Qt source offer, user can re-link and run the result). Qt's page also says static linking can pull the application itself under the LGPL, so the dynamic-linking rule is not optional. The GPL-only modules stay banned: linking one would require the combined work to be GPL.

| Rule | Why |
|------|-----|
| Link Qt **dynamically**, never statically (desktop and Android) | LGPLv3 relinking |
| Ship licence texts and a Qt attribution with the app: the `licenses/` folder and **More actions, Licences** ([Store Release](./store-release.md#desktop-releases-github)) | LGPLv3 |
| Use only modules offered under LGPLv3 | GPL-only code would force the app to GPL |
| The linked-module list in `crates/app/build.rs` and the QML imports above are an allowlist reviewed in PRs | [Invariant 11](../../AGENTS.md#architecture-invariants) |

**Banned: Qt modules under GPLv3 only** (list from the sibling project's check against Qt 6.12; re-verify when the Qt version is pinned): Qt Canvas Painter, Qt CoAP, Qt Graphs, Qt GRPC, Qt HTTP Server, Qt Lottie Animation, Qt MQTT, Qt Network Authorization, Qt Qml Compiler, Qt Quick 3D, Qt Quick 3D Physics, Qt Quick Timeline, Qt Virtual Keyboard, Qt Wayland Compositor. Qt Quick Timeline (keyframe animation for QML objects) and Qt Lottie are tempting for a video editor and are out: our keyframes and animated stickers are our own data rendered by `engine`. Platform deployment tools can copy banned plug-ins into a bundle although nothing imports them (found by the sibling project with `macdeployqt`), so every packaging script deletes banned names and fails if any remain.

**Banned: GPL-only third-party libraries**, for example KDDockWidgets. Docking, if we need it, is QML `SplitView` plus our own panel manager.

### The iOS problem

Qt's current "Obligations of the GPL and LGPL" page (*read* 2026-11-28) says, among the LGPL requirements: the user must be able to change and re-link the library and **run the re-linked binary** ("in practice this forbids the creation of closed devices, also known as tivoization"); and "some means of distribution, such as online application stores, may have rules that are in conflict with LGPL, in which case those cannot be used with the LGPL licensing option of Qt". It recommends the commercial licence for non-open-source projects and in cases of doubt. On iOS Qt is normally built static, which the same page says can pull the application itself under the LGPL.

A September 2026 Stack Overflow question describes building Qt 6.10.3 as shared frameworks for iOS and wrapping plug-ins as frameworks, with the licensing side asked separately and **no answers** (*read*). We treat that as unproven.

So: **Android and desktop (direct downloads, Flatpak, and Google Play once its rules are checked against the LGPL in Phase 0) use LGPL Qt dynamically. The Apple App Store is blocked until a decision is made.** Because reframe is closed source for now, the "static linking pulls the app under the LGPL" risk is a larger problem than it would be for an open project, which makes option 1 the likely answer. Options, in order of cost: (1) a commercial Qt licence for iOS builds only, which leaves everything else on LGPL; (2) distribute iOS outside the App Store where the platform permits it; (3) a native iOS shell (SwiftUI) over the same Rust core, which the UI-agnostic core allows and which gives up "one UI codebase" on iOS. This is a Phase 0 decision ([Roadmap](./roadmap.md#risks) risk 1); none of this page is legal advice.

### Licence texts

The project menu has a Licences entry that opens `LicencesDialog.qml`, a popup that lists every component in the package with its licence and shows the licence texts offline. The dialog reads the `licences` and `licence_text` ops (see [App Session](./app-session.md#assets)). `licenses.rs` resolves the texts in this order: the `licenses/` folder beside the executable (Windows `<app folder>/licenses`, Linux AppImage `usr/bin/licenses`), `../Resources/licenses` in a macOS bundle (`Contents/Resources/licenses`), then the working directory's ancestors for development; then the copy embedded at build time when `REFRAME_LICENSES_DIR` named a folder (`crates/app/build.rs` reads its `index.json` and every listed text, and a missing or invalid file fails the build); then the built-in reframe licence (`LICENSE`, `NOTICE.md`). A folder that exists but cannot be read falls back to the embedded copy and the dialog shows the error. Only the built-in fallback shows the "not installed" notice. `scripts/android-build.sh` and `scripts/ios-build.sh` run `cargo xtask licenses` into `target/licenses/<triple>` and export `REFRAME_LICENSES_DIR` to it, so phone builds carry the texts inside the binary. On a phone the dialog is a full-screen sheet with a Back button and shows one pane at a time: Back, Escape or the Android Back key return from a text to the list, and Escape or Back from the list closes it. On desktop and tablet the component list sits beside the text, and Escape closes the dialog.

## Mobile

Both mobile builds work for development, verified by scripts on 2026-11-28 with **Qt 6.9.3** (kits from `aqtinstall`): Android **arm64-v8a on the `Medium_Phone` emulator** and iOS **on the iOS 18.6 simulator (x86_64 under Rosetta)**. Full commands, workarounds, timings and the PASS/FAIL table are in [Mobile Build](./mobile-build.md); the summary:

| Platform | State | What it needed |
|----------|-------|----------------|
| Android | Debug APK (55 MB) builds with Cargo (`cxx-qt` against Qt for Android's qmake) plus `androiddeployqt`/Gradle, installs on the emulator, and `--selftest` loads `main.qml` and exits cleanly (`scripts/android-build.sh`, `scripts/android-run-selftest.sh`) | `crates/mobile` (a `cdylib` exporting `main`); unsuffixed `libQt6*.so` symlinks because Qt for Android names libraries `libQt6Core_arm64-v8a.so`; `reframe_app::run_with_args`, because Rust's `std::env::args()` is empty in a `dlopen`ed library |
| iOS | Debug `.app` (106 MB, Qt linked statically) builds with Cargo (staticlib) plus CMake/Xcode, installs on the simulator and `--selftest` passes (`scripts/ios-build.sh`, `scripts/ios-run-selftest.sh`) | Qt's iOS kit has no arm64 simulator slice (arm64 is device only, x86_64 is simulator only), so the simulator app is x86_64 and needs an iOS 18 runtime; `-include arm_acle.h` for Qt 6.9's `__yield()` under Xcode 26 clang; CMake is needed to link Qt's static plug-ins |
| iOS device, App Store | Not built. Needs the owner's signing identity; the App Store stays blocked by the licensing decision above | |

The shell itself needed no change for mobile besides `run_with_args`. **Recommendation:** keep Cargo-only (Cargo drives the Rust and `cxx-qt` build; no `cxx_qt_import_crate`) on desktop and Android, and use a small CMake project only for the iOS link step, because Qt's CMake helpers are what pull in the static platform and QML plug-ins. See [Mobile Build](./mobile-build.md#cargo-only-or-cmake).

## Icons, theme and text

See [Design System](./design-system.md). Icons are vendored vector SVGs drawn through one `Icon` component, never emoji or Unicode symbols.

## Testing

The editor's logic is unit-tested without Qt across the session modules ([App Session](./app-session.md#testing)). `crates/app/tests/selftest.rs` runs the real binary offscreen (`QT_QPA_PLATFORM=offscreen`, `QT_QUICK_BACKEND=software`) with `--selftest`, which loads `qml/main.qml`, then `Qt.quit()`s; the test fails on a non-zero exit, any `qml:` warning or any `Error` in the log. A second test runs the scripted UI session (`--selftest-ui`, `UiSelfTest.qml` driven by the `UiDriver` event synthesizer): every component, the three layout classes, synthesized mouse, touch, wheel and key input, accessibility, contrast, fonts, icons and timeline numbers; it fails on any `UITEST FAIL` line. That is how mistakes in QML are caught: there is no `qmllint` step because it cannot resolve the module registered by `cxx-qt-build` and would add noise (sibling project's finding).
