# reframe Design

The locked visual system for the app. `crates/app/qml/Theme.qml` is the code form of the tokens below; change this file first, then the theme. Rationale, adaptive layouts, accessibility and the component inventory are in [docs/wiki/design-system.md](docs/wiki/design-system.md). Skills that inject design guidance (`frontend-design`, `hallmark`) must treat this file as the primary style source.

## Direction

| Dimension | Decision |
|-----------|----------|
| Tone | An instrument, not a toy: precise, quiet, fast. Dense where the work is (timeline, details), calm everywhere else. Nothing decorative that is not also information |
| Color | Dark graphite ground, one signal-lime accent, track colors that carry meaning. No purple-to-blue gradients, no generic SaaS blue |
| Typography | UI: **Instrument Sans** (OFL). Timecodes, durations and numeric fields: **JetBrains Mono** (OFL) with tabular figures |
| Motion | Short and purposeful: 120 to 200 ms ease-out for panels and sheets, none while scrubbing or dragging, every animation off under the OS reduced-motion setting |
| Spatial | 8 px grid. Panels are rounded surfaces on the ground, not a gridded wall; elevation is colour steps plus 1 px borders, never shadows |
| Backgrounds | Flat layered graphite. No gradients, no texture, no drop shadows (a modal scrim is allowed — it is interaction, not decoration). The player stage is pure black so footage is judged against black |
| Differentiation | **The timeline is the hero.** Clips are colored by what they are, the playhead is the only red-orange on screen, the ruler is frame-accurate with tabular numerals, snapping draws a thin accent line. The accent appears only on the primary action, selection and snap guides |

## Tokens

| Token | Value | Use |
|-------|-------|-----|
| `ground` | `#0f1012` | Window background |
| `panel` | `#16171a` | Panels, the timeline body |
| `raised` | `#1d1e22` | Cards and rows on a panel (model rows, empty-state discs) |
| `overlay` | `#232428` | Floating surfaces: menus, sheets, dialogs, tooltips, toasts |
| `field` | `#121316` | Inset surfaces: inputs, scrub tracks, empty track lanes |
| `border` | `#2a2b30` | 1 px decorative separators |
| `outline` | `#6a6b72` | Control boundary, ≥ 3:1 on panel and field |
| `text` | `#ecebe7` | Primary text |
| `muted` | `#8a8a90` | Secondary text, labels |
| `accent` | `#c8f046` | Primary action, selection, snap guides, focus ring |
| `textOnAccent` | `#10120a` | Text on the accent |
| `playhead` | `#ff5d4a` | Playhead and nothing else |
| `danger` | `#ff6b6b` | Errors |
| `success` | `#7ed39a` | Confirmations |
| `clipVideo` | `#3a4766` | Video and image clips |
| `clipOverlay` | `#5b3f66` | Overlay, text and sticker clips |
| `clipAudio` | `#2c5a52` | Audio clips |

State layers are alpha over the surface they sit on, never new hues: hover `rgba(255,255,255,0.07)`, pressed `rgba(255,255,255,0.13)`; on an accent surface hover `rgba(0,0,0,0.08)`, pressed `rgba(0,0,0,0.18)`. A modal scrim is `rgba(0,0,0,0.6)`.

### Contrast (WCAG 2.1, computed from the hex values above)

Text pairs (minimum 4.5:1) and boundary pairs (minimum 3:1). The numbers are exact; `crates/app/tests/selftest.rs` recomputes them from `Theme.qml` against this table, so the docs and the code cannot drift.

| Foreground | Background | Ratio |
|-----------|------------|-------|
| `text` | `panel` | 15.03 |
| `text` | `ground` | 15.96 |
| `text` | `raised` | 13.96 |
| `text` | `overlay` | 13.00 |
| `text` | `field` | 15.57 |
| `text` | `clipVideo` | 7.74 |
| `text` | `clipOverlay` | 7.50 |
| `text` | `clipAudio` | 6.54 |
| `muted` | `panel` | 5.22 |
| `muted` | `raised` | 4.85 |
| `muted` | `overlay` | 4.52 |
| `muted` | `field` | 5.41 |
| `accent` | `ground` | 14.51 |
| `accent` | `panel` | 13.66 |
| `accent` | `overlay` | 11.82 |
| `accent` | `field` | 14.16 |
| `playhead` | `field` | 6.12 |
| `playhead` | `panel` | 5.90 |
| `danger` | `panel` | 6.46 |
| `success` | `panel` | 9.96 |
| `outline` | `panel` | 3.38 |
| `outline` | `field` | 3.50 |

### Scales

| Scale | Values | Rule |
|-------|--------|------|
| Elevation | `ground` → `panel` → `raised` → `overlay` | One step per context change (window, panel content, card on panel, floating over everything). Floating surfaces also get a 1 px `border` and, when modal, the scrim. Never two steps at once; never a shadow |
| Control height | 28 / 32 / 40 / 44 px, rows 56, toolbar 64, title bar 48 | 32 is the desktop control (`row`), 44 the phone control height and the touch floor the self-test asserts; 28 for compact in-row controls (chips, color swatches, track switches) on desktop; 40 for the one prominent control on a surface. Every control is ≥ 44 px in the touch classes. `rowTall` (56) is the phone list row, action-sheet row and toolbar cell; `toolbarHeight` (64) is the phone's bottom toolbar; `titleBarHeight` (48) is the top bar, and a window button is 46 px wide and as high as the bar |
| Radius | 16 / 8 / 5 / pill | 16 for phone sheets, the docked panel and cards; 8 for desktop panels, menus and dialogs; 5 for controls, clips and thumbnails; pill (`height / 2`) for chips, badges, switches, round buttons and scrub tracks. No other radii |
| Icon size | 16 / 20 / 24 px | 16 inline in dense rows, 20 the desktop default, 24 on touch and in empty states |
| Type | display 20 / title 15 / body 13 (phone 15) / label 11 / timecode mono 12 (phone 14) | Instrument Sans; display and title SemiBold, label Medium, body Regular. Every duration, timecode and numeric field is JetBrains Mono with tabular figures. One `display` per surface at most |
| Spacing | 4 / 8 / 12 / 16 / 24 / 32 | 8 px grid; 4 only for tight icon-to-label gaps |

### States

| State | Look |
|-------|------|
| Hover | state layer over the surface (white 7%; black 8% on accent) |
| Pressed | stronger layer (white 13%; black 18% on accent); no motion |
| Focus | 2 px accent ring drawn outside the control, keyboard focus only, instantly |
| Selected | the filled tile: `accent` at 16% alpha under an accent foreground (icon and label). One indicator for every tab, rail, chip and toggle; a segmented control instead uses a solid accent fill with `textOnAccent` |
| Disabled | the accent is removed, the surface stays neutral, everything dims to 40%. A disabled primary is a neutral raised button with muted text — never dim lime |
| Dragging / scrubbing | the thing under the pointer follows the pointer exactly: no easing, no animation |

## Components

One family, everywhere.

- **Buttons.** `primary` (accent fill, `textOnAccent`; one per surface at most), `secondary` (raised fill, 1 px `outline`, the default), `ghost` (no fill), `destructive` (raised fill, danger border and text), and the icon button (transparent, state layers only). Every button carries the states above and an accessible name; icon-only buttons also carry a tooltip.
- **Top bar.** Brand mark and wordmark, the project name as an editable affordance, the one primary Export action at the right, and every secondary project action in an overflow menu. No bare icon rows. On a phone: back to the projects, the name over the canvas summary, the overflow and Export, with the status-bar safe area above.
- **Window frame.** On macOS, Windows and Linux the top bar is the title bar: no system title bar above it, `ground` to the edge, dragged and double-clicked like one. macOS keeps its own three buttons, centred in the bar at the left. On Windows and Linux ours are at the right, flush with the corner: 16 px icons in `text`, `muted` while another window is active, a square state layer, and `danger` under a `textOnAccent` cross for close. They stay above dialogs and their scrim. Linux adds a 1 px `border` around the window. A window as narrow as a phone has the bar as an empty strip above the phone's own.
- **Player stage.** Pure black, aspect-fit. The canvas background behind the fitted clip is a solid colour, a blurred copy of the main clip (radius slider 0–100 px, default 20 px — `defaultCanvasBlurRadius`) or an image. With no media it is an intentional empty state: icon, one-line prompt and an `Import media` button wired to the import action, the primary one on a phone (on larger screens the Media panel has it). With media but nothing on the timeline the button is `Add to timeline`. A click on the picture selects the topmost clip there, a double click opens a graphic, a text or a sticker; while it plays a click pauses. The buttons to play stand in the middle and never move with the selection. Handles stay inside of the stage, the black around the picture included.
- **Transport.** One cohesive cluster: mono timecode (current large, total muted), frame-step buttons either side of the play button — the prominent control on the row.
- **Timeline.** The hero. Track headers on one rhythm: kind icon, name, then lock / mute-or-hide / solo (one switch on phone). Clips: 5 px radius, type color, title row, thumbnails or waveform where the data exists, accent selection outline, trim handles that read as handles (rounded grips, wider on touch). Ruler with tabular mono numerals. The playhead is the only red-orange. An empty timeline shows a dashed drop outline and `Drag media here`, never a bare lane.
- **Tool rail.** Desktop and tablet group related tools, with tabs inside the panel: Media, Audio, Text, Graphics, Effects, Colour, Captions, Canvas and brand, and Smart tools. Chat stays in the top bar; Adjust stays in Details on desktop. On phone the same groups open a panel under the timeline. When a clip is selected, a horizontally scrolling toolbar leads with Back, Split, Delete and Duplicate, then the clip tools; a half-visible trailing cell shows it continues. Selected cells use the filled tile.
- **Scroll bars.** Not there until they are of use: a 4 px `outline` pill fades in at the edge while the pointer is over the surface or it scrolls, and fades out after. Under the pointer it is 6 px and `muted`, dragged it is `text`; never the accent. It has a 12 px lane of its own beside the content, which is the right padding of the panel and not added to it (on a phone it floats over the content) and no track, arrows or background.
- **Phone panels.** A tool's panel is docked under the timeline, never a modal sheet over it, so the player and the clip stay visible; a title row ends in a confirm button. Pickers are grids of tiles, numbers are full-width sliders with the value beside the label, switches are whole-row controls, and a list entry is a 56 px row with an icon tile.
- **Option tiles.** A tile shows its choice: the sticker, the shape of a mask or canvas, a text style's name written in it, or the selected clip with the filter, look, effect, transition or animation on it. Something that moves does so under the pointer, on touch once it is picked, and never with reduced motion. An icon stands in until the picture is there.
- **Sheets and menus.** On a phone menus are action sheets, dialogs dock to the bottom edge with equal-width buttons, and Export is a bottom sheet (grab handle, title, close button, safe area below). On desktop menus, dialogs and tooltips float on `overlay`. One border rule, one scrim.
- **Start page.** The phone opens on the project list: the brand, one primary New project action, recent projects as cards. Nothing asks for an account. New project is one dialog on every device: video, photo or design, video chosen already, so that Enter makes one. The field for the agent is there only when an agent can answer.
- **Canvas.** An open picture is a canvas on the black of the stage: `CanvasBar` with undo, zoom and *Timeline* stands where a video has its transport, `PictureStrip` above it. Rulers are 20 px of `panel` with numbers at 9 px mono, at least 64 px apart; guides are 1 px of accent (`guideLine`), the grid 1 px of `gridLine`, which shows on light and dark. Handles, lines and catching distances are measured on the screen, not in the picture. An agent's change is outlined in `text`, never in accent, which means selected.
- **Points of a path.** The line is 1 px of accent at every zoom; points are 8 px (12 px on touch), squares for corners and circles for smooth ones, `text` with an accent rim, and accent when chosen. Handles are accent circles on 1 px lines. What a finger can take hold of is 44 px across, however small it looks.
- **Inspector.** Sections with one header style; each row is a muted label left, value right, numbers in the mono face.
- **Empty states.** Icon on a raised disc, one title, one hint, at most one action. Every empty surface has one; nothing is a dead rectangle.
- **Scopes.** Waveform, vectorscope or histogram on the black of the player stage, above the colour tools. Levels are 1 px `outline` lines with their value in the mono face: percent, or nits in an HDR project. The channels add up to white; no other colour is used.
- **Working in a graphic.** Opened by a double click, the picture belongs to the graphic: a tap selects one of its parts. The selection is a 1 px `accent` box with the handles of the clip box, a round one above it to turn, and, when asked for, a small round one for the point it turns about. Several selected things have a box each and one around all. Guides are 1 px `text` lines, there only while something catches. Handles meet the touch size. The tools and the layers are the *Draw* panel; what is done to a selection is also in its menu (right click, or press and hold), which is an action sheet on a phone. The pen is for tablet and desktop.
- **Motion bars.** While a graphic is open, its animations are bars above the timeline, one row each, over the length of the clip: `raised` with an `outline`, the filled tile when the thing it moves is selected. Dragging moves a bar, its ends change its length.
- **Trying a setting.** What changes the look of the whole project (HDR) is shown in the player first. A card on `raised` with a 1 px `outline` says what changes, with *keep as it was* and one `primary`.

### Chat

The video is judged, not the log: the chat is quieter than the player next to it.

- **Workspaces.** *Chat* and *Edit* are two layouts of the same open project, chosen with one segmented control in the top bar (an icon button on a phone). Player, timeline, playhead and selection are the same objects in both.
- **Messages.** What the user wrote is a `raised` block at the right, at most 85% wide, radius 8. What the agent writes is plain text on the panel, with no bubble, avatar or name.
- **Step row.** One line for one thing the agent did: a 16 px state icon, the step in words, a chevron. It opens to the arguments and the result in the mono face on `field`, and the pictures the agent looked at. A running step has a dot, a finished one a check in `muted`, a failed one an icon in `danger`. No spinner and no shimmer.
- **Plan.** A list of steps in the same rhythm, on `raised`; it stays where it began and is updated there.
- **Card.** Something that waits for the user: `raised`, 1 px `outline`, a title, what it is about, and the answers as buttons. Approving is the one `primary`. Once answered it becomes one muted line.
- **End of a turn.** Ghost buttons: undo, compare, show changes. While comparing, the button is the filled tile and the timeline says that it shows an earlier version.
- **Composer.** A `field` that grows from one line to six, the round send button (`arrow-up`, accent) at its right; while the agent works there is a stop button (`square`) next to it and a message waits instead. Under it: mode, model and what the conversation used, in label size.
- **States.** No provider, no key, offline, bad key, no credit and a reached limit each have one sentence that says what to do and at most one button. None of them appears in *Edit*.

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

Contrast, computed like the token table above: mark clips on `ground` 15.96:1, playhead on `ground` 14.51:1, black version on lime 14.51:1.

## Never

- Inter, Roboto, Arial or system-ui as a chosen face; Space Grotesk, Geist, Satoshi.
- Emoji or Unicode symbols as icons. Icons are vendored Lucide SVGs.
- A second accent color, an accent gradient, or accent used as decoration (the brand mark is the one identity use of the accent).
- A second button style, radius or control size not in the scales above; a disabled control that keeps its accent.
- Anything that looks like a button and is not; an empty surface with no empty state.
- Motion that runs when reduced motion is on, or that delays an edit's feedback.
- Names, logos, icons, effects, fonts or sound assets taken from other products.
