"""Makes expected.json with the reference code of FLUX.2, for `the_reference_code_makes_the_same_picture`.

Usage: python generate.py <folder with the models> <in.safetensors> <folder with the reference code>

- in.safetensors comes from the test itself, with REFRAME_REFERENCE_INPUT set to a folder.
- The reference code is src/flux2 of https://github.com/black-forest-labs/flux2 (Apache-2.0).
- pip install torch torchvision einops gguf safetensors pillow (made with torch 2.16.0)

It computes with 32 bits on the processor, and reads each block only while it works, so it needs
little memory.
"""

import importlib
import json
import pathlib
import sys
import types

import numpy as np, torch
from gguf import GGUFReader
from gguf.quants import dequantize
from safetensors.torch import load_file

models, given_file, code = map(pathlib.Path, sys.argv[1:4])
pkg = types.ModuleType("flux2")
pkg.__path__ = [str(code)]
sys.modules["flux2"] = pkg
model = importlib.import_module("flux2.model")
ae = importlib.import_module("flux2.autoencoder")
sampling = importlib.import_module("flux2.sampling")
torch.set_grad_enabled(False)
given = load_file(given_file)
out = {}

vae = ae.AutoEncoder(ae.AutoEncoderParams())
state = load_file(models / "vae.safetensors")
enc = {k: v for k, v in state.items() if k.startswith(("encoder.", "bn."))}
missing = vae.load_state_dict(enc, strict=False)
assert all(k.startswith("decoder.") for k in missing.missing_keys), missing
refs = []
for name in ("first", "second"):
    x = given[name].float().permute(2, 0, 1)[None] / 255 * 2 - 1
    z = vae.encode(x)[0]
    refs.append(z)
    out[f"cells_{name}"] = z.flatten(1).T.contiguous()
del vae, state, enc

reader = GGUFReader(models / "klein.gguf")
packed = {t.name: t for t in reader.tensors}


def weights(prefix):
    found = {}
    for name, t in packed.items():
        if name.startswith(prefix):
            found[name[len(prefix) :]] = torch.from_numpy(
                np.array(dequantize(t.data, t.tensor_type), dtype=np.float32)
            ).reshape(tuple(int(n) for n in reversed(t.shape)))
    return found


class Lazy(torch.nn.Module):
    """Reads a block only while it works."""

    def __init__(self, make, prefix):
        super().__init__()
        self.make, self.prefix = make, prefix

    def forward_kv_extract(self, *a, **k):
        with torch.device("meta"):
            block = self.make()
        block.load_state_dict(weights(self.prefix), assign=True)
        return block.forward_kv_extract(*a, **k)


p = model.Klein4BParams()
with torch.device("meta"):
    net = model.Flux2(p)
net.double_blocks = torch.nn.ModuleList(
    Lazy(
        lambda: model.DoubleStreamBlock(p.hidden_size, p.num_heads, mlp_ratio=p.mlp_ratio),
        f"double_blocks.{n}.",
    )
    for n in range(p.depth)
)
net.single_blocks = torch.nn.ModuleList(
    Lazy(
        lambda: model.SingleStreamBlock(p.hidden_size, p.num_heads, mlp_ratio=p.mlp_ratio),
        f"single_blocks.{n}.",
    )
    for n in range(p.depth_single_blocks)
)
rest = {}
for prefix in (
    "img_in.",
    "txt_in.",
    "time_in.",
    "double_stream_modulation_img.",
    "double_stream_modulation_txt.",
    "single_stream_modulation.",
    "final_layer.",
):
    rest |= {prefix + k: v for k, v in weights(prefix).items()}
print(net.load_state_dict(rest, assign=True))
text, noise, (rows, columns) = given["text"], given["noise"], given["grid"].tolist()
_, ids = sampling.prc_img(torch.zeros(1, rows, columns))
ids = ids[None]
_, text_ids = sampling.prc_txt(text[0])
text_ids = text_ids[None]
times = sampling.get_schedule(4, noise.shape[1])
for count in (1, 2):
    tokens, places = sampling.listed_prc_img(
        refs[:count], t_coord=[torch.tensor([10 + 10 * n]) for n in range(count)]
    )
    out[f"made_{count}"] = sampling.denoise(
        net,
        noise,
        ids,
        text,
        text_ids,
        times,
        1.0,
        torch.cat(tokens)[None],
        torch.cat(places)[None],
    )[0].contiguous()
    print(count, out[f"made_{count}"].std())
out = {name: [round(n, 5) for n in made.flatten()[::61].tolist()] for name, made in out.items()}
(pathlib.Path(__file__).parent / "expected.json").write_text(json.dumps(out) + "\n")
