# Agents You Already Have

> **Status: Implemented.** The client is `reframe-acp`, its way into the project `Live::for_chat` in `reframe-mcp`, its place in the chat `crates/assistant/src/outside.rs`. **A full turn with a real, signed-in agent has not been tried**; the steps are on [#103](https://github.com/skepjandi/reframe/issues/103).

On a desktop, Claude Code, Codex, Gemini CLI, opencode and others can answer in reframe's own chat, without an API key in reframe. reframe starts the program the user already has and speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP, version 1) with it. The program signs in and pays by itself; reframe never sees the sign-in.

This is the other direction of [Connect an Agent](./connect-an-agent.md), where the user works in the agent's window and the agent reaches into reframe.

## How it works

```mermaid
sequenceDiagram
    participant U as Chat
    participant A as reframe-acp
    participant P as The agent (a program)
    participant M as reframe-mcp
    U->>A: message
    A->>P: session/prompt
    P->>M: apply_edits (token of this session)
    M->>U: approval, if the policy asks
    M-->>P: result
    P-->>A: text, plan, steps
    A-->>U: the same events as the built-in agent
    P-->>A: end of the turn
```

- **Editing goes only through reframe's tools.** The agent gets the address and the token of a server that exists for this session alone. Tools, permissions, checks and undo are those of [Agent Tools](./agent-tools.md) and [Agent Security](./agent-security.md).
- **One message is one turn.** Whatever the agent does for it is undone together. Between turns its calls are refused, so an agent that was stopped cannot go on in the background.
- **It is offered no files and no terminal.** It is still a program of its own with the rights of the user. reframe decides what it does *in the project*, not what else it can do. When it asks for permission to do something of its own, the chat shows that question. Permission for reframe's tools is not asked twice; only a call whose whole name is one of ours counts as such, and never a command.
- **It starts in an empty folder, never in the project's.** Agents read instructions, settings and commands to run (`CLAUDE.md`, `.mcp.json`, hooks) from the folder they start in, and a project can come from somebody else.
- **Only what the user chose is started**, with a list of arguments and without a shell. The command is never read from a project. The program is looked for in `PATH` and in the usual places of installers, because an app that was not started from a terminal has a short `PATH`. Relative paths are refused.
- **Stop** asks the agent to stop. If it has not after 10 seconds, the program is ended, with everything it started.

What it reports is shown as reported: its models and modes, commands, plan, steps, and what it says it used. reframe's own limits on steps and cost cannot bind another program.

## In the app

*AI settings*, *An agent you already have*: look for agents, choose one or type a command. Before the first start the user reads what the program may do and agrees; another choice asks again. *Use a provider instead* goes back.

- **The conversation stays.** Whoever comes next, the user's own agent or a provider's model, is told in words what was said before. Reopening an old conversation works the same way, so it does not depend on whether the agent can reopen sessions.
- **Messages sent while it works wait** until the turn is over: these agents take one message at a time. After a stop they wait until the user says something.
- **Skills**: `/name` of one of ours sends its text along. Any other `/command` goes to the agent as it is.
- **If the program ends**, the turn ends with its last words, and the next message starts it again.
- Our helpers, drafts, cost limit and *What was sent* do not apply: another program does the sending.

## Which agents

| Agent | Started as | Tried on macOS, 2026-12-24 |
|---|---|---|
| Claude Code | `claude-agent-acp`, else `npx -y @agentclientprotocol/claude-agent-acp@0.119.2` | adapter 0.119.2: session, settings and commands |
| Codex | `codex-acp`, else `npx -y @agentclientprotocol/codex-acp@2.17.0` | adapter 2.17.0: asks for the sign-in, as it should |
| Gemini CLI | `gemini --acp` | 0.72.0: asks for the sign-in, as it should |
| opencode | `opencode acp` | 1.19.3: session, settings and commands |
| omp | `omp acp` | 19.8.14: session, settings and commands |
| Any other | *Other command* | Not tested |

Tried means: started with a new, empty home folder, without an account and without sending a message. Full turns with a signed-in agent are a check for a person ([#180](https://github.com/skepjandi/reframe/issues/180)).

Claude Code and Codex speak ACP through an adapter that needs Node.js. If the adapter is not installed, `npx` downloads the version named above at the first start. That took half a minute here and left about 600 MB in npm's cache. reframe says so before, and installs nothing else.

To try an agent reframe does not know:

```sh
cargo run -p reframe-acp --example try_agent                    # what is installed here
cargo run -p reframe-acp --example try_agent -- opencode acp    # start it and show what it reports
```

## Where it does not work

- **Phones** cannot start other programs. They have the built-in agent.
- **The Mac App Store build** is sandboxed; a program it starts would inherit the sandbox and could not read its own sign-in `[INFERENCE]`. The choice is not offered there.
