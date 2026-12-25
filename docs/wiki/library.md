# Library

> **Status: Implemented.** `crates/session/src/stock.rs` (what there is), `crates/session/src/shelf.rs` (what the editor does with it), `crates/audio/src/library.rs` (the sounds), `LibraryPanel.qml`. **Nobody has listened to the sounds or compared them with others yet**; the steps are on [#119](https://github.com/skepjandi/reframe/issues/119).

What a video commonly needs, on the device and without a download: one panel with a search, kinds, favourites and folders of the user.

| Kind | How many | What it is | Rights |
|---|---|---|---|
| Icons | 2,105 | Lucide, each a path of a graphic, so colour, width and animation work as in every graphic | ISC, some MIT. `crates/session/assets/icons` |
| Shapes | 12 | Paths of a graphic | Made here |
| Backgrounds | 11 | A graphic of at most 6 nodes with animations that repeat, at the end of the main track | Made here |
| Sound effects | 43 | Made on the device from a recipe | Made here |
| Music loops | 12 | The same; four bars that repeat without a seam, until the end of the video | Made here |
| Stickers | 6 | Pictures of `assets/packs` | Made here |
| Your folders | up to 2,000 files | Sounds, pictures and videos in at most 8 folders, 3 levels deep, links not followed. A file is copied into the project when it is used | The user's |

**Size.** The icons add 0.5 MB, 0.15 MB compressed. The sounds add nothing: a recipe is a few numbers, and the file is written to the system's temporary folder when a sound is heard or used first. Before, nine files took 1.8 MB. Whatever is added later has to keep the library below 2 MB, because phones download it too.

**Loudness.** Every effect is as loud as the others at its loudest moment (-18 LUFS, momentary), every loop as a whole (-18 LUFS, integrated), and none goes above -1 dBTP. A click that would have to go above that is quieter.

**One step.** What is added, its file included, is one undo step. *Suggest sounds* puts effects 14 dB quieter on transitions, on cuts after at least two seconds, and on entrances, at least 0.4 seconds apart and on tracks of their own; one undo takes all of them away.

## Whose work a file is

*Source and licence* in the menu of a file keeps title, author, licence and source with it (`Asset::credit`, operation `set_credit`). Nobody checks what is written there.

- `reframe_core::credit::used` lists the files that the video uses, through compound clips and graphics, without tracks that are neither seen nor heard. Fonts are not in the list, and icons are part of the graphic and no file.
- `terms` reads the usual names of licences: `NC` is not for commercial use, `ND` allows no changes, `BY` wants the author named. The export warns about the first two.
- *Write a file with the credits beside it* writes `<name>-credits.txt` when the export is done.

## Not there

- Searching websites for sounds and pictures. Each would be a network destination of its own.
- The agent cannot add from the library yet.
