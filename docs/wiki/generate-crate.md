# Generate crate

> **Status: Implemented.** Crate `reframe-generate` (`reframe_generate`). It makes pictures and speech on the user's own device, with models the user downloaded. No network, no Python, no second program. Checked with the real models on one Mac (M2 Pro, 16 GB); not on Windows, Linux or a phone.

What the user sees, services with an account, prices and questions are in [AI Features](./ai-features.md#generative).

## Public API

| Module | Entry points |
|---|---|
| `picture` | `Files { transformer, encoder, decoder }`, `Order { prompt, width, height, seed }` with `check`, `paint(files, order, progress) -> Picture { width, height, rgb }` |
| `speech` | `Speaker::load(model)`, `say(text, voice, speed, progress)`, `check(text)`, `RATE` (24,000 Hz) |
| root | `has_graphics()`, `Progress` (gets the part that is done, answers whether to go on), `GenerateError` |

Models are read once per call and freed afterwards. Memory matters more than the seconds that keeping them would save.

## Pictures

[FLUX.2 klein 4B](https://huggingface.co/black-forest-labs/FLUX.2-klein-4B) (Apache-2.0) in three steps:

1. `encoder.rs`: Qwen3-4B (4 bit) reads the words. It is freed before the next step.
2. `transformer.rs`: the picture model (4 bit) turns noise from a fixed seed into a small picture, in four passes.
3. `decoder.rs`: the small decoder of FLUX.2 turns that into pixels, some rows at a time, because a filter needs nine times the memory of what it reads.

A result with values that are no numbers is an error, not a black picture.

| Measured on an M2 Pro with 16 GB, other programs running | Time | Most memory |
|---|---:|---:|
| 512 x 512 | 53 s | 3.8 GB |
| 1280 x 720 | 138 s | 6.9 GB |

The set of models asks for 12 GB (`memory` in `models.toml`). Below that the app does not offer it.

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

- Changing a picture, reference pictures, filling a part ([#319](https://github.com/skepjandi/reframe/issues/319)).
- Music, sound effects and video on the device. Open models for video need far more memory than most computers have. Services make them.
- Graphics cards on Windows and Linux: pictures are made on the processor there, smaller and slowly.

## Try it

```bash
cargo run --release -p reframe-generate --example say -- kokoro-v1_0.pth af_heart.bin out.wav "Hello there."
cargo run --release -p reframe-generate --example paint -- <folder with the models> out.ppm 512 512 7 "A red fox in the snow"
```

`paint` wants `klein.gguf`, `qwen3.gguf` and `vae.safetensors` in the folder; `crates/neural/models.toml` has the addresses. The tests need no models.
