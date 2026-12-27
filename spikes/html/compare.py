"""Compares the platforms with Linux, and Blitz with Chrome: python compare.py <folder with one folder each>

Writes report.md and side-by-side pictures. Colours count as much as they are seen (premultiplied)."""

import json
import pathlib
import sys

import numpy as np
from PIL import Image

root = pathlib.Path(sys.argv[1])
FRAMES = (0, 15, 45, 90, 120)
results = {f.parent.name: json.loads(f.read_text()) for f in sorted(root.glob("*/result.json"))}
base = results["linux"]["pages"]


def seen(file):
    pixels = np.asarray(Image.open(file).convert("RGBA")).astype(np.float32)
    pixels[..., :3] *= pixels[..., 3:] / 255
    return pixels


def apart(a, b):
    """The largest difference, and the share of pixels that differ by more than 8 of 255."""
    if a.shape != b.shape:
        return 255.0, 1.0
    off = np.abs(a - b).max(-1)
    return float(off.max()), float((off > 8).mean())


lines = ["## Platforms against Linux", "", "| | renderer | frames equal in every byte | largest difference | most pixels off by more than 8 |", "|---|---|---:|---:|---:|"]
for name, result in results.items():
    if name == "linux":
        continue
    for renderer in ("vello", "tiny"):
        same = total = 0
        most, share, where = 0.0, 0.0, ""
        for page, both in result["pages"].items():
            ours, theirs = both[renderer].get("hashes"), base.get(page, {}).get(renderer, {}).get("hashes")
            if not ours or not theirs:
                continue
            for number, frame in enumerate(FRAMES):
                total += 1
                if ours[number] == theirs[number]:
                    same += 1
                    continue
                file = f"{page}-{renderer}-{frame:03}.png"
                off, many = apart(seen(root / name / file), seen(root / "linux" / file))
                if many > share:
                    share, where = many, file
                most = max(most, off)
        lines.append(f"| {name} | {renderer} | {same} of {total} | {most:.0f} | {share:.3%} {where} |")

lines += ["", "## Each page on Linux", "", "| page | renderer | order does not matter | back in time | first / each / slowest at 1080 (ms) | layout / paint (ms) | each at 2160 (ms) | against Chrome: mean off, pixels off by more than 32 | problem |", "|---|---|---|---|---:|---:|---:|---:|---|"]
sheets = root / "sheets"
sheets.mkdir(exist_ok=True)
for page, both in base.items():
    for renderer in ("vello", "tiny"):
        one = both[renderer]
        if "hashes" not in one:
            lines.append(f"| {page} | {renderer} | | | | | | | {one} |")
            continue
        means, shares = [], []
        for frame in FRAMES:
            ours = seen(root / "linux" / f"{page}-{renderer}-{frame:03}.png")
            chrome = seen(root / "chrome" / f"{page}-chrome-{frame:03}.png")
            off = np.abs(ours - chrome).max(-1)
            means.append(off.mean())
            shares.append((off > 32).mean())
        fast, big = one["ms_1080"], one["ms_2160"]
        order = one["alone_as_in_a_row"] and one["alone_as_with_gaps"]
        lines.append(
            f"| {page} | {renderer} | {order} | {one['back_in_time_is_the_same']} | {fast['first']} / {fast['both']} / {fast['slowest']} | {fast['layout']} / {fast['paint']} | {big['both']} | {np.mean(means):.2f}, {np.max(shares):.2%} | {one['refused_addresses'] or ''} |"
        )
    # Chrome, vello and tiny beside each other, on grey, at two moments.
    rows = []
    for frame in (45, 90):
        row = []
        for folder, renderer in (("chrome", "chrome"), ("linux", "vello"), ("linux", "tiny")):
            file = root / folder / f"{page}-{renderer}-{frame:03}.png"
            if file.exists():
                picture = Image.open(file).convert("RGBA")
                under = Image.new("RGBA", picture.size, (110, 130, 120, 255))
                under.alpha_composite(picture)
                under.thumbnail((640, 640))
                row.append(np.asarray(under.convert("RGB")))
        rows.append(np.concatenate(row, 1))
    Image.fromarray(np.concatenate(rows, 0)).save(sheets / f"{page}.jpg", quality=88)

lines += ["", "## Speed, middle of all pages (ms)", "", "| | renderer | first | each at 1080 | slowest page at 1080 | each at 2160 |", "|---|---|---:|---:|---:|---:|"]
for name, result in results.items():
    for renderer in ("vello", "tiny"):
        ones = [both[renderer] for both in result["pages"].values() if "hashes" in both[renderer]]
        if not ones:
            continue
        middle = lambda pick: float(np.median([pick(one) for one in ones]))
        worst = max(one["ms_1080"]["both"] for one in ones)
        lines.append(f"| {name} | {renderer} | {middle(lambda o: o['ms_1080']['first']):.1f} | {middle(lambda o: o['ms_1080']['both']):.1f} | {worst:.1f} | {middle(lambda o: o['ms_2160']['both']):.1f} |")
(root / "report.md").write_text("\n".join(lines) + "\n")
print("\n".join(lines))
