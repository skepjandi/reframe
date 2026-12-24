# Servers for the Agent

> **Status: Implemented** ([#104](https://github.com/skepjandi/reframe/issues/104)). The client is `crates/outside`, the settings and the agent's side `crates/assistant/src/servers.rs`, the screen `ServersDialog.qml`. Not tried with a real server that needs signing in, and not on phones.

The built-in agent can use tools the user adds: a stock library, a voice service, a server of their team. They speak the [Model Context Protocol](https://modelcontextprotocol.io). This is the other direction of [Connect an Agent](./connect-an-agent.md).

A tool from outside is a way out for private material: a hostile clip could talk the agent into sending something away. No rule here depends on the agent noticing that.

## Adding one

*AI settings*, *Servers for the agent*. On the web (HTTPS; plain HTTP only to this computer) or, on a desktop, a program that is started without a shell and with a clean environment. A program runs with the user's rights and outside of reframe's control, which the screen says.

Only the user adds a server, and only there. A project, a skill or an agent cannot, and a project that mentions one does nothing. The list is `servers.json` in the app's settings folder; what a sign-in hands out is kept where the keys are.

## What has to be allowed

1. **The tools.** The user sees each with its description and presses *Use these tools*. That pins them by a hash over name, description and arguments. A tool that changes is not used until the user has looked at it again.
2. **Every call.** The question shows the server, the tool and all of what is sent, up to 8,000 letters; more is refused, because nobody would read it. *Allow for this conversation* is there only for tools the user marked for it. What a server says about its tools, such as that they only read, counts for nothing.

In *Plan* mode, for helpers, and where nobody can answer, nothing goes out. A server can be switched off everywhere or in one project; the agent does not hear of it then.

## How the agent sees them

Two tools, whatever the servers offer, because the list of tools goes along with every request: `outside_tools` lists and searches them, `use_outside_tool` calls one. Their answers stand between the marks for [untrusted text](./agent-security.md#marks-around-untrusted-text) and are cut at 24,000 letters. Files are taken into the project like any other import if they are a picture, sound or video by their content, and are left out otherwise.

## Limits

128 tools for a server, 64 KB for the description of one, 20 seconds to connect, 120 seconds for a call, 1 MB of text and 50 MB of files in one answer. A server cannot ask the app for anything: no sampling, no folders, no questions to the user.
