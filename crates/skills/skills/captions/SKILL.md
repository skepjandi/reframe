---
name: captions
description: 'Makes captions that are right and easy to read: line breaks, reading speed, emphasis, style. Use for captions, subtitles or "add text of what I say".'
license: MPL-2.0
metadata:
  from: reframe
---

# Captions

1. **Text.** `smart_edit` `transcribe` with the `language` if you know it. Then read every line of `get_transcript` with `captions`: names, numbers and technical words are often wrong. Correct them with `set_caption`; what you cannot know, name to the user.
2. **Length.** One line of up to 42 letters in a wide video, 25 in a vertical one; two lines at most.
3. **Breaks.** Break where a speaker would breathe: after punctuation, before "and", "but", "that". Never between an article and its noun, a first and a last name, or a number and its unit. Use `split_caption` and `join_caption`.
4. **Time.** At least 1 second, at most 6, and no faster than 17 letters a second; children need 13. When people speak faster, shorten the text without changing what it says. A caption begins with its first word and does not reach over a cut to another scene.
5. **Style.** `style_captions` once for all. A clear font, bold on phones, white with a dark `outline_color`. One `highlight_color` at most. Follow the colours the video already uses.
6. **Place.** Not over faces, not over other text, not where an app puts its buttons.
7. **Stay in time.** After cutting, `attach_captions` makes them move with what is heard.

Subtitles for people who cannot hear also name who speaks when that is not visible, and sounds that matter, in brackets.

**Check:** `look` at the longest caption and at one over the brightest picture: can it be read? No two at once, none empty.
