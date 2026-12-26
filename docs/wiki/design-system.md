# Design System

> **Status: Implemented (UI kit), partially wired (editor).** The tokenized component library is in `crates/app/qml/`; `main.qml` connects the basic editor workflow to session snapshots and actions. `--selftest-ui` exercises fixture-based components, while the separate `--selftest-e2e` drives a basic live editing and export session; neither implies every advanced tool panel is wired. See [App Session](./app-session.md#current-qml-wiring) for current coverage and gaps.

## How the design skills are used

| Skill | Use here |
|-------|----------|
| `frontend-design` | Before each UI phase and each new surface: scan `DESIGN.md`, interview only unsettled dimensions, inject the anti-slop list. It is web-oriented; its aesthetic dimensions apply to QML as written |
| `hallmark` | The marketing website and release pages only (HTML/CSS). Not the Qt app; its floor is CSS-specific |
| `opendesigner` | Store screenshots and feature graphics for Google Play and the App Store, once there is something to show. The logo and app icon are done (see [Brand](#brand)) |

## Principles

1. **Familiar structure, original surface.** The panel arrangement (tool rail and media, player, details, timeline) is how video editors work; our colors, type, shapes and assets are our own ([Feature Checklist](./feature-checklist.md#what-the-checklist-covers)).
2. **The timeline is the hero** ([DESIGN.md](../../DESIGN.md#direction)).
3. **Every control reachable by touch, keyboard and pointer.** Every control is 44 dp or larger on phones; every desktop action has a shortcut and a menu path.
4. **State is visible.** Selected (the filled tile), hovered (state layer), focused (accent ring), disabled (no accent, dimmed), dragging and snapping each have a distinct look; a disabled primary reads as a neutral button, never dim lime.
5. **Never block the edit.** Heavy work (proxies, captions, export) shows progress in place and can be canceled; the UI stays at 60 fps.

## Adaptive layouts

| Class | Trigger | Layout |
|-------|---------|--------|
| Desktop | width ≥ 1100 px and a fine pointer | Tool rail and panel left, player centre, details right, timeline below ([Qt Shell](./qt-shell.md#window-layout)) |
| Compact desktop / tablet landscape | 800 to 1099 px | Details become a tab beside the media panel; player and timeline keep their heights |
| Phone portrait | width < 800 px, or touch-primary below 1100 px | The phone's own chrome: top bar, edge-to-edge player with a transport row, flat timeline, and a bottom toolbar that follows the selection (tools, or the selected clip's actions and tools). A tool opens its panel docked under the timeline; menus are action sheets, dialogs and pickers are bottom sheets. A project list is the start page. Wider than tall it becomes two columns |

The switch is on window width and input type, never OS. Track height, row height and font size step up in the touch classes (tokens in DESIGN.md). Elevation is colour steps — `ground`, `panel`, `raised`, `overlay` — with 1 px borders and a modal scrim; there are no drop shadows.

## Typography

UI face **Instrument Sans** (Regular, Medium, SemiBold, Bold); timecode and numeric fields **JetBrains Mono** (Regular, Medium, Bold) with tabular figures, so a running timecode does not jitter. Both are OFL 1.1. The TTF files are in `crates/app/assets/fonts/` byte for byte from upstream with the licence texts beside them and a `PROVENANCE` file (source URL, commit or tag, SHA-256 of every file); `crates/app/scripts/vendor_assets.py` re-creates them. They are compiled into the binary as Qt resources and registered through `FontLoader` in `Theme.qml`, so no system font is needed; the self-test asserts both families load. The video text engine uses its own font set ([Media Engine](./media-engine.md#text)); the UI faces are not offered as video fonts unless added to that set on purpose. The licence texts still need adding to `THIRD_PARTY` at release packaging.

## Icons

**214 Lucide icons** (ISC, plus MIT for the Feather-derived ones; Lucide 1.82.0, commit `9cb3934c3628dfe3fbb34bc4c12209b2cee3a49f`) are vendored unchanged in `crates/app/assets/icons/` with `LICENSE` and a `PROVENANCE` file (URL, tag, commit, SHA-256 per file). `scripts/vendor_assets.py` copies exactly the names listed in `scripts/icons.txt`. They are embedded as data URIs in `IconData.qml` (generated from the vendored files) and drawn by one `Icon` component that tints them from theme tokens; `Icons.qml` is the registry. The self-test asserts every name a component references resolves, and that a tinted URI differs from the untinted one. Icon-only buttons have a tooltip (desktop) and an accessible name. Unicode punctuation in text is fine; Unicode symbols as icons are not. A new icon comes from the same set (add it to `icons.txt`, run the script); another set needs a decision-log entry.

## Brand

The logo is three timeline clips cut by a lime playhead ([DESIGN.md](../../DESIGN.md#brand) has the rules). The SVG masters, the generated PNG icon and favicon sizes and `Reframe.icns` are in `crates/app/assets/brand/`; `scripts/brand-assets.sh` regenerates every raster file, the Android launcher resources (`android/package/res`) and the iOS icon (`ios/Assets.xcassets`) from the SVGs. In the app, `BrandMark` draws the mark from theme tokens in the editor's top bar (so it follows the tokens and needs no image resource), and `icon-256.png` is compiled in as the window icon (`reframe_set_window_icon`). The macOS bundle gets `Reframe.icns` from `scripts/package-macos.sh`. The Windows executable's embedded icon and the Linux desktop entry are not done; the window icon covers the taskbar at run time. Verified: the editor window loads and the scripted UI session passes with the mark in place on macOS. Not verified: the Android launcher and iOS icon on a device or simulator, and a notarised macOS bundle.

## Motion

120 to 200 ms ease-out for panels and sheets; clip drag, trim and scrub have **no** easing (the thing under the pointer must follow the pointer exactly). Snapping draws a 1 px accent guide instantly. Under the OS reduced-motion preference all non-essential animation is off `[INFERENCE: Qt exposes the preference through the styling/accessibility hints on recent versions; verify per platform]`.

## Accessibility

- Text contrast at least 4.5:1 (computed; table in [DESIGN.md](../../DESIGN.md#tokens)); UI boundary contrast at least 3:1 for interactive controls; borders are decorative.
- `Accessible.name` and role on every control and panel; the timeline exposes tracks and clips to screen readers as a list with start and duration.
- Full keyboard operation on desktop: Space play, arrows step frames, `Ctrl/Cmd+B` split, I/O or `[`/`]` trim to playhead, and a shortcut sheet; user-remappable.
- Scale: text follows the OS text-size setting up to 200% on phones; layouts do not clip.
- Color is never the only cue: clip type is also shown by icon and label, errors by icon and text.
- IME and right-to-left text in text fields and in video text (Phase 7 pass).

## Component inventory

The reusable components below are implemented and exercised with fixture data by the scripted UI test. That coverage does not imply the live editor session is wired to every component or feature; wiring status is recorded separately.

| Area | Components | Status |
|------|-----------|--------|
| Foundation | `Theme` (every token, breakpoints, per-class sizes, reduced motion), `LayoutClass`, `Format` (timecode, hex, WCAG contrast), `Txt`, `Icon`/`Icons`/`IconData`, `BrandMark`, `FocusRing`, `Interactive` (hover, pressed, focus, disabled, selected, dragging; click, tap, Space, Enter), `PointerPad` | Built |
| Buttons and toggles | `Btn` (primary, default, ghost, destructive), `IconBtn`, `Toggle`, `Check` (with mixed state), `RadioGroup`, `Segmented`, `Chip`, `Badge` | Built |
| Inputs | `Field`, `NumberField` (drag-scrub, type, step), `ParamSlider` (value field, reset, keyframe slot; the track moves to its own line in a narrow panel), `Dropdown`, `ColorSwatch`, `ColorField` (swatch and picker), `ColorPicker` (HSV plane, hue, alpha, hex, swatches), `KeyframeDiamond`, `CurveEditor` (bezier and speed curves with draggable handles), `ColorWheel`, `CurvesPanel` | Built |
| Navigation and structure | `TabStrip`, `Tabs`, `ToolRail` (grouped desktop/tablet rail, matching phone groups, scrolling to the current group; tool tabs inside the panel), `Panel`, `Section`, `SplitPane` (remembered sizes in `LayoutStore`, keyboard resize), `ScrollArea` with `ThemedScrollBar` (a pill that fades in while the pointer is over the surface or it scrolls, 4 px, 6 px under the pointer; only past 2 px of real overflow; `gutter` is the lane fixed-height content leaves for it, `gridGutter` the one of a grid), `EmptyState`, `DashedOutline` (drop targets), `SlotHost` (insets panel content by `Theme.pad` left, right and bottom) | Built |
| Overlays | `PopupMenu` (an action sheet on a phone), `ContextMenu`, `Dropdown` menu, `Tip` (tooltip, made only while its control is pointed at), `Modal` (a bottom-docked dialog on a phone), `BottomSheet` (optionally fitted to its body and fixed footer, safe-area aware), `Toast`/`ToastHost`, `ShortcutSheet`, `ShortcutHint` | Built |
| Phone shell | `PhoneTopBar`, `PhoneTransport`, `DockedPanel`, `ProjectHome`, `NewProjectSheet`, `ExportSheet` (choose, running, finished and failed states) | Built |
| Touch patterns | `ActionRow`, `OptionGrid` (filters, effects, transitions, text styles), `StackedSlider`, `MediaCell` with `addable`; the panels `MediaPanel`, `InspectorPanel`, `LookPanel`, `TextPanel`, `AudioPanel`, `StickerPanel`, `CaptionPanel`, `ColorPanel` (looks, curves, colour ranges), `SmartPanel` | Built |
| Progress | `Progress` and `ProgressRing`, determinate and indeterminate, with cancel | Built |
| Media | `MediaCell` (thumbnail, kind, duration, loading, missing), `WaveformView`, `Timecode`, `Scrubber`, `PlayerFrame` (frame, safe areas, transport, empty stage with an import action) | Built |
| Timeline | `TimelineView` (tracks, `ClipItem`, `Ruler`, `Playhead`, `SnapGuide`, `MarkerFlag`, `TrackHeader`, marquee, move, trim, split, zoom, scroll, snapping, culling) | Built |
| Working in a graphic | `GraphicOverlay` (selection, handles, guides, drawing, pen, typing in place), `DrawPanel` (tools, arranging, layers), `MotionPanel` (presets shown on the player while pointed at, sliders, a curve), `MotionBars` (animations above the timeline) | Built |
| Player overlays | `TransformOverlay` (move, scale, rotate, crop), `MaskOverlay` (rect, circle, linear, mirror, heart, star; feather, roundness; the outline is the renderer's), `OverlayHandle` (a gesture belongs to one handle; handles keep their distance on a small box), `GeometryMath` | Built |
| Forms | `ExportForm` (format, size, frame rate, quality or bitrate, upscale, part, loudness, cover), shared by the desktop dialog and `ExportSheet`; `TemplateDialog` | Built, wired |
| Not wired | `ModelRow` (model manager) | Built UI component |
| Shell | `EditorShell` (desktop/tablet/phone arrangements, selection-aware phone toolbar, shortcut sheet), `main.qml` | Wired; see [App Session](./app-session.md#current-qml-wiring) |

## Layout classes (measured by the self-test)

| Class | Trigger in code | Track | Header | Notes |
|-------|-----------------|-------|--------|-------|
| Desktop | width >= 1100 and not touch-primary | 44 px | 176 px | tool rail and media panel left, details right, timeline below |
| Tablet | 800 to 1099, not touch-primary | 44 px | 176 px | details become a tab beside media; timeline below the player |
| Phone | width < 800 or touch-primary | 56 px | 48 px | top bar, player and transport, timeline, selection-aware toolbar or docked panel; zoom buttons and the timeline action row hidden (undo and redo are in the transport, split and delete in the toolbar, snapping and fit in the project sheet; pinch zooms) |

The scripted component test resizes the shell through 960, 420, 1280, 799, 800 and 1100 px using fixture data, and drives the phone shell by touch: the docked panel, the selection-aware toolbar, the Back key, action sheets, bottom-docked dialogs, the New project and Export sheets, the start page and the touch controls. The live `--selftest-e2e` additionally switches the real editor between phone and desktop with a selected clip, checks that selection survives, and scans every visible focusable phone control for an accessible name and 44 px minimum hit target.

## Accessibility coverage

The fixture self-test checks reusable components; the live editor end-to-end test scans focusable controls in the phone layout for accessible names and 44 px minimum dimensions. Screen-reader speech output on each OS and right-to-left layout remain manual/uncovered.
## Measured timeline performance

Offscreen software renderer on an Apple M-series laptop, debug build (the CI-relevant worst case): building a `TimelineView` with **500 clips** on 6 tracks takes about 35 ms with only the clips near the viewport instantiated (66 of 500, one lane-width either side); one scroll step including a rendered frame costs 10 ms; one zoom step 55 ms. The test budget is 4 s for the build and asserts that fewer than 150 clip items exist.

## Testing

Visual output is not test evidence ([AGENTS.md](../../AGENTS.md#testing)). `cargo test -p reframe-app` runs, offscreen (`QT_QPA_PLATFORM=offscreen`, software renderer, no display, no network):

1. `--selftest`: the editor window loads and quits; any QML warning or error fails it.
2. `--selftest-ui` (`qml/UiSelfTest.qml` and `Test*.qml`): fixture-driven component, timeline, and three-layout checks with synthesized mouse, touch, wheel and keyboard input; fails on any `UITEST FAIL` or Qt warning.
3. `--selftest-e2e` runs a generated-media editing/export session in the live window, with synthesized input, project JSON assertions and export decode checks.
4. A grep test that no QML file except `Theme.qml` (and the self-test fixtures) contains a hex colour, a literal radius, a literal font size, or a raw control size from the DESIGN.md scales (`BrandMark.qml` draws the brand master in 256-unit proportions and is exempt).
5. `design_doc_tokens_match_the_theme_and_pass_contrast`: parses `DESIGN.md` and `Theme.qml`, asserts every documented token hex equals the theme's and every documented contrast pair recomputes (WCAG 2.1) to the documented ratio — text pairs at least 4.5:1, boundary pairs 3:1 — so the docs and the code cannot drift.
6. `buttons_come_from_the_one_family`: the button family files exist, name themselves for accessibility and are built on `Interactive`/`FocusScope`; the composition files (`EditorShell.qml`, `main.qml`) never build an inline `Interactive` control. The scripted session additionally instantiates every family member in the phone class and asserts a name and a 44 px minimum hit area, and samples pixels to prove an enabled primary is the accent fill and a disabled primary is not.

Input is synthesized with Qt Test's helpers (`QTest::mouse*`, `QTest::QTouchEventSequence`) from `cpp/ui_driver.cpp`, so handlers see real press positions, button state and timestamps. **Licence check:** Qt Test is `LicenseRef-Qt-Commercial OR LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only` (SPDX header of `qtestmouse.h`, Qt 6.12); it is linked dynamically under the LGPL-3.0 option, the same terms as the other Qt modules, so nothing GPL-only is shipped. The driver is the only code that uses it.
