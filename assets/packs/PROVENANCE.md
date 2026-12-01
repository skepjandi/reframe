# Starter-asset provenance

Everything in this folder is generated in-repo by `cargo xtask starter-assets` — original geometry, formulas and synthesis, no third-party or copied content, no network and no clock. The generator is deterministic: regenerating writes byte-identical files, and a test pins that (`crates/xtask/tests/starter_assets.rs`).

| Pack | Kind | Files | Source | Version | Date | Licence |
|------|------|-------|--------|---------|------|----------|
| Colour looks | lut | 8 | crates/xtask/src/starter (`cargo xtask starter-assets`) | 1 | 2026-11-30 | Made here by the Reframe contributors; all rights reserved (see LICENSE); no third-party content |
| Sound effects | audio | 6 | crates/xtask/src/starter (`cargo xtask starter-assets`) | 1 | 2026-11-30 | Made here by the Reframe contributors; all rights reserved (see LICENSE); no third-party content |
| Music beds | audio | 3 | crates/xtask/src/starter (`cargo xtask starter-assets`) | 1 | 2026-11-30 | Made here by the Reframe contributors; all rights reserved (see LICENSE); no third-party content |
| Stickers | image | 6 | crates/xtask/src/starter (`cargo xtask starter-assets`) | 1 | 2026-11-30 | Made here by the Reframe contributors; all rights reserved (see LICENSE); no third-party content |
| Templates | template | 3 | crates/xtask/src/starter (`cargo xtask starter-assets`) | 1 | 2026-11-30 | Made here by the Reframe contributors; all rights reserved (see LICENSE); no third-party content |

Regenerate with `cargo xtask starter-assets` (it writes this folder). Sizes are budgeted: the audio pack stays under 2 MB, all packs together under 4 MB, checked by the same test. The SVG files under `stickers/svg/` are the vector masters of the shipped PNGs; the image path loads the PNG today.
