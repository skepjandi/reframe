# HTML Trial

> **Status: Trial.** Nothing of this is in the app. It answers [#354](https://github.com/skepjandi/reframe/issues/354): can Blitz draw scenes written in HTML and CSS inside reframe? Measured on 2026-12-27.

**Answer: go, with the renderer `vello_cpu` and under the conditions below.** Two limits are not clearly met: size, and speed of one page on Windows. No real phone was used.

The owner decided on 2026-12-27 to build it (#356 to #361) and to accept both.

The program, its 20 pages and all numbers are on the branch `spike/render-html`: [program](https://github.com/skepjandi/reframe/blob/da497248e434edecd9cb6bf7e18e0e146cb4f4f1/spikes/html), [pages beside Chrome](https://github.com/skepjandi/reframe/blob/da497248e434edecd9cb6bf7e18e0e146cb4f4f1/spikes/html/result/pages.jpg) (Chrome left, Blitz right), [first round](https://github.com/skepjandi/reframe/blob/da497248e434edecd9cb6bf7e18e0e146cb4f4f1/spikes/html/result/round1.md), [second round](https://github.com/skepjandi/reframe/blob/da497248e434edecd9cb6bf7e18e0e146cb4f4f1/spikes/html/result/round2.md).

## What was tried

- Blitz 0.3.0-beta.8 (`blitz-dom`, `blitz-html`, `blitz-paint`), `anyrender_vello_cpu` 0.20.0 and `anyrender_tiny_skia` 0.2.0. Without network, scripts and the fonts of the system.
- 20 pages for ordinary requests (titles, price table, charts, chat, code, Arabic greeting; 12 wide, 8 tall), written by a model that did not know what would draw them. They use little of the harder CSS: no 3D, masks or blend modes. **Pages with those will do worse.**
- Computers of GitHub: Linux and Windows (x86_64), macOS (Apple silicon), the iOS simulator and an Android emulator (x86_64). The packages for real phones were built, not run.
- Chrome drew the same five moments of each page for comparison.

## Against the limits of #354

| | Limit | Result | |
|---|---|---|---|
| Same picture in any order | Exactly | Frame 90 alone, after 0 to 89, and after jumps: equal in every byte, all pages, all platforms | Met |
| Between platforms | Tolerance of our golden images (2 of 255) | Linux, Windows, macOS and iOS equal in every byte. Android at most 1 apart. **Only after a change**, see *Letters* | Met with a change |
| Pages without a visible fault | 16 of 20 | 17, with fonts for emoji and signs. 13 with our bundled fonts alone | Met with fonts |
| 1080p frame while playing | 33 ms on the reference laptop | 4 to 7 ms for the middle page, 12 to 23 ms for the slowest, on GitHub's computers. The slowest took 41 ms on Windows. No reference laptop is named yet, so none was used | Nearly |
| Growth of a package | 15 MB | 16 to 20 MB on the disk, 7 to 8 MB packed | Depends, see *Size* |
| Android and iOS | Builds and draws the 20 pages | Yes, in simulator and emulator | Met there |

`cargo deny` passes with our rules. 78 names of crates would be new. A clean build takes 3 to 6 minutes more on GitHub's computers.

## What is wrong in the pages

| Page | Fault | Cause |
|---|---|---|
| 07 donut | The top of the ring is cut off | `filter: drop-shadow` with `vello_cpu`: the area of the filter begins too low. Right with `tiny_skia` |
| 11 comparison | The heading is missing | `<caption>` of a table is not drawn |
| 18 statistic | The number is missing | A CSS counter in `content` that an animated `@property` sets. Chrome shows 0 there, so the page is not right either |
| 08, 12, 16, 20 | Boxes in place of emoji and signs | Our bundled fonts have none. With Noto Color Emoji and Noto Sans Symbols 2 they are right |

Faults were counted by looking at the pictures; the differences in numbers are in the rounds linked above.

## Which renderer

| 1080p, middle of the 20 pages | `vello_cpu` | `tiny_skia` |
|---|---:|---:|
| Linux | 5.2 ms | 46.8 ms |
| Windows | 6.8 ms | 47.7 ms |
| macOS | 4.1 ms | 50.7 ms |
| Pages without a fault, with emoji fonts | 17 | 16 |

`tiny_skia` gives the same bytes everywhere without a change, but is too slow and leaves colour emoji out. A frame at 2160p takes 13 to 28 ms with `vello_cpu`. Layout and animation take less than a tenth of a millisecond; drawing is the cost.

`vello_cpu` needs its feature `filters`, or filters are left out without a word. They are also left out with the feature `multithreading`. `backdrop-filter` is ignored. The renderer has to be reset before each frame.

## Letters

`anyrender_vello_cpu` places letters like CoreGraphics on Apple's systems and like Skia elsewhere, on purpose (`scene.rs`, one `cfg!`). In the first round that moved edges of letters by a part of a pixel: up to 243 of 255 apart, in 0.7 % of a frame. With that one line changed all frames were equal. It cannot be switched, so the app needs a switch upstream or a copy of that crate.

## Going back in time

Blitz does not allow it. Debug builds stop, and release builds drew 4 of 20 pages wrong. A new document has to be made for each jump back. That takes 7 to 13 ms with its first frame, so scrubbing is possible.

## Size

| Added by Blitz and both renderers | On the disk | Packed (gzip) |
|---|---:|---:|
| Android, arm64 | 16.8 MB | 7.0 MB |
| iOS | 16.2 MB | 6.8 MB |
| macOS | 16.5 MB | 7.0 MB |
| Windows | 20.2 MB | 7.7 MB |
| Linux | 18.8 MB | 7.7 MB |

Measured against the same program without them. The app shares some of these crates and would leave out `tiny_skia`, so it should grow by less `[INFERENCE]`. With link-time optimisation, one code unit and `panic = "abort"` it is 10 to 14 MB on the disk. `panic = "abort"` would take away the way to survive a panic inside of Blitz.

## Conditions

1. An exact version, behind one crate of ours.
2. The same letters on every platform (switch upstream, or a copy of one small crate).
3. A new document for each jump back.
4. A rule for emoji and signs: a bundled font (25 MB for colour), or those of the device, which look different everywhere.
5. Filters are drawn right or refused: #356 leaves `drop-shadow`, `backdrop-filter`, `<caption>` and counters off the allow list until they are.
6. Before #358 ships: a real iPhone and a real Android phone, the reference laptop, and the growth of the real packages.

**Not tried:** hostile and endless pages (#356), pages with many pictures, and pages with harder CSS.

## How well Blitz is looked after

4,725 stars, released on 2026-12-17, last commit days before the trial, by the company behind Dioxus. **One person wrote 2,205 commits; the next one 62.** Beta, and it needs Rust 1.96 (the workspace says 1.90, CI uses 1.100.1).

**Way out:** pages are plain HTML in the project and open in any browser. Without Blitz, layout with Taffy into our own graphics (#361) could draw the simple ones.
