#!/usr/bin/env python3
"""Regenerates the colour-tagged test clips in this directory.

Each clip is 60x60, two frames, with six vertical 10-pixel patches in this order: red, green,
blue, grey at code 0.5, grey at code 0.75, white. The patch values are exact code values, so the
decode tests know what the picture should contain. Video is FFV1 (lossless, LGPL-compatible).

Run from anywhere: python3 generate.py   (needs ffmpeg on PATH)
"""

import pathlib
import struct
import subprocess

HERE = pathlib.Path(__file__).resolve().parent
WIDTH = HEIGHT = 60
FRAMES = 2

PATCHES = [
    (1.0, 0.0, 0.0),
    (0.0, 1.0, 0.0),
    (0.0, 0.0, 1.0),
    (0.5, 0.5, 0.5),
    (0.75, 0.75, 0.75),
    (1.0, 1.0, 1.0),
]

BT2020 = (0.2627, 0.0593)
BT709 = (0.2126, 0.0722)


def encode(rgb, kr_kb, bits, limited=True):
    kr, kb = kr_kb
    kg = 1.0 - kr - kb
    r, g, b = rgb
    y = kr * r + kg * g + kb * b
    cb = (b - y) / (2 * (1 - kb))
    cr = (r - y) / (2 * (1 - kr))
    if limited:
        scale_y = (235 - 16) if bits == 8 else (940 - 64)
        off_y = 16 if bits == 8 else 64
        scale_c = 224 << (bits - 8)
        off_c = (1 << (bits - 1))
    else:
        scale_y = (1 << bits) - 1
        off_y = 0
        scale_c = (1 << bits) / 2 - 1
        off_c = (1 << (bits - 1))
    yc = round(off_y + scale_y * y)
    cbc = round(off_c + scale_c * cb)
    crc = round(off_c + scale_c * cr)
    return yc, cbc, crc


def frame_bytes(matrix, bits):
    fmt = "<H" if bits > 8 else "B"
    yplane = []
    uplane = []
    vplane = []
    for y in range(HEIGHT):
        for x in range(WIDTH):
            yc, _, _ = encode(PATCHES[x // 10], matrix, bits)
            yplane.append(yc)
    for y in range(HEIGHT // 2):
        for x in range(WIDTH // 2):
            _, cb, cr = encode(PATCHES[(2 * x) // 10], matrix, bits)
            uplane.append(cb)
            vplane.append(cr)
    out = bytearray()
    for plane in (yplane, uplane, vplane):
        for v in plane:
            out += struct.pack(fmt, v)
    return bytes(out)


def write_raw(name, matrix, bits):
    raw = HERE / f"{name}.yuv"
    raw.write_bytes(frame_bytes(matrix, bits) * FRAMES)
    return raw


def wrap(raw, out, pix_fmt, params):
    cmd = [
        "ffmpeg", "-y", "-loglevel", "error",
        "-f", "rawvideo", "-pix_fmt", pix_fmt,
        "-s", f"{WIDTH}x{HEIGHT}", "-r", "2",
        "-i", str(raw),
        "-vf", f"setparams={params}",
        "-c:v", "ffv1", "-pix_fmt", pix_fmt,
        str(HERE / out),
    ]
    subprocess.run(cmd, check=True)


def iphone_patches():
    """An iPhone-style clip: HEVC Main 10, HLG, BT.2020. Needs an ffmpeg with libx265 (only here)."""
    patches = [
        (0.25,) * 3, (0.50,) * 3, (0.75,) * 3, (1.0,) * 3,
        (0.68, 0.55, 0.47), (0.40, 0.52, 0.30), (0.28, 0.31, 0.45), (0.76, 0.75, 0.71),
    ]
    width, height = 1920, 1080
    codes = [encode(rgb, BT2020, 10) for rgb in patches]
    planes = []
    for index, step in ((0, 1), (1, 2), (2, 2)):
        row = b"".join(struct.pack("<H", codes[step * x // 240][index]) for x in range(width // step))
        planes.append(row * (height // step))
    subprocess.run([
        "ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "yuv420p10le",
        "-s", f"{width}x{height}", "-r", "30", "-i", "-",
        "-c:v", "libx265", "-x265-params", "qp=2:log-level=error", "-tag:v", "hvc1",
        "-vf", "setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc:range=tv",
        "-movflags", "+write_colr", str(HERE / "iphone-hlg-patches.mov"),
    ], input=b"".join(planes) * 30, check=True)


def gradient():
    """All 1,024 grey levels of 10-bit video, one per column, full range."""
    luma = b"".join(struct.pack("<H", x) for x in range(1024)) * 16
    chroma = struct.pack("<H", 512) * (1024 * 16)
    subprocess.run([
        "ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "yuv444p10le",
        "-color_range", "pc", "-s", "1024x16", "-r", "2", "-i", "-",
        "-vf", "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=pc",
        "-c:v", "ffv1", "-pix_fmt", "yuv444p10le", "-color_range", "pc",
        str(HERE / "gradient-bt709-10bit.mkv"),
    ], input=(luma + chroma * 2) * FRAMES, check=True)


def main():
    iphone_patches()
    gradient()
    hlg = write_raw("hlg10", BT2020, 10)
    wrap(hlg, "hlg-bt2020-10bit.mkv", "yuv420p10le",
         "color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc:range=tv")
    pq = write_raw("pq10", BT2020, 10)
    wrap(pq, "pq-bt2020-10bit.mkv", "yuv420p10le",
         "color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc:range=tv")
    p3 = write_raw("p3-10bit", BT709, 10)
    wrap(p3, "p3-srgb-10bit.mkv", "yuv420p10le",
         "color_primaries=smpte432:color_trc=iec61966-2-1:colorspace=bt709:range=tv")
    wrong = write_raw("wrong10", BT2020, 10)
    wrap(wrong, "hlg-labelled-bt709-10bit.mkv", "yuv420p10le",
         "color_primaries=bt2020:color_trc=bt709:colorspace=bt2020nc:range=tv")
    sdr = write_raw("sdr8", BT709, 8)
    wrap(sdr, "bt709-sdr-8bit.mkv", "yuv420p",
         "color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv")
    for raw in HERE.glob("*.yuv"):
        raw.unlink()


if __name__ == "__main__":
    main()
