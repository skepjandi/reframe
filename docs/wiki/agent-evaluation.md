# Agent Evaluation

> **Status: Implemented** in `crates/cli/src/eval/`, with 20 tasks for cutting in `evals/basic/` and 20 for titles and moving graphics in `evals/graphics/` (`--suite evals/graphics`). **No result with a real model exists yet**: that needs a key and costs money, so somebody has to run it.

A prompt, a skill, a tool or a helper always looks like an improvement to whoever wrote it. This says whether it is one.

## Running it

```bash
export ANTHROPIC_API_KEY=...          # or another service, see `reframe agent models --help`
cargo run --release -p reframe-cli --features agent -- agent eval --service anthropic --model <id> --repeat 5 --out results/full
```

It uses your account at the provider. `--only pauses` runs one task, `--repeat 1` is enough to see whether everything works.

To compare, run it again with one thing changed and another `--out`:

| Question | Change |
|---|---|
| Do the skills help? | `--no-skills` |
| When do helpers pay off? | `--no-helpers` |
| Is a reviewer worth its cost? | `--reviews` |
| Is a cheaper model good enough for helpers? | `--helper-model <id>` |
| Which model is good enough? | `--model <id>` |

Whether a video is also *better*, only people can say. This shows them two results side by side, left and right by chance, and counts what they chose:

```bash
reframe agent compare results/full results/no-skills --out blind      # then open blind/compare.html
reframe agent compare --out blind --answers ~/Downloads/answers.json
```

The one who chooses should not open `blind/key.json`, which says what is what. The page works offline and sends nothing.

`results.md` holds for each task how often it passed, time, tokens, cost, calls, failed calls, how often the agent took its work back, and how often it **said that it was done and was not**. Beside it lie, for every attempt, the project, the conversation and `score.json` with the reason of every failure.

**Few attempts say little.** The table ends with the range in which the real rate is with 95 percent. Three out of three still means anything from 44 percent up. Two results whose ranges overlap are not different.

Published results belong on this page with date, model and version. There are none yet.

## How a project is graded

Only the project that comes out counts, not the way to it. Checks look at what is heard (every word, whole or cut), pauses, captions, length, shape, cuts on the beat, loudness, the rendered picture, or that nothing was changed at all. For graphics: which words are drawn and when, where they rest and how large, what moves and in which order, colours, marks, and that `check_edit` finds nothing wrong with them (`well_made`). A title clip counts as much as a graphic.

The footage is **generated**, so what is in it is known exactly: pictures of one colour with a moving square, music with a beat, and voices in which every sentence is a tone of its own pitch. The program reads that pitch where it otherwise runs the speech model. No file is stored or fetched, and nobody's face or voice is in it.

What this cannot tell: whether an edit is good; see the comparison above. And since the pictures show nothing, it says little about how well a model sees.

## The graders are tested, too

```bash
cargo run -p reframe-cli --features agent -- agent eval-check --suite evals/basic
```

Every task brings a solution and mistakes. The solution has to pass, the project as it was must not, and each mistake has to be found by the checks that are there for it **and by no others**. This needs no model and runs in CI.

## A task

```toml
ask = ["Take out the long pauses, but do not cut into any word."]   # one message after the other
media = ["interview"]                                               # from footage.toml
setup = [{ do = "add_media", media = "@interview" }]                # the project before that
expect = [
  { check = "says", texts = ["Welcome to our little bakery by the sea"] },
  { check = "pauses", longest = 0.9 },
]
solution = [[{ do = "remove_range", from = "4.5", to = "6.9" }]]

[[defect]]              # made on top of the solution; `alone = true`: instead of it
edits = [{ do = "remove_range", from = "1.2", to = "1.4" }]
fails = ["says"]
```

Edits are those of [`apply_edits`](./agent-tools.md). `@interview` is the media file, `@clip:interview` the first clip that shows it, `@graphic` the first graphic. `do = "draw"` with the fields of `edit_graphic` draws. `[meanwhile]` holds edits the user makes after the agent used `after` tools. The checks and their fields are the enum `Check` in `crates/cli/src/eval/grade.rs`.

The best new tasks are requests that went wrong. Nothing is collected from users: a failure gets here when somebody files it.
