# Design System

> **Status: Direction set; skeleton implemented.** The tokens and direction are locked in [`DESIGN.md`](../../DESIGN.md) at the repository root (the file design-guidance skills look for first) and coded in `crates/app/qml/Theme.qml`. Components beyond `Panel` and the window frame are not built. The direction was chosen provisionally, by an AI assistant, from the `frontend-design` skill's seven dimensions on 2026-11-28 **without a user interview**, because the request was to set the project up first; **the first UI phase runs the `frontend-design` checkpoint with the owner and may change it**, and changes go to `DESIGN.md` first.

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

UI face **Instrument Sans**; timecode and numeric fields **JetBrains Mono** with tabular figures, so a running timecode does not jitter. Both are OFL; neither is bundled yet. Bundling needs: font files under `crates/app/assets/fonts/` with their licenses, registration through `QFontDatabase` at start, and the licence text added to `THIRD_PARTY`. The video text engine uses its own font set ([Media Engine](./media-engine.md#text)); the UI faces are not offered as video fonts unless added to that set on purpose.

## Icons

Lucide (ISC) SVGs, vendored unchanged with the licence, drawn through one `Icon` component that tints them from theme tokens (the pattern from the sibling project: `qml/icons/*.svg` listed by `build.rs`, no extra Qt module). A new icon comes from the same set; another set needs a decision-log entry. Icon-only buttons have a tooltip (desktop) and an accessible name. Unicode punctuation in text is fine; Unicode symbols as icons are not. Not vendored yet.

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

Window frame, panel, tab strip, tool rail, media grid and list, player with transport, timeline (ruler, track header, clip, waveform, thumbnails, playhead, snap guide, marker, selection box), details sections (collapsible), slider with numeric field, keyframe diamond, curve editor (speed, color), color wheel, text style editor, mask handles over the player, bottom sheet, toast, dialog, export panel, model manager. Each is built when its feature lands and recorded here.

## Testing

Visual output is not test evidence ([AGENTS.md](../../AGENTS.md#testing)). The offscreen self-test loads the window and fails on any QML warning; contrast is computed from tokens; layout classes are tested by driving window width in the scripted session once panels exist.
