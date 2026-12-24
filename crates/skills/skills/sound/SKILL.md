---
name: sound
description: 'Balances and cleans sound: speech that can be understood, music under a voice, noise, steady loudness. Use when the user mentions sound, volume, noise or music under speech, and before an export.'
license: MPL-2.0
metadata:
  from: reframe
---

# Sound

People forgive a poor picture before poor sound. Speech comes first.

1. **Measure.** `listen` to the timeline: `loudness_lufs`, `true_peak_dbtp`, where there is speech. Then to each file that sounds different.
2. **Clean, only what needs it.** `audio.noise_reduction` for steady noise, `audio.hum_removal` for a hum, `audio.enhance_voice` for a dull voice. Each one takes something away, so try it on one clip and `listen` before you use it on all.
3. **Even out the voices.** `audio.loudness_normalize` on clips with speech brings speakers to the same level. The rest is `audio.volume` in dB.
4. **Music under a voice.** Set `audio.duck` on the music, so that it goes down when someone speaks. Aim for music 15 to 20 dB under the voice. Where nobody speaks it may come up. Music with singing fights with speech; take music without words, or keep it much lower.
5. **No hard edges.** `audio.fade_in` and `audio.fade_out` of 0.01 to 0.05 s at cuts that click, 1 to 3 s for music.
6. **No holes.** Complete silence between two takes sounds like a mistake. Let the sound of the room, or the music, run through.
7. **Loudness of the whole.** Around -14 LUFS for online video, -16 for podcasts, -23 for European television. `export` with `loudness` sets it. The true peak stays below -1 dBTP.

**Check:** `listen` again and say the numbers before and after. If speech is close to the music in level, it is not done.
