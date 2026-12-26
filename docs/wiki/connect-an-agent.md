# Connect an Agent

> **Status: Implemented.** A project folder: `reframe mcp`. The project that is open in the app: *AI settings*, *Other programs*.

Claude Code, Codex, Gemini CLI, opencode, Cursor and other programs can edit a reframe project through the [Model Context Protocol](https://modelcontextprotocol.io/specification/2026-07-28). They get the [same tools](./agent-tools.md), [permissions](./agent-security.md) and undo as the built-in agent. Desktop only.

## A project folder, without the app

```sh
cargo build --release -p reframe-cli --features mcp
reframe mcp --project "My video.reframe"
```

The app's own program does the same: `reframe-app mcp --project "<folder>"`, so nothing has to be built.

The client starts this program itself and talks to it over standard input and output. There is no port and no password. Examples:

| Client | Set-up |
|---|---|
| Claude Code | `claude mcp add reframe -- reframe mcp --project "<folder>"` |
| Codex | `codex mcp add reframe -- reframe mcp --project "<folder>"` |
| Gemini CLI | `gemini mcp add reframe reframe mcp --project "<folder>"` |
| opencode | In `opencode.json`: `"mcp": { "reframe": { "type": "local", "command": ["reframe", "mcp", "--project", "<folder>"] } }` |

- **The project is locked** while the server runs, so the app cannot open it at the same time. Edits are saved half a second after the last one, and when the client hangs up.
- **Nobody is there to ask.** Editing works, and exports go to `exports/` in the project. Everything else is refused. `--read-only` allows looking only.
- **On-device models, brand kits, templates and library folders of your own** come from the settings folder of the app. `reframe-app mcp` knows where that is. `reframe mcp` has to be told: `REFRAME_CONFIG_DIR=<folder>`, or `--models <folder>` for the models alone. Without a model, a tool that needs it names the one that is missing; nothing is downloaded here.
- Edits of a crashed session have to be recovered first (`reframe recover`).

## The project that is open in the app

`Live` listens on `127.0.0.1`, on port 47823 or another one if that is taken. It is off until the user turns it on in *AI settings*, which then shows the commands for each client with the address and token in them. What the program wants to export is asked for in the chat.

- Every request needs a random token of 32 bytes. It lives in the app's settings folder in a file that only the user can read, is compared in constant time, and can be renewed.
- A request with an `Origin` header is refused, so no web page can use it. `Host` must be `127.0.0.1` or `localhost`, which stops names that lead to this computer from outside.
- At most 32 connections, 2 MiB for a request, 10 seconds for its head.
- Programs of the same user can read the token's file. The token does not protect against them; nothing on this computer does.

## Protocol

- Version 2026-07-28, which has no handshake and no sessions, and every older one back to 2024-11-05, by the official SDK (`rmcp`).
- `turn`: every tool takes it here. Calls with the same value serve one request of the user and are taken back together. A call without it stands alone.
- A call that takes more than 40 seconds answers with a `job`; `wait_for_job` brings the result. Clients stop waiting after about a minute. The Tasks extension of the protocol would do the same, once clients support it.
- `use_skill` hands out the [built-in skills](./agent-skills.md#for-other-agents), so that results depend less on the program. `reframe skill install` copies them into the program's own folder instead.
- Pictures come as image content. The list of tools is always in the same order.
- `ask_user` and `show_user` are left out where nobody sits at a screen.

## Tried with

`cargo test -p reframe-mcp -p reframe-cli --features reframe-cli/mcp` plays an old and a new client over a pipe and over a plain socket, a web page, wrong hosts and tokens, a request that is too large, a call that takes long, and a client that obeys hostile text.

Real programs, 2026-12-24, macOS, connecting and reading the tool list with a separate configuration:

| Client | Version | Connects | Edited a project |
|---|---|---|---|
| Claude Code | 2.1.318 | Yes | Not tried |
| Gemini CLI | 0.72.0 | Yes | Not tried |
| opencode | 1.19.3 | Yes | Not tried |
| Codex, Cursor, others | | Not tried | Not tried |
