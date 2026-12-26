# Edit Checks

> **Status: Implemented (checks, numbers, panel, tool and command).** `crates/session/src/check/`. There is no reviewer yet ([#100](https://github.com/skepjandi/reframe/issues/100)). The limits were chosen by reasoning and generated test videos, not measured on real edits.

Agents say that an edit is good when it is not, and people miss a black frame at 0:47. The checks look for what can be measured. They run on the device, cost nothing, need no provider and change nothing.

- A person: *Check the edit* in the project menu, or the button under each answer of the agent. Picking a finding goes there.
- An agent: the tool `check_edit`.
- A script: `reframe check <folder>`, with `--json`, `--duration`, `--shape` and `--loudness`. It fails when it found an error.

## Findings

Each has a stable code, a weight, a place on the timeline, the clips it is about, and a hint what usually helps.

| Code | Weight | When |
|---|---|---|
| `missing_media` | error | A file is gone or cannot be read, also inside of compound clips |
| `gap` | error | No picture for a frame or longer, or the sound goes on after the picture |
| `clipped_audio` | error | The clips together are more than 1 dB above full scale, before the limiter of the mix rounds them off |
| `text_cut_off` | error | A title runs over the edge of the canvas, also a text inside of a graphic, and also where a camera move takes it |
| `black_picture` | warning | 0.2 s of black footage or more |
| `frozen_picture` | warning | Footage that stands still for a second or more, only that part of the shot. The picture that stays when a clip is longer than its file counts too, and the message says where the file is over. Freeze frames are wanted and do not count |
| `flash_frame` | warning | A clip shorter than 0.1 s that stands alone, or a clip that begins or ends with less than 0.1 s of another shot |
| `cut_word` | warning | A cut takes 60 ms or more of a word. Where the next clip goes on with the same recording, nothing is lost |
| `music_over_speech` | warning | Music without ducking is less than 10 LU quieter than the voice it plays with |
| `loudness_off_target` | warning | More than 1.5 LU from the loudness that was asked for |
| `text_outside_safe_area` | warning | A title is closer to the edge than 5% |
| `text_too_small` | warning | Letters below 2.2% of the shorter side (24 pixels in 1080p) |
| `text_too_brief` | warning | Shorter than it takes to read once at 24 letters a second; a title at least 0.6 s |
| `text_overlap` | warning | A title and another text cover one another |
| `text_low_contrast` | warning | More than half of what is behind the letters has a contrast below 2:1, and there is no outline, box or shadow |
| `captions_overlap` | warning | Two captions of one lane show at once |
| `leaves_picture` | warning | A part of a graphic moves out of the picture between its entrance and its exit |
| `parts_collide` | warning | Two texts of a graphic that rest apart cover one another on their way |
| `too_much_at_once` | warning | More than five parts of a graphic begin to move within 0.15 s |
| `wrong_length`, `wrong_shape`, `wrong_frame_rate` | warning | Not what was asked for. Length and shape come from the project's brief when nothing else was said |
| `dark_picture`, `blurred_picture` | note | A second or more |
| `ends_elsewhere` | note | A part has keyframes for its position and none of them is where it was placed |
| `almost_together` | note | Two parts begin one or two frames apart, and it is no row of equal steps |
| `stops_dead` | note | Something slides, grows or turns at an even speed and halts |
| `repeated_footage` | note | Half a second or more of the same recording is shown twice, one after the other |

A list full of false alarms is not read, so the limits are cautious, and at most 20 findings of a kind are told.

Texts inside of graphics are checked like titles, each at the moment and place where it rests (`reframe_render::node_places`). Movement is measured from the same places, at up to 150 moments of a graphic, and not judged by a model. Movement that follows a sound is not looked at.

## A design

A still has no time, so its layers are looked over instead: *Check the design* in the project menu while one is open, `check_edit` with `still`, or `reframe check <folder> --still <number>` (`check/design.rs`). Picking a finding selects the layer. Texts are checked as above, and:

| Code | Weight | When |
|---|---|---|
| `text_on_busy_part` | warning | A fifth of what is behind the letters is edges, and there is no outline, box or shadow |
| `layer_unseen` | warning | The picture is the same without the layer: covered, empty or outside |
| `picture_enlarged` | warning | A picture is shown more than 1.5 times larger than its pixels |
| `cutout_fringe` | warning | Four tenths of the soft edge of a cut-out picture are much brighter or darker than what is inside of it |
| `nearly_aligned` | note | Two layers begin, end or have their middle 0.15% to 1.2% of the shorter side apart. Text counts only on the side it is set to |
| `uneven_margins` | note | The room on two opposite sides is less than 12% and differs by more than a third |
| `too_many_fonts` | note | More than two fonts, or more than four sizes |

The first 80 layers are looked at one by one, on a picture with 480 pixels on its longer side. The limits were tried on the solutions and mistakes in `evals/design`, not on real designs.

## Numbers

Cuts and cuts per minute, also over time; the longest and the middle time without a cut; the first cut and the first words; the share of speech and of silence; the share of cuts on a beat, going by the music clips themselves, because a voice hides the beats of a mix; how many files and shots are seen. Cuts inside of the footage count like those of the timeline, and what a clip on top hides does not.

They are no verdict. What is right depends on the video, so they are given beside those of a `reference` video when there is one.

## What an agent really did

Under each turn the chat says what was recorded, not what the agent claims (`Facts` in `crates/assistant/src/chat.rs`): how many changes there were; whether it checked the result after the last one and what that found, only looked at it, or did neither; and which steps of its plan are open. A look before the last change does not count.

## What is not checked

The report says so itself (`not_checked`): the inside of compound clips, words when the speech model is not installed, files that could not be read, and the contrast of some titles when there are more than 24.

The first check of a project reads all footage that is used ([Footage Index](./footage-index.md)); later ones are quick, apart from the mix, which is always listened to as a whole.
