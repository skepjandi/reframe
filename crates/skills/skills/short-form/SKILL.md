---
name: short-form
description: 'Makes one short vertical video for phones, 10 to 90 seconds: opening, pace, vertical framing, captions, safe areas. Use for Shorts, Reels, TikTok or "make it vertical".'
license: MPL-2.0
metadata:
  from: reframe
---

# Short and vertical

1. **Shape.** `apply_edits` `canvas` with an `aspect` of 9:16 (`list_catalog` `aspect_presets`). Footage that is wider needs a new frame: `smart_edit` `follow_subject` for a person who moves, otherwise set `transform.scale_x`, `transform.scale_y` and `transform.position_x`. When the whole width matters, such as a screen recording, keep it whole and set `background` with `blur`.
2. **The first two seconds** say or show why to stay: the result, the question, the odd moment. No logo, no greeting, no slow start. If the best line comes later, put it first and go on from there.
3. **One idea.** Remove everything that does not serve it.
4. **Pace.** Something new every 2 to 4 seconds: another shot, another size, a word on the screen. When someone tells a story well, hold the shot instead.
5. **Captions.** Most people watch without sound at first. See the skill `captions`.
6. **Keep clear of the edges.** Apps put their own buttons and texts there: nothing important in the top 12%, the bottom 20% or the right 15%.
7. **The end.** Stop on the last strong word or picture. No fade to black. If the last picture leads back to the first, it can loop.

**Check:** `look` at 0, 1 and 2 seconds: is it clear what this is about? `look` at the whole: is a face cut off, or text behind the app's buttons? `get_project`: is the length what was asked?
