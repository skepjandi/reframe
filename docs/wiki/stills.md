# Stills

> **Status: Implemented** in `crates/core/src/still/`, `crates/session/src/stills/` and `crates/app/qml/Still*.qml`. Not tried: phones, and an upload to any store or platform.

Thumbnails, covers, social cards and store screenshots that belong to a project and are not in its video.

## What a still is

A graphic with a size of its own, kept in `Project.stills`. Its graphic is a clip that stands on no track. `Project::clip` and the operations for the parts of graphics find it there, so the inspector, editing by hand, the brand kit and the agent's `edit_graphic` work on stills without knowing of them. What moves, cuts or sorts clips looks on the timeline and never finds one.

`Still::as_project` gives a project that shows only this still, at rest and in one language. The player, the export and the check of texts take that project. There are no pages, artboards or a design mode.

## Making one

*Thumbnails and pictures* in the project menu. Choose what it is for, which gives the size, and make it blank or from the moment at the playhead. That picture is the video without titles, stickers and captions; it is kept as a file in the project. A title goes to the side of the picture that is calmest. With a template its design lies over the picture, the title becomes its first text, and its controls stay.

*Find good moments* looks at up to 72 pictures of the video and offers six: sharp, bright, colourful, with a calm part, and not next to each other (`stills/moments.rs`). With the model for faces (`face-landmarker`, a download of 3.8 MB that the app asks about) people in them have their eyes open: each picture is drawn again at 854 pixels, and one in which somebody near has closed or unreadable eyes gives way to a moment 0.4 seconds later or earlier, or to the next best. Somebody near is a face at least half as wide as the largest. **What it does not see:** a face narrower than about a tenth of the picture is often not found, and then the picture is offered unchecked. On 75 videos nobody had tuned it on, 2% of closed eyes passed as open ([measurement](./model-research.md#are-the-eyes-open-a-measurement-2026-12-25)); that was measured on single faces, not on this search. Without the model the search works as before and says that you should look yourself.

A copy for another purpose keeps the design. Its parts go where they hold on (`pin`), and it can be changed without changing the first one.

## Rules

`core/src/still/purpose.rs` lists what a still can be for, with sizes, formats, file size, how many files, and what others cover. Every rule names the page it is from and the day somebody read it, and the interface shows both. **Read the page again before changing a number.** On 2026-12-25 most guides on the web were out of date: YouTube takes 50 MB and recommends 3840 × 2160, and Apple asks for the medium iPhone size first.

What nobody publishes is marked as a guess in the code: the place of the length on a YouTube thumbnail.

## Export

All files are made in a folder beside the target. Only when nothing is wrong do they go there; otherwise nothing is written, and each problem names the file and the rule.

- JPEGs are made smaller until they fit the limit. A picture that nobody can see through gets no alpha channel.
- `slices` cuts one wide picture into screens. It is drawn once and then cut, so the screens line up to the pixel. All of them together have at most 7680 × 4320 pixels: eight iPhone screens.
- Every language becomes a folder. Words that leave the picture, lie on others, or grow out of the shape they stand in are reported. This can be passed over; the rules cannot.
- `reframe stills <project> --out <folder>` does the same without the app.

**App previews** are videos: the export preset *App Store preview* gives them Apple's size, bit rate and frame rate, and refuses a video of another shape or one that is not 15 to 30 seconds long.
