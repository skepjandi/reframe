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
| `ChatView`, `ChatRow`, `ChatCard`, `ChatStep`, `ChatComposer`, `AgentSettings` | `crates/app/qml` | Draw them |

`chat` carries **changes**, not the conversation: `{ reset, count, items: [{ index, … }] }`. Words are published at most every 50 ms and replace one row; the project is not published again. The arguments, result and pictures of a step are fetched when it is opened.

A finished export has a card that plays it or shows its folder. The file name comes from the conversation, which may be somebody else's, so `exported_file` in `crates/tools` accepts only a film or sound in the project's `exports/`: no link, no other folder, no program.

Under each turn: undo it, compare with the version before it (the player shows that version, nothing changes), and select the clips it changed. These clips carry a mark on the timeline until the next turn.

## Keys

`SecretStore` keeps them in the system's store: Keychain (macOS, iOS), Credential Manager (Windows), Secret Service (Linux), Keystore (Android).

- There is no file to fall back to. On a Linux desktop without a Secret Service the app says so, and offers to keep the key until it closes.
- The interface can set, replace and delete a key and learn whether there is one. It cannot read one.
- `agent.json` in the app's settings folder holds everything else: provider, model, switches, limit.
- OpenRouter can be signed in to in the browser (OAuth with PKCE). The answer comes back to a port on `127.0.0.1` that is open for that long.
- With `REFRAME_CONFIG_DIR` set, as in tests, keys stay in memory.

## Consent

Nothing is sent before the user agreed to the address shown, with the kinds of data named. `Gate` checks this right before each request, so it also holds for a turn that already runs. Another address needs agreement again; taking it back counts at once. Pictures have a switch of their own; without it the agent does not get the tool `look`.

*What was sent* lists every request since the app started, with its new part in full.

## Skills

`/name` at the start of a message starts a [skill](./agent-skills.md); the chat offers the ones that fit while the name is typed. *Skills* lists all of them with a switch, and shows the whole text of each. One's own can be written, changed, imported from a file or an address, or drafted from the conversation. All of these are a draft until the user saves the text they see.

A skill that came with the project is not named to any model before the user opened it and let the agent follow it. What is trusted is the text that was shown: if it changes in between, that is refused.

## Limits and cost

Tokens are counted for the conversation. A cost is shown, and a cost limit works, only where the price is known: OpenRouter reports it, or it is in `agent.json`.

## Evidence

- `cargo test -p reframe-assistant --features connect`: set-up step by step with nothing sent before the end, a turn with undo and compare, the key searched for in the project, the conversation and the settings, a system without a store and one that is locked, approvals, stop, waiting messages, conversations of several projects.
- `cargo test -p reframe-app`: a scripted turn in the real window in all three layouts (`TestAgentSession.qml`): type, stream, approve, undo, trim by hand, come back. The model's answer holds a picture address, and the server checks that nobody asked for it. A chat of 500 messages keeps fewer than 60 rows, and a word that arrives makes no row anew.

## Not verified

- A real provider, and OpenRouter's sign-in page: there is no key to test with.
- A real phone: the keyboard over the chat, Android's Keystore and iOS's Keychain.
- The key stores of Windows and Linux. The one of macOS has a test that is run by hand.
