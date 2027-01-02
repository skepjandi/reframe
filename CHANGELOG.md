# Changelog

All notable changes to reframe are documented here.

> **Format**: loosely based on [Keep a Changelog](https://keepachangelog.com/), grouped by date descending. Each entry references the originating PR (when available) and names the area from the conventional-commit prefix.
>
> **Wiki**: the [GitHub Wiki](https://github.com/skepjandi/reframe/wiki) is the public-facing main wiki — architecture, project format, media engine, security model, roadmap, feature checklist. Source-controlled editing surface is `docs/wiki/` in this repo; CI (`.github/workflows/sync-wiki.yml`) mirrors it to the GitHub Wiki on every merge to `main`. New single-PR changes belong here, not as new wiki pages.

## Unreleased

### fix(app): the player is no longer black after adding a clip and at the end

**Area:** `fix(app)`, `fix(session)`

- The player shows a new clip at once. Before, it stayed black until the thumbnails on the timeline were drawn: 10 to 14 seconds for a minute of 4K video with few key frames.
- At the end of the timeline the player keeps the last picture instead of turning black. The playhead is still at the end.
- With the playhead at the end, a click in the player selects the clip that is seen, a still can be made from the last picture, and the cover of an export is that picture and not a black one.

### chore(release): version 1.2.1

**Area:** `chore(release)`

- Prepare the 1.2.1 patch release.

### fix(agent): discover omp

**Area:** `fix(agent)`

- Installed omp agents now appear in the agent connection list.

### fix(ui): keep the tool rail icon-only

**Area:** `fix(ui)`

- The desktop and tablet tool rail stays compact, with tooltips naming each icon.
- Tool tabs have breathing room inside their panels instead of touching the edges.

### feat(agent): sign in with ChatGPT, and `/login`

**Area:** `feat(agent)`

- *ChatGPT plan* is a provider: *Continue with ChatGPT* signs in in the browser, and the agent's requests are paid by the plan instead of an API key.
- `/login` in the chat opens the AI settings.
- `reframe agent login` and `logout` sign in or keep a key in the system's key store; `agent run` and `agent models` use it.
- Claude plans cannot be signed in to, because Anthropic does not allow it; the settings say what works instead.

### fix(ui): messages and buttons that say what is possible

**Area:** `fix(ui)`

- A refused edit is explained by what is on the screen: *The track Overlay 1 is locked; unlock it first*, not a number. A file that is used says so when it is removed.
- Shapes can be combined, groups taken apart and cutouts corrected only when what is selected allows it. Screen readers hear which entries of a menu are disabled.
- A clip whose speed is changed and set back is exactly as long as before.
- The table of a chart keeps the name of its first column while it is open. Looks that come with the app keep their names after the project is opened again.

### fix(ui): what a full pass over every panel found

**Area:** `fix(ui)`

- Privacy: names of projects, clips and files, and the teleprompter's script, are never read as markup. A project from somebody else could load a picture from the internet through its name.
- *Save project as* in the menu works again.
- Dialogs, menus and long lists such as the fonts scroll with the wheel and the trackpad.
- Undo: one drag of a slider is one step, for the length of transitions and animations, filters, caption styles and the background too. Two drags are two steps, and undoing a setting of the teleprompter no longer deletes the script.
- Number fields can be clicked to type and dragged to change. A typed number stays what was typed, *Reset* gives the real default, and a half typed number no longer overwrites the slider.
- Safe areas, notes and the hints of the player are over the picture, and drawing the box of a note no longer moves the clip.
- After the brush, the crop or a changed shortcut, the keyboard works on the canvas and Escape closes the dialog again. Space plays after a click on a transport button.
- New texts, stickers and drawings go over what is there, never under a clip that hides them.
- An edge trimmed past the other one leaves one frame. *Delete and close the gap* also closes it on a main track that is not kept packed. Nudging with Alt and the arrows does not snap back. A second marker at the same place is not added. *Make a compound clip* is offered only for clips on one track.
- In a design, undoing a new picture shows the one before it, not an empty video.
- After an undo, a new clip no longer shows the thumbnails of the one before it, and the templates no longer say *Select a clip first*.
- The canvas keeps its shape when its size changes: 1080 × 1920, not 1080 × 1924. At a cut, the handles of the clip that ended are gone. The Brand panel is as wide as its place.
- A file that cannot be imported says so. Closing during an export asks every time. Only the last three messages about finished exports stay.
### fix(ui): even margins in the panels, dialogs and sheets

**Area:** `fix(ui)`

- Panels have the same margin at both sides: the lane of the scroll bar was added to the margin at the right, the tabs of a tool touched the left border, and tiles did not line up with the controls above them.
- The switches of a sound track no longer touch the timeline, the tools of the rail are centred in it, and captions in the list have room around their text.
- In the export dialog a label is close to its own control, and on a phone the Export button no longer sits on the bottom edge. A long choice under *Servers for the agent* is no longer cut off there.

### chore(release): version 1.2.0

**Area:** `chore(release)`

- Photos and designs beside videos, scenes in HTML and CSS, generated pictures and sound, and the fixes for captions, the Mac App Store and phones below.
- Projects saved with 1.2.0 have format 8. 1.1.3 opens them only when they use nothing new.

### fix(build): the iOS package has the privacy manifests that Apple asks for

**Area:** `fix(build)`

- App Store Connect refuses an app that reads file dates, free space, the time since the start or its settings without giving a reason. The app and two libraries of FFmpeg now give theirs.

### fix(build): the iOS app builds again with the memory check

**Area:** `fix(build)`

- `sysinfo` 0.38, which asks how much memory a device has, does not compile for iOS. It is 0.40 now, and a system that cannot be asked counts as one without a limit.

### feat(agent): skills by others, kept up to date

**Area:** `feat(agent)`, `feat(app)`, `feat(build)`

- **Six more skills are in the app:** `cinetic-studio` for launch films and moving type, `motion-design`, `animation-principles`, `motion-art-direction`, `shot-composition` and `beat-sync-editing`. Each names its author and licence, and can be read and switched off in *Skills*.
- **They stay up to date between versions of the app:** *Look for newer versions* in *Skills*, or a switch that does it once a day (off at first). They come from reframe's own repository, after a person has read what changed.
- For maintainers: `cargo xtask skills` loads the authors' newest texts, and a weekly workflow opens an issue when something changed.
### feat(session): turn an HTML scene into layers

**Area:** `feat(session)`, `feat(page)`, `feat(app)`, `feat(cli)`, `feat(tools)`

- **Turn into layers** makes a graphic of an HTML scene: every box, text and picture can then be moved and changed by hand, and what moved has keyframes with the same curves (#361). Also `reframe page layers`, and the agent can do it. You are told what is not as it was. The scene then no longer makes room for longer words; undo brings it back.
- **The check of an edit reads HTML scenes, too:** texts that are cut off, too small, too short, hard to see or on top of each other, and too much that moves at once (#359).
- **Scenes you add stay on screen long enough to be read,** 3 seconds longer than they move.
- **Tables from other pages keep their lines** when they were drawn with `border-collapse`.

### feat(agent): write and correct HTML scenes

**Area:** `feat(agent)`, `feat(tools)`, `feat(core)`

- **The agent writes scenes as HTML and CSS** and then changes single words, colours or parts of them. What you did not ask for stays as it is (#359).
- Mistakes come back to it with their line and what to use instead.
- **Scenes follow your brand kit** when they use its colours and fonts by name (`--brand-accent`, `--font-heading`).
- A skill, *web-scenes*, says when HTML is the better choice and what works in it.

### feat(app): add, change and import HTML scenes by hand

**Area:** `feat(app)`, `feat(session)`, `feat(html)`

- **HTML scenes** in *Graphics*: a table, a numbered list, two sides, a large quote, lines of code, and an app screen, ready to add (#360).
- **Change what is in them** without knowing HTML: texts, colours, numbers and pictures by name. Those who know it can change the code; a mistake is told with its line, and the scene stays as it was. A double click on words in the player leads to their field.
- **Bring in pages from elsewhere:** an `.html` file, or a ZIP file with its pictures, by dialog, by dropping it, or from the clipboard. You are told what was left out. Programs in a page do not run, and nothing is loaded from the internet.
- **Save as HTML:** one file with the pictures in it that opens in a browser and can be brought in again.

### fix(assistant): a message on D-Bus could cut the app off from the keyring on Linux

**Area:** `fix(assistant)`

- `zbus` 6.9.0 fixes RUSTSEC-2026-0724. Only Linux was affected: another program could have ended the connection that keeps your keys in the keyring until the next start.
### feat(core): scenes in HTML and CSS in the project

**Area:** `feat(core)`, `feat(session)`, `feat(cli)`

- **A page is a clip like any other:** move, trim, split, change the speed, undo. The page is kept as plain HTML in the project file (#357).
- **Texts with `data-control` and CSS variables can be changed by name,** also with a table that makes one video per row. The value is written into the HTML and nothing else changes.
- `reframe page add`, `set` and `show`; `reframe template table` lists the names of pages too.
- A project with a page that is refused opens and says why, and the pictures of that page stay in the project.

### feat(render): scenes in HTML and CSS are drawn

**Area:** `feat(render)`, `feat(page)`

- **Player, thumbnails and export draw HTML scenes,** with trim, speed, effects, masks and transitions as with every clip. Every device draws the same picture, and see-through parts stay see-through in WebM and ProRes (#358).
- **Nothing runs and nothing is loaded.** The engine has no scripts and no network, and stops a page that asks for too much, with words that say what (#356).
- Fonts and signs that a scene needs and nobody has are named when the project is opened. Installed fonts are not used, because the scene would look different elsewhere. The bundled fonts have no emoji.

### feat(app): change a picture by saying what to change

**Area:** `feat(app)`, `feat(session)`, `feat(assistant)`

- **On a chosen picture:** change it, fill or remove a part, extend it at its edges, enlarge it, or take it apart into layers. Mark the part with a frame, a line around it, a brush, or by pressing on a thing (#320).
- **Draw an empty box** and describe what comes there, without a background and fitted to what is around it if you like.
- **Up to four pictures to choose from,** beside the original. The arrow keys go through them in the design itself. The one you take is one step back away from the old picture.
- **The original stays,** also after a restart, and *Again, or a bit different* begins with it and with the same words.
- You always see who makes it, whether something leaves the device, and the price before you press the button. You can go on working meanwhile.
- *Generate* says how much space pictures take that nothing uses, and deletes them.

Not verified: a real request to a service, touch on a real phone, VoiceOver and TalkBack.

### feat(app): make and change pictures in a design

**Area:** `feat(app)`, `feat(agent)`, `feat(session)`

- **Generated pictures go into your design:** with a design open, *Generate* puts a new picture there as a layer, in exactly the size asked for. *One thing without a background* makes a cutout, and pictures of your own can show what it should look like (#318).
- **The agent changes picture layers:** it changes a picture, fills or empties a part of it, adds to its edges, enlarges it, or takes it apart into layers. The layer keeps its place, crop, mask and animation. Outside of the part nothing changes, and one step back brings the old picture back.
- **Pictures may be sent to services, if you allow it.** The switch in *Models and services* is off at first. With it on, you still see the very pictures and are asked every time. Place, date and camera are never in them.
- **One question for several pictures,** with the price of all, and each can be left out.
- Agents connected to the app from outside can use it too, with the same question in the app.

Not verified: a real request to a service.
### feat(generate): change pictures on the device

**Area:** `feat(generate)`, `feat(app)`

- FLUX.2 klein on your device can now look at pictures: change one, fill or remove a part, extend it beyond its edges, or use up to four as examples (#319). No new download. The panel and the agent get these tasks with #318 and #320.
- *Generate* shows how long a picture will take on your device, once it made one. A second picture soon after the first starts about 20 seconds sooner.
- A picture that needs more memory than your device has is refused before it starts, and it stops by itself when memory runs low. Before, a very large one could bring the whole computer to a halt.
- *Stop* works within two seconds at the sizes that were measured, up to 1024 x 1024.

Not verified: sizes above 1024 x 1024, and Windows, Linux and phones.

### feat(app): generate pictures, voice-overs, music, sounds and videos

**Area:** `feat(app)`, `feat(agent)`, `feat(neural)`

- The new panel *Generate*, beside *Media*, makes a picture, a voice-over, music, a sound effect or a short video and puts it with your media.
- **On your device:** download *Kokoro* (331 MB) for English voice-overs with seven voices, or *FLUX.2 klein* (5.2 GB, needs 12 GB of memory) for pictures. Then both work without a connection, cost nothing and send nothing.
- **With your own account:** connect OpenRouter, Google Gemini, OpenAI, ElevenLabs or fal with a key, or a server of your own. You see the price before each one. Only your words are sent, and pictures only if you allow it.
- The built-in agent can use both. It uses the models on your device like any other edit, and asks before each request to a service, with the words and the price.
- *Models and services* replaces *Generated media* in *AI settings*. What you set up there for Google Gemini stays.

Not verified: a real request to a service, pictures and speech on Windows, Linux and phones.

### feat(graphics): choose a thing in a photo and lift it out

**Area:** `feat(graphics)`, `feat(app)`, `feat(agent)`

- **Choose a thing** in a photo by pressing on it: add more, take away, or draw a frame around it. It becomes a layer of its own in its exact place, with the gap behind it closed, or it is hidden, kept alone, or changed in light and colour (#321).
- **Take a flat picture apart:** an old flyer becomes editable text in the nearest font, plain shapes, and what is left. You see and correct the words first. Needs a download of 31 MB; the agent does it with `take_apart`.
- Works on this device after a download of 78 MB that reframe asks about. The original file stays, and one step back undoes it.
- The agent does the same with `pick_thing`.

### feat(agent): designs in layers, and checks for them

**Area:** `feat(agent)`, `feat(graphics)`, `feat(app)`, `feat(cli)`

- **The agent designs in layers:** ask for a poster, a banner or a logo and you get named layers with real text, not one finished picture. A later request changes only what it is about, and what you changed by hand stays (#317).
- **Check the design** in the project menu finds text on a busy part, layers nobody can see, pictures shown too large, fringes around cutouts, edges that almost line up, uneven margins and too many fonts. Pick a finding to go to its layer. Also `reframe check --still`.
- The list of layers says which ones the agent made and which are generated, and with which words.
- **24 tasks for designs** in `evals/design` measure how well an agent designs, with a stand-in for picture models that costs nothing (#322). No run with a real model was made yet.

### feat(graphics): designs as SVG and PDF, and SVG as a design

**Area:** `feat(graphics)`, `feat(app)`, `feat(cli)`

- **Export** in a photo or a design asks how: PNG, JPEG, WebP, **SVG** or **PDF**, at 1×, 2×, 3× or a width you type. A PDF has a page for each picture, and its text can be selected (#313).
- **Only the selected layers**, cut to their size. *Copy as a picture* and *Copy as SVG* put them on the clipboard; an SVG on the clipboard can be pasted.
- An SVG file opened with reframe becomes a design of its size. Files from Illustrator are no longer refused for their `DOCTYPE` line.
- *Use in the video* puts a picture on the timeline.
- On the command line: `reframe stills --format pdf`, `--still`, `--layers`, `--scale`, and `reframe new --drawing`.

### feat(graphics): paint, hide and repair with a brush

**Area:** `feat(graphics)`, `feat(app)`

- **A brush for masks:** hide parts of any layer, paint where a change to a photo applies, and correct a cutout around hair. Size, softness and strength; a pen that presses harder paints broader (#312).
- **A painting** is a layer with brush and eraser. Colours come from the picker, the project or the picture.
- **Repair a spot** in a photo: reframe finds a fitting place nearby and matches its light and colour. *Copy from another place* takes exactly what you choose. No model is needed.
- Everything is kept as strokes: undo goes stroke by stroke, and the photo's file never changes.

### feat(graphics): edit photos

**Area:** `feat(graphics)`, `feat(app)`, `feat(cli)`

- **Crop on the picture:** drag edges and corners, keep a shape, straighten with a slider or a line, turn and mirror. What is cut off stays visible while you crop, and can be brought back later. A photo project gets the size of what is left (#311).
- **Light and colour of a picture** in a design or photo: the panels for adjustments, curves, colour ranges, filters, LUTs and cutouts now work on the selected picture. Up to eight parts of it can be changed on their own.
- *Hold to see the original* shows how it was. *Copy style* takes the look to other pictures.
- A photo with more pixels than a picture can have is made smaller, and the app says so.
- Exported pictures have no camera data. It can be kept, with or without the place.

### feat(graphics): the everyday controls of a design tool

**Area:** `feat(graphics)`, `feat(app)`

- **Masks by hand.** *Use the upper layer as a mask* cuts the other selected layers to its shape; *Release the mask* gives them back. The list of layers shows which is which (#310).
- **Gradients on the picture.** Start, end and colours are dragged; the *Draw* panel has them as a list. Gradients around a point are new.
- **Colours.** Every colour field takes a colour from the picture, with a magnifier, and offers the colours that the project uses.
- **Looks.** Lines lie inside, on or outside of the edge. Rectangles and pictures have a radius for each corner. A shape has up to eight fills and eight lines, each with its own strength and blending.
- **Rows and columns** have room at their edges, break into more rows, and have parts that take the room that is left.
- An agent sets all of it, too.

### feat(graphics): combine shapes

**Area:** `feat(graphics)`, `feat(core)`

- Shapes and texts are united, cut out of each other, or kept only where they meet or do not (*Arrange* in *Draw*). They stay as they are in a group, so a hole can still be moved, and animated. The group has its own fill and line (#309).
- Finding the place on a curve that is nearest to the pointer no longer misses narrow bends.
- *Make one path* turns the result into a path with curves and few points. An SVG has the result, too.
- An agent sets `combine` on a group.

### feat(graphics): change the points of a path

**Area:** `feat(graphics)`, `feat(core)`, `feat(tools)`

- Double click a path or a shape, or press Enter, and drag its points and handles. Points can be added, deleted, made smooth or a corner, cut, joined and closed, and a line drawn by hand can get fewer of them (#308).
- Points catch on each other, on guides and on what is around them. The keyboard does all of it: Tab goes from point to point, the arrows move them, and with Alt their handles.
- The pen goes on from the end of the selected path, and is there on phones.
- *Turn into a path* makes shapes and plain texts paths.
- An agent gives a path a new outline with `d`.

### feat(ui): a canvas for photos and designs

**Area:** `feat(ui)`, `feat(render)`, `feat(session)`

- An open picture can be zoomed from 5% to 6400% and moved: Ctrl or Cmd with the wheel, a pinch, Space or the middle button and a drag, or the menu under it. Shapes and letters are drawn anew at every size, so they stay sharp, and from 400% on a photo shows its pixels (#307).
- Rulers, guides that are pulled out of them and are kept with the picture, and a grid. What is dragged catches on all three.
- Photo and design projects show no timeline until you ask for it. All pictures of the project are in a strip, to add, copy, name, sort and delete.
- V, R, O, P and T choose the tools while the canvas has the focus. They can be changed like all shortcuts.
- What an agent just changed is outlined for a moment and marked in the layers, and a picture that is still to come shows its words.
- A shape that is drawn very small is no longer taken for a click and made large.

### feat(core): a project can begin as a photo or a design

**Area:** `feat(core)`, `feat(session)`, `feat(ui)`, `feat(cli)`

- *New project* asks what to make: a video (Enter, as before), a photo or a design. A photo gives the project its size; a design takes one from what it is for, a shape, or two numbers (#306).
- Photo and design projects open with their picture, show it in the list of projects, and are exported as pictures. All panels stay, and with a clip on the timeline the project is a video like any other.
- With an AI provider set up, the same dialog has a field for what you want to make. It is the first message to the agent.
- A picture opened with reframe can become a photo project.
- `reframe new --kind photo --photo beach.jpg`, and `--kind design`.
- The project format is version 8. Files that use nothing new are still read by version 7.

### feat(tools): the agent works with pictures as layers

**Area:** `feat(tools)`, `feat(vector)`

- An agent puts pictures of the project into a design as layers of their own: in the SVG as `<image href="media:12">`, or with `place`, and swaps one with `replace`. A design is read back as SVG with its pictures (#316).
- New edits: `group`, `ungroup`, `duplicate`, `mask` and `align`. `set` knows gradients, shadows, blend modes, dashes, the fit of a picture and how a group lays out its parts.
- The answer lists the layers with their group, place and what lies over them; `look` shows one layer alone, or all with outlines.
- A layer that the user locked is not changed by any tool.

### feat(ui): tiles show what a choice looks like

**Area:** `feat(ui)`, `feat(session)`

- The tiles of filters, looks, effects, transitions and animations show the selected clip with that choice on it. Transitions and animations play under the pointer, on a phone after they are picked (#262).
- Text styles are written in themselves, stickers show their picture, masks and canvas ratios their shape.
- The player no longer goes blank for a clip with *Box blur* while the preview is smaller than the video.

### fix(ui): small problems found in a pass over all panels

**Area:** `fix(ui)`

- The project cards on the phone show a picture of the project and when it was last saved (#268).
- The text of a title is edited in a box of the panel's full width, with several lines.
- Error messages start with a capital letter, long descriptions in the panels wrap, and it is "colour" everywhere. *Save as* is only in the menu. *Reset all to defaults* in the keyboard shortcuts asks first.
- On Android, Back on the first page leaves the app in the background. Opened again at once, it could end on the launcher.

### feat(ui): captions on the timeline, and room to edit them

**Area:** `feat(ui)`, `fix(ui)`

- Each caption language has a thin lane over the tracks. A click opens a caption in the panel and goes to it, a drag moves it, its edges change its times, and overlaps are marked (#278).
- The list has most of the Captions panel; speech, import and export are in a section that closes. An open caption shows its text, times and *Remove* first, and times are written as timecodes (#277).

### fix(ui): timeline keys and zoom follow the edit

**Area:** `fix(ui)`

- Editing shortcuts work after clicks elsewhere in the editor; pointer clicks activate controls on release without repeating them on Space, while Tab-focused buttons still work.
- Zoom controls keep an in-view playhead in place; a draggable horizontal scroll bar and pinned clip names make off-screen edits easier to navigate.
- Split targets the clip under the playhead when the selected clip is elsewhere and is disabled when no split is possible. Fitting an empty timeline keeps its normal starting scale.

### feat(ui): group tools in the rail

**Area:** `feat(ui)`

- `Media`, `Audio`, `Text`, `Graphics`, `Effects`, `Colour`, `Captions`, `Canvas and brand`, and `Smart tools` replace the long leaf list. Each group keeps its own panel tabs; Smart tools includes the Prompter.
- The active tool remains its leaf id, and each group remembers its last tab. Arrow keys bring the selected group into view; Adjust stays on tablet and phone, and Chat stays available in the top bar.

### fix(ui): keep the player and common clip actions in reach

**Area:** `fix(ui)`

- On a short desktop window the timeline gives way to its tracks before the picture shrinks. The player keeps a useful height, and the phone retains its smaller window minimum (#258).
- The phone's Export button stays above the safe area while the form scrolls; rarely changed settings live under *More options* (#259).
- Back leads the phone clip toolbar, followed by Split, Delete and Duplicate; a half-visible edge cell shows that more tools follow (#267).

### fix(session): the list of on-device models is there after a normal start

**Area:** `fix(session)`

- *On-device models* was empty until something about the models changed, because the list was published before the settings folder was known (#288).

### fix(tools): five things an agent was told it can do, and could not

**Area:** `fix(tools)`, `fix(session)`, `fix(mcp)`

- Sounds, music and stickers of the library, and stills from a moment of the video, can be added. The file goes into `media/` in the same undo step, and away again when the edits fail or are only tried (#254).
- `listen` works for files with sound only (#250).
- `reframe-app mcp` uses the settings folder of the app, so speech, cutouts, brand kits and templates of your own work there. `reframe mcp` takes `--models <folder>`, and both read `REFRAME_CONFIG_DIR` (#251).
- `list_catalog` leaves out the export preset `png-sequence`, and `export` says that the user exports it in the editor (#255).

### fix(cli): `reframe import` refuses broken and empty files

**Area:** `fix(cli)`

- With the feature `render` it looks into the file first, like the app. Without it, it refuses an empty file and says that it did not check the rest (#252).

### fix(ui): only formats this device can write are offered for export

**Area:** `fix(ui)`, `fix(tools)`

- MP4 (HEVC) was offered on Windows, Linux and Android, where the app has no encoder for it, and failed after the file name was chosen. A video format without an encoder is left out of the export window and of what agents are told (#289).

### feat(tools): error messages an agent can act on

**Area:** `feat(tools)`

- A number out of range comes back with the name that was asked for and the range. A donut with a number below zero, a number too large for a chart, `morph` and `path` without `d`, and something that is no number or name each say what would work. Before, the answer was the name of a field, such as `6: invalid chart.values` (#269).

### fix(session): the check for frozen pictures finds the part that stands still

**Area:** `fix(session)`, `fix(tools)`

- *Check the edit* judged whole shots: it missed a shot that stops late, and blamed parts that move. It now goes by the stretch that is frozen, black, dark or blurred. Footage is looked at once more for that (#270).
- A clip that is longer than its file shows the last picture until its end. The check reports that with the time where the file is over, and an agent is told right after the edit.

### fix(app): the Mac App Store build exports to any folder and opens recent projects

**Area:** `fix(app)`, `fix(media)`

- In the App Sandbox an export failed unless it went into the project folder, because the app may write the chosen file and nothing beside it. The unfinished file now goes where macOS has a place for it. An export with more than one file asks for a folder (#283).
- Recent projects and library folders open again after a restart; before, macOS had forgotten that they were chosen (#282).

### fix(app): "Open with Reframe" opens the files, and Linux uses the desktop's file dialogs

**Area:** `fix(app)`, `fix(build)`

- Files that the app is started with are imported into a new project, and the folder of a project (or its `project.json`) opens that project. Before, they were ignored (#285).
- On a Linux desktop with `xdg-desktop-portal` the app shows the desktop's own file dialogs, with new folders, several files at once and the suggested name. The start script of the AppImage no longer stands in the way on GNOME and XFCE (#284).
- Without a portal, the app suggests a new folder for the project instead of a dialog that cannot make one. All dialogs start in the Videos folder on Linux, and the import dialog lists media files only, with *All files* as a second choice.

### fix(app): an exported video can leave the app on iPhone and Android

**Area:** `fix(app)`, `fix(mobile)`

- The finished sheet has **Share**, and on iPhone **Save to Photos**. On Android 10 and later the export is moved to the shared Movies, Music or Pictures folder by itself, where the gallery shows it. Before, it stayed in a folder of the app that nothing else can see (#291).
- The sheet says where the file is in words and no longer shows a path inside of the app. On iPhone the app's folder, with projects and exports, is in the Files app under *On My iPhone*.
- The iPhone app says why it uses the microphone. Without that text iOS ends the app when a voice-over starts.

### fix(build): the Android build targets API 36 and runs on 16 KB memory pages

**Area:** `fix(build)`

- Google Play takes new apps and updates only when they target API 36, and asks for libraries that load on devices with 16 KB memory pages. Eight of ours did not: the app itself and FFmpeg. They are linked for 16 KB now, and the build script fails when a library is not (#292).
- The Back gesture keeps working as before: the app asks Android to go on sending the Back key.

### fix(ui): scroll bars show only while they are of use, and cover nothing

**Area:** `fix(ui)`

- A scroll bar fades in while the pointer is over a list or it scrolls, and fades out afterwards. It was a grey line that never went away.
- It has room of its own beside effects, library items, media, captions and shortcuts. Before, it lay on top of them.
- The media grid, the licence list, the phone's project list, the skill editor and the agent's message field scrolled without a bar. They have one.
- A panel that fits no longer loses clicks at its right edge to a bar that is not there.

### fix(build): captions from speech no longer crash on processors without AVX-512

**Area:** `fix(build)`, `fix(neural)`

- whisper.cpp was compiled for the processor of the build machine, so 1.1.3 for Windows and Linux ended as soon as speech was turned into captions on most ordinary computers. It is now compiled for a fixed baseline: AVX2 on x86_64, the M1 on a Mac (#290).
- An x86_64 processor without AVX2 (before 2013 from Intel, 2015 from AMD) gets a message in place of a crash.
- The packaging scripts look through the compiled code and stop at an instruction outside the baseline.

### feat(ui): see what is saved, and where an export went

**Area:** `feat(ui)`

- A dot beside the project's name shows unsaved changes, the title of the window says so too, and saving answers with "Saved".
- After an export a message with the file's name stays until it is closed, with *Show in folder* and *Open*. While it runs, the top bar says "Exporting" (#279).

### fix(ui): typing on a phone, and what a screen reader finds

**Area:** `fix(ui)`, `fix(mobile)`

- With the keyboard open the panel moves above it and the picture stays in view; the window as a whole no longer moves up, which on iPhone put the buttons under the clock and lost taps on *Add* (#293).
- On Android in landscape one types in the app and sees it, in place of an empty full-screen box (#295).
- The editor behind the start page, and the controls behind an open dialog, sheet or menu, are no longer there for a screen reader (#294). Messages show on the start page too.

### fix(ui): a click on the picture selects, and other faults of the player

**Area:** `fix(ui)`, `fix(session)`

- A click on the picture selects the topmost clip there and no longer starts playback; a double click opens a text, a sticker or a graphic, as it was meant to (#275). While the video plays a click pauses it.
- Handles stay inside the player: the one for turning can be reached on a clip that fills the picture, and none lies over the buttons of a phone (#257).
- The play button stays in the middle, whatever is selected (#265). The preview keeps the last picture until the next one is there, in place of a black flash (#276).
- The colour and canvas panels open without errors in the log, and an HDR window on an HDR screen is recognised (#264). The hint in the script box of the prompter can be read (#266).

### fix(ui): the window fits the screen, and waiting edits can be recovered later

**Area:** `fix(ui)`, `fix(session)`

- The first start on a small screen fills it, and later starts have the last size and place (#286).
- After *Decide later* a bar over the timeline offers to recover or discard the edits of a crashed session. An edit that is refused because of them asks again (#287).

### fix(ui): the media grid keeps its place, takes several at once, and adds in order

**Area:** `fix(ui)`, `fix(session)`

- Recent projects leave the media grid; up to three are shown only in an empty project, with the open project excluded. The project menu can open another recent project.
- Shift, Ctrl/Cmd and Ctrl/Cmd+A select media in grid order; adding and dragging use the full selection.
- Clips added one after another by button, double click or menu follow each other: a new one goes behind the clip the player shows, and the player goes to it. A dropped clip lands where it is dropped.

### feat(ui): the top bar is the window's title bar

**Area:** `feat(ui)`, `feat(app)`

- On macOS, Windows and Linux the system's title bar above the editor is gone. The window is moved, and maximized with a double click, by the app's own top bar. macOS keeps its three buttons, now in that bar; on Windows and Linux minimize, maximize and close are drawn in the app's style.
- The window can be moved and closed while a dialog is open. On Windows shadow, snapping and the window layouts of Windows 11 stay.

### fix(build): the iOS package builds with CMake 4.5

**Area:** `fix(build)`

- The script looked for the app's `Info.plist` by the bundle ID in it. CMake 4.5 writes a placeholder there, so the build stopped without a message. The script now names the file.

### chore(release): version 1.1.3, the first signed release

**Area:** `chore(release)`, `feat(update)`

- The app carries the owner's two public update keys. From this version on it installs only updates signed with one of them. Versions up to 1.1.2 check the checksum and update to this one as before.
- `docs/wiki/store-release.md` says how to keep the private keys in the macOS Keychain and sign from there.

### fix(core): Mute, Hide, Lock and Solo of a track work at once

**Area:** `fix(core)`

- The buttons in the header of a track seemed to do nothing. The switch was stored without a sign of it, came on with the next edit and could not be undone. Now picture, sound and button follow at once, undo takes the switch back, and it is saved like any other edit.
- An agent can lock, mute, hide and solo tracks. Before, it was told that nothing was different, and the edit was dropped (#253).

### fix(tools): error messages for an agent leave out the folders of your computer

**Area:** `fix(tools)`

- When a media file was missing, the error an agent got held the full path of the project, and with it the name of your account. The built-in agent sends such answers to the AI provider you set up. A file is now named as the project knows it, and the home folder is left out of every error of a tool.

### fix(build): nightly checks that can pass, and a sound test that does not depend on luck

**Area:** `fix(build)`, `fix(audio)`

- The Android build runs on Linux, in the nightly workflow and for anybody else: GitHub often had no macOS machine free, and the job ended before it began.
- The macOS app build works with the compiler of Xcode 26, as the packaging script already did.
- The nightly Android build starts with an empty build folder. With one kept from the night before, the speech library could not be configured again.
- The Android build no longer says that the library has no entry point when it has one. The check stopped reading too early, which only shows with a large library.
- The check of the Android permissions reads what the app asks for. It also counted a permission that a library names to protect itself, so no Android build could pass.
- The macOS tests run after a merge and before a release, no longer on every pull request: the wait for a machine blocked all of them.
- A check that got no machine from GitHub starts again by itself, at most three times. One that ran and failed does not.
- The wiki sync says when the GitHub wiki is switched off instead of failing.
- The test of the sound thread allows for a busy machine, and still finds samples in the wrong place or a thread that stopped.

### fix(media): a video goes on when the system takes its decoder away

**Area:** `fix(media)`, `fix(build)`

- After sleep, or with many videos open, a system can stop decoding in hardware. The preview or an export then ended with "Unknown error occurred". The video is read on in software now, at the same picture.
- Windows builds with optimisation work without the NASM assembler. The nightly check and a release stopped at their first step.
- The nightly check can run one job alone, and tells all tests that fail, not only those of the first program.

### fix(build): the app builds on Windows again

**Area:** `fix(build)`

- The compiler of Windows read our C++ sources in the language of the computer and stopped at a letter that is not English. It reads them as UTF-8 now.
- When stills cannot be written, the message names their files the same way on Windows as elsewhere: `store/02-two.png`.

### feat(ui): the interface can be translated

**Area:** `feat(ui)`, `docs`

- Every text of the interface can be translated: buttons, hints, names for screen readers, names of effects and presets, and messages. Sentences are whole, with places for values and plurals, no longer put together from pieces.
- *Language* in the project menu follows the system or takes a language of your choice. It changes at once and touches no project. The assistant answers in the language you write in.
- Languages that are read from right to left mirror the interface. The timeline, the player and curves keep their direction.
- Decimals are written as in your region. A point and a comma both work when you type.
- A test language marks and lengthens every text. The interface tests run in it on all three layouts, and a test fails when a new text cannot be translated.
- No language besides English is finished yet: each needs a speaker who looks after it. How to add one: [Translations](docs/wiki/translations.md).

### feat(neural): the model that sees whether eyes are open can be downloaded

**Area:** `feat(neural)`

- *MediaPipe Face Landmarker* (Google, Apache-2.0, 3.8 MB) is in the list of on-device models. It is for suggesting moments for a still image in which nobody has their eyes closed.
- As with every model, nothing is downloaded before you agree, the file is checked, and pictures stay on the device. It finds faces and does not recognise who somebody is.

### feat(app): SVG and Lottie files as graphics you can edit

**Area:** `feat(vector)`, `feat(session)`, `feat(app)`

- Import an `.svg`, `.lottie` or Lottie `.json` file like any media, or drop it in. It becomes a graphic at the playhead, sharp at every size, with its names, colours, texts and movements.
- What cannot be edited is drawn as a picture or left out, and you are told which.
- *Save as SVG* in the menu of a graphic.
- Files with scripts, links to other places or tricks that make them explode are refused.

Not verified: files from the design tools people use, and phones.

### feat(neural): faces, and whether their eyes are open

**Area:** `feat(neural)`

- `reframe_neural::faces` finds the largest faces of a picture and measures how open their eyes are, on this device. For suggesting thumbnails (#121). It tells nobody who somebody is.
- Measured on 489 faces nobody had tuned it on: 2.0% of closed eyes pass as open, 11.6% of open ones are refused, mostly small faces. The numbers and what they do not say are in the model research page.
- The app does not offer the model yet. That needs the owner's yes about its licence.

### feat(render): layers on the graphics card

**Area:** `gpu`, `render`, `session`

- The player and exports place and mix layers on the graphics card (Metal, Vulkan, Direct3D 12). Several layers and motion blur are 2 to 5 times faster on an M2 Pro. The processor takes over when there is no card or it fails, and the picture stays the same.
- `REFRAME_GRAPHICS_CARD=off` switches it off, to find out whether a driver draws something wrong.

Not verified: on Windows, Linux, Android and iOS, and on a card with memory of its own.

### feat(app): stills by hand, and suggestions with open eyes

- An open still is edited like a graphic in the video: pick, draw, type, align and drag on the player, in the still's own size. Before, the handles and the inspector stayed empty for it.
- A still does not move: keys and animations are refused in it, for people and agents alike, and the inspector offers none. What is copied from the video is pasted at rest.
- *Find good moments* leaves out pictures in which somebody near has closed eyes, and tries the moment beside it. It needs a model of 3.8 MB; the app asks before it downloads it, and nothing leaves the device.
- On six videos of people who blink a lot, 4 of 62 suggestions still had closed or lowered eyes; without the model it was about half. Look at the picture yourself before you publish it.

### feat(app): thumbnails, covers and store screenshots

**Area:** `feat(core)`, `feat(session)`, `feat(app)`, `feat(cli)`

- *Thumbnails and pictures* in the project menu makes stills that belong to the project: blank, from a template, or from a moment of the video with a title where there is room. *Find good moments* offers sharp and bright ones. The player shows the open still, and it is edited like any graphic.
- One design can be copied to other sizes, one wide picture can be cut into several screens, and the words can be given in other languages.
- Sizes and rules for YouTube, Instagram, link previews, the App Store and Google Play, each with its source and the day it was read. A set that breaks a rule writes nothing and names the file and the rule. Words that no longer fit in a translation are reported.
- `reframe stills` writes them without the app, and the export preset *App Store preview* makes a video as Apple asks for.
- Agents make, translate, look at and export stills.

Not verified: phones, and an upload to a store.

### feat(agent): graphics by chat

**Area:** `feat(tools)`, `feat(session)`

- The agent can draw and animate titles, lower thirds, shapes and diagrams. It writes them as SVG, and they become graphics you can edit. It changes parts by their names, and a part that is moved keeps its animation.
- It can add icons, shapes, backgrounds and sounds that come with the app. The files in your own folders stay out of its sight.
- *Check the edit* now looks into graphics: whether their texts are cut off, too small, too brief, hard to see or on top of each other, and whether something leaves the picture, runs into a neighbour, starts with too many others, or halts too hard.

### feat(mobile): exports and the agent go on when you leave the app

**Area:** `feat(mobile)`

- On a phone, an export or a request to the agent keeps running while you use another app. The system shows the progress and a way to stop it.
- You are told when your video is ready, when the agent is done or has a question, and when the phone ended the work early. These messages never name your project.
- The app asks to send notifications when the first long work begins, not at the start. If you say no, everything still works.
- **New permissions on Android:** to keep running for this, and notifications.

Not verified: on a real phone. iOS before version 26 allows only about half a minute.

### feat(render): your recording on a phone, tablet, laptop or monitor

**Area:** `feat(core)`, `feat(render)`, `feat(app)`, `feat(agent)`

- **Show it on a device** in the smart tools puts a video, photo, text or graphic on the screen of a 3D device. The sound goes on beside it.
- Turn and tilt it, change its zoom, lens, finish, light, shadow and reflection, all with keyframes. Or draw it as a plain flat outline.
- Ready moves: it turns into view, goes round, hovers, or the picture moves into the screen until that fills the frame.
- Long screenshots can scroll, and taps and swipes can be shown.
- The agent can do all of this too.

The devices are neutral shapes of our own, not the products of a manufacturer.

### feat(render): a camera with depth, and photos that come to life

**Area:** `feat(core)`, `feat(render)`, `feat(app)`, `feat(agent)`

- Camera moves fit themselves to the clip: trim or stretch it, and the move still goes from its start to its end.
- No camera move shows a black edge any more. Pans and Ken Burns did.
- A graphic has a camera. Every node has a depth, so what is behind moves less than what is in front, and text can stay still. The camera can travel from one node to another.
- **Bring the photo to life** in the smart tools moves the camera over a photo. With the cutout model from the settings, the subject moves apart from what is behind it. Everything happens on your device.
- The check of an edit also looks at texts inside of graphics, and finds words that a camera move cuts off.
- Photos can become graphics, like texts and stickers.

Projects from before keep the camera moves they have, as keyframes.

### build(deps): connections that also resist quantum computers

**Area:** `update`, `agent`

- Updates and AI providers are reached with `rustls` 0.23.49 over `aws-lc-rs` in place of `ring`. Where the server can do it too, recorded traffic cannot be read later with a quantum computer.
- The signature of an update is checked by the same library. Keys and signatures stay as they are.

Not verified: a real update from an older version, and the size of the packages.

### feat(app): compare versions and pick one

**Area:** `feat(app)`, `feat(agent)`

- Where taste decides, the agent can now offer two to four versions, for example of an opening or a look. You see them side by side in a loop, pick one, or say what to mix. Nothing is in your project before you pick, and picking is one undo step.
- You can change your mind afterwards: another version takes the place of the first.
- *Offer versions to choose from* in *AI settings* switches it off.

Not verified: with a real model, and on a phone.

### feat(app): a library with icons, backgrounds, sounds and music

**Area:** `feat(app)`, `feat(audio)`, `feat(core)`

- *Library* has over 2,100 icons and shapes, 11 moving backgrounds, 43 sound effects, 12 music loops and the stickers, with a search and favourites, all without a download. Sounds can be heard before they are added, and music goes on until the end of your video.
- Choose folders of your own to have their files in the same search.
- *Suggest sounds* puts quiet effects on cuts, transitions and entrances. One undo takes them away.
- Keep source and licence with every file. The export warns about licences that do not allow commercial use or changes, and can write a file with the credits beside the video.
- The sounds are made on your device now, so the app is 1.8 MB smaller although there are six times as many.

Not verified: how the sounds are liked, and the panel on a real phone.

### feat(render): export without a background

**Area:** `feat(render)`, `feat(media)`, `feat(app)`

- *No background* in the export keeps the video transparent, for WebM, GIF and the new formats ProRes 4444, PNG pictures and animated WebP. Soft edges and shadows stay clean.
- Export one clip on its own, such as a title for a stream.
- *Export the cut for another editor* can take text, graphics and clips with effects along as finished, transparent videos.
- Transparent WebM files are transparent in reframe as well, instead of black.
- GIFs in which pictures stand still are smaller.
- A cover picture is no longer offered for MOV, where the export refused it.

Not verified: opening the files in other editors and in OBS.

### feat(app): take the cut to another editor

**Area:** `feat(app)`, `feat(cli)`

- On a computer, *Export the cut for another editor* writes an OpenTimelineIO file with your tracks, cuts, transitions, speeds, markers and compound clips. It points to the media in the project's folder.
- Afterwards reframe lists what the other editor does not get, such as effects, positions or text, and how often.
- The same from the command line: `reframe timeline <project> <file.otio>`.

Not verified: opening the file in another editor.

### fix(core): a speed curve no longer pulls sound and picture apart

**Area:** `fix(core)`

- When a sound begins before its picture but both are equally long, a speed curve ran over different parts of the two, and they drifted apart. The curve is now refused with the reason, as it already was for clips of different lengths. Trim both to the same part first, or unlink them.

### feat(agent): let a model watch short parts of a video

**Area:** `feat(agent)`, `feat(app)`

- With a model that takes video, such as Gemini, *AI settings* offers *Also send short parts of videos, with sound*. It is off at first. The agent can then watch up to 30 seconds of the timeline or of a file, made small before it is sent.

Not verified: with a real key.

### feat(agent): voice-overs, pictures, music and short videos with your own key

**Area:** `feat(agent)`, `feat(app)`

- *AI settings*, *Generated media*: off until you switch it on and give a key for Google Gemini.
- The agent asks before each one and shows the words and the estimated price. A limit holds for each project.
- What was generated is marked in the media panel and in the project file.

Not verified: with a real key.

### feat(agent): use your own MCP servers

**Area:** `feat(agent)`, `feat(app)`

- *AI settings*, *Servers for the agent*: add a server on the web or a program on this computer, sign in, look at its tools and choose what the agent may do with each.
- Before anything is sent, the chat shows the server, the tool and all of the data. A tool that changes has to be looked at again.
- Pictures, sound and video that come back are added to the project's media.

Not verified: servers that need signing in, and phones.

### feat(app): know the footage before you ask, and see the data used

**Area:** `feat(app)`, `feat(mobile)`

- Once an agent is set up, reframe looks through your media files on this device while the editor rests, so the first question about them is answered sooner. Nothing is sent for this. It waits while you play, record or export, and while a phone is warm or saves power.
- On phones and tablets the chat shows how much data went to and from the provider since the app started.

Not verified: battery use on a real phone.

### feat(app): continue a request that was cut off

**Area:** `feat(app)`, `feat(agent)`

- If the app was closed, the connection broke or you pressed *Stop*, the chat says what was not finished and offers *Continue*, also after a restart. The agent then looks at what is there already before it goes on.

Not verified: on a phone whose system ended the app.

### feat(app): use an agent you already have in the chat

**Area:** `feat(app)`, `feat(agent)`

- On a computer, Claude Code, Codex, Gemini CLI, opencode or another agent that speaks the Agent Client Protocol can work in reframe's chat. It uses the account you have there, so reframe needs no key.
- It edits only through reframe's own tools: you see every step, and one undo takes back everything it did for a message. After *Stop* it cannot change anything more.
- It is a program of its own with your access to the computer. reframe says so before it starts one, and never starts anything named in a project.

Not verified: a full turn with a real, signed-in agent.

### feat(cli): an evaluation for the editing agent

**Area:** `feat(cli)`

- `reframe agent eval` gives a model 20 editing tasks (or with `--suite evals/graphics` 20 tasks for titles and moving graphics) on generated footage, with your own key, and grades the projects that come out: what is heard, cut words, pauses, captions, cuts on the beat, loudness. It repeats each task and says how sure the result is.
- `--no-skills`, `--no-helpers`, `--reviews` and `--helper-model` show what these are worth.
- `reframe agent compare` shows two results side by side to a person who does not know which is which, and counts what they prefer.
- `reframe agent eval-check` proves the graders without a model: each task's solution passes, and each of its mistakes is found for the right reason.

No results yet: nobody has run it with a real model.

### feat(agent): a reviewer that watches the edit with fresh eyes

**Area:** `feat(agent)`

- *Have the video reviewed with fresh eyes* under an answer, or asking for a review, sends a reviewer that did not make the edit. It brings back at most five notes, each with its place and one change, or says that the video is ready. The notes stand in the chat.
- *Have every first cut reviewed* in the AI settings does so without being asked. It is off, because it costs more and nobody has measured what it is worth.
- It is asked at most twice for one request, and it cannot change anything.

Not measured: whether videos get better by it.

### feat(app): helpers in the chat

**Area:** `feat(app)`, `feat(assistant)`

- The agent can send helpers: scouts that go through long footage, and drafters that make a version of their own. Each has a row with its task, what it does and what it reported. You can read every step, ask it something more, or stop it.
- A version waits as a draft. Look at it in the player, then use it with one undo step or discard it.
- *AI settings* has a second model for helpers. A cheaper one is often enough for reading.
- **Fixed:** changing to a model that reads no pictures in the middle of a conversation made every further request fail.

### feat(agent): helpers that make versions

**Area:** `feat(agent)`, `feat(tools)`

- The agent can send *drafters* that each make one version while it goes on: shorts from a long video, captions in other languages, another opening.
- A version waits as a draft. The agent looks at it, then applies it, keeps it as a project of its own, or throws it away. Applying is one undo step, and is refused where you changed the same thing meanwhile.
- `reframe agent run` uses them.

### feat(app): a video you like as an example

**Area:** `feat(core)`, `feat(app)`, `feat(tools)`

- Choose a video of the project under *Brief* that yours should be like. Its cuts, shot lengths, speech and loudness are measured on your device, and *check_edit* compares your edit with them. The agent is told not to use it as footage.

### feat(app): a brief for the video, and notes about your taste

**Area:** `feat(app)`, `feat(agent)`, `feat(assistant)`

- *Brief* above the chat says what the video is for: purpose, audience, length, what must be in it. The agent fills in what it understood and leaves alone what you set.
- Notes about your taste hold for every project and go with each new conversation. The agent may propose one when you state a rule, and shows your own words with it. It may also ask when your corrections by hand show the same taste again and again. Nothing is kept unless you press *Remember*.
- The notes are plain text in the settings. Deleting all of them deletes the file.

### feat(agent): a scout for long footage

**Area:** `feat(agent)`, `feat(cli)`

- For projects with ten minutes of footage or more, the agent can send scouts through the files. They bring back moments with exact times, and a time that does not exist in the file is sent back to them.
- `reframe agent run --helper-model <id>` gives them a cheaper model, `--helpers <folder>` adds helpers of your own.
- Fixed: a model that called a tool it was not offered, such as a question where nobody sits at the screen, could wait for ever.

Not measured yet: how much a scout saves.

### feat(core): drafts beside the project

**Area:** `feat(core)`, `feat(session)`

- A draft is a copy of the project that somebody else works in while you go on editing. It comes into the project as one undo step, together with what you did meanwhile.
- When both changed the same thing, nothing is applied, and you read what clashes. Nothing is ever merged by guessing.
- Unfinished drafts are still there after a crash. A project has 8 at most. Media files are never copied for them.

### feat(app): skills in the chat

**Area:** `feat(app)`, `feat(assistant)`

- Start a message with `/rough-cut`, `/captions` or another skill, and the agent works by it. The chat offers names while you type.
- *Skills* shows what each one tells the agent. Switch them on and off, write your own, import one from a file or an address, or let the agent turn a conversation into a draft that you change and save.
- A skill that comes with somebody else's project stays unread by the agent until you have opened it and agreed. If its text changes, you are asked again.

Not verified: on a real phone, where a skill can be written, pasted or loaded from an address, but not picked as a file.

### feat(app): check the edit with one press, and see what an agent really did

**Area:** `feat(app)`, `feat(session)`

- *Check the edit* in the project menu lists mistakes that can be measured, with their place and what usually helps. Picking one goes there. It needs no provider.
- Under every turn of the agent the chat tells what was recorded: the number of changes, whether the agent looked at or checked the result after its last change, and what it left open.

### feat(core): hand-drawn looks, marks, weather and running layers

**Area:** `feat(core)`, `feat(render)`, `feat(fx)`

- Any shape, text or picture of a graphic can look drawn by hand, with pen, marker, pencil or chalk, and shapes can be hatched. The lines can tremble.
- Underline, circle, box, highlight, cross out or point at a text or at single words of it. The mark goes along when the text moves or changes.
- Snow, rain, dust, confetti, sparks and bubbles, and layers that run by without a seam.
- Two effects: *Paper* and *Print*.

There are no buttons for the graphics yet: the hand editing of graphics (#112) brings them, and the agent can use them (#110). Not measured: how fast it is on a phone.

### feat(app): speak a message instead of typing it

**Area:** `feat(app)`, `feat(session)`

- The microphone in the message field writes down what you say, with the speech model on this device. The recording is not stored and not sent.

Not verified with a real microphone. Phones have no recording yet, so the button is not there.

### feat(app): point at things: notes on the picture, and names in a message

**Area:** `feat(app)`, `feat(core)`, `feat(agent)`

- Point at a place in the video, or drag a box, and write what should change there. Notes are saved with the project, can be undone, stay with their clip and are never in the export.
- Agents read the open notes and say what they did about each. You can open one again.
- `@` in a message names clips, media files, tracks, markers and notes. *Ask the agent about this clip* is in the clip's menu, and dragging over the ruler with Shift picks a part to ask or write a note about.

Not verified: touch on a real phone.

### feat(app): edit by chatting, with your own AI provider

**Area:** `feat(app)`, `feat(assistant)`

- A new *Chat* workspace: say what you want, watch the steps, approve exports, and undo or compare everything from one request. *Edit* is one click or `Ctrl+J` away and shows the same project.
- *AI settings*: choose Anthropic, OpenAI, Google Gemini, OpenRouter, a server of your own or a model on your computer. The key is kept in the system's key store. Nothing is sent until you agree to what goes where, and you can look at everything that was sent.
- Without a provider nothing changes: the app opens in *Edit* and makes no connection.
- *Other programs*: let Claude Code, Gemini CLI and others on your computer edit the open project. `reframe-app mcp --project <folder>` serves a project without a window.
- **New permissions:** the Android app asks for internet access, and the Mac App Store build may connect to the network. Both are for the provider you set up. There is still no server of ours, no account and no tracking.

Not verified: with a real provider or a paid key, on a real phone, and with the key stores of Windows and Linux.

### fix(agent): lose nothing when the app is closed in the middle of a request

**Area:** `fix(agent)`, `fix(ui)`

- When the agent does several things in one go, each result is saved as soon as it is there. Before, all of them were saved after the last one, so an app that was closed in between forgot what was already done.
- The agent sees which exports are finished, so it does not make a second one when it goes on.
- The *Rename* button in the project's rename dialog renames. Before, only the Enter key did.

Not verified: on a phone that ends the app by itself.

### feat(mobile): be gentle with a warm phone

**Area:** `feat(mobile)`, `feat(session)`

- When a phone gets warm or saves power, work ahead of time waits. What you asked for goes on.
- The app gives memory back when the phone runs short of it or when you leave the app, so the system has less reason to end it.

Not verified: on a real phone.

### feat(mobile): share a video into reframe on Android

**Area:** `feat(mobile)`

- *Share* in your gallery or file manager now offers *Edit in reframe*, for one or more videos, pictures and sounds. reframe asks whether to start a new project or add them to the open one, and copies nothing before that.

Not verified: on a real phone. The iPhone's share sheet does not offer reframe yet.

### feat(agent): a runtime for helpers

**Area:** `feat(agent)`

- Groundwork: the agent can give parts of its work to helpers that run beside it, each with its own budget and fewer rights, and that bring back a checked result. They survive a restart and stop with the agent.
- All requests to one provider now share a pace, so that agents do not run into its limits for each other.

No helper is part of reframe yet.

### feat(core): a brief says what the video is for

**Area:** `feat(core)`, `feat(agent)`

- A project can hold its purpose, audience, platform, length, format, tone, and what must or must not be in it. The agent fills in what it understands and works by it.
- What you set yourself the agent cannot change. Every change can be undone.
- The app has no screen for it yet.

### feat(app): download on-device models instead of copying files by hand

**Area:** `feat(app)`, `feat(session)`, `feat(agent)`

- Captions and cutouts ask to download the model they need, with its size and server. After a yes the download runs and what you wanted goes on by itself. Nothing is requested before.
- *On-device models* in the project menu lists every model, with its licence, and downloads, stops and deletes them. Whisper base, which makes fewer mistakes, is used when it is installed.
- When an agent needs a model, the chat shows the same question and the agent goes on after the install. The agent cannot answer it.
- A download goes on after a broken connection or a restart, comes only from known servers, and only the pinned file is installed.

Not verified: phones.

### fix(app): the app no longer takes all memory at rare moments

**Area:** `fix(app)`

- A mistake in Qt 6.9.3 could make the app hang, take all memory and stop, in any panel and only rarely. The app now avoids the part of Qt that has it. Versions of the app built with Qt 6.9.3 are affected, on every platform.

### feat(ui): edit graphics by hand on the player

**Area:** `feat(ui)`, `feat(core)`

- Double-click a graphic, a text or a sticker to work on its parts. Select, move, size and turn them, alone or together; things catch on edges, middles, equal gaps and the safe area. Double-click a group to go into it, Esc comes out.
- The new "Draw" tool has rectangle, ellipse, triangle, star, line, arrow, pen, text and picture, buttons to line up, spread, group and reorder, and the layers to name, hide, lock and drag.
- Text is typed on the picture, and single words can have a look of their own. The details show fill, gradient, line, shadow, text and place of what is selected.
- "Animations" works on the parts: pointing at one shows it on the player. Bars above the timeline show when each happens and can be dragged.
- Everything works by keyboard, and every drag is one undo step.
- What the camera moves is dragged as it is seen, and marks and masks go along into groups and copies.
- Fixed: in a narrow player, such as on a tablet, the row of buttons stretched the picture out of the window. The row breaks now.

### feat(app): templates that stay editable, and one video per row of a table

**Area:** `feat(app)`, `feat(core)`, `feat(cli)`

- The "Templates" tool has 15 graphics: titles, lower third, name tag, quote, big number, list, comparison, call to action, end card, logo reveal, callout, highlight box, progress and chapter card. They fit any frame shape and take the brand kit.
- What is meant to be changed has a name: words, numbers, colours, pictures, choices. Change it at any time; everything done by hand stays. "Detach" makes a plain graphic.
- Any graphic can be kept as a template of your own and shared as a file.
- A table makes many videos, one per row, from the app or with `reframe export --batch`. It can be stopped and goes on later. A row with a mistake is reported and makes no video.
- `reframe template` lists, adds, changes and saves templates.
- Gone: "Start from a template", which replaced the whole timeline, and its three templates.

### feat(app): brand kits

**Area:** `feat(core)`, `feat(session)`, `feat(app)`

- The new Brand tool gives a project its colours, fonts and shapes. Titles and captions that use them change together, and one undo brings the old look back.
- Eight kits to start from. Save your own, share it as a file, use it for every new project, or take colours from a picture. That happens on your device.
- The check of an edit notes colours and fonts that are not in the kit. An agent sees the kit and changes it only when you ask.

### feat(fx): rich text

**Area:** `feat(fx)`, `feat(core)`, `feat(render)`

- Parts of a text can have their own font, size, weight, colour or highlight. Text can have any weight, a gradient, several outlines, a box it shrinks to fit, evenly broken lines, or follow a path. Emoji are in colour.
- Numbers count up in the form they are written in, such as `$4.2M` or `1,204`.
- Twelve more fonts are included. Your own fonts can be imported into a project, unless their licence forbids a copy, and a project says which fonts are missing.

The app has controls for the weight, the box and the number of lines. The other settings are in the project format for now.

### build: one Qt version, and a setup that says what is missing

**Area:** `build`

- `cargo xtask setup` checks this computer and gives the command for everything that is missing, for the core only, for video or for the app. `cargo xtask run` starts the app.
- The Qt version is in one file, `.qt-version`, for all scripts, workflows and platforms.
- `cargo xtask ffmpeg` can download our FFmpeg build instead of compiling it, once builds are published. It trusts only the checksums in this repository.
- FFmpeg is found on every Mac and on Linux without setting a variable.
- A build without our FFmpeg stops with a clear message. Until now it could take the system's FFmpeg without a word.

Not verified: on a fresh computer, and the workflow that makes the FFmpeg builds.

### feat(agent): skills that teach an agent how to edit well

**Area:** `feat(agent)`, `feat(cli)`

- Ten built-in skills, from a rough cut to captions, sound and the final check. The agent reads one when a task calls for it, and `reframe agent run --skill <name>` starts with one.
- They use the open Agent Skills format, so you can write your own, and `reframe skill install` copies ours to Claude Code, Codex and others after showing every path.
- A skill that comes with a shared project does nothing until you have read and trusted it.

Not measured yet: how much each skill helps. The app has no settings for skills yet.

### feat(session): look an edit over for mistakes

**Area:** `feat(session)`, `feat(agent)`, `feat(cli)`

- `reframe check <folder>` finds gaps, black and frozen pictures, flashes, words that a cut goes through, distorted sound, music that drowns a voice, and text that is too small, too short, cut off or hard to see. With `--duration`, `--shape` and `--loudness` it compares the project with what was asked for.
- It also tells numbers about pace and rhythm, which are no verdict.
- Agents have the same as the tool `check_edit`.

Not verified: how often it is right on real edits. The app does not show it yet.

### feat(app): HDR projects and scopes

**Area:** `feat(app)`, `feat(engine)`

- *Canvas > Colours* switches a project to HDR and back. The player shows the result first, and a card says what changes before you apply it. Finer steps for 10-bit video and mixing by light are there too.
- *Colour > Show scopes*: a waveform, a vectorscope and a histogram of the picture in the player, in percent, or in nits for HDR projects.

Not verified: on a phone or a tablet, and by eye on real HDR footage.

### feat(app): see an HDR project in HDR

**Area:** `app`, `session`

- On a Mac, an iPhone, an iPad and on Windows, *Canvas > HDR picture in its own window* shows the player's picture with its real highlights on an HDR screen. Drag across it to compare with what a normal screen shows. The app says so when the screen is a normal one.
- *Mark what is brighter than white* draws stripes where a normal screen cannot show how bright the picture is.
- The player says that it shows an HDR project in normal colours.

Not verified: on any real HDR screen.

### feat(app): export in 10 bits and in HDR

**Area:** `feat(app)`, `feat(media)`, `feat(cli)`

- An HDR project can be written as HLG or HDR10, and any project with 10 bits, which keeps skies and gradients smooth. *Export > Colours* offers what this device can write in the chosen format, and can add a normal version beside the HDR file.
- HEVC (on Apple devices), VP9, AV1 and lossless MKV hold them. H.264 stays at 8 bits.
- On the command line: `reframe export --colors deep|hlg|pq`.
- Lossless HDR files that store red, green and blue directly are read with the right colours.

Not verified: on YouTube, a phone, a television or in other editors.

### feat(core): a LUT states which colours it is made for

**Area:** `feat(core)`, `feat(render)`

- A LUT can be marked as made for normal, HLG or PQ video, separately for what it expects and what it gives. The picture is converted for it.
- LUTs for normal video and for camera log give the same colours in an HDR project as in a normal one. Until now they got the values of the HDR picture.
- It is set under *Colour > Looks* when a look is selected.

### feat(core): choose how the colours of a project are calculated

**Area:** `feat(core)`, `feat(render)`, `feat(media)`

- A project can calculate in more than 8 bits, blend by light instead of by stored values, or be an HDR project that keeps the highlights of HLG and PQ video. It is one step to undo, and no clip changes.
- A 10-bit gradient keeps its 1,024 levels. Text and photos in HDR projects have the 203 nits of a white sheet.
- Existing projects look the same. HDR files and HDR on screen follow in #144 and #146; until then HDR projects are shown and exported in normal colours.

### feat(session): footage is read once and remembered

**Area:** `feat(session)`, `feat(agent)`, `feat(ai)`

- What is said in a media file, its shots and what can be measured in its sound are worked out on the device and kept in the project's cache. Captions for a file that was read before appear at once.
- For agents: `get_transcript` reads speech without adding captions and names words that a cut goes through, `find_media` finds spoken words with times to cut at, `look` can show one picture of every shot, enlarge a part of the picture and be more or less detailed.
- `listen` has no limit of 30 minutes any more and needs far less memory.
- The language of a file is found out once instead of for every sentence, so a short sentence is no longer taken for another language.
- Long work goes on where it stopped.

Not verified: on a phone, and with the installed speech model on long recordings. The app does not look through footage ahead of time yet.

### feat(agent): an agent that edits by request, from the command line

**Area:** `feat(agent)`, `feat(cli)`

- `reframe agent run "Shorten the intro and add captions" --project <folder>` edits a project with a model of your choice and your own key: Anthropic, OpenAI, Google Gemini, OpenRouter, or a model on your own computer.
- Everything it does for a request can be undone together. It stops at limits for time, steps and money.
- The app does not have it yet.

Not verified: with a real provider. All tests use a scripted model and a local server.

### feat(cli): `reframe mcp` lets other agents edit a project

**Area:** `feat(cli)`

- Claude Code, Codex, Gemini CLI, opencode and others can edit a project folder: look at it, cut, add text, transcribe and export. Each of their turns can be undone as one thing.
- They reach only the project. They cannot name other files, and what they export goes into the project's `exports` folder.
- How to set it up: *Connect an Agent* in the wiki.

Not verified: a full edit by a real client. Claude Code, Gemini CLI and opencode connect and read the tools.

### feat(agent): the tools an agent edits with

**Area:** `feat(agent)`

- Groundwork for the built-in agent and for connecting other agents: 13 tools to read a project, look at pictures, listen, edit, transcribe and export. The wiki lists them in *Agent Tools*.

Nothing uses this in the app yet.

### feat(core): edits remember who made them

**Area:** `feat(core)`, `feat(session)`

- Groundwork for the built-in agent. Everything it does for one request can be undone together, and the project as it was before is kept in the project folder, also after a restart.
- The agent cannot overwrite something you changed while it worked.

Nothing uses this in the app yet.

### feat(core): graphic clips, a vector scene in one timeline clip

**Area:** `feat(core)`

- A new kind of clip holds shapes, paths, text, pictures and groups, each still editable. It is moved, trimmed and faded like any other clip.
- Nodes hold on to an edge, the middle or both sides, so a graphic made for 16:9 also works in 9:16. Text can be kept in the safe area.
- Text clips and picture stickers can be turned into graphics.
- Path data is read by the parser from OpenDesigner.

Not drawn yet: that is #108.

### feat(engine): effects, filters and blending on high-precision and HDR pictures

**Area:** `feat(engine)`, `feat(fx)`

- Every effect, filter, blend mode, transition and scaling step now also works on pictures with 16-bit samples, normal and HDR. Highlights brighter than white are kept.
- Blurs, distortions and transparency can be calculated in linear light, which looks more natural.
- Nothing changes in existing projects: 844 test pictures are the same, byte for byte. No project can choose the new pictures yet; that follows in the next step of #143.

### feat(core): animations that survive moving, stretching and splitting

**Area:** `feat(core)`, `feat(render)`, `feat(session)`

- An animation is stored as what happens and when, not as keyframes. Move, resize, trim, split or speed up a clip and it still comes in and goes out in the right place.
- New ways in and out: rise, fall, pop, blur and wipes. New loops: drift and wiggle. In the project file also: drawing an outline, typing, following a path, turning into another shape, and moving with a sound.
- Several animations can lie on top of each other, follow one another, and move children, letters, words or lines one by one.
- New eases: back, elastic, bounce, steps, springs and more. Any animation of a place, size, turn or opacity can become keyframes.
- Projects with the older animations look the same.

The app shows the new presets in its Animations panel. Everything else is for files and tools until graphics can be edited by hand.

### fix(core): charts with very long numbers

**Area:** `fix(core)`

- Numbers beside an axis that are nearly as long as the chart is wide are written smaller. They pushed the chart out of its box.

### feat(app): charts

**Area:** `feat(core)`, `feat(render)`, `feat(session)`, `feat(app)`

- The new Charts tool turns a table into a chart: bars, lines, areas, a donut, progress, a big number, a table, points or a race. Type the numbers, or paste them from a spreadsheet or a CSV file.
- A chart keeps its numbers. Change one and the chart follows. It grows when it appears, and it can move from one set of numbers to another.
- Bars begin at zero, an axis that does not says so, and labels never overlap.

### feat(render): graphics are drawn, and clips can have motion blur

**Area:** `feat(render)`

- Shapes, gradients, outlines, text, pictures, shadows, blur and mattes of a graphic clip appear in the player and in exports, on the device and without a GPU. Zooming in keeps them sharp.
- What stands still in a graphic is drawn once, so a large chart with one moving part plays smoothly.
- `set_motion_blur` blurs a clip along its movement, as a camera does. The app has no control for it yet.

Not verified: the speed on a phone.
- Nothing changes in existing projects: 844 test pictures are the same, byte for byte.

### perf(render): exports are about three times as fast

**Area:** `perf(render)`, `perf(media)`

- Decoding, drawing and encoding run at the same time, and several frames are drawn at once. A 1080p video with one layer takes a third of the time, 4K as well.
- Layers hidden behind a full-screen video are not drawn. Stills and titles that do not move are drawn once.
- Colour conversion of each picture uses several processor cores, which also makes the preview faster.
- Slow motion works out the movement between two pictures once instead of for every picture between them.

Not verified: phones, and how warm they get.

### perf(audio): playback starts at once, however long the project is

**Area:** `perf(audio)`, `perf(app)`

- Sound is prepared a few seconds ahead instead of for the whole project. On a 60-minute project Play took up to 0.4 seconds and now takes about 0.01.
- An edit while it plays does not interrupt the sound. A changed volume is heard after 60 ms.
- Memory for sound stays below 100 MB, in playback and in exports.
- Noise reduction, voice effects and loudness of a clip are worked out in the background. Until then the clip plays without them, and the player says *Preparing sound effects*.
- When sound comes late, the picture no longer stops with it.
- Playback limited loud passages twice and so sounded a little different from the export. Now it is the same.

Not verified: phones, and Bluetooth devices with long delays.

### perf(core): importing no longer freezes the window

**Area:** `perf(core)`, `feat(app)`

- Files are imported in the background, with progress and Cancel in the media panel. Editing and playback go on.
- On APFS, Btrfs and XFS a file is cloned instead of copied: a 10 GB recording is there at once and takes no extra space.
- Importing a file that the project already has uses the one that is there.
- An import that does not fit on the disk is refused before it starts, and a cancelled one leaves nothing behind.
- On phones the picked file is moved into the project instead of being copied a second time.
- Opening a project reads its files in the background.
- A phone does one heavy job at a time (export, proxies, captions from speech, smart tools) and says which one is running.

Not verified: phones, Btrfs and XFS, and free space on Windows, where a full disk is noticed only while copying.

### fix(core): stabilization no longer fills the project file

**Area:** `fix(core)`, `feat(app)`

- What stabilization and flicker removal measured is kept in the folder `analysis` beside the project. An hour of stabilized video used to add over 20 MB to the project file and now adds less than 1 KB.
- The folder can be deleted. The app measures again in the background, and does the same when a clip is made longer than what was measured. Until then Smart tools says so and an export waits.
- Clips cut from one recording share the measurement, so stabilizing the second one is immediate.
- Stabilization has a strength, and it and flicker removal can be switched off in the inspector.
- A clip can be trimmed or split while it is being stabilized.
- Projects from version 1.1 and older are measured again when they are opened.

Not verified: videos longer than a few seconds.

### feat(media): iPhone photos, and a switch for HDR conversion

**Area:** `feat(media)`, `feat(core)`, `feat(app)`

- HEIC photos can be imported. Before, they had to be saved as JPEG first.
- Photos taken in Display P3 or Adobe RGB show their real colours instead of dull ones.
- A clip from an HDR video has the switch **Convert HDR to normal colours** in the inspector. Switch it off for files that are labelled HDR but are not.
- The project file notes the colour labels of each video.

Not verified: photos from many phone models. The test photos are drawn and were written by macOS.

### feat(app): linked clips, groups, and titles that stay with the picture

**Area:** `feat(core)`, `feat(app)`

- Sound separated from a video stays linked to it. Cutting, trimming, moving, changing speed or deleting one does the same to the other. **Keep these clips in sync** links clips by hand, for example a video and its microphone recording.
- Hold Alt while dragging, or switch off **Edit linked clips together**, to edit one alone. Trimming alone makes the sound start before or after its picture without losing sync.
- A clip that is out of sync shows by how much. **Bring back in sync** fixes it.
- **Move these clips together** makes a group: a title, its background and its sound move as one. A group can be inside another.
- New titles, stickers and markers keep their place on the main clip under them, so an earlier cut no longer shifts them against the picture. It can be switched off for each.
- The menu entry "Follow what is under it" is now called **Track the motion under it**.

Not verified: phones. Sound that was separated in an older project is not linked until you link it.

### perf(render): previews that decode only what they show

**Area:** `perf(render)`, `feat(app)`

- The preview converts pictures at the size they are shown. 4K at half size takes 27 ms per frame instead of 73, 1080p at half size 8 instead of 20.
- When the picture stands still it is shown exactly as it will be exported, whatever the preview quality.
- When a project is too heavy to play, the preview lowers its quality step by step and says so. If that is not enough, it offers to make small copies of the videos.
- The next frame and the next clip are read ahead, so cuts do not stutter.
- A blur is as strong in a small preview, and with small copies, as in the export.

Not verified: phones, and 4K playback on an idle reference laptop.

### perf(ui): a timeline that stays quick with hundreds of clips

**Area:** `perf(ui)`, `perf(session)`

- Moving the playhead, selecting and zooming no longer send the whole timeline to the interface again. In a project with 500 clips a playhead step went from 244 KB to 0.4 KB, and changing a clip sends that clip only.
- Waveforms are drawn for the part of the clip that is on screen, one bar per pixel, so they stay sharp at any zoom. Before, a clip had at most 600 bars however long it was.
- Zooming a timeline of 500 clips takes about a third of the time per step.

Not verified: the frame rate on a phone.

### fix(core): captions stay in sync when you cut

**Area:** `fix(core)`, `feat(app)`, `feat(cli)`

- Captions made from speech now belong to the clip that says them. Cutting, trimming, moving, removing pauses, changing speed or deleting an earlier clip no longer puts them out of sync. Before, they kept their place on the timeline while the sound moved.
- Trimmed words disappear and come back when the clip is extended again. A clip cut inside a caption shows the words it still says.
- **Attach captions to clips** in the Captions panel does the same for imported subtitles and older projects. It first says how many captions will move with a clip, be shortened or stay.
- A correction reaches every clip cut from the same recording. Changing a word keeps the times of the others.
- Subtitle files match what is on screen.

Not verified: a real transcription, which needs the speech models.

### perf(render): smooth playback of two clips from one recording, and less memory

**Area:** `perf(render)`, `perf(media)`

- A crossfade, picture-in-picture or duplicate of the same video no longer makes playback stutter. Layers of one file used to pull one decoder back and forth on every frame.
- Video layers are decoded at the same time instead of one after another.
- At most 8 video decoders stay open (4 on phones), however many files a project has. Decoded pictures share one limit of 256 MiB (96 MiB on phones).
- When a hardware decoder fails or is taken away, the clip goes on in software instead of showing an error.

| 1080p, time per frame | Before | After |
|---|---|---|
| Two layers from one file | about 150 ms, growing as it plays | 25 ms |
| Two layers from two files | 39 ms | 24 ms |
| Three layers | 60 ms | 27 ms |

Measured on an M2 Pro in use for other work, old and new builds in turns. Seeking to random places takes as long as before.

Not verified: the phone limits on a phone, and a real loss of a hardware decoder.

### refactor(session): the editor runs without its window

**Area:** `refactor(session)`, `feat(cli)`, `test`

- The editor session (the open project, its named actions, previews, exports and jobs) is its own crate, `reframe-session`, without Qt. The app is a window onto it.
- `reframe smart` runs the same actions as the app's Smart panel instead of its own copies. **Changed commands:** `beats`, `silence` and the new `scenes` take a *clip* instead of a file, and their markers land where the clip plays that moment, also after trimming, moving or a speed change. Before, they were placed at the file's own times. `scenes` replaces `autocut`. New: `remove-silences`.
- Long and large videos are analysed at a smaller size instead of being refused.

### fix(build): the Windows download no longer contains Qt's QML debugger

**Area:** `fix(build)`, `test(app)`

- The first package built with the licence check failed it: five debugger plug-ins without a licence text were inside. Nothing used them, and they are left out.
- The scripted window session finds the system's fonts on Windows. All of its 743 checks passed there, but a warning about missing fonts failed the nightly run.

### feat(agent): talk to the user's own model provider

**Area:** `feat(agent)`

- New crate `reframe-agent`, model layer only: streamed conversations with tools, pictures and reasoning through Anthropic, OpenAI, Gemini and any OpenAI-compatible server (OpenRouter, Ollama, LM Studio, vLLM). Nothing in the app uses it yet.
- Reasoning items return byte for byte, a request is never repeated after its first event, and a blocked stream stops at once when cancelled. The key never appears in an error or in debug output, and addresses that would expose it are refused. Tested against a loopback server; not yet confirmed with real keys ([Agent Crate](docs/wiki/agent-crate.md)).

### feat(update): updates must be signed by the owner

**Area:** `feat(update)`, `feat(build)`, `docs(wiki)`

- An installed app downloads an update only when `SHA256SUMS.txt` carries an Ed25519 signature, for exactly that version, by one of two public keys compiled into the app. Before, anyone able to publish a GitHub release could send any program to everyone who had turned updates on.
- `cargo xtask release-key new|sign|check` creates keys outside the repository and signs. `scripts/sign-release.sh` checks a draft release's checksums and build provenance on the owner's computer, signs it and publishes it.
- Releases start as drafts, with GitHub's build provenance for every package. A tag whose app lacks the update keys is refused before anything is built. The Rust version is pinned in `rust-toolchain.toml` for everyone, CI included.
- `docs/wiki/store-release.md` explains losing and replacing a key, and compares ways to sign the Windows program. Neither the real keys nor a Windows certificate exist yet; both are the owner's to create.

### feat(core): projects survive newer versions, and colours can be animated

**Area:** `feat(core)`, `feat(render)`, `feat(app)`, `docs`

- **Colours and switches take keyframes.** A title's text colour can change over time, evenly to the eye, and a clip can be mirrored from one moment on. Before, only numbers could be animated.
- **An unknown effect no longer stops the picture.** A project with an effect, filter, transition, animation or voice effect that this version lacks opens, says so, and keeps that part unchanged for the app that has it.
- **Projects can carry other programs' data.** `extensions` on a project, a file or a clip is written back unchanged through every edit.
- **A missing file keeps its place.** The project remembers each file's length, size and frame rate, so the timeline is right even when the file is gone.
- **Your old project file is kept.** The first save in the new format leaves a copy beside it, for example `project.v6.json`.
- The format is published as a JSON Schema for other tools: `docs/schema/project-v7.schema.json`.

Not verified: opening a v7 project in a later version, since there is none yet.

### fix(core): undo takes back a whole gesture

**Area:** `fix(core)`

- A gesture that touched more than one part of the project (two tracks, the name and the canvas, a new marker) kept only its first edit's inverse, so one undo restored part of it or failed with `IdBeyondCounter` and stayed stuck. `History` now merges the inverses (`Patch::absorb`): each part keeps its oldest value. A merged step's weight is counted again, so the history limits hold. A property test undoes and redoes random edit sequences under one gesture.

### ci: tests run on GitHub for every pull request

**Area:** `ci`, `build`, `docs`

Pull requests run clippy and the tests on Linux, Windows and macOS, the FFmpeg media, render and CLI tests and the Qt shell tests on Linux, and `cargo deny`. Jobs a change cannot affect are skipped (`scripts/ci-scope.sh`), and one job, `CI passed`, sums up the rest. Actions are pinned to commits. The release tag waits for the same checks. A nightly run covers the Qt shell on Windows and macOS, the Android build and the property tests with 50 times their usual cases (their counts were fixed in code, so `PROPTEST_CASES` had no effect; `PROPTEST_FACTOR` multiplies them). The pre-commit hook now runs fmt and clippy only. Hardware and sound-device tests are `#[ignore]`d and run by the owner.

The first run found a real fault: `scripts/build-number.sh` could give two builds the same store number on Ubuntu 26.04, because two allocators held its `mkdir` lock at once. The lock is now one file that bash creates exclusively.

Two more faults that only Linux and Windows builds had:

- The Windows and Linux releases were built with Qt 6.8.3, which lacks the `SafeArea` the interface uses, so menus, dialogs and the start page logged errors. They now use Qt 6.9.3, like the phone builds.
- Optimised files of very small videos failed on computers without a hardware encoder, because OpenH264 takes no side under 16 pixels. They are no longer made smaller than that, and an export below it says why it cannot be done.

Not verified: that a pull request with a warm cache finishes within 20 minutes, and the nightly macOS and Android jobs, which GitHub had no macOS computer free for.

### docs(repo): code from others waits for a settled agreement, and a check enforces it

**Area:** `docs(repo)`

- `CLA.md` says in plain words what a contributor gives and keeps. `CONTRIBUTING.md`, the pull request template and the README say that code from others cannot be merged yet; issues, ideas and test reports are welcome.
- New check **Contributor agreement**: fails while an author of a pull request is missing from `.github/agreements.txt` (account names only). It runs from `main` and never checks out the pull request. Tested by `scripts/tests/test-check-agreement.sh`.
- `LICENSING.md` compares the three options for the owner and a lawyer; `MAINTAINERS.md` says who can release and what happens if the owner is unavailable. The choice itself is still open.

### fix(core): stabilization stays with the picture when a clip is cut

**Area:** `fix(core)`, `feat(core)`

- Stabilization and flicker removal were stored per frame of the clip, so splitting, trimming, changing speed or reversing it applied the correction of another frame. They are now stored by the time in the source video and stay with the picture they were measured on.
- Project format v7. Older projects are upgraded on opening: results that still fit are kept, and clips where they no longer do are named on opening, in Smart tools and in `reframe info`, to run the tool again. Not detectable: a v6 clip whose start was trimmed by as much as its end was extended after the analysis.

### fix(media): iPhone HDR videos are no longer overexposed

**Area:** `fix(media)`

- Videos recorded in HDR (HLG from iPhones, Dolby Vision 8.4, HDR10) or in wide colour (BT.2020, Display P3) are converted to normal colours in the player, exports, thumbnails, proxies and smart tools. Eight test patches stored the way an iPhone does it match Apple's own conversion within 6 levels, greys within 2, with software and with macOS hardware decoding. Other videos do not change.
- Optimised files of such videos have to be made again: the old ones were overexposed and are no longer used.
- Dolby Vision files without an ordinary picture inside (profile 5) are refused on import with the reason. A switch per clip for files with wrong labels follows with the next project format.

### fix(build): every download carries the licences of what is inside

**Area:** `fix(build)`, `feat(app)`

- Packages now have a `licenses/` folder with the texts for reframe, Qt, FFmpeg and its codecs, fonts, icons, system libraries and every Rust crate. Downloads up to 1.1.2 had none. `cargo xtask licenses` generates it, and packaging fails when a library inside has no text or a crate has a licence we do not allow.
- **More actions, Licences** shows the texts in the app, offline, with search. Phone builds have them compiled in.
- `scripts/check-qt-licenses.sh` also finds programs that link a GPL-only Qt module, and no longer removes Qt's print plug-in on macOS by mistake.

### feat(bench): `cargo xtask bench` measures seek, playback and export speed

**Area:** `feat(bench)`, `feat(render)`, `feat(app)`, `feat(xtask)`

`cargo xtask bench` runs 25 timing cases (seeking, playback with several layers and a title, export at 1080p30, 4K30 and 4K60, editing and import) and prints a report that says whether each measured roadmap budget is met. Test media is generated on each run, and the report warns when the machine is busy.

A first baseline from an M2 Pro is in `docs/wiki/benchmarks.md`. It names the slow places: two cuts of one recording on screen take five times as long as two files, a smaller preview is hardly faster, and export runs at 1.5 times real time in 1080p and 0.2 times in 4K60, below the goals of 2 and 1.

**Not verified:** an idle machine, a phone, dropped frames while playing, start-up time and the timeline's frame rate.

### fix: everything the editor offers works; phones can start a project

**Area:** `fix(app)`, `fix(ui)`, `fix(render)`, `fix(audio)`, `fix(media)`, `fix(cli)`

An audit of every feature, by session tests, sample and pixel measurements, and real mouse and keyboard input in the macOS app in a VM.

**Projects**
- On iOS and Android the first import asked for a project folder, which those systems do not offer, so nothing could be edited. Projects are now kept in the app's own storage, picked media goes on the timeline, going to the background saves, and a project can be deleted from its card.
- "Save as" works for a saved project: it copies the project and its media and goes on in the copy.
- Closing the window or leaving a running export asks first; discarded edits no longer come back as a recovery; panel sizes are remembered.

**Player and timeline**
- A tap in a dialog or a menu also reached the window behind it and could start playback or clear the selection.
- The handles sit on what is drawn: text and stickers at their own size, masks inside a cropped or turned clip, keyframed clips. The outline of a linear, mirror, heart or star mask is the shape that is cut. Small items can be grabbed, and one drag does one thing.
- Clips move as a group, keep their order on the packed main track and are trimmed no further than their media; a dragged slider or field follows undo and other changes.
- New: loop, crop mode, full screen, preview quality, clip, track and marker menus, grouping.

**Looks, text and sound**
- New controls: colour looks, curves and colour ranges, camera moves, speed-curve and text-animation pickers, installed fonts, effect order, transition length, canvas size and frame rate, follow motion, templates.
- The eyedropper takes the clip's own colour, not the one after the key or a look.
- Sliders in the side panels had no track to drag.
- Speed curves faster than 4x or slower than 0.25x failed to export and every curve clicked four times a second. Aligned text was drawn off centre. Stabilization was wrong on canvases of another size than the clip.
- BMP, TIFF and AIFF files import; HEIC is refused with the reason.

**Teleprompter and voice-over**
- The teleprompter scrolls by itself, so it works without footage and to the end of the script, and records while you read.
- Voice-over takes any microphone. Before, only one offering 48 kHz mono worked. Playback likewise adapts to mono, multichannel and other-rate outputs. Takes are kept whole and placed where recording started. The macOS app asks for the microphone.

**Smart tools and export**
- Smart tools run in the background with progress and cancel; before, a long clip froze the window.
- One export form on every device with all formats, sizes, frame rates, range, loudness, cover and upscale; the save panel suggests the project's name. An export cannot overwrite a file of its own project.
- CLI: `export --upscale` and `--size` are refused together.

Not verified here: Windows, Linux, real phones and tablets, a physical microphone and speakers.

### fix(ui): the Windows app has an icon; panels keep their content off the edges; scroll bars stay out of the way; a designed installer

**Area:** `fix(ui)`, `fix(app)`, `fix(build)`

- `reframe-app.exe` carried no resources, so Explorer, the Start menu, the taskbar and Alt+Tab showed the generic executable icon. `build.rs` now compiles `assets/brand/reframe.ico` (16 to 256 px, from the favicon master) and a version block into the Windows executable with `embed-resource`; Task Manager and the file's Properties say "Reframe" and the version.
- Panel content (Media, Details, Captions, Teleprompter and every tool panel, desktop, tablet and phone dock) sat flush against the panel border: `SlotHost` now insets it by the theme's panel padding on the left, right and bottom.
- `ThemedScrollBar` appeared on any panel whose content overflowed by a fraction of a pixel, which fractional display scaling (125%, 150%) does on Windows, and was always drawn. It now needs more than 2 px of real overflow, rests as a 3 px line and grows to 6 px while hovered, dragged or scrolling.
- The Windows installer is redesigned: a branded welcome and finish page (graphite ground, the mark, wordmark and a timeline cut by a playhead, at 100% and 200% scaling), the Reframe icon on the setup, the header tile, the Start menu and desktop shortcuts, a license page, a larger wizard, no ready page, the desktop shortcut on by default, running copies closed during an update, and support, update and version links. The wizard art is generated by `scripts/brand-assets.sh`.
- Guarded: the scripted UI session (`TestShell.panelEdges`) builds the editor shell at 1280x720, 1093x614 and a tablet width with real Media and Details panels and fails when any text or button sits within 4 px of a panel border or a panel that fits shows a scroll bar; it caught the old behavior when the fixes were reverted. It also ran once with `QT_SCALE_FACTOR=1.5`.
- Not verified here: none of this was run on Windows (the build host was macOS); the icon, the installer and the scroll bars need a look on a real machine, at 100%, 125% and 150% scaling.

### fix(app): no console window beside the Windows app

**Area:** `fix(app)`

- Release builds on Windows were console-subsystem executables: a terminal opened with the app, and closing it closed the app. They now use the GUI subsystem, so no terminal opens. Debug builds keep the console. Linux is unaffected: the desktop entry has `Terminal=false`; only an app started from a terminal ends with it, as for any program.

### fix(ui): segmented controls follow the project; auto-cut names its mistake

**Area:** `fix(ui)`, `fix(app)`

- `Segmented`, `TabStrip`, `RadioGroup` and `ToolRail` assigned their own `current` on a pick, which removes a host's binding: after the first click they stopped following the project (undo, opening another project, a refused pick). They have a `selection` property for host-driven state; the control follows it and snaps back when the host does not accept a pick. Every panel that bound `current` to state now binds `selection` (Animations, Captions, Export dialogs and sheet, Inspector frame rate, Curves, Transitions, Canvas, tool rail). Without `selection` the controls behave as before.
- Auto-cut with a video as the music failed with "clip 56 is on a track of the wrong kind for its content" after planning the cut; the music goes on an audio track, which takes sound files only. It now says "<name> is not a sound file; pick the music track to cut to" before doing anything.

### fix(media): name the encoders and the size when an export cannot start; two UI fixes

**Area:** `fix(media)`, `fix(app)`, `fix(ui)`

- #68 refused every H.264 frame above 9.4 megapixels. That was wrong: H.264 levels go up to 8192x4320 and one machine's encoders failing does not make a limit for every platform. The cap is removed. When every encoder candidate refuses to open, the error now says which ones were tried, what each reported, and the frame size (`MediaError::EncoderRefused`), so a platform limit shows up as that platform's limit. In the macOS 27.2 VM, 5760x3240 is refused by `h264_videotoolbox` and `libopenh264`; 3840x2160 works.
- A failure with the same text as the previous one (clicking Record voice-over twice with no microphone) raised no second toast because the `message` property did not change. `EditorState` counts failures and the editor clears the property before republishing a new one.
- The Teleprompter font-size slider had no label; it reads "Font size".

### fix(ui): export size limit, canvas image background, caption file suffix

**Area:** `fix(ui)`, `fix(media)`

- A 3x or 4x classical upscale of a 1080p canvas (5760x3240, 7680x4320) failed after a few seconds with `avcodec_open2: Unknown error occurred`. (The H.264 size cap #68 added for this was wrong and is gone; see the entry above.)
- Canvas panel: choosing **Image** with no image in the media pool left the selector on Image while the background stayed Blur. The selector now follows the project, and a hint says to import an image. The ratio grid no longer floats below its label when the panel is taller than its content.
- Exporting captions adds the format's extension (`.srt`, `.vtt`, `.lrc`, `.ass`) to the file name when the name has none.

### fix(ui): the 1.5x classical upscale works

**Area:** `fix(ui)`

- The desktop export dialog stored the upscale factor in an `int` property, so choosing 1.5x became 1 and the export was written at the canvas size with the resolution choice still enabled. The property is a `real` now. Found in a macOS 27.2 VM by exporting with 1.5x and reading the size with `ffprobe`.

### fix(app): the recent projects show on launch

**Area:** `fix(app)`

- The Media panel listed no recent projects until a project was opened or saved: the window sets the config directory after the editor publishes its first snapshot, and nothing republished the list. `EditorState::set_config_dir` now marks the project snapshot (which carries `recent`) changed. Found by a second desktop pass in a macOS 27.2 VM.

### docs(wiki): testing the macOS app in a Tart VM

**Area:** `docs(wiki)`

- New page [VM Testing](docs/wiki/vm-testing.md): boot a macOS VM headless, drive the real app with mouse and keyboard over VNC, find controls through the accessibility tree, send the bundle in as a tarball and read exports with `ffprobe`, all without using the host desktop. Lists the input quirks measured on a macOS 27.2 guest and what a VM cannot show. `AGENTS.md` points to it.

### fix(ui): bugs found by a full desktop test in a macOS 27 VM

**Area:** `fix(ui)`, `fix(app)`, `fix(ai)`, `fix(build)`, `docs(wiki)`

- Details panel scrolls with the wheel (it is a `ScrollArea` now); its checkboxes are no longer hidden under the scroll bar; the tool rail's collapse chevron no longer overlaps the last tools.
- Animations lists its presets (`replaceAll` is not available in QML's JS engine); the Chroma key switch works; the Canvas panel highlights the current ratio; a tall canvas (9:16) no longer paints over the player's transport controls; caption cue rows keep the timecode off the text; registry ids show as labels (`Color dodge`, `Linear`).
- Smart tools uses the themed controls, drops the duplicate heading, confirms each action in a toast, and enables Stop and Cancel voice-over only while recording.
- Export: failures and cancellations show a toast (an MP4 cover frame in a MOV used to fail silently), and the progress bar is in the top bar on every tool. The resolution choice is disabled while a classical upscale is on, because the upscale sets the output size.
- Opening a project that a crashed session left edits for asks to recover or discard them; before, edits were refused with no way to answer from the UI.
- Recent projects with the same title show their folder name. The Media toolbar wraps instead of clipping its **Included with Reframe** button.
- Rebinding a shortcut captures the next key press.
- Slow motion solves optical flow on a frame reduced to at most 960 px on its long side and scales the flow back up; a half-speed 1080p clip no longer takes minutes per second of video to export. `InterpConfig::analysis_side` sets the cap.
- `scripts/package-macos.sh` ships `QtQuick/Templates` metadata, the SVG image plug-in and `assets/packs`; with Homebrew's Qt the bundle did not start, drew no icons and listed no starter packs. The packs are found in `Contents/Resources`. The selftest log check also fails on `not found` and `Unsupported image format`.

### chore(repo): version 1.1.0, Windows setup.exe

**Area:** `chore(repo)`, `feat(build)`, `docs(wiki)`

- `[workspace.package] version` is now `1.1.0` (`Cargo.lock` refreshed). The 1.0.0 GitHub Release is replaced by 1.1.0; the store builds take the new version as `CFBundleShortVersionString` and the Android `versionName`.
- The Windows release gains `Reframe-windows-x86_64-setup.exe`, a per-user Inno Setup installer (`scripts/windows-installer.iss`) built by `scripts/package-windows.sh`, which installs it silently and runs `--selftest` from the install folder. The zip stays: the in-app updater downloads it by name. Not code-signed.

### feat(app): add generated starter asset packs

**Area:** `feat(app)`, `feat(audio)`, `feat(media)`, `docs(wiki)`

- Added a deterministic Rust generator and committed LUT, synthesized WAV, original-geometry sticker and template packs with per-pack provenance; the manifest enforces the 2 MB audio and 4 MB total pack budgets.
- The Media panel's Included with Reframe menu imports WAV, PNG and LUT files through the normal undoable media import path. Templates remain plain operation files.
- `cargo test -p reframe-xtask --test starter_assets`, `cargo test -p reframe-media --test bundled_packs` and the app session/UI tests verify generated files, real loader decode, import and picker behavior.

### feat(app): update from GitHub Releases

**Area:** `feat(app)`, `feat(build)`, `docs(wiki)`

- New crate `reframe-update` and an Updates dialog (More actions > Check for updates) for the Windows zip and the Linux AppImage: reads the latest release, downloads the package, checks its SHA-256 against the release's `SHA256SUMS.txt`, replaces the install and restarts. Checking is off until the user opts in; macOS, iOS and Android never link the HTTPS stack and keep updating through their stores.
- `scripts/package-windows.sh` writes `reframe-package.txt` so only a release package, never a `target/` build, can be replaced. No detached signature yet: see [Update Crate](docs/wiki/update-crate.md#trust).

### docs(repo): tighten the CLA and store-distribution wording

**Area:** `docs(repo)`

- `LICENSING.md` no longer implies LGPL Qt is covered by the Owner's grant: dependencies keep their own licences. `CLA.md` drops the patent-termination sentence (it ended the wrong party's rights) and lists it as an open point for counsel. The copyright grant (section 2) now goes to the Owner only; other recipients get contributions under the distribution licence.

### feat(app): add project-backed teleprompter and bilingual caption lanes

**Area:** `feat(app)`, `feat(core)`, `feat(render)`

- Add docked/full-screen text scrolling and undoable, project-saved script settings; the recording hook remains an optional seam and camera preview is out of scope.
- Add styled caption lanes with separate SRT import/export and stacked rendering. Translation is not included.
- Format migration sequencing: merge AudioDucking v4, then TimelineUI v5, then this feature; renumber this migration during rebase onto those changes.

### feat(core): add procedural camera-motion presets

**Area:** `feat(core)`, `feat(cli)`, `feat(app)`, `docs(wiki)`

- Added nine duration-scaled camera moves (push/pull, four pans, drift, Ken Burns and deterministic handheld shake). They expand into validated `set_keyframe` batches, preserving the existing operation format and one-step undo; no project-format bump.
- Added `reframe camera` and app session actions plus the `camera_presets` registry. No QML picker was added because the clip tools have no existing animation/transition picker pattern to extend.
- Added known-answer, hostile-input, undo, app session, CLI and render-movement tests.

### feat(app): complete clip inspector editing controls

**Area:** `feat(app)`, `docs(wiki)`

- Wire canvas background/aspect, transition-out, clip animations, chroma key, mask shape and parameters, effect parameters/keyframes, caption cue editing, and player transform/mask handles through the app session.
- Add session coverage for project state, undo, effect rendering, stage geometry, and caption save/reload.

### feat(app): expand export options

**Area:** `feat(render)`, `feat(cli)`, `feat(app)`, `docs(wiki)`

- Export supports classical Lanczos-3 plus edge-aware sharpening upscale, CRF/bitrate selection, and an MP4 attached-picture cover selected at the first frame or a timeline tick; other containers are refused.
- CLI exposes `--upscale`, `--crf`, `--bitrate` and `--cover`/`--cover-at`; desktop and phone export sheets expose rate control, upscale and cover options.
- Tests cover upscale dimensions, rate-control direction, attached-picture probing, and app-session export decoding.

### docs(repo): contributor licence agreement and store-distribution note

**Area:** `docs(repo)`

- New `CLA.md` (draft, needs legal review), `LICENSING.md`, a CLA checkbox in the PR template, and CONTRIBUTING and README links. MPL-2.0 stays the public licence; the GPL-only bans stay.

### feat(audio): classical vocal modes and automatic ducking

**Area:** `feat(audio)`, `feat(core)`, `feat(app)`, `feat(cli)`, `docs(wiki)`

- Added per-clip auto-ducking under detected speech, with validated depth, attack and release controls, shared by preview and export. The existing `ops apply` path accepts the `set_audio_props` operation; the app exposes the settings through undoable `set_property`.
- Added classical mid/side vocal isolate/remove modes. These are intentionally limited to center-panned content and are not learned source separation. Projects migrate from format v3 to v4.

### chore(repo): license the source under MPL-2.0

**Area:** `chore(repo)`, `docs(repo)`

- `LICENSE` is now the Mozilla Public License 2.0 (was all rights reserved). `Cargo.toml` and every crate use `license = "MPL-2.0"`; third-party notices moved to `NOTICE.md`.
- README, CONTRIBUTING (inbound = outbound, no CLA), AGENTS.md, `deny.toml` and the wiki say so. GPL-only Qt modules stay banned.

### feat(timeline): wire media drops, waveforms and track switches

**Area:** `feat(timeline)`, `feat(app)`, `feat(core)`

- Media-pool and OS-file drops place imported media at a frame-aligned timeline position; clip peaks render on audio and audio-bearing video clips.
- Track lock/mute/hide/solo switches are undoable, locked tracks reject structural edits, muted/soloed audio is filtered from the export plan, and hidden picture tracks are not rendered.
- Project format v5 adds default-false track switches; older projects migrate. Core (116 tests) and render audio/graph suites (25 and 60 tests) pass.
- **Not verified:** `cargo test -p reframe-app` was stopped during dependency compilation due to shared build throttling; Windows, Linux, iOS and Android remain untested.

### feat(app): expose local smart tools and media jobs

**Area:** `feat(app)`, `feat(cli)`, `docs(wiki)`

- Adds editor actions for stabilization, deflicker, slow motion, colour match, auto reframe, shorts candidates, cutout, transcription, templates, proxies and voice-over recording.
- Cutout and transcription require models installed by the user; the app does not download models. Microphone permission prompts are not implemented.
- Adds `reframe smart transcribe` for installed Whisper and Silero VAD models.
- Tests and platform checks are listed in the pull request.

### docs(repo): build instructions, repository layout, gitignore

**Area:** `docs(repo)`, `chore(repo)`

- The README and development guide now say that the editor needs the pinned LGPL FFmpeg (`cargo xtask ffmpeg`) before `cargo run -p reframe-app`, and how to point `FFMPEG_PKG_CONFIG_PATH` at a non-Apple-Silicon build.
- The development guide's repository layout lists all thirteen crates and its status line matches what is built where.
- `.gitignore` ignores `target-ci/` and drops duplicated entries.

### feat(app): customizable keyboard shortcuts

**Area:** `feat(app)`, `docs(wiki)`

- Added a Rust action registry, validated keymap and atomic per-user `keymap.json` persistence; the session publishes the current bindings for QML dispatch.
- The shortcut sheet now captures rebinds, reports conflicts, resets to defaults, and keeps accessible controls; session, UI and E2E coverage exercise the behavior.

### feat(ai): attach classical motion tracks to text and stickers

**Area:** `feat(ai)`, `feat(core)`, `feat(app)`, `feat(cli)`, `docs(wiki)`

- Add the validated, undoable `AttachTrack` operation, render planner, CLI `reframe smart track` command and app session action. Tracking uses the existing LK/RANSAC/NCC classical tracker; no face/body/hand detector or QML region picker is included.
- Lost tracks end at the last reliable frame; the CLI and app report truncation. Known-path/render/undo, disappearance and hostile-input tests cover the workflow.

### feat(app): import from the photo library and gallery on iOS and Android

**Area:** `feat(app)`, `feat(mobile)`, `docs(wiki)`

- On a phone, Import opens a sheet with **Photos & videos** and **Files**; desktop still opens the file dialog. iOS uses `PHPickerViewController` (no photo-library permission), Android the system photo picker (`ACTION_PICK_IMAGES`, `ACTION_GET_CONTENT` before Android 13). Chosen items are copied to the app's temporary directory and imported through `import_media`.
- Android Files now goes through `ACTION_OPEN_DOCUMENT` and a cache copy: Qt's `FileDialog` returned `content://` URLs that `import_media` cannot open. `AndroidManifest.xml` launches `surf.reframe.ReframeActivity` (a `QtActivity` subclass) to receive the picker result.
- Choosing files before the project has a folder now waits for the folder dialog and imports those files, instead of asking again.
- Verified on an Android API 37 arm64 emulator (`-gpu host`): the system photo picker opened from the app, two chosen items (a video and a photo) were staged, answered over JNI and imported into a saved project. The iOS simulator app compiles and links (`reframe_pick_media` resolves, PhotosUI linked) but could not be run: no iOS 18 runtime is installed for Qt's x86_64 simulator build. Nothing was run on a physical phone.
- `scripts/android-run-selftest.sh` launches `.ReframeActivity`. On the API 37 emulator with `-gpu swiftshader_indirect` the app, with or without this change, never finishes drawing its first frame and `--selftest` does not exit; `-gpu host` runs it.

### docs(repo): the repository is public; GitHub Releases carry Windows and Linux builds only

**Area:** `docs(repo)`, `chore(repo)`

- The repository is public (all rights reserved, licence not chosen). `AGENTS.md`, `LICENSE`, `README.md`, `CONTRIBUTING.md`, `deny.toml` and the wiki no longer say it is private.
- `AGENTS.md` gains a Releases section: never create a GitHub Release for macOS, iOS or Android and never attach their binaries (store-only); Releases carry the Windows and Linux builds, checksums and notes, created by `.github/workflows/release.yml`.
- `docs/wiki/store-release.md` documents the desktop release files; `README.md` links the latest release.

### chore(repo): version 1.0.0

**Area:** `chore(repo)`, `feat(mobile)`

- `[workspace.package] version` is now `1.0.0` (every crate inherits it; `Cargo.lock` refreshed). The store builds take it as `CFBundleShortVersionString` and the Android `versionName`: `scripts/release.sh` reads it from `crates/app/Cargo.toml`.
- `scripts/release.sh` takes the build number from the new `scripts/build-number.sh` on every run: `max(clock seconds since 2026-01-01 UTC, last + 1)`, persisted in `~/.reframe` (`REFRAME_STATE_DIR`) under an atomic `mkdir` lock, so it never repeats or decreases within one state directory (same second, clock step back, concurrent worktrees) and a failed allocation aborts the release. **The lock fails closed:** it is removed only by its creator and never stolen from a dead owner (a PID check races between waiters and is meaningless across hosts); a stale lock stops the next run with the recorded owner and needs a manual removal. Cross-machine uniqueness needs a shared state directory or one allocator; this is stated, not assumed. An ambient `BUILD_NUMBER` is ignored; `REFRAME_BUILD_NUMBER` must exceed the floor. `scripts/tests/test-build-number.sh` has same-second, clock-rollback, override, limit, fail-closed stale-lock (12 concurrent waiters), signal-cleanup and 40-way concurrency tests; the shipped build `28785593` is recorded as the floor.

### fix(build): iOS FFmpeg shipped as frameworks, not bare dylibs

**Area:** `fix(build)`, `docs(wiki)`

- iOS does not support standalone third-party `.dylib` files in an app (Apple, "Placing content in a bundle"); build 51 shipped seven in `Frameworks/`. `cargo xtask ffmpeg --target <ios triple>` now rewrites the install names to `@rpath/<name>.framework/<name>` and assembles `vendor/ffmpeg/<target>/Frameworks/*.framework`; `ios/CMakeLists.txt` embeds those and no longer carries the absolute build path in `LC_RPATH`; `scripts/check-ffmpeg-bundle.sh` fails an iOS bundle with any loose dylib, missing framework, old install name or absolute rpath.
- Build 53's `.ipa` verified: zero `.dylib` files, seven signed frameworks, deep signature valid. Whether Apple's validator accepts it (Transporter 90426) is not verified.

### fix(build): macOS `.pkg` readable by non-root users (ITMS-90255)

**Area:** `fix(build)`, `docs(wiki)`

- Transporter rejected the first `.pkg` because every file in it was mode 600/700 (the build shell's `umask` was 077). `release.sh` and `package-macos.sh` now set `umask 022`, normalise modes with `chmod`, clear extended attributes and copy with `cp -RX`; the rebuilt package records 644/755.
- `docs/wiki/store-release.md` records the other Transporter findings for the iOS build: 90725 is a future-SDK warning; 90426 (SwiftSupport) is addressed by the framework change above.

### fix(build): Android FFmpeg cross-build, iOS FFmpeg signed in the archive, all three store packages build

**Area:** `fix(build)`, `feat(mobile)`, `docs(wiki)`

- `cargo xtask ffmpeg --target aarch64-linux-android` (NDK clang and `llvm-*` binutils) builds FFmpeg with all five codec libraries (opus, lame, libvpx, libaom, openh264), so every export preset exists on Android. `android-build.sh` links it, ships the seven `lib*-reframe.so`, the `qsvg` image plug-in and `libQt6Svg` (without them every SVG icon failed to decode), writes the version name and code, and supports `AAB=1` for a signed release bundle. `android-run-selftest.sh` gains an `E2E_FIXTURE` mode that exports each codec preset on the emulator and fails on any fatal signal in the app's process, including after the PASS marker; the app takes `--e2e-preset`. An intermittent exit-time SIGSEGV on the Android 17 emulator is open and documented in `docs/wiki/mobile-build.md`.
- The Android manifest no longer lets `androiddeployqt` add INTERNET, ACCESS_NETWORK_STATE and WRITE_EXTERNAL_STORAGE (local-first).
- iOS links the `qsvg` image plug-in (the icon set is SVG data URLs; the static Qt build only links plug-ins that are named). Linked into the binary; not run on a device or simulator.
- iOS: the FFmpeg dylibs are embedded by the Xcode target (`XCODE_EMBED_FRAMEWORKS`, signed on copy) instead of copied after the build, which would break an archive's signature; version and build number come from `REFRAME_VERSION`/`REFRAME_BUILD`; `ARCHIVE=1 TARGET=device scripts/ios-build.sh` archives and exports the `.ipa`.
- `scripts/release.sh` builds `Reframe.pkg` (Mac App Store, via a wrapped `.xcarchive` and `xcodebuild -exportArchive`), `Reframe.ipa` and `Reframe.aab` into `releases/`. Verified on macOS 26 arm64; nothing was run on a device or uploaded.

### feat(build): `scripts/release.sh` writes store packages to `releases/<version>-<build>/`

**Area:** `feat(build)`, `docs(wiki)`

- Mac App Store `.pkg` and Play `.aab` go to the gitignored `releases/` folder (OpenMedia names its `release/`); nothing is uploaded. `ios` exits with the blocker list. Version and build number (`BUILD_NUMBER`, default commit count) now reach `CFBundleVersion` and the Android `versionCode`/`versionName`; the macOS Info.plist gains `LSApplicationCategoryType`.
- UNVERIFIED: needs the owner's certificates, profile and keystore. See [Store Release](docs/wiki/store-release.md).

### feat(mobile): store identity `surf.reframe` and a store-release guide

**Area:** `feat(mobile)`, `docs(wiki)`, `docs(repo)`

- The bundle ID and Android package name are now `surf.reframe` (iOS, macOS, Android, and the selftest scripts); the QML module URI is unchanged.
- New wiki page [Store Release](docs/wiki/store-release.md): building the `.pkg`, `.ipa` and `.aab`, signing, uploading. Unverified end to end; needs the owner's certificates and keystore.
- `AGENTS.md`: macOS, iOS and Android executables are never attached to GitHub Releases; `.pkg`, `.ipa`, `.aab`, `.apk` are gitignored.
- README shortened.

### feat(ui): a phone-native editor: start page, selection-aware toolbar, docked panels, sheets

**Area:** `feat(ui)`, `feat(mobile)`, `fix(ui)`, `docs(repo)`

- **The phone is its own layout, not the desktop squeezed.** The app opens on a project list (`ProjectHome`). The editor has a top bar (back, name over the canvas summary, overflow, Export), an edge-to-edge player with one transport row (time, play, undo, redo) and a flat timeline. The bottom toolbar follows the selection: tools when nothing is selected, the clip's Split, Adjust, Speed, Volume, Filters, Effects, Transitions, Duplicate and Delete when one is. A tool's panel is docked under the timeline so the player and the clip stay visible; the Back key closes it, then leaves for the projects. Wider than tall, the phone turns to two columns. Safe areas are respected (`SafeArea`).
- **Every popup was reworked for touch.** Menus are action sheets, dialogs dock to the bottom edge with equal-width buttons, dropdowns open as sheets, and New project (canvas shapes from the registry) and Export (resolution, frame rate, format; running, finished and failed states; no file dialog) are bottom sheets. Filters, effects, transitions and text styles are tile grids; numbers are full-width sliders; speed has preset rates; the Speed and Volume tools open only their own section.
- **Fixed: toasts showed no text.** The toast delegate redeclared `text` as a required property, which shadowed the toast's own and left every toast empty with an info icon. Toasts now read through `model`, wrap long messages and fit a phone's width.
- **Unsaved work is protected.** Going back to the start page keeps the open project (a Continue editing entry resumes it), and New project, Open and recent-project opening now ask Save first / Discard / Cancel when the open project has unsaved changes. The live end-to-end session asserts that Cancel changes nothing and Discard continues.
- **Fixed:** the empty timeline said "Drag media here" on a phone; `Section` no longer reports binding loops; `start_export` creates a missing output folder.
- **Tokens:** `radiusSheet` 16, `rowTall` 56 and `toolbarHeight` 64 are in `DESIGN.md` and `Theme.qml`.
- **Tests:** the scripted UI session drives the phone shell by touch (docked panel, toolbar, Back key, action sheets, docked dialogs, New project and Export sheets, the start page, sliders, tiles, the media pool, the inspector); the phone editing session still passes at 393 px.
- **Not verified:** on a physical phone or in the emulator/simulator (this machine ran the offscreen suite and a Qt Quick preview only); safe-area insets (zero off-device); the Movies folder as the export destination on iOS and Android; keyboard avoidance for the rename sheet; screen-reader speech.

### fix(mobile): keep phone editor controls in bounds

**Area:** `fix(ui)`, `fix(mobile)`

- Fit the player transport and timeline actions to phone widths; make the tool rail horizontally scrollable.
- Cover 320–430 px portrait layouts, landscape, and the complete editing session at 393 px.

### feat(ui): one component family, elevation scale and intentional empty states

**Area:** `feat(ui)`, `feat(app)`, `docs(repo)`

- **DESIGN.md is the contract and now carries the scales**: an elevation scale (`ground`/`panel`/`raised`/`overlay` colour steps with 1 px borders, no shadows), control heights 28/32/40/44, one radius family (8/5/pill), icon sizes 16/20/24, named type roles, state layers and spacing steps, plus a machine-parsable WCAG contrast table. `Theme.qml` matches token for token.
- **One button family everywhere.** Primary/secondary/ghost/destructive and icon buttons share states from tokens; a disabled primary is a neutral raised button, never dim lime. Selected tabs, rails, chips and toggles all use one indicator, the soft-accent filled tile. The top bar is brand mark, an editable project-name affordance (rename dialog), one primary Export action and an overflow menu; the phone tool rail scrolls horizontally at 44 px cells.
- **Intentional empty states.** The player stage shows an import action when the project has no clips (wired to the import dialog), and the empty timeline shows a dashed drop hint (`DashedOutline`). The transport is one cluster with a tabular timecode and a prominent play control.
- **Tests.** The scripted suite checks design tokens, button-family membership, accessible names and phone hit targets; shell tests cover stage/timeline empty states and import wiring. The offscreen end-to-end editing and export session runs at 393 px, 834 px and 1280 px.
- **Not verified:** on-device screens (iOS/Android); screen-reader speech output; tablet-class layouts were exercised offscreen only.

### feat: logo and app icon

**Area:** `feat(ui)`, `feat(mobile)`, `feat(build)`, `docs(repo)`

- **Mark.** Three timeline clips cut by a lime playhead, with a small-size cut and a pixel-aligned favicon cut. Rules (colours, lockups, clear space, misuse) are in `DESIGN.md#brand`; SVG masters and generated icons are in `crates/app/assets/brand/`, regenerated by `scripts/brand-assets.sh`.
- **App.** The editor's top bar draws the mark (`BrandMark`) and the window icon is set; the macOS bundle gets `Reframe.icns`, Android gets launcher and adaptive icons, iOS an app icon asset catalog.
- **Not verified:** Android and iOS icons on a device or simulator; the Windows executable icon and a Linux desktop entry are not done.

### feat(mobile): iOS simulator build links the vendored FFmpeg

`cargo xtask ffmpeg` cross-builds the LGPL FFmpeg and codec libraries for the iOS simulator as shared `-reframe` dylibs embedded in the app; `ios-build.sh` builds the full editor app and `ios-run-selftest.sh` passes (main.qml loads). Fixes `Theme.qml` reading a Qt accessibility style hint that iOS lacks. The in-simulator editor session still fails (QML stack overflow in the phone layout); not verified beyond the load test.

### feat: media, engine, fx, audio, ai, core v2

**Area:** `feat(core)`, `feat(media)`, `feat(engine)`, `feat(fx)`, `feat(audio)`, `feat(ai)`, `docs(wiki)`

- **`reframe-frame`.** Shared RGBA8 `Frame` and interleaved f32 `Audio` buffers.
- **`reframe-core` v2.** Format version 2 with a v1 migration; per-clip transform, blend, speed curves with an exact `TimeMap`, keyframes, effects, masks, chroma key, adjustments, filters, transitions, text, stickers, compound clips; about 60 validated operations with inverses and change sets; history; atomic store with journal and recovery; SRT, WebVTT, LRC and ASS captions; templates. 97% line coverage.
- **`reframe-media` and `reframe-xtask`.** `cargo xtask ffmpeg` builds a pinned LGPL-only FFmpeg; safe probe, seek-accurate decode, audio decode, proxies, encode (H.264, HEVC, AV1, VP9), audio-only export and GIF. 96% line coverage on `media`.
- **`reframe-engine`.** CPU reference compositor: transforms, 17 blend modes, masks, chroma key, 34 transitions, layer rendering. 99.5% line coverage.
- **`reframe-fx`.** Adjustments, HSL, curves, `.cube` LUTs, 35 filters, 39 effects, text rendering with animation, bundled OFL fonts. 98.9% line coverage.
- **`reframe-audio`.** Mixer, resampling, EBU R128 loudness, WSOLA stretch, voice presets, DSP, `Player` and `Recorder` with a deterministic null backend. 98% line coverage.
- **`reframe-ai`.** Model-free smart features: scene, beat and voice detection, stabilization, tracking, auto reframe, optical flow and frame interpolation, deflicker, colour match, upscaling, audio cleanup, AutoCut planners. 99.2% line coverage.
- **Wiki.** Pages for each crate and a verified model-licence research page.

**Not verified:** anything on Windows, Linux, Android or iOS; GitHub CI (blocked by account billing); every phone-speed claim.

## 2026-11-29

### feat: editor session, smart media processing, offline audio and project gaps

**Area:** `feat(app)`, `feat(render)`, `feat(cli)`, `fix(cli)`, `fix(media)`, `docs(wiki)`

- **Editor session and QML wiring (`reframe-app`).** A Qt-free `EditorState` session behind the `Editor` QObject: every edit is a validated, journaled, undoable operation; JSON snapshots (project, timeline, inspector, assets, history, registries, export status) drive the QML; preview, media and export worker threads; recent projects. `main.qml` wires the media, player, timeline, inspector, tools and project workflows; `--selftest-e2e` drives a full offscreen editing session — import, split by keyboard, trim by drag, filter, text, keyframe, undo/redo, export — asserting the saved project and the decoded output. The `app` suite: 124 tests, 90.4% line coverage.
- **Offline audio and project gaps (`reframe-render`, `reframe-core`, `reframe-cli`).** The `noise_reduction`, `enhance_voice` and `hum_removal` clip flags are applied by the render audio plan; pan is keyframeable (animated pan); pixel-unit effect parameters scale with the preview resolution; masks rotate; the `mov-h264` export preset; `ProjectStore::list/duplicate/delete_project` with CLI `projects list|duplicate|delete`; speed-curve audio follows the clip's `TimeMap` (WSOLA-stretched 250 ms regions at their local rate to the exact timeline length).
- **Smart media processing (`reframe-cli`, `reframe-render`, `reframe-core`).** Validated, undoable smart clip data (`SetSmartProcessing`) for stabilization, deflicker, optical-flow slow motion and optional cutout (resolver-based; the `neural` matte is not yet constructed as a resolver); crop keyframes for auto reframe; `reframe smart beats|silence|autocut|stabilize|reframe|deflicker|colormatch|slowmo`, journaled and undoable — 8 known-answer end-to-end tests, hostile-input and atomicity coverage, and trim/speed/frame-rate/reverse regression tests (19 tests in `crates/cli/tests/smart.rs`). Fix: smart analysis decodes exactly the frames a clip shows, not the whole asset from time zero.
- **Caption keyword highlighting.** `highlight_words`/`highlight_color` cue styles, ASS `\b1`/`\b0` round trip, Whisper transcription marks keywords, and the renderer draws highlighted words only while the cue is active.
- **Project format v3** with v1/v2 migrations (a version stamp; every v3 field is optional with a default, so saved projects keep loading).
- **FFmpeg `-reframe` library suffix.** The pinned LGPL FFmpeg is built with `--build-suffix=-reframe`, preventing a Qt/Homebrew linker search path from substituting GPL system libraries; the media tests check the linked `libav*` names on macOS and Linux.
- Test totals at this date: about 1,593 `#[test]` functions across the ten crates (core 225, media 136, engine 160, fx 204, audio 169, render 203, ai 220, neural 99, cli 53, app 124; `neural`'s model-in-loop tests need `vendor/models`).

**Not verified:** Windows and Linux (builds written, never run); GitHub CI (blocked by account billing); anything on a real phone (the Android emulator and iOS simulator pass the `--selftest` window-load check only); QML wiring beyond the `--selftest-e2e` loop (the not-wired list is in `docs/wiki/app-session.md`); `apply_template` as a session action; bounded-memory audio streaming (whole prepared buffers are retained). Still open features: screen/camera capture, TTS, vocal isolation, teleprompter, shortcut customization, bilingual captions, auto lyrics, body effects, the music/SFX library, script-to-video, quick share and background export, the GPU compositor path, and the iOS App Store decision (see the feature checklist). The 90.4% coverage figure is from the wiring run and was not re-measured for this entry.

## 2026-11-28

### chore(repo): project setup

**Area:** `chore(repo)`, `feat(core)`, `feat(cli)`, `feat(app)`, `docs(wiki)`

- **Repository.** Agent rules (`AGENTS.md`, 12 architecture invariants), contributing and security policies, code of conduct, PR and issue templates, Dependabot, `cargo-deny` allowlist (permissive licenses and MPL-2.0 only), CI (Rust on macOS, Windows and Linux; Qt shell per OS; `cargo deny`) and the wiki sync workflow. Templates and conventions follow the sibling project OpenDesigner. **Licence:** proprietary, all rights reserved, until the owner open sources it; the release licence is not chosen (`LICENSE`, `license-file` in `Cargo.toml`).
- **`reframe-core`.** `Ticks` at 705,600,000 per second (`i64`) and `FrameRate` that only exists when its frame is a whole number of ticks, so 23.976 to 120 fps frames and 44.1 and 48 kHz samples are exact. `Project`, `Timeline {main, overlay[], audio[]}`, `Track`, `Clip`, `Asset` with validation (ids, overlaps, asset kinds, canvas and name limits, asset paths confined to `media/`, 16 MiB file cap) and a byte-identical JSON round trip. 17 tests.
- **`reframe-cli`.** `reframe new <folder> [--name --size --fps]` and `reframe info <folder>`; atomic write of `project.json`. 3 integration tests.
- **`reframe-app`.** Qt Quick shell on `cxx-qt` 0.10.0 (pinned): theme tokens (`Theme.qml`), `Panel`, window frame (top bar, media, player, details, timeline), the `Editor` QObject and Qt-free `EditorState`. An offscreen test loads the window and fails on any QML warning. 2 unit tests, 1 integration test.
- **Wiki.** Eleven pages: roadmap with phases, Phase 0 spikes, performance budgets, ten risks and the decision log; the feature checklist; architecture; Qt shell (including the iOS licensing problem); media engine; project format; AI features; design system (with root `DESIGN.md`); security; dependencies with evidence; development guide.

**Not verified:** Windows, Linux, Android and iOS builds; the CI workflows (written, not yet run); every **M** row in the feature checklist (from memory, to be checked by the Phase 0 audit); all AI model licences (from memory).
