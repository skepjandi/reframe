# Benchmarks

**Status: Implemented** (harness and cases). The [baseline](#baseline) is from one laptop; no phone has been measured. Budgets in the [Roadmap](./roadmap.md#phase-0-spikes-and-the-feature-audit) are targets; this page says which of them a case measures.

The harness runs the benchmark examples in release mode and prints one Markdown report. It lives in two places:

- `crates/render/examples/bench/main.rs` (25 cases): frame decode, seek, layers, graphics, preview, export, open.
- `crates/session/examples/bench/main.rs` (9 cases): playback start, edit latency, timeline JSON, apply, import, memory.
- `crates/xtask/src/bench.rs`: runs both, parses their JSON, compares budgets, prints the report.

Each case generates its own H.264 media on every run, so no footage is committed, and runs in its own process, so no case starts with another's memory.

## How to run

```bash
export CARGO_BUILD_JOBS=3
cargo xtask bench                    # every case, full scale (slow)
cargo xtask bench --quick            # every case, scaled down; for checking that they run
cargo xtask bench --case export-4k60 # one case, by its name in the report's Case column
cargo xtask bench --json out.json    # also write the raw samples and environment as JSON
```

- `--case` takes a name from either suite. An unknown name fails the run.
- Progress from cargo goes to stderr; the report goes to stdout.
- To run one example directly: `cargo run --release -p reframe-render --example bench -- [--quick] [--case NAME]` (or `-p reframe-session`).

`--quick` shrinks media lengths and sample counts (for example 2 s of media instead of 10 s, 10 seeks instead of 60). Quick numbers check that a case runs. They are not a baseline.

## Reading the report

The report starts with the hardware, the commit, whether the working tree has uncommitted changes, the 1-minute load average and the core count. If the load is above 10% of the cores it prints a warning that the numbers are noisy.

Each case row has:

| Column | Meaning |
|--------|---------|
| Median, Min, Max | Over the case's samples, in the case's unit (`ms`, `s`, or `MiB`). |
| Runs | Number of samples. |
| Budget | The roadmap budget this case measures, or `-` when none matches. |
| Status | `met (value)`, `missed (value)`, `no budget`, or not measured. |
| Details | Counters and side figures for that case (for example `decoders_opened`, `seeks`, `json_bytes`, `realtime_factor`). |

A budget is compared only where a case measures the same quantity. See the decision-log row "A budget is matched only where a case measures the same quantity" in the [Roadmap](./roadmap.md#decision-log).

## Cases

### Render (`reframe-render`)

| Case | Measures |
|------|----------|
| `seek-random-1080p` | Median wall time of random frame requests on a 1080p H.264 file, read from the source file (no proxy). Matches the scrub budget. |
| `seek-random-4k` | The same at 4K. No budget. |
| `frame-next-1080p` | Time to render the next frame in playback order, 1080p. Counts decoder opens and seeks. |
| `frame-next-4k` | The same at 4K. |
| `frame-next-4k-hdr` | The same in an HDR project. |
| `layers-1` | Frames with one full-screen 1080p video layer. |
| `layers-2` | Two layers, each from its own file. Shows the cost of a second decoder. |
| `layers-3` | Three layers, each from its own file. |
| `layers-2-same-file` | Two layers that show one file, 4 seconds apart: two cuts of one recording. |
| `layers-3-text` | Three video layers plus one title layer. The title is not decoded: its decoder and frame counts match `layers-3`. This case times render calls only; it does not measure dropped frames or playback rate. |
| `layers-3-text-high`, `-light`, `-hdr` | The same with high precision, with blending by light, and in an HDR project. |
| `graphic-title` | A graphic at 1080p: a bar with a shadow and two lines of text that move together. |
| `graphic-chart-500` | A graphic at 1080p: 480 bars and 19 labels that stand still, and one line that moves. |
| `graphic-blurred-background` | A graphic at 1080p: four soft shapes across the whole frame, one of them moving. |
| `graphic-device` | A graphic at 1080p: a turned phone as high as the frame, with text on its screen, moving. |
| `page-title` | An HTML page at 1080p: a card with a shadow and three lines of text that come in one after the other. |
| `preview-100`, `preview-50`, `preview-25` | Playback-order frames at preview scale 100%, 50% and 25%. |
| `preview-50-4k` | The same at 50% with a 4K file: 27 ms, against 73 ms at full size. |
| `export-1080p30` | Wall time of a whole export of a 1080p30 project through the app's export path, preset `Mp4H264` with the default hardware policy. The sample is `realtime_factor` (media seconds / wall seconds). Matches the export 1080p30 budget. |
| `export-4k30` | The same at 4K, 30 fps. No budget. |
| `export-4k60` | The same at 4K, 60 fps. Matches the export 4K60 budget. |
| `export-1080p30-layers-3`, `-6`, `export-4k30-layers-3`, `-6` | The same with three and six layers. Every layer above the first is slightly transparent, else it would hide the ones below and they would not be drawn. |
| `open-20-files` | Resident memory in MiB after opening 20 one-second 1080p files and rendering the first frame. |

### Session (`reframe-session`)

| Case | Measures |
|------|----------|
| `play-first-sound-1min`, `play-first-sound-10min`, `play-first-sound-60min` | Milliseconds from `play()` to the first audio callback, on timelines of 1, 10 and 60 minutes. Uses the real output device when it opens. This is not "cold start to interactive", which no case measures. |
| `edit-during-playback` | Milliseconds per `apply` while a 10-minute timeline plays. |
| `timeline-json-50`, `timeline-json-500` | Milliseconds per `timeline_json()` call on 50 and 500 clips, with the JSON size. This measures publishing, not timeline scroll or frame rate. |
| `apply-2000-clips` | Median milliseconds per `apply(AddClip)` over the last 100 insertions into 2,000 clips. Matches the apply budget. |
| `import-4k-file` | Milliseconds per import of one 4K, 4-second file into a saved project (clone or copy, probe and index). Poster and waveform jobs run in the background and are not included. |
| `memory-20-files` | Resident memory in MiB after importing 20 one-second 1080p files and placing each on the main track. Layers are not stacked, so this measures the project index, not decoding. |

## Budgets

These are the roadmap budgets the harness compares (`BUDGETS` in `crates/xtask/src/bench.rs`):

| Roadmap budget | Case | Compared as | Status |
|----------------|------|-------------|--------|
| Scrub latency to first correct frame, at most 100 ms (the roadmap's target assumes a proxy; this measures the source file) | `seek-random-1080p` | median ms, at most 100 | Compared |
| Operation apply plus history entry at 2,000 clips, at most 5 ms | `apply-2000-clips` | median ms, at most 5 | Compared |
| Export 1080p30, hardware encode, at least 2x real time | `export-1080p30` | `realtime_factor`, at least 2.0 | Compared |
| Export 4K60, hardware encode, at least 1x real time | `export-4k60` | `realtime_factor`, at least 1.0 | Compared |
| Playback of 1080p30 with three video layers and one text layer, no dropped frames | `layers-3-text` | not the same quantity | Not measured |
| Cold start to interactive, at most 1.5 s desktop / 2.5 s phone | none | | Not measured |
| Timeline with 500 clips, 60 fps desktop / 30 fps phone | none (`timeline-json-500` measures publishing only) | | Not measured |
| Memory while editing a 4K timeline, below the OS kill threshold | none (`memory-20-files` is a 1080p index, one sample) | | Not measured |

"Not measured" means no case exists for the budget. It is not met and not missed.

Results are from the machine that ran them. The roadmap's reference devices (the laptop and phone named in Phase 0) are not yet part of the harness, so a verdict here is a verdict for this machine only.

## Baseline

Measured on 2026-12-24, before any of the speed work (#134 to #139): a MacBook Pro with an M2 Pro (10 cores, 16 GB), macOS, two full runs one after the other. The machine was **not idle**: other programs kept the load at 5 to 7. Even so, 23 of 25 medians repeat within 10%; the other two are marked. Compare a change against numbers taken the same way on the same machine, before and after.

| Case | Unit | Run 1 | Run 2 | Note |
|---|---|---:|---:|---|
| `frame-next-1080p` | ms | 20.6 | 20.6 |  |
| `frame-next-4k` | ms | 71.3 | 71.0 |  |
| `seek-random-1080p` | ms | 57.4 | 57.8 | budget 100 ms: met |
| `seek-random-4k` | ms | 176 | 176 |  |
| `layers-1` | ms | 19.8 | 20.0 |  |
| `layers-2` | ms | 38.6 | 38.4 |  |
| `layers-3` | ms | 58.7 | 57.8 |  |
| `layers-2-same-file` | ms | 191 | 202 | 122 seeks in 61 frames; about 25 ms since #134 |
| `layers-3-text` | ms | 59.9 | 60.2 |  |
| `graphic-title` | ms | 17.0 | - | added with #108, one run at a load of 7 |
| `graphic-chart-500` | ms | 14.1 | - | the same |
| `graphic-blurred-background` | ms | 34.7 | - | the same |
| `graphic-device` | ms | 68.0 | - | added with #118, 2026-12-25, one run at a load of 19 |
| `page-title` | ms | 7.0 | - | added with #358, a quick run on one of GitHub's Linux computers, where `graphic-title` takes 16.2 |
| `preview-100` | ms | 20.8 | 20.7 |  |
| `preview-50` | ms | 19.9 | 19.8 | 7.6 ms since #135 |
| `preview-25` | ms | 17.9 | 17.3 | a quarter of the size, nearly the same time; 5.1 ms since #135 |
| `export-1080p30` | s | 6.9 | 6.9 | 1.46x real time; 2.1 s and 4.7x since #139: budget 2x met |
| `export-4k30` | s | 25.1 | 25.0 | 0.40x real time; 7.6 s and 1.3x since #139 |
| `export-4k60` | s | 50.1 | 49.8 | 0.20x real time; 14.5 s and 0.69x since #139: budget 1x still **missed** (#145) |
| `open-20-files` | MiB | 591 | 591 | 20 decoders stay open; at most 8 since #134 |
| `play-first-sound-1min` | ms | 29.5 | 22.1 | differs by more than 10% |
| `play-first-sound-10min` | ms | 60.2 | 59.5 |  |
| `play-first-sound-60min` | ms | 268 | 396 | differs by more than 10%; 8 ms since #136, 88 ms the first time, when the device opens |

The colour settings of [#143](https://github.com/skepjandi/reframe/issues/143) were measured on the same machine while it was **much busier** (load 14 to 33), so compare these only with each other. Medians of two runs; the normal cases of three:

| Project | `layers-3-text` | `frame-next-4k` |
|---|---:|---:|
| Normal | 65 to 78 ms | 71 to 88 ms |
| High precision | 82 and 88 ms | |
| Blending by light | 98 and 128 ms | |
| HDR | 113 and 118 ms | 237 and 220 ms |

Normal projects did not become slower: the same cases before and after take the same number of instructions within 0.1% (187 G and 163 G), and eight runs each in balanced order gave 52 and 55 ms with single runs between 39 and 73.
| `edit-during-playback` | ms | 71.8 | 72.1 | 3 ms since #136 |
| `timeline-json-50` | ms | 0.03 | 0.04 |  |
| `timeline-json-500` | ms | 0.35 | 0.35 |  |
| `apply-2000-clips` | ms | 3.4 | 3.4 | budget 5 ms: met |
| `import-4k-file` | ms | 40.2 | 40.2 |  |
| `memory-20-files` | MiB | 111 | 114 |  |

## Recording a baseline

1. Close other heavy applications. Check the load: the report warns above 10% of the cores (1.0 on 10 cores).
2. Use a clean worktree at a known commit. The report records the commit and whether it has uncommitted changes; a baseline should show "no uncommitted changes".
3. Run the full scale, not `--quick`: `cargo xtask bench --json <path>`. Keep the JSON out of the repository unless the change owner names a path.
4. Run it a second time on the same commit and machine. If medians differ by more than 10%, the machine was not idle; rerun before recording.
5. Record the table, the commit, the machine line and the load in the PR or in the decision log. Do not record a number that was produced with `--quick`.

To compare two runs, read the `cases` array of each JSON file (each entry has `name`, `unit`, `median`, `min`, `max`, `samples`, `extra`, `budget` and `status`) and compare `median` by name. The harness does not diff runs itself.

## Counting tests

Timing is noisy; counts are not. Two test files pin counts that the benchmarks report, so a regression in decoder use or JSON size fails `cargo test` without timing anything:

- `crates/render/tests/counting.rs`: seeks, decoder opens, decoder pool size and preview pixels.
- `crates/session/tests/counting.rs`: bytes of the timeline JSON on 50 and 500 clips, and the inspector JSON with nothing selected.

Each assertion is an upper bound with a comment naming the issue that will lower it when fixed. Lowering a bound is part of that fix; raising one needs a reason in the PR.

## Limits

- Benchmarks are not run in CI. `ci.yml` has no benchmark job, and the pre-commit hook does not run them.
- One sample per run for some cases (for example export and memory). Their Min and Max equal the Median.
- Media is generated, so picture content is simple. Decode cost on real footage will differ.
- No case covers the phone. The phone budgets need a device and are not measured here.
