# Footage Index

> **Status: Implemented (index and tools).** `crates/session/src/footage/`. The app works ahead of time as soon as an agent is set up and allowed to send. There is no view of the index for people. Not measured on a phone.

What is known about the media files of a project: what is said in them, their shots, and what can be measured in their sound. An agent needs this before it can choose footage, and working it out again in every conversation is slow and costs the user money. So it is worked out once, on the device, and stored with the project.

Nothing depends on the index. A project opens without it, and the folder can be deleted at any time.

## What is known

| Part | What | Made with |
|---|---|---|
| `Sound` | Integrated loudness, range, loudest moment, true peak; where somebody speaks; tempo and beats | `reframe-audio`, `reframe-ai` |
| `Picture` | Every shot: its times, the moment its picture shows, and what is wrong with it for at least half of its length (`black`, `dark`, `frozen` for a second or longer, `blurred`). A picture of 256 pixels for the first 2,000 shots. Beside the shots, every stretch with one of these flaws, with its own times (`Fault`): frozen for a second or longer, the others for 0.2 s | `SceneFinder` and `QualityMeter` in `reframe-ai` |
| `Transcript` | The language, and lines with the time of every word | The speech model, through the trait `SpeechEngine` |

The flaws are measured with cautious limits: a picture that is only dim, soft or calm has none. Blur is judged at 256 pixels, so a picture that is slightly out of focus passes.

A transcript belongs to the **file**. Captions are made from it in a second step (`transcribe` in the editor), so making them for a file that was read before takes no time.

## Files

`cache/index/<content>-<part>-<version>.json` in the project folder. `<content>` is the content id of the media file (`reframe_core::analysis::content_id`), so:

- a file that is replaced has no entry, and only its own is lost;
- the same file in a copy of the project is known already (*Save as* copies the folder);
- a transcript also names its model, and another model makes another one.

The version goes up when the values would come out different. Files are written as `.part` and renamed. They may come from somebody else with a shared project, so a file that does not parse, is out of order or is larger than 64 MB counts as missing, and nothing is read or written through a link.

## Work

One thread (`reframe-footage`) works on one part of one file at a time:

1. Read what is stored.
2. What somebody waits for. `FootageIndex::ask` gives an `Ask`; `Ask::wait` blocks a worker thread, never the interface. Dropping it takes the wish back.
3. With `set_index_ahead(true)`, which the assistant sets once an agent is ready: everything else, sound first, then pictures, then speech when its model is installed. This rests while the editor plays, records, imports, exports or runs another tool, and while a phone is warm or saves power (`EditorState::set_strain`). A phone leaves speech out here: writing it down takes by far the most power, so it happens when something asks for it.

Work that is stopped goes on where it was: a transcript is stored after every ten minutes of sound, shots after every five minutes of footage. A file is held in memory only in pieces: a minute of sound for speech and beats, ten for the transcript, about 600 small pictures' features for shots.

## Tools

| Tool | From the index |
|---|---|
| `get_transcript` | The words of a file, or what is heard on the timeline: through trim, speed, reverse and compound clips, without muted clips and tracks. `words_cut_off` are words that a cut goes through. Captions are another thing: `captions: true` |
| `find_media` | Searches spoken words and gives the exact time from the first to the last of them |
| `look` with `per_shot` | One picture of every shot, with its times and flaws |
| `listen` to a whole file | Loudness, speech, pauses and beats |

`Project::heard_words` in `reframe-core` places words with the same arithmetic that places captions. A word that a cut goes through belongs to the clip that plays its middle.

**Models that take video can watch.** `watch` sends up to 30 seconds with sound, drawn by the export at 480 pixels and at most 24 frames a second. It is offered only when the model takes video and the user switched on *Also send short parts of videos*. Other programs over MCP and `reframe agent run` do not get it.

**What a look costs is bounded.** An answer holds at most 36 pictures (12 at high detail) on one sheet, no longer than 1,568 pixels on a side, however long the video is. Up to four come as single pictures of 768 pixels. `area` enlarges a part of the picture instead of sending a larger one. `grid` draws lines at round pixels of the video, with their numbers, for placing something exactly. A look at the timeline is drawn by the renderer of the export.

## Not there

- Who speaks, and searching for what is in a picture. Each needs a model with a permissive licence.
