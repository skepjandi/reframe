# Transparency and Image Sequences

> **Status: Implemented.** `crates/media/src/{encode,edges,sequence,webp}.rs`, `crates/render/src/export.rs`, `ExportForm.qml`. The files are read back in CI by our own reader. **Nobody has opened them in another program yet**; the steps are on [#122](https://github.com/skepjandi/reframe/issues/122).

*No background* in the export leaves out the canvas background and keeps what is transparent transparent. *Part*, *Selected clip, on its own* exports one clip where it lies on the canvas. On the command line: `--transparent`, `--clip`.

| Format | Preset | Transparency | For |
|---|---|---|---|
| WebM, VP9 | `webm-vp9` | 8 bits, compressed like the picture | Websites, OBS |
| MOV, ProRes 4444 | `mov-prores4444` | 16 bits, not compressed with losses | Other editors. Large files, with PCM sound |
| PNG pictures | `png-sequence` | 8 bits, exact | Everything else. A folder with one file for every frame, no sound |
| Animated WebP | `webp` | 8 bits, exact | Graphics on websites and in chats. Lossless, so it is large for filmed video |
| GIF | `gif` | On or off | Where nothing else works |
| MKV, FFV1 | `mkv-ffv1` | 8 bits, exact | Archives |

H.264, HEVC and AV1 files as we write them have none, and the export refuses *No background* for them.

**No fringes.** What is invisible still has a colour, and in a drawn picture it is black. WebM and ProRes store colours with losses, and other programs scale pictures, so that black would run into soft edges. Before writing, invisible pixels take the colour of what is visible near them (`fill_hidden`). A test exports a soft disc and lays it over its own colour again.

**Pictures that stand still** are written once in GIF and WebP and stay longer.

**Import.** WebM keeps its transparency beside the pictures, and FFmpeg's own VP8 and VP9 decoders leave it out. Such files are read with libvpx, in software (`Input::alpha_beside`). Transparent videos get no proxy, because a proxy has none.

**ProRes** is a codec of Apple. The encoder is FFmpeg's own (`prores_ks`, LGPL, written without Apple's code), not a certified one, and it names the vendor `apl0`, because some programs open nothing else. Whether a licence is needed to ship it belongs in the review of [#149](https://github.com/skepjandi/reframe/issues/149), like the other codecs in [Media](./media-crate.md).

**HEVC with transparency** was looked at and left out: only Apple's encoder writes it, FFmpeg does not let us say whether colours are premultiplied, and only Safari and Apple's programs show it.
