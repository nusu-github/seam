#!/usr/bin/env python3
"""The picture of examples/09_raytrace.seam, computed in 32-bit floats.

Reads the output of read_blocks.py on stdin, compares it with this reference,
prints the share of equal pixels and writes both pictures as PNG.

    read_blocks.py ... | raytrace_reference.py <out-prefix>
"""

import json
import sys

import numpy as np
from PIL import Image

f = np.float32
W, H, DEPTH = 192, 128, 3
FLOOR_Y, EPS = f(-1.0), f(0.01)
CAM_Y, CAM_Z = f(0.4), f(-5.0)
MIRROR = tuple(map(f, (-0.7, 0.4, 1.0, 1.4)))
RED = tuple(map(f, (1.5, -0.3, -1.0, 0.7)))
LIGHT = tuple(map(f, (0.48, 0.8, -0.36)))

COLORS = {
    "white_concrete": (207, 213, 214),
    "light_gray_concrete": (125, 125, 115),
    "gray_concrete": (55, 58, 62),
    "black_concrete": (8, 10, 15),
    "red_concrete": (142, 33, 33),
    "red_terracotta": (143, 61, 47),
    "brown_concrete": (96, 60, 32),
    "blue_concrete": (45, 47, 143),
    "light_blue_concrete": (36, 137, 199),
    "cyan_concrete": (21, 119, 136),
    "cyan_terracotta": (87, 91, 91),
    "air": (255, 0, 255),
}


TINT = {
    "white_concrete": "cyan_concrete",
    "light_blue_concrete": "cyan_concrete",
    "light_gray_concrete": "cyan_terracotta",
    "blue_concrete": "white_concrete",
    "gray_concrete": "black_concrete",
}


def sphere_t(sphere, o, d):
    cx, cy, cz, r = sphere
    lx, ly, lz = o[0] - cx, o[1] - cy, o[2] - cz
    b = lx * d[0] + ly * d[1] + lz * d[2]
    h = b * b - (lx * lx + ly * ly + lz * lz - r * r)
    if h < 0:
        return f(-1)
    t = -b - np.sqrt(h)
    return f(-1) if t < EPS else t


def in_shadow(p):
    return sphere_t(MIRROR, p, LIGHT) > 0 or sphere_t(RED, p, LIGHT) > 0


def trace(o, d, depth):
    mirror = sphere_t(MIRROR, o, d)
    red = sphere_t(RED, o, d)
    ground = (FLOOR_Y - o[1]) / d[1] if d[1] < f(-0.001) else f(-1)
    if mirror > 0 and (red < 0 or mirror < red) and (ground < 0 or mirror < ground):
        if depth == 0:
            return "gray_concrete"
        p = tuple(o[i] + d[i] * mirror for i in range(3))
        n = tuple((p[i] - MIRROR[i]) / MIRROR[3] for i in range(3))
        facing = d[0] * n[0] + d[1] * n[1] + d[2] * n[2]
        if facing > f(-0.2):
            return "black_concrete"
        k = f(2) * facing
        seen = trace(p, tuple(d[i] - k * n[i] for i in range(3)), depth - 1)
        return TINT.get(seen, seen)
    if red > 0 and (ground < 0 or red < ground):
        p = tuple(o[i] + d[i] * red for i in range(3))
        lit = sum((p[i] - RED[i]) * LIGHT[i] for i in range(3)) / RED[3]
        if lit < f(0.15) or in_shadow(p):
            return "brown_concrete"
        return "red_terracotta" if lit < f(0.6) else "red_concrete"
    if ground > 0 and ground < 30:
        px, pz = o[0] + d[0] * ground, o[2] + d[2] * ground
        even = (int(np.floor(px)) + int(np.floor(pz))) % 2 == 0
        if in_shadow((px, FLOOR_Y, pz)):
            return "gray_concrete" if even else "black_concrete"
        return "white_concrete" if even else "light_gray_concrete"
    return "blue_concrete" if d[1] > f(0.25) else "light_blue_concrete"


def reference():
    rows = []
    for gy in range(H - 1, -1, -1):
        row = []
        for gx in range(W):
            sx = (f(gx) - f(W) / f(2)) / f(H)
            sy = (f(gy) - f(H) / f(2)) / f(H)
            length = np.sqrt(sx * sx + sy * sy + f(1))
            row.append(trace((f(0), CAM_Y, CAM_Z), (sx / length, sy / length, f(1) / length), DEPTH))
        rows.append(row)
    return rows


def save(rows, path):
    image = Image.new("RGB", (W, H))
    image.putdata([COLORS[name] for row in rows for name in row])
    image.resize((W * 6, H * 6), Image.NEAREST).save(path)


def main():
    prefix = sys.argv[1]
    want = reference()
    save(want, f"{prefix}-reference.png")
    got = json.load(sys.stdin)
    glyphs = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
    rows = [[got["palette"][glyphs.index(c)] for c in row] for row in got["rows"]]
    save(rows, f"{prefix}-server.png")
    same = sum(a == b for r, s in zip(rows, want) for a, b in zip(r, s))
    print(f"{same} of {W * H} pixels equal ({100 * same / (W * H):.2f}%)")
    sys.exit(0 if same == W * H else 1)


if __name__ == "__main__":
    main()
