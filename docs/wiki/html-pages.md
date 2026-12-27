# HTML Pages

> **Status: done.** The check (`reframe-html`), the clip ([Project Format](./project-format.md#pages)), the drawing (`reframe-page`), changing by hand (`PagePanel.qml`, `reframe_session::page`) and by the agent (`edit_page`), looking it over, and turning one into layers. Why Blitz draws them, and what it cannot do: [HTML Trial](./html-trial.md).

A scene can be a page of HTML and CSS. It is data: no script runs, nothing is loaded from the network, and only the pictures of the project can be used.

## One way in

`reframe_html::check(html) -> Result<Page, Vec<Problem>>` is used by the operation, by loading a project, by import and by the agent. `Problem` has a line and words for whoever wrote the page. `Page` says how large the page is, how long its animations take, and where in the text the words, values, pictures and named elements stand, in bytes.

The crate draws nothing and knows neither the engine nor the project.

## Rules

- **An allow list.** `crates/html/src/lists.rs` names every element, attribute, property, function, unit and pseudo-class that is allowed. Everything else is refused, with a reason for what people write often (`REASONS`).
- **Nothing is repaired.** Browsers close, move and guess. A page where that would happen is refused: elements that are not closed or stand in the wrong place, `<div>` in `<p>`, attributes without quotation marks, unknown `&…;`, odd comments. So every reader sees the same page, and the check cannot be fooled by reading it differently from the engine.
- **The size** is `<meta name="size" content="1920x1080">`, 16 to 4096 on each side.
- **Addresses** are `media:<number>`, or `url(#id)` inside of the same `<svg>`. Nothing else, not even `data:`.
- **Pictures drawn in the page:** a part of SVG, without `use`, `image`, `style`, `filter` and text.

## What can be changed by hand

- `data-control="Headline"` on an element with words only makes the words changeable. New words go through `escaped`.
- Custom properties of `:root` are values: a colour, a length, a number or a text.

## Pages from elsewhere

`reframe_html::clean` makes a page that somebody else wrote into one that is allowed, and says what was left out. It is no second way in: what it makes goes through `check` like every page.

1. `html5ever` reads the file as a browser would, with all repairs. It is written anew with allowed elements: `<a>` and unknown ones become `<span>`, `<form>` a `<div>`, a `<caption>` a line above its table. Scripts, players and fields go, with a note.
2. `check` reads the result. What it refuses is taken out, as little as possible (a line, a rule, an attribute), until it refuses nothing. So what is allowed stands in one place only. `@layer` and `@supports` are opened, because browsers of today would read what is in them.

`EditorState::import_page` opens an `.html` file, a folder with one, or a ZIP file. Pictures (PNG, JPEG, WebP) and styles beside the page come along, but nothing from outside of its folder and nothing from the internet; `data:` pictures in the page do too. Page and pictures are one undo step. `save_page` writes one `.html` file with the pictures in it, which opens in a browser and comes in again as it was.

## Looked over

The [check of an edit](./edit-checks.md) treats a page like a graphic: for the check alone it becomes one (`page::layers::as_graphics`, see below), and the same rules look for texts that are cut off, too small, too short, hard to see or on top of each other. "At rest" is the longest time in which no keyframe moves a text; one that never stands still, as in a news ticker, is left out. Two things are only told about pages: words that the box around them cuts off (`overflow: hidden`), and more than five things that begin to move at once. Findings name the clip and quote the words.

## Turned into layers

`EditorState::page_to_layers` (*Turn into layers*, `reframe page layers`, `to_graphic` of `edit_page`) puts a graphic in the place of the page, as one undo step. The clip keeps its place, length, effects and links.

1. `crates/page/src/parts.rs` reads the page as the engine laid it out, in the order in which it is painted: boxes with fills, lines, corners and shadows, words with their looks and lines, pictures, drawings. Looks come as text (`getComputedStyle`), so no type of the engine leaves the crate.
2. `crates/session/src/page/layers.rs` makes nodes of them. A box that only holds others is no layer. Names come from `data-control`, `id`, `aria-label` or `alt`, else from the words.
3. Movement is read by looking at the page 120 times a second, and at every moment at which an animation begins, ends or has a step. `motion.rs` finds as few keyframes as possible, with the curves that the page uses.

**Our letters are not as wide as the engine's** (it uses the optical sizes of a font), so letters are spaced to give lines of the same width, and lines break where they broke.

**What a graphic cannot have** (patterns, shadows inside a box, dashed lines on one side; filters and `clip-path` on an empty box) is drawn: the styles of the box make a page of their own, whose picture joins the project. This needs a project with a folder. **Told as lost:** filters and `clip-path` around other things, outlines, slanted boxes, a second shadow of a text, and gradients, shadows and corners that change. A test turns all pages of the trial and the ready ones into layers and compares the pictures: at most 2 % of the pixels may look different.

**The price:** nothing makes room for longer words any more. The panel says so before.

## Limits

| | At most |
|---|---:|
| The text | 256 KB |
| Elements; in a page that moves | 2,000; 500 |
| Elements inside of each other | 32 |
| Rules; lines of styles | 1,000; 8,000 |
| Brackets inside of each other | 12 |
| Pictures | 50 |
| Rows, columns, `repeat()` | 200 |
| Numbers and pixels | 20,000 |
| `blur()` | 200 px |
| Length of the animations | 600 s |

A custom property may use one other. With two, a few lines could grow to any length. 

### While it is drawn

The check cannot know how many elements a rule hits. So `reframe-page` counts while it draws, and stops with an error that says what there is too much of. Player and export then say the same.

| In one frame | At most |
|---|---:|
| Elements with `filter`, and text shadows; inside of each other | 20; 2 |
| Shadows of boxes | 200 |
| See-through or mixed layers | 300 |
| Dashes in lines | 50,000 |
| Time for one frame | 20 s |

Measured with 17 pages that pass the check and cost as much as possible, at 1080p on one of GitHub's Linux computers: the slowest takes 5.7 s for a frame and the largest 640 MB. Without these limits some took over 20 s and about 4 GB. Layout is cheap in all of them, under 1 s.

A mistake inside of the engine ends its thread and becomes an error. **Not covered:** when the engine needs more stack or memory than there is, the app ends. No page did that within the limits.

## Not allowed because it is not drawn right yet

`filter: drop-shadow()`, `backdrop-filter`, `<caption>` and CSS counters. Four of the 20 pages of the trial use one of them; the other 16 pass.

## The length

The end of the last animation: delay and duration times rounds. An endless one counts one round. When a rule gives only a part of this, as `li:nth-child(4) { animation-delay: 1.5s }` does, the longest of the page stands in for the rest: a little too long is better than too short. Times may use `calc()` and custom properties that are numbers; the largest value of each counts. When a length cannot be told, the page is refused.

`@media (prefers-reduced-motion)` is allowed because 11 of the 20 pages of the trial have it.

## How it is drawn

`crates/page` (`reframe-page`) is the only crate that knows Blitz. `Stage::new(html, layout, scale, props)` lays a page out, `Stage::frame(seconds)` gives the picture with a see-through background. It checks the page again, so nothing else can be drawn.

- **The same time gives the same picture,** whatever was drawn before. The engine cannot go back in time, so an earlier time starts with a fresh document. The renderer keeps the last 12 stages.
- **The same bytes on every computer.** The renderer places letters differently on Apple's systems. It does not do that for turned letters, so every page is turned by a millionth of a millionth. No copy of the engine is needed.
- **The time is that of the clip:** trim, speed, reverse and freeze work as with a video. After the last animation the page stands still. A scene that a person adds shows for 3 seconds longer than it moves, at least 5, so that it can be read.
- **`canvas`** lays the page out again for the shape of the project, the shorter sides matching. **`own`** keeps the shape of the page.
- **Sharp when enlarged:** drawn at the size it is shown at, in steps, as graphics are.
- **Lines of tables** need `border-spacing: 0`. With `border-collapse: collapse` only the upper line of the first cell counts, so `clean` rewrites it.
- **Where things are:** `Stage::boxes(seconds)` gives each element with an `id`, a `data-control` or words of its own: its place with all CSS transforms, what `overflow` leaves of it, and size, colour and opacity of the words, in the order in which they are drawn. `Renderer::page_boxes` does the same for a clip at a time of the timeline.
- **Only given pictures and fonts.** Neither a script engine nor a network crate is in the tree; a test reads `Cargo.lock`. Of a video or an animated picture the first frame is shown.

## Fonts and signs

A page uses the bundled fonts and those imported into the project, **never the installed ones**: it would look different on another device. A family that is missing, and a sign that no font has, are named when the project is opened (`unavailable`, `font` and `sign`), and boxes are drawn for such signs. The bundled fonts have no emoji. A font with colour emoji is 25 MB, which is too much for every download, so whoever wants them imports one.

## Tests

`crates/html/tests/clean.rs`: whatever random pieces come in, what comes out is allowed. `crates/session/tests/page.rs`: in from a folder, a ZIP file and the clipboard, out and in again.

`crates/html/tests/check.rs`: tables of pages that run, load, never finish or are read differently by a browser, each refused with a reason; the pages of the trial; and random pieces in any order. The nightly run tries 50 times as many.

`crates/page/tests/draw.rs`: the 20 pages of the trial at three moments against `golden.txt` (equal in every byte on all platforms), any order, see-through parts, given pictures only, and pages that ask for too much. After a wanted change: `REFRAME_UPDATE=1 cargo test --release -p reframe-page`. `the_slowest_pages` measures the limits (`--ignored`, `REFRAME_PAGE=<number>` for one).

`crates/render/tests/page.rs`: the clip over a picture, with trim and speed, in any order and on several threads, small previews, thumbnails, and exports with soft edges.
