---
name: rough-cut
description: 'Turns raw footage into a first complete cut. Use when the user gives several clips or long recordings and wants "a video" from them, and there is no edit yet.'
license: MPL-2.0
metadata:
  from: reframe
---

# Rough cut

Get the whole story on the timeline first, then make it good. A polished opening of an unfinished video is worth nothing.

1. **What is asked.** Note the length, the format, who watches it and what they should remember. What is missing and cannot be found out, decide yourself and say so at the end.
2. **What there is.** `find_media`, then for each file: `get_transcript` when it has speech, else `look` with 12 moments. For speech without a transcript, place the file and run `smart_edit` `transcribe`. Write down for each file in one line what it shows, and which moments are strong.
3. **Choose.** Pick moments, not files. Each one needs a reason: it says something new, shows what was said, or carries a feeling. Leave out what says the same thing twice; keep the better take.
4. **Order.** Start with the moment that makes people want the rest, not with a greeting. Then what they need to understand it, then the development, then an ending that answers the start.
5. **Assemble.** One batch of `add_media` with `media`, `from` and `to` in the order of the story. Begin a moment just before it starts and leave as soon as it is over.
6. **See it.** `get_project` for the length, `look` over the whole timeline, `get_transcript` to read it as a listener hears it. Does it make sense without knowing the footage?
7. **Refine from the largest to the smallest**: order, then whole moments that can go, then the ends of clips, then sound, then titles.

If it is longer than asked, remove whole moments before you shorten all of them. If it is shorter, do not stretch: say so.
