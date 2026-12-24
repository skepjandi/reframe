---
name: titles-and-motion
description: 'Places titles, names, lists and simple motion so that they are read and do not disturb. Use for titles, lower thirds, text on screen, zooms and transitions.'
license: MPL-2.0
metadata:
  from: reframe
---

# Titles and motion

1. **Say less.** A title has up to 6 words, a line of a list up to 5. What is spoken does not need to be written as well, except as captions.
2. **One order of importance.** At most two sizes at once, the larger one about twice the smaller. One font for the video, or one for titles and one for the rest. Look up names in `list_catalog`: `text_presets`, `fonts`, `text_animations`.
3. **Time to read.** Read it aloud slowly twice; that is how long it stays. At least 2 seconds, and about 0.3 seconds for each word. Then its entrance and exit on top.
4. **Contrast.** Over a moving picture, text needs a shadow or a surface: `text.shadow_color` or `text.background_color`. Not over faces.
5. **Same place, same way.** All names of people at the same spot, with the same style and `animation`. Copy one with `duplicate` and change its text.
6. **Motion has a reason.** It leads the eye or marks a change. In: 0.3 to 0.6 s; out: shorter. Never two things that arrive at the same time.
7. **Zooms.** `camera_move` on a still picture, or on a sentence that matters. Not on every clip.
8. **Transitions.** A plain cut is right nine times out of ten. A cross-fade says that time passes. If you use another `transition`, use the same one, and only between parts of the video.

## Drawing with `edit_graphic`

9. **One picture, few parts.** A `svg` with the size of the video as viewBox. Fill the space: a title is at least a tenth of the height, and nothing important sits small in a corner. Group what belongs together, and give each part an id.
10. **Hold the edges.** Set `safe` on text, and `pin_x` and `pin_y` on what belongs to an edge, so that it also fits another shape of the video.
11. **Lead in.** The most important part comes first, the next one `after` it with a `delay` of -0.2 to -0.3. Two to four beats are enough. Letters, words or children come one after the other with `each`.
12. **Slow down at the end.** Leave `ease` out, or use ease-out. Never linear for something that comes to rest.
13. **Move by changing the place.** After it is animated, change x or y with `set`; the movement goes along. Do not draw it again to move it.

14. **By hand, when it suits the tone.** `hand` makes a shape look drawn; `mark` underlines, circles or points at one word and goes along with it. Animate a mark with draw. One such look for the whole video.

**Check:** `look` in the middle of every text and at its first and last tenth of a second: nothing cut off, nothing overlapping, nothing in the outer 5% of the picture. For a movement, `look` at 8 moments between its beginning and its end (`from`, `to`, `count`). With `grid` a picture shows the coordinates, to place something on what is seen. Then `check_edit`: it knows what leaves the picture, runs into something or halts too hard.
