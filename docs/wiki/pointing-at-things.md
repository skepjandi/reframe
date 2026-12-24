# Pointing at Things

> **Status: Implemented** ([#101](https://github.com/skepjandi/reframe/issues/101)), except dictation into the message. What is selected, the playhead and the user's own edits already go along with a message ([Chat and AI Settings](./chat-and-ai-settings.md)).

Pointing is quicker than describing.

## Naming things

`@` in a message offers clips (the selected ones first), notes, markers, media files and tracks; Tab takes the first. What goes into the message is a word like `@beach.mp4#12`. The number says which one is meant, so the text alone is enough, also when it was typed by hand or had to wait. The assistant adds what each number is and where (`crates/assistant/src/things.rs`), in numbers only: names were written by others, and a token carries at most 24 letters of one, without spaces.

*Ask the agent about this clip* in the clip's menu starts a message with the selected clips. Dragging over the ruler with Shift picks a part of the timeline, to ask about it or to write a note about it.

## Notes on the picture

The pencil under the player, or *Notes on the picture* in the project menu, puts the app into pointing: a tap is a point, a drag a box, Enter the whole picture. Then the user writes what should change there. Open notes are shown as numbers on the picture while their moment plays.

- They are part of the project (`Project.pins`, `crates/core/src/pin.rs`): saved, undone and redone like any edit. They are never drawn into a video, and templates leave them out.
- A note moves with the main-track clip under it, as a marker with *follow* does. When that clip is deleted it stays where it was, and the list says that what it was about is gone.
- An agent finds open notes in `get_project`, with their place written as `look` takes it, and marks one as done with the edit `answer_note`, saying what it did. The user can open it again. An agent cannot write or delete notes.
- *Ask the agent* puts the note into the user's own message, to read and change before it is sent.

A project can come from somebody else, and its notes with it. In `get_project` they stand between the marks for [untrusted text](./agent-security.md#marks-around-untrusted-text) like all other text of the project, so a note alone tells an agent nothing to do. It needs a message of the user.
