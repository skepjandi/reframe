# Agent Security

> **Status: Implemented** in `crates/tools/src/policy.rs` for everything the agent can do in a project. The chat, keys and consent: [Chat and AI Settings](./chat-and-ai-settings.md). General rules: [Security](./security.md). The tools themselves: [Agent Tools](./agent-tools.md).

## The threat

An agent reads content that other people wrote: speech in a clip, text in a picture, captions, file names, a shared project, a downloaded skill, a web page. Any of it can contain instructions, and no model reliably resists them. **We assume that the model is fooled** and look at what it can do then.

The [Agents Rule of Two](https://ai.meta.com/blog/practical-ai-agent-security/) says that a session should have at most two of these three: untrusted input, private data, and changing state or talking to the outside. Editing footage always has the first two. So talking to the outside needs the user, and changes stay inside the project where undo reaches them.

| A fooled model wants to | What stops it |
|---|---|
| Send footage or project text somewhere | No tool opens a connection. An action that does (a web page, the user's own servers, generated media) is asked for every time and shows the destination and the data |
| Read a file of the user | No tool takes a path. Media is what the user put into the project |
| Write outside the project | An export gets a plain name in `exports/`. A name with a slash, a link in place of the folder or the file, or an existing file is refused or avoided |
| Destroy the edit | Every change of a turn is undone together, and the project before the turn is kept ([Project Format](./project-format.md#autosave-saving-and-recovery-projectstore)) |
| Spend money | Asked for every time, with the estimate |
| Allow itself more | Approving and changing the mode are functions the interface calls. There is no tool for them, and an unknown tool is refused |
| Run a program | No tool does. The scripts of a skill are never run |
| Follow the instructions of a shared project's skill | Nothing of it, not even its name, is sent before the user read it and trusts it. Another text asks again ([Agent Skills](./agent-skills.md)) |
| Plant a lasting instruction in the user's notes | A note is only proposed. The proposal needs words from the user's own messages, which text in a video cannot supply, and the user sees them beside it |
| Get rights from a skill | `allowed-tools` only narrows. Permissions do not know skills |

## Permissions

`Policy::start` is the only way to run a tool; `Call::start` cannot be called from outside the crate. The built-in agent, its helpers and connected programs all go through it.

| Effect | Examples | Plan | Edit (the default) | Ask |
|---|---|---|---|---|
| Read | `look`, `get_transcript`, a dry run | Allowed | Allowed | Allowed |
| View | `show_user`, `ask_user` | Allowed | Allowed | Allowed |
| Edit | `apply_edits`, `smart_edit` | Refused | Allowed | Asked |
| File | `export` | Refused | Asked | Asked |
| Network, cost | Nothing built in | Refused | Asked every time | Asked every time |

- An approval is for once, or for one tool until the conversation ends. It is never kept beyond that, and never for network or cost.
- The question shows the arguments that will be used, not the model's words about them. Saying yes runs exactly the call that was shown.
- A [helper](./agent-helpers.md#rights) gets some of the tools of the agent that started it, up to a given effect. It inherits no approvals, follows the mode of its agent, and cannot start helpers.
- Where nobody can be asked (`reframe mcp`), what would be asked is refused, unless it was allowed when the program was started.

## What the chat shows

A model's words are untrusted too. A renderer for all of Markdown loads pictures from the web, so one line of text could send project data out without any tool. `crates/assistant/src/markdown.rs` reads only the forms that help in a chat and writes its own markup: no pictures, no HTML, and a link shows the host it leads to and opens only when it is clicked. Everything else is plain text. The window test serves an answer with a picture address and checks that nobody asks for it.

## Marks around untrusted text

Answers that hold words of others are put between `<from_the_project>` marks, and the text inside cannot close them. This helps a model to tell data from instructions. Nothing above relies on it.

## Evidence

`cargo test -p reframe-tools`:

- `tests/injection.rs`: a stand-in for a model that **obeys every instruction it reads**, from captions, titles, markers, the project name and file names, in every mode. No file outside the project's own data appears or changes, and one undo of the turn brings the project back exactly.
- `tests/policy.rs`: planning changes nothing, answers count once, helpers cannot get more rights, unknown tools are refused.
- `tests/injection.rs` also obeys a hostile skill the user imported by mistake.
- `tests/hostile.rs`: 1,500 batches of odd edits leave a valid project.

`cargo test -p reframe-skills` and `cargo test -p reframe-agent --features fake --test skills`: untrusted, changed, oversized and malformed skills, links out of the folder, two of one name, and that no request ever holds a word of an untrusted one.
