---
name: colour
description: 'Corrects and matches colour, then gives a look: exposure, white balance, skin, filters, colour tables. Use for "too dark", "wrong colours", "make it look like film" or shots that do not match.'
license: MPL-2.0
metadata:
  from: reframe
---

# Colour

Always in this order: correct each shot, match the shots, then one look over all. A look on uncorrected shots makes the differences larger.

1. **See.** `look` at a picture of every shot side by side. Name what is wrong: too dark, too blue, flat, a different camera.
2. **Correct.** The names and ranges are in `list_catalog` `adjustments`. First the brightness, then the contrast, then the temperature and tint, then the saturation. Small steps; if you need a quarter of the range, look again whether it is the right control.
   - White and grey things are the measure for temperature. Without them, skin.
   - Do not lift a dark shot until it is grey. Night may be dark.
3. **Match.** Take the best shot of a scene as the measure. `smart_edit` `match_color` brings another one close to it, then finish by hand. Shots next to each other matter most.
4. **Look.** One `filter` with an `intensity` of 30 to 60 percent of its range, or one `lut` from the project, for the whole video. A single colour that disturbs is changed with `hsl`, light and dark parts with `curves`.
5. **Skin stays skin.** If faces turn orange, green or grey, the look is too strong.

**Check:** `look` at the shots before and after a cut in one sheet. Do they belong together? Has a bright sky or a dark coat lost its detail?
