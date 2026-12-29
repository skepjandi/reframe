# Security

> **Status: Design, with the first rules implemented in `reframe-core`.** The size limits, id rules and asset-path rules in [Project Format](./project-format.md#validation-rules-projectvalidate) are enforced and tested. Everything else here is the model new code must meet. Report problems privately ([SECURITY.md](../../SECURITY.md)).

## What an attacker can reach

reframe has no server and no account, so the attack surface is **files the user opens** and the **few network requests the user starts**. Video editors parse some of the most complex, hostile-by-accident formats in existence.

| Asset | Why it matters |
|-------|----------------|
| The user's footage and exports | Private; never uploaded by the app |
| The user's filesystem | A project or a template must not read or write outside its folder |
| The user's keys for services that generate media | Stored only in the OS secure store |
| The app's own integrity | Updates, model files and bundled FFmpeg must be the files we pinned |

## Trust boundaries

| Input | Trust | Rule |
|-------|-------|------|
| Media files (video, audio, image, fonts, LUTs, subtitle files) | **Untrusted** | Parsed by FFmpeg, image and font libraries behind size and time limits, ideally out of process on desktop (a decoder crash must not lose the project); fuzzed; a failed probe reports the file, never crashes |
| `project.json` and template files | **Untrusted** | `Project::from_json`: size cap, schema, id and bounds validation, asset paths confined to `media/`; no scripts, no expressions, no command or URL execution; documents are data |
| Effect, transition and filter packs | **Untrusted** | Data plus WGSL shaders from a pinned schema; shaders are validated by the GPU compiler, run with no access to anything but their inputs; no native code. A pack format with code is a separate, sandboxed, user-approved design with its own wiki page (Phase 6) |
| Model files | **Untrusted until checked** | Downloaded only on user action, SHA-256 pinned in a repository manifest, refused on mismatch; a model runs only inside the ONNX or whisper runtime |
| Network responses (updates, model downloads, optional asset sources) | **Untrusted** | TLS with the OS trust store; hash or signature checked before use |
| Skills | **Untrusted** until the user read them | Text within limits, links not followed, scripts never run. A project's skill is trusted by its exact content ([Agent Skills](./agent-skills.md)) |
| What an agent asks for | **Untrusted** | Only through `Policy` in `crates/tools`: tools without paths or network, permissions by effect, everything undoable. Threat model: [Agent Security](./agent-security.md) |
| Operations from the UI and CLI | Trusted caller, validated anyway | `core` validates every operation regardless of source |

## Project and media files

- **Path confinement.** Asset paths are `media/…`, relative, forward slashes, no empty, `.` or `..` parts, no NUL, no backslash, no drive letters or absolute paths. Checked at load, tested. Imports clone or copy into `media/` through the app, never by trusting a path in a file.
- **Symlinks** inside the project folder are not followed out of it when reading or writing assets (to be enforced and tested with the file layer).
- **Limits.** Project file 16 MiB; canvas 16 to 8192 per side; 64 tracks; name 200 characters; clip counts, keyframe counts, text length and effect parameter ranges get limits when those features land. Decoders get frame-size and memory ceilings.
- **Decompression and parser bombs.** Probe before decode; refuse absurd dimensions, durations and stream counts; cap subtitle file size and cue count.
- **Atomic writes.** `*.part` then rename; a crash leaves the previous file intact.
- **Never execute.** Nothing from a project, template, pack or media file is run as code, interpreted as a command or fetched as a URL.
- **HTML pages are data.** A page may contain only what `reframe-html` knows: no scripts, no addresses but the pictures of the project, limits on everything that costs time. It is checked wherever a page comes in ([HTML Pages](./html-pages.md)). The engine that draws them has neither a script engine nor a network crate in its tree (tested), gets only the pictures and fonts it is given, runs in a thread of its own, and is stopped when a frame costs too much. When it runs out of stack or memory the app still ends.
- **HTML files from elsewhere** are read by `html5ever`, written anew and then checked like every page. Pictures and styles come only from the folder of the file or from the same ZIP file: links that lead out are refused, what is unpacked is counted (200 MB, 2,000 files), and nothing is loaded from an address.

## Network

Local-first ([AGENTS.md](../../AGENTS.md#architecture-invariants) invariant 1). The only network destinations are:

| Destination | When | Notes |
|-------------|------|-------|
| Model downloads | The user was shown the models, their size and the server, and pressed download | HTTPS GET of the pinned address in `crates/neural/models.toml` at `huggingface.co` or `github.com`, and where those point to: `*.hf.co`, `release-assets.githubusercontent.com`, `objects.githubusercontent.com`. Any other host is refused. Size and SHA-256 are pinned; nothing is sent but the request. The user can instead place the file by hand ([AI Features](./ai-features.md#model-manager)) |
| A model provider for the built-in agent | Only after the user entered an address and, where needed, their own key; agreed to what is sent to that address; then on each message to the agent, for the list of models, and for signing in ([Chat and AI Settings](./chat-and-ai-settings.md)) | The conversation, and pictures or clips the agent looks at, go from this device straight to that provider. HTTPS with the OS trust store (on Android the system's certificate files), or plain HTTP to this computer or the local network; no redirects; the key goes only to that address and never into an error or a log ([Agent Crate](./agent-crate.md)) |
| Signing in to ChatGPT | The user chose *ChatGPT plan* and pressed *Continue with ChatGPT*, or ran `reframe agent login --service chat_gpt`; then to renew the token, about once an hour of use, and to sign out | HTTPS to `auth.openai.com`: the code exchange, renewing, revoking and the public keys that check the signed identity. A random name of this installation, made for this alone, goes with the sign-in, because OpenAI asks for one. Requests to the model go to `api.openai.com` under the row above. Incoming: `127.0.0.1` only, for one answer with the right secret, 15 minutes at most |
| Update channel (Windows and Linux builds only) | User opens **Check for updates**, or turned on the check at start-up (off by default, at most once a day) | HTTPS GET of `api.github.com/repos/skepjandi/reframe/releases/latest`, then of `SHA256SUMS.txt`, its signature and the package under `github.com/skepjandi/reframe/releases/download/` (redirected to GitHub's CDN). TLS with the OS trust store; the checksum file must carry an Ed25519 signature for that version by a key compiled into the app, and the package must match it; nothing is sent but the request ([Update Crate](./update-crate.md#trust)). Store builds have no updater |
| Servers of tools the user added for the agent | After the user added one and looked at its tools; then for each call the user allows, and for signing in ([Servers for the Agent](./servers-for-the-agent.md)) | HTTPS to the address the user gave, or plain HTTP to this computer. What is sent is shown whole before. A token goes only to that server. A program on this computer reaches what it wants; that is up to the program |
| An address the user pasted to import a skill | The user pastes it and presses import | One HTTPS GET of at most 64 KB, no redirects, nothing is sent but the request. A page of a file on `github.com` is read from `raw.githubusercontent.com`. The text is shown whole before it is saved ([Agent Skills](./agent-skills.md)). |
| Newer versions of the [skills by others](./agent-skills.md#skills-by-others) | The user presses **Look for newer versions**, or turned on the switch for it (off by default, at most once a day at start-up) | One HTTPS GET of `raw.githubusercontent.com/skepjandi/reframe/main/crates/skills/community.json`, at most 4 MB, no redirects, nothing is sent but the request. Never from the authors' own repositories: a person has read what is on `main`. Texts only, checked whole before use. It is not signed as an update of the app is: it can mislead the agent but not run anything, and the agent is limited as if it were misled ([Agent Security](./agent-security.md)) |
| A service that generates media | The user connected it with their own key; then for each file, after the words and the price were shown (a press on the button, or a yes to the agent's question) | HTTPS to `generativelanguage.googleapis.com`, `openrouter.ai`, `api.openai.com`, `api.elevenlabs.io` or `queue.fal.run`. The words and choices such as voice and shape. Pictures of the user only after they switched on *Pictures may be sent to services* (off at first), and each time after a question that shows the very files; without the place, date and camera ([Pictures to services](./ai-features.md#pictures-to-services)). Never video or sound, nothing else of the project. The key goes only there. A file made by fal is fetched from `*.fal.media` without the key, at most 200 MB, and each redirect is checked again ([AI Features](./ai-features.md#services)) |
| The user's own server for generated media | The user entered its address; then as above, without a price | HTTPS, or plain HTTP to this computer or the local network. The words, and the key if one was given |
| Sources the user chose (optional asset libraries) | User action, destination shown first | Phase 6; needs this page updated first |
| Nothing: `reframe mcp` and the app's local server | A program on this computer connects to reframe, after the user set it up | Incoming, `127.0.0.1` only, token, no web pages ([Connect an Agent](./connect-an-agent.md)). What that program sends to its own provider is up to that program |
| Nothing from reframe itself: an agent the user already has | The user chose it for the chat and sends a message | reframe starts that program and hands it the message and a way to its tools. The program sends them, and what the tools answer, to its own provider ([Agents You Already Have](./outside-agents.md)) |
| Nothing: signing in to OpenRouter | While the user signs in in the browser | Incoming, `127.0.0.1` only, for one answer with the right secret, 15 minutes at most |
| The OS share sheet / file manager | User action | Not a network call by us |

No analytics, crash reporting, identifiers, advertising SDKs or telemetry, on any platform, including mobile. No account system. The OS may collect its own crash data under the user's OS settings; we add none.

## Mobile specifics

- **Permissions are asked at the moment of use**, with a sentence saying why: photo library, microphone, camera, screen recording, notifications for export progress.
- **Linked media is not offered.** A project can only name files in its own `media/` folder. A link to an original elsewhere would have to be the user's choice on this device, kept outside the project file, because a project from someone else must never be able to point at the user's files. The reason to want it was disk space: on APFS, Btrfs and XFS an import is now a clone that takes no space and no time. Should linking be built for other disks, the list of links belongs in the app's settings, keyed by project and asset, and a project file still cannot ask for one.
- Imported media is copied by the platform's picker into the app's temporary folder and moved from there into the project; no broad storage permission. The phone Import sheet uses `PHPickerViewController` on iOS and the system photo picker (`ACTION_PICK_IMAGES`, or `ACTION_GET_CONTENT` before Android 13) and `ACTION_OPEN_DOCUMENT` on Android: all run outside the app, so no photo-library or storage permission or usage string is declared. Each chosen item is copied into the app's temporary directory (`reframe-imports/`, cleared at the next pick) and then goes through `import_media`, so it is validated like any file.
- On Android another app can share media with reframe (`ShareActivity`). It is asked for only after the user chose what to do with it: nothing is copied before that, only `content:` addresses that are not reframe's own are taken, at most 100, and the files go through the same import as every other.
- Project folders live in the app's sandbox or a user-chosen location; sharing is through the OS share sheet.

## Supply chain

- Lockfiles committed; exact versions for pre-1.0 and FFI-heavy dependencies; `cargo deny` for advisories, licenses and sources; Dependabot for Actions and Cargo ([Dependencies](./dependencies.md)).
- FFmpeg and models come from pinned manifests with checksums; `cargo xtask` verifies them.
- No GPL code, which also keeps the app redistributable; the licence guard in CI is a Phase 0 item.

## Checklist for a change that touches files or the network

1. What new bytes can reach a parser, and who wrote them?
2. What are the size, count and time limits?
3. Can any path in the data point outside the project folder?
4. Is anything in the data ever interpreted as code?
5. Does a new network destination appear? If so, this page changes first.
