# Reframe Design

The locked visual system for the app. `crates/app/qml/Theme.qml` is the code form of the tokens below; change this file first, then the theme. Rationale, adaptive layouts, accessibility and the component inventory are in [docs/wiki/design-system.md](docs/wiki/design-system.md). Skills that inject design guidance (`frontend-design`, `hallmark`) must treat this file as the primary style source.

## Direction

| Dimension | Decision |
|-----------|----------|
| Tone | An instrument, not a toy: precise, quiet, fast. Dense where the work is (timeline, details), calm everywhere else. Nothing decorative that is not also information |
| Color | Dark graphite ground, one signal-lime accent, track colors that carry meaning. No purple-to-blue gradients, no generic SaaS blue |
| Typography | UI: **Instrument Sans** (OFL). Timecodes, durations and numeric fields: **JetBrains Mono** (OFL) with tabular figures. Not yet bundled; the theme falls back to the system face until it is |
| Motion | Short and purposeful: 120 to 200 ms ease-out for panels and sheets, none while scrubbing or dragging, every animation off under the OS reduced-motion setting |
| Spatial | 8 px grid, 8 px gaps, 8 px panel radius, 1 px borders. Panels are rounded surfaces on the ground, not a gridded wall |
| Backgrounds | Flat layered graphite. No gradients, no texture. The player stage is pure black so footage is judged against black |
| Differentiation | **The timeline is the hero.** Clips are colored by what they are, the playhead is the only red-orange on screen, the ruler is frame-accurate with tabular numerals, snapping draws a thin accent line. The accent appears only on the primary action, selection and snap guides |

## Tokens

| Token | Value | Use |
|-------|-------|-----|
| `ground` | `#0f1012` | Window background |
| `panel` | `#16171a` | Panels |
| `raised` | `#1d1e22` | Menus, sheets, hovered rows |
| `field` | `#121316` | Inputs, empty track lanes |
| `border` | `#2a2b30` | 1 px separators (decorative; never the only cue) |
| `text` | `#ecebe7` | Primary text |
| `muted` | `#8a8a90` | Secondary text, labels |
| `accent` | `#c8f046` | Primary action, selection, snap guides, focus ring |
| `textOnAccent` | `#10120a` | Text on the accent |
| `playhead` | `#ff5d4a` | Playhead and nothing else |
| `danger` / `success` | `#ff6b6b` / `#7ed39a` | Errors / confirmations |
| `clipVideo` | `#3a4766` | Video and image clips |
| `clipOverlay` | `#5b3f66` | Overlay, text and sticker clips |
| `clipAudio` | `#2c5a52` | Audio clips |

Contrast, computed from the hex values (WCAG relative luminance), not judged by eye: `text` on `panel` 15.0:1, `muted` on `panel` 5.2:1 and on `raised` 4.9:1, `accent` on `ground` 14.5:1, `textOnAccent` on `accent` 14.4:1, `playhead` on `field` 6.1:1, `text` on the three clip colors 6.5 to 7.7:1. Every text pair is at least 4.5:1.

Scale: `radius` 8, `radiusSmall` 5, `pad` 12, `gap` 8, `row` 32, `trackHeight` 44 (phone: 56, for touch), font 13 px (phone 15), small 11 px.

## Brand

The mark is three clips on a timeline cut by a playhead: the editor's own surface, drawn as one shape. Clips are `text`, the playhead is `accent`; it is the one place the accent is used as identity rather than as an action (the timeline's own playhead stays `playhead`). Made here, with provenance in `crates/app/assets/brand/README.md`.

| Version | Use |
|---------|-----|
| Full colour (`reframe-mark.svg`) | Dark grounds: `ground`, `panel`, `field`, the player stage |
| Small-size cut (`reframe-mark-small.svg`) | 32 px and below: clips and playhead are heavier. The in-app `BrandMark` switches at 32 px |
| Favicon cut (`reframe-favicon.svg`) | 16, 32, 48 and 64 px: drawn on a 16 px grid so no edge is blurred |
| One colour black (`#0f1012`) | Light grounds and the lime ground. Lime on white is 1.3:1, so the full-colour mark is never put on a light ground |
| One colour white | Photos and dark grounds that carry no accent |

- **Wordmark:** `reframe`, lowercase, Instrument Sans SemiBold, as live text; the mark sits to its left, its three rows spanning roughly the wordmark's ascender-to-baseline height. Lockups: horizontal (default), stacked (mark above, centred), symbol only (app icon, favicon, small spaces).
- **Clear space:** a quarter of the mark's height on every side. **Minimum size:** 16 px (favicon cut), 24 px for the in-app mark, 8 mm in print.
- **App icon:** the small-size cut at 69% of the width on a `ground` square, full bleed with no alpha (iOS applies its own corner mask). Android uses the same mark as an adaptive icon over a `ground` background, inside the 66 dp safe zone.
- **Misuse:** no recolouring of the playhead, no second accent, no gradient, glow or shadow, no rotation, no outline, no stretching, no placing the full-colour mark on a light or lime ground.

Contrast, computed like the tokens above: mark clips on `ground` 15.96:1, playhead on `ground` 14.51:1, black version on lime 14.51:1.

## Never

- Inter, Roboto, Arial or system-ui as a chosen face; Space Grotesk, Geist, Satoshi.
- Emoji or Unicode symbols as icons. Icons are vendored Lucide SVGs.
- A second accent color, an accent gradient, or accent used as decoration (the brand mark is the one identity use of the accent).
- Anything that looks tappable and is not.
- Motion that runs when reduced motion is on, or that delays an edit's feedback.
- CapCut's, TikTok's or ByteDance's names, logos, icons, effects, fonts or sound assets.
