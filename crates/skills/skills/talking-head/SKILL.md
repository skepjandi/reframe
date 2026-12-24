---
name: talking-head
description: 'Edits a person who speaks to the camera, an interview, a lesson or a podcast: takes, mistakes, pauses, filler words, covering cuts. Use when speech carries the video.'
license: MPL-2.0
metadata:
  from: reframe
---

# Someone speaks

The words decide the cut. Work from the transcript, then check picture and sound where you cut.

1. **Transcript with word times.** `get_transcript` with `words`. After cutting it also names every word that a cut goes through.
2. **Takes.** When a sentence is said twice, the last complete one is usually meant. Keep one. Remove false starts completely, up to the breath before the good one.
3. **Pauses.** `smart_edit` `remove_silences` does a whole clip; run it before you change `speed`. By hand, cut a pause that carries nothing down to 0.2 to 0.4 s. Leave a pause that lets a thought land, or that comes before an answer.
4. **Filler words.** Cut "um" and repeated words only where a gap surrounds them. If the cut would clip a neighbour, leave the word in: a clean "um" sounds better than a broken word.
5. **Where to cut.** Between words, at least 0.05 s away from both. Work from the end to the start, so that earlier times stay right.
6. **Cover jumps.** A cut inside one shot makes the head jump. In order of preference: put a picture of what is being said on top (`add_media` with a `layer` above); change the size between the two parts by 10 to 20% with `transform.scale_x` and `transform.scale_y`; or leave it, which is normal in short videos.
7. **Let sound lead.** For a change of place or speaker, use `extract_audio`, then `trim` the sound with `alone` so that it starts 0.3 to 0.8 s before its picture, or runs on under the next one.

**Check:** read `get_transcript` from start to end. Every sentence is complete, and no word starts or ends inside a cut. `listen` around the cuts you are unsure of.

Never change what somebody says: do not join halves of different sentences into a new claim.
