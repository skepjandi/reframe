---
name: design-in-layers
description: 'Builds a poster, banner, logo, cover or social post out of named layers that can be changed one by one. Use for anything that is a picture with words and not a video.'
license: MPL-2.0
metadata:
  from: reframe
---

# Design in layers

1. **Plan.** Write down in the chat, in a few lines: the size, the one thing that is seen first, the layers from back to front, the exact words, and what would have to be generated and its price. What the user gave (logo, product, brand colours) is used as it is.
2. **Lay out in grey.** Make the `still`, then draw with `edit_graphic`: a background over the whole canvas, grey rectangles where pictures will be, and the real words. `look`. This costs nothing, so change it until it stands.
3. **One order.** One thing is by far the largest: its letters are at least three times those of the smallest text. Two or three sizes, one or two fonts. What belongs together stands close, and what does not stands clearly apart.
4. **Room.** The same margin on all sides, at least 5% of the shorter side. Everything starts at one of two or three lines. Leave a third of the picture empty.
5. **Words are text.** Never in a picture that is generated. Letters stand on a calm part; otherwise put a shape or a shade behind them.
6. **Pictures last.** One for each thing, with a clear background around it, in place of its grey box. Decide style, light and viewpoint once, and write the same words into every request. Leave the background whole behind them.
7. **Name every layer** for what it is: such as the date, the singer, the background.
8. **When it is a matter of taste,** make two or three directions and show them with `offer_versions`.

## Changing it

9. **Read it again first** with `get_clips`: the user may have moved something, and that stays.
10. **Touch only the layers that were named.** `set` one property; do not draw the design anew. For another shape of it, make a new `still` with `like` and put right what no longer fits.

**Check:** `look` at the whole and at the size it will be seen in. Then `check_edit` with `still`. Repair one layer at a time, at most three rounds, and then say what is still wrong.
