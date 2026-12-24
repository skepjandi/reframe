---
name: music-edit
description: 'Cuts pictures to music: montages, travel and event videos, trailers, music videos. Use when a song leads, or for "on the beat".'
license: MPL-2.0
metadata:
  from: reframe
---

# Cutting to music

Music has a shape: phrases, usually of 4 or 8 bars, and moments where something enters or drops. Cut to that shape first and to single beats second. A cut on every beat is tiring after ten seconds.

1. **Hear it.** `listen` to the music with `media`: beats per minute and the time of every beat. Bars are usually four beats, phrases 16 or 32. Loud and quiet parts show where the song changes.
2. **Choose the part** of the song that fits the length. Start at the beginning of a phrase and end on the first beat of one, or fade with `audio.fade_out`.
3. **First version.** `smart_edit` `cut_to_music` replaces the main track with shots on the beat. For more control, `smart_edit` `mark_beats` and place the shots yourself.
4. **Give it shape.** Calm parts: a shot for 4 to 8 beats. Rising parts: shorter from bar to bar. After the drop: 1 to 2 beats, but not for longer than one phrase. Let the strongest picture arrive exactly on the change of the music and stay.
5. **Movement.** Where something lands, turns or hits in the picture, put that on the beat rather than the cut itself. Join shots that move the same way.
6. **Leave some beats alone.** If each cut can be predicted, hold one shot over two bars.
7. **Other sound.** Keep a real sound where it adds something, such as waves or a cheer, 12 dB or more under the music.

**Check:** compare the starts of the clips in `get_project` with the beats: main changes within one picture of a beat. `look` at the whole for pictures that repeat.
