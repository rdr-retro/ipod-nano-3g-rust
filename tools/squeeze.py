#!/usr/bin/env python3
"""Compresses the system behind boot.s: squeeze.py KERNEL.BIN BOOT-SIZE OUT"""
import sys, zlib

source, boot, out = sys.argv[1], int(sys.argv[2], 16), sys.argv[3]
data = open(source, "rb").read()
best = None
for level in (8, 9):
    for memory in range(5, 10):
        for strategy in (zlib.Z_DEFAULT_STRATEGY, zlib.Z_FILTERED):
            c = zlib.compressobj(level, zlib.DEFLATED, -15, memory, strategy)
            packed = c.compress(data[boot:]) + c.flush()
            if best is None or len(packed) < len(best):
                best = packed
assert zlib.decompress(best, -15) == data[boot:]
image = data[:boot] + best
image += bytes(-len(image) % 16)
# The bootrom takes 128 KB with 2 KB of header; the rest is for boot.s.
assert len(image) < 0x1F700, "image too big to be loaded: %d" % len(image)
open(out, "wb").write(image)
print("%d bytes, compressed to %d (limit %d)" % (len(data), len(image), 0x1F700))
