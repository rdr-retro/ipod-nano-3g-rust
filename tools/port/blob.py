#!/usr/bin/env python3
"""Joins a port and its data in what the system looks for in memory.
usage: blob.py NAME program.bin data out"""
import struct, sys, zlib
name, code, data = sys.argv[1].encode('latin-1'), *(open(f, 'rb').read() for f in sys.argv[2:4])
pad = lambda b: b + bytes(-len(b) % 64)
code, data = pad(code), pad(data)
body = code + data
# mark, sum of the rest, bytes of program, bytes of data, name; 64 bytes
head = b'PORT' + struct.pack('<III', zlib.crc32(body), len(code), len(data)) + name[:32].ljust(48, b'\0')
open(sys.argv[4], 'wb').write(head + body)
print(len(code), len(data), len(head + body))
