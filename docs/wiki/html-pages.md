# HTML Pages

> **Status: in progress.** The check is implemented (crate `reframe-html`). The clip ([#357](https://github.com/skepjandi/reframe/issues/357)) and the drawing ([#358](https://github.com/skepjandi/reframe/issues/358)) follow. Why Blitz draws them, and what it cannot do: [HTML Trial](./html-trial.md).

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

A custom property may use one other. With two, a few lines could grow to any length. The limits are chosen by thinking, not measured: that comes with the drawing.

## Not allowed because it is not drawn right yet

`filter: drop-shadow()`, `backdrop-filter`, `<caption>` and CSS counters. Four of the 20 pages of the trial use one of them; the other 16 pass.

## The length

The end of the last animation: delay and duration times rounds. An endless one counts one round. Times may use `calc()` and custom properties that are numbers; the largest value of each counts. When a length cannot be told, the page is refused.

`@media (prefers-reduced-motion)` is allowed because 11 of the 20 pages of the trial have it.

## Tests

`crates/html/tests/check.rs`: tables of pages that run, load, never finish or are read differently by a browser, each refused with a reason; the pages of the trial; and random pieces in any order. The nightly run tries 50 times as many.
