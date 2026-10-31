#!/usr/bin/env python3
"""Read a box of blocks from a stopped server's world files.

A scenario sees one block at a time; a picture needs all of them. This reads
the Anvil region files, without a library, and prints JSON: the block names in
`palette`, and in `rows` one string of palette indices per y, from the top.

    read_blocks.py <world-dir> <x1> <y1> <z1> <x2> <y2> <z2>

The box must be one block thick in z. At most 62 distinct blocks.
"""

import json
import struct
import sys
import zlib
from pathlib import Path

END, BYTE, SHORT, INT, LONG, FLOAT, DOUBLE, BYTES, STRING, LIST, COMPOUND, INTS, LONGS = range(13)
FIXED = {BYTE: ">b", SHORT: ">h", INT: ">i", LONG: ">q", FLOAT: ">f", DOUBLE: ">d"}
GLYPHS = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"


def payload(data, at, kind):
    if kind in FIXED:
        size = struct.calcsize(FIXED[kind])
        return struct.unpack_from(FIXED[kind], data, at)[0], at + size
    if kind == STRING:
        size = struct.unpack_from(">H", data, at)[0]
        return data[at + 2 : at + 2 + size].decode("utf-8", "replace"), at + 2 + size
    if kind in (BYTES, INTS, LONGS):
        size = struct.unpack_from(">i", data, at)[0]
        at += 4
        width = {BYTES: 1, INTS: 4, LONGS: 8}[kind]
        code = {BYTES: "b", INTS: "i", LONGS: "q"}[kind]
        return list(struct.unpack_from(f">{size}{code}", data, at)), at + size * width
    if kind == LIST:
        item, size = struct.unpack_from(">bi", data, at)
        at += 5
        out = []
        for _ in range(max(size, 0)):
            value, at = payload(data, at, item)
            out.append(value)
        return out, at
    if kind == COMPOUND:
        out = {}
        while (tag := data[at]) != END:
            size = struct.unpack_from(">H", data, at + 1)[0]
            name = data[at + 3 : at + 3 + size].decode("utf-8", "replace")
            out[name], at = payload(data, at + 3 + size, tag)
        return out, at + 1
    raise ValueError(f"unknown NBT tag {kind}")


def chunk(world, cx, cz):
    region = world / "dimensions" / "minecraft" / "overworld" / "region" / f"r.{cx >> 5}.{cz >> 5}.mca"
    file = region.read_bytes()
    slot = struct.unpack_from(">I", file, 4 * ((cx & 31) + 32 * (cz & 31)))[0]
    if slot == 0:
        return None
    at = (slot >> 8) * 4096
    size, method = struct.unpack_from(">IB", file, at)
    if method != 2:
        raise ValueError(f"unsupported compression {method}")
    root, _ = payload(zlib.decompress(file[at + 5 : at + 4 + size]), 3, COMPOUND)
    return root


def section_blocks(section):
    states = section["block_states"]
    names = [(e["Name"] if isinstance(e, dict) else e).removeprefix("minecraft:") for e in states["palette"]]
    if "data" not in states:
        return lambda index: names[0]
    bits = max(4, (len(names) - 1).bit_length())
    per_long = 64 // bits
    words = states["data"]
    mask = (1 << bits) - 1

    def block(index):
        word = words[index // per_long] & 0xFFFFFFFFFFFFFFFF
        return names[(word >> (bits * (index % per_long))) & mask]

    return block


def main():
    world = Path(sys.argv[1])
    x1, y1, z1, x2, y2, z2 = map(int, sys.argv[2:8])
    if z1 != z2:
        sys.exit("the box must be one block thick in z")
    columns = {}
    for cx in range(x1 >> 4, (x2 >> 4) + 1):
        root = chunk(world, cx, z1 >> 4)
        columns[cx] = {s["Y"]: section_blocks(s) for s in root["sections"] if "block_states" in s}
    palette = []
    rows = []
    for y in range(y2, y1 - 1, -1):
        row = ""
        for x in range(x1, x2 + 1):
            section = columns[x >> 4].get(y >> 4)
            index = (y & 15) * 256 + (z1 & 15) * 16 + (x & 15)
            name = section(index) if section else "air"
            if name not in palette:
                palette.append(name)
            row += GLYPHS[palette.index(name)]
        rows.append(row)
    json.dump({"palette": palette, "rows": rows}, sys.stdout)


if __name__ == "__main__":
    main()
