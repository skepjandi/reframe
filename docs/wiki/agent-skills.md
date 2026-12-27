# Agent Skills

> **Status: Implemented** in crate `reframe-skills`, the agent's loop, `reframe mcp`, the command line and the app ([Chat and AI Settings](./chat-and-ai-settings.md#skills)).

A skill is a text that tells an agent how to do one kind of work well: a folder with a `SKILL.md`, in the open [Agent Skills](https://agentskills.io/specification) format that many agents read. The agent sees a list of names and descriptions, and reads a skill when a task calls for it.

## What is built in

`rough-cut`, `talking-head`, `short-form`, `long-to-shorts`, `music-edit`, `captions`, `sound`, `colour`, `titles-and-motion`, `web-scenes`, `design-in-layers`, `review-and-deliver`. They are ours, about 250 words each, written around [reframe's tools](./agent-tools.md) with steps that can be checked. A test fails when one names a tool, edit or property that does not exist.

Whether each one earns the tokens it costs is not measured yet; that is [#94](https://github.com/skepjandi/reframe/issues/94).

## Skills by others

These came from people who write for many programs. They are in the app too, and on at first:

| Skill | From | About |
|---|---|---|
| `cinetic-studio` | [Leonxlnx/cinetic](https://github.com/Leonxlnx/cinetic) | Directing launch films, moving type and visual stories |
| `motion-design` | [LottieFiles/motion-design-skill](https://github.com/LottieFiles/motion-design-skill) | Timing, easing, choreography and the feeling of a movement |
| `animation-principles` | [iart-ai/motion-design-skills](https://github.com/iart-ai/motion-design-skills) | Why a movement looks stiff or cheap, and the numbers that help |
| `motion-art-direction` | the same | One language of movement for a whole video |
| `shot-composition` | the same | Grid, focus, depth and safe areas of a frame |
| `beat-sync-editing` | the same | Cuts, transitions and speed on the beat |

All are under the MIT licence, which is shown with each skill and in the app's licences. We copy only texts, and leave out what explains an author's own programs or offers a service. The agent is told that they were written for other programs, and that ours are right where the two differ. Whether they help is not measured yet; switch them off one by one in *Skills*.

### How they stay up to date

```mermaid
flowchart LR
  A[The author's repository] -->|every week: cargo xtask skills| B[Branch and issue]
  B -->|a person reads the difference and merges| C[community.json on main]
  C -->|with the next version| D[The app]
  C -->|Look for newer versions| D
```

- **An installed app never loads from the authors.** Whoever controls one of their repositories could then instruct everybody's agent. It loads `crates/skills/community.json` from reframe's own `main`, where a person has read every change.
- **In the app:** *Look for newer versions* in *Skills*, or the switch *Look for newer versions once a day*, which is off until the user wants it ([Security](./security.md#network)). The file is kept as `community-skills.json` in the app's settings. The one with the higher `revision` is used, so an update of the app is never undone by an older download.
- **All or nothing.** A collection with one skill that breaks the limits below, has another name than it should, or holds letters that nobody can see is refused whole, and the one before stays. A skill that was switched off stays off.
- `reframe mcp` and the command line use what came with the app.

### Adding or updating one

1. Add it to `crates/skills/community/sources.toml`: repository, folder, the files to copy, and what to `cut`. A new file of the author is only taken when it is named there.
2. `cargo xtask skills` loads the newest texts of all, checks the licence, writes the folder and packs `community.json`. After a change by hand: `cargo xtask skills --offline`.
3. **Read the difference** as what it is: orders for an agent. A test fails when the folder and the packed file differ.

`community.json` cannot move or be renamed: apps that are out there ask for it. A change that older apps cannot read needs another `format`; they then say that they need a newer version of reframe.

## Where skills come from

| Place | Id | At first |
|---|---|---|
| Part of reframe | `built-in/<name>` | On |
| Part of reframe, [by others](#skills-by-others) | `community/<name>` | On |
| The app's settings folder: written, imported or saved from a conversation | `mine/<name>` | On |
| `~/.agents/skills`, shared by many agents (desktop) | `shared/<name>` | Off, because most of them are about other work and each line costs tokens |
| `.agents/skills` in the project folder | `project/<name>` | **Not trusted** |

- **A project's skill needs the user's trust.** Until then not even its name reaches a model, because whoever shared the project may have written it. Trust belongs to the exact text of all its files (SHA-256): when one letter changes, the user is asked again, also when that happens between listing and reading.
- Two skills with one name are both kept and called by their ids.
- What the user decided is in `skills.json` in the app's settings, never in a project.

## Writing one

```markdown
---
name: my-intro
description: 'How I open my videos. Use when a new video needs an intro.'
---

1. Take the strongest sentence of the transcript …
```

| Field | Here |
|---|---|
| `name` | 1 to 64 small letters, digits and single hyphens, like the folder. `My Skill` is read as `my-skill` with a note |
| `description` | Needed, up to 1,024 letters: what it does and **when to use it**. Put it in quotes; a colon breaks other programs |
| `allowed-tools` | Can only **narrow**: while the skill is in use, nothing but these tools changes anything until the turn ends. Reading stays possible. Tools that do not exist here are ignored |
| `disable-model-invocation: true` | Only the user starts it; the model is not told about it |
| `license`, `compatibility` | Shown |

Longer notes go into files of their own, which the skill names and the agent reads one by one. Limits: 64 KB for a file, 64 files, 1 MB, 4 folders deep. Links are never followed, and `scripts/` is never run: a skill that needs its scripts is only partly of use here, and the agent is told so.

`reframe skill check <folder>` says what reframe makes of a skill.

## In the loop

- `use_skill { name, file? }` hands out a skill or one of its files. Its description holds the list, at most 10,000 letters.
- `Message::skill` starts one together with what the user says; `reframe_skills::hand::command` finds the name in `/name …`.
- `skills::draft` lets the model write a skill from a conversation. It is a draft for the user to read and change.
- `model::fetch_text` loads a skill from an address the user pasted: HTTPS, 64 KB, no redirects, no key. Nothing is saved before the user has read it.
- A helper gets only the skills it is meant to have (`Library::only`).

## For other agents

Programs that connect through [MCP](./connect-an-agent.md) get the skills that are part of reframe with the same `use_skill` tool. To have ours in the program itself:

```sh
reframe skill install --for claude    # .claude/skills in your home folder
reframe skill install --for agents    # .agents/skills: Codex, Gemini CLI, opencode, Cursor and others
reframe skill install --to <folder>
```

It lists every path and asks before it writes. The copies are called `reframe-<name>`; a folder of that name that is not from reframe is left alone.
