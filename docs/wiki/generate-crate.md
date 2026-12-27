# Generate crate

> **Status: Implemented.** Crate `reframe-generate` (`reframe_generate`). It makes pictures and speech on the user's own device, with models the user downloaded. No network, no Python, no second program. Checked with the real models on one Mac (M2 Pro, 16 GB); not on Windows, Linux or a phone.

What the user sees, services with an account, prices and questions are in [AI Features](./ai-features.md#generative).

## Public API

| Module | Entry points |
|---|---|
| `picture` | `Files { transformer, encoder, decoder }`, `Order { prompt, width, height, seed, references, gap }` with `check` and `work`, `Gap { picture, mask }` with `around`, `Picture { width, height, rgb }` with `from_rgba` and `scaled`, `Painter` with `paint(files, order, progress) -> Picture` and `release` |
| `speech` | `Speaker::load(model)`, `say(text, voice, speed, progress)`, `check(text)`, `RATE` (24,000 Hz) |
| root | `has_graphics()`, `Progress` (gets the part that is done, answers whether to go on), `GenerateError` |

A `Painter` keeps the picture model and the last words it read for two minutes, which saves about 20 seconds for the next picture. `release` frees them at once: the app calls it when the system is short of memory, and before a voice-over. The model that reads words and the one that speaks are freed after each use.

## Pictures

[FLUX.2 klein 4B](https://huggingface.co/black-forest-labs/FLUX.2-klein-4B) (Apache-2.0) in three steps:

1. `encoder.rs`: Qwen3-4B (4 bit) reads the words. It is freed before the next step.
2. `transformer.rs`: the picture model (4 bit) turns noise from a fixed seed into a small picture, in four passes.
3. `decoder.rs`: the small decoder of FLUX.2 turns that into pixels, some rows at a time, because a filter needs nine times the memory of what it reads.

### Pictures to look at, and gaps

`reader.rs` is the encoder of the same autoencoder; it comes in the file of the small decoder, so nothing more is downloaded.

| Task | Order |
|---|---|
| New, in the manner of others | Up to four `references` |
| Change a picture | The picture is the first of the `references`; the prompt says what changes |
| Fill a part | `gap` with the picture and a mask; the prompt says what comes there |
| Remove a thing | The same with an empty prompt. The mask has to cover the whole thing: what is left of it is built upon |
| Extend | `Gap::around`. An empty prompt goes on with the scene |

- References are extra cells with their own place in time (10, 20, ...), as in the reference code. Together they are read with at most 1024 x 1024 pixels.
- **A gap** is held by both: cells outside of it are set back to the picture, with the noise of that step, after each of the four steps; and the model sees the picture as a reference. For a hole that picture has the gap painted grey. For more picture at the edges it is only the known part: a painted frame was often kept as if it belonged to the picture. Without the reference the model made things up in the gap.
- Outside of a gap the result is close to the picture, not equal. Whoever asks puts the old pixels back.
- There are no see-through pictures. Transparent pixels of a reference become white.

`the_reference_code_makes_the_same_picture` compares with the reference code on the same weights, for one and two references. The cells of a picture are equal to five digits, and the result after four steps is 0.07 % and 0.1 % apart. It needs the models and is run by hand; `tests/fixtures/flux2/generate.py` makes its numbers.

### Memory, time and stopping

| Measured on an M2 Pro with 16 GB, other programs running | Time | Most memory |
|---|---:|---:|
| 512 x 512 | 36 s | 5.8 GB |
| 768 x 768, first and second one | 108 s, 86 s | 6.9 GB |
| 1280 x 720 | 138 s | 6.9 GB |
| 1024 x 1024, changing a picture of 768 x 768 | 216 s | 9.9 GB |

1536 x 1024 and a second computer are **not measured**. A run with these sizes on this computer used up its memory, until it had to be turned off by hand. Therefore:

- The set of models asks for 12 GB (`memory` in `models.toml`). Below that the app does not offer it for download.
- `Painter::paint` works out what an order needs before it reads a model. More than three fifths of the device's memory is refused with `GenerateError::Memory`; references are made smaller first, down to 384 x 384 pixels.
- While it works it looks ten times a second how much memory is free, and ends with the same error when that is less than 1 GB.

The heavy steps are done in pieces of 2048 cells or 64 rows, and it can be stopped after each. The longest wait measured was 1.0 s at 512 x 512 and 1.8 s at 1024 x 1024. The panel shows the time a picture will take, from how long the last one took (`crates/assistant/src/making/pace.rs`).

A result with values that are no numbers is an error, not a black picture.

## Speech

[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) (Apache-2.0), on the processor. English only. An optimised build speaks 33 seconds in 23 seconds and needs 760 MB.

Kokoro reads phonemes. Other programs get them from espeak-ng, which is GPL. Here:

- `text.rs` writes out numbers, money, times, years and short forms.
- `phonemes.rs` looks each word up in the CMU Pronouncing Dictionary (BSD-2-Clause, packed in `data/`), then tries endings and parts of words, then spells by rules.

Names and foreign words outside the dictionary can sound wrong; the user can write them as they sound. Whisper wrote down five test clips in four voices nearly word for word, with "$5.99", "7.30" and "time-lapse" in them.

## Why candle

[`candle`](https://github.com/huggingface/candle) is Rust, runs on Metal and on every processor, and is linked in like any other crate. `stable-diffusion.cpp` brings its own `ggml`, which has the same symbols as the one in `whisper-rs`. ONNX Runtime means a large library per system. Programs that the app downloads and starts are not allowed in the App Store.

candle 0.11.1 has a mistake: on Metal, multiplying a part of a tensor by a quantized matrix reads from the start of the tensor. `Matrix::forward` in `picture/layers.rs` copies such a part first, and `a_part_of_a_tensor_is_multiplied_like_a_copy_of_it` checks it.

## Not possible yet

- Music, sound effects and video on the device. Open models for video need far more memory than most computers have. Services make them.
- Graphics cards on Windows and Linux: pictures are made on the processor there, smaller and slowly.

## Try it

```bash
cargo run --release -p reframe-generate --example say -- kokoro-v1_0.pth af_heart.bin out.wav "Hello there."
cargo run --release -p reframe-generate --example paint -- <folder with the models> out.ppm 512 512 7 "A red fox in the snow"
```

`paint` also takes pictures to look at, `--gap picture.ppm mask.pgm`, `--around picture.ppm left top` and `--again`. It wants `klein.gguf`, `qwen3.gguf` and `vae.safetensors` in the folder; `crates/neural/models.toml` has the addresses. The tests need no models.
