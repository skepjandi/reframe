# Stills

> **Status: Implemented** in `crates/core/src/still/`, `crates/session/src/stills/` and `crates/app/qml/Still*.qml`. Not tried: phones, and an upload to any store or platform.

Thumbnails, covers, social cards and store screenshots that belong to a project and are not in its video.

## What a still is

A graphic with a size of its own, kept in `Project.stills`. Its graphic is a clip that stands on no track. `Project::clip` and the operations for the parts of graphics find it there, so the inspector, editing by hand, the brand kit and the agent's `edit_graphic` work on stills without knowing of them. What moves, cuts or sorts clips looks on the timeline and never finds one.

`Still::as_project` gives a project that shows only this still, at rest and in one language. The player, the export and the check of texts take that project. There are no pages or artboards. A project of the kind `photo` or `design` ([Project Format](./project-format.md#project-kind)) opens with its first still; the editor is the same. *Export* exports the timeline; when that is empty and there are stills, it exports the open still, or all of them.

## Making one

*Thumbnails and pictures* in the project menu. Choose what it is for, which gives the size, and make it blank or from the moment at the playhead. That picture is the video without titles, stickers and captions; it is kept as a file in the project. A title goes to the side of the picture that is calmest. With a template its design lies over the picture, the title becomes its first text, and its controls stay.

*Find good moments* looks at up to 72 pictures of the video and offers six: sharp, bright, colourful, with a calm part, and not next to each other (`stills/moments.rs`). With the model for faces (`face-landmarker`, a download of 3.8 MB that the app asks about) people in them have their eyes open: each picture is drawn again at 854 pixels, and one in which somebody near has closed eyes gives way to a moment 0.4 seconds later or earlier, or to the next best. Somebody near is a face at least half as wide as the largest. When the whole picture shows no face, three squares of it are searched, because the finder misses faces narrower than about a tenth of what it is shown. Without the model the search works as before and says that you should look yourself.

**How well it works.** The model on its own let 2% of closed eyes pass ([measurement](./model-research.md#are-the-eyes-open-a-measurement-2026-12-25)). The whole search ran on 6 of those videos, chosen because people in them close their eyes often, each 25 seconds long (2026-12-25, judged by an AI agent). Without the model, in an upright project, about 18 of 36 suggestions showed closed or lowered eyes. With it, wide and upright, 4 of 62 did: a blink, a man in profile and two who look down. It offers fewer than six when it finds no more. A face it does not find is not checked, and that picture is offered.

A copy for another purpose keeps the design. Its parts go where they hold on (`pin`), and it can be changed without changing the first one.

## Made with the agent

The agent builds a design out of layers and never delivers one picture as the design: words are text, shapes are drawn, the user's files stay as they are, and each generated thing is a layer of its own over a whole background. It says its plan first, lays out with grey boxes, and changes only the layers a request is about (`crates/agent/src/prompt.rs`, the skill `design-in-layers`). Everything it does can be done by hand.

The list of layers says who made each one: nothing for a layer made by hand, a robot for the agent, stars for a generated picture, with the words it was made with below when it is picked. *Check the design* finds [mistakes that can be measured](./edit-checks.md#a-design).

<a id="choosing-a-thing"></a>
## Choosing a thing in a picture

*Choose a thing* in the panel of a picture (#321): press on it, press again to add more, say what does not belong to it, or draw a frame around it. An agent gives the same places with `pick_thing` of `smart_edit`. What was chosen becomes

- **a layer** in its exact place, with the gap behind it closed. The layer shows the same file through a mask, cut to the size of the thing; the picture behind it is a new file, and the old one stays in the project. One step back undoes it all.
- hidden, or everything else is: strokes on the layer that the brush can correct.
- a part of the photo whose light and colour are changed.

SAM 2.1 (tiny) finds it on the device, after a download of 78 MB that the app asks about. Its answer has 256 cells on a side. `pick/shape.rs` makes it finer: near the edge each pixel goes to the side whose colour it has, on a copy with 1024 pixels, and the edge is kept as outlines, never as pixels. So the edge is good for solid things. Hair, fur and glass are cut through the middle; *Correct the cutout* or the brush helps there. A finer model for them was not compared yet.

The gap is filled with the colours around it, which run into one another (`photo.rs`): right behind something small or in front of a plain ground, a blur behind something large. Painting what could be there needs a picture model ([#318](https://github.com/skepjandi/reframe/issues/318)).

Before anything is moved, the picture looks as it did: with a disc on grass the values differ by less than 0.15 of 255 on average, also when the photo is turned, cropped, straightened or coloured (`crates/session/tests/pick.rs`). Measured on an M-series laptop, optimised: reading a photo takes 1.2 s once, each press after that about 0.05 s for the network, and the first press with a new number of places 0.1 s more.

<a id="taking-apart"></a>
### Taking a flat picture apart

*Take apart* in the same panel turns a flyer or a poster that is only a picture into layers (`pick/flat.rs`). The app shows what it read beside the picture; the user corrects words and unticks lines, and only then something changes. An agent uses `take_apart`: lines read less surely than 85% stay in the picture, and it is told which.

- **Text becomes text:** words, place, size, angle and colour, in the font that looks most like it of the 13 that come with reframe. Installed fonts are not tried, so that the design looks the same everywhere.
- **Plain shapes** in one colour (rectangles, also with round corners, and ellipses) become shapes. Other shapes stay in the picture.
- **What is left** is a new picture without them, or a plain ground when nothing is left. The old picture stays in the project, and one step back brings it back.
- Things in it are lifted out one by one with *Choose a thing*.

Reading needs a download of 31 MB (PP-OCRv6, Apache-2.0), on the device.

**How well it reads.** Twenty posters with known text were drawn with our own fonts, on plain grounds, slopes and dots, in German, English, French and Spanish (`crates/session/tests/flat.rs`, 2026-12-27): 198 of 208 words were exactly right. Eight of the other ten are capitals of a font that has nothing else; two are a longer dash and a missing `¡`. The font was right in 80 of 81 lines, which is the best case, as all of them are ours. A poster takes 1.8 s on an M-series laptop. Photographed posters, letters with outlines or shadows, and text on a busy photo were not measured.

## Rules

`core/src/still/purpose.rs` lists what a still can be for, with sizes, formats, file size, how many files, and what others cover. Every rule names the page it is from and the day somebody read it, and the interface shows both. **Read the page again before changing a number.** On 2026-12-25 most guides on the web were out of date: YouTube takes 50 MB and recommends 3840 × 2160, and Apple asks for the medium iPhone size first.

What nobody publishes is marked as a guess in the code: the place of the length on a YouTube thumbnail.

## Export

All files are made in a folder beside the target. Only when nothing is wrong do they go there; otherwise nothing is written, and each problem names the file and the rule.

- JPEGs are made smaller until they fit the limit. A picture that nobody can see through gets no alpha channel.
- `slices` cuts one wide picture into screens. It is drawn once and then cut, so the screens line up to the pixel. All of them together have at most 7680 × 4320 pixels: eight iPhone screens.
- Every language becomes a folder. Words that leave the picture, lie on others, or grow out of the shape they stand in are reported. This can be passed over; the rules cannot.
- `reframe stills <project> --out <folder>` does the same without the app. `--camera without-place` or `all` keeps what a camera wrote into a photo (in the app: *Thumbnails and pictures*); otherwise nothing of it goes out. This works for JPEG, PNG, WebP and TIFF originals, not for HEIC.

**SVG and PDF** (#313). *Export* in a photo or a design asks for the format first: PNG, JPEG, WebP, SVG or PDF; which pictures; and how large. A PDF is one file with a page for each still, and one pixel is one point.

- Shapes, charts and text stay what they are. Photos, and what the format has no words for, are pictures in the file at three times their size (a photo with up to as many pixels as it has). `render/src/graphic/parts.rs` draws them, so they look as in the export; shadows lie under their shapes as pictures of their own. Whatever a user might not expect is said after the export.
- Text in a PDF can be selected and searched. When a font says that it may not be put into documents (`OS/2` `fsType`), its letters are shapes, and the app says so.
- *Only the selected layers* cuts to what can be seen of them, without the background. *Copy as a picture* and *Copy as SVG* do the same for the clipboard, and an SVG from there is pasted into the open graphic after the checks of an import.
- *Use in the video* puts a copy of a still on the timeline.
- On the command line: `reframe stills <project> --out <folder> --format pdf`, `--still 5 --layers 7 --scale 3`, and `reframe new <folder> --kind design --drawing logo.svg`.
- `cargo test -p reframe-render --test pdf -- --ignored` compares a page with what Poppler shows of it.

**App previews** are videos: the export preset *App Store preview* gives them Apple's size, bit rate and frame rate, and refuses a video of another shape or one that is not 15 to 30 seconds long.

## The canvas

While a still is open the player is a canvas. `CanvasLook` (QML) holds how it is looked at: the zoom in pixels of the screen for one of the picture (5% to 6400%, or as large as fits) and the point in the middle. That is never part of the project, and an export knows nothing of it.

- The interface sends the part that can be seen with `look_at`. `Renderer::render_window` draws only that part, at the size it has on the screen: outlines and letters straight as shapes (`text_letters` gives the outlines of large ones), a photo with separate pixels from 400% on. The address of the picture carries the part (`image://frames/<n>?part=x,y,width,height`), so the last one stays where it belongs, and moves with the hand, until the next is there.
- A still whose clip has effects, a mask or the like as a whole is drawn in full and the part is taken from that, which is less sharp when enlarged. So is text with a shadow of its own or a box.
- A design of 200 parts (a quarter of them text) in 1600 × 1200 pixels takes 17 ms at 400%, 14 ms at 800% and 1.3 ms at 6400% on an M-series laptop, in one thread beside the interface (`cargo test --release -p reframe-render --test window -- --ignored --nocapture`).
- `guides` of a still are lines to put things along, in its pixels. A drag catches on them first with everything else in the design, then on the grid.
