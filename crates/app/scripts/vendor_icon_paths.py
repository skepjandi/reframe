#!/usr/bin/env python3
"""Writes crates/session/assets/icons: every Lucide icon as one line of SVG path data, for graphics on the video.

Usage: vendor_icon_paths.py <checkout of lucide at the commit in assets/icons/PROVENANCE>

An icon is drawn with lines of the width 2 in a square of 24. Circles, rectangles and lines become paths, so
that an icon is one node of a graphic. A drawing with anything else in it stops the script.
"""
import json
import re
import shutil
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

SVG = "{http://www.w3.org/2000/svg}"
OUT = Path(__file__).resolve().parents[2] / "session/assets/icons"


def number(value):
    text = f"{float(value):.3f}".rstrip("0").rstrip(".")
    return "0" if text == "-0" else text


def oval(cx, cy, rx, ry):
    return (f"M{number(cx - rx)} {number(cy)}a{number(rx)} {number(ry)} 0 1 0 {number(2 * rx)} 0"
            f"a{number(rx)} {number(ry)} 0 1 0 {number(-2 * rx)} 0z")


def rectangle(x, y, w, h, rx, ry):
    if not rx or not ry:
        return f"M{number(x)} {number(y)}h{number(w)}v{number(h)}h{number(-w)}z"
    corner = lambda dx, dy: f"a{number(rx)} {number(ry)} 0 0 1 {number(dx)} {number(dy)}"
    return (f"M{number(x + rx)} {number(y)}h{number(w - 2 * rx)}{corner(rx, ry)}v{number(h - 2 * ry)}{corner(-rx, ry)}"
            f"h{number(2 * rx - w)}{corner(-rx, -ry)}v{number(2 * ry - h)}{corner(rx, -ry)}z")


NUMBER = r"[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?"
BEGIN = re.compile(rf"\s*([mM])\s*({NUMBER})[\s,]*({NUMBER})[\s,]*(.*)", re.S)


def alone(data):
    """A path that begins with `m` begins at a place of its own only when nothing stands before it."""
    letter, x, y, rest = BEGIN.fullmatch(data).groups()
    more = rest[:1] and rest[0] not in "MmLlHhVvCcSsQqTtAaZz"
    # Further pairs after `m` are lines: relative ones here, which `M` would make absolute.
    return f"M{x} {y}" + (letter == "m" and more and "l" or more and "L" or "") + rest


def path(part):
    kind = part.tag.removeprefix(SVG)
    given = lambda name, other=0.0: float(part.get(name, other))
    if kind == "path":
        return alone(part.get("d"))
    if kind == "circle":
        return oval(given("cx"), given("cy"), given("r"), given("r"))
    if kind == "ellipse":
        return oval(given("cx"), given("cy"), given("rx"), given("ry"))
    if kind == "line":
        return f"M{number(given('x1'))} {number(given('y1'))}L{number(given('x2'))} {number(given('y2'))}"
    if kind == "rect":
        rx = given("rx", part.get("ry", 0.0))
        return rectangle(given("x"), given("y"), given("width"), given("height"), rx, given("ry", rx))
    if kind in ("polyline", "polygon"):
        points = part.get("points").replace(",", " ").split()
        pairs = [f"{x} {y}" for x, y in zip(points[::2], points[1::2])]
        return "M" + "L".join(pairs) + ("z" if kind == "polygon" else "")
    sys.exit(f"cannot turn <{kind}> into a path")


def main():
    lucide = Path(sys.argv[1])
    icons = []
    for file in sorted((lucide / "icons").glob("*.svg")):
        about = json.loads(file.with_suffix(".json").read_text())
        if about.get("deprecated"):
            continue
        root = ET.parse(file).getroot()
        if root.get("viewBox") != "0 0 24 24" or root.get("stroke-width") != "2":
            sys.exit(f"{file.name} is not drawn like the others")
        for part in root:
            # A dot is smaller than its line is wide, so the line alone fills it.
            if part.get("fill", "none") != "none" and float(part.get("r", 9)) > 1:
                sys.exit(f"{file.name} has a filled part")
        icons.append([file.stem, " ".join(tag for tag in about.get("tags", []) if not tag.startswith("$")), " ".join(about.get("categories", [])),
                      "".join(path(part) for part in root)])
    OUT.mkdir(parents=True, exist_ok=True)
    lines = ",\n".join(json.dumps(icon, ensure_ascii=False, separators=(",", ":")) for icon in icons)
    (OUT / "lucide.json").write_text(f"[\n{lines}\n]\n")
    shutil.copy(lucide / "LICENSE", OUT / "LICENSE")
    print(f"{len(icons)} icons, {(OUT / 'lucide.json').stat().st_size // 1024} KB")


main()
