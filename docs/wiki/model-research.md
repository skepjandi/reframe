# Model Research

> **Status: Research (2026-11-28).** Source: a web-research pass over each project's own repository, model card and crates.io record. Anything not confirmed is marked **UNVERIFIED**; reasoning is marked **[INFERENCE]**. Re-read each licence at adoption time and record it in the PR. Decisions taken from this page are in the [AI Features](./ai-features.md) page and the [roadmap decision log](./roadmap.md#decision-log). Rule: no model ships without a verified permissive licence; everything marked "legally gated" stays off until the owner signs off.

# reframe on-device model and runtime research (as of 2026-11-28)

## Summary

- **Real traps found**
  1. **espeak-ng is GPL-3.0-or-later**, and the maintainers say they cannot add a linking exception. Piper, Kokoro's non-English path and `misaki-rs` defaults all pull it in.
  2. **Piper's engine is now GPL-3.** `rhasspy/piper` (MIT) is dead, and development moved to `OHF-Voice/piper1-gpl`. Most Piper voices descend from a research-only corpus.
  3. **Training data for stem separation is non-commercial.** Demucs, Open-Unmix and Spleeter weights were trained on MUSDB18 or private data, and I could not confirm a weights licence for any of them.
  4. **Opus-MT is CC-BY-4.0 per pair.** It needs per-pair verification and attribution in the About screen.
  5. **`ort` prebuilt binaries come from `cdn.pyke.io`.** There is no Intel-Mac artifact, and the CDN can brown out old versions.
- **Clean, well-sourced picks:** Whisper (MIT), Silero VAD (MIT), DeepFilterNet (MIT OR Apache-2.0, weights included), MediaPipe (Apache-2.0 per maintainers), BiRefNet-lite (MIT), SAM 2 (Apache-2.0), Depth Anything V2-Small (Apache-2.0), RIFE/Practical-RIFE (MIT, weights explicitly MIT), Real-ESRGAN (BSD-3), Kokoro (Apache-2.0).
- **Rejected:** Open-Unmix `umxl` (CC BY-NC-SA 4.0), Robust Video Matting (GPL-3.0), EdgeSAM (S-Lab License 1.0, non-commercial), NLLB-200 (CC-BY-NC-4.0), Depth Anything V2 Base/Large/Giant (CC-BY-NC-4.0), `bria-rmbg-2.0`, Ultralytics YOLO (AGPL).

---

## 1. Speech-to-text and VAD

**Pick: whisper.cpp with ggml Whisper tiny/base/small, `q5_1` quantisation.** Whisper is multilingual (~99 languages).

**Licence**
- Whisper repo, `LICENSE`: "MIT License / Copyright (c) 2022 OpenAI" — https://raw.githubusercontent.com/openai/whisper/main/LICENSE
- Whisper README: "Whisper's code and model weights are released under the MIT License."
- whisper.cpp `LICENSE` is MIT; the HF repo `ggerganov/whisper.cpp` is tagged `license:mit`.
- **Inconsistency:** the HF cards for `openai/whisper-tiny`, `-base` and `-small` say `apache-2.0`, while `large-v3-turbo` says `mit`. Both are permissive. Ship the OpenAI MIT notice and note the discrepancy.

**Files** (all from https://huggingface.co/ggerganov/whisper.cpp/resolve/main/<file>)

| File | Bytes | SHA-256 |
|---|---|---|
| `ggml-tiny-q5_1.bin` | 32,152,673 | `818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7` |
| `ggml-base-q5_1.bin` | 59,707,625 | `422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898` |
| `ggml-small-q5_1.bin` | 190,085,487 | `ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb` |
| `ggml-large-v3-turbo-q5_0.bin` | 574,041,195 | `394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2` |

- Non-quantised sizes: tiny 77.7 MB, base 148 MB, small 488 MB, large-v3-turbo 1.62 GB.
- Core ML encoder zips exist for Apple Neural Engine: tiny 15.0 MB, base 37.9 MB, small 163 MB. They are optional and Apple-only.

**Format and runtime**
- Input is 16 kHz mono PCM. Output is segments, with word timestamps via `-ml 1`. The whisper.cpp README labels this "Word-level timestamp (experimental)".
- whisper.cpp supports Metal, Core ML, Vulkan and OpenVINO, and has iOS and Android examples.
- Latest release is v1.9.6 (2026-11-23).

**Phone speed**
- Tiny and base at q5_1 are plausibly real-time or faster on a recent phone. **[INFERENCE: not benchmarked.]**
- Small is near real-time at best.

**Caveats**
- Training data is 680k hours of web audio, with undisclosed provenance.
- Whisper hallucinates on silence, so gate it with VAD.
- Word timestamps are approximate.

**Alternatives checked**
- `distil-whisper/distil-large-v3.5` is MIT, but English-only.
- `nvidia/parakeet-tdt-0.6b-v3` is CC-BY-4.0, with 25 European languages, ~600M params and a large file size. It is not 99 languages.
- Moonshine is MIT by default. Its legacy non-streaming non-English models are under the non-commercial Moonshine Community License (README, MIT licence section).

### VAD: Silero VAD
- Repo `LICENSE`: "MIT License / Copyright (c) 2020-present Silero Team".
- Latest release is v6.3 (2026-11-23).
- ONNX `src/silero_vad/data/silero_vad.onnx` is 2,204,103 bytes (git blob SHA-1 `f3aa68d9…`; no SHA-256 published). `silero_vad_16k_op15.onnx` is 1,250,932 bytes.
- **whisper.cpp ggml build:** `ggml-org/whisper-vad`, tagged MIT. `ggml-silero-v6.2.0.bin` is 885,098 bytes, SHA-256 `2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987`. https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin
- Runs trivially in real time on a phone.

---

## 2. Neural denoise

**Pick (bundled): `nnnoiseless` 0.5.2** (RNNoise port).
- crates.io licence is BSD-3-Clause. Released 2025-12-18, 1.24M total and 424k recent downloads.
- It is pure Rust with a C API, and takes 48 kHz mono audio.
- **Weights caveat.** Upstream `xiph/rnnoise` issue #284 (open, Sept–Oct 2026) says the weight licence is unstated and the noise/RIR data provenance is undocumented. Debian and Gentoo treat the weights as BSD-3, and Fedora tags them CC0. nnnoiseless ships its own `src/weights.rnn` inside a BSD-3 repo, but I did not verify what it was trained on.
- Quality is modest, and it is real-time on any phone.

**Pick (quality, optional): DeepFilterNet3 (ONNX).**
- README: "All code and model weights in this repository are dual-licensed under either MIT or Apache-2.0."
- `models/DeepFilterNet3_onnx.tar.gz` is 7,983,136 bytes. `DeepFilterNet3_ll_onnx.tar.gz` is 36,359,660 bytes. `DeepFilterNet2_onnx.tar.gz` is 8.6 MB. https://raw.githubusercontent.com/Rikorose/DeepFilterNet/main/models/DeepFilterNet3_onnx.tar.gz
- It is fullband 48 kHz, designed for embedded real-time use.
- **Caveats**
  - The crates.io `deep_filter` crate is stale (0.2.5, July 2022), and `libdf` is not on crates.io. Vendor from git.
  - The ONNX export is split into encoder and decoder graphs, and you must implement the STFT/ERB/DF pipeline yourself.
  - Training-data licence: UNVERIFIED.
  - Maintenance cadence: UNVERIFIED (GitHub API blocked).

---

## 3. Stem and vocal separation: high legal risk

| Option | Code licence | Weights and data |
|---|---|---|
| Demucs / HTDemucs | MIT. README: "Demucs is released under the MIT license" | No separate weights licence stated, so UNVERIFIED. Trained on MUSDB18-HQ plus an 800-song extra set of unknown licence. |
| Open-Unmix | MIT | `umxl`: "the weights are only licensed for non-commercial use (CC BY-NC-SA 4.0)". **Reject.** `umx`/`umxhq` are trained on MUSDB18 and their weights licence is UNVERIFIED. |
| Spleeter | MIT code ("The code of Spleeter is MIT-licensed") | Weights terms not stated, so UNVERIFIED. |

- **MUSDB18** (Zenodo 1117372): "provided for educational purposes only … should not be used for any commercial purpose without the express permission of the copyright holders." It includes MedleyDB tracks under CC BY-NC-SA. Any MUSDB-trained weights carry derivative-work risk. Treat the question as open.
- Demucs is also unmaintained (README: "this repository is not maintained anymore"; fork at `adefossez/demucs`).
- **Sizes**
  - ggml f16 from `Retrobear/demucs.cpp` (`demucs.cpp` is MIT):
    - `htdemucs-4s-f16`: 83,994,361 bytes
    - `htdemucs-6s-f16`: 54,855,129 bytes (odd: smaller than 4s; unexplained)
    - `htdemucs_ft`: 4 × 84 MB
  - ONNX: no official export. `sevagh/demucs.onnx` is MIT, but STFT/iSTFT must live outside the graph and it ships conversion scripts only.
- **Mobile:** Demucs docs quote ~1.5× track duration on CPU, so offline batch only.
- **Recommendation:** make stem separation an optional, off-by-default download pack gated on legal sign-off. If the training-data question can't be cleared, drop the feature. I found no better-licensed model.

---

## 4. Text-to-speech and the espeak-ng trap

**espeak-ng licence**
- `COPYING` is GPL v3. README: "released under the GPL version 3 or later license."
- Issue #908: maintainer says they cannot relicense or add a linking exception because the original author is unreachable. Another maintainer says the legally clean route is the unmodified standalone CLI. That is impossible on iOS.
- Only the Android port code (Apache) and the getopt shim (BSD-2) differ.
- **Conclusion:** static or dynamic linking in a closed-source app is not acceptable under your rules.

**Piper**
- `rhasspy/piper` (MIT) is archived. Its README now says "Development has moved: https://github.com/OHF-Voice/piper1-gpl".
- `piper1-gpl`: "The Piper **engine** is GPL-3.0-or-later" (docs/LICENSING.md). It embeds espeak-ng for phonemisation.
- Voices carry **no licence grant from the Piper project**: "Whether a trained model is a derivative work of its training corpus is an unsettled legal question. Piper takes no position."
- `lessac` (Blizzard 2013) restricts use to "research and exploration of speech technologies". A large share of voices descend from it. `COMMERCIAL_USE.md` lists chains that avoid restricted data.
- **Critical:** many voices were retrained in late 2026 under the same name. Check that the `MODEL_CARD` "Training" line names `rdh` or `hifi_tts_92`, not lessac. The ONNX/JSON files carry no licence data, so ship the MODEL_CARD with the voice.
- **Clean voices per the Piper `COMMERCIAL_USE.md` list**
  - English: `en_US-ljspeech-medium`, `en_US-kristin-medium`, `en_US-norman-medium` (public domain); `en_US-libritts-high` (CC BY 4.0); `en_US-kathleen-medium` (CC0 data on an `hifi_tts_92` CC BY base); `en_GB-cori-high` (public domain).
  - Multilingual: `de_DE-thorsten-medium` (CC0); `fr_FR-siwis-medium` (CC BY 4.0, on `hifi_tts_92`); `es_ES-davefx-medium` (CC0); `it_IT-serena-medium` (CC BY 4.0).
- **Excluded:** lessac/ryan descendants, `amy` (no documented licence), `hfc_*` (CC BY-NC-SA).
- **Fatal for your use:** Piper voices expect espeak-ng phoneme IDs, so you'd need a permissive G2P that reproduces them. No such G2P exists. Voice file sizes: UNVERIFIED.

**Kokoro-82M (best fit)**
- HF card: `license: apache-2.0`. "With Apache-licensed weights, Kokoro can be deployed anywhere…". 82M params. StyleTTS 2 + ISTFTNet, decoder-only.
- Training data: "permissive/non-copyrighted audio data" including "Synthetic audio generated by closed TTS models from large providers". The provider terms of service are a residual risk, so flag them for legal. CC BY audio from Koniwa and SIWIS requires attribution in About.
- v1.0 covers 8 languages and 54 voices.
- **Files**
  - `onnx-community/Kokoro-82M-v1.0-ONNX/onnx/`:
    - `model_quantized.onnx` (int8): 92,361,116 bytes, SHA-256 `fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478`
    - `model_fp16.onnx`: 163,234,740 bytes, SHA-256 `ba4527a874b42b21e35f468c10d326fdff3c7fc8cac1f85e9eb6c0dfc35c334a`
    - `model.onnx` (fp32): 325,532,232 bytes
  - kokoro-onnx release `model-files-v1.0`: `voices-v1.0.bin` is 28,214,398 bytes (MIT wrapper). https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin
  - Original `.pth`: 327,212,226 bytes, SHA-256 `496dba11…ad1e4`.
- **Phonemisation** (the trap again)
  - The `misaki` G2P is Apache-2.0, but its README shows an espeak fallback and uses espeak-ng for languages it doesn't cover natively. Non-English Kokoro depends on espeak-ng.
  - `misaki-rs` 0.11.0 (MIT, 2026-11-19, English only): the `espeak` feature is **on by default**, so use `default-features = false`. Out-of-vocabulary words then become `❓`.
  - **Data-taint warning:** its README says the author "updated the original pronunciation dict … using eSpeak". That data may be derived from GPL tooling output, and the underlying dictionary data licence is UNVERIFIED.
- Phone speed: int8 is plausibly near real time **[INFERENCE: not benchmarked]**.

**Supertonic-2 (espeak-free alternative)**
- Languages: en, ko, es, pt, fr. 66M params. The model is **OpenRAIL-M** (use-restrictions must be passed downstream), and the sample code is MIT. This is not a plain permissive licence, so it needs legal review.
- ONNX files: `duration_predictor` 1.52 MB, `text_encoder` 27.4 MB, `vector_estimator` 132.5 MB, `vocoder` 101.4 MB, about 263 MB total. No G2P is needed (`unicode_indexer.json`).
- The "167× real-time" figure is the vendor's claim on an M4 Pro CPU.

---

## 5. Matting, background removal and promptable segmentation

| Model | Licence (source) | Size | Notes |
|---|---|---|---|
| MediaPipe selfie_segmenter | Apache-2.0 per maintainers | 249,537 B | Phone real-time by design. TFLite. |
| U²-Net / U²-NetP | Apache-2.0 (LICENSE) | `u2netp.onnx` 4,574,861 B; `u2net.onnx` 175,997,641 B (`rembg` release `v0.0.0`) | Trained on DUTS (licence UNVERIFIED). |
| MODNet | Apache-2.0 for code, models and demos (README) | ONNX 25.9 MB fp32; 6.6 MB uint8 (`Xenova/modnet`, apache-2.0) | Portrait matting. Training-data licence UNVERIFIED. |
| BiRefNet_lite | MIT (HF `license:mit`, repo LICENSE MIT) | ONNX fp16 114,538,221 B; fp32 224,005,088 B (`onnx-community/BiRefNet_lite-ONNX`) | High quality, still images only on phone. |
| SAM 2.1 Hiera-Tiny | Apache-2.0 (README and HF) | 38.9M params. `onnx-community` fp16: encoder data 67.0 MB + decoder 10.5 MB. int8: 52.6 + 8.7 MB. q4f16: 28.5 + 4.6 MB. | SA-V and SA-1B training data. |
| MobileSAM | Apache-2.0 (LICENSE) | encoder 28.2 MB (11.05 MB quantised). Decoder ~16.5 MB / 8.76 MB quantised (`rembg` `v0.0.0`) | Distilled on 1% of SA-1B. Pairing the decoder with `vit_h` weights is **[INFERENCE]**. |

- `rembg` is MIT. I used its release assets only as file hosting. That release also contains `bria-rmbg-2.0.onnx` (1.02 GB, non-commercial). Do not ship it.
- **Rejected**
  - Robust Video Matting: GPL-3.0 (LICENSE).
  - EdgeSAM: "S-Lab License 1.0 … Redistribution and use for non-commercial purpose".
  - SAM 3: HF `license: other` (SAM License text not reviewed). Treat as not permissive.
- **SA-1B caveat:** a secondary source says it is released under a research-only licence. I did not read the licence on Meta's site. SAM 1/2 and MobileSAM weights are Apache-2.0 but were trained on it. Flag for legal.
- **Recommended:** MediaPipe selfie segmenter for live and video use. BiRefNet-lite and U²-NetP (or MODNet) for stills. SAM 2 Tiny or MobileSAM as an optional "pick object" pack.

---

## 6. Face, hand and body landmarks and detection

**MediaPipe**
- Maintainer statement (`google-ai-edge/mediapipe` #6355, 2026-10-05): "Our source and the models (unless otherwise noted) are licensed under Apache2." Earlier (`mediapipe-samples` #407): "The underlying models are all apache 2.0 licensed."
- **Gap:** no explicit licence statement exists for the combined `.task` bundles. Component model cards say Apache-2.0. Another user asked this on 2026-10-21 with no answer. Mark the `.task` bundles as **UNVERIFIED**.
- **Closed for the face landmarker (2026-12-25):** [litert-community/MediaPipe-FaceLandmarker](https://huggingface.co/litert-community/MediaPipe-FaceLandmarker) states Apache-2.0 for `face_landmarker.task` itself, the same file as Google's by its SHA-256. It was put there on 2026-11-19 by a maintainer of MediaPipe. The organisation is not marked as verified by Hugging Face. **The owner said yes on 2026-12-25**, so the app offers it: a download of 3.8 MB after the user agrees. The file itself holds no licence text; this rests on that page, the model cards of its parts and the maintainers' statement above. Hands and poses stay **UNVERIFIED**.
- The Web SDK has telemetry and privacy-notice issues. The raw model files do not.
- **Files** (`https://storage.googleapis.com/mediapipe-models/<path>`). GCS publishes MD5, not SHA-256.

| File | Bytes | MD5 (base64) |
|---|---|---|
| `face_landmarker/face_landmarker/float16/1/face_landmarker.task` | 3,758,596 | `sOcnSQehZEQE/vZrKN1thQ==` |
| `hand_landmarker/hand_landmarker/float16/1/hand_landmarker.task` | 7,819,105 | `FTGEMOo4UWcP6ZFBFqnPrQ==` |
| `pose_landmarker/pose_landmarker_lite/float16/1/pose_landmarker_lite.task` | 5,777,746 | `BKdd33yBGsehpFIyZt19iA==` |
| `pose_landmarker_full` | 9,398,198 | — |
| `pose_landmarker_heavy` | 30,664,242 | — |
| `face_detector/blaze_face_short_range/float16/1/blaze_face_short_range.tflite` | 229,746 | — |
| `face_detector/blaze_face_full_range/float16/1/blaze_face_full_range.tflite` | 1,083,786 | — |

- `.task` is a zip containing TFLite files. The formats are TFLite, not ONNX.
- **Rust integration:** no first-party Rust MediaPipe exists. `tract-tflite` 0.23.12 runs the face detector and the landmark network, with the same results as TensorFlow Lite to about five digits (measured 2026-12-25). The hand and pose models were not tried.
- All are real-time on phones by design.

**Alternatives (all Apache-2.0 repos per GitHub API)**
- YOLOX: Apache-2.0. Model sizes: UNVERIFIED.
- RT-DETR: Apache-2.0.
- D-FINE: Apache-2.0. `ustc-community/dfine-nano-coco` is tagged apache-2.0, 15,278,996 bytes safetensors. ONNX: UNVERIFIED.
- mmpose (RTMPose): Apache-2.0 repo. Weight and training-data licences (COCO and others) are UNVERIFIED.
- OpenCV Zoo: repo is Apache-2.0, but each model has its own licence. YuNet's licence file was not read: UNVERIFIED.
- **Avoid:** Ultralytics YOLO (AGPL). InsightFace/SCRFD weights are non-commercial from my background knowledge, not verified here.
- YuNet (MIT) was trained on WIDER FACE, whose terms of the 2018 and 2019 challenges say "for academic research only". Not used, also because of the numbers below.
- COCO caveat: annotations are CC BY, but the images are Flickr content under mixed licences. Treat any COCO-trained detector as having some data risk.

---

### Are the eyes open? A measurement (2026-12-25)

The question for *Thumbnail from this moment* ([#121](https://github.com/skepjandi/reframe/issues/121)): can a small model keep frames with closed eyes out of the suggestions?

**Pictures.** 25 seconds from each of 123 freely licensed videos on Wikimedia Commons, mostly people who talk to the camera: glasses, bad light, turned heads, faces from about 18 pixels wide on. The page number decided which one in five was for choosing the settings. From each video came the four moments in which both eyes changed most against the rest of the face, a calm one near each, and two at random; no model for eyes had a say in that. YuNet found the faces and the places of the eyes for this, so a face it misses is not in the test. One person's eyes, an AI agent's, labelled the enlarged faces without seeing a score: open, closed, or neither (half open, dark, blurred, looking down). Neither was left out of the rates.

**Order.** Bar, settings and threshold were fixed first. Then the held-out part was measured: 480 pictures, and because they had only 59 closed faces, the other 412 too, with the same settings. Both parts passed on their own (1/59 and 1/42 closed, 20/194 and 25/194 open).

| Held out: 101 closed and 388 open faces, 75 videos | Bar | Face Landmarker, distance of the lids | YuNet and OCEC-s |
|---|---|---|---|
| Closed eyes offered as open | at most 5% | **2.0%** (0.5 to 6.9) | 7.9% (4.1 to 14.9) |
| Open eyes refused | under 15% | **11.6%** (8.8 to 15.2) | 25.3% (21.2 to 29.8) |
| The open one of two pictures within 2 seconds comes first | at least 95% | **90 of 90** | 89 of 90 |

In brackets: 95% intervals, which take the pictures as independent. Pictures of one person are not, so the real ones are wider.

- **Small faces are the weak side.** 36 of the 45 refused ones were not found. Of faces wider than 120 pixels in a picture 854 wide, 1.8% are refused; of those between 60 and 120, 26%; under 60, all.
- Both closed ones that passed wear glasses or stand in the dark.
- Half open eyes were not measured.

**Decision:** good enough for both uses. The numbers are those of Google's own Python package. The reader in `crates/neural/src/faces.rs` gives the same ones on the held-out part (2 of 101 and 45 of 388) and differs by 0.0008 in the median; a picture takes it about 30 ms on an Apple laptop. The videos and pictures are not in the repository; the held-out videos are the Commons pages with these numbers (`https://commons.wikimedia.org/?curid=<number>`): 18601234, 56455197, 56459518, 57516040, 58555307, 58557175, 58795075, 58795210, 58795289, 58795390, 59275179, 70279665, 70279828, 72639968, 73999247, 75677614, 75686232, 75686464, 75739632, 75743088, 75743091, 75743097, 75743104, 75743108, 75743111, 75743113, 75743117, 75743121, 75744126, 75744127, 75744129, 75744132, 75744135, 75744836, 75744842, 75746091, 75746096, 75746101, 75746104, 75746106, 75746107, 75746110, 75746111, 75746112, 75746116, 75746122, 75746124, 75746130, 75746131, 75746133, 75746134, 75746138, 75746139, 75746140, 75746141, 75746142, 75746144, 77564335, 80043508, 81854386, 81856049, 82296832, 84767781, 84767783, 86750056, 91104755, 92467674, 120147532, 123205342, 137783610, 138005002, 138258487, 141352870, 141532680, 145307152, 150297593, 150543377, 150553276, 150554352, 151429127, 152676871, 154776875, 173368164, 173515040, 173687379, 173968081, 173996755, 180872169, 181260428, 185829191, 193654377, 203533461.

---

## 7. Frame interpolation

- **RIFE.** `hzwer/ECCV2022-RIFE` is MIT. `hzwer/Practical-RIFE` is MIT, and its README says "The content of these links [the model weights] is under the same MIT license as this project." That is an explicit weights licence.
- **Weights hosting:** Practical-RIFE hosts weights on Google Drive and Baidu, so there is no stable direct URL. Use the converted ncnn files in `nihui/rife-ncnn-vulkan` (MIT). Models include `rife-v4.6`, `rife-v4`, `rife-UHD` and `rife-anime`, each with `flownet.param` and `flownet.bin`. Example: https://raw.githubusercontent.com/nihui/rife-ncnn-vulkan/master/models/rife-v4.6/flownet.param
- **Size and activity:** per-model `.bin` sizes are UNVERIFIED (the listing didn't show them). The last release is 20221029, so the ncnn port is stale.
- **Training data:** Vimeo-90K. The dataset page (toflow.csail.mit.edu) states no licence, and the clips come from vimeo.com. Redistribution rights are UNVERIFIED, and this is a real risk.
- **FILM:** Apache-2.0 (`google-research/frame-interpolation`), also trained on Vimeo-90K. TensorFlow SavedModel; TFLite/ONNX availability UNVERIFIED. Too heavy for phones, **[INFERENCE]**.
- **IFRNet:** MIT code. Vimeo-90K training, PyTorch only. No ncnn or ONNX verified.
- **Phone speed:** RIFE via ncnn+Vulkan is plausibly feasible at modest resolution. **[INFERENCE: not benchmarked.]**
- **Pick:** Practical-RIFE v4.x weights through ncnn, shipped as an optional pack.

---

## 8. Super-resolution

- **Real-ESRGAN.** Repo is BSD-3-Clause (GitHub API). `Real-ESRGAN-ncnn-vulkan` LICENSE is MIT (header read; GitHub's API reports NOASSERTION).
- **Release `v0.2.5.0`** (2022-04-24):
  - `realesr-general-x4v3.pth`: 4,885,111 bytes
  - `realesr-animevideov3.pth`: 2,504,012 bytes
  - ncnn zips: macOS 51.8 MB, Ubuntu 46.9 MB, Windows 45.5 MB
  - URL pattern: `https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesr-general-x4v3.pth`
- `RealESRGAN_x4plus` (~67 MB, from memory) is UNVERIFIED here.
- **Training data** (DF2K and others): UNVERIFIED.
- **SwinIR:** Apache-2.0 repo. Transformer, heavy, not for phones. **[INFERENCE]**
- **Phone speed:** the 4.9 MB `general-x4v3` is feasible for stills and short clips. Real-time video is unlikely. **[INFERENCE]**
- **Pick:** `realesr-general-x4v3` via ncnn or ONNX (convert it yourself; no official ONNX verified).

---

## 9. Machine translation

| Model | Licence | Size and notes |
|---|---|---|
| **Opus-MT (Marian)** | `Helsinki-NLP/opus-mt-en-de` and `opus-mt-tc-big-en-es`: `license:cc-by-4.0` (HF API). `opus-mt-mul-en` is tagged apache-2.0. | `opus-mt-en-de` `pytorch_model.bin` is 297,928,209 B. Per-pair files differ, so verify every pair. |
| **Mozilla Bergamot / Firefox Translations** | Engine MPL-2.0. Weights MPL-2.0 per a maintainer ("It's the same license for the weights, MPL-2.0", `mozilla/translations` #1434, 2026-06-17). That is not yet documented in a README. | One sample (`en→be`, `base-memory`): `model.enbe.intgemm.alphas.bin` is 22,256,350 B compressed and 31,561,787 B decompressed. The lexicon is 2.6 MB. Remote Settings hashes are in the API record. |
| **M2M-100 418M** | `license:mit` (HF) | Roughly 1.9 GB fp32 (418M × 4 B) **[INFERENCE]**. 100 languages. |
| **MADLAD-400-3B-MT** | `license:apache-2.0` (HF) | 3B params, too large for phones. |
| **NLLB-200 distilled-600M** | `license:cc-by-nc-4.0` | **Reject.** |

- Pick: **Bergamot with Mozilla models, one pack per language pair**, at ~30 MB each. It is CPU-oriented and quantised. Mobile ARM support for the intgemm models: UNVERIFIED. Marian, CTranslate2 and Bergamot ARM paths were not checked.
- Opus-MT is a fallback and also needs attribution. Training data (OPUS corpora) is mixed-licence.
- CC-BY-4.0 attribution fits the About screen.

---

## 10. Depth

- **Depth Anything V2-Small:** Apache-2.0 (README: "Depth-Anything-V2-Small model is under the Apache-2.0 license. Depth-Anything-V2-Base/Large/Giant models are under the CC-BY-NC-4.0 license."). 24.8M params.
- ONNX (`onnx-community/depth-anything-v2-small`, apache-2.0): fp32 99,060,839 B, fp16 49,642,442 B, int8 27,258,801 B, q4f16 19,126,267 B.
- **Depth Anything 3:** `depth-anything/DA3-SMALL` and `DA3-BASE` are tagged apache-2.0. The card says Small is 0.08B params / 137 MB safetensors. DA3 Large/Giant licences and any ONNX export are UNVERIFIED. DA3 Small is the likely upgrade path.
- **Relight:** I found no permissive relighting model. This is **UNVERIFIED**; I didn't search deeply.
- **Caveat:** DA V2 training data licences are UNVERIFIED.
- Phone speed: Small at int8 is plausibly near real time on newer phones. **[INFERENCE]**

---

## 11. Rust runtimes

| Crate | Licence | Latest (crates.io) | Downloads | Notes |
|---|---|---|---|---|
| `ort` | MIT OR Apache-2.0 | 2.0.0-rc.15 (2026-10-19). No stable 2.x. | 28.06M total, 11.06M recent | Wraps ONNX Runtime 1.31. Default features include `download-binaries` and `copy-dylibs`. Execution-provider features include coreml, nnapi, xnnpack, directml, webgpu. |
| `ort-sys` | MIT OR Apache-2.0 | rc.15 | 27.68M | Build script and prebuilt table. |
| `tract-onnx` | MIT OR Apache-2.0 | 0.23.11 (2026-11-27) | 4.51M total, 1.8M recent | Pure Rust. |
| `candle-core` | MIT OR Apache-2.0 | 0.11.1 (2026-10-31) | 12.7M | `candle-onnx` 0.11.1. |
| `burn` | MIT OR Apache-2.0 | 0.23.0-pre.2 (2026-11-09) | 2.5M | Pre-release. |
| `whisper-rs` | Unlicense | 0.16.0 (2026-03-12) | 2.3M | Repo moved to Codeberg. `whisper-rs-sys` 0.15.0 is a 1.76 MB crate vendoring whisper.cpp. |
| `nnnoiseless` | BSD-3-Clause | 0.5.2 (2025-12-18) | 1.24M | See §2. |
| `ncnn-rs` | Apache-2.0 | 0.1.1 (2021-12) | 3,175 | `ncnn-sys` 0.2.0 (2023-02), 15k. **Effectively unmaintained.** |
| `misaki-rs` | MIT | 0.11.0 (2026-11-19) | 111k | Disable the espeak default. |

**`ort` in detail**
- **Prebuilt binaries** (from `ort-sys/build/download/dist.tsv`, ONNX Runtime 1.31.0, from `cdn.pyke.io`, SHA-256 per file):
  - macOS arm64 (+coreml)
  - iOS arm64 and iOS-sim arm64 (+coreml)
  - Android aarch64 and x86_64 (+nnapi)
  - Windows x64 and arm64 (+directml; also webgpu, openvino and cuda13 variants on x64)
  - Linux x64 and aarch64
- **Not in the table:** `x86_64-apple-darwin` (Intel Mac), `armv7`, old iOS simulators. Those need a custom ORT build. No `xnnpack` prebuilt exists either, though the Cargo feature does.
- **Offline build:** set `ORT_OFFLINE`, `ORT_SKIP_DOWNLOAD` or `CARGO_NET_OFFLINE`, plus `ORT_LIB_PATH` (static preferred) or `ORT_IOS_XCFWK_PATH`. `ORT_MIRROR` points at a mirror. Static linking is the default and recommended. `load-dynamic` is also available.
- **Brownout risk:** the CDN can return 404/410 for old versions ("a version of `ort` that is no longer supported"). For release builds, vendor the tarballs by SHA-256 or build ONNX Runtime yourself. Redistribution terms for pyke's prebuilt binaries are **UNVERIFIED**, though ONNX Runtime itself is MIT.
- **Binary size** (ORT docs, 1.18.0): prebuilt arm64 `libonnxruntime.so` is 16.3 MB uncompressed, versus 4.0 MB for a custom reduced-ops build (NNAPI and XNNPACK included).
- **Op coverage:** full ONNX Runtime, so best coverage. Quantised and fp16 ops vary by execution provider.

**`tract-onnx`**
- Pure Rust CPU on ARM and x86, with Metal and CUDA options.
- Used for streaming audio models at Sonos.
- Lower ONNX coverage for large transformers and dynamic shapes **[INFERENCE]**. No CoreML or NNAPI.
- Most robust, dependency-light option for the small models (VAD, DeepFilterNet, small CNNs).

**`candle`**
- Metal, CUDA and CPU, with Whisper and SAM examples.
- ONNX through `candle-onnx` only; coverage is partial. Mobile is not first-class.

**`burn`**
- `burn-onnx` generates Rust from ONNX, with a "limited set of ONNX operators". wgpu/CubeCL backends cover Vulkan and Metal.
- Pre-release 0.23. Use only for fixed, hand-picked models.

**`ncnn`**
- Core repo is BSD-3 (`LICENSE.txt`: "ncnn source code is licensed under the BSD 3-Clause License, except for the third-party components listed below"). Latest release 20261020, with iOS, Android and Vulkan.
- Rust bindings are stale. Write a thin FFI over the ncnn C API **[INFERENCE]**.

**`whisper-rs`**
- Features: `coreml`, `metal`, `vulkan`, `openblas`, `cuda` and others.
- The sys crate builds vendored whisper.cpp with cmake, which suits offline builds (needs cmake and libclang).
- Mobile cross-compile evidence: not found in its README. The vendored whisper.cpp version vs v1.9.6: UNVERIFIED.
- Alternative: bind the whisper.cpp C API directly.

---

## 12. Recommended shortlist and bundle

| Feature | Model + runtime | Size shipped | Ship as |
|---|---|---|---|
| STT | whisper.cpp `ggml-tiny-q5_1` | 32.2 MB | **Bundled** |
| STT (better) | `base-q5_1` / `small-q5_1` | 59.7 / 190.1 MB | Optional pack |
| VAD | Silero VAD ggml v6.2.0 | 0.89 MB | **Bundled** |
| Denoise | `nnnoiseless` 0.5.2 | built-in, small (size UNVERIFIED) | **Bundled** |
| Denoise HQ | DeepFilterNet3 ONNX (`tract` or `ort`) | 8.0 MB | Optional |
| Live segmentation | MediaPipe selfie segmenter (TFLite) | 0.25 MB | **Bundled** |
| Face / hand / pose | MediaPipe landmarkers (face 3.8, hand 7.8, pose-lite 5.8) | 17.4 MB | **Bundled** |
| Still matting | U²-NetP ONNX | 4.6 MB | **Bundled** |
| Still matting HQ | BiRefNet_lite ONNX fp16 | 114.5 MB | Optional |
| Promptable seg | SAM 2.1 Tiny ONNX (q4f16 or int8) | 33–61 MB | Optional |
| TTS | Kokoro int8 ONNX + voices + `misaki-rs` (no espeak), English only | 92.4 + 28.2 MB | Optional |
| Super-res | `realesr-general-x4v3` | 4.9 MB | **Bundled** |
| Slow-mo | Practical-RIFE via ncnn | UNVERIFIED | Optional |
| Translation | Bergamot, one pack per pair | ~30 MB each | Optional |
| Depth | Depth Anything V2-Small ONNX int8 | 27.3 MB | Optional |
| Stems | htdemucs ggml f16 | 84 MB | Optional, legally gated |

**Runtime stack:** `ort` (static, custom or vendored ONNX Runtime) as the main engine. `tract` as the pure-Rust fallback for the smallest models. `whisper.cpp` (via `whisper-rs` or direct C bindings) for STT. An ncnn FFI for RIFE and Real-ESRGAN, or convert those two to ONNX. Add a TFLite/LiteRT path for MediaPipe.

**Total if everything shipped** (best-case size per row):
- ≈ 1.1 GB without whisper-small and large, Piper or Supertonic.
- ≈ 1.75 GB with whisper small and large-v3-turbo-q5_0.
- Add 4–16 MB per platform for the ONNX Runtime library.

**Bundled core** (≈ 60 MB of models plus 4–16 MB runtime, ≈ 65–80 MB): whisper-tiny, Silero, nnnoiseless, MediaPipe set, U²-NetP, Real-ESRGAN.

**Store size limits (concepts only):** keep the installer small and treat everything marked Optional as an on-demand download pack. The platform mechanisms are Android Play Asset Delivery and iOS On-Demand Resources. Models over ~100 MB (BiRefNet fp16, Demucs, Kokoro fp16, Supertonic, whisper-small or larger, SAM 2) must be packs or user-placed.

**Do not ship without legal sign-off:** Piper voices (the lessac chain), any MUSDB-trained stem model, any espeak-ng-linked TTS path, RIFE/FILM/IFRNet weights (Vimeo-90K provenance unverified), MediaPipe `.task` bundles for hands and poses (no explicit bundle licence; the face landmarker has one and the owner's yes, see section 6), and Supertonic (OpenRAIL-M).

## Gaps
- Sizes: Piper voices, YOLOX, RT-DETR, RTMPose, RIFE ncnn `.bin`, FILM, DA3 ONNX, nnnoiseless `weights.rnn`.
- Licences: Open-Unmix `umx/umxhq` and Demucs/Spleeter weights, DeepFilterNet and Silero training data, MODNet/U²-Net weights and training data, `ort` prebuilt-binary terms, Vimeo-90K, DA3 Large/Giant, SAM 3 text.
- Not benchmarked: all phone real-time claims. They are inferences from model size and vendor claims.
- `ncnn-rs` and `whisper-rs` mobile builds: not tested.
