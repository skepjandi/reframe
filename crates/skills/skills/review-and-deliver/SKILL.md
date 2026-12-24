---
name: review-and-deliver
description: 'Checks a finished edit and exports it for where it will be shown. Use before every export, and for "is it done?", "check it" or "export it".'
license: MPL-2.0
metadata:
  from: reframe
---

# Review and deliver

Look at the result, not at your memory of what you did. Most edits that are called finished are too slow, not broken.

1. **The request.** Read it again. Is every point done? Length, format, everything that was named?
2. **The story, as a stranger.** Read `get_transcript` once from start to end. Where would you stop watching? Which moment can go without a loss? Cut that before anything small.
3. **The picture.** `look` over the whole with 24 or more moments, then closer where something seems odd. Look for black or repeated pictures, a shot of only a few frames, cut-off heads, text over text.
4. **The pace.** `get_project`: the longest clips without a cut, the time until the first cut. Is each long one long for a reason?
5. **The sound.** `listen` to the whole: loudness, peaks, silence where none should be.
6. **Correct** what you found, then check those places again. One round, two at most. What is a matter of taste, name to the user instead of changing it.
7. **Export** only when the user asked for a file. `mp4-h264` plays everywhere. `short_side` 1080 for phones and the web; never larger than the footage. `loudness` -14 for online video. Other forms are in `list_catalog` `export_presets`.

**At the end** say what changed, what you checked, and what you did not or could not check. Do not call something perfect.
