# AI Features

> **Status: Partially Implemented.** The offline classical, model-free subset is implemented in [`reframe-ai`](./ai-crate.md), and the optional `reframe smart` CLI wires beat/silence/scene analysis and clip stabilization, deflicker, reframe, colour-match and slow-motion operations through the project store. `reframe-render` consumes stored stabilization paths, deflicker gains and slow-motion interpolation flags through its shared preview/export graph. On-device neural inference for Whisper speech-to-text, Silero voice activity, U²-Net-P matting and opt-in RNNoise denoise plus the model store are implemented in [`reframe-neural`](./neural-crate.md); other model-backed workflows remain design work. Crate facts were read on crates.io on 2026-11-28. **Every model licence below is `[INFERENCE]` from memory; each one is read from its own repository or model card at adoption, and the result recorded in the PR.**

## Rules

1. **On-device by default.** Most of these features are usually cloud services metered by credits; we run them on the machine. No media leaves the device ([AGENTS.md](../../AGENTS.md#architecture-invariants) invariant 1).
2. **Permissive models only.** A model whose licence forbids commercial use, or requires attribution we cannot show, or is AGPL/GPL, is out, however good. The licence and source URL are stored in the model manifest and shown in the model manager.
3. **User-initiated, checksummed downloads.** Models are not in the installer except a small default set (store size limits). The model manager downloads one when the user first uses the feature, from a pinned URL with a pinned SHA-256, and says so before it starts. Offline use afterwards.
4. **One trait.** `ai` exposes each capability behind a trait (`Transcriber`, `Segmenter`, `Denoiser`, …) so a runtime or model can be replaced without touching the UI or `core`.
5. **Honest feasibility.** Each feature is marked desktop-only, phone-feasible or phone-with-small-model after measurement on the reference phone, not by assumption.
6. **Results are data.** A caption track, a tracking path or a cutout mask becomes ordinary project data through operations, undoable and editable.

## Runtime

| Option | Facts (read) | Role |
|--------|--------------|------|
| `ort` (ONNX Runtime bindings, pykeio) | 2.0.0-rc.15, MIT or Apache-2.0; 11M downloads in 90 days; updated 2026-10-19; **pre-release** | Default runtime: one model format, execution providers for Core ML (Apple), NNAPI/XNNPACK (Android), DirectML (Windows) `[INFERENCE]` |
| `tract` (Sonos) | 0.23.11, MIT or Apache-2.0; updated 2026-11-27 | Pure-Rust fallback for small models and for platforms where ONNX Runtime is awkward to link |
| `candle` (Hugging Face) | 0.11.1, MIT or Apache-2.0; updated 2026-10-31 | Alternative for transformer models |
| `whisper-rs` (whisper.cpp bindings) | 0.16.0, **Unlicense**; updated 2026-03-12; hosted on Codeberg | Speech to text; whisper.cpp is a separate C++ dependency |

**Decided in [`reframe-neural`](./neural-crate.md#runtime-decision-by-evidence):** `tract-onnx` for small ONNX models (it runs U²-Net-P but cannot load Silero's ONNX), `whisper-rs` for Whisper and Silero VAD (crate-scoped `cargo-deny` exceptions for the Unlicense, decision-log text drafted in that page), and `ort` **not** adopted until a model needs it; adopting it still needs a [decision-log](./roadmap.md#decision-log) exception with an exit plan (`tract`).

## Features

Candidates are starting points for the Phase 4 evaluation, not choices.

| Feature | Approach | Candidate models or methods (licences `[INFERENCE]`) | Phone | Phase |
|---------|----------|------------------------------------------------------|-------|-------|
| Auto captions | Voice-activity detection, then speech to text with word timestamps | whisper.cpp with Whisper weights (MIT); Silero VAD (MIT) | tiny/base, maybe small | 4 |
| Bilingual captions, translation | On-device machine translation | Opus-MT (CC-BY 4.0). **NLLB is non-commercial: out** | small pairs | 4 |
| Auto lyrics | Vocal isolation, then transcription with timing | Demucs or Open-Unmix (MIT), Whisper | desktop first | 4 |
| Text to speech | Local TTS | Piper (MIT engine; **each voice has its own licence**), Kokoro (Apache-2.0) | yes | 4 |
| Voice cloning | Only with a permissive model and an explicit consent flow | none chosen | no | 6 |
| Cutout<a id="cutout"></a> (people, objects, background removal) | Matting or segmentation producing a per-frame alpha | U²-Net (Apache-2.0), MODNet (Apache-2.0), BiRefNet (MIT), SAM 2 (Apache-2.0) for promptable objects. **RMBG 1.4/2.0 are non-commercial: out** | lightweight models | 4 |
| Noise reduction, enhance voice | Neural denoiser on the audio track | RNNoise (BSD-3), DeepFilterNet (MIT/Apache-2.0) | yes | 4 |
| Vocal isolation | Learned source separation (future; the existing partial mode is classical mid/side) | Demucs (MIT), Open-Unmix (MIT) | heavy; desktop first | 4 |
| Choosing a thing<a id="choosing-a-thing"></a> in a photo | Points or a frame say what; the answer becomes outlines, which make a layer or a mask | **SAM 2.1 tiny** (Apache-2.0) on `tract`, 78 MB in half precision. SAM 3 has terms of its own that nobody has reviewed; RMBG is not allowed. Implemented: [Stills](./stills.md#choosing-a-thing) |
| Taking a flat picture apart<a id="taking-apart"></a> | Read the text, find plain shapes, and close the gaps; the user confirms the words | **PP-OCRv6 small** (Apache-2.0) on `tract`, 31 MB. Implemented: [Stills](./stills.md#taking-apart) |
| Living photos<a id="living-photos"></a> | Find the subject of a photo, fill the gap behind it, and let a camera move both by different amounts | The cutout model that is installed for clips (U²-Net-P); the fill is `crates/session/src/photo.rs`. Without the model, or without a clear subject, the photo moves as one |
| Stabilization<a id="stabilization"></a> | Estimate camera motion (feature tracking), smooth the path, warp and crop | In-house on classical methods. **`vid.stab` is GPL: out**; OpenCV (Apache-2.0, `opencv` crate 0.102) is possible but heavy to ship on phones | yes | 4 |
| Motion and subject tracking (object) | Classical tracker on a user-selected region, producing transform keys for text or stickers | `crates/ai/src/track.rs`: pyramidal LK, RANSAC similarity and NCC drift check; no neural model | classical only | 4 |
| Auto reframe | Subject detection plus smoothed crop keyframes | Requires a detector; no detector is wired to the classical tracker | yes | 4 |
| Smooth slow motion (optical flow) | Frame interpolation | RIFE (MIT), FILM (Apache-2.0); classical optical flow as fallback | desktop first | 4 |
| Remove flicker | Temporal deflicker | Classical | yes | 4 |
| AI upscaler | Super-resolution | Real-ESRGAN (BSD-3) | desktop first | 4 |
| Beat sync, AutoCut | Onset and tempo detection, scene-change detection, speech cues, then proposed cuts | In-house signal processing. **aubio is GPL: out** | yes | 4 |
| Long video to shorts | Transcript plus scene segmentation, ranked candidate clips | Whisper plus heuristics | desktop first | 4 |
| Colour match | Statistical transfer | Classical | yes | 4 |
| Relight, retouch, body effects | Depend on normal/pose/face models | Only if a permissive model exists; otherwise dropped from the checklist and the row says so | — | 4+ |

## Generative<a id="generative"></a>

> **Status: Implemented** for pictures, voice-overs, music, sound effects and short videos. The models on the device were run for real on one Mac. No service got a real request yet: the tests use a fake one. Not built: script to video, avatars, imitated voices.

The panel *Generate*, beside *Media*, makes a file and puts it with the project's media. The built-in agent does the same with its tool `generate_media`. Nothing in the editor needs either, and nothing is set up at first.

| | On this device | With a service |
|---|---|---|
| Pictures | FLUX.2 klein 4B: 5.2 GB, needs 12 GB of memory | OpenRouter, Google Gemini, OpenAI, fal, own server |
| Voice-overs | Kokoro: 331 MB, seven voices, English only | OpenRouter, Google Gemini, ElevenLabs, fal, own server |
| Music | - | OpenRouter, Google Gemini, ElevenLabs, fal |
| Sound effects | - | OpenRouter, ElevenLabs, fal |
| Videos, 3 to 15 seconds | - | OpenRouter, Google Gemini, fal |

*Models and services* (in the panel and in *AI settings*) downloads and deletes the models and connects the services. Code: `crates/generate` ([Generate Crate](./generate-crate.md)), `crates/agent/src/generate/` (services), `crates/assistant/src/making/` (keys, costs, work in progress, the tool), `GeneratePanel.qml`, `GenerateSettings.qml`.

### Models on this device

They are downloaded like all other models ([Model manager](#model-manager)). A model of several files, such as Kokoro with its voices, is a `[[set]]` in `models.toml` and looks like one. One picture or voice-over is made at a time, because the models fill the memory. Nothing is sent and it costs nothing.

### Services<a id="services"></a>

The user has the account and pays the service. We have no server and no key.

- **What is sent** are the words and choices such as voice, shape and length, and pictures only as [below](#pictures-to-services). Never video, sound or anything else of the project. Keys are in the OS secure store and go only to their service. The chat and this share the key of the same service.
- **The price is shown before.** In the panel it is on the button. If it changed in the meantime, nothing is sent. Prices are estimates from the services' lists of 2026-12-26 (`catalogue.rs`), rounded up. Where a service says what it charged, that counts.
- **A limit for each project**, $2.00 until the user sets another.
- **Never sent twice by itself.** A request is written down before it goes out. If the app ends or the connection breaks in the middle, it counts as paid, the panel says so, and it is not repeated. Only asking whether a job is finished is tried again. A refusal counts as free only when the service certainly charged nothing.
- **What comes back** is a stranger's file: it has to be a picture, sound or video by its content and goes through the normal import. A file that was paid for and could not be taken in stays in `generated/` in the settings folder.
- **Your own server** is any that answers like OpenAI's at `/images/generations` or `/audio/speech`, for example LocalAI. Its address ends where those paths begin, often in `/v1`.

### Pictures to services<a id="pictures-to-services"></a>

To change a picture, a service has to get it. That is **off** until the user switches on *Pictures may be sent to services*, and then the question shows **the very pictures that leave**, each time, whoever wants to send them. There is no *always allow*. Without the switch these tasks are not offered. A model on the device comes first when it can do the same.

- Only what is seen of the picture goes, and to fill a part only that part with half its size around it, at least 64 pixels. It is made anew as a PNG file, so place, date and camera are not in it.
- The files in the question are the ones that are sent, byte for byte. They are deleted when the work is over.
- OpenAI is told not to keep the pictures for later changes (`store: false`).

| Task | In | Out | This device | Gemini | OpenAI | OpenRouter, fal, own server |
|---|---|---|---|---|---|---|
| `new` | words, size or shape, up to 6 pictures as examples | a picture of exactly that size | yes, up to 3 | yes | yes | only words |
| `cutout` | the same | one thing with nothing around it | with the cutout model | yes | yes | with the cutout model |
| `change` | a picture layer and words | the same picture, changed | yes | yes | yes | no |
| `fill` | a part of it, and words or nothing | only that part is new | yes | yes | yes | no |
| `extend` | how much on each side | more picture at the edges | yes | yes | yes | no |
| `split` | a picture layer | a layer for the background and one for each thing | *Take apart* and *Choose a thing* instead | yes | no | no |
| `enlarge` | a picture layer | twice as many pixels each way | no | yes | no | no |

Read in the services' documentation on 2026-12-27 and tested against a stand-in, not with a paid account.

**The layer stays what it is.** The answer is put into a copy of the layer's file, so place, size, crop, mask, colours and animation stay, and one undo brings the old picture back. Outside of the part that was asked for we put the old pixels back ourselves, with a soft edge inside of the part, whatever the service promises. An answer of another shape than the picture is refused. If the layer is gone or has another picture by then, the result is in the media.

**By hand:** with a picture chosen, *With a model* in the drawing panel (`RemakeTools.qml`) has the same tasks. A part to fill is marked with a frame, a line, a brush or by choosing a thing (`crates/session/src/remake/mark.rs`); the mark is not part of the project. *An empty box* among the pictures waits for one, and *Fit it to what is around it* sends the design around the box along.

**Choosing:** up to four answers to one wish share a number (`made.how.group`). They are all in the media, the first one in the layer. The strip in the panel shows the picture from before, the answers to the same wish, and what was made from the shown one. All of it is read from `made.how`, so it is there after a restart (`crates/session/src/remake/results.rs`). Going back from an extended picture gives the layer its old frame. *Generate* counts generated pictures that nothing uses and deletes them; those that a used picture was made from do not count.

**See-through** is looked at, not believed: if the edges of the picture are not empty, the cutout model on this device cuts the thing out, and the result says so. The thing is trimmed to its size.

**What it was made from** (task, size, seed, pictures, the marked part, what was added at the edges) is kept with the file, `made.how` in `project.json`. Code: `crates/session/src/remake/` (what is given, where the answer goes), `crates/agent/src/generate/pictures.rs` (tasks and sizes), `crates/assistant/src/making/pictures.rs` (the pictures on their way). A picture larger than what a service takes (about 2,700 pixels for Gemini, 1,500 for OpenAI) goes smaller and the new part is made larger again, so it is softer there.

Services retire models often. Then the request fails with *unknown model*, nothing is charged, and `catalogue.rs` needs a new entry.

### The agent

- It sees only what is set up, and prefers what is on the device.
- On the device, making something counts as an edit: no question in *Edit*, one in *Ask*, never in *Plan*.
- For a service it asks each time and shows the service, the model, all words, all pictures and the price. There is no *allow for this conversation*. Several things can be in one question (`more`), each of which can be left out.
- Agents from outside that are connected to the app get the same tool with the same question in the app. `reframe mcp` has no window to ask in and does not have it. A switch takes the services away from it.
- It cannot download a model, connect a service or change the limit.

### What is written down

The project notes who made a file, the model, the words, the time and the terms (`Asset.made`), and the media panel says *Generated*. The file is copied unchanged, so content credentials and watermarks of a service stay. They are not written on export.

## Dictation

The microphone in the agent's message field (`crates/session/src/dictation.rs`) records up to five minutes, writes them down with the installed speech model and puts the words at the cursor, to read and change before they are sent. Without a model it offers the download. The recording stays in memory and is dropped afterwards. An agent cannot switch the microphone on. Desktop only, because the phone builds cannot record yet.

## Model manager

> **Status: Implemented.** Downloads: `crates/session/src/downloads.rs`. Network: `crates/agent/src/model/file.rs`. Screens: `ModelSettings.qml`, `ModelOffer.qml` and the card in the chat. Not tried on a phone yet. The app does not know whether a connection is metered; on phones it says that mobile data may be used.

*On-device models* in the project menu lists each model: what it is for, size, licence, server, whether it is installed, and buttons to download, stop and delete. The manifest is a plain file in the repository (`crates/neural/models.toml`) with name, URL, SHA-256, size, licence and the feature it serves, reviewed in PRs.

How a download works:

1. `model_offer` says what is missing for a feature: which models, how large they are together, and from which servers. That is what the user is shown.
   A button that needs a missing model asks this first. After a yes and the download, what the user wanted runs by itself, if the same project is still open.
2. `download_models` wants the same facts back. When they are not what would happen now, it refuses and nothing is requested. No tool of the agent does this; only the user can. In the chat the tool call waits behind the same question (`Asked::Models` in `crates/tools/src/desk.rs`) and runs again after the install. `reframe mcp` on a folder has no network and says that the model is missing.
3. The session asks through a `Transport` that the app brings. It never follows a redirect by itself: every address, also the next one, has to be on the list of servers in the code ([Security](./security.md#network)).
4. The bytes are collected in `<file>.download.part` beside the models. A broken connection is taken up where it was, three times without progress at most. A stopped download keeps what it has, also over a restart.
5. Size and SHA-256 are checked before the file is renamed. What does not match is deleted, and an installed model stays as it was.

A `[[set]]` in the manifest is several files that only work together. The screens show it as one model with one size, its files are fetched one after the other, and it can say how much memory it needs. On a device with less it is listed without a download button.

Captions use *Whisper base* when it is installed, else *Whisper tiny*, which is the one that is offered. One model is downloaded at a time. There has to be room for the rest of the file and 64 MB more (on Windows the free space is not asked for; a full disk ends the download).
