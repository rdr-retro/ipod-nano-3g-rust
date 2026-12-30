#!/usr/bin/env python3
"""Makes Sistema.n3g, the file that the iPod installs. See kernel/src/update.rs.

  pack.py system KERNEL.BIN "name" OUT     our system
  pack.py slot NOR.BIN "name" OUT          boot slot from a copy of the whole boot
                                           chip of the same iPod: goes back to it
"""
import struct, sys, zlib

kind, source, name, out = sys.argv[1:]
data = open(source, "rb").read()
if kind == "slot":
    assert len(data) == 1 << 20 and data[:4] == b"gfCS", "not a copy of the boot chip"
    data = data[0x8000:0x28000]
    assert data[:7] == b"87021.0", "no program in the slot"
else:
    assert kind == "system" and len(data) <= 0x1F800, "too big"
head = b"N3GSYS1\0" + struct.pack("<III", kind == "slot", len(data), zlib.crc32(data)) + bytes(12)
open(out, "wb").write(head + name.encode("latin1")[:31].ljust(32, b"\0") + data)
print(out, 64 + len(data), "bytes")
