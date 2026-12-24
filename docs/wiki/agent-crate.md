# Agent Crate

> **Status: Implemented (model layer and tools).** Crate `reframe-agent` (`reframe_agent`), module `model`, talks to a model provider the user set up with their own key; crate `reframe-tools` is what an agent can do in a project. Nothing in the app uses them yet: the agent itself and its settings are [epic #83](https://github.com/skepjandi/reframe/issues/83).

No Qt, no async runtime, no server of ours. The crate builds for every platform, because it is the only way to use an agent on a phone.

## One conversation, four adapters

A `Provider` takes a `Request` (system text, turns, tools, limits, effort) and streams `ModelEvent`s (text, thought, tool call started). It returns an `Answer`: the assistant's turn, why it stopped, and the tokens used.

| Adapter | API | Images in tool results | Video | How the prompt is cached |
|---|---|---|---|---|
| `Anthropic` | Messages, version `2026-10-21` | Yes | No | One mark after the system text (covers the tools), one that moves with the conversation |
| `OpenAi` | Responses, `store: false` | Yes | No | By the provider; the request starts with the same bytes every turn |
| `Gemini` | `streamGenerateContent` | Yes | Yes, up to 100 MiB inline | By the provider, as above |
| `OpenAiCompatible` | Chat Completions: OpenRouter, Ollama, LM Studio, vLLM, any address | Sent in a user message that follows | No | Depends on the server |

`Gemini` uses `generateContent` rather than the newer Interactions API, because Interactions stores conversations on the server by default and this layer sends the whole conversation every time.

## Rules every adapter keeps

- **Opaque items go back byte for byte.** Providers sign or encrypt reasoning and reject altered copies. `ProviderItem` holds the raw JSON, and it is sent only to the provider and model that wrote it.
- **No text from the network reaches an error**, and the key never does. `ModelError` has fixed words. `ApiKey` prints as a placeholder and is wiped from memory when dropped.
- **Nothing is repeated after the first event.** `stream_with_retry` tries three times, only for temporary failures, and honours the provider's `Retry-After` up to a minute. A broken stream is an error, so a tool is never run twice.
- **Cancel works while a read is blocked.** `Cancel` shuts the connection down from another thread (`ureq::Agent::shutdown`), so stopping does not wait for the next byte.
- **An address must be safe for a key.** HTTPS, or plain HTTP to this computer or the local network. No user names in the address, and redirects are not followed.
- **Limits:** 32 MiB per answer, 64 tool calls, 1 MiB of arguments per call, 5 minutes of silence.

## What a model can do

`Provider::models` asks the provider for its list; no model is built in as "the best". `Capabilities` says whether a model takes tools, images and video, how much it reads and writes, and which efforts it offers. Anthropic reports all of that. OpenAI reports only names and Gemini leaves out effort levels, so those come from small rules by model family, taken from the providers' documentation. The user can correct them.

One `Effort` (low, medium, high, max) maps to each provider's own setting. `Effort::fit` never asks for a level the model lacks.

Differences between OpenAI-compatible servers are rows in `model/quirks.rs`, not branches in the code.

## Tools (`crates/tools`)

`reframe-tools` holds what an agent can do in an open project. The chat, the MCP server and the command line use the same list, so they cannot differ. [Agent Tools](./agent-tools.md) shows every argument and is generated from the code.

- **Few tools, many edits.** 13 tools; `apply_edits` takes a batch of about 60 kinds of edit. All schemas together are under 32,000 letters (a test holds that), because they are sent with every request.
- **A batch happens completely or not at all.** `EditorState::agent_edit` runs it on a copy of the project through the same actions the buttons use, and records the difference as one undo step. The answer names the edit that failed.
- **Nothing depends on the screen.** Every edit names its clips and times; the selection and the playhead are the user's.
- **Times are text** (`"12.5"`, `"1:02.5"`, `"375f"`, `"00:01:02:15"`), read with whole-number arithmetic and set on a frame. A time that was shown names the same frame when it comes back.
- **Errors tell what would be right:** a stable code, the argument, and the closest names or numbers that exist.
- **No tool takes a path.** Media comes from the user. An export goes to `exports/` in the project, under a new name.
- **`Call::effect`** says before anything runs whether a call reads, shows, edits or writes a file. Permissions go by that.
- **Long work** comes back as `Work`, to run on another thread, or as a `Job` of the session. A job's changes belong to the turn that asked.
- **Schemas** come from the Rust types and are reduced to the part every provider reads: no references, no `oneOf`, no null.

Every action of the editor is either reachable or on a list with the reason why not (`coverage`); a test fails when a new one is neither.

## Evidence

`cargo test -p reframe-tools`: every kind of edit on a real project, batches that fail half-way, edits of the user in between, 1,500 batches of odd but well-formed edits, pictures and sound of a real file, exports, and links in place of the export folder.

`cargo test -p reframe-agent`: every adapter runs against synthetic streams from a loopback server. The tests cover text cut in the middle of a character, events cut anywhere, parallel tool calls, a connection dropped mid-answer, answers that never end, and reasoning that must return unchanged. No test uses a key or leaves the computer.

**Not confirmed with a real key.** The wire formats follow the providers' documentation as read on 2026-12-23. Places the documentation leaves open are marked `[INFERENCE]` in the code.
