# Agent Evaluation

> **Status: Implemented** in `crates/cli/src/eval/`, with 20 tasks for cutting in `evals/basic/` 20 for titles and moving graphics in `evals/graphics/` and 24 for designs in `evals/design/` (`--suite evals/design`). **No result with a real model exists yet**: that needs a key and costs money, so somebody has to run it.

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
| What do generated pictures add to a design? | `--no-pictures` |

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

## Designs

A task with `design = [1080, 1350]` begins with an empty design of that size. The still is graded as it comes out (`judged = [1080, 1920]`: the last one of that size):

- `words`: all words exactly, as real text, and none that nobody asked for. `in_order`: one below the other.
- `given`: the user's file is byte for byte the same and in the design, not stretched, cut out or coloured.
- `layers`: enough of them, with names, over a background that is whole. One flat picture fails.
- `only`: every layer that was not named is the same to the byte. `by_hand`: what the user did meanwhile is still there. `replaced`: another picture took the place.
- `pictures`: how many are generated. `well_made`: [the checks of a design](./edit-checks.md#a-design).

**The pictures are painted by a stand-in**, a tool with the name and fields of the app's `generate_media`: a box with the words of the request on it, see-through around it when that was asked for. It costs nothing, and the results name how many pictures there were and what they would have cost. So this measures planning, layers and changes; it says nothing about how good a real picture model is. In a task `do = "generate"` with `prompt`, `shape` and `as` does the same.

`reframe agent compare` shows two designs as pictures, side by side.

**Not answered yet**, because no run with a real model was made:

| Question | How |
|---|---|
| Do people like a design in layers as much as one generated picture? | Needs real pictures; the stand-in cannot tell. If layers clearly lose, the way the agent designs has to change |
| Does the skill `design-in-layers` help? | `--no-skills` and `compare` |
| Is a picture model on the device good enough? | After [#318](https://github.com/skepjandi/reframe/issues/318) |
| Which checks find what people see, too? | Read `score.json` beside the answers of `compare` |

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

Edits are those of [`apply_edits`](./agent-tools.md). `@interview` is the media file, `@clip:interview` the first clip that shows it, `@graphic` the first graphic (in a design its first still), `@last` the newest still. `do = "draw"` with the fields of `edit_graphic` draws. `[meanwhile]` holds edits the user makes after the agent used `after` tools. The checks and their fields are the enum `Check` in `crates/cli/src/eval/grade.rs`.

The best new tasks are requests that went wrong. Nothing is collected from users: a failure gets here when somebody files it.
