# Importing Graphics

> **Status: Implemented** ([#116](https://github.com/skepjandi/reframe/issues/116)). The readers are in `crates/vector`, the session's side in `crates/session/src/vector.rs`, the screen is `VectorDialog.qml`. Files of real design tools were tried on 2026-12-27, see [below](#files-of-real-programs).

An SVG or a Lottie file becomes a graphic clip at the playhead, as one undo step. Its nodes can be selected, recoloured, changed and animated like any others, and it is sharp at every size. The clip keeps the name of the file and what the user wrote about author and licence (`Graphic.source`). *Save as SVG* writes a graphic out again, as it is at rest.

## Safety

The files come from strangers. `reframe-vector` opens no other file and no connection.

- **SVG:** scripts, event attributes, document types with definitions and entities, embedded pages, and links that leave the file are refused. So are more than 20,000 elements, nesting of more than 64, and copies (`use`) that copy themselves or add up to more than 200,000.
- **Lottie:** expressions are programs and are never run; what they move stands still. An archive has at most 256 files, unpacks to at most 20 MB in all, and no path in it may lead out. Compositions inside of each other, layers, shapes and keyframes have limits.
- Files up to 20 MB. Tests change and cut valid files at random and expect an answer that the core accepts.

## SVG

`usvg` works out style sheets, units and references. Every shape then gets its place on the picture with all transforms worked into its points.

| In the file | Becomes |
|---|---|
| The size of the view box | The size of the graphic; coordinates stay what they are |
| Shapes, fills, strokes, dashes, linear and round gradients | Path nodes |
| Groups with a name, an opacity or a blend mode | Groups |
| Clips and masks | Mattes |
| Text | Text that can be edited, one node for each line that has a place of its own. Without the font another one is shown |
| Embedded PNG and JPEG | Media of the project |
| Filters and patterns | A picture in twice the size |

A line inside or outside of its edge is written with a clip or a mask, and a shape with several fills or lines as a group of shapes. A gradient around a point is written as one colour, and the dialog says so. On import, stretched lines keep one width, gradients do not repeat, and text on a path is left out; the dialog says so.

## Lottie

`.json` and `.lottie`, version 1.0 of the [specification](https://lottie.github.io/lottie-spec/1.0). `velato` was looked at and not used: it is an integration for `vello`, a renderer we do not have, and drops names and what it does not know without a word `[INFERENCE from its description; not tried]`.

A layer becomes a group as large as its composition; what it hangs on is around it. Positions, scales, turns, opacities, sizes, colours, line widths, dashes and trims keep their keyframes and eases. Where a node cannot say the same (a curved way, an ease for each axis, an anchor that moves), the value is set at every frame. Times are exact for 29.97 and the like.

Paths that change their form, gradients that move, effects, 3D, sound, repeated and merged shapes are named in the dialog, not shown.

## Tests

`cargo test -p reframe-vector`: 14 drawings are read and written and compared with `resvg`'s picture of the original; places of Lottie layers are followed through all groups and compared with numbers worked out by hand; tables of hostile files. `cargo test -p reframe-session --test vector` goes through the app's actions.

## Files of real programs

91 public files from GitHub and Wikimedia Commons, on 2026-12-27: 30 that name Illustrator (versions 15 to 26), 30 with the marks of Inkscape (0.48 to 1.4), and 31 with the marks that Figma's export leaves (`filter0_d`, `clip0_`). They are not in the repository.

- **89 were read.** Two were refused because they link to other files. Before, 10 of the Illustrator files were refused for their `<!DOCTYPE>` line.
- **Without filters** all but one look the same as in `resvg` within 1.2% of the pixels. The one has round gradients with their light beside the middle, which the notes say (1.6%).
- **With filters** (every Figma file with a shadow) the filtered parts become pictures, as the notes say. Five of them, out again as PNG and SVG, differ from `librsvg` by 0.1% to 2% (root mean square), at edges.
- Fonts that are not installed are named in the notes.

`REFRAME_SVG_FOLDER=… cargo test -p reframe-vector real_files -- --ignored --nocapture` does the first two for any folder. Not tried: files saved by us in these programs, and opening our exports in them.
