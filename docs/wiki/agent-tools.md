# Agent Tools

> **Generated** by `UPDATE_REFERENCE=1 cargo test -p reframe-tools --test catalogue`. Do not edit.

What an agent can do in an open project, the same in the chat, over MCP and on the command line. How it is built: [Agent Crate](agent-crate.md).

## `get_project`

The project at a glance: size, length, tracks, and every clip with its number and times. Times are seconds of the timeline; every tool also takes "1:02.5", frames ("375f") and timecode ("00:01:02:15"). Start here, and again when an edit is refused as stale.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `from` | string, optional | Only clips that show in this part |
| `skip` | integer, optional | Clips to leave out; `next` of the last answer |
| `to` | string, optional |  |

## `get_clips`

Everything about some clips: every property that `set` can change, effects, keyframes, transitions, links, and which part of the media file they show.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `clips` | list of number or text |  |

## `find_media`

The files that can be used, by name, kind or words spoken in them. The times of spoken words are ready to cut with.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `kind` | `video`, `image`, `audio`, `lut`, `font`, optional |  |
| `query` | string, optional | Words in the file name or spoken in it, in this order |
| `skip` | integer, optional |  |

## `get_transcript`

What is said, with times: on the timeline as it is cut, or in one media file in its own time. `words_cut_off` are words that a cut goes through. Speech is written down the first time it is asked for, which takes a while.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `captions` | boolean, optional | The captions on the picture with their numbers, instead of what is said |
| `from` | string, optional |  |
| `media` | number or text, optional | What is said in this file, in its own time. Without it, what is heard on the timeline |
| `skip` | integer, optional |  |
| `to` | string, optional |  |
| `words` | boolean, optional | The time of every single word |

## `list_catalog`

The exact names of what the editor has: effects with their parameters, filters, transitions, animations, text presets, fonts, properties and more. Never guess a name.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `of` | `properties`, `effects`, `filters`, `transitions`, `animations`, `graphic_properties`, `still_purposes`, `camera_moves`, `text_presets`, `text_animations`, `fonts`, `voices`, `adjustments`, `blend_modes`, `mask_shapes`, `hsl_ranges`, `speed_curves`, `aspect_presets`, `brand_kits`, `templates`, `library`, `caption_formats`, `export_presets` |  |
| `search` | string, optional | For `library`: words such as "arrow" |
| `skip` | integer, optional |  |

## `look`

See pictures of the timeline, as they will be exported, or of a media file. Up to 4 moments come as single pictures, more as one sheet with the time above each. For footage you do not know, begin with `per_shot`.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `area` | object, optional | Look closer at a part of the picture |
| `at` | list of string, optional | Exactly these moments |
| `count` | integer, optional |  |
| `detail` | `low`, `normal`, `high`, optional | How large the pictures are. More detail costs more |
| `from` | string, optional | Or `count` moments spread over this part (12 without a number, 36 at most) |
| `grid` | boolean, optional | Lines with the pixels of the video, to place something exactly |
| `language` | string, optional |  |
| `layer` | string, optional | Only this part of the `still` |
| `media` | number or text, optional | See this file in its own time. Without it, the timeline |
| `outlines` | boolean, optional | Boxes around the parts of the `still`, with their numbers |
| `per_shot` | boolean, optional | Or one picture of every shot in this part, with its times and what is wrong with it: black, dark, frozen, blurred. On the timeline, one of every clip |
| `still` | number or text, optional | See a still, or a graphic of the timeline by itself, by its clip |
| `to` | string, optional |  |

## `watch`

Watch up to 30 seconds move, with sound, of the timeline or of a media file. For what still pictures cannot show: whether a movement is smooth, a cut falls on the beat, an animation looks right. It costs more than `look`, so find the place first.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `from` | string |  |
| `media` | number or text, optional | Watch this file in its own time. Without it, the timeline |
| `to` | string | At most 30 seconds later |

## `listen`

Measure the sound of the timeline or of a media file: loudness, where there is speech and where not, and the beats of music.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `from` | string, optional |  |
| `media` | number or text, optional | Hear this file in its own time. Without it, the mix of the timeline |
| `silence` | number, optional | Shortest silence worth telling, in seconds; 0.5 without it |
| `to` | string, optional |  |

## `check_edit`

Look for mistakes that can be measured: gaps, black or frozen pictures, flashes, words cut through, distorted sound, music over speech, text that is too small, short, cut off or hard to see, wrong length or shape. Also numbers about pace. With `still`, the layers of a design. Use it before you say that you are done.

Effect: read.

| Argument | Kind | About |
|---|---|---|
| `aspect` | string, optional | The shape it should have, such as `9:16`, if not the one of the brief |
| `duration` | string, optional | How long it should be; the brief's without it |
| `fps` | number, optional |  |
| `loudness` | number, optional | The loudness it should have in LUFS, such as -14 |
| `reference` | number or text, optional | A video to compare the pace with; the brief's without it |
| `still` | number or text, optional | Of a still, to check its layers |

## `apply_edits`

Change the project. All edits happen in order or none does, and together they are one undo step. Clips are named by their numbers; `as` gives something new a name that later edits of the same batch use as `$name`. Where the main track closes gaps, a cut moves what comes after it: give times as they are at that point of the batch, or work from the end.

Effect: edit.

| Argument | Kind | About |
|---|---|---|
| `base_revision` | integer | `revision` of the last answer that described the project |
| `dry_run` | boolean, optional | Only tell what would happen |
| `edits` | list of object | Carried out in order, all or none |
| `label` | string | What this step does, in a few words; the user sees it in the undo menu |

`edits`, by `do`:

| `do` | With | About |
|---|---|---|
| `add_media` | `as`?, `at`?, `from`?, `layer`?, `media`, `to`?, `track`? | Place a media file. Without `at` it goes to the end of the main track, sounds to the start |
| `add_text` | `as`?, `at`, `changes`?, `duration`?, `preset`?, `text`, `track`? | Text on top of the picture |
| `add_chart` | `as`?, `at`, `data`, `duration`?, `kind`, `source`?, `title`? | A chart that keeps its numbers. `data` is a table as CSV: names of the series in the first row, labels in the first column |
| `set_chart` | `clip`, `data`?, `horizontal`?, `kind`?, `source`?, `stacked`?, `title`?, `values`? | Changes a chart |
| `add_template` | `as`?, `at`, `duration`?, `template`, `values`? | A finished graphic (`list_catalog` templates). `values` sets its controls; points of a list are an array. For a control marked `fact` use what the user or the project says, or ask |
| `set_controls` | `clip`, `values` | Changes controls of a graphic (`get_clips` shows them) |
| `add_sticker` | `as`?, `at`, `duration`?, `media`, `track`? | An image or video as a sticker |
| `add_from_library` | `as`?, `at`, `colors`?, `key` | Something of `list_catalog` library, by its `key`. A background goes to the end of the main track |
| `remove_range` | `from`, `to` | Cut away a part of the whole timeline and close the gap |
| `split` | `as`?, `at`, `clip` | Cut a clip in two; `as` names the later part |
| `trim` | `alone`?, `clip`, `end`?, `ripple`?, `start`? | Shorten or lengthen a clip: its first and last moment, in timeline time |
| `delete` | `alone`?, `clips`, `ripple`? | `ripple` closes the gap (always so on a magnetic main track) |
| `move` | `alone`?, `clip`, `to`, `track`? |  |
| `move_by` | `alone`?, `by`, `clips` | Move several clips by the same time, back with `-1.5` |
| `duplicate` | `as`?, `at`?, `clip`, `track`? | Copy a clip, right behind it without `at` |
| `freeze` | `as`?, `at`, `clip`, `duration` | Hold the picture at a moment for a while |
| `set` | `changes`, `clips` | Set properties; `get_clips` shows every property a clip has |
| `keyframes` | `clip`, `keys`, `property` | Move a property over time. Replaces the keys it had |
| `remove_keyframes` | `clip`, `property` | Stop a property from moving |
| `filter` | `clips`, `filter`?, `intensity`? | Leave `filter` out to remove it |
| `lut` | `clip`, `media`? | Colour table from a .cube file of the project; leave `media` out to remove it |
| `curves` | `blue`?, `clip`, `green`?, `master`?, `red`? | Tone curves from x 0 to 1; a curve left out is straight |
| `hsl` | `clip`, `hue`?, `luminance`?, `range`, `saturation`? | Change one range of colours (`list_catalog` hsl_ranges) |
| `add_effect` | `as`?, `clip`, `effect`, `params`? |  |
| `remove_effect` | `clip`, `effect` |  |
| `move_effect` | `clip`, `effect`, `index` | Effects apply in order, 0 first |
| `transition` | `clip`, `duration`?, `side`, `transition`? | Between a clip and its neighbour; leave `transition` out to remove it |
| `animation` | `animation`?, `clip`, `duration`?, `slot` | Leave `animation` out to remove it |
| `camera_move` | `clip`, `from`?, `preset`?, `still_text`?, `to`? | Over the whole clip; leave `preset` out to remove it. `travel` goes `from` a node of a graphic `to` another; a missing one is the whole picture |
| `device` | `clip`, `model`? | Show a clip on the screen of a `phone`, `phone_punch_hole`, `tablet`, `laptop` or `monitor`; then set `device.*` |
| `mask` | `clip`, `shape`? | Then set `mask.*`; leave `shape` out to remove it |
| `chroma_key` | `clip`, `color`?, `intensity`?, `shadow`? | Make a colour see-through; leave `color` out to remove it |
| `cutout` | `clip`, `on` | Cut out the person |
| `smooth_slow_motion` | `clip` | Half speed with invented pictures in between |
| `extract_audio` | `as`?, `clip` | Move the sound of a video to a clip of its own |
| `add_track` | `as`?, `index`?, `kind` |  |
| `remove_track` | `track` |  |
| `move_track` | `index`, `track` |  |
| `set_track` | `hidden`?, `locked`?, `muted`?, `solo`?, `track` |  |
| `link` | `clips` | Keep clips in sync, such as a video and its sound |
| `unlink` | `clips` |  |
| `sync_link` | `clip` | Bring a linked clip that slipped back in sync |
| `group` | `clips`, `name`? | Move and select clips together |
| `ungroup` | `clip` |  |
| `make_compound` | `as`?, `clips` | Put clips into one clip |
| `open_compound` | `clip` |  |
| `follow` | `item`, `on` | Whether a clip or marker stays with the main clip under it |
| `add_marker` | `as`?, `at`, `color`?, `label`? |  |
| `move_marker` | `marker`, `to` |  |
| `remove_markers` | `markers` |  |
| `answer_note` | `answer`, `note` | Marks a note of the user as done |
| `add_caption` | `as`?, `from`, `lane`?, `language`?, `text`, `to` |  |
| `import_captions` | `format`, `lane`?, `language`?, `replace`?, `text` | Many captions at once, as the text of an SRT, VTT, ASS or LRC file |
| `set_caption` | `caption`, `from`?, `text`?, `to`? |  |
| `split_caption` | `at`, `caption` |  |
| `join_caption` | `caption` | Join a caption with the next one |
| `remove_captions` | `captions` |  |
| `remove_all_captions` |  |  |
| `style_captions` | `captions`?, `changes` | Without `captions`, all of them. Properties: font_family, size, color, outline_color, highlight_color, bold, italic, underline, align |
| `attach_captions` |  | Let captions that are fixed to the timeline move with the clips that are heard |
| `rename` | `name` |  |
| `canvas` | `aspect`?, `fps`?, `height`?, `width`? | Size in pixels and pictures per second. Or `aspect` from `list_catalog` aspect_presets |
| `background` | `blur`?, `color`?, `media`? | Behind everything: a colour, an image file, or the main track enlarged and blurred (0 to 100) |
| `magnet` | `on` | Whether the main track closes its gaps by itself |
| `script` | `text` | What the teleprompter shows |
| `brief` | `aspect`?, `audience`?, `length`?, `must_avoid`?, `must_include`?, `platform`?, `purpose`?, `reference`?, `tone`? | What the video is for, as you understood the user. What they set (`by_user`) stays; an empty text or list or 0 clears a part. `aspect` from `list_catalog` aspect_presets |
| `still` | `as`?, `at`?, `clip`?, `height`?, `like`?, `name`?, `purpose`?, `set`?, `slices`?, `template`?, `title`?, `width`? | A thumbnail, cover or store screenshot: a graphic that is not in the video. Without `clip` a new one, like another, from a template or with the video `at` a moment; then `edit_graphic` |
| `translate_still` | `clip`, `language`, `words` | All its texts in another language; none remove it |
| `remove_still` | `clip` |  |
| `brand_kit` | `kit` | One of `list_catalog` brand_kits; what has a role follows. Only when asked for |

## `edit_graphic`

Draw and animate titles, shapes, diagrams and whole designs: write SVG, then change parts by their ids. Name each for what it is. Pictures of the project go in as `<image href="media:12" …>`. The answer lists the parts from the bottom to the top; `get_clips` gives a graphic back as SVG. Then `look` and `check_edit`.

Effect: edit.

| Argument | Kind | About |
|---|---|---|
| `at` | string, optional |  |
| `base_revision` | integer |  |
| `clip` | number or text, optional | A graphic, title or sticker to change; else a new one, from `svg` or empty |
| `duration` | string, optional |  |
| `edits` | list of object, optional |  |
| `label` | string | A few words for the user |
| `svg` | string, optional | A `viewBox` like the video covers it, another stands in the middle; over a graphic it has to be the same. An `id` is the name of a part |

`edits`, by `do`:

| `do` | With | About |
|---|---|---|
| `set` | `changes`, `node` | x, y, scale, rotation, opacity, fill, stroke, text, font_size, hand and more: `list_catalog` graphic_properties |
| `animate` | `after`?, `d`?, `delay`?, `duration`?, `each`?, `ease`?, `node`?, `over`?, `preset`, `strength`?, `when` | Another one for the same `when` replaces it. Without `node` the whole graphic |
| `still` | `node`?, `when`? | Takes movement away |
| `order` | `above`?, `below`?, `node` | Puts it next to another part, into its group if it has one |
| `remove` | `node` |  |
| `place` | `height`?, `media`, `name`?, `width`?, `x`?, `y`? | A picture, by its number from `find_media`, as a part on top; without a size in the middle |
| `replace` | `media`, `node` | Another picture in the same part; all else stays |
| `group` | `name`?, `nodes` |  |
| `ungroup` | `node` |  |
| `duplicate` | `name`?, `node` | Right over the first one |
| `mask` | `bright`?, `by`?, `invert`?, `node` | Shows `node` only where `by` is, or where that is bright; without `by` all of it |
| `align` | `nodes`, `to` | Lines parts up, one with the whole graphic, or makes their gaps equal |
| `mark` | `color`?, `first_word`?, `last_word`?, `name`?, `on`, `shape`, `width`? | Marks a part, or words of a text, by hand; it goes along |
| `particles` | `colors`?, `count`?, `look`, `name`?, `size`?, `speed`? |  |

## `edit_page`

Tables, lists, comparisons, code or app screens as a page of HTML and CSS with `@keyframes`: write it once, then change single elements. No scripts or links; pictures are `media:12`; `data-control="Name"` lets the user change words. Mistakes come back with their line.

Effect: edit.

| Argument | Kind | About |
|---|---|---|
| `at` | string, optional |  |
| `base_revision` | integer |  |
| `clip` | number or text, optional | A page to change; else a new one from `html` |
| `duration` | string, optional | Else as long as it moves |
| `edits` | list of object, optional |  |
| `html` | string, optional | The whole page, with `<meta name="size" content="1920x1080">` |
| `label` | string | A few words for the user |
| `to_graphic` | boolean, optional | Makes layers of it, for `edit_graphic` |

## `smart_edit`

Edits that need to watch or listen to the media first, and take a while: transcribe, remove pauses, cut to music, stabilize and more. One at a time.

Effect: edit.

| Argument | Kind | About |
|---|---|---|
| `edit` | object |  |
| `label` | string | What it is for, in a few words; the user sees it |

`edit`, by `do`:

| `do` | With | About |
|---|---|---|
| `transcribe` | `language`?, `media` | Write down what is said, with the time of every word; becomes captions |
| `remove_silences` | `clip` | Cut the pauses out of a clip with speech |
| `mark_silences` | `clip`, `seconds` | Markers at pauses of at least so many seconds |
| `mark_scenes` | `clip` | Markers where the picture changes |
| `mark_beats` | `beats_per_bar`?, `clip` | Markers on the beats of music |
| `cut_to_music` | `media`?, `music` | Fill the main track with shots that change on the beat |
| `stabilize` | `clip` | Hold a shaking picture still |
| `deflicker` | `clip` | Even out flickering light |
| `follow_subject` | `clip` | Keep the subject in view when the clip is wider or taller than the canvas |
| `living_photo` | `clip`, `preset`?, `simple`? | Move the camera over a photo, its subject apart |
| `pick_thing` | `clip`, `frame`?, `name`?, `node`, `off`?, `on`?, `then` | Point at a thing in a picture of a graphic: it becomes a layer or a mask |
| `take_apart` | `clip`, `node` | Turn a flat picture of a graphic into text, shapes and the rest |
| `match_color` | `clip`, `media` | Make the colours of a clip like those of a media file |
| `find_shorts` | `media` | Find parts that would work as a short video; changes nothing |

## `history`

The last steps and who made them. Can take back what this turn did.

Effect: edit.

| Argument | Kind | About |
|---|---|---|
| `skip` | integer, optional |  |
| `undo_own_turn` | boolean, optional | Take back everything this turn did so far |

## `show_user`

Show the user a moment or some clips in the editor.

Effect: view.

| Argument | Kind | About |
|---|---|---|
| `at` | string, optional | Move the playhead here |
| `clips` | list of number or text, optional | Select these clips |
| `play_to` | string, optional | Play from `at` up to here, again and again |

## `ask_user`

Ask the user one question, only when the answer changes the edit and cannot be found out.

Effect: view.

| Argument | Kind | About |
|---|---|---|
| `options` | list of string | 2 to 5 answers to choose from; the user may also write one |
| `question` | string |  |

## `offer_versions`

Let the user compare 2 to 4 versions side by side and pick one; only that one comes into the project, as one undo step. For what is a matter of taste, such as a title, a look or an opening, when the versions really differ. Not for small edits.

Effect: view.

| Argument | Kind | About |
|---|---|---|
| `from` | string, optional | Where the part to compare begins. Without it, shortly before the first difference |
| `question` | string | What the user decides, such as "Which opening?" |
| `versions` | list of object | 2 to 4 |

## `draft`

Decide about the draft of a helper that edits. It worked in a copy of the project; nothing of it is in the project before you `apply` it. Look at it first. When the project was changed in the same places meanwhile, applying is refused and tells where.

Effect: file.

| Argument | Kind | About |
|---|---|---|
| `at` | list of string, optional | For `look`: exactly these moments. Without it, 12 spread over all of it |
| `do` | `changes`, `look`, `apply`, `keep`, `discard` | changes: What applying it would change; look: Pictures of it; apply: Bring it into the project, as one undo step; keep: Make a project of its own from it, beside this one; discard: Throw it away |
| `draft` | integer | Its number, from the result of the helper |

## `export`

Write the finished video into the `exports` folder of the project.

Effect: file.

| Argument | Kind | About |
|---|---|---|
| `colors` | string, optional | `normal` without it. `deep` has 10 bits; `hlg` and `pq` are HDR, for HDR projects. Not for H.264 |
| `from` | string, optional |  |
| `loudness` | number, optional | Bring the sound to this loudness, such as -14 |
| `name` | string | Name of the new file, without folder and ending |
| `preset` | string, optional | From `list_catalog` export_presets; `mp4-h264` without it |
| `short_side` | integer, optional | The shorter side in pixels, such as 1080 |
| `stills` | boolean, optional | The stills instead of the video. When one breaks a rule, nothing is written |
| `to` | string, optional |  |
| `transparent` | boolean, optional | No canvas background. For `webm-vp9`, `mov-prores4444`, `mkv-ffv1`, `gif` and `webp` |

## What no tool does

| Action of the editor | Why |
|---|---|
| `new_project` | which project is open is up to the user |
| `open_project` | which project is open is up to the user |
| `save_project` | which project is open is up to the user |
| `save_project_as` | which project is open is up to the user |
| `set_project_library` | which project is open is up to the user |
| `delete_project` | which project is open is up to the user |
| `recover_project` | which project is open is up to the user |
| `discard_recovery` | which project is open is up to the user |
| `recent_projects` | which project is open is up to the user |
| `forget_recent` | which project is open is up to the user |
| `discard_changes` | which project is open is up to the user |
| `shortcuts` | settings belong to the user |
| `rebind_shortcut` | settings belong to the user |
| `reset_shortcuts` | settings belong to the user |
| `redo` | an agent makes the edit again instead |
| `versions` | going back past a turn is up to the user |
| `restore_version` | going back past a turn is up to the user |
| `drafts` | its helpers tell it which drafts there are |
| `look_at_draft` | how the user looks at the timeline is theirs |
| `accept_draft` | the user's own decision |
| `discard_draft` | the user's own decision |
| `begin_gesture` | for dragging with the mouse |
| `end_gesture` | for dragging with the mouse |
| `select_under` | for dragging with the mouse |
| `set_snapping` | how the user looks at the timeline is theirs |
| `set_zoom` | how the user looks at the timeline is theirs |
| `zoom_by` | how the user looks at the timeline is theirs |
| `zoom_to_fit` | how the user looks at the timeline is theirs |
| `set_preview_scale` | how the user looks at the timeline is theirs |
| `look_at` | what the user looks at is up to them |
| `set_project_kind` | what opens first is up to the user |
| `set_color` | HDR changes the look of the whole project; a person who sees it decides |
| `try_color` | settings belong to the user |
| `set_scopes` | settings belong to the user |
| `set_hdr_view` | settings belong to the user |
| `bundled_assets` | the media of the project are what the user chose |
| `licences` | a page for people |
| `licence_text` | a page for people |
| `import_bundled` | the media of the project are what the user chose |
| `listen_to_library` | for the user's ears |
| `set_favourite` | the user's own list |
| `set_library_folder` | the user's own folders |
| `suggest_sounds` | one tap for the user |
| `set_credit` | whose work a file is, only the user knows |
| `credits` | for publishing the video |
| `import_media` | it takes a path on this computer |
| `start_import` | it takes a path on this computer |
| `cancel_import` | imports are started by the user |
| `remove_asset` | taking files out of the project is up to the user |
| `set_lut_colors` | only the person who has the table knows what it was made for |
| `start_color_pick` | for clicking on the picture |
| `pick_color` | for clicking on the picture |
| `colors_around` | for clicking on the picture |
| `used_colors` | for choosing a colour by hand |
| `add_pin` | notes are what the user tells the agent |
| `remove_pin` | only the user deletes a note |
| `open_still` | what the player shows is up to the user |
| `close_moments` | the search of the interface |
| `export_timeline` | the user takes the cut to another program |
| `set_brand` | what a kit contains is up to the user |
| `save_kit` | the kits of the user are theirs |
| `delete_kit` | the kits of the user are theirs |
| `import_kit` | the user chooses files outside of the project |
| `export_kit` | the user chooses files outside of the project |
| `set_default_kit` | a setting of the user |
| `suggest_palette` | it is a start for the user's own kit |
| `run_teleprompter` | the user reads from it |
| `cancel_smart` | stopping the turn stops its tools |
| `follow_motion` | it needs the playhead on the thing to follow; keyframes do the same |
| `attach_track` | it takes measured motion data; keyframes do the same |
| `cancel_transcription` | stopping the turn stops its tools |
| `open_graphic` | for working on the picture by hand; the operations under it are the same |
| `close_graphic` | for working on the picture by hand; the operations under it are the same |
| `pick_node` | for working on the picture by hand; the operations under it are the same |
| `pick_nodes` | for working on the picture by hand; the operations under it are the same |
| `select_nodes` | for working on the picture by hand; the operations under it are the same |
| `step_node` | for working on the picture by hand; the operations under it are the same |
| `leave_group` | for working on the picture by hand; the operations under it are the same |
| `start_drag` | for working on the picture by hand; the operations under it are the same |
| `drag_to` | for working on the picture by hand; the operations under it are the same |
| `end_drag` | for working on the picture by hand; the operations under it are the same |
| `nudge_nodes` | for working on the picture by hand; the operations under it are the same |
| `open_mark` | for marking on the picture |
| `close_mark` | for marking on the picture |
| `mark` | for marking on the picture |
| `mark_back` | for marking on the picture |
| `show_result` | for choosing by hand; undo brings the old picture back |
| `unused_results` | for tidying up by hand |
| `delete_unused_results` | deletes files of the user |
| `pen_end` | for working on the picture by hand; the operations under it are the same |
| `open_points` | for working on the picture by hand; the operations under it are the same |
| `close_points` | for working on the picture by hand; the operations under it are the same |
| `pick_point` | for working on the picture by hand; the operations under it are the same |
| `pick_points` | for working on the picture by hand; the operations under it are the same |
| `nudge_handle` | for working on the picture by hand; the operations under it are the same |
| `open_crop` | for working on the picture by hand; the operations under it are the same |
| `close_crop` | for working on the picture by hand; the operations under it are the same |
| `show_original` | for working on the picture by hand; the operations under it are the same |
| `open_pick` | for working on the picture by hand; the operations under it are the same |
| `close_pick` | for working on the picture by hand; the operations under it are the same |
| `pick_back` | for working on the picture by hand; the operations under it are the same |
| `open_brush` | for working on the picture by hand; the operations under it are the same |
| `close_brush` | for working on the picture by hand; the operations under it are the same |
| `take_from` | for working on the picture by hand; the operations under it are the same |
| `toggle_node_key` | for working on the picture by hand; the operations under it are the same |
| `style_words` | for working on the picture by hand; the operations under it are the same |
| `try_motion` | for working on the picture by hand; the operations under it are the same |
| `detach_template` | the controls are for the user to keep or give up |
| `save_template` | the templates of the user are theirs |
| `delete_template` | the templates of the user are theirs |
| `import_template` | it takes a path on this computer |
| `export_template` | it takes a path on this computer |
| `start_batch` | it takes a path on this computer |
| `save_batch_table` | it takes a path on this computer |
| `generate_proxies` | settings belong to the user |
| `cancel_proxies` | settings belong to the user |
| `set_use_proxies` | settings belong to the user |
| `start_voiceover` | only the user switches the microphone on |
| `stop_voiceover` | only the user switches the microphone on |
| `cancel_voiceover` | only the user switches the microphone on |
| `model_offer` | only the user allows a download |
| `download_models` | only the user allows a download |
| `cancel_download` | only the user allows a download |
| `delete_model` | settings belong to the user |
| `close_check` | stopping the turn stops its tools |
| `start_dictation` | only the user switches the microphone on |
| `stop_dictation` | only the user switches the microphone on |
| `close_dictation` | only the user switches the microphone on |
| `import_vector` | only the user picks files |
| `save_vector` | only the user picks files |
| `pages` | for working on the picture by hand; the operations under it are the same |
| `add_ready_page` | for working on the picture by hand; the operations under it are the same |
| `import_page` | only the user picks files |
| `page_words_at` | for dragging with the mouse |
| `save_page` | only the user picks files |
| `copy_as` | the clipboard is the user's |
| `still_to_video` | for working on the picture by hand; the operations under it are the same |
| `cancel_export` | stopping the turn stops its tools |
