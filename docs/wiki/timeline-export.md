# Timelines for Other Editors

> **Status: Implemented (cuts).** `crates/core/src/otio.rs`. OpenTimelineIO's own library reads the files in CI. **No editor is listed as supported**: that needs a person who opened a file in it, with version and date ([#122](https://github.com/skepjandi/reframe/issues/122)).

*More actions*, *Export the cut for another editor*, or `reframe timeline <project> <file.otio>`. Desktop only: the other editor reads the media where it is, in the project's folder.

**Why [OpenTimelineIO](https://opentimeline.io)**: an open format with a library that can check a file, read by several editors. An EDL knows one track and no nested timelines. FCPXML carries more (volume, position), but its definition belongs to one company and changes with its editor.

| In the project | In the file |
|---|---|
| Tracks, cuts, gaps | The same, from the bottom track up. Edges are rounded to the nearest frame, so neighbours still touch |
| Sound of a video | A copy of the clip on a sound track of its own, as other editors keep it |
| Constant speed, still frame | `LinearTimeWarp`, `FreezeFrame`. As in the format, the length of the clip is the one on the timeline |
| Reversed clip | A negative speed. How editors read the beginning of such a clip differs, so it is in the list of losses |
| Speed curve | Its average speed |
| Transition | A dissolve over the same frames, with its real name in the metadata |
| Compound clip | A nested stack |
| Hidden or muted track | A track that is switched off |
| Marker | A marker with the nearest of the format's colours |
| Text, graphic, sticker | A finished, transparent clip when the user wants that (*What goes along as finished videos*, `draw`). Otherwise an empty clip with a name, so that the place is not lost |
| Clip with effects, a new position and so on | The same with *Also clips with effects*; the sound stays the original. Clips with a transition are never drawn, because a transition needs pictures after the end |
| Position, opacity, volume, fades | Numbers below `metadata.reframe`. Editors ignore them |
| Everything else | Left out |

Whatever is left out or changed is listed after the export, with how often and where first (`Loss`).

## Finished clips

ProRes 4444 in MOV, transparent, at the size and rate of the canvas, in a new folder `<name> clips` beside the file. They are drawn first, and the timeline is written when all of them are there. A cancelled or failed export removes the folder and writes no timeline.

## Not there

- Reading timelines of other editors.
