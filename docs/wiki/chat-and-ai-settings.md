# Chat and AI Settings

> **Status: Implemented** on macOS; built for the other systems, see [Not verified](#not-verified). How the agent works: [Agent Crate](./agent-crate.md). What it may do: [Agent Security](./agent-security.md).

Editing by hand never needs AI. Without a provider a project opens in *Edit*, the app opens no connection and does not touch the system's key store.

## Two workspaces

*Chat* and *Edit* are two arrangements of the same player, timeline, playhead and selection (`EditorShell.workspace`). `Ctrl+J` switches; the choice is remembered for each project. In *Edit* the chat is also a tool panel. On a phone the player stays above the chat, also while the keyboard is open.

## The parts

| Part | Where | Does |
|---|---|---|
| `Assistant` | `crates/assistant`, no Qt | Lives on the project's thread. `act` runs an action of the interface, `poll` takes in what the agent reports and serves its calls |
| `Chat` | `crates/assistant/src/chat.rs` | The conversation as a list of items |
| `Editor` | `crates/app/src/editor.rs` | Publishes `chat`, `agentStatus` and `agentSettings`, and takes actions with `agent(action, arguments)` |
| `ChatView`, `ChatRow`, `ChatCard`, `ChatStep`, `ChatHelper`, `HelperDialog`, `ChatNote`, `BriefDialog`, `ChatComposer`, `AgentSettings` | `crates/app/qml` | Draw them |

`chat` carries **changes**, not the conversation: `{ reset, count, items: [{ index, … }] }`. Words are published at most every 50 ms and replace one row; the project is not published again. The arguments, result and pictures of a step are fetched when it is opened.

A finished export has a card that plays it or shows its folder. The file name comes from the conversation, which may be somebody else's, so `exported_file` in `crates/tools` accepts only a film or sound in the project's `exports/`: no link, no other folder, no program.

Under each turn: undo it, compare with the version before it (the player shows that version, nothing changes), and select the clips it changed. These clips carry a mark on the timeline until the next turn.

## Helpers

A [helper](./agent-helpers.md) has one row from its start on: name, task, what it is doing, then what it reported. *What … did* opens its own conversation step by step, also after a restart and without a provider, and takes a question. A question of a helper appears as a card of the chat with its name. Stop ends the agent and all helpers.

While the draft of a helper waits, its row can show it in the player, use it (one undo step) or discard it. The agent can decide too, unless it asks first; the user's buttons are off while it works.

*Model for helpers* in the settings chooses a cheaper model for the ones that read. A helper file with `model: main`, such as the drafter's, stays with the main one. `.md` files in `helpers/` of the app's settings folder are helpers of one's own.

A model that reads no pictures gets no tool that makes them, and words in place of pictures that are in the conversation already, so changing the model in the middle works.

## Brief and taste

*Brief* above the chat holds what the video is for: purpose, audience, place, feeling, length, shape, what must and must not be in it, and style notes of this project. It is part of the [project](./project-format.md) and undone like any edit. The agent fills in what it understood and cannot replace what the user set.

Below it are notes about the user's taste, for every project. They are plain text in the app's settings (`agent-notes.json`) and go with every new conversation; a running one keeps the text it began with. The agent can propose a note, as a card that shows the user's own words it comes from. Nothing is kept unless the user presses *Remember*.

## Keys

`SecretStore` keeps them in the system's store: Keychain (macOS, iOS), Credential Manager (Windows), Secret Service (Linux), Keystore (Android).

- There is no file to fall back to. On a Linux desktop without a Secret Service the app says so, and offers to keep the key until it closes.
- The interface can set, replace and delete a key and learn whether there is one. It cannot read one.
- `agent.json` in the app's settings folder holds everything else: provider, model, switches, limit.
- OpenRouter and ChatGPT can be signed in to in the browser (OAuth with PKCE). The answer comes back to a port on `127.0.0.1` that is open for that long.
- *ChatGPT plan* uses OpenAI's [Sign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source) for open-source programs: requests are paid by the user's plan. The signed identity is checked against OpenAI's public keys, and nothing is kept unless the plan was allowed. The tokens are renewed when they end; a sign-in that OpenAI refuses is dropped. Long tokens are split over several entries of the store, because Windows limits the size of one. *Sign out* deletes them here and revokes them at OpenAI. A plan takes a narrower request: no output limit, and the tools as the first item of the conversation ([preview limits](https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations)).
- A Claude Pro, Max or Team plan cannot be signed in to: Anthropic [does not allow](https://code.claude.com/docs/en/legal-and-compliance) other programs to do that. Claude takes an API key, or the plan is used through [Claude Code as the user's own agent](./outside-agents.md).
- `/login` in the chat opens these settings.
- In a terminal, `reframe agent login --service <id>` and `logout` use the same store, and `agent run` and `agent models` read it when the key's variable is not set. `REFRAME_KEY_STORE=off` leaves the store alone.
- With `REFRAME_CONFIG_DIR` set, as in tests, keys stay in memory.

## Consent

Nothing is sent before the user agreed to the address shown, with the kinds of data named. `Gate` checks this right before each request, whoever makes it, so it also holds for a turn that already runs and for a helper between two steps. Another address needs agreement again; taking it back counts at once. Pictures have a switch of their own; without it the agent does not get the tool `look`.

*What was sent* lists every request since the app started, with its new part in full.

## Versions

Where taste decides, the agent can offer 2 to 4 versions with `offer_versions` instead of choosing for the user. *Offer versions to choose from* in the settings switches that off.

- **Each version is a draft** ([project format](./project-format.md)), so nothing is in the project before the user picks one. Picking is one undo step in the turn of the agent. They are changes to the project, not copies of the media.
- **Compared in a loop.** `crates/session/src/versions.rs` draws four seconds of each beforehand: 40 pictures of about 100,000 pixels, below 64 MB for four versions. The dialog shows them side by side, on a phone one after the other, by one clock. So they stay in step, and playing them decodes nothing. *Watch in the player* shows one with sound and at full size.
- **Mixing** is an answer in words, such as "the type of the first with the colours of the second"; the agent makes the next offer from it. *None of these* takes a word as well.
- **Changing one's mind.** The versions stay until the next offer or until the project is closed. If nothing happened since the pick, another one takes its place; otherwise it is added like any draft, or refused when both changed the same thing.

## Skills

`/name` at the start of a message starts a [skill](./agent-skills.md); the chat offers the ones that fit while the name is typed. *Skills* lists all of them with a switch, and shows the whole text of each. One's own can be written, changed, imported from a file or an address, or drafted from the conversation. All of these are a draft until the user saves the text they see.

*Skills* also has the [skills by others](./agent-skills.md#skills-by-others) that come with the app, with the name of the author. *Look for newer versions* loads them from reframe's repository, and a switch does that once a day.

A skill that came with the project is not named to any model before the user opened it and let the agent follow it. What is trusted is the text that was shown: if it changes in between, that is refused.

## Limits and cost

Tokens are counted for the conversation. A cost is shown, and a cost limit works, only where the price is known: OpenRouter reports it, or it is in `agent.json`.

## Evidence

- `cargo test -p reframe-assistant --features connect`: set-up step by step with nothing sent before the end, a turn with undo and compare, the key searched for in the project, the conversation and the settings, a system without a store and one that is locked, approvals, stop, waiting messages, conversations of several projects, a helper with a draft from its start to its undo, the model for helpers, and a helper that sends nothing more once the address is not the one agreed to.
- `cargo test -p reframe-app`: a scripted turn in the real window in all three layouts (`TestAgentSession.qml`): type, stream, approve, undo, send a helper, look at its draft and use it, trim by hand, come back. The model's answer holds a picture address, and the server checks that nobody asked for it. A chat of 500 messages keeps fewer than 60 rows, and a word that arrives makes no row anew.

## Not verified

- A real provider, and the sign-in pages of OpenRouter and ChatGPT: the flows run against stand-ins on this computer. In particular no real ChatGPT plan has answered a request yet.
- A real phone: the keyboard over the chat, Android's Keystore and iOS's Keychain.
- The key stores of Windows and Linux. The one of macOS has a test that is run by hand.
