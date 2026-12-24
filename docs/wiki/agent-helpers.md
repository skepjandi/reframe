# Agent Helpers

> **Status: Implemented** in `crates/agent/src/helpers/`, with three built-in helpers: the scout, the drafter and the reviewer. The [chat](./chat-and-ai-settings.md#helpers) and `reframe agent run` use them.

A helper is an agent that the main agent starts for a part of its work: reading three hours of footage, for example. It runs the same loop with a conversation of its own and brings back a short result of a fixed shape. The main conversation grows by the results only.

The idea and many of the rules come from [oh-my-pi](https://github.com/can1357/oh-my-pi) (MIT), rebuilt in Rust for an app that also runs on phones. No code was taken over.

## The scout

`scout` reads and watches long footage and brings back at most twelve moments: file, start, end, quote and reason. The transcript of an hour is about 15,000 tokens `[INFERENCE]`; without a scout it stays in the main conversation and is sent again with every request.

- **Every range it cites is held against the files** before the main agent sees it (`Footage::check`). A file that does not exist, or a time past its end, goes back to the scout with the reason.
- **It is refused for little footage:** below ten minutes in the whole project the main agent reads faster itself. Ten is a guess until [#94](https://github.com/skepjandi/reframe/issues/94) measured it.
- Whether a quote was really said is not checked.

## The drafter

`drafter` makes one whole version of the video while the main agent and the user go on: one short out of a long recording, the captions in another language, another opening.

- **It works in a draft**, a copy of the project with an editor of its own ([project format](./project-format.md)). Nothing of it is in the project when it reports.
- **The main agent decides with `draft`:** `changes` and `look` show it, `apply` brings it in as one undo step, `keep` makes a project of its own beside this one, `discard` throws it away. The user has the same choices (`accept_draft`, `discard_draft`).
- **Where the project was changed in the same place meanwhile, `apply` is refused** and names the place. The main track counts as one place.
- Asked for more, it goes on in the same draft. One that changed nothing leaves none behind.
- It cannot export, and there are 8 drafts at most. On a phone helpers work one after the other, so drafts are made one by one.
- Whether several drafters are faster than one agent, and as good, is for [#94](https://github.com/skepjandi/reframe/issues/94) to measure.

## The reviewer

`reviewer` ([#99](https://github.com/skepjandi/reframe/issues/99)) watches the finished edit without knowing how it was made, and brings back at most five notes, each with a place on the timeline and one change, or says that it is ready.

- **Every place is held against the timeline**, like the files a scout cites: `timeline` with `from` and `to` in a result is checked by `Footage::check`.
- **Nobody is sent without being asked for**, unless the user switched on *Have every first cut reviewed* (`Settings::with_reviews`). It works with the main model and costs up to 250,000 tokens, and what it is worth is not known.
- **At most two for one request** (`at-most: 2`), so that an agent and its critic do not go round in circles.
- It cannot change anything. The main agent decides what to follow, and says what it did not.
- Whether a video gets better by it, and what it costs, is not measured; that is for [#94](https://github.com/skepjandi/reframe/issues/94).

There is no "director", "colourist" or "sound designer". Their decisions depend on each other, so the main agent makes them, with [skills](./agent-skills.md).

On the command line, `--helper-model <id>` gives helpers a cheaper model, `--helpers <folder>` adds your own, and `--no-helpers` works without.

## How it goes

```mermaid
sequenceDiagram
  participant M as Main agent
  participant H as Helpers
  participant S as Scout
  participant P as Open project
  M->>H: delegate { context, tasks }
  H-->>M: started: scout-1, scout-2
  H->>S: the task, and nothing else
  S->>P: tools, through a seat of its own
  S->>H: report { ... }, checked against the schema
  H-->>M: the result, as a new message
```

- **`delegate`** starts several at once, with a shared context and one task each. A helper knows nothing of the conversation. The main agent goes on, or ends its answer and waits; the turn is not over while a helper works for it.
- **`helper`** asks one something more, which it answers with all it knows, or stops it.
- **`report`** is how a helper ends. A wrong shape is sent back with the place of the mistake. One that stops without reporting is reminded twice, then it has failed.
- **Budget.** At three quarters of its rounds, time or tokens it is told to come to an end. When they are used up, only `report` is left, and the result is marked as unfinished.
- **How many:** three at once on a desktop, one on a phone, the others wait; twelve for one request.
- One that fails tells the main agent why and does not end the turn. Stop ends all of them.
- What helpers use counts toward the limits of the turn while they work, and is in its cost.
- All requests to a provider go through one `Paced`: at most four at once, and when one is told to wait, everybody waits.

## Rights

A helper never has more rights than the agent it works for, and that is not up to its instructions:

- `Caller::helper` gives it a seat of its own at the [desk](./agent-security.md#permissions), with some of the tools and no approvals. `ProjectWorkshop` stops at *View* in the project: helpers look, listen and ask. One timeline has one writer.
- One with `drafts: yes` gets *Edit*, in a draft of its own (`Caller::draft_helper`). Nobody is asked before each of its steps, because nothing of the user's changes; with *Plan* it may not edit there either. Applying the draft is judged like any edit, and keeping it like an export.
- It goes by the mode of its agent, also when the user changes that meanwhile, and its seat is worth nothing once the agent is gone.
- When it asks the user something, the question carries its name.
- It cannot start helpers.
- It reads what others wrote, so its result is marked as [untrusted](./agent-security.md#marks-around-untrusted-text), too.

## Writing one

A `.md` file, in the user's folder or in `.agents/helpers` of a project:

```markdown
---
name: scout
description: 'Finds moments in long footage. One for each file.'
tools: get_transcript look listen
skills: talking-head
model: helper
limits:
  rounds: 20
  minutes: 5
  tokens: 200000
result: |
  { "type": "object",
    "properties": { "found": { "type": "string" } },
    "required": ["found"] }
---
What to do, and how to know that it is done.
```

| Field | |
|---|---|
| `tools` | Names from [Agent Tools](./agent-tools.md). One that does not exist is an error; one that changes something is not given |
| `skills` | The only [skills](./agent-skills.md) it sees |
| `model` | `helper` (usual): the model the user chose for helpers, or the main one without a choice. `main`: always the main one |
| `drafts` | `yes`: it edits, in a draft of its own. Its `tools` have to include `apply_edits` or `smart_edit` for that |
| `limits` | At most 40 rounds, 15 minutes and 500,000 tokens |
| `least-footage` | Minutes of footage in the project below which it is not started |
| `at-most` | How many of it one request may start; without it only the general limit counts |
| `result` | JSON Schema of an object, in the part all providers read. Where an object has `media`, `from` and `to`, they are checked against the files, and in an object named `timeline` against the length of the edit |

A file that came with a project does nothing until the user read and trusts its exact text, as with skills.

## On disk

`conversations/<id>.helpers/` holds for each helper its conversation and a small file with task, state, result and cost, replaced whole at every change. After a restart, one that was at work shows as stopped, and can be asked to go on: it still knows everything. Deleting the conversation deletes the folder.

## Evidence

`cargo test -p reframe-agent --features project-tests`: three at once with one that fails and one that reports the wrong shape, the same on a phone's single place, one that never reports, a budget that runs out, stop during requests, a limit reached by helpers alone, the program closed in the middle, messages that arrive at any moment, a helper that tries to start helpers or to edit, and a question of a helper in a real project. The built-in scout runs against a real file: it cites a time past the end and a file that is not there, and has to correct both.

Not run on Android; the crate has no code for a single platform. When starting a helper is cheaper than doing the work directly is for [#94](https://github.com/skepjandi/reframe/issues/94) to measure.
