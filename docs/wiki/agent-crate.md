# Agent Crate

> **Status: Implemented (model layer, tools and loop).** Crate `reframe-agent` (`reframe_agent`) talks to a model provider the user set up with their own key and runs the agent; crate `reframe-tools` is what an agent can do in a project. `reframe agent run` uses them; the app does not yet: its settings and the chat are [epic #83](https://github.com/skepjandi/reframe/issues/83).

No Qt, no async runtime, no server of ours. The crate builds for every platform, because it is the only way to use an agent on a phone.

## One conversation, four adapters

A `Provider` takes a `Request` (system text, turns, tools, limits, effort) and streams `ModelEvent`s (text, thought, tool call started). It returns an `Answer`: the assistant's turn, why it stopped, and the tokens used.

| Adapter | API | Images in tool results | Video | How the prompt is cached |
|---|---|---|---|---|
| `Anthropic` | Messages, version `2026-10-21` | Yes | No | One mark after the system text (covers the tools), one that moves with the conversation |
| `OpenAi` | Responses, `store: false` | Yes | No | By the provider; the request starts with the same bytes every turn |
| `OpenAi::with_plan` | Responses with a ChatGPT plan's token: no output limit, tools as an `additional_tools` item (`chatgpt.rs` signs in) | Yes | No | By the provider, as above |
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

- **Few tools, many edits.** 13 tools; `apply_edits` takes a batch of about 60 kinds of edit. All schemas together are under 48,000 letters (a test holds that), because they are sent with every request.
- **A batch happens completely or not at all.** `EditorState::agent_edit` runs it on a copy of the project through the same actions the buttons use, and records the difference as one undo step. The answer names the edit that failed.
- **Nothing depends on the screen.** Every edit names its clips and times; the selection and the playhead are the user's.
- **Times are text** (`"12.5"`, `"1:02.5"`, `"375f"`, `"00:01:02:15"`), read with whole-number arithmetic and set on a frame. A time that was shown names the same frame when it comes back.
- **Errors tell what would be right:** a stable code, the argument, and the closest names or numbers that exist.
- **No tool takes a path.** Media comes from the user. An export goes to `exports/` in the project, under a new name.
- **A design is a stack of layers** (`graphic.rs`, `layers.rs`). A picture is named by its number in the project, `media:12`, also in the SVG that is read and written; a number that is no picture of the project is refused with the known ones. A test goes through every field of a layer and says which edit reaches it, or why none does.
- **Pages are changed in small steps.** `edit_page` takes a whole page once. After that an edit names an element (`id` or `data-control`) or a selector, and `reframe_html::edit` changes that place in the text and nothing else. A test compares the page before and after letter by letter. What the checker refuses comes back with its line and what to use instead, up to 12 mistakes at once, and nothing has changed. A page that uses `var(--brand-accent)` and the like gets these variables from the brand kit.
- **What the user locked stays.** `Locks` compares every locked layer, its movement and its keyframes before and after a batch of `edit_graphic` or `apply_edits`, and refuses the batch when one is different. A whole clip may still be moved or taken away.
- **`Call::effect`** says before anything runs whether a call reads, shows, edits or writes a file. Permissions go by that.
- **Long work** comes back as `Work`, to run on another thread, or as a `Job` of the session. A job's changes belong to the turn that asked.
- **Schemas** come from the Rust types and are reduced to the part every provider reads: no references, no `oneOf`, no null.

Every action of the editor is either reachable or on a list with the reason why not (`coverage`); a test fails when a new one is neither.

## The loop (`engine`, `agent`, `conversation`)

```mermaid
flowchart LR
  U[User message + context] --> M[Model]
  M -->|calls| P[Policy, at the desk]
  P -->|allowed| S[Open project]
  P -->|ask| A[The user]
  A --> S
  S -->|results| M
  M -->|text| R[Answer]
```

One model, one conversation, one loop. `Engine::run` carries out one turn: ask the model, run its calls, give it the results, until it asks for nothing more. `Agent` puts that on a thread of its own, with a queue of messages and a stop button. Tools are a trait, so the loop is tested without a project; `project::ProjectTools` connects it to one (feature `project`).

- **Limits are code.** Times it may use tools (60), minutes (30), tokens (1.5 million, those from the provider's cache count a tenth), money (set by the user), and the same failure three times. At a limit the turn ends and says which; the next message goes on from there.
- **Reading calls run side by side**, up to four. Everything else runs one after the other, in the order the model wrote it.
- **Stop** shuts the connection down, cancels the running tool and answers every open call with an error, so that the conversation stays valid.
- **Messages during a turn** reach the model after the tools that run now, or after the turn (`When`). They can be changed or taken back until then. After a turn that did not finish, they wait for the user.
- **A conversation only grows.** Providers keep what a request starts with and refuse reasoning whose history changed. A test checks that every request starts with the whole one before it.
- **When it gets too long** (80% of what the model reads), the same model writes a summary with fixed headings, and goes on from that plus the user's last words. This also happens between two calls. If the summary still fills half, the turn ends; it is never summed up twice in a row. Another provider starts from the words of the conversation, because reasoning cannot be handed over.
- **`plan`** shows the user a short list of steps; it is the only tool of the loop itself.
- **Style notes** (`notes`) are what the user likes in general, such as "yellow captions": at most 40 lines of 200 letters in `agent-notes.json` in the app's settings, read, changed, switched off and deleted by the user. `Settings::with_notes` puts them at the end of the system text, so they go to the chosen provider with every conversation, which the interface has to say. Notes for one project are in its brief and go nowhere else.
- **`remember`** lets the model propose a note, once in a turn. It has to quote the user, and `notes::propose` looks for that quote in the user's own messages. The interface shows note and quote (`Event::Proposal`), and only accepting it keeps it.
- **Helpers** ([Agent Helpers](./agent-helpers.md)) run the same loop beside it. A turn waits for them and hears their results through `Tools::news`.
- **Skills** are a layer around the tools (`skills::Skilled`): one more tool that hands out [know-how](./agent-skills.md), and a check that keeps to the tools a skill names. After a summary the model reads the skills it works by again.

Conversations are files in `conversations/` in the project folder, one line for each step, written before the next step begins. If the program ends in the middle, the last turn shows as interrupted and is not run again by itself; a call without a result gets one that says so. 96 MiB is the most for one. Copying a project with *Duplicate* leaves them out. The chat names the last request that did not get to its end, for whatever reason, and offers *Continue*; the next message then tells the agent to look at what is there before it repeats an export or anything paid.

`service` lists the providers a user can choose. `reframe agent run "<request>" --project <folder> --service <id> --model <id>` runs the same loop without the app; the key comes from the variable that service usually uses.

## Evidence

`cargo test -p reframe-agent --features project-tests`: the loop with a model that follows a script. Stop while the model answers, while a tool runs and while the user is asked; an error in the middle of an answer; every limit; messages in between; a summary in the middle of a turn; the program ending after every single line of the file; a whole request on a real project that one undo takes back; the user's own edit in between; the project closed in the middle; a model that obeys hostile text.

`cargo test -p reframe-tools`: every kind of edit on a real project, batches that fail half-way, edits of the user in between, 1,500 batches of odd but well-formed edits, pictures and sound of a real file, exports, and links in place of the export folder.

`cargo test -p reframe-agent`: every adapter runs against synthetic streams from a loopback server. The tests cover text cut in the middle of a character, events cut anywhere, parallel tool calls, a connection dropped mid-answer, answers that never end, and reasoning that must return unchanged. No test uses a key or leaves the computer.

**Not confirmed with a real key.** The wire formats follow the providers' documentation as read on 2026-12-23. Places the documentation leaves open are marked `[INFERENCE]` in the code.
