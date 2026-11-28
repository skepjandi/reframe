# Design System

> **Status: Implemented (UI kit).** The tokens and direction are locked in [`DESIGN.md`](../../DESIGN.md) and coded in `crates/app/qml/Theme.qml`; the component library, editor shell, gallery and scripted self-test below are built and pass. The direction was chosen provisionally on 2026-11-28 without a user interview; **the owner's `frontend-design` checkpoint may still change it**, and changes go to `DESIGN.md` first. No token changed during implementation.

## How the design skills are used

| Skill | Use here |
|-------|----------|
| `frontend-design` | Before each UI phase and each new surface: scan `DESIGN.md`, interview only unsettled dimensions, inject the anti-slop list. It is web-oriented; its aesthetic dimensions apply to QML as written |
| `hallmark` | The marketing website and release pages only (HTML/CSS). Not the Qt app; its floor is CSS-specific |
| `opendesigner` | App icon, store screenshots and feature graphics for Google Play and the App Store, once there is something to show |

## Principles

1. **Familiar structure, original surface.** The panel arrangement (tool rail and media, player, details, timeline) is how video editors work and what CapCut users expect; our colors, type, shapes and assets are our own ([CapCut Parity](./capcut-parity.md#what-one-to-one-means)).
2. **The timeline is the hero** ([DESIGN.md](../../DESIGN.md#direction)).
3. **Every control reachable by touch, keyboard and pointer.** Touch targets 48 dp or larger on phones; every desktop action has a shortcut and a menu path.
4. **State is visible.** Selected, hovered, focused, disabled, dragging and snapping each have a distinct look; focus rings are the accent and appear instantly.
5. **Never block the edit.** Heavy work (proxies, captions, export) shows progress in place and can be canceled; the UI stays at 60 fps.

## Adaptive layouts

| Class | Trigger | Layout |
|-------|---------|--------|
| Desktop | width ≥ 1100 px and a fine pointer | Tool rail and panel left, player centre, details right, timeline below ([Qt Shell](./qt-shell.md#window-layout)) |
| Compact desktop / tablet landscape | 800 to 1099 px | Details become a tab beside the media panel; player and timeline keep their heights |
| Phone portrait | width < 800 px | Player on top, timeline below, a bottom toolbar of the selected clip's tools; panels open as sheets (CapCut's own mobile pattern) |

The switch is on window width and input type, never OS. Track height, row height and font size step up in the touch classes (tokens in DESIGN.md).

## Typography

UI face **Instrument Sans** (Regular, Medium, SemiBold, Bold); timecode and numeric fields **JetBrains Mono** (Regular, Medium, Bold) with tabular figures, so a running timecode does not jitter. Both are OFL 1.1. The TTF files are in `crates/app/assets/fonts/` byte for byte from upstream with the licence texts beside them and a `PROVENANCE` file (source URL, commit or tag, SHA-256 of every file); `crates/app/scripts/vendor_assets.py` re-creates them. They are compiled into the binary as Qt resources and registered through `FontLoader` in `Theme.qml`, so no system font is needed; the self-test asserts both families load. The video text engine uses its own font set ([Media Engine](./media-engine.md#text)); the UI faces are not offered as video fonts unless added to that set on purpose. The licence texts still need adding to `THIRD_PARTY` at release packaging.

## Icons

**214 Lucide icons** (ISC, plus MIT for the Feather-derived ones; Lucide 1.82.0, commit `9cb3934c3628dfe3fbb34bc4c12209b2cee3a49f`) are vendored unchanged in `crates/app/assets/icons/` with `LICENSE` and a `PROVENANCE` file (URL, tag, commit, SHA-256 per file). `scripts/vendor_assets.py` copies exactly the names listed in `scripts/icons.txt`. They are embedded as data URIs in `IconData.qml` (generated from the vendored files) and drawn by one `Icon` component that tints them from theme tokens; `Icons.qml` is the registry. The self-test asserts every name a component references resolves, and that a tinted URI differs from the untinted one. Icon-only buttons have a tooltip (desktop) and an accessible name. Unicode punctuation in text is fine; Unicode symbols as icons are not. A new icon comes from the same set (add it to `icons.txt`, run the script); another set needs a decision-log entry.

## Motion

120 to 200 ms ease-out for panels and sheets; clip drag, trim and scrub have **no** easing (the thing under the pointer must follow the pointer exactly). Snapping draws a 1 px accent guide instantly. Under the OS reduced-motion preference all non-essential animation is off `[INFERENCE: Qt exposes the preference through the styling/accessibility hints on recent versions; verify per platform]`.

## Accessibility

- Text contrast at least 4.5:1 (computed; table in [DESIGN.md](../../DESIGN.md#tokens)); UI boundary contrast at least 3:1 for interactive controls; borders are decorative.
- `Accessible.name` and role on every control and panel; the timeline exposes tracks and clips to screen readers as a list with start and duration.
- Full keyboard operation on desktop: Space play, arrows step frames, `Ctrl/Cmd+B` split (CapCut's own shortcut, *read*), I/O or `[`/`]` trim to playhead, and a shortcut sheet; user-remappable.
- Scale: text follows the OS text-size setting up to 200% on phones; layouts do not clip.
- Color is never the only cue: clip type is also shown by icon and label, errors by icon and text.
- IME and right-to-left text in text fields and in video text (Phase 7 pass).

## Component inventory (planned)

All components are in `crates/app/qml/` (one file each, header comment documents properties, signals, keys). Every one is covered by the scripted self-test (instantiated, driven with synthesized mouse, touch and keyboard where it takes input, asserted by value) and shown in the gallery (`reframe-app --gallery`, every component in every state and layout class). Status **Built** means implemented and passing the self-test; **Slot** means the shell provides the place and the feature wave supplies the content.

| Area | Components | Status |
|------|-----------|--------|
| Foundation | `Theme` (every token, breakpoints, per-class sizes, reduced motion), `LayoutClass`, `Format` (timecode, hex, WCAG contrast), `Txt`, `Icon`/`Icons`/`IconData`, `FocusRing`, `Interactive` (hover, pressed, focus, disabled, selected, dragging; click, tap, Space, Enter), `PointerPad` | Built |
| Buttons and toggles | `Btn` (primary, default, ghost, destructive), `IconBtn`, `Toggle`, `Check` (with mixed state), `RadioGroup`, `Segmented`, `Chip`, `Badge` | Built |
| Inputs | `Field`, `NumberField` (drag-scrub, type, step), `ParamSlider` (value field, reset, keyframe slot), `Dropdown`, `ColorSwatch`, `ColorPicker` (HSV plane, hue, alpha, hex, swatches), `KeyframeDiamond`, `CurveEditor` (bezier and speed curves with draggable handles), `ColorWheel`, `CurvesPanel` | Built |
| Navigation and structure | `TabStrip`, `Tabs`, `ToolRail` (vertical, horizontal, collapsed), `Panel`, `Section`, `SplitPane` (remembered sizes in `LayoutStore`, keyboard resize), `ScrollArea` with `ThemedScrollBar`, `EmptyState`, `SlotHost` | Built |
| Overlays | `PopupMenu`, `ContextMenu`, `Dropdown` menu, `Tip` (tooltip), `Modal` (dialog), `BottomSheet`, `Toast`/`ToastHost`, `ShortcutSheet`, `ShortcutHint` | Built |
| Progress | `Progress` and `ProgressRing`, determinate and indeterminate, with cancel | Built |
| Media | `MediaCell` (thumbnail, kind, duration, loading, missing), `WaveformView`, `Timecode`, `Scrubber`, `PlayerFrame` (frame, safe areas, transport) | Built |
| Timeline | `TimelineView` (tracks, `ClipItem`, `Ruler`, `Playhead`, `SnapGuide`, `MarkerFlag`, `TrackHeader`, marquee, move, trim, split, zoom, scroll, snapping, culling) | Built |
| Player overlays | `TransformOverlay` (move, scale, rotate, crop), `MaskOverlay` (rect, circle, linear, mirror, heart, star; feather, roundness), `OverlayHandle`, `GeometryMath` | Built |
| Forms | `ExportForm` (resolution, frame rate, codec, container, bitrate, audio), `ModelRow` (model manager) | Built, wired to nothing until the engine lands |
| Shell | `EditorShell` (top bar, tool rail, media/details/player/timeline arrangements for the three classes, shortcut sheet, global keys), `main.qml`, `ComponentGallery` | Built; media, tool and details panels are **Slots** the feature waves fill |

## Layout classes (measured by the self-test)

| Class | Trigger in code | Track | Header | Notes |
|-------|-----------------|-------|--------|-------|
| Desktop | width >= 1100 and not touch-primary | 44 px | 176 px | tool rail and media panel left, details right, timeline below |
| Tablet | 800 to 1099, not touch-primary | 44 px | 176 px | details become a tab beside media; timeline below the player |
| Phone | width < 800 or touch-primary | 56 px | 48 px | player on top, timeline below, bottom toolbar; panels are bottom sheets; zoom buttons hidden (pinch) |

The self-test resizes one live shell through 960, 420, 1280, 799, 800 and 1100 px and asserts the class, that the timeline and player stay inside the window, and that selection and tracks survive every change.

## Accessibility results

Asserted in the self-test, per layout class: every focusable control has an `Accessible.name`; every enabled control in the touch class is at least 44 px in both dimensions (token `hitMinTouch`; controls are 48 px by default); Tab traversal reaches every control; focus is shown only for keyboard focus; popups and dialogs name their role; Esc closes popups; the timeline exposes tracks and clips; token contrast is computed from `Theme` and compared with DESIGN.md (body text, muted text, accent on ground, text on accent, danger, every clip colour). Reduced motion sets every duration to 0 from one token. Not covered by an automated test: screen-reader speech output on each OS and right-to-left layout; both stay in the Phase 7 pass.

## Measured timeline performance

Offscreen software renderer on an Apple M-series laptop, debug build (the CI-relevant worst case): building a `TimelineView` with **500 clips** on 6 tracks takes about 35 ms with only the clips near the viewport instantiated (66 of 500, one lane-width either side); one scroll step including a rendered frame costs 10 ms; one zoom step 55 ms. The test budget is 4 s for the build and asserts that fewer than 150 clip items exist.

## Testing

Visual output is not test evidence ([AGENTS.md](../../AGENTS.md#testing)). `cargo test -p reframe-app` runs, offscreen (`QT_QPA_PLATFORM=offscreen`, software renderer, no display, no network):

1. `--selftest`: the editor window loads and quits; any QML warning or error fails it.
2. `--selftest-ui` (`qml/UiSelfTest.qml` and the `Test*.qml` groups): the scripted session, 549 assertions at the last run, 0 failures. Foundation (formats, timeline maths, tokens, contrast, fonts, icons), every component, the timeline (exact emitted tick values for moves, trims, splits, marquee, snapping, zoom, keys, touch), the shell in all three layout classes, and the gallery loading. The process prints one `UITEST` line per failure and exits non-zero on any failure or any Qt warning.
3. A grep test that no QML file except `Theme.qml` (and the self-test fixtures) contains a hex colour.

Input is synthesized with Qt Test's helpers (`QTest::mouse*`, `QTest::QTouchEventSequence`) from `cpp/ui_driver.cpp`, so handlers see real press positions, button state and timestamps. **Licence check:** Qt Test is `LicenseRef-Qt-Commercial OR LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only` (SPDX header of `qtestmouse.h`, Qt 6.12); it is linked dynamically under the LGPL-3.0 option, the same terms as the other Qt modules, so nothing GPL-only is shipped. The driver is the only code that uses it.
